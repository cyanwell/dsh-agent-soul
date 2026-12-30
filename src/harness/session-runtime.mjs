// 多会话并行与 Steer / Abort 编排器 —— AgentSoul 原生 Harness 运行态引擎
//
// ★ 核心能力：
//   1. activeTurns (Map<sessionId, TurnState>)：追踪全部活跃并发会话回合；
//   2. steer(sessionId, text)：长回合中途实时注入纠偏指令队列（下一步自动注入模型），
//      非运行中会话挂入待办队列，下次启动回合时自动消费；
//   3. abort(sessionId, reason)：通过 AbortController 优雅中止运行中回合、阻断后续工具调用、
//      并持久化记录中止帧（FRAME.EVENT / kind='harness-abort'）；
//   4. spawnSubtask / listSubtasks：父子会话委派树追踪（running / done / aborted / failed）、
//      耗时、摘要与递归深度保护；
//   5. view()：供控制面板与 /api/harness/status 实时观测。

import { buildSubtaskReportMessage } from './subtask-comm.mjs';
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { FRAME, sanitizeAttachmentRef } from '../session/frame.mjs';
import { watchTurnStart, watchTurnEvent, watchTurnEnd } from '../companion/session-watcher.mjs';
import { getGlobalGrantedReadPathRegistry, MAX_TURN_GRANTED_READ_PATHS } from '../security/granted-read-paths.mjs';
import {
  DELEGATE_TOOL_NAME,
  mapDelegateEmotionToAction,
  resolveCompanionTurnProfile,
} from '../companion/profile.mjs';
import { parseCompanionReply } from '../companion/reply-parser.mjs';
import { RunStore } from './run-store.mjs';
import { TaskRunManager } from './task-run.mjs';
import { createRunContextV1, ephemeralRunId } from './run-context.mjs';
import { resolveTurnSecurityContext, SOCIAL_SESSION_PREFIX_RE } from '../agent/loop.mjs';
import { createPromptTraceStore } from './prompt-trace.mjs';
import { createSessionBranchStore } from './session-branches.mjs';
import {
  normalizeReasoningEffort,
  REASONING_EFFORT_LEVELS,
  listSelectableModels,
  resolveProviderPreset,
} from '../llm/providers.mjs';
import { isKeylessProfile } from '../llm/client.mjs';
import { withTurnNotify } from '../notify/hooks.mjs';
import {
  DEFAULT_PRESET_ID,
  createPresetStore,
  evaluateToolAgainstPreset,
} from './presets.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import {
  isValidSessionId,
  loadFocusState,
  saveFocusState,
  patchFocusState,
  applyPinToFocusState,
  removePinFromFocusState,
  renderFocusState,
} from '../memory/huanqi/focus-state.mjs';
import {
  listCompileManifests as listSessionCompileManifests,
  getLatestCompileManifest,
} from '../memory/huanqi/compile-manifest.mjs';
import { CCP_VERSION } from '../memory/huanqi/context-compiler.mjs';
import {
  PERMISSION_MODES,
  DEFAULT_PERMISSION_MODE,
  PERMISSION_MODE_META,
  normalizePermissionMode,
  evaluateToolPermission,
  requestApprovalViaQuestionStore,
  interpretNativeApprovalAnswer,
  summarizeArgsForApproval,
} from './permission-policy.mjs';

const MAX_SUBTASK_DEPTH = 4;
const MAX_SUMMARY_CHARS = 2000;
const MAX_TURN_SUMMARY_CHARS = 800;
const MAX_TURN_SUMMARIES = 12;
const MAX_SUBTASKS_RETAINED = 200;

function trimBoundedText(text, maxChars) {
  const s = String(text == null ? '' : text).trim();
  if (!s) return '';
  if (s.length <= maxChars) return s;
  return s.slice(0, Math.max(1, maxChars - 1)) + '…';
}

function readAssistantTextsFromStore(store, sessionId, minSeq = 0) {
  if (!store || !sessionId) return [];
  if (typeof store.exists === 'function' && !store.exists(sessionId)) return [];
  const needMinSeq = Number.isFinite(minSeq) && minSeq > 0 ? Number(minSeq) : 0;
  let frames = [];
  try {
    if (typeof store.tailFrames === 'function') {
      let tailed = store.tailFrames(sessionId, 200);
      const coversMinSeq = (t) => {
        if (!t || !Array.isArray(t.frames)) return false;
        if (!t.truncated) return true;
        if (needMinSeq <= 0 || !t.frames.length) return false;
        const firstSeq = Number(t.frames[0] && t.frames[0].seq);
        return Number.isFinite(firstSeq) && firstSeq <= needMinSeq;
      };
      if (tailed && Array.isArray(tailed.frames) && !coversMinSeq(tailed) && needMinSeq > 0) {
        tailed = store.tailFrames(sessionId, 1000);
      }
      if (coversMinSeq(tailed)) {
        frames = tailed.frames;
      } else if (typeof store.load === 'function') {
        const loaded = store.load(sessionId);
        frames = Array.isArray(loaded && loaded.frames) ? loaded.frames : [];
      } else if (tailed && Array.isArray(tailed.frames)) {
        frames = tailed.frames;
      }
    } else if (typeof store.load === 'function') {
      const loaded = store.load(sessionId);
      frames = Array.isArray(loaded && loaded.frames) ? loaded.frames : [];
    }
  } catch {
    return [];
  }

  const out = [];
  for (const f of frames) {
    if (!f || f.type !== FRAME.ASSISTANT) continue;
    if (Number.isFinite(minSeq) && minSeq > 0 && Number.isFinite(f.seq) && f.seq <= minSeq) continue;
    const txt = String(f.text ?? f.payload?.text ?? '').trim();
    if (!txt) continue;
    out.push(txt);
  }
  return out;
}

/**
 * 汇总子任务运行期间所有轮次的 assistant 关键答复，确保中途 harness_steer 后
 * 不会丢弃原始任务答案，仅保留末轮 steer 回执。
 */
function collectSubtaskTurnSummaries({ store, sessionId, minSeq = 0, finalText = '', eventTexts = [], turnRes = null }) {
  const rawList = [];
  const fromStore = readAssistantTextsFromStore(store, sessionId, minSeq);
  if (fromStore.length > 0) {
    rawList.push(...fromStore);
  } else {
    if (Array.isArray(turnRes?.turnOutputs)) {
      for (const item of turnRes.turnOutputs) {
        const t = String(item || '').trim();
        if (t) rawList.push(t);
      }
    }
    if (Array.isArray(eventTexts) && eventTexts.length > 0) {
      for (const item of eventTexts) {
        const t = String(item || '').trim();
        if (t) rawList.push(t);
      }
    }
  }

  const finalClean = String(finalText || '').trim();
  if (finalClean && (rawList.length === 0 || rawList[rawList.length - 1] !== finalClean)) {
    rawList.push(finalClean);
  }

  // 去重相邻重复项
  const deduped = [];
  for (const item of rawList) {
    if (!item) continue;
    if (deduped.length > 0 && deduped[deduped.length - 1] === item) continue;
    deduped.push(item);
  }

  // 限制最多保留 MAX_TURN_SUMMARIES 条，始终保留首条（原始任务答案）与最近若干条
  let kept = deduped;
  if (deduped.length > MAX_TURN_SUMMARIES) {
    kept = [deduped[0], ...deduped.slice(-(MAX_TURN_SUMMARIES - 1))];
  }
  return kept.map((t) => trimBoundedText(t, MAX_TURN_SUMMARY_CHARS));
}

function composeSubtaskSummary(turnSummaries, maxChars = MAX_SUMMARY_CHARS) {
  if (!Array.isArray(turnSummaries) || turnSummaries.length === 0) return '';
  if (turnSummaries.length === 1) {
    return trimBoundedText(turnSummaries[0], maxChars);
  }

  const labeled = turnSummaries.map((txt, idx) => `[轮次 ${idx + 1}] ${txt}`);
  const full = labeled.join('\n\n');
  if (full.length <= maxChars) return full;

  // 超出总预算时：优先完整保留首轮（原任务答复）与末轮（最新 steer 结论），各给接近一半的预算
  const firstRaw = turnSummaries[0];
  const lastRaw = turnSummaries[turnSummaries.length - 1];
  const middleCount = turnSummaries.length - 2;
  const middleNote = middleCount > 0 ? `\n\n…（已省略中间 ${middleCount} 轮输出）…\n\n` : '\n\n';
  const headPrefix = '[轮次 1] ';
  const tailPrefix = `[轮次 ${turnSummaries.length}] `;
  const avail = Math.max(40, maxChars - headPrefix.length - tailPrefix.length - middleNote.length);
  const firstBudget = Math.floor(avail * 0.55);
  const lastBudget = Math.max(20, avail - firstBudget);
  const composed = `${headPrefix}${trimBoundedText(firstRaw, firstBudget)}${middleNote}${tailPrefix}${trimBoundedText(lastRaw, lastBudget)}`;
  return composed.length <= maxChars ? composed : trimBoundedText(composed, maxChars);
}
const MAX_SESSION_TELEMETRY = 256;
const MAX_SESSION_PERMISSION_GRANTS = 256;
const MAX_PENDING_STEER_SESSIONS = 256;
const MAX_PENDING_STEERS_PER_SESSION = 100;
const MAX_SESSION_TOOL_VIEWS = 256;
const MAX_NON_ISOLATED_SECURITY_CONTEXTS = 512;
const MAX_ISOLATED_SECURITY_CONTEXTS = 2048;

function makeId(prefix) {
  return prefix + '_' + Date.now().toString(36) + '_' + crypto.randomBytes(4).toString('hex');
}

function sanitizeAttachmentList(raw) {
  if (!Array.isArray(raw) || raw.length === 0) return [];
  const out = [];
  for (const item of raw) {
    const clean = sanitizeAttachmentRef(item);
    if (clean) out.push(clean);
  }
  return out;
}

function safeAppendFrame(store, sessionId, type, payload) {
  if (!store || typeof store.append !== 'function' || !sessionId) return null;
  try {
    return store.append(sessionId, type, payload);
  } catch {
    return null;
  }
}

const isCuaToolName = (name) => String(name || '').trim().startsWith('soul_cua_');

function isGroupLikeSessionId(sid) {
  return /(?:^|[-_:])group[-_:]/iu.test(String(sid || '').trim());
}

function isIsolatedSecurityContext(sec) {
  if (!sec || typeof sec !== 'object') return false;
  return sec.identityDomain === 'social_isolated'
    || sec.domain === 'social_isolated'
    || sec.isExternal === true
    || sec.sourceTrust === 'untrusted'
    || sec.readonly === true;
}

function isOwnerPrivateViewViolation(baseTools, name, securityContext) {
  if (!isIsolatedSecurityContext(securityContext)) return false;
  if (!baseTools || baseTools.identityDomain !== 'owner_private') return false;
  const n = String(name || '').trim();
  if (!n || isCuaToolName(n)) return true;
  const SAFE_IN_ISOLATED = new Set([
    'soul_echo_graph', 'soul_echo_search', 'soul_echo_open', 'soul_echo_stats',
    'soul_echo_semantic_search', 'soul_echo_window_search', 'soul_recall',
    'qq_draw_image', 'qq_web_search', 'qq_painting_ledger', 'qq_inspect_painting',
  ]);
  return !SAFE_IN_ISOLATED.has(n);
}

function buildFilteredToolsMap(baseMap, effectivePreset, securityContext = null, ownerViewInIsolated = false) {
  if (!baseMap || typeof baseMap.entries !== 'function') return baseMap;
  const blockCua = isIsolatedSecurityContext(securityContext) || Boolean(securityContext && securityContext.blockCua === true);
  if (!effectivePreset && !blockCua && !ownerViewInIsolated) return baseMap;
  const filtered = new Map();
  for (const [k, v] of baseMap.entries()) {
    if (blockCua && isCuaToolName(k)) continue;
    if (ownerViewInIsolated && isOwnerPrivateViewViolation({ identityDomain: 'owner_private' }, k, securityContext)) continue;
    if (!effectivePreset || evaluateToolAgainstPreset(k, effectivePreset).allowed) {
      filtered.set(k, v);
    }
  }
  return filtered;
}

function wrapToolsForTurn(baseTools, turnState, effectivePreset = null, emitEvent = null, { questionStore = null, sessionGrants = null, securityContext = null } = {}) {
  if (!baseTools || typeof baseTools.execute !== 'function') return baseTools;
  const blockCua = isIsolatedSecurityContext(securityContext) || Boolean(securityContext && securityContext.blockCua === true);
  const ownerViewInIsolated = isIsolatedSecurityContext(securityContext) && baseTools.identityDomain === 'owner_private';
  const wrapped = {
    get defaultTimeoutMs() { return baseTools.defaultTimeoutMs; },
    get tools() {
      return buildFilteredToolsMap(baseTools.tools, effectivePreset, securityContext, ownerViewInIsolated);
    },
    specs(scope) {
      const raw = typeof baseTools.specs === 'function' ? baseTools.specs(scope) : [];
      if (!effectivePreset && !blockCua && !ownerViewInIsolated) return raw;
      return raw.filter((s) => {
        const name = (s && s.function && s.function.name) || (s && s.name) || '';
        if (blockCua && isCuaToolName(name)) return false;
        if (ownerViewInIsolated && isOwnerPrivateViewViolation(baseTools, name, securityContext)) return false;
        return !effectivePreset || evaluateToolAgainstPreset(name, effectivePreset).allowed;
      });
    },
    async execute(name, args, ctx = {}) {
      if (turnState.abortController.signal.aborted) {
        return {
          ok: false,
          aborted: true,
          error: '回合已中止（' + (turnState.abortReason || 'aborted') + '），取消工具调用: ' + name,
        };
      }
      if (blockCua && isCuaToolName(name)) {
        return {
          ok: false,
          denied: true,
          code: 'CUA_SOCIAL_DOMAIN_DENIED',
          errorCode: 'CUA_SOCIAL_DOMAIN_DENIED',
          error: 'Computer Use is physically unavailable to social or external sessions',
        };
      }
      if (ownerViewInIsolated && isOwnerPrivateViewViolation(baseTools, name, securityContext)) {
        return {
          ok: false,
          denied: true,
          code: 'TOOL_DENIED_BY_SOCIAL_GUARD',
          errorCode: 'SOCIAL_ISOLATED_PRIVILEGE_DENIED',
          error: `安全隔离：已处于 social_isolated 域的会话禁止通过提权视图执行工具 ${name}`,
        };
      }
      if (effectivePreset) {
        const verdict = evaluateToolAgainstPreset(name, effectivePreset, args);
        if (!verdict.allowed) {
          return {
            ok: false,
            denied: true,
            reason: verdict.reason,
          };
        }
      }
      const permMode = normalizePermissionMode(turnState.permissionMode, DEFAULT_PERMISSION_MODE);
      const permVerdict = evaluateToolPermission(permMode, name, sessionGrants);
      if (permVerdict.action === 'deny') {
        return {
          ok: false,
          denied: true,
          code: permVerdict.code || 'PERMISSION_DENIED',
          error: permVerdict.reason,
        };
      }
      if (permVerdict.action === 'ask' && questionStore) {
        const argSummary = summarizeArgsForApproval(args);
        const appRes = await requestApprovalViaQuestionStore({
          questionStore,
          sessionId: turnState.sessionId,
          title: `权限审批：允许执行 ${name}？（当前档位：${permMode}）`,
          detail: argSummary ? `调用参数：\n${argSummary}` : `工具 ${name} 请求执行（类别：${permVerdict.category}）`,
          options: ['允许一次', '本会话允许同类', '拒绝'],
          signal: turnState.abortController.signal,
          onEvent: ctx.onEvent || emitEvent || null,
          ...(turnState.approvalTimeoutMs > 0 ? { timeoutMs: turnState.approvalTimeoutMs } : {}),
        });
        const judged = appRes.ok ? interpretNativeApprovalAnswer(appRes.answer) : 'deny';
        if (judged === 'allow_session' && sessionGrants) {
          sessionGrants.add(permVerdict.category);
        } else if (judged !== 'allow_once') {
          return {
            ok: false,
            denied: true,
            code: appRes.decision === 'cancelled' ? 'APPROVAL_CANCELLED' : 'PERMISSION_REJECTED',
            error: `用户未批准执行工具 ${name}（结果：${appRes.answer || appRes.decision || '已拒绝'}）`,
          };
        }
      }
      return baseTools.execute(name, args, {
        ...ctx,
        ...(securityContext ? securityContext : {}),
        sessionId: ctx.sessionId || turnState.sessionId,
        turnId: turnState.turnId,
        signal: turnState.abortController.signal,
        activeTools: ctx.activeTools || wrapped,
        turnTools: ctx.turnTools || wrapped,
        onEvent: ctx.onEvent || emitEvent || undefined,
        ...(effectivePreset ? {
          preset: effectivePreset,
          ptcConfig: effectivePreset.ptc,
          readonly: Boolean(ctx.readonly || effectivePreset.readonly),
        } : {}),
      });
    },
  };
  return wrapped;
}

/**
 * 创建 AgentSoul 原生 Harness 多会话编排运行态。
 *
 * @param {object} [opts]
 * @param {object} [opts.store]   SessionStore 实例
 * @param {object} [opts.loop]    AgentLoop 实例（提供 turn(sessionId, onEvent, turnOpts)）
 * @param {object} [opts.tools]   ToolRegistry 实例
 * @param {object} [opts.mcpHub]  McpClientHub 实例（可选，供 view() 汇总状态）
 * @param {Function} [opts.log]   日志回调
 * @param {number} [opts.maxSubtaskDepth=4] 最大子任务嵌套深度
 */
export function createHarnessRuntime({
  store = null,
  loop = null,
  tools = null,
  mcpHub = null,
  grantedReadPaths = null,
  dataDir = null,
  questionStore = null,
  config = null,
  runStore: suppliedRunStore = null,
  persistRuns = false,
  log = () => {},
  maxSubtaskDepth = MAX_SUBTASK_DEPTH,
  maxQueueDepthPerSession = undefined,
  maxGlobalQueueDepth = undefined,
  maxQueueWaitMs = undefined,
} = {}) {
  const logger = typeof log === 'function' ? log : () => {};
  const resolvePositiveBound = (raw, fallback) => {
    const n = Number(raw);
    return Number.isFinite(n) && n >= 1 ? Math.floor(n) : fallback;
  };
  const defaultMaxQueueDepthPerSession = resolvePositiveBound(
    maxQueueDepthPerSession ?? config?.harness?.maxQueueDepthPerSession,
    8,
  );
  const defaultMaxGlobalQueueDepth = resolvePositiveBound(
    maxGlobalQueueDepth ?? config?.harness?.maxGlobalQueueDepth,
    64,
  );
  const defaultMaxQueueWaitMs = resolvePositiveBound(
    maxQueueWaitMs ?? config?.harness?.maxQueueWaitMs,
    60_000,
  );
  const resolveGrantedRegistry = () => (
    grantedReadPaths && typeof grantedReadPaths.grant === 'function'
      ? grantedReadPaths
      : getGlobalGrantedReadPathRegistry()
  );
  const pickDirStr = (v) => (typeof v === 'string' ? v.trim() : '');
  const cfgDataDir = pickDirStr(config && config.dataDir) || pickDirStr(loop && loop.config && loop.config.dataDir);
  const storeDir = store
    ? (pickDirStr(store.dataDir) || pickDirStr(store.baseDir) || pickDirStr(store.dir) || pickDirStr(store.root))
    : '';
  const resolvedDataDir = pickDirStr(dataDir)
    || ((cfgDataDir && cfgDataDir !== './data') ? cfgDataDir : (storeDir || cfgDataDir))
    || '';
  let runStore = suppliedRunStore;
  let ownedRunStore = false;
  let disposeRequested = false;
  if (!runStore && !readonlyEnabled()) {
    try {
      runStore = new RunStore({
        dbPath: persistRuns && resolvedDataDir ? path.join(resolvedDataDir, 'harness', 'runs.sqlite') : ':memory:',
        journalDir: persistRuns && resolvedDataDir ? path.join(resolvedDataDir, 'harness', 'run-journal') : null,
      });
      ownedRunStore = true;
    } catch (error) {
      logger(`RunStore unavailable: ${String(error?.message || error).slice(0, 160)}`);
    }
  }
  const taskRunManager = runStore ? new TaskRunManager({ store: runStore }) : null;
  const promptTraceStore = createPromptTraceStore({
    ...(resolvedDataDir ? { filePath: path.join(resolvedDataDir, 'harness', 'prompt-traces.jsonl') } : {}),
  });
  const sessionBranchStore = createSessionBranchStore({ sessionStore: store, runStore });
  const presetStore = createPresetStore({ dataDir: resolvedDataDir, log: logger });

  /** @type {Map<string, object>} sessionId -> TurnState */
  const activeTurns = new Map();
  /** @type {Map<string, Array<{ resolve: Function, signal: AbortSignal | null, cleanup: Function, enqueuedAt: number }>>} sessionId -> FIFO waiter queue */
  const pendingTurnQueues = new Map();
  let queueEnqueuedCount = 0;
  let queueRejectedCount = 0;
  let queueTimeoutCount = 0;
  let maxObservedQueueWaitMs = 0;
  /** @type {Set<string>} sessionIds whose turn slot is reserved for a woken FIFO waiter */
  const reservedTurnSids = new Set();
  /** @type {Map<string, Array<object>>} sessionId -> 待办 steer 队列（空闲会话） */
  const pendingSteers = new Map();
  /** @type {Map<string, object>} subtaskId -> SubtaskRecord */
  const subtasks = new Map();
  /** @type {Map<string, string>} childSessionId -> subtaskId */
  const subtaskBySession = new Map();
  /** @type {Map<string, Set<string>>} parentSessionId -> Set<subtaskId> */
  const childrenByParent = new Map();
  /** @type {Map<string, object>} sessionId -> 权威安全上下文（供多跳子任务单调继承，严禁降权） */
  const sessionSecurityContexts = new Map();
  /** @type {Map<string, object>} sessionId -> 隔离/受限会话继承的工具视图 */
  const sessionToolViews = new Map();
  /** @type {Map<string, { provider: string, model: string, reasoningEffort: string, permissionMode?: string, updatedAt: string }>} */
  const sessionModelConfigs = new Map();
  /** @type {Map<string, Set<string>>} sessionId -> 已授予的同类权限集合（edit | execute） */
  const sessionPermissionGrants = new Map();
  /** @type {Map<string, object>} backendId -> 外部 TurnBackend 插件适配对象 */
  const turnBackends = new Map();
  const sessionModelConfigFile = resolvedDataDir
    ? path.join(resolvedDataDir, 'session-model-configs.json')
    : '';
  if (sessionModelConfigFile) {
    try {
      const parsed = JSON.parse(fs.readFileSync(sessionModelConfigFile, 'utf8'));
      if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
        for (const [sessionId, value] of Object.entries(parsed)) {
          if (!sessionId || !value || typeof value !== 'object' || Array.isArray(value)) continue;
          const restoredPerm = value.permissionMode ? normalizePermissionMode(value.permissionMode, '') : '';
          const restored = {
            provider: String(value.provider || '').trim(),
            model: String(value.model || '').trim(),
            reasoningEffort: String(value.reasoningEffort || '').trim(),
            ...(restoredPerm ? { permissionMode: restoredPerm } : {}),
            updatedAt: value.updatedAt ? String(value.updatedAt) : null,
          };
          sessionModelConfigs.set(sessionId, restored);
          if (loop && typeof loop.setSessionModelConfig === 'function') {
            try { loop.setSessionModelConfig(sessionId, restored); } catch { /* ignore */ }
          }
        }
      }
    } catch { /* missing or invalid cache */ }
  }

  function persistSessionModelConfigs() {
    if (!sessionModelConfigFile || readonlyEnabled()) return;
    let tmp = '';
    try {
      fs.mkdirSync(path.dirname(sessionModelConfigFile), { recursive: true });
      const snapshot = Object.fromEntries(sessionModelConfigs.entries());
      tmp = `${sessionModelConfigFile}.${process.pid}.${Date.now()}.${crypto.randomBytes(4).toString('hex')}.tmp`;
      fs.writeFileSync(tmp, JSON.stringify(snapshot, null, 2), 'utf8');
      fs.renameSync(tmp, sessionModelConfigFile);
    } catch (e) {
      logger('[session-runtime] 持久化 session-model-configs.json 失败：' + String((e && e.message) || e));
      if (tmp) {
        try { fs.rmSync(tmp, { force: true }); } catch { /* ignore cleanup failure */ }
      }
    }
  }
  /** @type {Map<string, { presetId: string, ptcEnabled: boolean | null, updatedAt: string }>} */
  const sessionPresets = new Map();
  const sessionPresetFile = resolvedDataDir
    ? path.join(resolvedDataDir, 'session-presets.json')
    : '';
  if (sessionPresetFile) {
    try {
      const parsed = JSON.parse(fs.readFileSync(sessionPresetFile, 'utf8'));
      if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
        for (const [sessionId, value] of Object.entries(parsed)) {
          if (!sessionId || !value || typeof value !== 'object' || Array.isArray(value)) continue;
          const pid = String(value.presetId || DEFAULT_PRESET_ID).trim().toLowerCase() || DEFAULT_PRESET_ID;
          const known = presetStore.get(pid);
          sessionPresets.set(sessionId, {
            presetId: known ? known.id : DEFAULT_PRESET_ID,
            ptcEnabled: typeof value.ptcEnabled === 'boolean' ? value.ptcEnabled : null,
            updatedAt: value.updatedAt ? String(value.updatedAt) : null,
          });
        }
      }
    } catch { /* missing or invalid cache */ }
  }

  function persistSessionPresets() {
    if (!sessionPresetFile || readonlyEnabled()) return;
    let tmp = '';
    try {
      fs.mkdirSync(path.dirname(sessionPresetFile), { recursive: true });
      const snapshot = Object.fromEntries(sessionPresets.entries());
      tmp = `${sessionPresetFile}.${process.pid}.${Date.now()}.${crypto.randomBytes(4).toString('hex')}.tmp`;
      fs.writeFileSync(tmp, JSON.stringify(snapshot, null, 2), 'utf8');
      fs.renameSync(tmp, sessionPresetFile);
    } catch (e) {
      logger('[session-runtime] 持久化 session-presets.json 失败：' + String((e && e.message) || e));
      if (tmp) {
        try { fs.rmSync(tmp, { force: true }); } catch { /* ignore cleanup failure */ }
      }
    }
  }
  /** @type {Map<string, object>} sessionId -> latest cache_telemetry */
  const sessionTelemetry = new Map();

  function setBoundedSessionMap(map, sid, value, maxSize) {
    if (map.has(sid)) map.delete(sid);
    map.set(sid, value);
    if (map.size <= maxSize) return;
    for (const k of map.keys()) {
      if (map.size <= maxSize) break;
      if (k === sid || activeTurns.has(k)) continue;
      map.delete(k);
    }
  }

  // 安全上下文单调继承护栏：只淘汰超限的已结束非隔离会话；隔离域上下文独立高上限，绝不误降权。
  function rememberSessionSecurityContext(sid, sec) {
    if (!sid || !sec) return;
    const prev = sessionSecurityContexts.get(sid);
    if (prev && isIsolatedSecurityContext(prev) && !isIsolatedSecurityContext(sec)) {
      return;
    }
    if (sessionSecurityContexts.has(sid)) sessionSecurityContexts.delete(sid);
    sessionSecurityContexts.set(sid, sec);
    let nonIsolatedCount = 0;
    let isolatedCount = 0;
    for (const v of sessionSecurityContexts.values()) {
      if (isIsolatedSecurityContext(v)) isolatedCount += 1;
      else nonIsolatedCount += 1;
    }
    if (nonIsolatedCount > MAX_NON_ISOLATED_SECURITY_CONTEXTS) {
      for (const [k, v] of sessionSecurityContexts.entries()) {
        if (nonIsolatedCount <= MAX_NON_ISOLATED_SECURITY_CONTEXTS) break;
        if (k === sid || activeTurns.has(k) || isIsolatedSecurityContext(v)) continue;
        sessionSecurityContexts.delete(k);
        nonIsolatedCount -= 1;
      }
    }
    if (isolatedCount > MAX_ISOLATED_SECURITY_CONTEXTS) {
      for (const [k, v] of sessionSecurityContexts.entries()) {
        if (isolatedCount <= MAX_ISOLATED_SECURITY_CONTEXTS) break;
        if (k === sid || activeTurns.has(k) || !isIsolatedSecurityContext(v)) continue;
        sessionSecurityContexts.delete(k);
        isolatedCount -= 1;
      }
    }
  }

  function rememberSessionToolView(sid, toolView) {
    if (!sid || !toolView) return;
    setBoundedSessionMap(sessionToolViews, sid, toolView, MAX_SESSION_TOOL_VIEWS);
  }

  function listPresets() {
    return presetStore.list();
  }

  function getPreset(id) {
    return presetStore.get(id);
  }

  function upsertPreset(def) {
    return presetStore.upsert(def);
  }

  function deletePreset(id) {
    return presetStore.remove(id);
  }

  function getSessionPreset(sessionId) {
    const sid = String(sessionId || '').trim();
    const saved = sid ? sessionPresets.get(sid) : null;
    const presetId = (saved && saved.presetId) || DEFAULT_PRESET_ID;
    const ptcOverride = saved && typeof saved.ptcEnabled === 'boolean' ? saved.ptcEnabled : null;
    const effective = presetStore.resolveEffective(presetId, { ptcEnabled: ptcOverride });
    return {
      ok: true,
      sessionId: sid || null,
      presetId: effective.id,
      ptcEnabled: Boolean(effective.ptc && effective.ptc.enabled),
      ptcOverride,
      readonly: Boolean(effective.readonly),
      preset: effective,
      updatedAt: (saved && saved.updatedAt) || null,
    };
  }

  function setSessionPreset(sessionId, { presetId, ptcEnabled } = {}) {
    const sid = String(sessionId || '').trim();
    if (!sid) return { ok: false, error: 'setSessionPreset 需要非空 sessionId' };
    const prev = sessionPresets.get(sid) || { presetId: DEFAULT_PRESET_ID, ptcEnabled: null };
    let nextPresetId = prev.presetId;
    if (presetId !== undefined && presetId !== null && String(presetId).trim() !== '') {
      const targetId = String(presetId).trim().toLowerCase();
      const found = presetStore.get(targetId);
      if (!found) {
        return { ok: false, code: 'PRESET_NOT_FOUND', error: `未找到 Preset：${targetId}` };
      }
      nextPresetId = found.id;
    }
    let nextPtcOverride = prev.ptcEnabled;
    if (ptcEnabled === null) {
      nextPtcOverride = null;
    } else if (typeof ptcEnabled === 'boolean') {
      nextPtcOverride = ptcEnabled;
    } else if (presetId !== undefined && presetId !== prev.presetId) {
      // 切换 Preset 时若未同时传 ptcEnabled，重置旧的会话覆盖让新 Preset 默认生效
      nextPtcOverride = null;
    }
    const next = {
      presetId: nextPresetId,
      ptcEnabled: nextPtcOverride,
      updatedAt: new Date().toISOString(),
    };
    sessionPresets.set(sid, next);
    persistSessionPresets();
    return getSessionPreset(sid);
  }

  function getDefaultPermissionMode() {
    const raw = (config && config.harness && config.harness.defaultPermissionMode)
      ?? (loop && loop.config && loop.config.harness && loop.config.harness.defaultPermissionMode);
    return normalizePermissionMode(raw, DEFAULT_PERMISSION_MODE);
  }

  function registerTurnBackend(backend) {
    if (!backend || typeof backend !== 'object') {
      throw new Error('registerTurnBackend 需要对象描述符');
    }
    const id = String(backend.id || '').trim();
    const providerId = String(backend.providerId || id).trim();
    if (!id || !providerId) {
      throw new Error('TurnBackend 必须提供非空 id 与 providerId');
    }
    if (typeof backend.runTurn !== 'function') {
      throw new Error(`TurnBackend(${id}) 必须实现 runTurn(ctx)`);
    }
    const entry = {
      ...backend,
      id,
      providerId,
      name: String(backend.name || providerId),
    };
    turnBackends.set(id, entry);
    logger(`[harness-runtime] 已注册外部执行后端: ${id} (provider=${providerId})`);
    return () => {
      if (turnBackends.get(id) === entry) {
        turnBackends.delete(id);
        logger(`[harness-runtime] 已卸载外部执行后端: ${id}`);
      }
    };
  }

  function findTurnBackend(providerId) {
    const pid = String(providerId || '').trim();
    if (!pid) return null;
    for (const b of turnBackends.values()) {
      if (b.providerId === pid || b.id === pid) return b;
      if (typeof b.supportsProvider === 'function') {
        try { if (b.supportsProvider(pid)) return b; } catch { /* ignore */ }
      }
    }
    return null;
  }

  function listTurnBackends() {
    const out = [];
    for (const b of turnBackends.values()) {
      let available = true;
      try {
        available = typeof b.isAvailable === 'function' ? Boolean(b.isAvailable()) : true;
      } catch { available = false; }
      out.push({
        id: b.id,
        providerId: b.providerId,
        name: b.name,
        protocol: String(b.protocol || 'external'),
        available,
      });
    }
    return out;
  }

  function listExternalModels() {
    const out = [];
    for (const b of turnBackends.values()) {
      if (typeof b.listModels !== 'function') continue;
      let items = [];
      try { items = b.listModels() || []; } catch { items = []; }
      if (!Array.isArray(items)) continue;
      for (const m of items) {
        if (!m || !m.model) continue;
        out.push({
          id: String(m.model),
          provider: String(m.provider || b.providerId),
          providerName: String(m.providerName || b.name),
          protocol: String(m.protocol || b.protocol || 'external'),
          model: String(m.model),
          name: String(m.label || m.name || m.model),
          label: String(m.label || m.name || m.model),
          configured: m.configured !== false,
          active: false,
          externalBackend: b.id,
          supportsReasoning: Boolean(m.supportsReasoning),
          reasoningEfforts: Array.isArray(m.reasoningEfforts) ? m.reasoningEfforts.slice() : [],
          defaultReasoningEffort: String(m.defaultReasoningEffort || (m.supportsReasoning ? 'high' : 'off')),
          supportsVision: Boolean(m.supportsVision),
          inputModalities: Array.isArray(m.inputModalities) ? m.inputModalities.slice() : ['text'],
          contextWindow: Number(m.contextWindow) || 1048576,
        });
      }
    }
    return out;
  }

  function isTargetProviderConfigured(targetProvider) {
    const pid = String(targetProvider || '').trim();
    if (!pid) return true;
    const extBackend = findTurnBackend(pid);
    if (extBackend) {
      try {
        return typeof extBackend.isAvailable === 'function' ? Boolean(extBackend.isAvailable()) : true;
      } catch {
        return false;
      }
    }
    const llm = loop && loop.llm;
    const preset = resolveProviderPreset(pid);

    if (llm && typeof llm.ready === 'function') {
      if (llm.ready(pid)) return true;
      if (preset && llm.ready(preset.id)) return true;
      // 本地免 key 预设（ollama / lmstudio / vllm）：若未被显式禁用，视为已就绪
      if (preset && isKeylessProfile(preset)) {
        const disabledInMap = llm.providers instanceof Map && (
          (llm.providers.has(preset.id) && llm.providers.get(preset.id)?.enabled === false)
          || (llm.providers.has(pid) && llm.providers.get(pid)?.enabled === false)
        );
        if (!disabledInMap) return true;
      }
      return false;
    }

    const cfgLlm = loop && loop.config && loop.config.llm;
    const hasRealCfg = Boolean(
      cfgLlm && (
        (typeof cfgLlm.apiKey === 'string' && cfgLlm.apiKey.trim())
        || (typeof cfgLlm.apiKeyRef === 'string' && cfgLlm.apiKeyRef.trim())
        || (cfgLlm.providers && typeof cfgLlm.providers === 'object' && Object.keys(cfgLlm.providers).length > 0)
      )
    );
    if (hasRealCfg) {
      const selectable = listSelectableModels({ llm: cfgLlm }, { includeUnconfigured: true });
      const ids = new Set([pid, ...(preset ? [preset.id] : [])]);
      const matched = selectable.filter((m) => m && ids.has(m.provider));
      return matched.some((m) => m.configured === true);
    }

    // 极简测试 stub（无 ready() 且无真实配置）不阻断透传单测
    return true;
  }

  function setSessionModelConfig(sessionId, patch = {}) {
    const sid = String(sessionId || '').trim();
    if (!sid) return { ok: false, error: 'setSessionModelConfig 需要非空 sessionId' };
    const prev = sessionModelConfigs.get(sid) || { provider: '', model: '', reasoningEffort: '', permissionMode: '' };
    const next = { ...prev };
    if (patch.provider !== undefined) next.provider = String(patch.provider || '').trim();
    if (patch.model !== undefined) next.model = String(patch.model || '').trim();
    if (patch.reasoningEffort !== undefined) {
      if (patch.reasoningEffort === '' || patch.reasoningEffort === null) {
        next.reasoningEffort = '';
      } else {
        const eff = normalizeReasoningEffort(patch.reasoningEffort);
        if (!eff) {
          return {
            ok: false,
            error: `无效的 reasoningEffort：${String(patch.reasoningEffort)}（仅支持 ${REASONING_EFFORT_LEVELS.join(' | ')}）`,
          };
        }
        next.reasoningEffort = eff;
      }
    }
    if (patch.permissionMode !== undefined) {
      if (patch.permissionMode === '' || patch.permissionMode === null) {
        next.permissionMode = '';
      } else {
        const pm = normalizePermissionMode(patch.permissionMode);
        if (!pm) {
          return {
            ok: false,
            error: `无效的 permissionMode：${String(patch.permissionMode)}（仅支持 ${PERMISSION_MODES.join(' | ')}）`,
          };
        }
        next.permissionMode = pm;
      }
    }

    // ★ P0-4：切换 provider / model 时校验目标供应商是否已配置 API Key（本地免 Key 端点放行），禁止假绿空切换
    const changingProviderOrModel = (patch.provider !== undefined && String(patch.provider || '').trim() !== '')
      || (patch.model !== undefined && String(patch.model || '').trim() !== '');
    if (changingProviderOrModel) {
      const llm = loop && loop.llm;
      const targetProvider = next.provider
        || (llm && llm.provider)
        || (loop && loop.config && loop.config.llm && loop.config.llm.provider)
        || '';
      if (targetProvider && !isTargetProviderConfigured(targetProvider)) {
        return {
          ok: false,
          code: 'PROVIDER_UNCONFIGURED',
          provider: targetProvider,
          error: '该供应商尚未配置 API Key，请先到设置页配置',
        };
      }
    }

    next.updatedAt = new Date().toISOString();
    sessionModelConfigs.set(sid, next);
    persistSessionModelConfigs();
    if (loop && typeof loop.setSessionModelConfig === 'function') {
      try { loop.setSessionModelConfig(sid, next); } catch { /* ignore */ }
    }
    const ext = findTurnBackend(next.provider);
    if (ext && typeof ext.onConfigChange === 'function') {
      Promise.resolve(ext.onConfigChange(sid, getSessionModelConfig(sid))).catch(() => {});
    }
    return { ok: true, sessionId: sid, modelConfig: getSessionModelConfig(sid) };
  }

  function getSessionModelConfig(sessionId) {
    const sid = String(sessionId || '').trim();
    const saved = sid ? sessionModelConfigs.get(sid) : null;
    const defaultPerm = getDefaultPermissionMode();
    const savedPerm = (saved && saved.permissionMode) ? normalizePermissionMode(saved.permissionMode, defaultPerm) : defaultPerm;
    const ext = saved && saved.provider ? findTurnBackend(saved.provider) : null;
    if (ext) {
      return {
        provider: saved.provider,
        protocol: String(ext.protocol || 'external'),
        model: saved.model || '',
        reasoningEffort: saved.reasoningEffort || 'high',
        permissionMode: savedPerm,
        defaultPermissionMode: defaultPerm,
        externalBackend: ext.id,
        updatedAt: saved.updatedAt || null,
      };
    }
    if (loop && typeof loop.getSessionModelConfig === 'function') {
      const fromLoop = loop.getSessionModelConfig(sid);
      return {
        provider: (saved && saved.provider) || fromLoop.provider || '',
        protocol: fromLoop.protocol || 'openai',
        model: (saved && saved.model) || fromLoop.model || '',
        reasoningEffort: (saved && saved.reasoningEffort) || fromLoop.reasoningEffort || 'off',
        permissionMode: savedPerm,
        defaultPermissionMode: defaultPerm,
        updatedAt: (saved && saved.updatedAt) || fromLoop.updatedAt || null,
      };
    }
    const llm = loop && loop.llm;
    return {
      provider: (saved && saved.provider) || (llm && llm.provider) || '',
      protocol: (llm && llm.protocol) || 'openai',
      model: (saved && saved.model) || (llm && llm.model) || '',
      reasoningEffort: (saved && saved.reasoningEffort) || (llm && llm.reasoningEffort) || 'off',
      permissionMode: savedPerm,
      defaultPermissionMode: defaultPerm,
      updatedAt: (saved && saved.updatedAt) || null,
    };
  }

  const startedAtMs = Date.now();
  let draining = false;
  let drainReason = null;
  let drainStartedAt = null;
  const drainWaiters = new Set();

  function notifyDrainWaitersIfIdle() {
    if (activeTurns.size > 0 || drainWaiters.size === 0) return;
    for (const resolve of [...drainWaiters]) {
      drainWaiters.delete(resolve);
      try { resolve(); } catch {}
    }
  }

  const stats = {
    totalTurns: 0,
    completedTurns: 0,
    abortedTurns: 0,
    failedTurns: 0,
    totalSteers: 0,
    totalSubtasks: 0,
  };

  function pruneOldSubtasks() {
    if (subtasks.size <= MAX_SUBTASKS_RETAINED) return;
    const finished = [...subtasks.values()]
      .filter((s) => s.status !== 'running')
      .sort((a, b) => (a.finishedAtMs || a.createdAtMs) - (b.finishedAtMs || b.createdAtMs));
    while (subtasks.size > MAX_SUBTASKS_RETAINED && finished.length) {
      const oldest = finished.shift();
      subtasks.delete(oldest.id);
      if (subtaskBySession.get(oldest.sessionId) === oldest.id) {
        subtaskBySession.delete(oldest.sessionId);
      }
      const set = childrenByParent.get(oldest.parentSessionId);
      if (set) {
        set.delete(oldest.id);
        if (!set.size) childrenByParent.delete(oldest.parentSessionId);
      }
      // 回收已淘汰且非活跃子任务的闭包/遥测/权限缓存，保留隔离安全上下文以防多跳降权
      if (!activeTurns.has(oldest.sessionId)) {
        sessionToolViews.delete(oldest.sessionId);
        sessionTelemetry.delete(oldest.sessionId);
        sessionPermissionGrants.delete(oldest.sessionId);
      }
    }
  }

  function writeAbortFrameOnce(turnState, reason) {
    if (!turnState || turnState.abortFrameWritten) return;
    turnState.abortFrameWritten = true;
    safeAppendFrame(store, turnState.sessionId, FRAME.EVENT, {
      kind: 'harness-abort',
      turnId: turnState.turnId,
      reason: String(reason || 'aborted'),
      step: turnState.step,
      abortedAt: new Date().toISOString(),
    });
  }

  function consumeSteersFromTurn(turnState) {
    if (!turnState || !turnState.steerQueue.length) return [];
    const batch = turnState.steerQueue.splice(0);
    const appliedAt = new Date().toISOString();
    for (const item of batch) {
      const applied = { ...item, appliedAt, appliedAtStep: turnState.step + 1 };
      turnState.appliedSteers.push(applied);
      safeAppendFrame(store, turnState.sessionId, FRAME.EVENT, {
        kind: 'harness-steer-applied',
        turnId: turnState.turnId,
        steerId: item.id,
        step: applied.appliedAtStep,
        at: appliedAt,
      });
    }
    turnState.updatedAt = Date.now();
    return batch;
  }

  /**
   * 显式消费某会话的待注入 steer 队列。
   * 若会话正在运行则从活跃回合队列取；否则从待办队列取。
   */
  function consumeSteers(sessionId) {
    const sid = String(sessionId || '').trim();
    if (!sid) return [];
    const active = activeTurns.get(sid);
    if (active) return consumeSteersFromTurn(active);
    const queued = pendingSteers.get(sid);
    if (!queued || !queued.length) return [];
    pendingSteers.delete(sid);
    return queued;
  }

  /**
   * 在长回合执行中途实时注入纠偏指令；若会话当前空闲则挂入待办队列。
   */
  function steer(sessionId, text, meta = {}, actor = undefined) {
    const sid = String(sessionId || '').trim();
    const content = String(text == null ? '' : text).trim();
    if (!sid) return { ok: false, error: 'steer 需要非空 sessionId' };
    if (!content) return { ok: false, error: 'steer 需要非空指令内容 text' };

    const item = {
      id: makeId('steer'),
      sessionId: sid,
      text: content,
      source: meta && meta.source ? String(meta.source) : 'runtime',
      ...(actor ? { actor: String(actor) } : {}),
      at: new Date().toISOString(),
      atMs: Date.now(),
    };
    stats.totalSteers++;

    const active = activeTurns.get(sid);
    if (active && active.status === 'running') {
      active.steerQueue.push(item);
      active.updatedAt = Date.now();
      safeAppendFrame(store, sid, FRAME.EVENT, {
        kind: 'harness-steer-queued',
        turnId: active.turnId,
        steerId: item.id,
        mode: 'injected',
        at: item.at,
      });
      if (active.externalBackend && typeof active.externalBackend.steer === 'function') {
        Promise.resolve(active.externalBackend.steer(sid, content, { turnId: active.turnId, steerId: item.id })).catch(() => {});
      }
      if (typeof active.onSteer === 'function') {
        try { active.onSteer(item); } catch { /* ignore */ }
      }
      logger('[harness-runtime] steer 已注入活跃会话 ' + sid.slice(0, 16) + '（queue=' + active.steerQueue.length + '）');
      return {
        ok: true,
        mode: 'injected',
        sessionId: sid,
        turnId: active.turnId,
        steerId: item.id,
        queueDepth: active.steerQueue.length,
      };
    }

    let q = pendingSteers.get(sid);
    if (!q) {
      q = [];
      setBoundedSessionMap(pendingSteers, sid, q, MAX_PENDING_STEER_SESSIONS);
    }
    q.push(item);
    if (q.length > MAX_PENDING_STEERS_PER_SESSION) {
      q.splice(0, q.length - MAX_PENDING_STEERS_PER_SESSION);
    }
    safeAppendFrame(store, sid, FRAME.EVENT, {
      kind: 'harness-steer-pending',
      steerId: item.id,
      mode: 'queued',
      at: item.at,
    });
    logger('[harness-runtime] steer 已挂入待办队列 ' + sid.slice(0, 16) + '（queue=' + q.length + '）');
    return {
      ok: true,
      mode: 'queued',
      sessionId: sid,
      steerId: item.id,
      queueDepth: q.length,
    };
  }

  /**
   * 通过 AbortController 优雅中止正在运行的回合，并记录中止帧。
   */
  function abort(sessionId, reason = 'user_aborted', opts = {}) {
    const sid = String(sessionId || '').trim();
    if (!sid) return { ok: false, active: false, error: 'abort 需要非空 sessionId' };

    const active = activeTurns.get(sid);
    if (!active) {
      return { ok: false, active: false, aborted: false, sessionId: sid, reason: 'no_active_turn' };
    }

    const why = String(reason || 'user_aborted');
    if (active.status === 'running') {
      active.status = 'aborting';
      active.abortReason = why;
      active.updatedAt = Date.now();
      writeAbortFrameOnce(active, why);
      if (active.externalBackend && typeof active.externalBackend.abort === 'function') {
        Promise.resolve(active.externalBackend.abort(sid, why)).catch(() => {});
      }
      try { active.abortController.abort(why); } catch { /* ignore */ }
    }

    const cascaded = [];
    if (opts && opts.cascade === true) {
      const childIds = childrenByParent.get(sid);
      if (childIds) {
        for (const subId of childIds) {
          const rec = subtasks.get(subId);
          if (rec && rec.status === 'running') {
            const cr = abort(rec.sessionId, 'parent_aborted:' + why, { cascade: true });
            if (cr.aborted) cascaded.push(rec.sessionId);
          }
        }
      }
    }

    logger('[harness-runtime] 中止会话 ' + sid.slice(0, 16) + '（reason=' + why + '）');
    return {
      ok: true,
      active: true,
      aborted: true,
      sessionId: sid,
      turnId: active.turnId,
      reason: why,
      ...(cascaded.length ? { cascaded } : {}),
    };
  }

  function wakeNextTurnWaiter(sid) {
    if (!sid) return;
    const q = pendingTurnQueues.get(sid);
    if (!q || !q.length) {
      pendingTurnQueues.delete(sid);
      return;
    }
    if (draining) {
      pendingTurnQueues.delete(sid);
      for (const w of q) {
        try { w.cleanup(); } catch {}
        try { w.resolve({ ok: false, draining: true, code: 'RUNTIME_DRAINING', error: '核心正在安全排空准备重启，暂不接收新回合（' + (drainReason || 'core_restart_drain') + '）' }); } catch {}
      }
      return;
    }
    while (q.length > 0) {
      const next = q.shift();
      if (!q.length) pendingTurnQueues.delete(sid);
      try { next.cleanup(); } catch {}
      if (next.signal && next.signal.aborted) {
        try { next.resolve({ ok: false, aborted: true, reason: String(next.signal.reason || 'aborted') }); } catch {}
        continue;
      }
      reservedTurnSids.add(sid);
      next.resolve({ ok: true, reserved: true });
      return;
    }
  }

  function countGlobalPendingQueueDepth() {
    let total = 0;
    for (const q of pendingTurnQueues.values()) {
      if (Array.isArray(q)) total += q.length;
    }
    return total;
  }

  function getQueueTelemetry() {
    const perSession = {};
    let totalPending = 0;
    for (const [sid, q] of pendingTurnQueues.entries()) {
      const len = Array.isArray(q) ? q.length : 0;
      if (len > 0) {
        perSession[sid] = len;
        totalPending += len;
      }
    }
    return {
      totalPending,
      queuedSessions: Object.keys(perSession).length,
      perSession,
      enqueuedCount: queueEnqueuedCount,
      rejectedCount: queueRejectedCount,
      timeoutCount: queueTimeoutCount,
      maxObservedWaitMs: maxObservedQueueWaitMs,
      limits: {
        maxQueueDepthPerSession: defaultMaxQueueDepthPerSession,
        maxGlobalQueueDepth: defaultMaxGlobalQueueDepth,
        maxQueueWaitMs: defaultMaxQueueWaitMs,
      },
    };
  }

  function waitForTurnSlot(sid, signal = null, waitOpts = {}) {
    if (signal && signal.aborted) {
      return Promise.resolve({ ok: false, aborted: true, reason: String(signal.reason || 'aborted') });
    }
    const effMaxPerSession = resolvePositiveBound(waitOpts?.maxQueueDepthPerSession, defaultMaxQueueDepthPerSession);
    const effMaxGlobal = resolvePositiveBound(waitOpts?.maxGlobalQueueDepth, defaultMaxGlobalQueueDepth);
    const effMaxWaitMs = resolvePositiveBound(waitOpts?.maxQueueWaitMs, defaultMaxQueueWaitMs);
    const existing = pendingTurnQueues.get(sid);
    const sessionDepth = existing ? existing.length : 0;
    if (sessionDepth >= effMaxPerSession) {
      queueRejectedCount += 1;
      return Promise.resolve({
        ok: false,
        overloaded: true,
        code: 'QUEUE_FULL',
        sessionId: sid,
        queueDepth: sessionDepth,
        maxQueueDepth: effMaxPerSession,
        error: `该会话排队深度已达上限（${sessionDepth}/${effMaxPerSession}），请稍后重试`,
      });
    }
    const globalDepth = countGlobalPendingQueueDepth();
    if (globalDepth >= effMaxGlobal) {
      queueRejectedCount += 1;
      return Promise.resolve({
        ok: false,
        overloaded: true,
        code: 'QUEUE_FULL',
        scope: 'global',
        sessionId: sid,
        queueDepth: globalDepth,
        maxQueueDepth: effMaxGlobal,
        error: `全局回合排队深度已达上限（${globalDepth}/${effMaxGlobal}），请稍后重试`,
      });
    }
    return new Promise((resolve) => {
      let q = pendingTurnQueues.get(sid);
      if (!q) {
        q = [];
        pendingTurnQueues.set(sid, q);
      }
      const enqueuedAt = Date.now();
      let settled = false;
      let onAbort = null;
      let timer = null;
      const removeEntryFromQueue = () => {
        const list = pendingTurnQueues.get(sid);
        if (list) {
          const idx = list.indexOf(entry);
          if (idx >= 0) list.splice(idx, 1);
          if (!list.length) pendingTurnQueues.delete(sid);
        }
      };
      const cleanup = () => {
        if (timer) {
          clearTimeout(timer);
          timer = null;
        }
        if (onAbort && signal && typeof signal.removeEventListener === 'function') {
          try { signal.removeEventListener('abort', onAbort); } catch {}
        }
        onAbort = null;
      };
      const entry = {
        signal,
        enqueuedAt,
        cleanup,
        resolve(result) {
          if (settled) return;
          settled = true;
          const waitedMs = Math.max(0, Date.now() - enqueuedAt);
          if (waitedMs > maxObservedQueueWaitMs) maxObservedQueueWaitMs = waitedMs;
          cleanup();
          resolve(result);
        },
      };
      if (signal && typeof signal.addEventListener === 'function') {
        onAbort = () => {
          removeEntryFromQueue();
          entry.resolve({ ok: false, aborted: true, reason: String(signal.reason || 'aborted') });
        };
        signal.addEventListener('abort', onAbort, { once: true });
      }
      if (effMaxWaitMs > 0 && Number.isFinite(effMaxWaitMs)) {
        timer = setTimeout(() => {
          removeEntryFromQueue();
          queueTimeoutCount += 1;
          const waitedMs = Math.max(0, Date.now() - enqueuedAt);
          entry.resolve({
            ok: false,
            timeout: true,
            code: 'QUEUE_TIMEOUT',
            sessionId: sid,
            waitedMs,
            maxQueueWaitMs: effMaxWaitMs,
            error: `排队等待回合槽位超时（${waitedMs}ms >= ${effMaxWaitMs}ms）`,
          });
        }, effMaxWaitMs);
      }
      queueEnqueuedCount += 1;
      q.push(entry);
    });
  }

  /**
   * 编排运行一个会话回合（支持多会话并发、实时 steer 注入与 AbortController 中止）。
   */
  async function runTurn(sessionId, input = null, opts = {}) {
    const sid = String(sessionId || '').trim();
    if (!sid) throw new Error('runTurn 需要非空 sessionId');
    if (!loop || typeof loop.turn !== 'function') {
      throw new Error('HarnessRuntime 未绑定有效的 loop 实例');
    }
    if (draining && opts?.allowDuringDrain !== true) {
      return {
        ok: false,
        draining: true,
        code: 'RUNTIME_DRAINING',
        sessionId: sid,
        error: '核心正在安全排空准备重启，暂不接收新回合（' + (drainReason || 'core_restart_drain') + '）',
      };
    }
    let holdsReservation = false;
    const queueWhenBusy = opts?.queueWhenBusy === true;
    if (activeTurns.has(sid) || reservedTurnSids.has(sid)) {
      if (!queueWhenBusy) {
        return {
          ok: false,
          busy: true,
          sessionId: sid,
          error: '该会话已有正在运行的回合（可调用 steer 注入指令或 abort 中止）',
        };
      }
      const waitRes = await waitForTurnSlot(sid, opts?.signal || null, {
        maxQueueDepthPerSession: opts?.maxQueueDepthPerSession,
        maxGlobalQueueDepth: opts?.maxGlobalQueueDepth,
        maxQueueWaitMs: opts?.maxQueueWaitMs,
      });
      if (!waitRes || waitRes.ok !== true) {
        return {
          ok: false,
          sessionId: sid,
          ...(waitRes && waitRes.aborted ? { aborted: true, reason: waitRes.reason || 'aborted', error: '排队等待回合期间已中止' } : {}),
          ...(waitRes && waitRes.draining ? { draining: true, code: waitRes.code || 'RUNTIME_DRAINING', error: waitRes.error } : {}),
          ...(waitRes && waitRes.overloaded ? {
            overloaded: true,
            code: waitRes.code || 'QUEUE_FULL',
            queueDepth: waitRes.queueDepth,
            maxQueueDepth: waitRes.maxQueueDepth,
            ...(waitRes.scope ? { scope: waitRes.scope } : {}),
            error: waitRes.error,
          } : {}),
          ...(waitRes && waitRes.timeout ? {
            timeout: true,
            code: waitRes.code || 'QUEUE_TIMEOUT',
            waitedMs: waitRes.waitedMs,
            maxQueueWaitMs: waitRes.maxQueueWaitMs,
            error: waitRes.error,
          } : {}),
        };
      }
      holdsReservation = true;
    }

    const releaseEarlyReservation = () => {
      if (holdsReservation) {
        holdsReservation = false;
        reservedTurnSids.delete(sid);
        wakeNextTurnWaiter(sid);
      }
    };

    if (opts?.signal && opts.signal.aborted) {
      releaseEarlyReservation();
      return {
        ok: false,
        aborted: true,
        sessionId: sid,
        reason: String(opts.signal.reason || 'external_abort'),
        error: '回合启动前已被外部信号中止',
      };
    }

    // ★ v2.0.0：解析并校验会话级模型 / 供应商 / 思考强度配置（未配置供应商先于落帧/建回合直接拒绝）
    const rawTurnProvider = (opts && opts.provider !== undefined)
      ? opts.provider
      : ((opts && opts.llmCall && opts.llmCall.provider !== undefined) ? opts.llmCall.provider : undefined);
    const rawTurnModel = (opts && opts.model !== undefined)
      ? opts.model
      : ((opts && opts.llmCall && opts.llmCall.model !== undefined) ? opts.llmCall.model : undefined);
    const rawTurnEffort = (opts && opts.reasoningEffort !== undefined)
      ? opts.reasoningEffort
      : ((opts && opts.llmCall && opts.llmCall.reasoningEffort !== undefined) ? opts.llmCall.reasoningEffort : undefined);
    const rawTurnPerm = opts && opts.permissionMode !== undefined ? opts.permissionMode : undefined;
    // A custom whole-turn backend does not consume the Core's runtime tail or
    // call its local context check. Recheck the binding after the queue wait.
    if (typeof opts?.llmCall?.isContextCurrent === 'function'
      && findTurnBackend(rawTurnProvider ?? sessionModelConfigs.get(sid)?.provider)) {
      releaseEarlyReservation();
      return { ok: false, code: 'UNSUPPORTED_CONTEXT_BACKEND', sessionId: sid };
    }

    if (
      opts?.persistModelConfig !== false
      && (rawTurnProvider !== undefined || rawTurnModel !== undefined || rawTurnEffort !== undefined || rawTurnPerm !== undefined)
    ) {
      const cfgRes = setSessionModelConfig(sid, {
        ...(rawTurnProvider !== undefined ? { provider: rawTurnProvider } : {}),
        ...(rawTurnModel !== undefined ? { model: rawTurnModel } : {}),
        ...(rawTurnEffort !== undefined ? { reasoningEffort: rawTurnEffort } : {}),
        ...(rawTurnPerm !== undefined ? { permissionMode: rawTurnPerm } : {}),
      });
      if (!cfgRes || cfgRes.ok === false) {
        releaseEarlyReservation();
        return {
          ok: false,
          code: (cfgRes && cfgRes.code) || 'PROVIDER_UNCONFIGURED',
          sessionId: sid,
          error: (cfgRes && cfgRes.error) || '目标供应商未配置有效凭据，已拒绝执行回合',
        };
      }
    } else if (rawTurnProvider !== undefined && String(rawTurnProvider || '').trim()) {
      const targetPid = String(rawTurnProvider).trim();
      if (!isTargetProviderConfigured(targetPid)) {
        releaseEarlyReservation();
        return {
          ok: false,
          code: 'PROVIDER_UNCONFIGURED',
          sessionId: sid,
          error: `目标供应商 "${targetPid}" 尚未配置有效 API Key 或端点，无法切换到未就绪供应商`,
        };
      }
    }

    const rawTurnGrantedPaths = opts && opts.grantedReadPaths !== undefined
      ? opts.grantedReadPaths
      : ((input && typeof input === 'object' && !Array.isArray(input) && input.grantedReadPaths !== undefined)
        ? input.grantedReadPaths
        : (opts && opts.turnOpts && opts.turnOpts.grantedReadPaths !== undefined ? opts.turnOpts.grantedReadPaths : undefined));
    if (rawTurnGrantedPaths !== undefined && rawTurnGrantedPaths !== null) {
      if (!Array.isArray(rawTurnGrantedPaths)) {
        releaseEarlyReservation();
        throw new Error('grantedReadPaths 必须是数组');
      }
      if (rawTurnGrantedPaths.length > MAX_TURN_GRANTED_READ_PATHS) {
        releaseEarlyReservation();
        throw new Error('单轮最多附带 ' + MAX_TURN_GRANTED_READ_PATHS + ' 条外部只读路径');
      }
      if (rawTurnGrantedPaths.length > 0) {
        resolveGrantedRegistry().grant(sid, rawTurnGrantedPaths);
      }
    }

    let turnAttachments = [];
    if (input !== null && input !== undefined) {
      if (typeof input === 'string') {
        turnAttachments = sanitizeAttachmentList(opts?.attachments || opts?.turnOpts?.attachments);
        if (input.trim() || turnAttachments.length > 0) {
          safeAppendFrame(store, sid, FRAME.USER, {
            text: input,
            ...(turnAttachments.length ? { attachments: turnAttachments } : {}),
          });
        }
      } else if (typeof input === 'object' && !Array.isArray(input)) {
        const inputText = typeof input.text === 'string' ? input.text : '';
        const rawInputAtts = Array.isArray(input.attachments)
          ? input.attachments
          : (opts?.attachments || opts?.turnOpts?.attachments);
        turnAttachments = sanitizeAttachmentList(rawInputAtts);
        if (inputText.trim() || turnAttachments.length > 0) {
          safeAppendFrame(store, sid, FRAME.USER, {
            text: inputText,
            ...(input.continueTurn === true ? { continueTurn: true } : {}),
            ...(turnAttachments.length ? { attachments: turnAttachments } : {}),
          });
        }
      }
    } else {
      turnAttachments = sanitizeAttachmentList(opts?.attachments || opts?.turnOpts?.attachments);
    }

    const turnId = makeId('turn');
    const abortController = new AbortController();
    const initialSteers = pendingSteers.has(sid) ? pendingSteers.get(sid).splice(0) : [];
    pendingSteers.delete(sid);

    const rawMaxSteps = opts && opts.maxSteps !== undefined
      ? opts.maxSteps
      : (opts && opts.turnOpts && opts.turnOpts.maxSteps !== undefined ? opts.turnOpts.maxSteps : undefined);
    const hasExplicitMaxSteps = rawMaxSteps !== undefined && rawMaxSteps !== null && rawMaxSteps !== ''
      && Number.isFinite(Number(rawMaxSteps)) && Number(rawMaxSteps) >= 0;
    const explicitMaxSteps = hasExplicitMaxSteps ? Math.floor(Number(rawMaxSteps)) : undefined;
    const defaultMaxSteps = (() => {
      const cfg = loop && loop.config;
      const cands = [cfg && cfg.harness && cfg.harness.maxSteps, cfg && cfg.agent && cfg.agent.maxSteps];
      for (const c of cands) {
        if (c !== undefined && c !== null && c !== '' && Number.isFinite(Number(c)) && Number(c) >= 0) {
          return Math.floor(Number(c));
        }
      }
      return 120;
    })();

    const savedPref = sessionModelConfigs.get(sid) || {};
    const effectiveProvider = rawTurnProvider !== undefined ? String(rawTurnProvider || '').trim() : (savedPref.provider || '');
    const effectiveModel = rawTurnModel !== undefined ? String(rawTurnModel || '').trim() : (savedPref.model || '');
    const effectiveEffort = rawTurnEffort !== undefined
      ? normalizeReasoningEffort(rawTurnEffort)
      : (savedPref.reasoningEffort || '');
    const effectivePermissionMode = rawTurnPerm !== undefined
      ? normalizePermissionMode(rawTurnPerm, getDefaultPermissionMode())
      : normalizePermissionMode(savedPref.permissionMode, getDefaultPermissionMode());
    const matchedExternalBackend = findTurnBackend(effectiveProvider);

    const turnRunId = String(opts.runId || ephemeralRunId(sid, turnId));
    const turnTaskRunManager = opts.taskRunManager || taskRunManager;
    let createdEphemeralRun = false;
    const turnManagedBy = opts && opts.managedBy ? String(opts.managedBy).trim() : null;
    const turnOriginMeta = opts && opts.origin ? String(opts.origin).trim() : null;
    if (!opts.runId && turnTaskRunManager?.store) {
      const existing = turnTaskRunManager.store.getRun(turnRunId);
      if (!existing) {
        turnTaskRunManager.startRun({
          runId: turnRunId,
          sessionId: sid,
          goal: typeof input === 'string' ? input.slice(0, 2000) : '',
          workspaceId: String(opts.workspaceId || opts.turnOpts?.workspaceId || opts.turnOpts?.workspace || `session_${sid}`),
          presetRevision: String(opts.preset?.revision || opts.turnOpts?.preset?.revision || getSessionPreset(sid)?.revision || 'v4.2.6-preview.1'),
          budget: opts.budget || opts.turnOpts?.budget || null,
          metadata: {
            ephemeral: true,
            ordinarySessionTurn: true,
            sessionId: sid,
            turnId,
            ...(turnManagedBy ? { managedBy: turnManagedBy } : {}),
            ...(turnOriginMeta ? { origin: turnOriginMeta } : {}),
          },
          autoStart: true,
        });
        createdEphemeralRun = true;
      }
    }

    const turnState = {
      turnId,
      runId: turnRunId,
      sessionId: sid,
      managedBy: turnManagedBy,
      origin: turnOriginMeta,
      parentSessionId: opts && opts.parentSessionId ? String(opts.parentSessionId) : null,
      subtaskId: opts && opts.subtaskId ? String(opts.subtaskId) : null,
      status: 'running',
      startedAt: Date.now(),
      startedAtIso: new Date().toISOString(),
      updatedAt: Date.now(),
      step: 0,
      steps: 0,
      maxSteps: hasExplicitMaxSteps ? explicitMaxSteps : defaultMaxSteps,
      provider: effectiveProvider || null,
      model: effectiveModel || null,
      reasoningEffort: effectiveEffort || null,
      permissionMode: effectivePermissionMode,
      approvalTimeoutMs: Number(opts && opts.approvalTimeoutMs) > 0 ? Number(opts.approvalTimeoutMs) : 0,
      externalBackend: matchedExternalBackend || null,
      lastCacheTelemetry: null,
      stepFromEvent: false,
      abortedEmitted: false,
      abortController,
      abortReason: null,
      abortFrameWritten: false,
      steerQueue: initialSteers,
      appliedSteers: [],
      eventsCount: 0,
      lastEventKind: null,
      onSteer: typeof opts?.onSteer === 'function' ? opts.onSteer : null,
    };

    if (holdsReservation) {
      holdsReservation = false;
      reservedTurnSids.delete(sid);
    }
    activeTurns.set(sid, turnState);
    stats.totalTurns++;

    let externalSignalCleanup = null;
    if (opts?.signal && typeof opts.signal.addEventListener === 'function') {
      const onExtAbort = () => {
        abort(sid, String(opts.signal.reason || 'external_abort'));
      };
      if (opts.signal.aborted) {
        onExtAbort();
      } else {
        opts.signal.addEventListener('abort', onExtAbort, { once: true });
        externalSignalCleanup = () => {
          try { opts.signal.removeEventListener('abort', onExtAbort); } catch {}
        };
      }
    }

    const userOnEvent = typeof opts?.onEvent === 'function'
      ? opts.onEvent
      : (typeof opts?.onTurnEvent === 'function' ? opts.onTurnEvent : null);

    const emitUserEvent = (ev) => {
      turnState.eventsCount++;
      turnState.updatedAt = Date.now();
      if (ev && (ev.kind || ev.type)) turnState.lastEventKind = String(ev.kind || ev.type);
      if (ev && (ev.type === 'cache_telemetry' || ev.kind === 'cache_telemetry')) {
        turnState.lastCacheTelemetry = ev;
        setBoundedSessionMap(sessionTelemetry, sid, ev, MAX_SESSION_TELEMETRY);
      }
      if (ev && ev.kind === 'step') {
        turnState.stepFromEvent = true;
        if (Number.isFinite(ev.step)) {
          turnState.step = ev.step;
          turnState.steps = ev.step;
        }
        if (ev.maxSteps !== undefined && Number.isFinite(Number(ev.maxSteps))) {
          turnState.maxSteps = Number(ev.maxSteps);
        }
      } else if (ev && Number.isFinite(ev.step)) {
        turnState.step = ev.step;
        turnState.steps = ev.step;
      }
      if (ev && ev.kind === 'aborted') {
        turnState.abortedEmitted = true;
      }
      watchTurnEvent({ sessionId: sid, turnId, event: ev });
      if (userOnEvent) {
        try { userOnEvent(ev); } catch { /* 不让观测回调中断回合 */ }
      }
    };

    const savedPresetPref = sessionPresets.get(sid) || null;
    const turnPresetId = (opts && opts.presetId) || (savedPresetPref && savedPresetPref.presetId) || DEFAULT_PRESET_ID;
    const turnPtcOverride = (opts && typeof opts.ptcEnabled === 'boolean')
      ? opts.ptcEnabled
      : (savedPresetPref && typeof savedPresetPref.ptcEnabled === 'boolean' ? savedPresetPref.ptcEnabled : null);
    const effectivePreset = opts && opts.preset && typeof opts.preset === 'object'
      ? opts.preset
      : presetStore.resolveEffective(turnPresetId, { ptcEnabled: turnPtcOverride });

    const existingSelfSec = sessionSecurityContexts.get(sid) || null;
    const parentChainSec = (() => {
      if (opts && opts.parentSessionId) {
        return findAncestorIsolatedSecurityContext(String(opts.parentSessionId).trim(), null);
      }
      const subId = subtaskBySession.get(sid);
      const rec = subId ? subtasks.get(subId) : null;
      if (rec && rec.securityContext && isIsolatedSecurityContext(rec.securityContext)) {
        return rec.securityContext;
      }
      if (rec && rec.parentSessionId) {
        return findAncestorIsolatedSecurityContext(String(rec.parentSessionId).trim(), null);
      }
      return null;
    })();
    const isAuthorizedAurabotOwnerPrivate = Boolean(
      !isIsolatedSecurityContext(existingSelfSec)
      && !isIsolatedSecurityContext(parentChainSec)
      && !isGroupLikeSessionId(sid)
      && String(opts?.origin || '').trim() === 'aurabot'
      && opts?.ownerPrivateAuthorized === true
      && opts?.identityDomain === 'owner_private'
      && opts?.isExternal === false
      && opts?.sourceTrust === 'owner'
      && opts?.readonly !== true
      && effectivePreset?.readonly !== true
    );
    const inheritedSec = findAncestorIsolatedSecurityContext(sid, opts && opts.parentSessionId);
    const turnSecurityContext = isAuthorizedAurabotOwnerPrivate
      ? Object.freeze({
          sessionId: sid,
          domain: 'owner_private',
          identityDomain: 'owner_private',
          channel: String(opts?.channel || 'qq').trim() || 'qq',
          sourceChannel: String(opts?.sourceChannel || opts?.channel || 'qq').trim() || 'qq',
          origin: 'aurabot',
          ...(opts?.parentSessionId ? { parentSessionId: String(opts.parentSessionId).trim() } : {}),
          sourceTrust: 'owner',
          isExternal: false,
          blockCua: true,
        })
      : resolveTurnSecurityContext({
          sessionId: sid,
          turnOpts: {
            ...(opts && opts.turnOpts ? opts.turnOpts : {}),
            ...(inheritedSec ? {
              channel: inheritedSec.channel,
              sourceChannel: inheritedSec.sourceChannel,
              ...(inheritedSec.origin ? { origin: inheritedSec.origin } : {}),
              identityDomain: inheritedSec.identityDomain,
              domain: inheritedSec.domain,
              sourceTrust: inheritedSec.sourceTrust,
              isExternal: inheritedSec.isExternal,
              ...(inheritedSec.readonly ? { readonly: true } : {}),
            } : {}),
            ...(opts && opts.channel !== undefined ? { channel: opts.channel } : {}),
            ...(opts && opts.sourceChannel !== undefined ? { sourceChannel: opts.sourceChannel } : {}),
            ...(opts && opts.origin !== undefined ? { origin: opts.origin } : {}),
            ...(opts && opts.identityDomain !== undefined ? { identityDomain: opts.identityDomain } : {}),
            ...(opts && opts.domain !== undefined ? { domain: opts.domain } : {}),
            ...(opts && opts.sourceTrust !== undefined ? { sourceTrust: opts.sourceTrust } : {}),
            ...(opts && opts.isExternal !== undefined ? { isExternal: opts.isExternal } : {}),
            ...(opts && opts.readonly === true ? { readonly: true } : {}),
            ...(opts && opts.parentSessionId !== undefined ? { parentSessionId: opts.parentSessionId } : {}),
            // 单调不降权：若自身或任意祖先已处于隔离/外部域，本次 opts 绝不能洗白为 owner_private
            ...(inheritedSec && isIsolatedSecurityContext(inheritedSec) ? {
              identityDomain: 'social_isolated',
              domain: 'social_isolated',
              sourceTrust: 'untrusted',
              isExternal: true,
              channel: inheritedSec.channel || 'qq',
              sourceChannel: inheritedSec.sourceChannel || inheritedSec.channel || 'qq',
              ...(inheritedSec.origin ? { origin: inheritedSec.origin } : {}),
              ...(inheritedSec.readonly ? { readonly: true } : {}),
            } : {}),
          },
          preset: effectivePreset,
        });
    rememberSessionSecurityContext(sid, turnSecurityContext);
    turnState.securityContext = turnSecurityContext;
    if (turnSecurityContext.origin && !turnState.origin) {
      turnState.origin = turnSecurityContext.origin;
    }

    let sessionGrants = sessionPermissionGrants.get(sid);
    if (!sessionGrants) {
      sessionGrants = new Set();
      setBoundedSessionMap(sessionPermissionGrants, sid, sessionGrants, MAX_SESSION_PERMISSION_GRANTS);
    }
    const baseTurnTools = (opts && opts.tools) || sessionToolViews.get(sid) || tools;
    const activeTools = wrapToolsForTurn(baseTurnTools, turnState, effectivePreset, emitUserEvent, {
      questionStore,
      sessionGrants,
      securityContext: turnSecurityContext,
    });
    const baseSystemContext = opts ? opts.systemContext : null;

    const dynamicSystemContext = async (info) => {
      if (!turnState.stepFromEvent) {
        turnState.step = Math.max(turnState.step + 1, 1);
        turnState.steps = turnState.step;
      }
      turnState.updatedAt = Date.now();
      const parts = [];
      if (typeof baseSystemContext === 'function') {
        const base = await Promise.resolve(baseSystemContext()).catch(() => '');
        if (base) parts.push(String(base));
      } else if (typeof baseSystemContext === 'string' && baseSystemContext.trim()) {
        parts.push(baseSystemContext.trim());
      }

      // ★ 包尾改造：真 AgentLoop 自己在每步开头消费纠偏（落盘原文 + 包尾提示），会传 steersConsumedByLoop；
      //   这时绝不能在这里抢先排空队列 —— 否则纠偏会被塞进系统上下文（打穿前缀、只出现一步）。
      if (info && info.steersConsumedByLoop === true) return parts.join('\n\n');

      // 兼容仅调用 systemContext() 的旧 mockLoop；真 AgentLoop 已在每步前通过 consumeSteers 排空队列
      const drained = consumeSteersFromTurn(turnState);
      if (drained.length) {
        const texts = drained.map((s) => s.text);
        const lines = texts.map((t, idx) => (idx + 1) + '. ' + t);
        parts.push('===== 实时纠偏指令（Steer） =====\n' + lines.join('\n'));
        emitUserEvent({ kind: 'steer_applied', sessionId: sid, turnId, count: drained.length, texts });
      }
      return parts.join('\n\n');
    };

    const reqProfile = (opts && typeof opts.profile === 'string' && opts.profile.trim())
      ? opts.profile.trim().toLowerCase()
      : ((opts && opts.turnOpts && typeof opts.turnOpts.profile === 'string' && opts.turnOpts.profile.trim())
        ? opts.turnOpts.profile.trim().toLowerCase()
        : undefined);
    const reqMaxOutputTokens = opts && opts.maxOutputTokens !== undefined
      ? opts.maxOutputTokens
      : (opts && opts.turnOpts && opts.turnOpts.maxOutputTokens !== undefined ? opts.turnOpts.maxOutputTokens : undefined);
    const reqToolPolicy = opts && opts.toolPolicy !== undefined
      ? opts.toolPolicy
      : (opts && opts.turnOpts && opts.turnOpts.toolPolicy !== undefined ? opts.turnOpts.toolPolicy : undefined);
    const reqCompanionOptions = (opts && opts.companionOptions && typeof opts.companionOptions === 'object')
      ? opts.companionOptions
      : ((opts && opts.turnOpts && opts.turnOpts.companionOptions && typeof opts.turnOpts.companionOptions === 'object')
        ? opts.turnOpts.companionOptions
        : undefined);
    const reqOnDelegateToBackend = (opts && typeof opts.onDelegateToBackend === 'function')
      ? opts.onDelegateToBackend
      : ((opts && opts.turnOpts && typeof opts.turnOpts.onDelegateToBackend === 'function')
        ? opts.turnOpts.onDelegateToBackend
        : undefined);

    const baseTurnOpts = (opts && opts.turnOpts && typeof opts.turnOpts === 'object') ? { ...opts.turnOpts } : {};
    delete baseTurnOpts.attachments;
    delete baseTurnOpts.grantedReadPaths;

    const extraConsumeSteers = typeof opts?.consumeSteers === 'function' ? opts.consumeSteers : null;
    const consumeAllSteers = () => {
      const runtimeBatch = consumeSteersFromTurn(turnState);
      if (!extraConsumeSteers) return runtimeBatch;
      let extra = [];
      try {
        const res = extraConsumeSteers();
        if (Array.isArray(res)) extra = res;
      } catch { extra = []; }
      return extra.length ? [...extra, ...runtimeBatch] : runtimeBatch;
    };

    const reqRuntimeContext = opts && opts.runtimeContext !== undefined
      ? opts.runtimeContext
      : (opts && opts.turnOpts && opts.turnOpts.runtimeContext !== undefined ? opts.turnOpts.runtimeContext : undefined);
    const reqLatestImages = Array.isArray(opts?.latestImages)
      ? opts.latestImages
      : (Array.isArray(opts?.turnOpts?.latestImages) ? opts.turnOpts.latestImages : undefined);
    const reqStripImages = opts?.stripImages === true || opts?.turnOpts?.stripImages === true;
    const reqAutoCompact = typeof opts?.autoCompact === 'boolean'
      ? opts.autoCompact
      : (typeof opts?.turnOpts?.autoCompact === 'boolean' ? opts.turnOpts.autoCompact : undefined);
    const reqMaxTokens = (opts?.maxTokens !== undefined && Number.isFinite(Number(opts.maxTokens)) && Number(opts.maxTokens) > 0)
      ? Math.floor(Number(opts.maxTokens))
      : undefined;
    const reqCompactWatermarkRatio = (opts?.compactWatermarkRatio !== undefined && Number.isFinite(Number(opts.compactWatermarkRatio)))
      ? Number(opts.compactWatermarkRatio)
      : undefined;
    const reqKeepTailFrames = (opts?.keepTailFrames !== undefined && Number.isFinite(Number(opts.keepTailFrames)) && Number(opts.keepTailFrames) > 0)
      ? Math.floor(Number(opts.keepTailFrames))
      : undefined;

    const turnOpts = {
      ...baseTurnOpts,
      ...(opts && opts.parentSessionId ? { parentSessionId: String(opts.parentSessionId) } : {}),
      domain: turnSecurityContext.identityDomain,
      identityDomain: turnSecurityContext.identityDomain,
      channel: turnSecurityContext.channel,
      sourceChannel: turnSecurityContext.sourceChannel,
      ...(turnSecurityContext.origin ? { origin: turnSecurityContext.origin } : {}),
      ...(turnManagedBy ? { managedBy: turnManagedBy } : {}),
      ...(turnSecurityContext.readonly ? { readonly: true } : {}),
      sourceTrust: turnSecurityContext.sourceTrust,
      isExternal: turnSecurityContext.isExternal,
      ...(hasExplicitMaxSteps ? { maxSteps: explicitMaxSteps } : {}),
      ...(reqMaxTokens !== undefined ? { maxTokens: reqMaxTokens } : {}),
      ...(reqCompactWatermarkRatio !== undefined ? { compactWatermarkRatio: reqCompactWatermarkRatio } : {}),
      ...(reqKeepTailFrames !== undefined ? { keepTailFrames: reqKeepTailFrames } : {}),
      ...(reqAutoCompact !== undefined ? { autoCompact: reqAutoCompact } : {}),
      ...(Number.isSafeInteger(opts?.recallBudgetMs) && opts.recallBudgetMs>0
        ? {recallBudgetMs:opts.recallBudgetMs}:{}),
      ...(typeof opts?.hasPendingImageReply==='function'
        ? {hasPendingImageReply:opts.hasPendingImageReply}:{}),
      ...(reqRuntimeContext !== undefined ? { runtimeContext: reqRuntimeContext } : {}),
      ...(reqLatestImages !== undefined ? { latestImages: reqLatestImages } : {}),
      ...(reqStripImages ? { stripImages: true } : {}),
      ...(effectiveProvider ? { provider: effectiveProvider } : {}),
      ...(effectiveModel ? { model: effectiveModel } : {}),
      ...(effectiveEffort ? { reasoningEffort: effectiveEffort } : {}),
      ...(reqProfile ? { profile: reqProfile } : {}),
      ...(reqMaxOutputTokens !== undefined ? { maxOutputTokens: reqMaxOutputTokens } : {}),
      ...(reqToolPolicy !== undefined ? { toolPolicy: reqToolPolicy } : {}),
      ...(reqCompanionOptions ? { companionOptions: reqCompanionOptions } : {}),
      ...(reqOnDelegateToBackend ? { onDelegateToBackend: reqOnDelegateToBackend } : {}),
      ...(turnAttachments.length ? { attachments: turnAttachments } : {}),
      preset: effectivePreset,
      tools: activeTools,
      runId: turnRunId,
      taskRunManager: turnTaskRunManager,
      promptTraceStore,
      runContext: createRunContextV1({
        runId: turnRunId,
        sessionId: sid,
        turnId,
        stepId: `${turnId}:step-0`,
        workspaceId: String(opts.workspaceId || opts.turnOpts?.workspaceId || opts.turnOpts?.workspace || `session_${sid}`),
        leaseEpoch: turnTaskRunManager?.store?.getRun(turnRunId)?.leaseEpoch || 1,
        domain: turnSecurityContext.identityDomain,
        permissionMode: effectivePermissionMode,
        budgets: opts.budget || opts.turnOpts?.budget || {},
      }),
      signal: abortController.signal,
      llmCall: {
        ...(opts && opts.llmCall ? opts.llmCall : {}),
        ...(effectiveProvider ? { provider: effectiveProvider } : {}),
        ...(effectiveModel ? { model: effectiveModel } : {}),
        ...(effectiveEffort ? { reasoningEffort: effectiveEffort } : {}),
        ...(reqMaxOutputTokens !== undefined && Number.isFinite(Number(reqMaxOutputTokens)) && Number(reqMaxOutputTokens) > 0
          ? { maxTokens: Math.floor(Number(reqMaxOutputTokens)) }
          : {}),
        signal: abortController.signal,
      },
      systemContext: dynamicSystemContext,
      consumeSteers: consumeAllSteers,
      drainSteers: consumeAllSteers,
      peekSteers: () => turnState.steerQueue.slice(),
      harness: {
        turnId,
        sessionId: sid,
        signal: abortController.signal,
        consumeSteers: consumeAllSteers,
        drainSteers: consumeAllSteers,
        peekSteers: () => turnState.steerQueue.slice(),
      },
    };

    let timeoutTimer = null;
    if (Number.isFinite(Number(opts?.timeoutMs)) && Number(opts.timeoutMs) > 0) {
      timeoutTimer = setTimeout(() => {
        abort(sid, 'turn_timeout:' + Number(opts.timeoutMs) + 'ms');
      }, Number(opts.timeoutMs));
      if (timeoutTimer.unref) timeoutTimer.unref();
    }

    let onAbortListener = null;
    const abortRace = new Promise((resolve) => {
      const done = () => resolve({ __aborted: true, reason: turnState.abortReason || String(abortController.signal.reason || 'aborted') });
      if (abortController.signal.aborted) { done(); return; }
      onAbortListener = done;
      abortController.signal.addEventListener('abort', done, { once: true });
    });

    const resolveLatestUserTurnInput = () => {
      const explicitText = typeof opts?.userText === 'string'
        ? opts.userText
        : (typeof input === 'string' ? input : '');
      const explicitImages = Array.isArray(opts?.turnOpts?.latestImages) ? opts.turnOpts.latestImages : [];
      if (explicitText || explicitImages.length) {
        return { text: explicitText, images: explicitImages };
      }
      const pickLatestUserFrame = (frames) => {
        for (let i = frames.length - 1; i >= 0; i--) {
          if (frames[i] && frames[i].type === FRAME.USER) {
            return {
              text: String(frames[i].text ?? frames[i].payload?.text ?? ''),
              images: Array.isArray(frames[i].images)
                ? frames[i].images
                : (Array.isArray(frames[i].payload?.images) ? frames[i].payload.images : []),
            };
          }
        }
        return null;
      };
      if (store && typeof store.exists === 'function' && !store.exists(sid)) {
        return { text: '', images: [] };
      }
      if (store && typeof store.tailFrames === 'function') {
        try {
          let tailed = store.tailFrames(sid, 40);
          let tailFrames = Array.isArray(tailed?.frames) ? tailed.frames : [];
          let hit = pickLatestUserFrame(tailFrames);
          if (hit) return hit;
          if (!tailed || !tailed.truncated) return { text: '', images: [] };
          tailed = store.tailFrames(sid, 200);
          tailFrames = Array.isArray(tailed?.frames) ? tailed.frames : [];
          hit = pickLatestUserFrame(tailFrames);
          if (hit) return hit;
          if (!tailed || !tailed.truncated) return { text: '', images: [] };
        } catch { /* fallback to full load below */ }
      }
      if (store && typeof store.load === 'function') {
        try {
          const loaded = store.load(sid);
          const frames = Array.isArray(loaded?.frames) ? loaded.frames : [];
          const hit = pickLatestUserFrame(frames);
          if (hit) return hit;
        } catch { /* ignore */ }
      }
      return { text: '', images: [] };
    };

    const runExternalBackendTurn = async (backend) => {
      const { text: userText, images: userImages } = resolveLatestUserTurnInput();
      let accText = '';
      let accReasoning = '';
      const wrappedEmit = (ev) => {
        if (ev && ev.kind === 'delta' && ev.type === 'text' && ev.delta) accText += String(ev.delta);
        if (ev && ev.kind === 'delta' && ev.type === 'reasoning' && ev.delta) accReasoning += String(ev.delta);
        emitUserEvent(ev);
      };
      const requestApproval = (req) => requestApprovalViaQuestionStore({
        questionStore,
        sessionId: sid,
        title: req?.title || '外部执行器请求权限确认',
        detail: req?.detail || '',
        options: Array.isArray(req?.options) && req.options.length ? req.options : ['允许', '拒绝'],
        signal: abortController.signal,
        onEvent: wrappedEmit,
        timeoutMs: Number(req?.timeoutMs) || (Number(opts?.approvalTimeoutMs) > 0 ? Number(opts.approvalTimeoutMs) : 10 * 60 * 1000),
      });

      const res = await backend.runTurn({
        sessionId: sid,
        turnId,
        text: userText,
        images: userImages,
        provider: effectiveProvider,
        model: effectiveModel,
        reasoningEffort: effectiveEffort,
        permissionMode: effectivePermissionMode,
        signal: abortController.signal,
        onEvent: wrappedEmit,
        requestApproval,
        initialSteers: initialSteers.slice(),
      });

      const finalText = String((res && res.text) || accText || '').trim();
      const finalReasoning = String((res && res.reasoning) || accReasoning || '').trim();
      if (finalText) {
        safeAppendFrame(store, sid, FRAME.ASSISTANT, {
          text: finalText,
          ...(finalReasoning ? { reasoning: finalReasoning } : {}),
          provider: effectiveProvider,
          model: (res && res.model) || effectiveModel || null,
          externalBackend: backend.id,
          ...(res && res.externalSessionId ? { externalSessionId: res.externalSessionId } : {}),
        });
      }
      return {
        ...(res && typeof res === 'object' ? res : {}),
        text: finalText,
        steps: Math.max(1, Number((res && res.steps) || turnState.steps || 1)),
      };
    };

    const runCompanionDelegateTurn = async () => {
      const llmClient = loop && loop.llm;
      const probeProfile = llmClient && typeof llmClient.resolveProfile === 'function'
        ? llmClient.resolveProfile(turnOpts.llmCall)
        : {
            id: effectiveProvider || (llmClient && llmClient.provider) || '',
            protocol: (llmClient && llmClient.protocol) || 'openai',
            model: effectiveModel || (llmClient && llmClient.model) || '',
            reasoningEffort: effectiveEffort || 'off',
          };
      const companionCtx = resolveCompanionTurnProfile({
        config: (loop && loop.config) || config || {},
        baseTools: baseTurnTools,
        effectiveProfile: probeProfile,
        turnOpts,
      });
      const specs = companionCtx.tools.specs();
      let frames = [];
      if (store && typeof store.tailFrames === 'function') {
        const tailed = store.tailFrames(sid, 12);
        frames = Array.isArray(tailed && tailed.frames) ? tailed.frames : [];
      } else if (store && typeof store.load === 'function') {
        const loaded = store.load(sid);
        frames = Array.isArray(loaded && loaded.frames) ? loaded.frames : [];
      }
      const recentTurns = [];
      let rawUserInput = '';
      let frameAttachments = [];
      for (const f of frames.slice(-12)) {
        if (!f) continue;
        const txt = String(f.text ?? f.payload?.text ?? '').trim();
        if (f.type === FRAME.USER) {
          if (txt) {
            recentTurns.push({ role: 'user', text: txt });
            rawUserInput = txt;
          }
          const atts = Array.isArray(f.attachments)
            ? f.attachments
            : (Array.isArray(f.payload?.attachments) ? f.payload.attachments : []);
          if (atts.length) frameAttachments = sanitizeAttachmentList(atts);
        } else if (f.type === FRAME.ASSISTANT && txt) {
          recentTurns.push({ role: 'assistant', text: txt });
        }
      }
      const messages = [
        {
          role: 'system',
          content: [companionCtx.slotPersonaText, companionCtx.slotManualText].filter(Boolean).join('\n\n'),
        },
        ...recentTurns.map((t) => ({ role: t.role, content: t.text })),
      ];
      if (!recentTurns.length) {
        const fallbackInput = resolveLatestUserTurnInput();
        rawUserInput = fallbackInput.text || '';
        messages.push({ role: 'user', content: rawUserInput || '（空输入）' });
      }
      emitUserEvent({ kind: 'step', sessionId: sid, turnId, step: 1, maxSteps: 1 });
      // chatRetry takes its event callback third and its call options fifth.
      const result = await llmClient.chatRetry(messages, specs, null, 3, {
        ...(turnOpts.llmCall || {}),
        ...(turnOpts.signal?{signal:turnOpts.signal}:{}),
        maxTokens: companionCtx.llmParams.maxTokens,
        reasoningEffort:companionCtx.llmParams.reasoningEffort,
        temperature:companionCtx.llmParams.temperature,
      });
      const rawToolCalls = Array.isArray(result && result.toolCalls) ? result.toolCalls : [];
      const delegateCall = rawToolCalls.find((tc) => tc && tc.name === DELEGATE_TOOL_NAME);
      if (delegateCall) {
        const rawArgs = (delegateCall.args && typeof delegateCall.args === 'object' && !Array.isArray(delegateCall.args))
          ? delegateCall.args
          : {};
        const argsTruncated = typeof rawArgs.__raw === 'string' && rawArgs.__raw.length > 0;
        const rawReply = (!argsTruncated && typeof rawArgs.reply_to_user === 'string')
          ? rawArgs.reply_to_user.trim()
          : '';
        let finalReply = '好，我这就去后台帮你处理一下。';
        if (rawReply) {
          const parsedReply = parseCompanionReply(rawReply, {
            maxBubbleChars: companionCtx.llmParams.softMaxChars * 2,
          });
          finalReply = parsedReply.cleanText || rawReply;
        }
        const emotion = typeof rawArgs.emotion === 'string' && rawArgs.emotion.trim()
          ? rawArgs.emotion.trim().toLowerCase()
          : 'think';
        const {action} = mapDelegateEmotionToAction(emotion);
        const mergedAtts = turnAttachments.length ? turnAttachments : frameAttachments;
        let receipt = null;
        if (typeof reqOnDelegateToBackend === 'function') {
          try {
            receipt = await Promise.resolve(reqOnDelegateToBackend({
              foregroundSid: sid,
              rawUserInput,
              recentTurns: recentTurns.slice(-6),
              attachments: mergedAtts,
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
        emitUserEvent({ kind: 'delta', type: 'text', sessionId: sid, turnId, delta: finalReply });
        safeAppendFrame(store, sid, FRAME.ASSISTANT, { text: finalReply });
        safeAppendFrame(store, sid, FRAME.EVENT, {
          kind: 'delegated_to_backend',
          emotion,
          action,
          ...(receipt && typeof receipt === 'object' ? { receipt } : {}),
        });
        emitUserEvent({
          kind: 'delegated',
          sessionId: sid,
          turnId,
          emotion,
          action,
          replyToUser: finalReply,
          receipt,
        });
        return {
          text: finalReply,
          steps: 1,
          maxSteps: 1,
          delegated: {
            emotion,
            action,
            replyToUser: finalReply,
            receipt,
          },
        };
      }
      const plainText = String((result && result.text) || '').trim();
      if (plainText) {
        emitUserEvent({ kind: 'delta', type: 'text', sessionId: sid, turnId, delta: plainText });
        safeAppendFrame(store, sid, FRAME.ASSISTANT, { text: plainText });
      }
      return {
        text: plainText,
        steps: 1,
        maxSteps: 1,
      };
    };

    const isDelegateOnlyCompanion = !matchedExternalBackend
      && !loop?.handlesCompanionDelegation
      && reqProfile === 'companion'
      && reqToolPolicy === 'delegate-only'
      && Boolean(loop && loop.llm && typeof loop.llm.chatRetry === 'function');

    const loopPromise = matchedExternalBackend
      ? Promise.resolve().then(() => runExternalBackendTurn(matchedExternalBackend))
      : (isDelegateOnlyCompanion
        ? Promise.resolve().then(() => runCompanionDelegateTurn())
        : Promise.resolve().then(() => loop.turn(sid, emitUserEvent, turnOpts)));
    // 防止在 abort 抢先返回后底层迟到 reject 引发 UnhandledPromiseRejection
    loopPromise.catch(() => {});

    watchTurnStart({
      sessionId: sid,
      turnId,
      profile: reqProfile,
      origin: opts && opts.origin,
      parentSessionId: opts && opts.parentSessionId,
      subtaskId: opts && opts.subtaskId,
      maxSteps: turnState.maxSteps,
      companionOptions: reqCompanionOptions,
    });
    let watchFinalResult = null;

    try {
      const outcome = await Promise.race([
        loopPromise.then((res) => ({ __aborted: false, res })),
        abortRace,
      ]);

      const durationMs = Date.now() - turnState.startedAt;

      if (outcome.__aborted || abortController.signal.aborted || (outcome.res && outcome.res.aborted)) {
        const why = turnState.abortReason || outcome.reason || (outcome.res && outcome.res.reason) || 'aborted';
        turnState.status = 'aborted';
        writeAbortFrameOnce(turnState, why);
        stats.abortedTurns++;
        if (!turnState.abortedEmitted) {
          emitUserEvent({ kind: 'aborted', sessionId: sid, turnId, step: turnState.steps, maxSteps: turnState.maxSteps, reason: why });
        }
        watchFinalResult = {
          ok: false,
          aborted: true,
          reason: why,
          sessionId: sid,
          turnId,
          runId: turnRunId,
          text: String((outcome.res && outcome.res.text) || ''),
          steps: Number((outcome.res && outcome.res.steps) || turnState.steps),
          maxSteps: turnState.maxSteps,
          durationMs,
          appliedSteers: turnState.appliedSteers.slice(),
        };
        return watchFinalResult;
      }

      const res = outcome.res || {};
      if (res.error) {
        turnState.status = 'failed';
        stats.failedTurns++;
        watchFinalResult = {
          ok: false,
          aborted: false,
          sessionId: sid,
          turnId,
          runId: turnRunId,
          text: String(res.text || ''),
          steps: Number(res.steps) || turnState.steps,
          maxSteps: res.maxSteps !== undefined ? res.maxSteps : turnState.maxSteps,
          durationMs,
          error: String(res.error),
          appliedSteers: turnState.appliedSteers.slice(),
        };
        return watchFinalResult;
      }

      turnState.status = 'done';
      stats.completedTurns++;
      watchFinalResult = {
        ok: true,
        aborted: false,
        sessionId: sid,
        turnId,
        runId: turnRunId,
        text: String(res.text || ''),
        steps: Number(res.steps) || turnState.steps,
        maxSteps: res.maxSteps !== undefined ? res.maxSteps : turnState.maxSteps,
        durationMs,
        appliedSteers: turnState.appliedSteers.slice(),
        ...(res.maxStepsReached ? { maxStepsReached: true, canContinue: res.canContinue !== false } : {}),
        ...(res.safetyCap !== undefined ? { safetyCap: res.safetyCap } : {}),
        ...(res.loopGuardTriggered ? { loopGuardTriggered: true, repeatCount: res.repeatCount, reason: res.reason } : {}),
        ...(res.huanqiBreak ? { huanqiBreak: res.huanqiBreak } : {}),
        ...(res.delegated ? { delegated: res.delegated } : {}),
        ...(res.usage ? { usage: res.usage } : {}),
      };
      return watchFinalResult;
    } catch (err) {
      const durationMs = Date.now() - turnState.startedAt;
      if (abortController.signal.aborted) {
        const why = turnState.abortReason || String(abortController.signal.reason || 'aborted');
        turnState.status = 'aborted';
        writeAbortFrameOnce(turnState, why);
        stats.abortedTurns++;
        emitUserEvent({ kind: 'aborted', sessionId: sid, turnId, reason: why });
        watchFinalResult = {
          ok: false,
          aborted: true,
          reason: why,
          sessionId: sid,
          turnId,
          runId: turnRunId,
          steps: turnState.step,
          durationMs,
          appliedSteers: turnState.appliedSteers.slice(),
        };
        return watchFinalResult;
      }
      const msg = String((err && err.message) || err || '回合执行异常');
      turnState.status = 'failed';
      stats.failedTurns++;
      safeAppendFrame(store, sid, FRAME.ERROR, { message: msg });
      emitUserEvent({ kind: 'error', sessionId: sid, turnId, message: msg });
      watchFinalResult = {
        ok: false,
        aborted: false,
        sessionId: sid,
        runId: turnRunId,
        turnId,
        steps: turnState.step,
        durationMs,
        error: msg,
        appliedSteers: turnState.appliedSteers.slice(),
      };
      return watchFinalResult;
    } finally {
      watchTurnEnd({
        sessionId: sid,
        turnId,
        startedAt: turnState.startedAt,
        endedAt: Date.now(),
        result: watchFinalResult,
        opts,
      });
      if (createdEphemeralRun && turnTaskRunManager?.store) {
        const current = turnTaskRunManager.store.getRun(turnRunId);
        if (current && !['completed', 'failed', 'cancelled'].includes(current.status)) {
          const target = turnState.status === 'done' ? 'completed' : (turnState.status === 'aborted' ? 'cancelled' : 'failed');
          try { turnTaskRunManager.transition(turnRunId, target, { reason: 'ordinary_turn_finished', eventType: 'run.turn_finished' }); } catch { /* RunStore remains the execution record */ }
        }
      }
      if (timeoutTimer) clearTimeout(timeoutTimer);
      if (externalSignalCleanup) {
        externalSignalCleanup();
        externalSignalCleanup = null;
      }
      if (onAbortListener) {
        try { abortController.signal.removeEventListener('abort', onAbortListener); } catch { /* ignore */ }
      }
      // ★ 回合收尾时队列里还剩的纠偏（循环没来得及消费：步数用完、守卫熔断、出错，或不消费纠偏的旧式循环）
      //   不能随回合状态一起静默丢掉：挂回待办队列，下一回合第 1 步照常落盘。
      //   用户主动中止的回合保持原样不转（中止就是不要这一轮了）。
      if (turnState.steerQueue.length && !abortController.signal.aborted) {
        const left = turnState.steerQueue.splice(0);
        let q = pendingSteers.get(sid);
        if (!q) {
          q = [];
          pendingSteers.set(sid, q);
        }
        q.unshift(...left);
        for (const item of left) {
          safeAppendFrame(store, sid, FRAME.EVENT, {
            kind: 'harness-steer-carried',
            turnId,
            steerId: item.id,
            mode: 'queued',
            at: new Date().toISOString(),
          });
        }
        logger('[harness-runtime] 回合结束时还有 ' + left.length + ' 条纠偏未消费，已挂回待办队列 ' + sid.slice(0, 16));
      }
      if (activeTurns.get(sid) === turnState) {
        activeTurns.delete(sid);
        notifyDrainWaitersIfIdle();
        wakeNextTurnWaiter(sid);
      }
      if (disposeRequested && activeTurns.size === 0 && ownedRunStore && runStore) {
        try { runStore.close(); } catch { /* ignore shutdown close errors */ }
        runStore = null;
      }
    }
  }

  function findAncestorIsolatedSecurityContext(sessionId, explicitParentId = null) {
    const queue = [];
    if (sessionId) queue.push(String(sessionId).trim());
    if (explicitParentId) queue.push(String(explicitParentId).trim());
    const seen = new Set();
    let fallbackSec = null;
    while (queue.length > 0) {
      const cur = queue.shift();
      if (!cur || seen.has(cur)) continue;
      seen.add(cur);
      const sec = sessionSecurityContexts.get(cur) || activeTurns.get(cur)?.securityContext || null;
      if (sec) {
        if (isIsolatedSecurityContext(sec)) return sec;
        if (!fallbackSec) fallbackSec = sec;
      }
      if (SOCIAL_SESSION_PREFIX_RE.test(cur)) {
        return resolveTurnSecurityContext({ sessionId: cur, turnOpts: {} });
      }
      const subId = subtaskBySession.get(cur);
      if (subId) {
        const rec = subtasks.get(subId);
        if (rec) {
          if (rec.securityContext && isIsolatedSecurityContext(rec.securityContext)) {
            return rec.securityContext;
          }
          if (rec.parentSessionId) queue.push(String(rec.parentSessionId).trim());
        }
      }
      const active = activeTurns.get(cur);
      if (active && active.parentSessionId) {
        queue.push(String(active.parentSessionId).trim());
      }
    }
    return fallbackSec;
  }

  function computeDepth(parentSessionId) {
    let depth = 0;
    let cur = parentSessionId ? String(parentSessionId) : '';
    const seen = new Set();
    while (cur && !seen.has(cur)) {
      seen.add(cur);
      const subId = subtaskBySession.get(cur);
      if (!subId) break;
      const rec = subtasks.get(subId);
      if (!rec) break;
      depth++;
      cur = rec.parentSessionId || '';
    }
    return depth;
  }

  function snapshotSubtask(rec) {
    return {
      id: rec.id,
      parentSessionId: rec.parentSessionId,
      sessionId: rec.sessionId,
      depth: rec.depth,
      task: rec.task,
      status: rec.status,
      createdAt: rec.createdAt,
      startedAt: rec.startedAt,
      finishedAt: rec.finishedAt,
      durationMs: rec.status === 'running' ? (Date.now() - rec.startedAtMs) : rec.durationMs,
      steps: rec.steps,
      steerCount: Number(rec.steerCount) || 0,
      turnSummaries: Array.isArray(rec.turnSummaries) ? rec.turnSummaries.slice() : [],
      summary: rec.summary,
      error: rec.error,
      abortReason: rec.abortReason,
    };
  }

  /**
   * 派生独立子会话任务并纳入父子委派树追踪。
   */
  function spawnSubtask({
    parentSessionId = 'root',
    task,
    brief = '',
    sessionId = null,
    background = false,
    onEvent = null,
    timeoutMs = 0,
    maxSteps = undefined,
    cwd = process.cwd(),
    systemContext = '',
    llmCall = null,
    channel = undefined,
    sourceChannel = undefined,
    origin = undefined,
    identityDomain = undefined,
    domain = undefined,
    sourceTrust = undefined,
    isExternal = undefined,
    readonly = undefined,
    preset = undefined,
    tools: suppliedTools = undefined,
  } = {}) {
    const taskText = String(task || '').trim();
    if (!taskText) throw new Error('spawnSubtask 需要非空 task');
    const parentSid = String(parentSessionId || 'root').trim();
    const depth = computeDepth(parentSid) + 1;
    if (depth > maxSubtaskDepth) {
      throw new Error('子会话委派嵌套超过深度上限 ' + maxSubtaskDepth + '（防止无限递归）');
    }

    let childSid;
    if (store && typeof store.create === 'function') {
      const header = store.create(cwd, null, sessionId ? { id: String(sessionId) } : undefined);
      childSid = header && header.id ? String(header.id) : makeId('sub');
    } else {
      childSid = sessionId ? String(sessionId) : makeId('sub');
    }

    const ancestorSec = findAncestorIsolatedSecurityContext(parentSid, null);
    const childSecurityContext = resolveTurnSecurityContext({
      sessionId: childSid,
      turnOpts: {
        parentSessionId: parentSid,
        ...(ancestorSec ? {
          channel: ancestorSec.channel,
          sourceChannel: ancestorSec.sourceChannel,
          ...(ancestorSec.origin ? { origin: ancestorSec.origin } : {}),
          identityDomain: ancestorSec.identityDomain,
          domain: ancestorSec.domain,
          sourceTrust: ancestorSec.sourceTrust,
          isExternal: ancestorSec.isExternal,
          ...(ancestorSec.readonly ? { readonly: true } : {}),
        } : {}),
        ...(channel !== undefined ? { channel } : {}),
        ...(sourceChannel !== undefined ? { sourceChannel } : {}),
        ...(origin !== undefined ? { origin } : {}),
        ...(identityDomain !== undefined ? { identityDomain } : {}),
        ...(domain !== undefined ? { domain } : {}),
        ...(sourceTrust !== undefined ? { sourceTrust } : {}),
        ...(isExternal !== undefined ? { isExternal } : {}),
        ...(readonly === true ? { readonly: true } : {}),
        ...(ancestorSec && isIsolatedSecurityContext(ancestorSec) ? {
          identityDomain: 'social_isolated',
          domain: 'social_isolated',
          sourceTrust: 'untrusted',
          isExternal: true,
          channel: ancestorSec.channel || 'qq',
          sourceChannel: ancestorSec.sourceChannel || ancestorSec.channel || 'qq',
          ...(ancestorSec.origin ? { origin: ancestorSec.origin } : {}),
          ...(ancestorSec.readonly ? { readonly: true } : {}),
        } : {}),
      },
      preset: (preset && typeof preset === 'object') ? preset : null,
    });
    // 立即同步登记子会话权威安全上下文与受限工具视图，保障并发/N跳孙子会话零窗口继承
    rememberSessionSecurityContext(childSid, childSecurityContext);
    const inheritedTools = (suppliedTools && typeof suppliedTools.execute === 'function')
      ? suppliedTools
      : (sessionToolViews.get(parentSid) || null);
    if (inheritedTools) {
      rememberSessionToolView(childSid, inheritedTools);
    }

    const subtaskId = makeId('subtask');
    const nowMs = Date.now();
    const nowIso = new Date(nowMs).toISOString();
    const briefText = String(brief || '').trim();
    const promptText = (briefText ? '【背景 / 约束】\n' + briefText + '\n\n【子任务】\n' : '') + taskText;

    const spawnFrame = safeAppendFrame(store, childSid, FRAME.EVENT, {
      kind: 'subtask-spawn',
      subtaskId,
      parentSessionId: parentSid,
      depth,
      at: nowIso,
    });
    const spawnMinSeq = spawnFrame && Number.isFinite(spawnFrame.seq) ? spawnFrame.seq : 0;
    safeAppendFrame(store, childSid, FRAME.USER, { text: promptText });

    const rec = {
      id: subtaskId,
      parentSessionId: parentSid,
      sessionId: childSid,
      depth,
      task: taskText.slice(0, 240),
      securityContext: childSecurityContext,
      status: 'running',
      createdAt: nowIso,
      createdAtMs: nowMs,
      startedAt: nowIso,
      startedAtMs: nowMs,
      finishedAt: null,
      finishedAtMs: null,
      durationMs: null,
      steps: 0,
      steerCount: 0,
      turnSummaries: [],
      summary: null,
      error: null,
      abortReason: null,
    };

    const capturedEventTexts = [];
    const wrappedSubtaskOnEvent = (ev) => {
      if (ev && typeof ev === 'object') {
        const k = String(ev.kind || ev.type || '');
        if ((k === 'assistant' || k === 'turn_output' || k === 'step_output' || k === 'step_text') && typeof ev.text === 'string' && ev.text.trim()) {
          capturedEventTexts.push(ev.text.trim());
        }
      }
      if (typeof onEvent === 'function') {
        try { onEvent(ev); } catch {}
      }
    };

    subtasks.set(subtaskId, rec);
    subtaskBySession.set(childSid, subtaskId);
    if (!childrenByParent.has(parentSid)) childrenByParent.set(parentSid, new Set());
    childrenByParent.get(parentSid).add(subtaskId);
    stats.totalSubtasks++;

    const execPromise = runTurn(childSid, null, {
      parentSessionId: parentSid,
      subtaskId,
      onEvent: wrappedSubtaskOnEvent,
      timeoutMs,
      ...(maxSteps !== undefined ? { maxSteps } : {}),
      systemContext,
      llmCall,
      channel: childSecurityContext.channel,
      sourceChannel: childSecurityContext.sourceChannel,
      ...(childSecurityContext.origin ? { origin: childSecurityContext.origin } : {}),
      identityDomain: childSecurityContext.identityDomain,
      domain: childSecurityContext.domain,
      sourceTrust: childSecurityContext.sourceTrust,
      isExternal: childSecurityContext.isExternal,
      ...(childSecurityContext.readonly ? { readonly: true } : {}),
      ...(preset && typeof preset === 'object' ? { preset } : {}),
      ...(inheritedTools ? { tools: inheritedTools } : {}),
    }).then((turnRes) => {
      const endMs = Date.now();
      rec.finishedAtMs = endMs;
      rec.finishedAt = new Date(endMs).toISOString();
      rec.durationMs = endMs - rec.startedAtMs;
      rec.steps = Number(turnRes && turnRes.steps) || 0;
      rec.steerCount = Array.isArray(turnRes && turnRes.appliedSteers) ? turnRes.appliedSteers.length : 0;

      const collectedTurns = collectSubtaskTurnSummaries({
        store,
        sessionId: childSid,
        minSeq: spawnMinSeq,
        finalText: turnRes && turnRes.text ? String(turnRes.text) : '',
        eventTexts: capturedEventTexts,
        turnRes,
      });
      rec.turnSummaries = collectedTurns;

      if (turnRes && turnRes.aborted) {
        rec.status = 'aborted';
        rec.abortReason = turnRes.reason || 'aborted';
        if (collectedTurns.length > 0) {
          rec.summary = composeSubtaskSummary(collectedTurns, MAX_SUMMARY_CHARS);
        }
      } else if (turnRes && turnRes.ok) {
        rec.status = 'done';
        rec.summary = composeSubtaskSummary(collectedTurns, MAX_SUMMARY_CHARS);
      } else {
        rec.status = 'failed';
        rec.error = String((turnRes && turnRes.error) || '子任务执行失败').slice(0, 300);
        if (collectedTurns.length > 0) {
          rec.summary = composeSubtaskSummary(collectedTurns, MAX_SUMMARY_CHARS);
        }
      }

      try { deliverSubtaskReportToParent(rec); } catch (deliverErr) { logger('[session-runtime] 子任务结果回报异常（忽略）：' + String((deliverErr && deliverErr.message) || deliverErr)); }

      safeAppendFrame(store, parentSid, FRAME.EVENT, {
        kind: 'subtask-finish',
        subtaskId,
        childSessionId: childSid,
        status: rec.status,
        durationMs: rec.durationMs,
        at: rec.finishedAt,
      });

      pruneOldSubtasks();
      return {
        ok: rec.status === 'done',
        aborted: rec.status === 'aborted',
        ...snapshotSubtask(rec),
      };
    });

    if (background === true) {
      return {
        ok: true,
        subtaskId,
        sessionId: childSid,
        parentSessionId: parentSid,
        depth,
        status: 'running',
        promise: execPromise,
      };
    }

    return execPromise;
  }

  function buildSubtaskTree(parentSid) {
    const ids = childrenByParent.get(parentSid);
    if (!ids || !ids.size) return [];
    const nodes = [];
    for (const id of ids) {
      const rec = subtasks.get(id);
      if (!rec) continue;
      nodes.push({
        ...snapshotSubtask(rec),
        children: buildSubtaskTree(rec.sessionId),
      });
    }
    return nodes;
  }

  function findSubtaskRecordForComm(idOrSessionId) {
    const key = String(idOrSessionId || '').trim();
    if (!key) return null;
    try {
      for (const rec of subtasks.values()) {
        if (rec && (rec.id === key || rec.sessionId === key)) return rec;
      }
    } catch {}
    try {
      const listed = listSubtasks();
      const arr = Array.isArray(listed) ? listed : (listed && Array.isArray(listed.subtasks) ? listed.subtasks : []);
      return arr.find((s) => s && (s.id === key || s.sessionId === key)) || null;
    } catch { return null; }
  }

  function getSubtaskOutput(idOrSessionId, opts = {}) {
    const rec = findSubtaskRecordForComm(idOrSessionId);
    if (!rec) return { ok: false, error: '未找到子任务: ' + String(idOrSessionId || '') };
    const childSid = rec.sessionId;
    let texts = [];
    try { texts = readAssistantTextsFromStore(store, childSid, Number(rec.spawnMinSeq) || 0) || []; } catch {}
    const maxChars = Number(opts.maxChars) > 0 ? Number(opts.maxChars) : 12000;
    const joined = texts.join('\n\n---\n\n');
    return {
      ok: true,
      id: rec.id,
      sessionId: childSid,
      parentSessionId: rec.parentSessionId,
      status: rec.status,
      task: rec.task,
      summary: rec.summary || '',
      error: rec.error || null,
      abortReason: rec.abortReason || null,
      turnSummaries: Array.isArray(rec.turnSummaries) ? rec.turnSummaries : [],
      textCount: texts.length,
      outputText: joined.length > maxChars ? ('...（前文截断）\n' + joined.slice(-maxChars)) : joined,
      running: activeTurns.has(childSid),
    };
  }

  function followupSession(sessionId, text, opts = {}) {
    const sid = String(sessionId || '').trim();
    const input = String(text || '').trim();
    if (!sid || !input) return { ok: false, error: 'followupSession 需要非空 sessionId 与 text' };
    if (draining) return { ok: false, error: '核心正在排空重启，暂不能发起新回合', code: 'RUNTIME_DRAINING' };
    if (activeTurns.has(sid)) {
      return steer(sid, input, { source: opts.source || 'harness-followup' });
    }
    setImmediate(() => {
      Promise.resolve()
        .then(() => runTurn(sid, input, { persistModelConfig: false }))
        .then(() => logger('[harness-runtime] followup 回合完成 ' + sid.slice(0, 16)))
        .catch((e) => logger('[harness-runtime] followup 回合失败：' + String((e && e.message) || e)));
    });
    return { ok: true, mode: 'started', sessionId: sid };
  }

  function deliverSubtaskReportToParent(rec) {
    if (!rec || !rec.parentSessionId || rec.parentSessionId === rec.sessionId) return;
    const parentSid = rec.parentSessionId;
    let texts = [];
    try { texts = readAssistantTextsFromStore(store, rec.sessionId, Number(rec.spawnMinSeq) || 0) || []; } catch {}
    const tailText = texts.length ? texts.slice(-3).join('\n\n') : '';
    const msg = buildSubtaskReportMessage(rec, {
      summaryText: String(rec.summary || '').trim(),
      fallbackText: tailText,
      maxChars: 6000,
    });
    const isParentRunning = activeTurns.has(parentSid);
    if (isParentRunning) {
      try { steer(parentSid, msg, { source: 'subtask-report' }); } catch (e) {
        logger('[session-runtime] 子任务结果注入父会话 steer 失败：' + String((e && e.message) || e));
      }
    } else if (!draining) {
      setImmediate(() => {
        Promise.resolve()
          .then(() => runTurn(parentSid, msg, { persistModelConfig: false }))
          .catch((e) => logger('[session-runtime] 子任务结果拉起父会话回合失败：' + String((e && e.message) || e)));
      });
    }
  }

  function listSessionModelConfigs() {
    try {
      return Object.fromEntries(sessionModelConfigs.entries());
    } catch {
      return {};
    }
  }

  function clearSessionModelConfig(sessionId) {
    const sid = String(sessionId || '').trim();
    if (!sid) return { ok: false, error: '需要非空 sessionId' };
    const removed = sessionModelConfigs.delete(sid);
    if (removed) {
      persistSessionModelConfigs();
      if (loop && typeof loop.setSessionModelConfig === 'function') {
        try { loop.setSessionModelConfig(sid, null); } catch { /* ignore */ }
      }
    } else if (sessionModelConfigFile && !readonlyEnabled()) {
      try {
        if (fs.existsSync(sessionModelConfigFile)) {
          const disk = JSON.parse(fs.readFileSync(sessionModelConfigFile, 'utf8') || '{}') || {};
          if (Object.prototype.hasOwnProperty.call(disk, sid)) {
            delete disk[sid];
            const tmp = `${sessionModelConfigFile}.clear.${process.pid}.tmp`;
            fs.writeFileSync(tmp, JSON.stringify(disk, null, 2), 'utf8');
            fs.renameSync(tmp, sessionModelConfigFile);
          }
        }
      } catch { /* ignore */ }
    }
    return { ok: true, sessionId: sid, removed };
  }

  function listSubtasks({ parentSessionId = null, status = null, includeTree = false } = {}) {
    let items = [...subtasks.values()];
    if (parentSessionId) {
      const want = String(parentSessionId);
      items = items.filter((r) => r.parentSessionId === want);
    }
    if (status) {
      const st = String(status);
      items = items.filter((r) => r.status === st);
    }
    items.sort((a, b) => b.createdAtMs - a.createdAtMs);
    const list = items.map(snapshotSubtask);

    if (!includeTree) return list;

    const roots = parentSessionId
      ? buildSubtaskTree(String(parentSessionId))
      : [...childrenByParent.keys()]
        .filter((pid) => !subtaskBySession.has(pid))
        .flatMap((pid) => buildSubtaskTree(pid));

    return { items: list, tree: roots };
  }

  function getSubtask(idOrSessionId) {
    const key = String(idOrSessionId || '').trim();
    if (!key) return null;
    const direct = subtasks.get(key);
    if (direct) return snapshotSubtask(direct);
    const bySid = subtaskBySession.get(key);
    return bySid && subtasks.has(bySid) ? snapshotSubtask(subtasks.get(bySid)) : null;
  }

  /**
   * 汇总指定会话的完整引擎状态快照：
   * 六槽位实时 token 分布、服务端与前缀缓存命中率、当前模型与思考强度、活跃子任务树。
   */
  function getSessionEngineSnapshot(sessionId) {
    const sid = String(sessionId || '').trim();
    const activeTurn = sid ? activeTurns.get(sid) || null : null;
    const modelConfig = getSessionModelConfig(sid);
    const rawLoopSnap = (loop && typeof loop.getSessionEngineSnapshot === 'function')
      ? loop.getSessionEngineSnapshot(sid)
      : null;
    const hasSampledSnap = (s) => Boolean(
      s && (
        s.at
        || s.updatedAt
        || Number(s.step) > 0
        || s.usage
        || Number(s.totalContextTokens) > 0
        || s.prefixHash
      )
    );
    const loopSnap = hasSampledSnap(rawLoopSnap) ? rawLoopSnap : null;
    const tele = (activeTurn && activeTurn.lastCacheTelemetry)
      || (sid ? sessionTelemetry.get(sid) : null)
      || loopSnap
      || null;
    const hasTelemetry = tele != null || loopSnap != null;

    const rawSlots = hasTelemetry
      ? ((tele && tele.sixSlotBreakdown) || (loopSnap && loopSnap.sixSlotBreakdown) || null)
      : null;

    const usage = hasTelemetry
      ? ((tele && tele.usage) || (loopSnap && loopSnap.usage) || null)
      : null;
    const tree = sid ? buildSubtaskTree(sid) : [];
    const subtaskCounts = { total: 0, running: 0, done: 0, aborted: 0, failed: 0 };
    const countTree = (nodes) => {
      for (const n of nodes || []) {
        subtaskCounts.total++;
        if (Object.prototype.hasOwnProperty.call(subtaskCounts, n.status)) {
          subtaskCounts[n.status]++;
        }
        if (Array.isArray(n.children) && n.children.length) countTree(n.children);
      }
    };
    countTree(tree);

    const latestManifest = (tele && tele.latestManifest)
      || (loopSnap && loopSnap.latestManifest)
      || (sid ? getLatestCompileManifest(store, sid) : null);
    const focusState = (tele && tele.focusState)
      || (loopSnap && loopSnap.focusState)
      || (sid ? loadFocusState(store, sid) : null);
    const ccpSegments = hasTelemetry
      ? ((tele && tele.ccpSegments) || (loopSnap && loopSnap.ccpSegments) || null)
      : null;

    return {
      ok: true,
      sessionId: sid,
      active: Boolean(activeTurn),
      turn: activeTurn
        ? {
            turnId: activeTurn.turnId,
            status: activeTurn.status,
            step: activeTurn.step,
            steps: activeTurn.steps,
            maxSteps: activeTurn.maxSteps,
            managedBy: activeTurn.managedBy || null,
            origin: activeTurn.origin || null,
            elapsedMs: Date.now() - activeTurn.startedAt,
          }
        : null,
      modelConfig,
      preset: getSessionPreset(sid),
      ccpVersion: CCP_VERSION,
      ...(ccpSegments ? { ccpSegments } : {}),
      // ★ P0-2：无真实采样时如实返回 null，绝不捏造全 0 遥测与假「缓存 0% · 锁定」
      sixSlotBreakdown: rawSlots
        ? {
            persona: Number(rawSlots.persona) || 0,
            manual: Number(rawSlots.manual) || 0,
            index: Number(rawSlots.index) || 0,
            history: Number(rawSlots.history) || 0,
            material: Number(rawSlots.material) || 0,
            input: Number(rawSlots.input) || 0,
          }
        : null,
      sixSlots: hasTelemetry ? ((tele && tele.sixSlots) || (loopSnap && loopSnap.sixSlots) || null) : null,
      dsbDecisionSummary: hasTelemetry
        ? ((tele && tele.dsbDecisionSummary) || (loopSnap && loopSnap.dsbDecisionSummary) || null)
        : null,
      watchdog: hasTelemetry ? ((tele && tele.watchdog) || (loopSnap && loopSnap.watchdog) || null) : null,
      cache: hasTelemetry
        ? {
            prefixCacheMode: (tele && tele.prefixCacheMode) || 'cache-aware-turn-fold',
            prefixStable: tele && tele.prefixStable !== undefined ? Boolean(tele.prefixStable) : true,
            prefixMatchTokens: Number(tele && tele.prefixMatchTokens) || 0,
            prefixMatchRatio: Number(tele && tele.prefixMatchRatio) || 0,
            currPrefixRatio: Number(tele && tele.currPrefixRatio) || 0,
            breakReason: (tele && tele.breakReason) || null,
            prefixHash: (tele && tele.prefixHash) || null,
            systemPrefixHash: (tele && tele.systemPrefixHash) || null,
            toolsHash: (tele && tele.toolsHash) || null,
            totalContextTokens: Number(tele && tele.totalContextTokens) || 0,
            budgetTokens: Number(tele && tele.budgetTokens) || 40000,
            watermarkRatio: Number(tele && tele.watermarkRatio) || 0,
            inputTokens: usage ? (usage.inputTokens ?? null) : null,
            outputTokens: usage ? (usage.outputTokens ?? null) : null,
            cacheReadTokens: usage ? (usage.cacheReadTokens ?? 0) : 0,
            cacheWriteTokens: usage ? (usage.cacheWriteTokens ?? 0) : 0,
            cacheMissTokens: usage ? (usage.cacheMissTokens ?? null) : null,
            cacheHitRatio: usage ? (usage.cacheHitRatio ?? 0) : null,
            // 最近一次请求的包尾（只有大小与分段 id，不含内容）；prefix* 指纹只覆盖正文
            runtimeTail: (tele && tele.runtimeTail) || null,
          }
        : null,
      ...(latestManifest ? { latestManifest } : {}),
      ...(focusState ? { focusState } : {}),
      subtasks: tree,
      subtaskCounts,
      updatedAt: (tele && (tele.at || tele.updatedAt)) || modelConfig.updatedAt || null,
    };
  }

  function getFocusState(sessionId) {
    const sid = typeof sessionId === 'string' ? sessionId.trim() : '';
    if (!sid) return { ok: false, error: '缺少 sessionId' };
    if (!isValidSessionId(sid)) return { ok: false, code: 'INVALID_SESSION_ID', error: '非法的 sessionId' };
    const st = (loop && typeof loop.getFocusState === 'function')
      ? loop.getFocusState(sid)
      : loadFocusState(store, sid);
    const rendered = renderFocusState(st);
    return {
      ok: true,
      sessionId: sid,
      focus: st,
      rendered: rendered.text,
      renderedTokens: rendered.tokens,
      pinnedCount: rendered.pinnedCount,
    };
  }

  function updateFocusState(sessionId, patch = {}) {
    const sid = typeof sessionId === 'string' ? sessionId.trim() : '';
    if (!sid) return { ok: false, error: '缺少 sessionId' };
    if (!isValidSessionId(sid)) return { ok: false, code: 'INVALID_SESSION_ID', error: '非法的 sessionId' };
    if (readonlyEnabled()) {
      return { ok: false, status: 'rejected', code: 'SOUL_READONLY', error: '只读模式禁止修改 FocusState' };
    }
    const workspaceRoot = (loop && loop.config && loop.config.workspaceRoot) || '';
    const cur = loadFocusState(store, sid);
    const next = patchFocusState(cur, patch, { workspaceRoot });
    const saved = saveFocusState(store, sid, next, { readonly: false });
    const rendered = renderFocusState(saved.state);
    return {
      ok: saved.ok !== false,
      sessionId: sid,
      persisted: Boolean(saved.persisted),
      focus: saved.state,
      rendered: rendered.text,
      renderedTokens: rendered.tokens,
    };
  }

  function pinFocusItem(sessionId, opts = {}) {
    const sid = typeof sessionId === 'string' ? sessionId.trim() : '';
    if (!sid) return { ok: false, error: '缺少 sessionId' };
    if (!isValidSessionId(sid)) return { ok: false, code: 'INVALID_SESSION_ID', error: '非法的 sessionId' };
    if (readonlyEnabled()) {
      return { ok: false, status: 'rejected', code: 'SOUL_READONLY', error: '只读模式禁止置顶 FocusState 项' };
    }
    const workspaceRoot = (loop && loop.config && loop.config.workspaceRoot) || '';
    const cur = loadFocusState(store, sid);
    const res = applyPinToFocusState(cur, { ...opts, workspaceRoot });
    if (!res.ok) return res;
    const saved = saveFocusState(store, sid, res.state, { readonly: false });
    const rendered = renderFocusState(saved.state);
    return {
      ok: true,
      sessionId: sid,
      pinId: res.pinId,
      kind: res.kind,
      persisted: Boolean(saved.persisted),
      focus: saved.state,
      rendered: rendered.text,
      renderedTokens: rendered.tokens,
    };
  }

  function unpinFocusItem(sessionId, pinId) {
    const sid = typeof sessionId === 'string' ? sessionId.trim() : '';
    if (!sid) return { ok: false, error: '缺少 sessionId' };
    if (!isValidSessionId(sid)) return { ok: false, code: 'INVALID_SESSION_ID', error: '非法的 sessionId' };
    if (readonlyEnabled()) {
      return { ok: false, status: 'rejected', code: 'SOUL_READONLY', error: '只读模式禁止取消置顶 FocusState 项' };
    }
    const cur = loadFocusState(store, sid);
    const res = removePinFromFocusState(cur, pinId);
    if (!res.ok) return res;
    const saved = saveFocusState(store, sid, res.state, { readonly: false });
    const rendered = renderFocusState(saved.state);
    return {
      ok: true,
      sessionId: sid,
      removedId: res.removedId,
      persisted: Boolean(saved.persisted),
      focus: saved.state,
      rendered: rendered.text,
      renderedTokens: rendered.tokens,
    };
  }

  function listCompileManifests(sessionId, { limit = 20 } = {}) {
    const sid = typeof sessionId === 'string' ? sessionId.trim() : '';
    if (!sid) return { ok: false, error: '缺少 sessionId', manifests: [] };
    if (!isValidSessionId(sid)) return { ok: false, code: 'INVALID_SESSION_ID', error: '非法的 sessionId', manifests: [] };
    const items = listSessionCompileManifests(store, sid, { limit });
    return {
      ok: true,
      sessionId: sid,
      count: items.length,
      manifests: items,
    };
  }

  function view() {
    const now = Date.now();
    const activeList = [...activeTurns.values()].map((t) => ({
      turnId: t.turnId,
      sessionId: t.sessionId,
      managedBy: t.managedBy || null,
      origin: t.origin || null,
      parentSessionId: t.parentSessionId,
      subtaskId: t.subtaskId,
      status: t.status,
      startedAt: t.startedAtIso,
      elapsedMs: now - t.startedAt,
      step: t.step,
      steps: t.steps,
      maxSteps: t.maxSteps,
      provider: t.provider || null,
      model: t.model || null,
      reasoningEffort: t.reasoningEffort || null,
      prefixStable: t.lastCacheTelemetry ? Boolean(t.lastCacheTelemetry.prefixStable) : null,
      cacheHitRatio: t.lastCacheTelemetry && t.lastCacheTelemetry.usage ? t.lastCacheTelemetry.usage.cacheHitRatio : null,
      pendingSteersCount: t.steerQueue.length,
      appliedSteersCount: t.appliedSteers.length,
      eventsCount: t.eventsCount,
      lastEventKind: t.lastEventKind,
    }));

    const subSummary = { total: subtasks.size, running: 0, done: 0, aborted: 0, failed: 0 };
    for (const r of subtasks.values()) {
      if (Object.prototype.hasOwnProperty.call(subSummary, r.status)) {
        subSummary[r.status]++;
      }
    }

    const recentSubtasks = listSubtasks().slice(0, 50);

    return {
      ok: true,
      activeCount: activeList.length,
      activeTurns: activeList,
      pendingSteerSessions: [...pendingSteers.entries()].map(([sid, q]) => ({
        sessionId: sid,
        queueDepth: q.length,
      })),
      subtasks: {
        ...subSummary,
        recent: recentSubtasks,
      },
      mcp: mcpHub && typeof mcpHub.view === 'function' ? mcpHub.view() : null,
      externalBackends: listTurnBackends(),
      defaultPermissionMode: getDefaultPermissionMode(),
      permissionModes: PERMISSION_MODE_META,
      toolCount: tools && tools.tools ? tools.tools.size : 0,
      stats: { ...stats },
    };
  }

  function getDrainReadiness() {
    const now = Date.now();
    const runningTurns = [...activeTurns.values()].map((t) => ({
      sessionId: t.sessionId,
      turnId: t.turnId,
      subtaskId: t.subtaskId,
      elapsedMs: now - t.startedAt,
      step: t.step,
      maxSteps: t.maxSteps,
    }));
    let runningSubtasksCount = 0;
    for (const r of subtasks.values()) {
      if (r.status === 'running') runningSubtasksCount++;
    }
    const ready = runningTurns.length === 0 && runningSubtasksCount === 0;
    return {
      ok: true,
      ready,
      draining,
      drainReason,
      drainStartedAt,
      uptimeMs: now - startedAtMs,
      activeTurnsCount: runningTurns.length,
      activeTurns: runningTurns,
      runningSubtasksCount,
      pendingSteerSessionsCount: pendingSteers.size,
      recommendation: ready
        ? '当前无活跃回合与运行中子任务，可安全执行核心重启或热更。'
        : `当前仍有 ${runningTurns.length} 个活跃回合 / ${runningSubtasksCount} 个运行中子任务，请先执行排空（drainForRestart）再重启。`,
    };
  }

  async function drainForRestart({
    timeoutMs = 15000,
    abortAfterTimeout = false,
    reason = 'core_restart_drain',
  } = {}) {
    const started = Date.now();
    const capMs = Number.isFinite(Number(timeoutMs)) ? Math.max(0, Math.min(Number(timeoutMs), 300000)) : 15000;
    draining = true;
    drainReason = String(reason || 'core_restart_drain');
    drainStartedAt = new Date(started).toISOString();

    if (activeTurns.size > 0 && capMs > 0) {
      await new Promise((resolve) => {
        let settled = false;
        const done = () => {
          if (settled) return;
          settled = true;
          drainWaiters.delete(done);
          clearTimeout(timer);
          resolve();
        };
        const timer = setTimeout(done, capMs);
        if (typeof timer.unref === 'function') timer.unref();
        drainWaiters.add(done);
        if (activeTurns.size === 0) done();
      });
    }

    let abortedCount = 0;
    if (activeTurns.size > 0 && abortAfterTimeout === true) {
      const ids = [...activeTurns.keys()];
      for (const sid of ids) {
        const res = abort(sid, drainReason, { cascade: true });
        if (res && res.aborted) abortedCount++;
      }
      if (activeTurns.size > 0) {
        await new Promise((resolve) => {
          let settled = false;
          const done = () => {
            if (settled) return;
            settled = true;
            drainWaiters.delete(done);
            clearTimeout(timer);
            resolve();
          };
          const timer = setTimeout(done, Math.min(500, Math.max(50, capMs)));
          if (typeof timer.unref === 'function') timer.unref();
          drainWaiters.add(done);
          if (activeTurns.size === 0) done();
        });
      }
    }

    const readiness = getDrainReadiness();
    return {
      ok: readiness.ready,
      drained: readiness.ready,
      timedOut: !readiness.ready,
      abortedCount,
      waitedMs: Date.now() - started,
      remainingTurns: readiness.activeTurns,
      readiness,
    };
  }

  function cancelDrain() {
    const wasDraining = draining;
    draining = false;
    drainReason = null;
    drainStartedAt = null;
    return { ok: true, wasDraining, draining: false };
  }

  function dispose(reason = 'runtime_shutdown') {
    disposeRequested = true;
    for (const [sid, q] of [...pendingTurnQueues.entries()]) {
      pendingTurnQueues.delete(sid);
      for (const w of q) {
        try { w.cleanup(); } catch {}
        try { w.resolve({ ok: false, aborted: true, reason: String(reason || 'runtime_shutdown') }); } catch {}
      }
    }
    reservedTurnSids.clear();
    const ids = [...activeTurns.keys()];
    for (const sid of ids) {
      abort(sid, reason);
    }
    pendingSteers.clear();
    if (ids.length === 0 && ownedRunStore && runStore) {
      try { runStore.close(); } catch { /* ignore shutdown close errors */ }
      runStore = null;
    }
    return { ok: true, abortedCount: ids.length };
  }

  async function resumeSession({ sessionId = '', runId = '', ...resumeOptions } = {}) {
    if (!runStore) return { ok: false, status: 'blocked', code: 'RUN_STORE_UNAVAILABLE' };
    let targetRunId = String(runId || '').trim();
    if (!targetRunId) {
      const sid = String(sessionId || '').trim();
      if (!sid) return { ok: false, status: 'blocked', code: 'SESSION_OR_RUN_REQUIRED' };
      const runs = runStore.listRuns({ sessionId: sid }).filter((run) => !['completed', 'failed', 'cancelled'].includes(run.status));
      targetRunId = runs[0]?.runId || '';
    }
    if (!targetRunId) return { ok: false, status: 'blocked', code: 'RUN_NOT_FOUND' };
    return sessionBranchStore.resume(targetRunId, resumeOptions);
  }

  function createSideSession(spec = {}) {
    const branch = sessionBranchStore.createSide(spec);
    pendingSteers.delete(branch.sessionId);
    setSessionModelConfig(branch.sessionId, { permissionMode: 'plan' });
    return branch;
  }

  return {
    activeTurns,
    // ★ 提示音挂钩：对外的回合结束后通知一次（完成 / 停下待处理）；内部子任务直接调未包装的 runTurn，不响
    runTurn: withTurnNotify(runTurn),
    steer,
    consumeSteers,
    abort,
    spawnSubtask,
    listSubtasks,
    getSubtask,
    setSessionModelConfig,
    listSessionModelConfigs,
    clearSessionModelConfig,
    getSubtaskOutput,
    followupSession,
    getSessionModelConfig,
    getDefaultPermissionMode,
    permissionModes: PERMISSION_MODE_META,
    registerTurnBackend,
    listTurnBackends,
    listExternalModels,
    findTurnBackend,
    listPresets,
    getPreset,
    upsertPreset,
    deletePreset,
    setSessionPreset,
    getSessionPreset,
    getSessionEngineSnapshot,
    getSessionSecurityContext: (sid) => {
      const key = String(sid || '').trim();
      return key ? (sessionSecurityContexts.get(key) || null) : null;
    },
    isSessionIsolated: (sid) => {
      const key = String(sid || '').trim();
      if (!key) return false;
      return isIsolatedSecurityContext(sessionSecurityContexts.get(key));
    },
    runStore,
    taskRunManager,
    promptTraceStore,
    sessionBranchStore,
    createSideSession,
    resumeRun: sessionBranchStore.resume,
    resumeSession,
    getPromptTrace: (sessionId, options) => promptTraceStore.query(sessionId, options),
    getFocusState,
    updateFocusState,
    pinFocusItem,
    unpinFocusItem,
    listCompileManifests,
    getQueueTelemetry,
    getCacheStats: () => ({
      activeTurns: activeTurns.size,
      pendingQueueDepth: countGlobalPendingQueueDepth(),
      pendingSteers: pendingSteers.size,
      subtasks: subtasks.size,
      sessionTelemetry: sessionTelemetry.size,
      sessionPermissionGrants: sessionPermissionGrants.size,
      sessionToolViews: sessionToolViews.size,
      sessionSecurityContexts: sessionSecurityContexts.size,
      limits: {
        subtasks: MAX_SUBTASKS_RETAINED,
        sessionTelemetry: MAX_SESSION_TELEMETRY,
        sessionPermissionGrants: MAX_SESSION_PERMISSION_GRANTS,
        pendingSteerSessions: MAX_PENDING_STEER_SESSIONS,
        sessionToolViews: MAX_SESSION_TOOL_VIEWS,
        nonIsolatedSecurityContexts: MAX_NON_ISOLATED_SECURITY_CONTEXTS,
        isolatedSecurityContexts: MAX_ISOLATED_SECURITY_CONTEXTS,
        maxQueueDepthPerSession: defaultMaxQueueDepthPerSession,
        maxGlobalQueueDepth: defaultMaxGlobalQueueDepth,
        maxQueueWaitMs: defaultMaxQueueWaitMs,
      },
    }),
    view,
    getDrainReadiness,
    drainForRestart,
    cancelDrain,
    dispose,
  };
}

export default {
  createHarnessRuntime,
};
