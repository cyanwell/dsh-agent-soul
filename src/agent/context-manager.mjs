// src/agent/context-manager.mjs —— 内嵌 Harness 六槽位上下文管理与检查点压缩引擎
//
// ★ 设计融合：
//   1. 严格按变化频率升序的「六槽位」结构（最大化 Prompt Cache 前缀命中率）：
//        ① persona  ：SELF / 人格与长期约定（几乎不变，永不剪裁）
//        ② manual   ：基础行为协议与工具说明书（随工具集慢变，永不剪裁）
//        ③ index    ：会话索引 / 持久背景上下文 / 活跃 HMM 链条驻留槽（慢变，逐字节稳定，永不剪裁）
//        ④ history  ：过往对话与工具轨迹（只追加；历史大段 TOOL_RESULT 留门牌折卷；遇到检查点 summary 直接续接）
//        ⑤ material ：本轮变化素材 / 刚注入的 Steer 纠偏 / 本轮动态增量（并入最后一条 user，绝不产生连续两条 user）
//        ⑥ input    ：本轮原话（永不剪裁）
//   2. AgentSoul 门牌铁律：
//        · 折卷旧 TOOL_RESULT 只发生在发送给模型前的内存投影，磁盘原始 frames.jsonl 100% 完整无损；
//        · 折卷块与检查点摘要必带门牌 v4log:<sessionId>#seq=<seq>（或 seq=<from>-<to>），随时可回取一手原文。
//   3. 整段检查点压缩（compactNativeSession）：
//        · 超水位线或换气干预时，整段裁半、不动热尾与固定头，以 append-only 方式追加 summary 帧 + 审计 event 帧；
//        · 下次 prepareHarnessContext 遇到最近检查点时直接从检查点 + 热尾装配，120~500 步长回合永不爆窗。
//   4. 包尾（runtimeTail，见 ./runtime-tail.mjs）：
//        · Harness 报文 = 正文（①②③ + ④ 历史，跨请求只追加）+ 包尾（⑤ 素材、时空运行态、记忆召回、提醒……）；
//        · 包尾不再并进任何一条历史 user，也不再拼进 system —— 只在请求最后出现一次，下一次重新生成。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { FRAME, ATTACHMENT_ID_RE, sanitizeAttachmentRef } from '../session/frame.mjs';
import { estimateTokens, frameTokens } from './context-budget.mjs';
import { buildRuntimeTail, normalizeTailSections } from './runtime-tail.mjs';
import {
  TOOL_FOLD_TIERS,
  extractToolDigest,
  renderToolPointer,
  shouldFoldToolOutput,
  foldToolCallArgs,
  resolveKnownToolDigest,
  resolveToolFoldTier,
  renderSupersededPointer,
} from '../tools/digest-protocol.mjs';
import {
  applyTierBudget,
  buildTimelineSkeleton,
  fillTimelineWithModel,
  finalizeTimelineState,
  renderTimelineCheckpoint,
  CHECKPOINT_TIMELINE_FORMAT,
} from './checkpoint-timeline.mjs';
import { syncSessionThreadsSync, saveThreadSidecar } from './session-threads.mjs';
import {
  DEFAULT_STEP_MASK_CONFIG,
  DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS,
  MAX_PIN_SLOTS,
  resolveAdaptiveBand,
  detectTurnArchetype,
  resolveAdaptiveBandParams,
  isRefAutoHot,
  normalizeFilePathKey,
  mapCurrentTurnToolWaves,
  tryStepMaskToolResult,
} from '../memory/huanqi/step-masker.mjs';
import { computeWorkingSetBreakdown } from '../memory/huanqi/working-set.mjs';
import {
  packContextWithDsb,
  INFEASIBLE_HARD_BUDGET,
  formatFoldedPointer,
  formatCounterfactualWarning,
} from '../memory/huanqi/dsb-packer.mjs';
import {
  BUDGET_ERROR_CODES,
  resolveTokenizerSpec,
  estimateTokensForTokenizer,
  estimateMessageTokensForTokenizer,
  estimateContextTokensForTokenizer,
  arbitrateTurnBudget,
  createTurnBudgetGeneration,
  settleTurnBudgetGeneration,
} from '../vctx/budget-arbiter.mjs';
import { createHuanqiAuditor } from '../memory/echo-information-inheritance.mjs';
import { runCompactionJob } from './compaction-executor.mjs';
import { quoteDialogueBlock, quoteMissingDialogue, quoteOmittedUsers, quoteRefs, verifyQuotes } from '../memory/huanqi/dialogue-repair.mjs';
import { archiveCompletedTools, isMachineUser, scalarLookup, rebindCheckpoint } from '../memory/huanqi/history-archive.mjs';
import { originSeqs, prepareOriginLedger, verifyOrigins, normalizeLedgerVisibleText } from '../memory/huanqi/origin-ledger.mjs';
import { keepBoundOrigins, inspectBoundEvidence, projectBoundEvidence } from '../memory/echo-context-evidence.mjs';
import {
  openQuestionOriginSeqs,
  prepareOpenQuestionsHandoff,
  verifyOpenQuestionsHandoff,
} from '../memory/huanqi/open-questions-ledger.mjs';
import { validateHuanqiRepairPlan } from '../organs/huanqi-repair-plan.mjs';

/**
 * 补救方案契约校验桥接层（可选/可观测，仅向外部返回匿名校验结论，绝不回传原文或路径）。
 */
export function validateTargetedRepairPlanBridge(bridgeInput) {
  if (!bridgeInput || typeof bridgeInput !== 'object') return null;
  if (bridgeInput.context && bridgeInput.proposal) {
    return validateHuanqiRepairPlan(bridgeInput.context, bridgeInput.proposal);
  }
  return { ok: false, disposition: 'keep-original', canApply: false, code: 'INVALID_BRIDGE_INPUT' };
}

/**
 * 计算手动换气双指标：
 *   - compactorSavedTokens：压缩器估算的历史整理节省量
 *   - nextTurnNetFreedTokens：按相同预算与输入重新编译后的下一轮净释放空间
 *   - backfilledByCandidateHistory：是否因候选历史回填抵消了压缩收益
 */
export function computeManualHuanqiDualMetrics({
  compactorSavedTokens = 0,
  beforeNextTurnTokens = null,
  afterNextTurnTokens = null,
  budgetTokens = null,
  targetWatermark = null,
  reserveTokens = null,
} = {}) {
  const compSaved = Math.max(0, Math.round(Number(compactorSavedTokens) || 0));
  const hasBefore = beforeNextTurnTokens !== null && beforeNextTurnTokens !== undefined && Number.isFinite(Number(beforeNextTurnTokens));
  const hasAfter = afterNextTurnTokens !== null && afterNextTurnTokens !== undefined && Number.isFinite(Number(afterNextTurnTokens));
  const beforeTok = hasBefore ? Math.max(0, Math.round(Number(beforeNextTurnTokens))) : null;
  const afterTok = hasAfter ? Math.max(0, Math.round(Number(afterNextTurnTokens))) : null;
  const budgetTok = budgetTokens !== null && budgetTokens !== undefined && Number.isFinite(Number(budgetTokens)) && Number(budgetTokens) > 0
    ? Math.round(Number(budgetTokens))
    : null;
  const rawNetFreed = (beforeTok !== null && afterTok !== null) ? (beforeTok - afterTok) : null;
  const nextTurnNetFreedTokens = rawNetFreed !== null ? rawNetFreed : 0;
  const backfilledByCandidateHistory = Boolean(
    compSaved > 0
    && rawNetFreed !== null
    && rawNetFreed < Math.max(1, Math.floor(compSaved * 0.5))
  );
  const effTargetWatermark = targetWatermark !== null && targetWatermark !== undefined && Number.isFinite(Number(targetWatermark))
    ? Math.min(0.95, Math.max(0.1, Number(targetWatermark)))
    : null;
  const effReserveTokens = reserveTokens !== null && reserveTokens !== undefined && Number.isFinite(Number(reserveTokens)) && Number(reserveTokens) >= 0
    ? Math.round(Number(reserveTokens))
    : null;
  let targetCeilingTokens = null;
  if (budgetTok !== null) {
    const byWm = effTargetWatermark !== null ? Math.floor(budgetTok * effTargetWatermark) : budgetTok;
    const byReserve = effReserveTokens !== null ? Math.max(0, budgetTok - effReserveTokens) : budgetTok;
    if (effTargetWatermark !== null || effReserveTokens !== null) {
      targetCeilingTokens = Math.min(byWm, byReserve);
    }
  }
  const targetReached = (targetCeilingTokens !== null && afterTok !== null)
    ? afterTok <= targetCeilingTokens
    : null;
  return {
    compactorSavedTokens: compSaved,
    nextTurnNetFreedTokens,
    nextTurnBeforeTokens: beforeTok,
    nextTurnAfterTokens: afterTok,
    backfilledByCandidateHistory,
    targetWatermark: effTargetWatermark,
    reserveTokens: effReserveTokens,
    targetCeilingTokens,
    targetReached,
  };
}

export const SIX_SLOT_ORDER = Object.freeze([
  'persona',
  'manual',
  'index',
  'history',
  'material',
  'input',
]);

export const SUMMARY_FRAME_TYPE = FRAME.SUMMARY || 'summary';
export const CHECKPOINT_CONTEXT_TAG = '[CHECKPOINT_CONTEXT]';
export const CHECKPOINT_CONTEXT_END_TAG = '[/CHECKPOINT_CONTEXT]';
const SYNTHETIC_CHECKPOINT_META = Symbol.for('agent-soul.syntheticCheckpoint');

function setSyntheticCheckpointMeta(msg, meta) {
  if (!msg || typeof msg !== 'object') return msg;
  try {
    Object.defineProperty(msg, SYNTHETIC_CHECKPOINT_META, {
      value: Object.freeze({
        isSyntheticCheckpoint: Boolean(meta && meta.isSyntheticCheckpoint),
        checkpointCount: Math.max(0, Math.floor(Number(meta && meta.checkpointCount) || 0)),
        hasUserBody: Boolean(meta && meta.hasUserBody),
      }),
      enumerable: false,
      configurable: true,
    });
  } catch { /* ignore */ }
  return msg;
}

function getSyntheticCheckpointMeta(msg) {
  if (!msg || typeof msg !== 'object') return null;
  const m = msg[SYNTHETIC_CHECKPOINT_META];
  return (m && typeof m === 'object') ? m : null;
}

function cloneWithCheckpointMeta(msg, nextObj) {
  const meta = getSyntheticCheckpointMeta(msg);
  if (meta) setSyntheticCheckpointMeta(nextObj, meta);
  return nextObj;
}

export const DEFAULT_CONTEXT_MANAGER_OPTS = Object.freeze({
  prefixCacheMode: 'cache-aware-turn-fold',
  turnFoldPressureChars: 65536,
  stickyMaxToolChars: 32000,
  stickyHeadChars: 16000,
  stickyTailChars: 8000,
  keepRawTail: 6,
  foldToolChars: 2400,
  foldHeadChars: 600,
  foldTailChars: 300,
  keepTailFrames: 12,
  compactRatio: 0.5,
  compactWatermarkRatio: 0.72,
  maxTokens: 40000,
  minHistoryTurns: 1,
  foldingMode: 'adaptive',
  greenRatio: DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS.greenToYellow,
  yellowRatio: DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS.yellowToRed,
  stepMaskEnabled: DEFAULT_STEP_MASK_CONFIG.enabled,
  stepMaskKeepSteps: DEFAULT_STEP_MASK_CONFIG.keepRecentSteps,
  stepMaskMinChars: DEFAULT_STEP_MASK_CONFIG.minMaskChars,
  stepMaskPressureChars: DEFAULT_STEP_MASK_CONFIG.pressureChars,
  stepMaskBatchStride: DEFAULT_STEP_MASK_CONFIG.batchStride,
  stickyImagesUntilEpoch: true,
  maxStickyImages: 8,
  packerMode: 'dsb', // 默认安全启用 Blume-Capel dSB 三态记忆打包（仅在 memoryCandidates 非空时生效；传 'off'/false/null 可关闭）
});

function extractMessageFirstText(msg) {
  if (!msg || typeof msg !== 'object') return '';
  if (typeof msg.content === 'string') return msg.content;
  if (Array.isArray(msg.content)) {
    const first = msg.content.find((b) => b && b.type === 'text' && typeof b.text === 'string');
    return first ? first.text : '';
  }
  return '';
}

function wrapCheckpointContextText(text) {
  const raw = String(text == null ? '' : text).trim();
  if (!raw) return '';
  if (raw.startsWith(CHECKPOINT_CONTEXT_TAG) && raw.endsWith(CHECKPOINT_CONTEXT_END_TAG)) {
    return raw;
  }
  // 中性化正文内意外出现的闭合标签，避免提前截断检查点边界
  const safe = raw.replaceAll(CHECKPOINT_CONTEXT_END_TAG, '［/CHECKPOINT_CONTEXT］');
  return `${CHECKPOINT_CONTEXT_TAG}\n${safe}\n${CHECKPOINT_CONTEXT_END_TAG}`;
}

/**
 * 判定一条历史消息是否为检查点上下文消息：
 *   - 兼容旧 role='system'；
 *   - 对 framesToDialogWithMeta 产出的 role='user'，严格以内部合成标记为准，防止普通用户手写 [CHECKPOINT_CONTEXT] 伪造永不裁剪；
 *   - 对外部直接手造传入 assembleSixSlotMessages（无内部元信息）的裸 user 消息，保留前缀兼容识别。
 */
export function isCheckpointContextMessage(msg) {
  if (!msg || typeof msg !== 'object') return false;
  if (msg.role === 'system') return true;
  if (msg.role !== 'user') return false;
  const meta = getSyntheticCheckpointMeta(msg);
  if (meta !== null) {
    return meta.isSyntheticCheckpoint === true && meta.checkpointCount > 0;
  }
  return extractMessageFirstText(msg).trimStart().startsWith(CHECKPOINT_CONTEXT_TAG);
}

/**
 * 提取首条 user 消息中开头连续的一段或多段 [CHECKPOINT_CONTEXT]...[/CHECKPOINT_CONTEXT]，
 * 并将后续合并的普通用户首轮对话拆分出来，确保紧预算裁剪旧轮时：
 *   1. 连续多段真实合成检查点全部保留不丢；
 *   2. 受内部 checkpointCount 约束，用户后续原文里伪造的 [CHECKPOINT_CONTEXT] 绝不会被错误锁死。
 */
function splitMergedCheckpointUserMessage(msg) {
  if (!msg || msg.role !== 'user') return null;
  const meta = getSyntheticCheckpointMeta(msg);
  if (meta !== null && (!meta.isSyntheticCheckpoint || meta.checkpointCount <= 0)) {
    return null;
  }
  const maxBlocks = (meta && meta.checkpointCount > 0) ? meta.checkpointCount : Infinity;

  const splitText = (raw) => {
    let cursor = String(raw || '').trimStart();
    if (!cursor.startsWith(CHECKPOINT_CONTEXT_TAG)) return null;
    const chunks = [];

    while (chunks.length < maxBlocks && cursor.startsWith(CHECKPOINT_CONTEXT_TAG)) {
      const endIdx = cursor.indexOf(CHECKPOINT_CONTEXT_END_TAG);
      if (endIdx < 0) {
        if (chunks.length === 0) {
          // 无闭合标记时整条视作纯检查点（兼容外部手造单段无闭合标记消息）
          return { checkpointText: cursor.trim(), checkpointCount: 1, restText: '' };
        }
        break;
      }
      const ckEnd = endIdx + CHECKPOINT_CONTEXT_END_TAG.length;
      chunks.push(cursor.slice(0, ckEnd).trim());
      cursor = cursor.slice(ckEnd).trimStart();
    }

    if (chunks.length === 0) return null;
    return {
      checkpointText: chunks.join('\n\n'),
      checkpointCount: chunks.length,
      restText: cursor.trim(),
    };
  };

  if (typeof msg.content === 'string') {
    const sp = splitText(msg.content);
    if (!sp) return null;
    const restMessage = sp.restText
      ? setSyntheticCheckpointMeta({ ...msg, content: sp.restText }, { isSyntheticCheckpoint: false, checkpointCount: 0, hasUserBody: true })
      : null;
    return {
      checkpointText: sp.checkpointText,
      checkpointCount: sp.checkpointCount,
      restMessage,
    };
  }
  if (Array.isArray(msg.content)) {
    const blocks = msg.content.slice();
    const firstTextIdx = blocks.findIndex((b) => b && b.type === 'text' && typeof b.text === 'string');
    if (firstTextIdx < 0) return null;
    const sp = splitText(blocks[firstTextIdx].text);
    if (!sp) return null;
    const nextBlocks = blocks.slice();
    if (sp.restText) {
      nextBlocks[firstTextIdx] = { ...nextBlocks[firstTextIdx], text: sp.restText };
    } else {
      nextBlocks.splice(firstTextIdx, 1);
    }
    const restMessage = nextBlocks.length > 0
      ? setSyntheticCheckpointMeta({ ...msg, content: nextBlocks }, { isSyntheticCheckpoint: false, checkpointCount: 0, hasUserBody: true })
      : null;
    return {
      checkpointText: sp.checkpointText,
      checkpointCount: sp.checkpointCount,
      restMessage,
    };
  }
  return null;
}

const INJECT_NOISE_RE = /^(?:Current runtime context|Current DeepSeek Harness|Image-gen workbench canvas|【此刻】|【本轮背景素材】|=====|>\s*⛬)/i;

function clamp(n, lo, hi) {
  if (!Number.isFinite(n)) return lo;
  return Math.max(lo, Math.min(hi, n));
}

function sha1Short(text) {
  return crypto.createHash('sha1').update(String(text || ''), 'utf8').digest('hex').slice(0, 16);
}

function sha256Hex(text) {
  return crypto.createHash('sha256').update(String(text || ''), 'utf8').digest('hex');
}

function compareLex(a, b) {
  const sa = String(a ?? '');
  const sb = String(b ?? '');
  return sa < sb ? -1 : (sa > sb ? 1 : 0);
}

/**
 * 递归规范化任意 JSON 值：对象所有 key 按严格字典序排列，数组保持元素顺序。
 * 保证同一逻辑结构跨轮、跨重启、跨进程 JSON.stringify 100% 逐字节一致。
 */
export function canonicalizeJsonValue(val) {
  if (val === null || val === undefined) return val;
  if (typeof val !== 'object') return val;
  if (Array.isArray(val)) {
    return val.map((item) => canonicalizeJsonValue(item));
  }
  const keys = Object.keys(val).sort(compareLex);
  const out = {};
  for (const k of keys) {
    const v = val[k];
    if (v === undefined) continue;
    out[k] = canonicalizeJsonValue(v);
  }
  return out;
}

/**
 * 规范化工具定义数组：按工具名字典序排列，并递归按字母序规范化 JSON schema 全部 key。
 * 根除工具注册顺序或对象键插入顺序漂移导致的 KV Cache 前缀失配。
 */
export function canonicalizeTools(tools) {
  if (!Array.isArray(tools) || tools.length === 0) return [];
  const normalized = [];
  for (const t of tools) {
    if (!t || typeof t !== 'object') continue;
    const name = String((t.function && t.function.name) || t.name || '');
    normalized.push({ name, spec: canonicalizeJsonValue(t) });
  }
  normalized.sort((a, b) => compareLex(a.name, b.name));
  return normalized.map((x) => x.spec);
}

/**
 * 保留数组顺序的工具规范化：仅对每个工具 schema 内部 key 做字典序规范化，不重排工具顺序。
 * 供 append-only tiered 工具表使用，确保已冻结前缀位置逐字节稳定。
 */
export function canonicalizeToolsPreserveOrder(tools) {
  if (!Array.isArray(tools) || tools.length === 0) return [];
  const out = [];
  for (const t of tools) {
    if (!t || typeof t !== 'object') continue;
    out.push(canonicalizeJsonValue(t));
  }
  return out;
}

/**
 * Append-Only 分层工具表规范化：
 *   - Zone A（核心常驻工具 baseSpecs）：按工具名字典序冻结在前缀；
 *   - Zone B（扩展组 appendedGroupSpecsList）：按激活轮次单调追加到末尾，每组内部做字典序规范化，
 *     绝不插进 Zone A 中部破坏工具前缀缓存。
 */
export function canonicalizeTieredToolsAppendOnly(baseSpecs, appendedGroupSpecsList = []) {
  const zoneA = canonicalizeTools(baseSpecs);
  const seenNames = new Set();
  for (const spec of zoneA) {
    const name = String((spec && spec.function && spec.function.name) || (spec && spec.name) || '').trim();
    if (name) seenNames.add(name);
  }
  const zoneB = [];
  const groups = Array.isArray(appendedGroupSpecsList) ? appendedGroupSpecsList : [];
  for (const groupSpecs of groups) {
    if (!Array.isArray(groupSpecs) || groupSpecs.length === 0) continue;
    const sortedGroup = canonicalizeTools(groupSpecs);
    for (const spec of sortedGroup) {
      const name = String((spec && spec.function && spec.function.name) || (spec && spec.name) || '').trim();
      if (name && seenNames.has(name)) continue;
      if (name) seenNames.add(name);
      zoneB.push(spec);
    }
  }
  return zoneA.concat(zoneB);
}

/**
 * KV-Cache 盈亏平衡评估（纯函数）：
 *   比较「未来预计剩余回合累计节省」与「打断前缀缓存后一次重算净惩罚成本」。
 */
export function evaluateCacheBreakEven({
  savedTokens = 0,
  brokenPrefixTokens = 0,
  expectedTurnsRemaining = 4,
  missPenaltyRatio = undefined,
  cacheReadRatio = undefined,
  usageRatio = undefined,
  emergencyThreshold = 0.88,
} = {}) {
  const safeSaved = Math.max(0, Number(savedTokens) || 0);
  const safeBroken = Math.max(0, Number(brokenPrefixTokens) || 0);
  const turns = Number.isFinite(Number(expectedTurnsRemaining))
    ? Math.max(0, Number(expectedTurnsRemaining))
    : 4;
  const penalty = Number.isFinite(Number(missPenaltyRatio))
    ? clamp(Number(missPenaltyRatio), 0, 1)
    : (Number.isFinite(Number(cacheReadRatio)) ? clamp(1 - Number(cacheReadRatio), 0, 1) : 0.9);
  const expectedGainTokens = Math.round(safeSaved * turns);
  const cacheBreakCostTokens = Math.round(safeBroken * penalty);
  const breakEvenRatio = cacheBreakCostTokens > 0
    ? Number((expectedGainTokens / cacheBreakCostTokens).toFixed(4))
    : (expectedGainTokens > 0 ? Infinity : 0);
  const emergencyBypass = Boolean(
    Number.isFinite(Number(usageRatio)) && Number(usageRatio) >= emergencyThreshold
  );
  const profitable = expectedGainTokens >= cacheBreakCostTokens && (safeSaved > 0 || safeBroken === 0);
  const shouldReject = Boolean(!emergencyBypass && safeBroken > 0 && expectedGainTokens < cacheBreakCostTokens);
  const hint = shouldReject
    ? `预计节省 ${expectedGainTokens} tokens 小于前缀重算成本 ${cacheBreakCostTokens} tokens（breakEvenRatio=${breakEvenRatio}），建议优先使用无损掩码`
    : null;
  return {
    profitable,
    shouldReject,
    emergencyBypass,
    savedTokens: Math.round(safeSaved),
    brokenPrefixTokens: Math.round(safeBroken),
    expectedTurnsRemaining: turns,
    missPenaltyRatio: penalty,
    expectedGainTokens,
    cacheBreakCostTokens,
    breakEvenRatio,
    netExpectedTokens: expectedGainTokens - cacheBreakCostTokens,
    hint,
  };
}

/**
 * Sticky Append-Only Epoch 单帧确定性门牌截断（纯内存投影，不改磁盘）。
 * 仅依据该帧自身字符数（默认 > 32000）做一次性确定性截断，绝不依赖距尾位置，
 * 因此该帧从首次投影到下次检查点 epoch 切换前 100% 逐字节不变！
 */
export function capGiantToolResultFrame(frame, opts = {}) {
  if (!frame || frame.type !== FRAME.TOOL_RESULT) return { frame, capped: false, savedChars: 0, ptr: null };
  const raw = String(frame.content ?? '');
  const maxChars = Number.isFinite(Number(opts.stickyMaxToolChars))
    ? Math.max(1000, Math.floor(Number(opts.stickyMaxToolChars)))
    : DEFAULT_CONTEXT_MANAGER_OPTS.stickyMaxToolChars;
  if (raw.length <= maxChars) return { frame, capped: false, savedChars: 0, ptr: null };

  const headChars = Number.isFinite(Number(opts.stickyHeadChars))
    ? Math.max(200, Math.floor(Number(opts.stickyHeadChars)))
    : Math.min(DEFAULT_CONTEXT_MANAGER_OPTS.stickyHeadChars, Math.floor(maxChars * 0.55));
  const tailChars = Number.isFinite(Number(opts.stickyTailChars))
    ? Math.max(120, Math.floor(Number(opts.stickyTailChars)))
    : Math.min(DEFAULT_CONTEXT_MANAGER_OPTS.stickyTailChars, Math.floor(maxChars * 0.25));
  if (raw.length <= headChars + tailChars + 96) return { frame, capped: false, savedChars: 0, ptr: null };

  const sessionId = String(opts.sessionId || 'unknown');
  const seqPart = frame.seq == null ? '?' : String(frame.seq);
  const ptr = `v4log:${sessionId}#seq=${seqPart}`;
  const omitted = raw.length - headChars - tailChars;
  const head = raw.slice(0, headChars);
  const tail = raw.slice(raw.length - tailChars);
  const cappedText = [
    head,
    '',
    `[... 超巨型工具输出已做确定性门牌截断（原文 ${raw.length} 字符，省略中间 ${omitted} 字符）· 门牌 ${ptr} ...]`,
    `> 原文 100% 保留在磁盘会话帧中，如需精确回取请调用 soul_frame / soul_query 读取 ${ptr}`,
    '',
    tail,
  ].join('\n');

  return {
    frame: {
      ...frame,
      content: cappedText,
      __stickyCapped: true,
      __origChars: raw.length,
      __ptr: ptr,
    },
    capped: true,
    savedChars: Math.max(0, raw.length - cappedText.length),
    ptr,
  };
}

/**
 * 统一读取工具结果帧的展示/索引文本（兼容新轻量指针帧与老式全量 content 帧，Design §9.1）。
 */
export function frameToolText(frame) {
  if (!frame || typeof frame !== 'object') return '';
  if (typeof frame.__projectedContent === 'string') return frame.__projectedContent;
  if (typeof frame.inlineContent === 'string' && frame.inlineContent) return frame.inlineContent;
  if (typeof frame.pointerText === 'string' && frame.pointerText) return frame.pointerText;
  if (typeof frame.content === 'string' && frame.content) return frame.content;
  if (frame.type===FRAME.TOOL_RESULT && typeof frame.text==='string') return frame.text;
  return '';
}

/** 统一判定工具结果帧是否失败（优先认结构化 ok === false，兼容老帧 [失败] 前缀）。 */
export function isToolFrameFailed(frame) {
  if (!frame || typeof frame !== 'object') return false;
  if (frame.ok === false) return true;
  const body = frameToolText(frame);
  return body.startsWith('[失败]');
}

/**
 * Turn-Fold 上下文投影（Design §§4-6）：
 *   1. 当前回合（turnId === currentTurnId）：展开工具原始输出（超 32KB 封顶）与完整入参；
 *   2. 活跃生命周期锁（isLifecycleActive(lifecycleKey) === true，如进行中的 Swarm/Committee/Job）：
 *      锁定契约字段与作用域内结果原样保留，终态后自动一次性折叠；
 *   3. 过往回合：输出紧凑 pointerText + 字段级原地折叠 foldedArgs + 同源 supersedeKey 旧轮询快照压单行；
 *   4. 兼容老会话无 toolPtr 帧：回退确定性超巨型门牌截断（capGiantToolResultFrame）。
 */
export function projectTurnFoldFrames(frames, opts = {}) {
  const list = Array.isArray(frames) ? frames : [];
  const currentTurnId = opts.currentTurnId ? String(opts.currentTurnId) : '';
  const isLifecycleActive = typeof opts.isLifecycleActive === 'function' ? opts.isLifecycleActive : null;
  const getActiveRawOutput = typeof opts.getActiveRawOutput === 'function' ? opts.getActiveRawOutput : null;
  const getActiveRawArgs = typeof opts.getActiveRawArgs === 'function' ? opts.getActiveRawArgs : null;
  const readRawOutput = (frame) => frame.callId ? getActiveRawOutput?.(frame.callId, frame) : null;
  const readRawArgs = (frame) => frame.callId ? getActiveRawArgs?.(frame.callId, frame) : null;
  const maxChars = Number.isFinite(Number(opts.stickyMaxToolChars))
    ? Math.max(1000, Math.floor(Number(opts.stickyMaxToolChars)))
    : DEFAULT_CONTEXT_MANAGER_OPTS.stickyMaxToolChars;

  // 第一遍：收集老帧工具入参配对 + 找出最后一条 USER 帧边界 + 找出每个 supersedeKey 在已完成过往回合中最新一次调用
  let lastUserIdx = -1;
  const callArgsByCallId = new Map();
  for (let i = 0; i < list.length; i++) {
    const f = list[i];
    if (!f) continue;
    if (f.type === FRAME.USER) lastUserIdx = i;
    if (f.type === FRAME.TOOL_CALL && f.callId && f.args && typeof f.args === 'object') {
      callArgsByCallId.set(toolCallStepKey(f.turnId, f.step, f.callId), f.args);
    }
  }

  const virtualFoldLegacy = opts.virtualFoldLegacy !== false;
  const sessionId = opts.sessionId ? String(opts.sessionId).trim() : '';
  const isLegacyPastTurn = (idx, f) => {
    if (f && f.turnId) {
      return Boolean(currentTurnId && f.turnId !== currentTurnId);
    }
    if (currentTurnId) return true;
    if (opts.hasPendingInput === true) return true;
    return lastUserIdx >= 0 && idx < lastUserIdx;
  };
  const resolveLegacySupersedeKey = (f) => {
    if (!f || typeof f.name !== 'string') return '';
    const spec = resolveKnownToolDigest(f.name);
    if (!spec || !spec.supersedeKey) return '';
    if (typeof spec.supersedeKey === 'string') return spec.supersedeKey;
    if (typeof spec.supersedeKey === 'function') {
      try {
        const pairedArgs = (f.callId && callArgsByCallId.get(toolCallStepKey(f.turnId, f.step, f.callId))) || {};
        return String(spec.supersedeKey(pairedArgs, f.content) || '');
      } catch {
        return '';
      }
    }
    return '';
  };

  const latestSupersedeByKey = new Map();
  for (let i = 0; i < list.length; i++) {
    const f = list[i];
    if (!f || f.type !== FRAME.TOOL_RESULT) continue;
    if (currentTurnId && f.turnId && f.turnId === currentTurnId) continue;
    let supKey = (typeof f.supersedeKey === 'string' && f.supersedeKey) ? f.supersedeKey : '';
    if (!supKey && virtualFoldLegacy && !f.toolPtr && isLegacyPastTurn(i, f)) {
      supKey = resolveLegacySupersedeKey(f);
    }
    if (supKey) {
      latestSupersedeByKey.set(supKey, { idx: i, callId: f.callId || `seq_${f.seq ?? i}` });
    }
  }

  // 缓存同一轮内的 lifecycle 判定结果，确保单次投影内 TOOL_CALL 与 TOOL_RESULT 判定严格一致
  const lifecycleCache = new Map();
  const checkLifecycle = (key) => {
    if (!key || !isLifecycleActive) return false;
    if (lifecycleCache.has(key)) return lifecycleCache.get(key);
    let active = false;
    try { active = Boolean(isLifecycleActive(key)); } catch { active = false; }
    lifecycleCache.set(key, active);
    return active;
  };

  let foldedCount = 0;
  let virtualFoldedCount = 0;
  let savedChars = 0;
  let activeLifecycleLocks = 0;
  let supersededCount = 0;
  let stepMaskedCount = 0;
  let stepMaskedSavedChars = 0;
  const stepMaskedItems = [];
  const foldedItems = [];
  const foldedPtrs = [];
  const activeLockKeysSeen = new Set();

  // ★ v4.0 动态自适应折叠四层栈状态计算（显式 foldingMode === 'adaptive' 启用；默认保留 fixed 兼容性）
  const adaptiveActive = opts.foldingMode === 'adaptive';
  const pinRegistry = opts.pinRegistry && typeof opts.pinRegistry.isPinned === 'function' ? opts.pinRegistry : null;
  const feedbackState = opts.foldingFeedbackState && typeof opts.foldingFeedbackState === 'object'
    ? opts.foldingFeedbackState
    : null;
  const committedMaskedKeys = opts.committedMaskedKeys instanceof Set
    ? opts.committedMaskedKeys
    : (feedbackState && feedbackState.committedMaskedKeys instanceof Set ? feedbackState.committedMaskedKeys : null);

  let effectiveUsageRatio = 0;
  if (Number.isFinite(Number(opts.usageRatio))) {
    effectiveUsageRatio = Math.max(0, Number(opts.usageRatio));
  } else if (Number.isFinite(Number(opts.estimatedContextTokens)) && Number(opts.budgetTokens) > 0) {
    effectiveUsageRatio = Math.max(0, Number(opts.estimatedContextTokens) / Number(opts.budgetTokens));
  } else if (adaptiveActive && Number(opts.budgetTokens) > 0) {
    let quickTokens = Number(opts.basePrefixTokens) || 0;
    for (let i = 0; i < list.length; i++) {
      const f = list[i];
      if (!f) continue;
      if (f.type === FRAME.TOOL_RESULT) {
        const memRaw = readRawOutput(f);
        const s = memRaw !== null && memRaw !== undefined ? String(memRaw) : frameToolText(f);
        quickTokens += Math.ceil(s.length / 2.2);
      } else {
        quickTokens += frameTokens(f);
      }
    }
    effectiveUsageRatio = Math.max(0, quickTokens / Number(opts.budgetTokens));
  }

  const adaptiveThresholds = {
    greenToYellow: Number.isFinite(Number(opts.greenRatio)) ? Number(opts.greenRatio) : DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS.greenToYellow,
    yellowToGreen: Number.isFinite(Number(opts.yellowToGreenRatio))
      ? Number(opts.yellowToGreenRatio)
      : Math.max(0.05, (Number.isFinite(Number(opts.greenRatio)) ? Number(opts.greenRatio) : DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS.greenToYellow) - 0.05),
    yellowToRed: Number.isFinite(Number(opts.yellowRatio)) ? Number(opts.yellowRatio) : DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS.yellowToRed,
    redToYellow: Number.isFinite(Number(opts.redToYellowRatio))
      ? Number(opts.redToYellowRatio)
      : Math.max(0.10, (Number.isFinite(Number(opts.yellowRatio)) ? Number(opts.yellowRatio) : DEFAULT_ADAPTIVE_FOLDING_THRESHOLDS.yellowToRed) - 0.08),
  };
  const adaptiveBand = adaptiveActive
    ? resolveAdaptiveBand(effectiveUsageRatio, opts.prevBand || 'GREEN', adaptiveThresholds)
    : null;
  const turnArchetype = adaptiveActive ? detectTurnArchetype(list, currentTurnId) : 'general';
  const bandParams = adaptiveActive
    ? resolveAdaptiveBandParams(adaptiveBand, turnArchetype, feedbackState, {
        batchStride: opts.stepMaskBatchStrideOverride ?? undefined,
        minMaskChars: opts.stepMaskMinCharsOverride ?? undefined,
      })
    : null;

  // 计算过往回合距今距离（0 = 最近刚结束的上一回合，1 = 上上回合 ...）
  const pastTurnDistanceByTurnId = new Map();
  if (adaptiveActive) {
    const orderedPastTurns = [];
    const seenPastTurns = new Set();
    for (let i = list.length - 1; i >= 0; i--) {
      const f = list[i];
      if (!f || !f.turnId) continue;
      const tid = String(f.turnId);
      if (currentTurnId && tid === currentTurnId) continue;
      if (seenPastTurns.has(tid)) continue;
      seenPastTurns.add(tid);
      orderedPastTurns.push(tid);
    }
    orderedPastTurns.forEach((tid, dist) => pastTurnDistanceByTurnId.set(tid, dist));
  }

  // 计算同文件 supersede 映射（read_file / read_file_range，后读覆盖或全文件重读则旧帧优先被 supersede）
  const getFrameFilePath = (f) => {
    const pairedArgs = (f && f.callId && callArgsByCallId.get(toolCallStepKey(f.turnId, f.step, f.callId))) || {};
    return String(pairedArgs.path || pairedArgs.filePath || pairedArgs.file || '').trim();
  };
  const getFramePtr = (f) => (f && f.toolPtr) ? String(f.toolPtr) : ((sessionId && f && f.seq != null) ? `v4log:${sessionId}#seq=${f.seq}` : '');
  const getFrameCommitKey = (f) => getFramePtr(f) || String((f && f.callId) || '');
  const isFrameProtectedPinOrHot = (f) => {
    const ptr = getFramePtr(f);
    const filePath = getFrameFilePath(f);
    const pinned = Boolean(pinRegistry && pinRegistry.isPinned({ ptr, filePath }));
    const autoHot = Boolean(feedbackState && isRefAutoHot(feedbackState, { ptr, filePath }));
    return { pinned, autoHot, ptr, filePath };
  };
  const latestFileReadByPath = new Map();
  if (adaptiveActive && bandParams && bandParams.enableSameFileSupersede) {
    for (let i = 0; i < list.length; i++) {
      const f = list[i];
      if (!f || f.type !== FRAME.TOOL_RESULT) continue;
      if (isToolFrameFailed(f)) continue;
      if (f.name !== 'read_file' && f.name !== 'read_file_range') continue;
      const fp = normalizeFilePathKey(getFrameFilePath(f));
      if (!fp) continue;
      const pairedArgs = (f.callId && callArgsByCallId.get(toolCallStepKey(f.turnId, f.step, f.callId))) || {};
      const startL = Number(pairedArgs.startLine || pairedArgs.offset) || 1;
      const endL = pairedArgs.endLine != null ? Number(pairedArgs.endLine) : (pairedArgs.limit != null ? startL + Number(pairedArgs.limit) - 1 : Infinity);
      latestFileReadByPath.set(fp, { idx: i, callId: f.callId || `seq_${f.seq ?? i}`, startL, endL, isFull: endL === Infinity });
    }
  }

  // ★ 换气 v3.1：cache-aware-turn-fold 延迟折卷门控
  const cacheAwareMode = opts.prefixCacheMode === 'cache-aware-turn-fold';
  const turnFoldPressureChars = Number.isFinite(Number(opts.turnFoldPressureChars))
    ? Math.max(0, Math.floor(Number(opts.turnFoldPressureChars)))
    : DEFAULT_CONTEXT_MANAGER_OPTS.turnFoldPressureChars;
  let pastTurnToolChars = 0;
  if (cacheAwareMode) {
    for (let i = 0; i < list.length; i++) {
      const f = list[i];
      if (!f || f.type !== FRAME.TOOL_RESULT) continue;
      const isCur = Boolean(currentTurnId && f.turnId && f.turnId === currentTurnId);
      if (isCur) continue;
      const memRaw = readRawOutput(f);
      if (memRaw !== null && memRaw !== undefined) {
        pastTurnToolChars += String(memRaw).length;
      } else {
        const orig = Number(f.origChars ?? f.fullLength);
        pastTurnToolChars += Number.isFinite(orig) && orig > 0 ? orig : frameToolText(f).length;
      }
    }
  }
  const turnFoldDeferred = Boolean(
    !adaptiveActive
    && cacheAwareMode
    && opts.forceBatchFold !== true
    && pastTurnToolChars < turnFoldPressureChars
  );

  // ★ 换气 v3.0 / v4.0 Stage 1：步级无损观察遮蔽
  const { waveByIdx: currentTurnWaves, totalWaves: currentTurnTotalWaves } = mapCurrentTurnToolWaves(list, currentTurnId);
  const stepMaskCfg = adaptiveActive && bandParams
    ? {
        enabled: opts.stepMaskEnabled !== false,
        keepRecentSteps: bandParams.keepRecentSteps,
        minMaskChars: bandParams.minMaskCharsTier2,
        pressureChars: 0, // 自适应模式下由统一窗口水位档位驱动
        batchStride: bandParams.batchStride,
      }
    : {
        enabled: opts.stepMaskEnabled !== false,
        keepRecentSteps: opts.stepMaskKeepSteps ?? DEFAULT_CONTEXT_MANAGER_OPTS.stepMaskKeepSteps,
        minMaskChars: opts.stepMaskMinChars ?? DEFAULT_CONTEXT_MANAGER_OPTS.stepMaskMinChars,
        pressureChars: opts.stepMaskPressureChars ?? DEFAULT_STEP_MASK_CONFIG.pressureChars,
        batchStride: opts.stepMaskBatchStride ?? DEFAULT_STEP_MASK_CONFIG.batchStride,
      };
  let currentTurnToolChars = 0;
  if (stepMaskCfg.enabled && currentTurnWaves.size > 0) {
    for (const waveIdx of currentTurnWaves.keys()) {
      const wf = list[waveIdx];
      if (!wf) continue;
      const memRaw = readRawOutput(wf);
      const rawText = memRaw !== null && memRaw !== undefined
        ? String(memRaw)
        : (typeof wf.inlineContent === 'string' ? wf.inlineContent : String(wf.content ?? wf.pointerText ?? ''));
      currentTurnToolChars += rawText.length;
    }
  }
  const stepMaskPressureActive = adaptiveActive
    ? stepMaskCfg.enabled
    : (stepMaskCfg.enabled && currentTurnToolChars >= Math.max(0, Number(stepMaskCfg.pressureChars) || 0));

  const out = list.map((f, idx) => {
    if (!f) return f;
    const isCurrentTurn = Boolean(currentTurnId && f.turnId && f.turnId === currentTurnId);
    const lcKey = typeof f.lifecycleKey === 'string' && f.lifecycleKey ? f.lifecycleKey : '';
    const lcActive = lcKey ? checkLifecycle(lcKey) : false;
    if (lcActive) activeLockKeysSeen.add(lcKey);

    if (f.type === FRAME.TOOL_CALL) {
      if (isCurrentTurn) {
        const rawArgs = readRawArgs(f);
        return rawArgs !== null && rawArgs !== undefined
          ? { ...f, __projectedArgs: rawArgs }
          : { ...f, __projectedArgs: f.args };
      }
      if (turnFoldDeferred) {
        const rawArgs = readRawArgs(f);
        return rawArgs !== null && rawArgs !== undefined
          ? { ...f, __projectedArgs: rawArgs }
          : { ...f, __projectedArgs: f.args };
      }
      if (lcActive && f.lifecycleScope !== 'result') {
        const lockedArgs = f.lockedArgs && typeof f.lockedArgs === 'object' ? f.lockedArgs : f.args;
        return { ...f, __projectedArgs: lockedArgs };
      }
      if (f.foldedArgs && typeof f.foldedArgs === 'object') {
        const saved = Number(f.argSavedChars) || 0;
        if (saved > 0) savedChars += saved;
        return { ...f, __projectedArgs: f.foldedArgs };
      }
      // 老帧运行期虚拟入参折叠（零改盘，挂现有不可变门牌 v4log:<sid>#seq=<seq>:args.<key>）
      if (
        virtualFoldLegacy &&
        !f.toolPtr &&
        sessionId &&
        f.seq != null &&
        f.args &&
        typeof f.args === 'object' &&
        !Array.isArray(f.args) &&
        isLegacyPastTurn(idx, f)
      ) {
        const spec = resolveKnownToolDigest(f.name);
        if (spec && spec.foldPolicy !== 'never') {
          const legacyPtr = `v4log:${sessionId}#seq=${f.seq}`;
          const argFold = foldToolCallArgs(f.args, { name: f.name || 'tool', digest: spec }, legacyPtr);
          if (argFold.didFold) {
            savedChars += argFold.savedChars;
            return {
              ...f,
              __projectedArgs: argFold.foldedArgs,
              __legacyVirtualFolded: true,
              __ptr: legacyPtr,
            };
          }
        }
      }
      return f;
    }

    if (f.type !== FRAME.TOOL_RESULT) return f;

    // 1. 当前回合（除显式 immediate 外）：
    //    - 最近 keepRecentSteps 步、Tier 0、报错/写操作/活跃锁/pin/autoHotRefs：保留完整原文；
    //    - 已在先前步骤遮蔽的帧（committedMaskedKeys）：保持单调前缀绝不回滚；
    //    - 同文件重复读取（coding + YELLOW/RED）：旧读帧优先被 supersede。
    if (isCurrentTurn && f.foldPolicy !== 'immediate') {
      const memRaw = readRawOutput(f);
      const rawText = memRaw !== null && memRaw !== undefined
        ? String(memRaw)
        : (typeof f.inlineContent === 'string' ? f.inlineContent : String(f.content ?? f.pointerText ?? ''));

      const { pinned: isPinned, autoHot: isAutoHot, ptr: framePtr, filePath: frameFilePath } = isFrameProtectedPinOrHot(f);
      const commitKey = getFrameCommitKey(f);
      const alreadyCommittedMasked = Boolean(committedMaskedKeys && commitKey && committedMaskedKeys.has(commitKey));
      const frameTier = resolveToolFoldTier(f.name, {
        ok: !isToolFrameFailed(f),
        isPinned,
        isAutoHot,
        foldPolicy: f.foldPolicy,
      });

      // 同文件 supersede（仅在自适应模式下、未 pinned/autoHot、且存在更新的同文件覆盖读时）
      if (
        adaptiveActive
        && bandParams
        && bandParams.enableSameFileSupersede
        && !alreadyCommittedMasked
        && !isPinned
        && !isAutoHot
        && frameTier === TOOL_FOLD_TIERS.TIER_1
        && (f.name === 'read_file' || f.name === 'read_file_range')
      ) {
        const normFp = normalizeFilePathKey(frameFilePath);
        const latestRead = normFp ? latestFileReadByPath.get(normFp) : null;
        if (latestRead && latestRead.idx > idx) {
          const pairedArgs = (f.callId && callArgsByCallId.get(toolCallStepKey(f.turnId, f.step, f.callId))) || {};
          const startL = Number(pairedArgs.startLine || pairedArgs.offset) || 1;
          const endL = pairedArgs.endLine != null ? Number(pairedArgs.endLine) : (pairedArgs.limit != null ? startL + Number(pairedArgs.limit) - 1 : Infinity);
          const covered = latestRead.isFull || (latestRead.startL <= startL && latestRead.endL >= endL);
          const waveInfoSup = currentTurnWaves.get(idx);
          const outsideRecent = !waveInfoSup || waveInfoSup.wavesFromLatest >= 1;
          if (covered && outsideRecent) {
            const supPtr = framePtr || `v4log:${sessionId || 'unknown'}#seq=${f.seq ?? '?'}`;
            const supText = renderSupersededPointer({
              supersededByCallId: latestRead.callId,
              ptr: supPtr,
              toolName: f.name || 'tool',
              summary: f.digestSummary || frameFilePath,
            });
            if (rawText.length > supText.length) {
              const delta = Math.max(0, rawText.length - supText.length);
              foldedCount += 1;
              supersededCount += 1;
              savedChars += delta;
              foldedPtrs.push(supPtr);
              if (committedMaskedKeys && commitKey) committedMaskedKeys.add(commitKey);
              if (feedbackState && feedbackState.maskedPtrsThisTurn && supPtr) feedbackState.maskedPtrsThisTurn.add(supPtr);
              foldedItems.push({
                kind: 'superseded',
                tool: f.name || 'tool',
                seq: f.seq ?? null,
                ptr: supPtr,
                savedTokens: Math.ceil(delta / 2.2),
              });
              return {
                ...f,
                content: supText,
                __projectedContent: supText,
                __folded: true,
                __superseded: true,
                __contextFolded: true,
                __pinned: isPinned,
                __ptr: supPtr,
              };
            }
          }
        }
      }

      const waveInfo = currentTurnWaves.get(idx);
      if ((waveInfo && stepMaskPressureActive) || alreadyCommittedMasked) {
        const pairedArgs = (f.callId && callArgsByCallId.get(toolCallStepKey(f.turnId, f.step, f.callId))) || {};
        const effectiveStepMaskCfg = adaptiveActive && bandParams
          ? {
              ...stepMaskCfg,
              minMaskChars: frameTier === TOOL_FOLD_TIERS.TIER_1
                ? bandParams.minMaskCharsTier1
                : bandParams.minMaskCharsTier2,
            }
          : stepMaskCfg;
        const maskRes = tryStepMaskToolResult({
          frame: f,
          rawText,
          wavesFromLatest: waveInfo ? waveInfo.wavesFromLatest : 999,
          waveIdx: waveInfo ? waveInfo.waveIdx : null,
          totalWaves: currentTurnTotalWaves,
          sessionId,
          pairedArgs,
          isFailed: isToolFrameFailed(f),
          isLifecycleActive: lcActive,
          tier: adaptiveActive ? frameTier : null,
          isPinned,
          isAutoHot,
          alreadyCommittedMasked,
          config: effectiveStepMaskCfg,
        });
        if (maskRes.masked) {
          foldedCount += 1;
          stepMaskedCount += 1;
          savedChars += maskRes.savedChars;
          stepMaskedSavedChars += maskRes.savedChars;
          if (maskRes.ptr) foldedPtrs.push(maskRes.ptr);
          if (committedMaskedKeys && commitKey) committedMaskedKeys.add(commitKey);
          if (feedbackState && feedbackState.maskedPtrsThisTurn && maskRes.ptr) {
            feedbackState.maskedPtrsThisTurn.add(maskRes.ptr);
          }
          stepMaskedItems.push({
            callId: f.callId || null,
            seq: f.seq ?? null,
            toolName: f.name || 'tool',
            ptr: maskRes.ptr,
            origChars: maskRes.origChars,
            foldedChars: maskRes.foldedChars,
            savedTokens: maskRes.savedTokens,
            wavesFromLatest: maskRes.wavesFromLatest,
            summary: maskRes.summary,
          });
          foldedItems.push({
            kind: 'step_mask',
            tool: f.name || 'tool',
            seq: f.seq ?? null,
            ptr: maskRes.ptr || null,
            savedTokens: maskRes.savedTokens,
          });
          return {
            ...f,
            content: maskRes.pointerText,
            __projectedContent: maskRes.pointerText,
            __folded: true,
            __contextFolded: true,
            __stepMasked: true,
            __pinned: isPinned,
            __origChars: maskRes.origChars,
            __ptr: maskRes.ptr,
          };
        }
      }

      if (rawText.length > maxChars) {
        const r = capGiantToolResultFrame({ ...f, content: rawText }, opts);
        if (r.capped) {
          foldedCount += 1;
          savedChars += r.savedChars;
          if (r.ptr) foldedPtrs.push(r.ptr);
          foldedItems.push({
            kind: 'giant_cap',
            tool: f.name || 'tool',
            seq: f.seq ?? null,
            ptr: r.ptr || null,
            savedTokens: Math.ceil(r.savedChars / 2.2),
          });
        }
        return { ...r.frame, __projectedContent: r.frame.content, __pinned: isPinned };
      }
      return { ...f, content: rawText, __projectedContent: rawText, __pinned: isPinned };
    }

    // 1c. v4.0 过往回合动态保护（Tier 0、活跃 pin、autoHotRefs、以及 GREEN 留最近 2 回合 / YELLOW 留最近 1 回合的 Tier 1 工作集）
    if (adaptiveActive && bandParams && !isCurrentTurn) {
      const { pinned: isPinned, autoHot: isAutoHot } = isFrameProtectedPinOrHot(f);
      const commitKey = getFrameCommitKey(f);
      const alreadyCommittedMasked = Boolean(committedMaskedKeys && commitKey && committedMaskedKeys.has(commitKey));
      const frameTier = resolveToolFoldTier(f.name, {
        ok: !isToolFrameFailed(f),
        isPinned,
        isAutoHot,
        foldPolicy: f.foldPolicy,
      });
      const turnDist = f.turnId ? (pastTurnDistanceByTurnId.get(String(f.turnId)) ?? 999) : 999;
      const keepPastTier1 = frameTier === TOOL_FOLD_TIERS.TIER_1 && turnDist < bandParams.keepPastTurnsTier1;
      const protectPast = !alreadyCommittedMasked && (
        isPinned
        || isAutoHot
        || frameTier === TOOL_FOLD_TIERS.TIER_0
        || keepPastTier1
      );
      if (protectPast) {
        const memRaw = readRawOutput(f);
        const keptText = memRaw !== null && memRaw !== undefined
          ? String(memRaw)
          : (typeof f.inlineContent === 'string' && f.inlineContent
              ? f.inlineContent
              : (typeof f.content === 'string' ? f.content : String(f.pointerText ?? '')));
        if (keptText && !keptText.startsWith('[TOOL_REF ') && !keptText.startsWith('[TOOL_SUPERSEDED ')) {
          return {
            ...f,
            content: keptText,
            __projectedContent: keptText,
            __contextFolded: false,
            __pinned: isPinned,
          };
        }
      }
      // GREEN 档下过往回合的 Tier 2 小于 6KB 也不折
      if (!alreadyCommittedMasked && frameTier === TOOL_FOLD_TIERS.TIER_2 && adaptiveBand === 'GREEN') {
        const memRaw = readRawOutput(f);
        const keptText = memRaw !== null && memRaw !== undefined
          ? String(memRaw)
          : (typeof f.inlineContent === 'string' && f.inlineContent
              ? f.inlineContent
              : (typeof f.content === 'string' ? f.content : String(f.pointerText ?? '')));
        if (keptText.length < bandParams.minMaskCharsTier2 && !keptText.startsWith('[TOOL_REF ')) {
          return {
            ...f,
            content: keptText,
            __projectedContent: keptText,
            __contextFolded: false,
            __pinned: isPinned,
          };
        }
      }
    }

    // 1b. cache-aware-turn-fold 延迟折卷期（累计历史工具字符 < turnFoldPressureChars）：
    //     保持与当轮内完全一致的原文投影（超 32KB 同样走一次性确定性截断），确保跨回合前缀 100% 逐字节不变！
    if (turnFoldDeferred && f.foldPolicy !== 'immediate') {
      const memRaw = readRawOutput(f);
      const keptText = memRaw !== null && memRaw !== undefined
        ? String(memRaw)
        : (typeof f.inlineContent === 'string' && f.inlineContent
            ? f.inlineContent
            : (typeof f.content === 'string' ? f.content : String(f.pointerText ?? '')));
      if (keptText.length > maxChars) {
        const r = capGiantToolResultFrame({ ...f, content: keptText }, opts);
        if (r.capped) {
          foldedCount += 1;
          savedChars += r.savedChars;
          if (r.ptr) foldedPtrs.push(r.ptr);
          foldedItems.push({
            kind: 'giant_cap',
            tool: f.name || 'tool',
            seq: f.seq ?? null,
            ptr: r.ptr || null,
            savedTokens: Math.ceil(r.savedChars / 2.2),
          });
        }
        return { ...r.frame, __projectedContent: r.frame.content };
      }
      return { ...f, content: keptText, __projectedContent: keptText };
    }

    // 2. 活跃生命周期锁（scope 为 result 或 both）：保留展开态
    if (lcActive && (f.lifecycleScope === 'result' || f.lifecycleScope === 'both')) {
      const memRaw = readRawOutput(f);
      const keptText = memRaw !== null && memRaw !== undefined
        ? String(memRaw)
        : (typeof f.inlineContent === 'string' && f.inlineContent
            ? f.inlineContent
            : (typeof f.content === 'string' && f.content ? f.content : String(f.pointerText ?? '')));
      if (keptText.length > maxChars) {
        const capped = capGiantToolResultFrame({ ...f, content: keptText }, opts).frame;
        return { ...capped, __projectedContent: capped.content };
      }
      return { ...f, content: keptText, __projectedContent: keptText };
    }

    // 3. 过往回合：检查是否被更新的同源 supersedeKey 轮询快照覆盖（兼容老帧状态轮询）
    const effectiveSupKey = (typeof f.supersedeKey === 'string' && f.supersedeKey)
      ? f.supersedeKey
      : (virtualFoldLegacy && !f.toolPtr && isLegacyPastTurn(idx, f) ? resolveLegacySupersedeKey(f) : '');
    if (effectiveSupKey) {
      const latest = latestSupersedeByKey.get(effectiveSupKey);
      if (latest && latest.idx > idx) {
        const ptr = f.toolPtr || `v4log:${sessionId || 'unknown'}#seq=${f.seq ?? '?'}`;
        const supText = renderSupersededPointer({
          supersededByCallId: latest.callId,
          ptr,
          toolName: f.name || 'tool',
          summary: f.digestSummary || '',
        });
        const origLen = Number(f.fullLength ?? f.origChars) || frameToolText(f).length;
        const delta = Math.max(0, origLen - supText.length);
        foldedCount += 1;
        supersededCount += 1;
        if (!f.toolPtr) virtualFoldedCount += 1;
        savedChars += delta;
        foldedPtrs.push(ptr);
        foldedItems.push({
          kind: 'superseded',
          tool: f.name || 'tool',
          seq: f.seq ?? null,
          ptr,
          savedTokens: Math.ceil(delta / 2.2),
        });
        return {
          ...f,
          content: supText,
          __projectedContent: supText,
          __folded: true,
          __superseded: true,
          ...(!f.toolPtr ? { __legacyVirtualFolded: true } : {}),
          __ptr: ptr,
        };
      }
    }

    // 4. 新协议轻量指针帧：已按动态长度判定折叠则投 pointerText，否则投 inlineContent
    if (f.folded === true && typeof f.pointerText === 'string' && f.pointerText) {
      const origLen = Number(f.fullLength ?? f.origChars) || f.pointerText.length;
      const delta = Math.max(0, origLen - f.pointerText.length);
      foldedCount += 1;
      savedChars += delta;
      if (f.toolPtr) foldedPtrs.push(f.toolPtr);
      foldedItems.push({
        kind: 'turn_fold',
        tool: f.name || 'tool',
        seq: f.seq ?? null,
        ptr: f.toolPtr || null,
        savedTokens: Math.ceil(delta / 2.2),
      });
      return {
        ...f,
        content: f.pointerText,
        __projectedContent: f.pointerText,
        __folded: true,
        __origChars: origLen,
        __ptr: f.toolPtr || null,
      };
    }

    if (typeof f.inlineContent === 'string') {
      return { ...f, content: f.inlineContent, __projectedContent: f.inlineContent };
    }

    // 5. 老式历史帧运行期虚拟折叠（无 toolPtr / pointerText，零改盘，挂现成不可变门牌 v4log:<sid>#seq=<seq>）
    const legacyRaw = String(f.content ?? '');
    const alreadyPlaceholder =
      legacyRaw.startsWith('[TOOL_REF ') ||
      legacyRaw.startsWith('[TOOL_SUPERSEDED ') ||
      legacyRaw.includes('[... 历史工具输出已折卷') ||
      legacyRaw.includes('[... 超巨型工具输出已做确定性门牌截断');
    if (
      virtualFoldLegacy &&
      !alreadyPlaceholder &&
      sessionId &&
      f.seq != null &&
      isLegacyPastTurn(idx, f)
    ) {
      const spec = resolveKnownToolDigest(f.name);
      if (spec && spec.foldPolicy !== 'never') {
        const legacyPtr = `v4log:${sessionId}#seq=${f.seq}`;
        const pairedArgs = (f.callId && callArgsByCallId.get(f.callId)) || {};
        const ok = !isToolFrameFailed(f);
        const digest = extractToolDigest(
          { name: f.name || 'tool', digest: spec },
          pairedArgs,
          legacyRaw,
          legacyRaw,
          { ok }
        );
        const pointerText = renderToolPointer({
          ptr: legacyPtr,
          toolName: f.name || 'tool',
          ok,
          origBytes: Buffer.byteLength(legacyRaw, 'utf8'),
          origLines: legacyRaw ? legacyRaw.split('\n').length : 0,
          targetLine: digest.targetLine,
          summary: digest.summary,
          highlights: digest.highlights,
        });
        if (shouldFoldToolOutput(legacyRaw, pointerText, { foldPolicy: spec.foldPolicy })) {
          const delta = Math.max(0, legacyRaw.length - pointerText.length);
          foldedCount += 1;
          virtualFoldedCount += 1;
          savedChars += delta;
          foldedPtrs.push(legacyPtr);
          foldedItems.push({
            kind: 'turn_fold',
            tool: f.name || 'tool',
            seq: f.seq ?? null,
            ptr: legacyPtr,
            savedTokens: Math.ceil(delta / 2.2),
          });
          return {
            ...f,
            content: pointerText,
            __projectedContent: pointerText,
            __folded: true,
            __legacyVirtualFolded: true,
            __origChars: legacyRaw.length,
            __ptr: legacyPtr,
          };
        }
        return { ...f, content: legacyRaw, __projectedContent: legacyRaw };
      }
    }

    // 6. 最终兜底（如 foldPolicy=never 或缺少 seq/sessionId 的超巨型帧）：确定性门牌截断
    const r = capGiantToolResultFrame(f, opts);
    if (r.capped) {
      foldedCount += 1;
      savedChars += r.savedChars;
      if (r.ptr) foldedPtrs.push(r.ptr);
      foldedItems.push({
        kind: 'giant_cap',
        tool: f.name || 'tool',
        seq: f.seq ?? null,
        ptr: r.ptr || null,
        savedTokens: Math.ceil(r.savedChars / 2.2),
      });
    }
    return r.frame;
  });

  activeLifecycleLocks = activeLockKeysSeen.size;
  const activePinsList = pinRegistry ? pinRegistry.list() : [];
  const foldingState = adaptiveActive && bandParams
    ? {
        mode: 'adaptive',
        band: bandParams.band,
        emoji: bandParams.emoji,
        label: bandParams.label,
        usageRatio: Number(effectiveUsageRatio.toFixed(4)),
        archetype: bandParams.archetype,
        keepRecentSteps: bandParams.keepRecentSteps,
        batchStride: bandParams.batchStride,
        minMaskCharsTier1: Number.isFinite(bandParams.minMaskCharsTier1) ? bandParams.minMaskCharsTier1 : null,
        minMaskCharsTier2: bandParams.minMaskCharsTier2,
        keepPastTurnsTier1: bandParams.keepPastTurnsTier1,
        thrashBoostActive: bandParams.thrashBoostActive,
        thrashEvents: feedbackState ? (Number(feedbackState.thrashEvents) || 0) : 0,
        autoHotCount: feedbackState && feedbackState.autoHotRefs instanceof Map ? feedbackState.autoHotRefs.size : 0,
        activePinCount: activePinsList.length,
        maxPinSlots: pinRegistry ? pinRegistry.maxSlots : MAX_PIN_SLOTS,
        activePins: activePinsList,
        supersededCount,
      }
    : {
        mode: 'fixed',
        band: null,
        emoji: null,
        label: '固定模式',
        usageRatio: Number(effectiveUsageRatio.toFixed(4)),
        archetype: turnArchetype,
        keepRecentSteps: stepMaskCfg.keepRecentSteps,
        batchStride: stepMaskCfg.batchStride,
        thrashBoostActive: false,
        autoHotCount: 0,
        activePinCount: activePinsList.length,
        maxPinSlots: pinRegistry ? pinRegistry.maxSlots : MAX_PIN_SLOTS,
        activePins: activePinsList,
        supersededCount,
      };
  return {
    frames: out,
    foldedCount,
    virtualFoldedCount,
    savedChars,
    savedTokens: Math.ceil(savedChars / 2.2),
    foldedPtrs,
    foldedItems,
    activeLifecycleLocks,
    supersededCount,
    stepMaskedCount,
    stepMaskedSavedChars,
    stepMaskedSavedTokens: Math.ceil(stepMaskedSavedChars / 2.2),
    stepMaskedItems,
    turnFoldDeferred,
    pastTurnToolChars,
    turnFoldPressureChars,
    stepMaskBatchStride: stepMaskCfg.batchStride,
    foldingState,
  };
}

/**
 * Sticky-Epoch 投影：遍历活跃窗口帧，绝不滑动改写历史帧，仅对单帧超巨型 TOOL_RESULT 做确定性门牌截断。
 */
export function projectStickyToolResultFrames(frames, opts = {}) {
  const list = Array.isArray(frames) ? frames : [];
  let foldedCount = 0;
  let savedChars = 0;
  const foldedPtrs = [];
  const out = list.map((f) => {
    const r = capGiantToolResultFrame(f, opts);
    if (r.capped) {
      foldedCount += 1;
      savedChars += r.savedChars;
      if (r.ptr) foldedPtrs.push(r.ptr);
    }
    return r.frame;
  });
  return {
    frames: out,
    foldedCount,
    savedChars,
    savedTokens: Math.ceil(savedChars / 2.2),
    foldedPtrs,
  };
}

function normalizeImageBlockForFingerprint(block) {
  if (!block || typeof block !== 'object') return block;
  if (block.type === 'image') {
    const next = { ...block };
    let changed = false;
    if (typeof next.data === 'string' && next.data.length > 256) {
      next.data = '__img_sha256:' + sha256Hex(next.data) + ':' + next.data.length;
      changed = true;
    }
    if (typeof next.base64 === 'string' && next.base64.length > 256) {
      next.base64 = '__img_sha256:' + sha256Hex(next.base64) + ':' + next.base64.length;
      changed = true;
    }
    if (next.source && typeof next.source === 'object' && typeof next.source.data === 'string' && next.source.data.length > 256) {
      next.source = {
        ...next.source,
        data: '__img_sha256:' + sha256Hex(next.source.data) + ':' + next.source.data.length,
      };
      changed = true;
    }
    return changed ? next : block;
  }
  if (block.type === 'image_url') {
    const next = { ...block };
    let changed = false;
    if (typeof next.image_url === 'string' && next.image_url.length > 256 && next.image_url.startsWith('data:')) {
      next.image_url = '__img_sha256:' + sha256Hex(next.image_url) + ':' + next.image_url.length;
      changed = true;
    } else if (
      next.image_url
      && typeof next.image_url === 'object'
      && typeof next.image_url.url === 'string'
      && next.image_url.url.length > 256
      && next.image_url.url.startsWith('data:')
    ) {
      next.image_url = {
        ...next.image_url,
        url: '__img_sha256:' + sha256Hex(next.image_url.url) + ':' + next.image_url.url.length,
      };
      changed = true;
    }
    return changed ? next : block;
  }
  return block;
}

function prepareMessageForFingerprint(msg) {
  if (!msg || typeof msg !== 'object') return {};
  if (!Array.isArray(msg.content)) return msg;
  let changed = false;
  const nextContent = msg.content.map((b) => {
    const nb = normalizeImageBlockForFingerprint(b);
    if (nb !== b) changed = true;
    return nb;
  });
  return changed ? { ...msg, content: nextContent } : msg;
}

/**
 * 计算本次模型请求的前缀 SHA-256 指纹链（覆盖规范化 tools[] 与逐条 messages[]）。
 * 对超大 base64 图片块先折算短 SHA-256 摘要，避免每步重复 JSON.stringify 数 MB 原始图像。
 */
export function computePrefixFingerprint(messages, tools = [], opts = {}) {
  const preserveToolOrder = Boolean(opts && opts.preserveToolOrder === true);
  const canonicalTools = preserveToolOrder
    ? canonicalizeToolsPreserveOrder(tools)
    : canonicalizeTools(tools);
  const toolsJson = JSON.stringify(canonicalTools);
  const toolsHash = sha256Hex(toolsJson);
  const toolsTokens = canonicalTools.length ? estimateTokens(toolsJson) : 0;
  const toolEntries = [];
  let prevToolCumHash = '';
  let toolCumTokens = 0;
  for (let i = 0; i < canonicalTools.length; i++) {
    const spec = canonicalTools[i];
    const specJson = JSON.stringify(spec);
    const toolHash = sha256Hex(specJson);
    const tokens = estimateTokens(specJson);
    const name = String((spec && spec.function && spec.function.name) || (spec && spec.name) || '');
    const cumulativeHash = sha256Hex(prevToolCumHash + '\0' + toolHash);
    toolCumTokens += tokens;
    toolEntries.push({
      index: i,
      name,
      toolHash,
      tokens,
      cumulativeHash,
      cumulativeTokens: toolCumTokens,
    });
    prevToolCumHash = cumulativeHash;
  }

  const list = Array.isArray(messages) ? messages : [];
  const entries = [];
  let prevCumHash = toolsHash;
  let cumTokens = toolsTokens;
  let msgTokensTotal = 0;

  for (let i = 0; i < list.length; i++) {
    const m = list[i];
    const canon = canonicalizeJsonValue(prepareMessageForFingerprint(m));
    const rawJson = JSON.stringify(canon);
    const msgHash = sha256Hex(rawJson);
    const cumulativeHash = sha256Hex(prevCumHash + '\0' + msgHash);
    const tokens = estimateMessageTokens(m);
    msgTokensTotal += tokens;
    cumTokens += tokens;
    entries.push({
      index: i,
      role: String((m && m.role) || ''),
      msgHash,
      cumulativeHash,
      tokens,
      cumulativeTokens: cumTokens,
    });
    prevCumHash = cumulativeHash;
  }

  return {
    version: 1,
    toolsHash,
    toolsTokens,
    toolsCount: canonicalTools.length,
    toolEntries,
    systemHash: entries[0] && entries[0].role === 'system' ? entries[0].msgHash : null,
    systemTokens: entries[0] && entries[0].role === 'system' ? entries[0].tokens : 0,
    messageCount: entries.length,
    totalMessageTokens: msgTokensTotal,
    totalTokens: toolsTokens + msgTokensTotal,
    fullHash: prevCumHash,
    entries,
  };
}

/**
 * 对比前后两次请求的前缀指纹，精确量化逐字节匹配的前缀 token 数、命中比例与破坏原因。
 */
export function analyzePrefixCacheStability(prevFp, currFp) {
  const curr = currFp || computePrefixFingerprint([], []);
  if (!prevFp || !Array.isArray(prevFp.entries)) {
    return {
      isFirstRequest: true,
      prefixStable: true,
      prefixMatchTokens: 0,
      prevTotalTokens: 0,
      currTotalTokens: curr.totalTokens,
      prefixMatchRatio: 0,
      currPrefixRatio: 0,
      matchedMessages: 0,
      prevMessageCount: 0,
      currMessageCount: curr.messageCount,
      breakAtIndex: -1,
      breakReason: 'first_request',
      firstDiffSlot: 'none',
      historyBoundaryChanged: false,
      toolSchemaVersionChanged: false,
      toolsPrefixStableCount: 0,
      toolsAppendedOnly: false,
      toolPrefixPreserved: true,
      toolAppendDeltaTokens: 0,
    };
  }

  if (prevFp.toolsHash !== curr.toolsHash) {
    const prevTools = Array.isArray(prevFp.toolEntries) ? prevFp.toolEntries : [];
    const currTools = Array.isArray(curr.toolEntries) ? curr.toolEntries : [];
    const minToolLen = Math.min(prevTools.length, currTools.length);
    let toolsPrefixStableCount = 0;
    let matchedToolTokensRaw = 0;
    for (let i = 0; i < minToolLen; i++) {
      const pt = prevTools[i];
      const ct = currTools[i];
      if (pt && ct && pt.toolHash === ct.toolHash && pt.name === ct.name) {
        toolsPrefixStableCount += 1;
        matchedToolTokensRaw += Number(ct.tokens) || 0;
      } else {
        break;
      }
    }
    const toolsAppendedOnly = Boolean(
      prevTools.length > 0
      && toolsPrefixStableCount === prevTools.length
      && currTools.length > prevTools.length
    );
    const prevTotal = prevFp.totalTokens || 0;
    const currTotal = curr.totalTokens || 0;
    const prefixMatchTokens = toolsAppendedOnly
      ? (prevFp.toolsTokens > 0
          ? Math.min(prevFp.toolsTokens, curr.toolsTokens || 0)
          : Math.min(curr.toolsTokens || 0, matchedToolTokensRaw))
      : 0;
    const prefixMatchRatio = prevTotal > 0 ? Math.min(1, Number((prefixMatchTokens / prevTotal).toFixed(6))) : 0;
    const currPrefixRatio = currTotal > 0 ? Math.min(1, Number((prefixMatchTokens / currTotal).toFixed(6))) : 0;
    const toolAppendDeltaTokens = toolsAppendedOnly
      ? Math.max(0, (curr.toolsTokens || 0) - prefixMatchTokens)
      : 0;
    return {
      isFirstRequest: false,
      prefixStable: false,
      prefixMatchTokens,
      prevTotalTokens: prevTotal,
      currTotalTokens: currTotal,
      prefixMatchRatio,
      currPrefixRatio,
      matchedMessages: 0,
      prevMessageCount: prevFp.messageCount,
      currMessageCount: curr.messageCount,
      breakAtIndex: -1,
      breakReason: toolsAppendedOnly ? 'tools_appended' : 'tools_changed',
      firstDiffSlot: 'tools',
      historyBoundaryChanged: prevFp.messageCount !== curr.messageCount,
      toolSchemaVersionChanged: true,
      toolsPrefixStableCount,
      toolsAppendedOnly,
      toolPrefixPreserved: toolsAppendedOnly,
      toolAppendDeltaTokens,
    };
  }

  let matchedMessages = 0;
  let prefixMatchTokens = curr.toolsTokens;
  const minLen = Math.min(prevFp.entries.length, curr.entries.length);
  let breakAtIndex = -1;
  let breakReason = null;
  let firstDiffSlot = 'none';

  for (let i = 0; i < minLen; i++) {
    const pe = prevFp.entries[i];
    const ce = curr.entries[i];
    if (pe.msgHash === ce.msgHash && pe.cumulativeHash === ce.cumulativeHash) {
      matchedMessages += 1;
      prefixMatchTokens += ce.tokens;
    } else {
      breakAtIndex = i;
      if (i === 0 && (pe.role === 'system' || ce.role === 'system')) {
        breakReason = 'system_prompt_changed';
        firstDiffSlot = 'system';
      } else if (pe.role === 'tool' || ce.role === 'tool') {
        breakReason = 'history_tool_result_mutated';
        firstDiffSlot = 'history';
      } else if (pe.role === 'user' || ce.role === 'user') {
        breakReason = 'history_user_mutated';
        firstDiffSlot = 'history';
      } else {
        breakReason = 'history_message_mutated';
        firstDiffSlot = 'history';
      }
      break;
    }
  }

  let prefixStable = breakAtIndex === -1;
  let historyBoundaryChanged = prevFp.messageCount !== curr.messageCount;
  if (prefixStable && curr.entries.length < prevFp.entries.length) {
    prefixStable = false;
    breakAtIndex = curr.entries.length;
    breakReason = 'history_truncated_or_compacted';
    firstDiffSlot = 'history';
    historyBoundaryChanged = true;
  }

  const prevTotal = prevFp.totalTokens || 0;
  const currTotal = curr.totalTokens || 0;
  const prefixMatchRatio = prevTotal > 0 ? Math.min(1, Number((prefixMatchTokens / prevTotal).toFixed(6))) : 0;
  const currPrefixRatio = currTotal > 0 ? Math.min(1, Number((prefixMatchTokens / currTotal).toFixed(6))) : 0;

  return {
    isFirstRequest: false,
    prefixStable,
    prefixMatchTokens,
    prevTotalTokens: prevTotal,
    currTotalTokens: currTotal,
    prefixMatchRatio,
    currPrefixRatio,
    matchedMessages,
    prevMessageCount: prevFp.messageCount,
    currMessageCount: curr.messageCount,
    breakAtIndex,
    breakReason,
    firstDiffSlot,
    historyBoundaryChanged,
    toolSchemaVersionChanged: false,
    toolsPrefixStableCount: curr.toolsCount,
    toolsAppendedOnly: false,
    toolPrefixPreserved: true,
    toolAppendDeltaTokens: 0,
  };
}

/** 估算消息数组的总 token 数（保守偏高，兼容字符串与多模态数组）。 */
export function estimateMessageTokens(msg) {
  if (!msg) return 0;
  let chars = 0;
  if (typeof msg.content === 'string') {
    chars += msg.content.length;
  } else if (Array.isArray(msg.content)) {
    for (const part of msg.content) {
      if (!part) continue;
      if (part.type === 'text' && part.text != null) chars += String(part.text).length;
      else if (part.type === 'image' || part.type === 'image_url') chars += 512;
    }
  }
  if (Array.isArray(msg.tool_calls)) {
    for (const tc of msg.tool_calls) {
      if (!tc) continue;
      chars += String((tc.function && tc.function.name) || '').length;
      chars += String((tc.function && tc.function.arguments) || '').length;
    }
  }
  return Math.ceil(chars / 2.2) + 4;
}

export function estimateContextTokens(messages) {
  if (!Array.isArray(messages)) return 0;
  let total = 0;
  for (const m of messages) total += estimateMessageTokens(m);
  return total;
}

/**
 * 历史大段 TOOL_RESULT 门牌折卷（纯内存投影，绝不改写磁盘原始帧）。
 * 规则：距尾部超过 keepRawTail 帧且字符数 > foldToolChars 的旧 TOOL_RESULT，
 * 折卷为「前 600 字 + 省略提示 + 门牌 v4log:<sessionId>#seq=<seq> + 后 300 字」。
 */
export function foldOldToolResultFrames(frames, opts = {}) {
  const list = Array.isArray(frames) ? frames : [];
  const sessionId = String(opts.sessionId || 'unknown');
  const keepRawTail = Number.isFinite(Number(opts.keepRawTail))
    ? Math.max(0, Math.floor(Number(opts.keepRawTail)))
    : DEFAULT_CONTEXT_MANAGER_OPTS.keepRawTail;
  const foldToolChars = Number.isFinite(Number(opts.foldToolChars))
    ? Math.max(200, Math.floor(Number(opts.foldToolChars)))
    : DEFAULT_CONTEXT_MANAGER_OPTS.foldToolChars;
  const headChars = Number.isFinite(Number(opts.foldHeadChars))
    ? Math.max(100, Math.floor(Number(opts.foldHeadChars)))
    : DEFAULT_CONTEXT_MANAGER_OPTS.foldHeadChars;
  const tailChars = Number.isFinite(Number(opts.foldTailChars))
    ? Math.max(80, Math.floor(Number(opts.foldTailChars)))
    : DEFAULT_CONTEXT_MANAGER_OPTS.foldTailChars;

  const cutoff = Math.max(0, list.length - keepRawTail);
  let foldedCount = 0;
  let savedChars = 0;
  const foldedPtrs = [];

  const out = list.map((f, idx) => {
    if (!f || idx >= cutoff || f.type !== FRAME.TOOL_RESULT) return f;
    const raw = String(f.content ?? '');
    if (raw.length <= foldToolChars || raw.length <= headChars + tailChars + 64) return f;

    const omitted = raw.length - headChars - tailChars;
    const seqPart = f.seq == null ? '?' : String(f.seq);
    const ptr = `v4log:${sessionId}#seq=${seqPart}`;
    const head = raw.slice(0, headChars);
    const tail = raw.slice(raw.length - tailChars);
    const foldedText = [
      head,
      '',
      `[... 历史工具输出已折卷（原文 ${raw.length} 字符，省略中间 ${omitted} 字符）· 门牌 ${ptr} ...]`,
      `> 原文 100% 保留在磁盘会话帧中，如需精确回取请调用 soul_frame / soul_query 读取 ${ptr}`,
      '',
      tail,
    ].join('\n');

    foldedCount += 1;
    savedChars += Math.max(0, raw.length - foldedText.length);
    foldedPtrs.push(ptr);
    return {
      ...f,
      content: foldedText,
      __folded: true,
      __origChars: raw.length,
      __ptr: ptr,
    };
  });

  return {
    frames: out,
    foldedCount,
    savedChars,
    savedTokens: Math.ceil(savedChars / 2.2),
    foldedPtrs,
  };
}

/** 仅保留参与模型对话轨迹的有效帧类型。 */
const DIALOG_FRAME_TYPES = new Set([
  FRAME.USER,
  FRAME.ASSISTANT,
  FRAME.TOOL_CALL,
  FRAME.TOOL_RESULT,
  FRAME.SYSTEM,
  SUMMARY_FRAME_TYPE,
]);

export const DELEGATED_TASK_CLOSED_EVENT = 'delegated_task_closed';
export const COMPANION_BUS_NOTE_EVENT = 'companion_bus_note';
export const DEFAULT_MAX_ACTIVE_IMAGES = 4;
export const MAX_PROJECTED_BUS_NOTES_PER_USER = 4;
export const MAX_BUS_NOTE_CHARS = 120;

function isProjectedClosedEvent(frame) {
  return Boolean(
    frame
    && frame.type === FRAME.EVENT
    && frame.eventType === DELEGATED_TASK_CLOSED_EVENT
    && frame.projectedIntoNextUser === true
    && typeof frame.projectedNote === 'string'
    && frame.projectedNote.trim().length > 0
  );
}

function isProjectedBusNoteEvent(frame) {
  return Boolean(
    frame
    && frame.type === FRAME.EVENT
    && frame.eventType === COMPANION_BUS_NOTE_EVENT
    && frame.projectedIntoNextUser === true
    && typeof frame.projectedNote === 'string'
    && frame.projectedNote.trim().length > 0
  );
}

function clipBusProjectedNote(raw) {
  const s = String(raw == null ? '' : raw).replace(/\s+/g, ' ').trim();
  if (!s) return '';
  if (s.length <= MAX_BUS_NOTE_CHARS) return s;
  return s.slice(0, MAX_BUS_NOTE_CHARS - 1) + '…';
}

function isDialogEligibleFrame(frame) {
  return Boolean(
    frame && (
      DIALOG_FRAME_TYPES.has(frame.type)
      || isProjectedClosedEvent(frame)
      || isProjectedBusNoteEvent(frame)
    )
  );
}

/**
 * 选出从最近检查点 summary 帧开始的活跃窗口帧。
 * - 支持 append-only 检查点格式（带有 coveredToSeq：把检查点放在首部，后接 seq > coveredToSeq 的全部热尾与后续新帧）；
 * - 兼容内联老式 summary 帧（无 coveredToSeq：从该 summary 帧位置往后全部保留）。
 * - 显式放行 `FRAME.EVENT(eventType='delegated_task_closed'|'companion_bus_note', projectedIntoNextUser=true)`，遵守 `seq > coveredToSeq` 且绝不触发 summary 截断。
 * - 保证返回窗口不以孤立的 TOOL_RESULT 开头（防 API 400）。
 */
export function selectActiveWindowFrames(frames) {
  const list = (Array.isArray(frames) ? frames : []).filter((f) => f && f.type !== FRAME.SESSION);
  if (!list.length) return { frames: [], checkpoint: null, skippedBeforeCheckpoint: 0 };

  let lastSummaryIdx = -1;
  for (let i = list.length - 1; i >= 0; i--) {
    // 既视感 3.0 新会话初始化帧（kind='dejavu-continuity'）不是压缩检查点，不得截断它前面的首条 USER 帧
    if (list[i] && list[i].type === SUMMARY_FRAME_TYPE && list[i].kind !== 'dejavu-continuity') {
      lastSummaryIdx = i;
      break;
    }
  }

  let selected;
  let checkpoint = null;
  let skippedBeforeCheckpoint = 0;

  if (lastSummaryIdx < 0) {
    selected = list.filter(isDialogEligibleFrame);
  } else {
    checkpoint = list[lastSummaryIdx];
    const coveredToSeq = Number(checkpoint.coveredToSeq);
    if (Number.isFinite(coveredToSeq)) {
      const after = [];
      for (const f of list) {
        if (!f || f === checkpoint) continue;
        if (f.type === SUMMARY_FRAME_TYPE) {
          skippedBeforeCheckpoint += 1;
          continue;
        }
        if (Number.isFinite(Number(f.seq)) && Number(f.seq) <= coveredToSeq) {
          if (isDialogEligibleFrame(f)) skippedBeforeCheckpoint += 1;
          continue;
        }
        if (isDialogEligibleFrame(f)) after.push(f);
      }
      // 剔除开头可能残留的孤立 TOOL_RESULT（无对应前置 TOOL_CALL）
      while (after.length && after[0].type === FRAME.TOOL_RESULT) {
        after.shift();
      }
      selected = [checkpoint, ...after];
    } else {
      skippedBeforeCheckpoint = list.slice(0, lastSummaryIdx).filter(isDialogEligibleFrame).length;
      const after = list.slice(lastSummaryIdx + 1).filter(isDialogEligibleFrame);
      while (after.length && after[0].type === FRAME.TOOL_RESULT) {
        after.shift();
      }
      selected = [checkpoint, ...after];
    }
  }

  return { frames: selected, checkpoint, skippedBeforeCheckpoint };
}

/** Stream frames in bounded pages and retain only the active checkpoint epoch. */
function fileRevision(file) {
  const s = fs.lstatSync(file, { bigint: true });
  if (!s.isFile() || s.isSymbolicLink()) throw new Error('invalid-session-source');
  return [s.dev, s.ino, s.size, s.mtimeNs, s.ctimeNs].join('/');
}

// Reuse *positions*, never cached messages or authorization. Every projection
// re-hashes whole-line pages. This also catches same-size in-place edits and
// migrations which preserve timestamps. A new checkpoint can change the
// selection even if all earlier pages match. Commits always do a fresh scan.
const dialoguePagePlans = new WeakMap();
const PAGE_BYTES = 256 * 1024;
const MAX_INDEX_ROWS = 65536;

function projectVerifiedPages(store, file) {
  const stamp = fileRevision(file);
  const size = Number(stamp.split('/')[2]);
  if (size < 512*1024 || size > 512*1024*1024) return null;
  const plans = dialoguePagePlans.get(store) || new Map();
  const prior = plans.get(file);
  const fd = fs.openSync(file,'r');
  const buffer = Buffer.allocUnsafe(PAGE_BYTES);
  const pages = [];
  let count=0, checkpointPosition=null, pos=0, start=0;
  let parts=[], partLength=0;
  const read = (out,offset,n) => {
    let loaded=0;
    while(loaded<n) {
      const got=fs.readSync(fd,out,loaded,n-loaded,offset+loaded);
      if(!got)throw new Error('incomplete frame page');
      loaded+=got;
    }
  };
  try {
    // Markers: 0 ordinary dialogue, 1 checkpoint, 2 continuity summary.
    // A page carries just [relative start, length, seq, marker] tuples.
    while(pos<size) {
      const bytes=Math.min(buffer.length,size-pos);
      read(buffer,pos,bytes);
      pos+=bytes;
      const chunk=buffer.subarray(0,bytes);
      const cut=chunk.lastIndexOf(10)+1;
      if(!cut) {
        if(partLength+bytes>16*1024*1024)return null;
        parts.push(Buffer.from(chunk));partLength+=bytes;continue;
      }
      const prefix=chunk.subarray(0,cut);
      const data=partLength?Buffer.concat([...parts,prefix],partLength+cut):prefix;
      parts=[];partLength=0;
      const key=crypto.createHash('sha256').update(data).digest('hex');
      const cached=prior?.pages[pages.length];
      let entries=cached?.key===key?cached.entries:null;
      if(!entries) {
        const tmp=[];
        for(let at=0,end;at<data.length;at=end+1) {
          end=data.indexOf(10,at);
          if(end<0)return null;
          const text=data.toString('utf8',at,end).trim();
          if(!text)continue;
          const row=JSON.parse(text);
          if(!row||typeof row!=='object'||Array.isArray(row))return null;
          if(row.type===FRAME.SESSION || (row.type!==SUMMARY_FRAME_TYPE && !isDialogEligibleFrame(row)))continue;
          if(!Number.isSafeInteger(row.seq))return null;
          const kind=row.type!==SUMMARY_FRAME_TYPE?0:(row.kind==='dejavu-continuity'?2:1);
          tmp.push(at,end-at,row.seq,kind);
          if(count+tmp.length/4>MAX_INDEX_ROWS)return null;
        }
        entries=Float64Array.from(tmp);
      }
      count+=entries.length/4;
      if(count>MAX_INDEX_ROWS)return null;
      for(let j=entries.length-4;j>=0;j-=4) {
        if(entries[j+3]===1){checkpointPosition=[start+entries[j],entries[j+1]];break}
      }
      pages.push({start,key,entries});
      start+=data.length;
      if(cut<bytes){parts=[Buffer.from(chunk.subarray(cut))];partLength=bytes-cut}
    }
    // Unfinished final lines keep the existing tolerant read semantics.
    if(start!==size)return null;
    let low=-1, high=-1;
    const reopen=(offset,len)=>{
      if(len>buffer.length){
        const whole=Buffer.allocUnsafe(len);read(whole,offset,len);
        return JSON.parse(whole.toString('utf8').trim());
      }
      if(offset<low || offset+len>high){
        low=offset;high=Math.min(size,offset+buffer.length);
        read(buffer,low,high-low);
      }
      return JSON.parse(buffer.toString('utf8',offset-low,offset-low+len).trim());
    };
    const checkpoint=checkpointPosition?reopen(...checkpointPosition):null;
    if(checkpoint && (checkpoint.type!==SUMMARY_FRAME_TYPE || checkpoint.kind==='dejavu-continuity'))return null;
    const covered=Number(checkpoint?.coveredToSeq);
    const boundary=Number.isFinite(covered)?covered:(checkpoint?Number(checkpoint.seq):-Infinity);
    const keep=originSeqs(checkpoint);
    keepBoundOrigins(checkpoint,keep);
    for(const r of quoteRefs(checkpoint))keep.add(r.seq);
    for(const seq of openQuestionOriginSeqs(checkpoint))keep.add(seq);
    const frames=[];
    let skippedBeforeCheckpoint=0;
    for(const page of pages) {
      const v=page.entries;
      for(let i=0;i<v.length;i+=4){
        const seq=v[i+2],kind=v[i+3];
        if(seq!==checkpoint?.seq && (kind!==0 || (seq<=boundary&&!keep.has(seq)))){
          if(checkpoint)skippedBeforeCheckpoint++;
          continue;
        }
        const row=reopen(page.start+v[i],v[i+1]);
        if(row.seq!==seq)return null;
        frames.push(row);
      }
    }
    if(stamp!==fileRevision(file))return null;
    plans.delete(file);
    let total=count;
    for(const plan of plans.values())total+=plan.count;
    while(plans.size && (total>MAX_INDEX_ROWS || plans.size>=4)) {
      const first=plans.keys().next().value;
      total-=plans.get(first).count;plans.delete(first);
    }
    plans.set(file,{pages,count});
    dialoguePagePlans.set(store,plans);
    return {frames,skippedBeforeCheckpoint,revision:null};
  } finally {
    fs.closeSync(fd);
  }
}

// The dialog path may tolerate partial log tails. New checkpoints may not
// claim to cover unreadable bytes. Keep a revision across asynchronous work.
function readActiveFramesPaged(store, sessionId, { committing = false } = {}) {
  if (!store || typeof store.dir !== 'function') return null;
  let file;
  try {
    const dir = path.resolve(store.dir(sessionId));
    const root = store.root ? path.resolve(store.root) : path.dirname(dir);
    const rel = path.relative(root, dir);
    if (!rel || rel === '..' || rel.startsWith('..' + path.sep) || path.isAbsolute(rel)) return null;
    file = path.join(dir, 'frames.jsonl');
    const stat = fs.lstatSync(file);
    if (!stat.isFile() || stat.isSymbolicLink()) return null;
  } catch { return null; }

  if (!committing) {
    try {
      const paged = projectVerifiedPages(store,file);
      if (paged) return paged;
    } catch { /* Unsupported or malformed logs use the original, uncached reader. */ }
  }
  const before = committing ? fileRevision(file) : null;
  let malformed = false;
  const scan = (visit, checkpointOnly = false) => {
    const fd = fs.openSync(file, 'r');
    const buffer = Buffer.allocUnsafe(64 * 1024);
    let chunks = [], carried = 0;
    const finishLine = last => {
      const row = carried ? Buffer.concat([...chunks,last], carried + last.length) : last;
      chunks = []; carried = 0;
      // The second pass parses every row and retains malformed-line guards.
      // An escaped JSON string may encode part of the type; never skip it.
      if (checkpointOnly && !row.includes(SUMMARY_FRAME_TYPE) && !row.includes('\\u')) return;
      const line = row.toString('utf8').trim();
      if (!line) return;
      let value;
      try { value = JSON.parse(line); } catch { malformed = true; return; }
      if (!value || typeof value !== 'object' || Array.isArray(value)) { malformed = true; return; }
      visit(value);
    };
    try {
      while (true) {
        const read = fs.readSync(fd, buffer, 0, buffer.length, null);
        if (!read) break;
        const data = buffer.subarray(0, read);
        let start = 0;
        for (let i = data.indexOf(10); i >= 0; i = data.indexOf(10,start)) {
          finishLine(data.subarray(start,i));
          start = i + 1;
        }
        if (start < read) {
          carried += read - start;
          chunks.push(Buffer.from(data.subarray(start)));
        }
      }
      if (carried) finishLine(Buffer.alloc(0));
    } finally { fs.closeSync(fd); }
  };

  let checkpoint = null;
  scan((frame) => {
    if (frame && frame.type === SUMMARY_FRAME_TYPE && frame.kind !== 'dejavu-continuity') checkpoint = frame;
  }, true);
  const selected = [];
  let skippedBeforeCheckpoint = 0;
  const coveredToSeq = checkpoint ? Number(checkpoint.coveredToSeq) : NaN;
  const boundary = checkpoint ? (Number.isFinite(coveredToSeq) ? coveredToSeq : Number(checkpoint.seq)) : -Infinity;
  const referenced = originSeqs(checkpoint);
  keepBoundOrigins(checkpoint,referenced);
  for(const item of quoteRefs(checkpoint))referenced.add(item.seq);
  for (const seq of openQuestionOriginSeqs(checkpoint)) referenced.add(seq);
  // Only the old tool anchors need a second look. Locate their calls on
  // the streamed pass without retaining the rest of the historical body.
  const oldAnchors = new Set((committing && Array.isArray(checkpoint?.compactionFidelity?.restoredItems)
    ? checkpoint.compactionFidelity.restoredItems.slice(0,96) : []).map(f => f?.seq).filter(Number.isSafeInteger));
  const earlierCalls = new Map();
  const lookup=committing && checkpoint ? scalarLookup(checkpoint,sessionId) : null;
  scan((frame) => {
    if(lookup?.needed)lookup.accept(frame);
    if (!frame || frame.type === FRAME.SESSION) return;
    if (frame.type === SUMMARY_FRAME_TYPE) {
      if (checkpoint && frame.seq === checkpoint.seq) selected.push(frame);
      else if (checkpoint) skippedBeforeCheckpoint += 1;
      return;
    }
    if (!isDialogEligibleFrame(frame)) return;
    if (checkpoint && frame.seq === checkpoint.seq) { selected.push(frame); return; }
    if (oldAnchors.has(frame.seq) && Number(frame.seq)<=boundary &&
        (frame.type===FRAME.USER || frame.type===FRAME.ASSISTANT)) {
      selected.push(frame);
      return;
    }
    if (oldAnchors.size && Number(frame.seq) <= boundary && frame.callId) {
      const pair = JSON.stringify([frame.turnId ?? '', frame.callId]);
      if (frame.type === FRAME.TOOL_CALL) {
        // Keep just the call identity, not historical payloads.
        if (earlierCalls.size >= 512 && !earlierCalls.has(pair)) {
          // No eviction followed by accidental reuse of an ambiguous call id.
          // Beyond the scan budget leave the remaining historical anchors intact.
          oldAnchors.clear(); earlierCalls.clear();
        } else earlierCalls.set(pair, earlierCalls.has(pair) ? null : {
          type:frame.type,seq:frame.seq,name:frame.name,turnId:frame.turnId,callId:frame.callId,
          deleted:frame.deleted,redacted:frame.redacted,accessDenied:frame.accessDenied,
          readable:frame.readable,revoked:frame.revoked,pinned:frame.pinned,keepRaw:frame.keepRaw,
          requireExact:frame.requireExact,pending:frame.pending
        });
      } else if (frame.type === FRAME.TOOL_RESULT && oldAnchors.has(frame.seq)) {
        const call = earlierCalls.get(pair);
        if (call) { selected.push(call, frame); return; }
      }
    }
    if (Number.isFinite(Number(frame.seq)) && (Number(frame.seq) > boundary || referenced.has(frame.seq))) selected.push(frame);
    else if (checkpoint) skippedBeforeCheckpoint += 1;
  });
  if (committing && (malformed || before !== fileRevision(file))) {
    return { blocked: malformed ? 'source-incomplete' : 'source-changed' };
  }
  if(lookup?.needed){
    const seen=new Set(selected.map(x=>x.seq));
    for(const [,f] of lookup.matches()) if(!seen.has(f.seq)){selected.push(f);seen.add(f.seq)}
  }
  return { frames: rebindCheckpoint(selected,checkpoint,sessionId,lookup,store.canReadOrigin?.bind(store)),
    skippedBeforeCheckpoint, revision: before ? {file, stamp:before} : null };
}

function cleanSnippet(text, maxLen = 140) {
  const s = String(text || '')
    .replace(/【本轮背景素材】[\s\S]*?【本轮背景素材结束】/g, ' ')
    .replace(/<system-reminder>[\s\S]*?<\/system-reminder>/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
  if (!s || INJECT_NOISE_RE.test(s)) return '';
  return s.length > maxLen ? s.slice(0, maxLen) + '…' : s;
}

/**
 * 确定性提取被压缩段的结构化摘要（零外部依赖、不调 LLM、忠实原文 + 完整门牌）。
 */
export function buildCheckpointSummaryText({
  sessionId,
  frames,
  tailFrames = [],
  reason = 'manual',
  coveredFromSeq = null,
  coveredToSeq = null,
  now = new Date(),
} = {}) {
  const list = Array.isArray(frames) ? frames : [];
  const seqs = list.map((f) => Number(f && f.seq)).filter((n) => Number.isFinite(n));
  const from = Number.isFinite(Number(coveredFromSeq))
    ? Number(coveredFromSeq)
    : (seqs.length ? seqs[0] : 0);
  const to = Number.isFinite(Number(coveredToSeq))
    ? Number(coveredToSeq)
    : (seqs.length ? seqs[seqs.length - 1] : from);

  const ptr = `v4log:${sessionId || 'unknown'}#seq=${from}-${to}`;
  const at = now.toISOString().slice(0, 16).replace('T', ' ') + 'Z';

  const userNotes = [];
  const assistantNotes = [];
  const toolStats = new Map(); // name -> { calls, ok, fail, sample }
  const openItems = [];

  for (const f of list) {
    if (!f) continue;
    if (f.type === SUMMARY_FRAME_TYPE && f.kind === 'dejavu-continuity' && f.text) {
      const s = cleanSnippet(f.text, 120);
      if (s) userNotes.push(s);
    } else if (f.type === SUMMARY_FRAME_TYPE && f.text) {
      const prevLine = String(f.text).split('\n').find((l) => l.includes('门牌') || l.includes('v4log:'));
      if (prevLine) assistantNotes.push('继承前序检查点：' + prevLine.trim().slice(0, 120));
    } else if (f.type === FRAME.SYSTEM && f.kind === 'dejavu-continuity' && f.text) {
      const s = cleanSnippet(f.text, 120);
      if (s) userNotes.push(s);
    } else if (f.type === FRAME.USER) {
      const imgCount = Array.isArray(f.images)
        ? f.images.filter((im) => im && (im.data || im.url || im.image_url)).length
        : 0;
      const s = cleanSnippet(f.text, 120);
      if (s) {
        userNotes.push(imgCount > 0 ? `${s} [附带 ${imgCount} 张图片]` : s);
        if (/[？?]|请|需要|修复|实现|待|继续|下一步/.test(s)) {
          openItems.push(`用户诉求 (seq=${f.seq ?? '?'}): ${s.slice(0, 100)}`);
        }
      } else if (imgCount > 0) {
        userNotes.push(`[附带 ${imgCount} 张图片]`);
      }
    } else if (f.type === FRAME.ASSISTANT) {
      const s = cleanSnippet(f.text, 120);
      if (s) assistantNotes.push(s);
    } else if (f.type === FRAME.TOOL_CALL) {
      const name = String(f.name || 'unknown');
      const cur = toolStats.get(name) || { calls: 0, ok: 0, fail: 0, sample: '' };
      cur.calls += 1;
      toolStats.set(name, cur);
    } else if (f.type === FRAME.TOOL_RESULT) {
      const name = String(f.name || 'unknown');
      const cur = toolStats.get(name) || { calls: 0, ok: 0, fail: 0, sample: '' };
      const body = frameToolText(f);
      const failed = isToolFrameFailed(f);
      if (failed) {
        cur.fail += 1;
        openItems.push(`工具失败 ${name} (seq=${f.seq ?? '?'}): ${cleanSnippet(body, 90)}`);
      } else {
        cur.ok += 1;
      }
      if (!cur.sample) cur.sample = cleanSnippet(body, 70);
      toolStats.set(name, cur);
    }
  }

  const doneLines = [];
  for (const u of userNotes.slice(-4)) doneLines.push('  · 用户：' + u);
  for (const a of assistantNotes.slice(-4)) doneLines.push('  · 助手：' + a);
  if (!doneLines.length) doneLines.push('  · （前段主要为工具调用或控制帧，详见门牌原文）');

  const toolLines = [];
  for (const [name, st] of toolStats.entries()) {
    toolLines.push(`  · ${name} ×${st.calls}（成功 ${st.ok} / 失败 ${st.fail}）${st.sample ? '：' + st.sample : ''}`);
  }
  if (!toolLines.length) {
    toolLines.push('  · 本段未执行工具调用（其中表述仅属讨论，未经工具实证）。');
  }

  const openLines = openItems.slice(-4).map((x) => '  · ' + x);
  if (!openLines.length) {
    openLines.push('  · （截至 ' + at + ' 无显式失败项，请以热尾最新对话为准）');
  }

  const tailStartSeq = Array.isArray(tailFrames) && tailFrames.length ? tailFrames[0].seq : null;
  const nextStepHint = reason === 'huanqi-intervene' || reason === 'huanqi-break'
    ? '换气已隔离前段重复/退化推理污染，请勿重复旧路径，直接切换策略基于下方热尾推进核心目标。'
    : (tailStartSeq != null
      ? `下方紧接未压缩热尾（自 seq=${tailStartSeq} 起），请无缝延续当前任务。`
      : '请结合最新用户输入继续推进。');

  return [
    `> ⛬ 内嵌 Harness 检查点摘要（原因：${reason} · 截至 ${at}）`,
    `【涉及门牌范围】${ptr}（压缩 ${list.length} 帧；原文 100% 保留在只追加帧日志，可用 soul_frame / soul_query 按 seq 精确回取）`,
    '【已完成 / 对话脉络】',
    ...doneLines,
    '【工具与事实证据】',
    ...toolLines.slice(0, 10),
    '【开放未决项】',
    ...openLines,
    `【建议下一步】${nextStepHint}`,
  ].join('\n');
}

/**
 * 校验给定切点 cut 是否完整保护了工具调用配对：
 *   - 热尾首帧不得为 TOOL_RESULT；
 *   - 被压缩段内任意带 callId 的 TOOL_CALL 不得在热尾留下其对应 TOOL_RESULT；
 *   - 热尾内任意带 callId 的 TOOL_RESULT 不得对应被压缩段内的 TOOL_CALL。
 */
function hasBalancedToolPairsAtCut(activeFrames, cut) {
  const n = Array.isArray(activeFrames) ? activeFrames.length : 0;
  if (!Number.isInteger(cut) || cut <= 0 || cut >= n) return false;
  if (activeFrames[cut] && activeFrames[cut].type === FRAME.TOOL_RESULT) return false;
  if (activeFrames[cut - 1] && activeFrames[cut - 1].type === FRAME.TOOL_CALL) {
    // 若压缩段尾帧就是 TOOL_CALL，但热尾中存在 TOOL_RESULT，则大概率把工具调用与回执拆开了
    const tailCallId = activeFrames[cut - 1].callId;
    if (tailCallId) {
      for (let i = cut; i < n; i++) {
        if (activeFrames[i] && activeFrames[i].type === FRAME.TOOL_RESULT && activeFrames[i].callId === tailCallId) {
          return false;
        }
      }
    }
  }
  const headCallIds = new Set();
  for (let i = 0; i < cut; i++) {
    const f = activeFrames[i];
    if (f && f.type === FRAME.TOOL_CALL && f.callId) headCallIds.add(f.callId);
  }
  if (headCallIds.size > 0) {
    for (let i = cut; i < n; i++) {
      const f = activeFrames[i];
      if (f && f.type === FRAME.TOOL_RESULT && f.callId && headCallIds.has(f.callId)) {
        return false;
      }
    }
  }
  return true;
}

/**
 * 调整切点：禁止把一对 TOOL_CALL 和它的 TOOL_RESULT 拆散，确保热尾开头不是孤立 TOOL_RESULT，
 * 且同一组并行 TOOL_CALL/TOOL_RESULT 不会被跨边界截断。
 */
function findSafeCutIndex(activeFrames, targetCut, minTail) {
  const n = activeFrames.length;
  const maxCut = Math.max(1, n - minTail);
  let cut = clamp(Math.floor(targetCut), 1, maxCut);

  const adjustToSafeBoundary = (startCut) => {
    let c = startCut;
    // 如果热尾第一帧是 TOOL_RESULT，或者切点两侧存在跨界 callId 配对，先往前回退到整组 TOOL_CALL 之前
    if (c < n && (!hasBalancedToolPairsAtCut(activeFrames, c))) {
      const tailResultCallIds = new Set();
      for (let i = c; i < n; i++) {
        const f = activeFrames[i];
        if (f && f.type === FRAME.TOOL_RESULT && f.callId) tailResultCallIds.add(f.callId);
      }
      let earliestCrossingCall = c;
      for (let i = 0; i < c; i++) {
        const f = activeFrames[i];
        if (f && f.type === FRAME.TOOL_CALL && f.callId && tailResultCallIds.has(f.callId)) {
          earliestCrossingCall = Math.min(earliestCrossingCall, i);
          break;
        }
      }
      let back = Math.min(c, earliestCrossingCall);
      while (back > 0 && activeFrames[back] && (activeFrames[back].type === FRAME.TOOL_RESULT || activeFrames[back].type === FRAME.TOOL_CALL)) {
        back--;
      }
      const backLandedOnSafeFrame = back > 0
        || (back === 0 && activeFrames[0] && activeFrames[0].type !== FRAME.TOOL_CALL && activeFrames[0].type !== FRAME.TOOL_RESULT);
      if (backLandedOnSafeFrame) {
        const cand = back + 1;
        if (cand >= 1 && cand <= n - 1 && hasBalancedToolPairsAtCut(activeFrames, cand)) {
          return cand;
        }
      }
      // 回退不到安全切点时，尝试向后跳过整段连续 TOOL_CALL / TOOL_RESULT 组
      let fwd = c;
      while (fwd < n && !hasBalancedToolPairsAtCut(activeFrames, fwd)) {
        fwd++;
      }
      if (fwd < n && hasBalancedToolPairsAtCut(activeFrames, fwd)) return fwd;
      return -1;
    }
    return c;
  };

  return adjustToSafeBoundary(cut);
}

/**
 * 对原生内嵌 Harness 会话执行整段检查点压缩（append-only，绝不改写历史帧）。
 *
 * @param {object} opts
 * @param {object} opts.store          SessionStore 实例
 * @param {string} opts.sessionId
 * @param {string} [opts.reason='manual']
 * @param {number} [opts.keepTailFrames=12]
 * @param {number} [opts.ratio=0.5]
 * @param {number} [opts.maxFrames=400]
 * @param {boolean} [opts.force=false]
 * @param {boolean} [opts.dryRun=false]
 */
export const DEFAULT_MIN_COMPACT_TOKENS = 2000;
export const DEFAULT_MIN_SAVED_TOKENS = 1000;
export const CONSERVATION_ANCHORS_HEADER = '【关键信息守恒锚点（Conservation Anchors）】';
const MAX_CONSERVATION_ROWS = 96;
const DEFAULT_TARGETED_REPAIR_MAX_ROWS = 24;
const DEFAULT_TARGETED_REPAIR_MAX_TOKENS = 1200;
const DEFAULT_TARGETED_REPAIR_MAX_MS = 250;
const DEFAULT_TARGETED_REPAIR_NO_IMPROVE_LIMIT = 2;

function anonymousCountsByType(items) {
  const counts = {};
  if (!Array.isArray(items)) return counts;
  for (const item of items) {
    const rawType = item && typeof item === 'object' ? String(item.type || 'unknown') : 'unknown';
    const key = rawType.replace(/[^A-Za-z0-9_-]/g, '_').slice(0, 48) || 'unknown';
    counts[key] = (counts[key] || 0) + 1;
  }
  const sorted = {};
  for (const k of Object.keys(counts).sort()) sorted[k] = counts[k];
  return sorted;
}

function getExactRestoreRequiredCount(auditObj) {
  if (!auditObj || typeof auditObj !== 'object') return 0;
  if (Number.isFinite(Number(auditObj.exactRestoreRequiredCount))) {
    return Math.max(0, Math.floor(Number(auditObj.exactRestoreRequiredCount)));
  }
  return Array.isArray(auditObj.restoreRequired) ? auditObj.restoreRequired.length : 0;
}

function getMissingCriticalCount(auditObj) {
  if (!auditObj || typeof auditObj !== 'object') return 0;
  if (Number.isFinite(Number(auditObj.missingCriticalCount))) {
    return Math.max(0, Math.floor(Number(auditObj.missingCriticalCount)));
  }
  return Array.isArray(auditObj.missingCritical) ? auditObj.missingCritical.length : 0;
}

function extractTemporalVersionQualifiers(text) {
  const s = String(text || '');
  const parts = [];
  const verMatch = s.match(/\bv\d+(?:\.\d+){1,3}(?:-[A-Za-z0-9._-]+)?\b/i);
  if (verMatch) parts.push(`ver=${verMatch[0]}`);
  const dateMatch = s.match(/\b20\d{2}-\d{2}-\d{2}(?:[T\s]\d{2}:\d{2}(?::\d{2})?Z?)?\b/);
  if (dateMatch) parts.push(`at=${dateMatch[0]}`);
  return parts;
}

function buildQualifiedConflictFact(conflict, frameEntries, faithfulFactForUnit) {
  const baseFact = faithfulFactForUnit(conflict);
  if (!baseFact) return '';
  const qualifiers = [];
  const subj = sanitizeAnchorFactText(conflict?.subject || '', 48);
  if (subj) qualifiers.push(`subject=${subj}`);
  const status = String(conflict?.status || 'contradicted').replace(/[^A-Za-z0-9_-]/g, '_');
  qualifiers.push(`status=${status}`);
  const fullSentence = findContainingSentenceInEntries(baseFact, frameEntries, 180) || baseFact;
  qualifiers.push(...extractTemporalVersionQualifiers(fullSentence));
  const condMatch = fullSentence.match(/(?:仅当|除非|如果|若|在.{1,20}时|until|unless|only if|when)\s*[^，。；;]{1,36}/i);
  if (condMatch) qualifiers.push(`cond=${sanitizeAnchorFactText(condMatch[0], 40)}`);
  const qualStr = qualifiers.length ? `[限定:${qualifiers.join('|')}] ` : '';
  return `${qualStr}${baseFact}`;
}

function auditFailureScoreTuple(auditObj) {
  const conflicts = Array.isArray(auditObj?.conflicts) ? auditObj.conflicts.length : 0;
  const exactReq = getExactRestoreRequiredCount(auditObj);
  const missingCrit = getMissingCriticalCount(auditObj);
  const retention = Number(auditObj?.retention || 0);
  const critRetention = Number(auditObj?.criticalRetention || 0);
  return { conflicts, exactReq, missingCrit, retention, critRetention };
}

function isAuditStrictlyBetter(candAudit, baseAudit) {
  const c = auditFailureScoreTuple(candAudit);
  const b = auditFailureScoreTuple(baseAudit);
  if (c.conflicts !== b.conflicts) return c.conflicts < b.conflicts;
  if (c.exactReq !== b.exactReq) return c.exactReq < b.exactReq;
  if (c.missingCrit !== b.missingCrit) return c.missingCrit < b.missingCrit;
  const cRetSum = c.retention + c.critRetention;
  const bRetSum = b.retention + b.critRetention;
  return cRetSum > bRetSum + 1e-6;
}

/**
 * 解析 Huanqi 压缩保真度与密度门控开关（v4.3.2 默认 true；
 * 传 disableFidelityGate: true / enableFidelityGate: false 可干净切回 A0 基线）。
 */
export function isHuanqiFidelityGateEnabled(opts = {}) {
  if (opts && (opts.disableFidelityGate === true || opts.enableFidelityGate === false || opts.disableDirectedInheritance === true)) {
    return false;
  }
  if (opts && opts.enableFidelityGate === true) return true;
  const raw = String(process.env.AGENT_SOUL_HUANQI_FIDELITY_GATE || '').trim().toLowerCase();
  if (raw === 'off' || raw === '0' || raw === 'false') return false;
  return true;
}

function stripRuntimeInjectForFidelity(text) {
  const s = String(text || '').trim();
  if (!s) return '';
  return s
    .split('\n')
    .filter((line) => !INJECT_NOISE_RE.test(line.trim()))
    .join('\n')
    .trim();
}

function extractCompactionSourceEntries(frames) {
  const list = Array.isArray(frames) ? frames : [];
  const entries = [];
  for (const f of list) {
    if (!f || typeof f !== 'object') continue;
    if (f.type === FRAME.SESSION) continue;
    if (f.type === SUMMARY_FRAME_TYPE) {
      // A second checkpoint must carry the exact evidence repaired into the
      // first. Reuse its original seq without indexing the generated wrapper.
      if (f.compactionFidelity?.pass === true && Array.isArray(f.compactionFidelity.restoredItems)) {
        for (const anchor of f.compactionFidelity.restoredItems.slice(0, MAX_CONSERVATION_ROWS)) {
          const text = stripRuntimeInjectForFidelity(anchor?.raw);
          if (text) entries.push({ text, type: 'conserved', seq: Number.isSafeInteger(anchor.seq) ? anchor.seq : null });
        }
      }
      continue;
    }
    if (f.kind === 'dejavu-continuity' || isMachineUser(f)) continue;
    if (f.type === FRAME.EVENT && (f.eventType === 'checkpoint_control' || f.eventType === 'checkpoint_rewind')) continue;
    let raw = '';
    if (f.type === FRAME.TOOL_RESULT) {
      raw = frameToolText(f).slice(0, 2000);
    } else if (typeof f.text === 'string') {
      raw = f.text;
    } else if (typeof f.content === 'string') {
      raw = f.content;
    }
    const cleaned = stripRuntimeInjectForFidelity(raw);
    if (!cleaned) continue;
    entries.push({
      seq: Number.isFinite(Number(f.seq)) ? Number(f.seq) : null,
      type: f.type || 'unknown',
      text: cleaned,
    });
  }
  return entries;
}

function locateSourcePointerForUnit(unit, frameEntries, sessionId, coveredFromSeq, coveredToSeq) {
  const sid = String(sessionId || 'unknown');
  const fallbackPtr = Number.isFinite(Number(coveredFromSeq))
    ? `v4log:${sid}#seq=${coveredFromSeq}-${Number.isFinite(Number(coveredToSeq)) ? coveredToSeq : coveredFromSeq}`
    : `v4log:${sid}#seq=0`;
  if (!Array.isArray(frameEntries) || frameEntries.length === 0) {
    return { seq: null, ptr: fallbackPtr };
  }
  const needles = [
    String(unit?.sourceRaw || unit?.raw || '').trim(),
    String(unit?.sourceValue || unit?.value || '').trim(),
    String(unit?.subject || '').trim(),
  ].filter((n) => n.length >= 2);

  for (const needle of needles) {
    const lowNeedle = needle.toLowerCase();
    for (let i = frameEntries.length - 1; i >= 0; i -= 1) {
      const entry = frameEntries[i];
      if (entry.seq == null) continue;
      const haystack=entry.text.toLowerCase();
      let at=haystack.indexOf(lowNeedle);
      while(at!==-1) {
        const before=haystack[at-1] || '', after=haystack[at+lowNeedle.length] || '';
        const identifier=/[a-z0-9_\/\\-]/i;
        if (!(identifier.test(lowNeedle[0])&&identifier.test(before))
          && !(identifier.test(lowNeedle.at(-1))&&identifier.test(after))) {
          return {seq:entry.seq,ptr:`v4log:${sid}#seq=${entry.seq}`};
        }
        at=haystack.indexOf(lowNeedle,at+lowNeedle.length);
      }
    }
  }
  const firstWithSeq = frameEntries.find((e) => e.seq !== null);
  if (firstWithSeq && frameEntries.length === 1) {
    return { seq: firstWithSeq.seq, ptr: `v4log:${sid}#seq=${firstWithSeq.seq}` };
  }
  return { seq: null, ptr: fallbackPtr };
}

function sanitizeAnchorFactText(raw, maxChars = 150) {
  const s = String(raw || '').replace(/[\r\n]+/g, ' ').replace(/\s+/g, ' ').trim();
  if (!s) return '';
  return s.length > maxChars ? `${s.slice(0, maxChars - 1)}…` : s;
}

function findContainingSentenceInEntries(needle, frameEntries, maxChars = 150) {
  const lowNeedle = String(needle || '').trim().toLowerCase();
  if (!lowNeedle || !Array.isArray(frameEntries)) return '';
  for (let i = frameEntries.length - 1; i >= 0; i -= 1) {
    const text = String(frameEntries[i]?.text || '');
    if (!text.toLowerCase().includes(lowNeedle)) continue;
    const parts = text.split(/(?<=[。！？；;!?\n])|\.(?=\s|$)/);
    for (const p of parts) {
      if (p.toLowerCase().includes(lowNeedle)) {
        const clean = sanitizeAnchorFactText(p, maxChars);
        if (clean) return clean;
      }
    }
    return sanitizeAnchorFactText(text, maxChars);
  }
  return '';
}

/**
 * Huanqi (换气) Compaction Fidelity & Density Gate (v4.3.2).
 *
 * Implements GPT-MAX's Multi-Hop Constant Lower Bound Theorem:
 *   1. Measures retention I(original -> summary), criticalRetention, densityBefore/After/Gain,
 *      missingCritical[], and conflicts[] on every compaction run.
 *   2. When critical high-weight units (file paths, metrics, error codes, ports, explicit
 *      decisions/negations) are dropped or flipped (!audit.pass), appends a compact structured
 *      「关键信息守恒锚点（Conservation Anchors）」 block with primary source frame `seq` pointers,
 *      then re-audits to verify restored retention.
 *   3. Leaves already-faithful summaries untouched (zero unnecessary bloat).
 */
export function applyHuanqiCompactionFidelityGate({
  originalText = '',
  frames = null,
  summaryText = '',
  sessionId = 'unknown',
  coveredFromSeq = null,
  coveredToSeq = null,
  opts = {},
} = {}) {
  const t0 = performance.now();
  const enabled = isHuanqiFidelityGateEnabled(opts);
  const rawSummary = String(summaryText || '');

  if (!enabled) {
    return {
      enabled: false,
      applied: false,
      summaryText: rawSummary,
      fidelity: {
        enabled: false,
        gateVersion: 'v4.3.3',
        preRetention: null,
        retention: null,
        preCriticalRetention: null,
        criticalRetention: null,
        densityBefore: null,
        densityAfter: null,
        densityGain: null,
        netEfficiency: null,
        prePass: true,
        pass: true,
        restoredAnchors: 0,
        restoredItems: [],
        preConflictCount: 0,
        conflictCount: 0,
        preMissingCriticalCount: 0,
        missingCriticalCount: 0,
        preExactRestoreRequiredCount: 0,
        exactRestoreRequiredCount: 0,
        missingCriticalByType: {},
        conflictByType: {},
        targetedRepair: { triggered: false, rounds: 0, addedRows: 0, addedTokens: 0, elapsedMs: 0, stopReason: 'disabled', improved: false, budgetExhausted: false },
        reasons: [],
        elapsedMs: Number((performance.now() - t0).toFixed(4)),
      },
    };
  }

  const sourceEntries = Array.isArray(frames) ? extractCompactionSourceEntries(frames) : [];
  const prior=Array.isArray(frames)?frames.find(f=>f?.type===SUMMARY_FRAME_TYPE&&f.kind!=='dejavu-continuity'):null;
  const quoteFailure=verifyQuotes(prior,opts.originFrames??frames??[],sessionId,opts.canReadOrigin);
  const original = quoteFailure ? {ok:false,reason:quoteFailure} : prepareOriginLedger({
    frames:frames || [], available:opts.originFrames ?? frames ?? [], entries:sourceEntries,
    sid:sessionId,clean:stripRuntimeInjectForFidelity,permit:opts.canReadOrigin,
  });
  if (!original.ok) return {
    enabled:true,applied:false,summaryText:'',
    fidelity:{enabled:true,pass:false,prePass:false,gateVersion:'4.4',restoredAnchors:0,
      restoredItems:[],reasons:[original.reason],elapsedMs:performance.now()-t0},
  };
  const frameEntries = original.entries;
  const sourceText = String(originalText || '').trim() || frameEntries.map((e) => e.text).join('\n');

  if (!sourceText) {
    return {
      enabled: true,
      applied: false,
      summaryText: rawSummary,
      fidelity: {
        enabled: true,
        gateVersion: 'v4.3.3',
        preRetention: 1,
        retention: 1,
        preCriticalRetention: 1,
        criticalRetention: 1,
        densityBefore: 0,
        densityAfter: 0,
        densityGain: 1,
        netEfficiency: 1,
        prePass: true,
        pass: true,
        restoredAnchors: 0,
        restoredItems: [],
        preConflictCount: 0,
        conflictCount: 0,
        preMissingCriticalCount: 0,
        missingCriticalCount: 0,
        preExactRestoreRequiredCount: 0,
        exactRestoreRequiredCount: 0,
        missingCriticalByType: {},
        conflictByType: {},
        targetedRepair: { triggered: false, rounds: 0, addedRows: 0, addedTokens: 0, elapsedMs: 0, stopReason: 'empty_source', improved: false, budgetExhausted: false },
        reasons: [],
        elapsedMs: Number((performance.now() - t0).toFixed(4)),
      },
    };
  }

  const auditOpts = {
    ...(opts && typeof opts.fidelityAuditOpts === 'object' ? opts.fidelityAuditOpts : {}),
    ...(Number.isFinite(Number(opts?.minRetention)) ? { minRetention: Number(opts.minRetention) } : {}),
    ...(Number.isFinite(Number(opts?.minCriticalRetention)) ? { minCriticalRetention: Number(opts.minCriticalRetention) } : {}),
    ...(Number.isFinite(Number(opts?.criticalWeightThreshold)) ? { criticalWeightThreshold: Number(opts.criticalWeightThreshold) } : {}),
    requireCompression: opts?.requireCompression === true,
    minDensityGain: Number.isFinite(Number(opts?.minDensityGain)) ? Number(opts.minDensityGain) : 0,
    minNetEfficiency: Number.isFinite(Number(opts?.minNetEfficiency)) ? Number(opts.minNetEfficiency) : 0,
  };

  const audit = createHuanqiAuditor(sourceText, auditOpts);
  const preAudit = audit(rawSummary);
  // Grow the anchor budget with the audited input. The compact display
  // keeps the complete doorplate on each row; a collection of many
  // receipts should not be held to the same cap as a short personal note.
  const sourceTokens = Math.max(1,estimateTokens(sourceText));
  const maxRestoreAnchors = Number.isFinite(Number(opts?.maxRestoreAnchors))
    ? Math.max(1, Math.min(MAX_CONSERVATION_ROWS, Math.floor(Number(opts.maxRestoreAnchors))))
    : Math.min(MAX_CONSERVATION_ROWS,Math.max(16,Math.ceil(sourceTokens/22)));

  // Map unitId -> unit breakdown so negated critical atoms preserve their negation clause polarity
  const breakdownById = new Map();
  for (const bu of (preAudit.unitBreakdown || [])) {
    if (bu && bu.unitId) breakdownById.set(bu.unitId, bu);
  }
  const faithfulFactForUnit = (u) => {
    const bu = u?.unitId ? breakdownById.get(u.unitId) : null;
    const baseRaw = sanitizeAnchorFactText(u?.sourceRaw || u?.raw || u?.value || '');
    if (bu && bu.polarity === -1 && baseRaw) {
      const fullNegClause = findContainingSentenceInEntries(baseRaw, frameEntries, 160);
      if (fullNegClause) return fullNegClause;
    }
    return baseRaw;
  };

  // Collect dropped/partial high-weight units and flipped/contradicted facts.
  // Priority within strict maxRestoreAnchors budget (never overrun budget, never lower thresholds):
  //   1. conflict_restore  — flipped / contradicted original facts
  //   2. source_condition  — verbatim mandatory user constraints from origin-ledger (untruncated <= 180 chars)
  //   3. critical_restore  — dropped / degraded critical units (paths, metrics, ports, error codes, versions)
  //   4. retention_restore — remaining high-weight units to lift overall retention >= minRetention
  const conflictCandidates = [];
  const criticalCandidates = [];
  const seenKeys = new Set();
  const seenFacts = new Set();

  if (!preAudit.pass) {
    // 1. Highest priority: flipped / contradicted original facts
    for (const c of (preAudit.conflicts || [])) {
      const fact = faithfulFactForUnit(c);
      if (!fact) continue;
      const factLow = fact.toLowerCase();
      const dedupKey = `conflict:${c.type || 'fact'}:${factLow}`;
      if (seenKeys.has(dedupKey) || seenFacts.has(factLow)) continue;
      seenKeys.add(dedupKey);
      seenFacts.add(factLow);
      const loc = locateSourcePointerForUnit(c, frameEntries, sessionId, coveredFromSeq, coveredToSeq);
      conflictCandidates.push({
        kind: 'conflict_restore',
        type: c.type || 'fact',
        status: c.status || 'contradicted',
        weight: 10,
        raw: fact,
        seq: loc.seq,
        ptr: loc.ptr,
        reason: c.reason || 'summary_conflict_flip',
      });
    }
  }

  // 2. Mandatory verbatim user obligations (strictly within maxRestoreAnchors budget, before critical/retention anchors)
  const normalizedRawSummary = normalizeLedgerVisibleText(rawSummary);
  const obligationCandidates = [];
  for (const row of (original.obligations || [])) {
    const rawClause = normalizeLedgerVisibleText(row && row.raw);
    if (!rawClause) continue;
    if (normalizedRawSummary.includes(rawClause)) continue;
    const factLow = rawClause.toLowerCase();
    const dedupKey = `condition:${factLow}`;
    if (seenKeys.has(dedupKey) || seenFacts.has(factLow)) continue;
    seenKeys.add(dedupKey);
    seenFacts.add(factLow);
    obligationCandidates.push({
      seq: row.seq,
      raw: rawClause,
      kind: 'source_condition',
      type: 'condition',
      status: 'missing',
      weight: 9,
      ptr: `v4log:${sessionId}#seq=${row.seq}`,
      reason: 'mandatory_source_condition',
    });
  }

  if (!preAudit.pass) {
    // 3. Dropped or degraded critical units (file paths, metrics, ports, error codes, rules, versions)
    const criticalList = Array.isArray(preAudit.restoreRequired) && preAudit.restoreRequired.length > 0
      ? preAudit.restoreRequired
      : (preAudit.missingCritical || []);
    const sortedCritical = criticalList.slice().sort((a, b) => (Number(b.weight) || 0) - (Number(a.weight) || 0));
    for (const u of sortedCritical) {
      const fact = faithfulFactForUnit(u);
      if (!fact) continue;
      const factLow = fact.toLowerCase();
      const dedupKey = u.key || JSON.stringify([u.type, u.subject, u.value ?? fact, u.polarity]);
      if (seenKeys.has(dedupKey) || seenFacts.has(factLow)) continue;
      // Skip if already verbatim-contained in a scheduled source_condition clause
      if (obligationCandidates.some((ob) => ob.raw.toLowerCase().includes(factLow))) continue;
      seenKeys.add(dedupKey);
      seenFacts.add(factLow);
      const loc = locateSourcePointerForUnit(u, frameEntries, sessionId, coveredFromSeq, coveredToSeq);
      criticalCandidates.push({
        kind: 'critical_restore',
        type: u.type || 'critical',
        status: u.status || 'missing',
        weight: Number(u.weight) || 2.0,
        raw: fact,
        seq: loc.seq,
        ptr: loc.ptr,
        reason: u.status === 'partial' ? 'partial_precision_loss' : 'missing_critical_unit',
      });
    }
  }

  // Share one source pointer across adjacent scalar facts from the SAME
  // frame. Keep different frames, conditions, and different unit types separate.
  // The auditor re-extracts each unit from the final compact representation.
  const groupCandidates = (items) => {
    const groupedOut = [];
    const bundles = new Map();
    const packableTypes = new Set(['identifier', 'metric', 'file_path', 'version', 'error_code']);
    for (const item of items) {
      const canGroup = item.seq != null && packableTypes.has(item.type)
        && (item.kind === 'critical_restore' || item.type === 'metric')
        && !/[;；\n]/.test(item.raw);
      const key = canGroup ? item.ptr + '\0' + item.type : null;
      const bundle = key ? bundles.get(key) : null;
      if (bundle && bundle.unitCount < 6 && bundle.raw.length + item.raw.length + 3 <= 150) {
        bundle.raw += ' ; ' + item.raw;
        bundle.unitCount++;
        if (item.kind === 'conflict_restore') bundle.kind = 'conflict_restore';
      } else {
        const next = { ...item, unitCount: 1 };
        groupedOut.push(next);
        if (key) bundles.set(key, next);
      }
    }
    return groupedOut;
  };

  const groupedPriority = [
    ...groupCandidates(conflictCandidates),
    ...obligationCandidates.map((it) => ({ ...it, unitCount: 1 })),
    ...groupCandidates(criticalCandidates),
  ];
  const restoredItems = groupedPriority.slice(0, maxRestoreAnchors);
  let finalSummaryText = rawSummary;
  let finalAudit = preAudit;
  let applied = false;

  const appendAnchorLines = (baseText, items) => {
    const anchorLines = items.map((item) => {
      const tag = item.kind === 'conflict_restore'
        ? `conflict-restore/${item.type}`
        : (item.kind === 'conflict_qualified' ? `conflict-qualified/${item.type}` : item.type);
      return `- ${item.raw} ; [${tag}] ${item.ptr}`;
    });
    if (baseText.includes(CONSERVATION_ANCHORS_HEADER)) {
      return `${baseText.trimEnd()}\n${anchorLines.join('\n')}`;
    }
    return `${baseText.trimEnd()}\n\n${[CONSERVATION_ANCHORS_HEADER, ...anchorLines].join('\n')}`;
  };

  if (restoredItems.length > 0) {
    finalSummaryText = appendAnchorLines(rawSummary, restoredItems);
    finalAudit = audit(finalSummaryText);
    applied = true;
  }

  // Second pass: targeted fidelity repair triggered NOT only when retention < threshold,
  // but also when retention ratios pass while exactRestoreRequiredCount > 0 or conflictCount > 0.
  // Enforces triple hard caps (maxRows, maxTokens, maxMs) + consecutive no-improve early stop.
  // NEVER raises MAX_CONSERVATION_ROWS above 96 and NEVER lowers fidelity gate thresholds.
  const effectiveMinRetention = Number.isFinite(Number(auditOpts.minRetention))
    ? Number(auditOpts.minRetention)
    : (finalAudit.thresholds?.minRetention ?? 0.75);
  const repairMaxRowsCap = Number.isFinite(Number(opts?.targetedRepairMaxRows))
    ? Math.max(0, Math.floor(Number(opts.targetedRepairMaxRows)))
    : DEFAULT_TARGETED_REPAIR_MAX_ROWS;
  const repairMaxTokensCap = Number.isFinite(Number(opts?.targetedRepairMaxTokens))
    ? Math.max(0, Math.floor(Number(opts.targetedRepairMaxTokens)))
    : DEFAULT_TARGETED_REPAIR_MAX_TOKENS;
  const repairMaxMsCap = Number.isFinite(Number(opts?.targetedRepairMaxMs))
    ? Math.max(1, Number(opts.targetedRepairMaxMs))
    : DEFAULT_TARGETED_REPAIR_MAX_MS;
  const repairNoImproveLimit = Number.isFinite(Number(opts?.targetedRepairMaxNoImproveSteps))
    ? Math.max(1, Math.floor(Number(opts.targetedRepairMaxNoImproveSteps)))
    : DEFAULT_TARGETED_REPAIR_NO_IMPROVE_LIMIT;

  const needsTargetedRepair = !finalAudit.pass && (
    finalAudit.retention < effectiveMinRetention
    || getExactRestoreRequiredCount(finalAudit) > 0
    || (Array.isArray(finalAudit.conflicts) && finalAudit.conflicts.length > 0)
  );
  const initialRemainingBudget = Math.max(0, maxRestoreAnchors - restoredItems.length);
  const repairPlanValidation = opts?.repairPlanBridge
    ? validateTargetedRepairPlanBridge(opts.repairPlanBridge)
    : null;

  const targetedRepair = {
    triggered: false,
    rounds: 0,
    addedRows: 0,
    addedTokens: 0,
    elapsedMs: 0,
    stopReason: 'not_needed',
    maxRows: Math.min(initialRemainingBudget, repairMaxRowsCap),
    maxTokens: repairMaxTokensCap,
    maxMs: repairMaxMsCap,
    noImproveStop: false,
    improved: false,
    budgetExhausted: !finalAudit.pass && initialRemainingBudget === 0,
    ...(repairPlanValidation ? { repairPlanValidation } : {}),
  };

  // Deduplication keyed on (seq, ptr, type, normalizedFact, qualifiers)
  // so verified identical evidence is reused while cross-time / cross-version / cross-seq
  // changes are NEVER collapsed.
  const verifiedEvidenceKeys = new Set();
  for (const existing of restoredItems) {
    const qual = extractTemporalVersionQualifiers(existing.raw).join('|');
    verifiedEvidenceKeys.add(`${existing.seq ?? 'none'}\0${existing.ptr || ''}\0${existing.type || ''}\0${String(existing.raw || '').toLowerCase()}\0${qual}`);
  }

  if (needsTargetedRepair) {
    if (initialRemainingBudget === 0 || targetedRepair.maxRows === 0) {
      targetedRepair.stopReason = 'row_budget_exhausted';
      targetedRepair.budgetExhausted = true;
    } else if (repairMaxTokensCap === 0) {
      targetedRepair.stopReason = 'token_budget_exhausted';
      targetedRepair.budgetExhausted = true;
    } else {
      targetedRepair.triggered = true;
      const repairT0 = performance.now();
      let noImproveSteps = 0;
      const maxRounds = Math.min(6, targetedRepair.maxRows);

      while (!finalAudit.pass && targetedRepair.rounds < maxRounds) {
        const elapsed = performance.now() - repairT0;
        if (elapsed >= repairMaxMsCap) {
          targetedRepair.stopReason = 'time_budget_exhausted';
          targetedRepair.budgetExhausted = true;
          break;
        }
        const remRows = targetedRepair.maxRows - targetedRepair.addedRows;
        const remTokens = repairMaxTokensCap - targetedRepair.addedTokens;
        if (remRows <= 0) {
          targetedRepair.stopReason = 'row_budget_exhausted';
          targetedRepair.budgetExhausted = true;
          break;
        }
        if (remTokens <= 0) {
          targetedRepair.stopReason = 'token_budget_exhausted';
          targetedRepair.budgetExhausted = true;
          break;
        }

        const roundCandidates = [];
        const pushRoundItem = (item) => {
          if (roundCandidates.length >= remRows) return false;
          const qual = extractTemporalVersionQualifiers(item.raw).join('|');
          const evKey = `${item.seq ?? 'none'}\0${item.ptr || ''}\0${item.type || ''}\0${String(item.raw || '').toLowerCase()}\0${qual}`;
          if (verifiedEvidenceKeys.has(evKey)) return false;
          const estLineTokens = estimateTokens(`- ${item.raw} ; [${item.kind}/${item.type}] ${item.ptr}`);
          if (targetedRepair.addedTokens + roundCandidates.reduce((a, x) => a + x._estTok, 0) + estLineTokens > repairMaxTokensCap) {
            return false;
          }
          verifiedEvidenceKeys.add(evKey);
          roundCandidates.push({ ...item, _estTok: estLineTokens });
          return true;
        };

        // 1. Conflict qualification: preserve seq/time/version/subject/polarity/condition boundary.
        //    NEVER auto-adopt latest value to overwrite historical constraints.
        for (const c of (finalAudit.conflicts || [])) {
          if (roundCandidates.length >= remRows) break;
          const qFact = buildQualifiedConflictFact(c, frameEntries, faithfulFactForUnit);
          if (!qFact) continue;
          const loc = locateSourcePointerForUnit(c, frameEntries, sessionId, coveredFromSeq, coveredToSeq);
          pushRoundItem({
            kind: 'conflict_qualified',
            type: c.type || 'proposition',
            status: c.status || 'contradicted',
            weight: 10,
            raw: qFact,
            seq: loc.seq,
            ptr: loc.ptr,
            reason: c.reason || 'conflict_qualified_preserve_boundary',
          });
        }

        // 2. Exact restore required units (status !== SUPPORTED or support < 1), preserving seq/ptr & polarity
        const exactList = Array.isArray(finalAudit.restoreRequired) ? finalAudit.restoreRequired : [];
        for (const u of exactList.slice().sort((a, b) => (Number(b.weight) || 0) - (Number(a.weight) || 0))) {
          if (roundCandidates.length >= remRows) break;
          const fact = faithfulFactForUnit(u);
          if (!fact) continue;
          const loc = locateSourcePointerForUnit(u, frameEntries, sessionId, coveredFromSeq, coveredToSeq);
          pushRoundItem({
            kind: 'critical_restore',
            type: u.type || 'critical',
            status: u.status || 'missing',
            weight: Number(u.weight) || 2.0,
            raw: fact,
            seq: loc.seq,
            ptr: loc.ptr,
            reason: 'exact_restore_required',
          });
        }

        // 3. Remaining missing/partial units when retention < effectiveMinRetention
        if (finalAudit.retention < effectiveMinRetention) {
          const secondaryMissing = (finalAudit.unitBreakdown || [])
            .filter((u) => u && (u.status === 'missing' || u.status === 'partial') && Number(u.weight) >= 1.0)
            .sort((a, b) => b.weight * (1 - b.support) - a.weight * (1 - a.support));
          for (const u of secondaryMissing) {
            if (roundCandidates.length >= remRows) break;
            const fact = faithfulFactForUnit(u);
            if (!fact) continue;
            const loc = locateSourcePointerForUnit(u, frameEntries, sessionId, coveredFromSeq, coveredToSeq);
            const dedupKey = u.key || JSON.stringify([u.type, u.subject, u.value ?? fact, u.polarity, loc.seq]);
            if (seenKeys.has(dedupKey) && seenFacts.has(fact.toLowerCase())) continue;
            seenKeys.add(dedupKey);
            seenFacts.add(fact.toLowerCase());
            pushRoundItem({
              kind: 'retention_restore',
              type: u.type || 'proposition',
              status: u.status,
              weight: Number(u.weight) || 1.2,
              raw: fact,
              seq: loc.seq,
              ptr: loc.ptr,
              reason: 'retention_below_threshold',
            });
          }
        }

        if (roundCandidates.length === 0) {
          targetedRepair.stopReason = (targetedRepair.addedTokens >= repairMaxTokensCap)
            ? 'token_budget_exhausted'
            : 'no_more_repair_candidates';
          break;
        }

        targetedRepair.rounds += 1;
        const cleanRoundItems = roundCandidates.map(({ _estTok, ...rest }) => rest);
        const roundTokens = roundCandidates.reduce((a, x) => a + x._estTok, 0);
        const trialSummary = appendAnchorLines(finalSummaryText, cleanRoundItems);
        const trialAudit = audit(trialSummary);

        targetedRepair.addedRows += cleanRoundItems.length;
        targetedRepair.addedTokens += roundTokens;

        if (trialAudit.pass || isAuditStrictlyBetter(trialAudit, finalAudit)) {
          restoredItems.push(...cleanRoundItems);
          finalSummaryText = trialSummary;
          finalAudit = trialAudit;
          applied = true;
          targetedRepair.improved = true;
          noImproveSteps = 0;
          if (finalAudit.pass) {
            targetedRepair.stopReason = 'passed';
            break;
          }
        } else {
          noImproveSteps += 1;
          if (noImproveSteps >= repairNoImproveLimit) {
            targetedRepair.noImproveStop = true;
            targetedRepair.stopReason = 'early_stop_no_improvement';
            break;
          }
        }
      }

      if (targetedRepair.stopReason === 'not_needed') {
        targetedRepair.stopReason = finalAudit.pass ? 'passed' : 'max_rounds_reached';
      }
      targetedRepair.elapsedMs = Number((performance.now() - repairT0).toFixed(4));
    }
  }

  // Never approve an empty proposed summary solely because the repair pass
  // could reconstruct a subset of the anchors. Preserve the original window.
  if (!rawSummary.trim()) {
    finalAudit = { ...finalAudit, pass: false, reasons: ['empty_summary', ...finalAudit.reasons] };
  }

  // Final pass: if any obligation still remained absent and budget still has room (e.g. edge formatting),
  // repair strictly within maxRestoreAnchors budget before final check.
  let lateConditionAdded = false;
  for (const row of (original.obligations || [])) {
    const rawClause = normalizeLedgerVisibleText(row && row.raw);
    if (!rawClause || normalizeLedgerVisibleText(finalSummaryText).includes(rawClause)) continue;
    if (restoredItems.length >= maxRestoreAnchors) break;
    const restored = { ...row, raw: rawClause, kind: 'source_condition', type: 'condition', ptr: `v4log:${sessionId}#seq=${row.seq}` };
    restoredItems.push(restored);
    finalSummaryText = appendAnchorLines(finalSummaryText, [restored]);
    applied = true;
    lateConditionAdded = true;
  }
  if (rawSummary.trim() && lateConditionAdded) finalAudit = audit(finalSummaryText);

  // A bounded second proposal, charged to the same repair limits. Keep
  // the previous proposed text if the quotes cannot pass the original gate.
  if (opts.allowDialogueRepair === true && !finalAudit.pass && rawSummary.trim()
      && preAudit.retention < effectiveMinRetention && targetedRepair.elapsedMs < repairMaxMsCap
      && !original.inspect(finalSummaryText).failure && !getExactRestoreRequiredCount(finalAudit)) {
    const start = performance.now();
    const room = Math.min(maxRestoreAnchors-restoredItems.length, targetedRepair.maxRows-targetedRepair.addedRows);
    const remaining = repairMaxTokensCap-targetedRepair.addedTokens;
    const lines = quoteMissingDialogue({
      entries:frameEntries, breakdown:finalAudit.unitBreakdown, available:opts.originFrames,
      permit:opts.canReadOrigin, sessionId, countTokens:estimateTokens, already:finalSummaryText,
      maxRows:Math.max(0,room), maxTokens:Math.max(0,remaining-12),
      deadline:start+repairMaxMsCap-targetedRepair.elapsedMs
    });
    if(lines.length) {
      const appendix = '\n【对话摘录，仅供核对】\n'+lines.map(x=>x.text).join('\n');
      const proposed = finalSummaryText+appendix;
      const cost = estimateTokens(appendix);
      const result = cost<=remaining && !original.inspect(proposed).failure ? audit(proposed) : null;
      if(result?.pass && targetedRepair.elapsedMs+performance.now()-start <= repairMaxMsCap) {
        finalSummaryText=proposed;
        finalAudit=result; applied=true;
        restoredItems.push(...lines.map(x=>x.entry));
        targetedRepair.addedRows+=lines.length; targetedRepair.addedTokens+=cost;
        targetedRepair.improved=true; targetedRepair.triggered=true;
        targetedRepair.stopReason='verified_dialogue'; targetedRepair.budgetExhausted=false;
      }
    }
    targetedRepair.elapsedMs=Number((targetedRepair.elapsedMs+performance.now()-start).toFixed(4));
  }

  let dialogueBlock=null;
  if (opts.allowDialogueRepair===true && rawSummary.trim() && !finalAudit.pass &&
      opts.dialogueBudget>0 && frameEntries.length<=maxRestoreAnchors) {
    const block=quoteDialogueBlock({
      entries:frameEntries,available:opts.originFrames,permit:opts.canReadOrigin,sessionId,
      maxRows:maxRestoreAnchors,countTokens:estimateTokens,tokenBudget:opts.dialogueBudget
    });
    if(block){
      // Reallocate the common budget between a timeline and attributed
      // excerpts. Tier compaction preserves the recent events, open items,
      // reversals, and task handoff. The full state remains on disk.
      const head=opts.renderDialogueTimeline?.(block.tokens) ?? rawSummary;
      const proposed=head+block.appendix;
      const check=original.inspect(proposed);
      const result=check.failure?null:audit(proposed);
      if(result?.pass && !result.conflicts.length && !getExactRestoreRequiredCount(result)){
        finalAudit=result;
        finalSummaryText=proposed;
        restoredItems.splice(0,restoredItems.length,...block.items);
        dialogueBlock={rows:block.items.length,tokens:block.tokens,allReopened:true,
          timelineTokens:estimateTokens(head),tiered:head!==rawSummary};
        applied=true;
      }
    }
  }

  let preservedUsers = 0;
  if (finalAudit.pass && !dialogueBlock && opts.allowDialogueRepair===true &&
      opts.spareSpeechTokens>0 && maxRestoreAnchors>restoredItems.length &&
      !original.inspect(finalSummaryText).failure) {
    // Reopen a conserved excerpt only if its exact prior receipt survived
    // the active ledger. A retired value, arbitrary scalar or assistant
    // response must never acquire user authority on the next handoff.
    const inherited = new Map(quoteRefs(prior).filter(x=>x.type==='user').map(x=>[x.seq,x]));
    const eligible = [], carried = [];
    const retired = new Set(original.origins?.retired || []);
    for (const e of frameEntries) {
      if (retired.has(e.seq)) continue;
      const previous=inherited.get(e.seq);
      if (previous && (e.type==='user'||e.type==='conserved') && e.text===previous.raw) {
        carried.push({...e,type:'user'});
      } else if (e.type==='user') eligible.push(e);
    }
    const cap=maxRestoreAnchors-restoredItems.length;
    const common={available:opts.originFrames,permit:opts.canReadOrigin,sessionId,maxRows:cap,
      countTokens:estimateTokens,already:finalSummaryText};
    const existing=estimateTokens(finalSummaryText);
    const remaining=Math.floor((opts.spareSpeechTokens-existing)/4);
    // For unexpired prior quotes, reserve their cost before deciding whether
    // this checkpoint is profitable. Do not silently trade them for a small
    // gain. The ordinary net-savings gate below still has the last word.
    const preservedBudget = Math.min(opts.dialogueBudget,Math.floor((opts.beforeSavingsLimit-existing)/4));
    const retained=carried.length && preservedBudget>remaining
      ? quoteOmittedUsers({...common,entries:carried,tokenBudget:preservedBudget}) : null;
    const reserve=retained && retained.tokens>remaining;
    const extra=reserve ? retained : quoteOmittedUsers({...common,entries:eligible.concat(carried),
      tokenBudget:Math.min(remaining,opts.dialogueBudget)});
    if(extra) {
      const proposed=finalSummaryText+extra.appendix;
      const result=estimateTokens(proposed)<=(reserve?opts.beforeSavingsLimit:opts.spareSpeechTokens) &&
        !original.inspect(proposed).failure
        ? audit(proposed) : null;
      if(result?.pass && !getExactRestoreRequiredCount(result) && !result.conflicts.length &&
          result.retention>=finalAudit.retention && result.criticalRetention>=finalAudit.criticalRetention) {
        finalSummaryText=proposed;
        finalAudit=result;
        restoredItems.push(...extra.items);
        preservedUsers=extra.items.length;
        applied=true;
      }
    }
  }

  const reverseCheck = typeof original.inspect === 'function'
    ? original.inspect(finalSummaryText)
    : {
        failure: original.check(finalSummaryText),
        obligationCount: Array.isArray(original.obligations) ? original.obligations.length : 0,
        missingObligationCount: 0,
        missingObligationSeqs: [],
      };
  if (reverseCheck.failure) {
    finalAudit = { ...finalAudit, pass: false, reasons: [...finalAudit.reasons, reverseCheck.failure] };
  }
  const restoreBudgetRemaining = Math.max(0, maxRestoreAnchors - restoredItems.length);
  const hasPrevOpenQuestions = Boolean(
    opts?.previousOpenQuestionsManifest ||
    (Array.isArray(frames) && frames.some((f) => f?.type === 'summary' && f.kind !== 'dejavu-continuity' && f?.compactionFidelity?.openQuestions))
  );
  const hasIncomingOpenQuestions = Array.isArray(opts?.openQuestions) && opts.openQuestions.length > 0;
  // Cross-generation Open-Questions handoff runs strictly as a metadata-only sidecar:
  //   - NEVER modifies finalSummaryText (guards Issue #80 stable prefix cache);
  //   - NEVER consumes maxRestoreAnchors conservation anchor slots;
  //   - ALWAYS re-verifies every origin frame against live integrity & permit(frame).
  const openQuestionsOut = (hasPrevOpenQuestions || hasIncomingOpenQuestions)
    ? prepareOpenQuestionsHandoff({
        frames: frames || [],
        available: opts.originFrames ?? frames ?? [],
        previousManifest: opts?.previousOpenQuestionsManifest ?? null,
        incomingQuestions: hasIncomingOpenQuestions ? opts.openQuestions : [],
        sid: sessionId,
        clean: stripRuntimeInjectForFidelity,
        permit: opts.canReadOrigin,
        evidenceView: opts?.openQuestionsEvidenceView ?? null,
        nowTick: opts?.openQuestionsNowTick ?? null,
      })
    : null;
  return {
    enabled: true,
    applied,
    summaryText: finalSummaryText,
    fidelity: {
      enabled: true,
      gateVersion: 'v4.5.1',
      ...(original.origins ? { origins: original.origins } : {}),
      ...(dialogueBlock ? {dialogueBlock} : {}),
      ...(preservedUsers ? {preservedUsers} : {}),
      ...(openQuestionsOut?.ok && openQuestionsOut.manifest ? { openQuestions: openQuestionsOut.manifest } : {}),
      ...(openQuestionsOut && !openQuestionsOut.ok ? { openQuestionsError: openQuestionsOut.reason } : {}),
      preRetention: preAudit.retention,
      retention: finalAudit.retention,
      preCriticalRetention: preAudit.criticalRetention,
      criticalRetention: finalAudit.criticalRetention,
      densityBefore: finalAudit.densityBefore,
      densityAfter: finalAudit.densityAfter,
      densityGain: finalAudit.densityGain,
      netEfficiency: finalAudit.netEfficiency,
      prePass: preAudit.pass,
      pass: finalAudit.pass,
      restoreBudget: maxRestoreAnchors,
      restoredAnchors: restoredItems.length,
      restoreBudgetRemaining,
      obligationCount: reverseCheck.obligationCount,
      missingObligationCount: reverseCheck.missingObligationCount,
      missingObligationSeqs: reverseCheck.missingObligationSeqs,
      restoredItems,
      preConflictCount: preAudit.conflicts.length,
      conflictCount: finalAudit.conflicts.length,
      preMissingCriticalCount: getMissingCriticalCount(preAudit),
      missingCriticalCount: getMissingCriticalCount(finalAudit),
      preExactRestoreRequiredCount: getExactRestoreRequiredCount(preAudit),
      exactRestoreRequiredCount: getExactRestoreRequiredCount(finalAudit),
      preMissingCriticalByType: preAudit.missingCriticalByType || anonymousCountsByType(preAudit.missingCritical),
      missingCriticalByType: finalAudit.missingCriticalByType || anonymousCountsByType(finalAudit.missingCritical),
      preConflictByType: preAudit.conflictByType || anonymousCountsByType(preAudit.conflicts),
      conflictByType: finalAudit.conflictByType || anonymousCountsByType(finalAudit.conflicts),
      targetedRepair,
      reasons: finalAudit.reasons,
      elapsedMs: Number((performance.now() - t0).toFixed(4)),
    },
  };
}

function planNativeCompaction({
  store,
  sessionId,
  reason = 'manual',
  keepTailFrames = DEFAULT_CONTEXT_MANAGER_OPTS.keepTailFrames,
  ratio = DEFAULT_CONTEXT_MANAGER_OPTS.compactRatio,
  maxFrames = 400,
  force = false,
  dryRun = false,
  budgetTokens = undefined,
  minCompactTokens = undefined,
  minSavedTokens = undefined,
  rejectNonPositiveSavings = false,
  cacheBreakEven = undefined,
  enforceCacheBreakEven = false,
  expectedTurnsRemaining = undefined,
  cacheBreakPenaltyRatio = undefined,
  usageRatio = undefined,
} = {}) {
  const sid = String(sessionId || '').trim();
  if (!store || !sid) {
    return { done: true, result: { ok: false, compacted: false, error: 'compactNativeSession 需要有效的 store 与 sessionId' } };
  }

  let rawFrames = null;
  let revision = null;
  try {
    const paged = readActiveFramesPaged(store, sid, { committing: true });
    if (paged?.blocked) return { done:true, result:staleCompaction(sid,paged.blocked,dryRun) };
    revision = paged?.revision ?? null;
    rawFrames = paged ? paged.frames : null;
    if (rawFrames === null && typeof store.exists === 'function' && !store.exists(sid)) {
      rawFrames = null;
    } else if (rawFrames === null && typeof store.load === 'function') {
      const s = store.load(sid);
      rawFrames = s ? s.frames : null;
      if(Array.isArray(rawFrames)){
        revision={digest:sha256Hex(JSON.stringify(rawFrames))};
        const checkpoint=rawFrames.findLast(f=>f?.type===SUMMARY_FRAME_TYPE&&f.kind!=='dejavu-continuity');
        if(checkpoint) {
          const lookup=scalarLookup(checkpoint,sid);
          if(lookup.needed){
            for(const frame of rawFrames) lookup.accept(frame);
            rawFrames=rebindCheckpoint(rawFrames,checkpoint,sid,lookup,store.canReadOrigin?.bind(store));
          }
        }
      }
    } else if (rawFrames === null && typeof store.tailFrames === 'function') {
      const t = store.tailFrames(sid, Math.max(60, Number(maxFrames) || 400));
      rawFrames = t ? t.frames : null;
    } else if (rawFrames === null && typeof store.recent === 'function') {
      rawFrames = store.recent(sid, Math.max(60, Number(maxFrames) || 400));
    }
  } catch (e) {
    return { done: true, result: { ok: false, compacted: false, error: '读取会话帧失败：' + String((e && e.message) || e) } };
  }

  if (!rawFrames) {
    return { done: true, result: { ok: false, compacted: false, code: 'NOT_FOUND', error: '会话不存在：' + sid } };
  }

  const bound=inspectBoundEvidence(rawFrames,sid,store.canReadOrigin?.bind(store));
  if (bound && !bound.ok) return { done:true, result:staleCompaction(sid,bound.reason,dryRun) };
  const bindings=bound ? { refs:bound.refs, tokens:bound.residency?estimateTokens(bound.residency):0 } : null;
  if (bound) {
    // Hash the unfiltered input. Keep mutable records out of the timeline,
    // thread summary and worker; model input reopens the source by sequence.
    if (!revision && typeof store.load === 'function') revision={digest:sha256Hex(JSON.stringify(rawFrames))};
    rawFrames=rawFrames.filter(row=>!bound.managed.has(row.seq));
  }
  const { frames: active } = selectActiveWindowFrames(rawFrames);
  const totalActive = active.length;
  let keepTail = Math.max(2, Math.floor(Number(keepTailFrames) || DEFAULT_CONTEXT_MANAGER_OPTS.keepTailFrames));
  if (force && totalActive >= 4 && totalActive <= keepTail) {
    keepTail = Math.max(2, Math.floor(totalActive / 2));
  }

  if (totalActive <= keepTail) {
    return {
      done: true,
      result: {
        ok: true,
        compacted: false,
        wouldCommit: false,
        dryRun: Boolean(dryRun),
        sessionId: sid,
        reason: 'below-min-frames',
        skippedReason: 'below-min-frames',
        fidelityBlockDetails: null,
        activeFrames: totalActive,
        keepTailFrames: keepTail,
        savedTokens: 0,
      },
    };
  }

  const safeRatio = clamp(Number(ratio) || DEFAULT_CONTEXT_MANAGER_OPTS.compactRatio, 0.2, 0.85);
  const desiredCut = Math.max(1, Math.min(totalActive - keepTail, Math.ceil(totalActive * safeRatio)));
  const cut = findSafeCutIndex(active, desiredCut, Math.min(keepTail, Math.max(1, totalActive - 1)));
  if (cut <= 0 || cut >= totalActive) {
    return {
      done: true,
      result: {
        ok: true,
        compacted: false,
        wouldCommit: false,
        dryRun: Boolean(dryRun),
        sessionId: sid,
        reason: 'no-safe-cut-point',
        skippedReason: 'no-safe-cut-point',
        fidelityBlockDetails: null,
        activeFrames: totalActive,
        keepTailFrames: keepTail,
        savedTokens: 0,
      },
    };
  }

  const normReason = String(reason || 'manual');
  const autoGuard = !force && normReason === 'watermark';
  const bTok = Number(budgetTokens);
  const hasTinyBudget = Number.isFinite(bTok) && bTok > 0 && bTok < 16000;
  const defaultMinCompact = hasTinyBudget ? Math.min(DEFAULT_MIN_COMPACT_TOKENS, Math.floor(bTok * 0.30)) : DEFAULT_MIN_COMPACT_TOKENS;
  const defaultMinSaved = hasTinyBudget ? Math.min(DEFAULT_MIN_SAVED_TOKENS, Math.floor(bTok * 0.15)) : DEFAULT_MIN_SAVED_TOKENS;
  const effMinCompactTokens = Number.isFinite(Number(minCompactTokens))
    ? Math.max(0, Math.floor(Number(minCompactTokens)))
    : (autoGuard ? defaultMinCompact : 0);
  const effMinSavedTokens = Number.isFinite(Number(minSavedTokens))
    ? Math.max(0, Math.floor(Number(minSavedTokens)))
    : (autoGuard ? defaultMinSaved : 0);

  const autoRejectNonPositive = normReason === 'watermark'
    || normReason === 'huanqi-break'
    || normReason === 'huanqi-intervene';
  const built = buildCompactionSlicePlan({
    sid,
    rawFrames,
    bindings,
    active,
    cut,
    keepTail,
    reason: normReason,
    force: Boolean(force),
    dryRun: Boolean(dryRun),
    budgetTokens: Number.isFinite(bTok) && bTok > 0 ? bTok : undefined,
    minCompactTokens: effMinCompactTokens,
    minSavedTokens: effMinSavedTokens,
    rejectNonPositiveSavings: Boolean(rejectNonPositiveSavings || autoRejectNonPositive),
    cacheBreakEven,
    enforceCacheBreakEven: Boolean(enforceCacheBreakEven),
    expectedTurnsRemaining,
    cacheBreakPenaltyRatio,
    usageRatio,
  });

  if (!force && effMinCompactTokens > 0 && built.toCompactTokens < effMinCompactTokens) {
    return {
      done: true,
      result: {
        ok: true,
        compacted: false,
        wouldCommit: false,
        dryRun: Boolean(dryRun),
        sessionId: sid,
        reason: normReason,
        skippedReason: 'low-savings',
        fidelityBlockDetails: null,
        activeFrames: totalActive,
        keepTailFrames: keepTail,
        toCompactTokens: built.toCompactTokens,
        savedTokens: 0,
      },
    };
  }

  // In-memory stores have no stat identity. A deterministic digest also
  // detects mutation of a frame in place without an append.
  if (!revision && typeof store.load === 'function') revision = { digest: sha256Hex(JSON.stringify(rawFrames)) };
  built.revision = revision;
  return built;
}

function staleCompaction(sid, skippedReason, dryRun=false) {
  return {ok:true,sessionId:sid,dryRun:Boolean(dryRun),wouldCommit:false,compacted:false,
    skippedReason,reason:skippedReason,savedTokens:0,fidelityBlockDetails:null};
}

function sameCompactionSource(store, plan) {
  try {
    const v=plan.revision;
    if (v?.file && fileRevision(v.file)!==v.stamp) return false;
    if (v?.digest && sha256Hex(JSON.stringify(store.load(plan.sid)?.frames))!==v.digest) return false;
    return true;
  } catch { return false; }
}

function buildCompactionSlicePlan({
  sid,
  rawFrames,
  bindings = null,
  active,
  cut,
  keepTail,
  reason,
  force,
  dryRun,
  budgetTokens = undefined,
  minCompactTokens = 0,
  minSavedTokens = 0,
  rejectNonPositiveSavings = false,
  cacheBreakEven = undefined,
  enforceCacheBreakEven = false,
  expectedTurnsRemaining = undefined,
  cacheBreakPenaltyRatio = undefined,
  usageRatio = undefined,
}) {
  const toCompact = active.slice(0, cut);
  const tailKept = active.slice(cut);
  const toCompactTokens = toCompact.reduce((acc, f) => acc + frameTokens(f), 0);
  const firstFrame = toCompact[0];
  const lastFrame = toCompact[toCompact.length - 1];
  const coveredFromSeq = (firstFrame && firstFrame.type === SUMMARY_FRAME_TYPE && Number.isFinite(Number(firstFrame.coveredFromSeq)))
    ? Number(firstFrame.coveredFromSeq)
    : (Number.isFinite(Number(firstFrame && firstFrame.seq)) ? Number(firstFrame.seq) : 0);
  const coveredToSeq = (lastFrame && lastFrame.type === SUMMARY_FRAME_TYPE && Number.isFinite(Number(lastFrame.coveredToSeq)))
    ? Number(lastFrame.coveredToSeq)
    : (Number.isFinite(Number(lastFrame && lastFrame.seq)) ? Number(lastFrame.seq) : coveredFromSeq);
  const tailStartSeq = tailKept.length && Number.isFinite(Number(tailKept[0].seq))
    ? Number(tailKept[0].seq)
    : null;
  // Pinned evidence remains resident and must not be counted as savings.
  const beforeTokens = active.reduce((acc, f) => acc + frameTokens(f), bindings?.tokens || 0);
  const tailTokens = tailKept.reduce((acc, f) => acc + frameTokens(f), bindings?.tokens || 0);
  return {
    done: false,
    sid,
    rawFrames,
    bindings,
    active,
    cut,
    keepTail,
    toCompact,
    tailKept,
    toCompactTokens,
    coveredFromSeq,
    coveredToSeq,
    tailStartSeq,
    beforeTokens,
    tailTokens,
    reason,
    force: Boolean(force),
    dryRun: Boolean(dryRun),
    budgetTokens,
    minCompactTokens,
    minSavedTokens,
    rejectNonPositiveSavings: Boolean(rejectNonPositiveSavings),
    cacheBreakEven,
    enforceCacheBreakEven: Boolean(enforceCacheBreakEven),
    expectedTurnsRemaining,
    cacheBreakPenaltyRatio,
    usageRatio,
  };
}

const UNRECOVERABLE_ORIGIN_REASONS = new Set([
  'origin_unavailable',
  'origin_changed',
  'invalid_origin_manifest',
  'invalid_origin',
  'ambiguous_origin',
]);

function buildAnonymousCandidateDiagnostic(fidelity, plan, proposedAfterTokens = null, rawSavedTokens = null, actualSavedTokens = 0) {
  const restoreBudget = Number(fidelity?.restoreBudget || 0);
  const restoredAnchors = Number(fidelity?.restoredAnchors || 0);
  const restoreBudgetRemaining = Number.isFinite(Number(fidelity?.restoreBudgetRemaining))
    ? Math.max(0, Number(fidelity.restoreBudgetRemaining))
    : Math.max(0, restoreBudget - restoredAnchors);
  return {
    cut: Number.isInteger(plan?.cut) ? plan.cut : null,
    frames: Array.isArray(plan?.toCompact) ? plan.toCompact.length : 0,
    reasons: Array.isArray(fidelity?.reasons) ? fidelity.reasons.slice(0, 12) : [],
    retention: fidelity?.retention ?? null,
    preRetention: fidelity?.preRetention ?? null,
    criticalRetention: fidelity?.criticalRetention ?? null,
    preCriticalRetention: fidelity?.preCriticalRetention ?? null,
    conflictCount: Number(fidelity?.conflictCount || 0),
    missingCriticalCount: Number(fidelity?.missingCriticalCount || 0),
    exactRestoreRequiredCount: Number(fidelity?.exactRestoreRequiredCount ?? fidelity?.missingCriticalCount ?? 0),
    missingCriticalByType: fidelity?.missingCriticalByType && typeof fidelity.missingCriticalByType === 'object'
      ? { ...fidelity.missingCriticalByType }
      : {},
    conflictByType: fidelity?.conflictByType && typeof fidelity.conflictByType === 'object'
      ? { ...fidelity.conflictByType }
      : {},
    restoreBudget,
    restoredAnchors,
    restoreBudgetRemaining,
    obligationCount: Number(fidelity?.obligationCount || 0),
    missingObligationCount: Number(fidelity?.missingObligationCount || 0),
    proposedBeforeTokens: Number(plan?.beforeTokens || 0),
    proposedAfterTokens: Number.isFinite(Number(proposedAfterTokens)) ? Number(proposedAfterTokens) : null,
    proposedSavedTokens: Number.isFinite(Number(rawSavedTokens))
      ? Math.max(0, Math.round(Number(rawSavedTokens)))
      : (Number.isFinite(Number(proposedAfterTokens)) ? Math.max(0, Number(plan?.beforeTokens || 0) - Number(proposedAfterTokens)) : 0),
    actualSavedTokens: Math.max(0, Math.round(Number(actualSavedTokens) || 0)),
    targetedRepair: fidelity?.targetedRepair ? { ...fidelity.targetedRepair } : null,
  };
}

function isCandidateCloserToPassing(cand, best) {
  const cf = cand?.fidelity || {};
  const bf = best?.fidelity || {};
  const cReasons = Array.isArray(cf.reasons) ? cf.reasons.length : 99;
  const bReasons = Array.isArray(bf.reasons) ? bf.reasons.length : 99;
  if (cReasons !== bReasons) return cReasons < bReasons;
  const cConf = Number(cf.conflictCount || 0);
  const bConf = Number(bf.conflictCount || 0);
  if (cConf !== bConf) return cConf < bConf;
  const cExact = Number(cf.exactRestoreRequiredCount ?? cf.missingCriticalCount ?? 0);
  const bExact = Number(bf.exactRestoreRequiredCount ?? bf.missingCriticalCount ?? 0);
  if (cExact !== bExact) return cExact < bExact;
  const cMiss = Number(cf.missingCriticalCount || 0);
  const bMiss = Number(bf.missingCriticalCount || 0);
  if (cMiss !== bMiss) return cMiss < bMiss;
  const cRet = Number(cf.retention || 0) + Number(cf.criticalRetention || 0);
  const bRet = Number(bf.retention || 0) + Number(bf.criticalRetention || 0);
  return cRet > bRet + 1e-6;
}

function buildFidelityBlockDetails(fidelity, plan, proposedAfterTokens = null, adaptiveFallback = null) {
  if (!fidelity || !fidelity.enabled || fidelity.pass) return null;
  const restoreBudget = Number(fidelity.restoreBudget || 0);
  const restoredAnchors = Number(fidelity.restoredAnchors || 0);
  const restoreBudgetRemaining = Number.isFinite(Number(fidelity.restoreBudgetRemaining))
    ? Math.max(0, Number(fidelity.restoreBudgetRemaining))
    : Math.max(0, restoreBudget - restoredAnchors);
  const missingCriticalCount = Number(fidelity.missingCriticalCount || 0);
  const exactRestoreRequiredCount = Number(fidelity.exactRestoreRequiredCount ?? missingCriticalCount);
  const proposedBeforeTokens = Number(plan?.beforeTokens || 0);
  const proposedSavedTokens = Number.isFinite(Number(proposedAfterTokens))
    ? Math.max(0, proposedBeforeTokens - Number(proposedAfterTokens))
    : 0;
  return {
    blocked: true,
    reasons: Array.isArray(fidelity.reasons) ? fidelity.reasons.slice() : [],
    retention: fidelity.retention ?? null,
    preRetention: fidelity.preRetention ?? null,
    criticalRetention: fidelity.criticalRetention ?? null,
    preCriticalRetention: fidelity.preCriticalRetention ?? null,
    conflictCount: Number(fidelity.conflictCount || 0),
    missingCriticalCount,
    exactRestoreRequiredCount,
    archivedToolCount: Number(fidelity.archive?.count || 0),
    archiveFailedCount: Number(fidelity.archive?.failed || 0),
    missingCriticalByType: fidelity.missingCriticalByType && typeof fidelity.missingCriticalByType === 'object'
      ? { ...fidelity.missingCriticalByType }
      : {},
    conflictByType: fidelity.conflictByType && typeof fidelity.conflictByType === 'object'
      ? { ...fidelity.conflictByType }
      : {},
    restoredAnchors,
    restoreBudget,
    restoreBudgetRemaining,
    obligationCount: Number(fidelity.obligationCount || 0),
    missingObligationCount: Number(fidelity.missingObligationCount || 0),
    missingObligationSeqs: Array.isArray(fidelity.missingObligationSeqs) ? fidelity.missingObligationSeqs.slice(0, 32) : [],
    proposedCompactFrames: Array.isArray(plan?.toCompact) ? plan.toCompact.length : 0,
    proposedBeforeTokens,
    proposedAfterTokens: Number.isFinite(Number(proposedAfterTokens)) ? Number(proposedAfterTokens) : null,
    proposedSavedTokens,
    actualSavedTokens: 0,
    elapsedMs: Number(fidelity.elapsedMs || 0),
    ...(fidelity.targetedRepair ? { targetedRepair: { ...fidelity.targetedRepair } } : {}),
    ...(adaptiveFallback?.initialCandidate ? { initialCandidate: adaptiveFallback.initialCandidate } : {}),
    ...(adaptiveFallback?.bestCandidate ? { bestCandidate: adaptiveFallback.bestCandidate } : {}),
    ...(adaptiveFallback ? { scanCount: Number(adaptiveFallback.attemptCount || 0) } : {}),
    ...(adaptiveFallback ? { adaptiveFallback } : {}),
  };
}

function buildCompactionCandidate(store, plan, { summaryText, timelineState, workingThreadState, checkpointOpts = {}, keepPacked=false }) {
  const permit = store.canReadOrigin?.bind(store) ?? checkpointOpts.canReadOrigin;
  const archive = checkpointOpts.archiveHistoricalTools !== false &&
    (typeof store.load === 'function' || typeof store.readFrames === 'function' || typeof store.dir === 'function') &&
    isHuanqiFidelityGateEnabled(checkpointOpts)
    ? archiveCompletedTools(plan.toCompact, plan.rawFrames, plan.sid, permit, frameToolText,{keepPacked})
    : null;
  // Spend at most a quarter of verified net tool savings on extra evidence.
  // The other three quarters and the configured minimum net gain stay
  // reserved. A supplied dialogue budget is always a hard ceiling.
  const roomForSpeech = archive ? Math.max(0,
    plan.toCompactTokens - Math.max(1,plan.minSavedTokens||0) - estimateTokens(archive.note) - 128) : 0;
  let defaultCap = 4096;
  if (roomForSpeech > defaultCap && plan.budgetTokens > 0) {
    const released = Math.max(0, plan.toCompactTokens -
      archive.projected.reduce((sum,f)=>sum+frameTokens(f),0) - estimateTokens(archive.note));
    const slack = Math.min(released, roomForSpeech-defaultCap);
    defaultCap = Math.max(defaultCap, Math.min(8192, Math.floor(plan.budgetTokens/8),
      defaultCap + Math.floor(slack/4)));
  }
  const gateOut = applyHuanqiCompactionFidelityGate({
    frames: archive?.projected ?? plan.toCompact,
    summaryText,
    sessionId: plan.sid,
    coveredFromSeq: plan.coveredFromSeq,
    coveredToSeq: plan.coveredToSeq,
    opts: { ...checkpointOpts, originFrames: plan.rawFrames, canReadOrigin: permit,
      allowDialogueRepair: Boolean(archive && checkpointOpts.allowDialogueRepair !== false),
      beforeSavingsLimit: archive ? plan.toCompactTokens - estimateTokens(archive.note) - 128 : 0,
      spareSpeechTokens: !plan.enforceCacheBreakEven && checkpointOpts.preserveUserQuotes !== false ? roomForSpeech : 0,
      dialogueBudget: Math.max(0,Math.min(defaultCap,
        Number(checkpointOpts.dialogueBudget ?? defaultCap),roomForSpeech)),
      renderDialogueTimeline: (quoteTokens)=>{
        const room=plan.toCompactTokens - Math.max(1,plan.minSavedTokens||0) - quoteTokens - estimateTokens(archive?.note||'');
        if(!timelineState || estimateTokens(summaryText)<=room) return summaryText;
        const overhead=estimateTokens(renderTimelineCheckpoint({...timelineState,events:[]},checkpointOpts));
        const events=applyTierBudget(timelineState.events||[], {
          sessionId:plan.sid,tzOffsetMinutes:timelineState.tzOffsetMinutes,gapMs:timelineState.gapMs,
          keepRelational:timelineState.keepRelational, maxTimelineTokens:Math.max(128,room-overhead)
        });
        return renderTimelineCheckpoint({...timelineState,events},checkpointOpts);
      } },
  });
  const fidelity = gateOut.fidelity;
  const finalSummaryText = archive && gateOut.summaryText ? gateOut.summaryText + '\n' + archive.note : gateOut.summaryText;
  if (archive) {
    fidelity.archive = archive.receipt;
    fidelity.auditScope = 'dialogue-and-unarchived';
    fidelity.summaryMode = fidelity.dialogueBlock ? 'verified-dialogue' : fidelity.targetedRepair?.stopReason === 'verified_dialogue' ? 'dialogue-repair' : 'timeline';
  }
  const summaryTokens = estimateTokens(finalSummaryText);
  const afterTokens = summaryTokens + plan.tailTokens;
  const signedSavedTokens = plan.beforeTokens - afterTokens;
  const rawSavedTokens = Math.max(0, signedSavedTokens);
  const ptr = `v4log:${plan.sid}#seq=${plan.coveredFromSeq}-${plan.coveredToSeq}`;
  const fidelityBlocked = Boolean(fidelity.enabled && !fidelity.pass);
  const negativeSavingsBlocked = Boolean(
    !fidelityBlocked
    && (plan.rejectNonPositiveSavings === true || !plan.force)
    && signedSavedTokens <= 0
  );
  const lowSavingsBlocked = Boolean(
    !fidelityBlocked
    && !negativeSavingsBlocked
    && !plan.force
    && Number(plan.minSavedTokens) > 0
    && rawSavedTokens < Number(plan.minSavedTokens)
  );
  const wantCacheBreakEven = plan.cacheBreakEven !== false && (
    plan.cacheBreakEven === true
    || plan.enforceCacheBreakEven === true
    || plan.reason === 'watermark'
  );
  const effUsageRatio = Number.isFinite(Number(plan.usageRatio))
    ? Number(plan.usageRatio)
    : (Number.isFinite(Number(plan.budgetTokens)) && Number(plan.budgetTokens) > 0
        ? plan.beforeTokens / Number(plan.budgetTokens)
        : undefined);
  const cacheBreakEven = wantCacheBreakEven
    ? evaluateCacheBreakEven({
        savedTokens: rawSavedTokens,
        brokenPrefixTokens: plan.tailTokens,
        expectedTurnsRemaining: plan.expectedTurnsRemaining ?? 4,
        missPenaltyRatio: plan.cacheBreakPenaltyRatio,
        usageRatio: effUsageRatio,
      })
    : null;
  const cacheBreakEvenBlocked = Boolean(
    !fidelityBlocked
    && !negativeSavingsBlocked
    && !lowSavingsBlocked
    && !plan.force
    && plan.enforceCacheBreakEven === true
    && cacheBreakEven
    && cacheBreakEven.shouldReject
  );
  const wouldCommit = !fidelityBlocked && !negativeSavingsBlocked && !lowSavingsBlocked && !cacheBreakEvenBlocked;
  // Removing extra anchors changes the remaining source's weight distribution.
  // Recheck the more conservative candidate at most once, with identical gates.
  if (!wouldCommit && !keepPacked && archive?.receipt.verifiedBundles>0 &&
      !(fidelity.reasons || []).some(s=>UNRECOVERABLE_ORIGIN_REASONS.has(s))) {
    const conservative=buildCompactionCandidate(store,plan,{
      summaryText,timelineState,workingThreadState,checkpointOpts,keepPacked:true
    });
    if(conservative.wouldCommit){
      conservative.fidelity.keptVerifiedBundles=archive.receipt.verifiedBundles;
      return conservative;
    }
  }
  return {
    plan,
    summaryText,
    finalSummaryText,
    timelineState,
    workingThreadState,
    fidelity,
    summaryTokens,
    afterTokens,
    signedSavedTokens,
    rawSavedTokens,
    ptr,
    fidelityBlocked,
    negativeSavingsBlocked,
    lowSavingsBlocked,
    cacheBreakEven,
    cacheBreakEvenBlocked,
    wouldCommit,
  };
}

function buildDeterministicCandidateForPlan(store, plan, { threadState, now, checkpointOpts = {} }) {
  const skeleton = buildTimelineSkeleton({
    sessionId: plan.sid,
    toCompact: plan.toCompact,
    coveredFromSeq: plan.coveredFromSeq,
    coveredToSeq: plan.coveredToSeq,
    tailStartSeq: plan.tailStartSeq,
    reason: plan.reason,
    threadState,
    generatedAtMs: now.getTime(),
    opts: checkpointOpts,
  });
  const timelineState = finalizeTimelineState(skeleton, checkpointOpts);
  const summaryText = renderTimelineCheckpoint(timelineState, checkpointOpts);
  return buildCompactionCandidate(store, plan, {
    summaryText,
    timelineState,
    workingThreadState: skeleton.workingThreadState,
    checkpointOpts,
  });
}

/**
 * 当整批（如 50%）保真检查未通过时，按安全边界（工具调用配对 + 最小批尺寸）自动缩小批次分段尝试：
 *   - 绝不绕过保真检查、条件原文、纠正记录或工具调用配对；
 *   - 缩小后的候选批次必须同时满足：wouldCommit === true && fidelity.pass === true && rawSavedTokens > 0
 *     （避免退化成 0 收益或反而膨胀上下文的伪压缩）；
 *   - 找到首个通过的安全小批次后，最多做 2 步二分上探以尽量多回收可安全释放的 tokens；
 *   - 若全部缩小批次均未通过，返回原拦截结果，绝不落盘。
 */
function tryAdaptiveSafeBatchFallback(store, initialCandidate, { threadState, now, checkpointOpts = {} }) {
  if (!initialCandidate || !initialCandidate.fidelityBlocked) {
    return { candidate: initialCandidate, adaptiveFallback: null };
  }
  if (checkpointOpts && checkpointOpts.adaptiveBatchFallback === false) {
    return { candidate: initialCandidate, adaptiveFallback: null };
  }
  const initReasons = Array.isArray(initialCandidate.fidelity?.reasons) ? initialCandidate.fidelity.reasons : [];
  if (initReasons.length > 0 && initReasons.every((r) => UNRECOVERABLE_ORIGIN_REASONS.has(r))) {
    return { candidate: initialCandidate, adaptiveFallback: null };
  }

  const basePlan = initialCandidate.plan;
  const active = basePlan.active;
  const initialCut = basePlan.cut;
  const leadingSummary = Boolean(active[0] && active[0].type === SUMMARY_FRAME_TYPE);
  const minBatchFrames = leadingSummary ? 2 : 1;
  if (initialCut <= minBatchFrames) {
    return { candidate: initialCandidate, adaptiveFallback: null };
  }

  const maxAttempts = Number.isFinite(Number(checkpointOpts?.maxAdaptiveFallbackAttempts))
    ? Math.max(1, Math.min(16, Math.floor(Number(checkpointOpts.maxAdaptiveFallbackAttempts))))
    : 8;

  const fallbackT0 = performance.now();
  const initialDiag = buildAnonymousCandidateDiagnostic(
    initialCandidate.fidelity,
    initialCandidate.plan,
    initialCandidate.afterTokens,
    initialCandidate.rawSavedTokens,
    0,
  );
  let bestFailedCand = initialCandidate;
  const triedCuts = new Set([initialCut]);
  const attempts = [];
  let bestPass = null;
  let lowestFailedCut = initialCut;

  const evalCut = (targetCut) => {
    const safeCut = findSafeCutIndex(active, targetCut, Math.max(basePlan.keepTail, active.length - targetCut));
    if (safeCut < minBatchFrames || safeCut >= initialCut || triedCuts.has(safeCut)) return null;
    if (!hasBalancedToolPairsAtCut(active, safeCut)) return null;
    triedCuts.add(safeCut);
    const subPlan = buildCompactionSlicePlan({
      sid: basePlan.sid,
      rawFrames: basePlan.rawFrames,
      bindings: basePlan.bindings,
      active,
      cut: safeCut,
      keepTail: basePlan.keepTail,
      reason: basePlan.reason,
      force: basePlan.force,
      dryRun: basePlan.dryRun,
      budgetTokens: basePlan.budgetTokens,
      minCompactTokens: basePlan.minCompactTokens,
      minSavedTokens: basePlan.minSavedTokens,
      rejectNonPositiveSavings: basePlan.rejectNonPositiveSavings,
      cacheBreakEven: basePlan.cacheBreakEven,
      enforceCacheBreakEven: basePlan.enforceCacheBreakEven,
      expectedTurnsRemaining: basePlan.expectedTurnsRemaining,
      cacheBreakPenaltyRatio: basePlan.cacheBreakPenaltyRatio,
      usageRatio: basePlan.usageRatio,
    });
    subPlan.revision = basePlan.revision;
    const cand = buildDeterministicCandidateForPlan(store, subPlan, { threadState, now, checkpointOpts });
    const positiveSavings = cand.rawSavedTokens > 0;
    const minCompactOk = basePlan.force || !(basePlan.minCompactTokens > 0) || subPlan.toCompactTokens >= basePlan.minCompactTokens;
    const accepted = Boolean(cand.wouldCommit && (!cand.fidelity.enabled || cand.fidelity.pass) && positiveSavings && minCompactOk);
    if (!accepted && isCandidateCloserToPassing(cand, bestFailedCand)) {
      bestFailedCand = cand;
    }
    attempts.push({
      cut: safeCut,
      frames: subPlan.toCompact.length,
      wouldCommit: cand.wouldCommit,
      fidelityPass: Boolean(!cand.fidelity.enabled || cand.fidelity.pass),
      savedTokens: accepted ? cand.rawSavedTokens : 0,
      proposedSavedTokens: cand.rawSavedTokens,
      restoreBudget: Number(cand.fidelity?.restoreBudget || 0),
      restoredAnchors: Number(cand.fidelity?.restoredAnchors || 0),
      restoreBudgetRemaining: Number.isFinite(Number(cand.fidelity?.restoreBudgetRemaining))
        ? Math.max(0, Number(cand.fidelity.restoreBudgetRemaining))
        : Math.max(0, Number(cand.fidelity?.restoreBudget || 0) - Number(cand.fidelity?.restoredAnchors || 0)),
      missingCriticalCount: Number(cand.fidelity?.missingCriticalCount || 0),
      exactRestoreRequiredCount: Number(cand.fidelity?.exactRestoreRequiredCount ?? cand.fidelity?.missingCriticalCount ?? 0),
      conflictCount: Number(cand.fidelity?.conflictCount || 0),
      obligationCount: Number(cand.fidelity?.obligationCount || 0),
      missingObligationCount: Number(cand.fidelity?.missingObligationCount || 0),
      missingObligationSeqs: Array.isArray(cand.fidelity?.missingObligationSeqs)
        ? cand.fidelity.missingObligationSeqs.slice(0, 16)
        : [],
      accepted,
      reasons: Array.isArray(cand.fidelity?.reasons) ? cand.fidelity.reasons.slice(0, 6) : [],
    });
    return { cand, accepted, safeCut };
  };

  // Phase 1: 几何递减探测，快速定位可安全保真通过的批量规模
  let cursor = initialCut;
  while (attempts.length < maxAttempts && cursor > minBatchFrames) {
    const nextTarget = Math.max(minBatchFrames, Math.floor(cursor * 0.5));
    const stepTarget = nextTarget === cursor ? cursor - 1 : nextTarget;
    cursor = stepTarget;
    const probed = evalCut(stepTarget);
    if (!probed) continue;
    if (probed.accepted) {
      bestPass = probed.cand;
      break;
    }
    if (probed.safeCut < lowestFailedCut) {
      lowestFailedCut = probed.safeCut;
    }
  }

  // Phase 2: 若小批通过，最多做 2 次二分上探，在安全保真前提下争取更大收益
  let refineSteps = 0;
  while (bestPass && refineSteps < 2 && attempts.length < maxAttempts && (lowestFailedCut - bestPass.plan.cut) >= 4) {
    refineSteps += 1;
    const mid = Math.floor((bestPass.plan.cut + lowestFailedCut) / 2);
    if (mid <= bestPass.plan.cut || mid >= lowestFailedCut) break;
    const probed = evalCut(mid);
    if (!probed) break;
    if (probed.accepted && probed.cand.rawSavedTokens >= bestPass.rawSavedTokens) {
      bestPass = probed.cand;
    } else if (!probed.accepted) {
      lowestFailedCut = Math.min(lowestFailedCut, probed.safeCut);
    } else {
      break;
    }
  }

  const fallbackElapsedMs = Number((performance.now() - fallbackT0).toFixed(4));
  if (bestPass) {
    return {
      candidate: bestPass,
      adaptiveFallback: {
        used: true,
        initialCut,
        finalCut: bestPass.plan.cut,
        initialFrames: initialCandidate.plan.toCompact.length,
        finalFrames: bestPass.plan.toCompact.length,
        initialReasons: initReasons.slice(0, 8),
        attemptCount: attempts.length,
        scanCount: attempts.length,
        elapsedMs: fallbackElapsedMs,
        initialCandidate: initialDiag,
        bestCandidate: buildAnonymousCandidateDiagnostic(
          bestPass.fidelity,
          bestPass.plan,
          bestPass.afterTokens,
          bestPass.rawSavedTokens,
          bestPass.rawSavedTokens,
        ),
        attempts,
      },
    };
  }

  return {
    candidate: initialCandidate,
    adaptiveFallback: {
      used: false,
      initialCut,
      finalCut: initialCut,
      initialFrames: initialCandidate.plan.toCompact.length,
      finalFrames: 0,
      attemptCount: attempts.length,
      scanCount: attempts.length,
      elapsedMs: fallbackElapsedMs,
      initialCandidate: initialDiag,
      bestCandidate: buildAnonymousCandidateDiagnostic(
        bestFailedCand.fidelity,
        bestFailedCand.plan,
        bestFailedCand.afterTokens,
        bestFailedCand.rawSavedTokens,
        0,
      ),
      attempts,
    },
  };
}

function commitNativeCompaction(store, plan, { summaryText, timelineState, workingThreadState, now, checkpointOpts = {}, precomputedCandidate = null, adaptiveFallback = null }) {
  const cand = precomputedCandidate || buildCompactionCandidate(store, plan, {
    summaryText,
    timelineState,
    workingThreadState,
    checkpointOpts,
  });
  const activePlan = cand.plan;
  const finalSummaryText = cand.finalSummaryText;
  const fidelity = cand.fidelity;
  const summaryTokens = cand.summaryTokens;
  const afterTokens = cand.afterTokens;
  const rawSavedTokens = cand.rawSavedTokens;
  const ptr = cand.ptr;

  const telemetry = {
    format: CHECKPOINT_TIMELINE_FORMAT,
    auditExecution: cand.workerMs==null?'local':'worker',
    ...(cand.workerMs!=null?{auditWorkerMs:cand.workerMs}:{}),
    threadCount: Array.isArray(cand.timelineState?.threads) ? cand.timelineState.threads.length : 0,
    eventCount: Array.isArray(cand.timelineState?.events) ? cand.timelineState.events.length : 0,
    flipCount: Array.isArray(cand.timelineState?.flips) ? cand.timelineState.flips.length : 0,
    usedModel: Boolean(cand.timelineState?.modelFillMeta?.usedModel),
    degraded: Boolean(cand.timelineState?.modelFillMeta?.degraded),
    degradeReason: cand.timelineState?.modelFillMeta?.degradeReason || null,
    rejectedFields: Number(cand.timelineState?.modelFillMeta?.rejectedFields) || 0,
    summaryTokens,
    retention: fidelity.retention,
    preRetention: fidelity.preRetention,
    criticalRetention: fidelity.criticalRetention,
    densityBefore: fidelity.densityBefore,
    densityAfter: fidelity.densityAfter,
    densityGain: fidelity.densityGain,
    restoredAnchors: fidelity.restoredAnchors,
    conflictCount: fidelity.conflictCount,
    fidelityPass: fidelity.pass,
    fidelity,
    ...(cand.cacheBreakEven ? { cacheBreakEven: cand.cacheBreakEven } : {}),
    ...(adaptiveFallback ? { adaptiveFallback } : {}),
  };

  const fidelityBlockDetails = buildFidelityBlockDetails(fidelity, activePlan, afterTokens, adaptiveFallback);
  const effectiveSkippedReason = cand.fidelityBlocked
    ? 'fidelity-blocked'
    : (cand.negativeSavingsBlocked
        ? 'no-net-savings'
        : (cand.lowSavingsBlocked ? 'low-savings' : (cand.cacheBreakEvenBlocked ? 'cache-break-even-rejected' : null)));

  if (activePlan.dryRun) {
    return {
      ok: true,
      compacted: false,
      dryRun: true,
      sessionId: activePlan.sid,
      reason: activePlan.reason,
      format: CHECKPOINT_TIMELINE_FORMAT,
      wouldCommit: cand.wouldCommit,
      skippedReason: effectiveSkippedReason,
      fidelityBlockDetails,
      wouldCompactFrames: cand.wouldCommit ? activePlan.toCompact.length : 0,
      keptTailFrames: activePlan.tailKept.length,
      coveredFromSeq: activePlan.coveredFromSeq,
      coveredToSeq: activePlan.coveredToSeq,
      tailStartSeq: activePlan.tailStartSeq,
      beforeTokens: activePlan.beforeTokens,
      afterTokens: cand.wouldCommit ? afterTokens : activePlan.beforeTokens,
      proposedAfterTokens: afterTokens,
      savedTokens: cand.wouldCommit ? rawSavedTokens : 0,
      proposedSavedTokens: rawSavedTokens,
      ptr,
      timelineState: cand.timelineState,
      telemetry,
      fidelity,
      ...(cand.cacheBreakEven ? { cacheBreakEven: cand.cacheBreakEven } : {}),
      ...(adaptiveFallback ? { adaptiveFallback } : {}),
      preview: finalSummaryText.slice(0, 1600),
      fullText: finalSummaryText,
    };
  }

  // Force controls the size threshold, never the truth of a checkpoint. No
  // sidecar, summary, event or cold-page transition may precede this decision.
  if (cand.fidelityBlocked) {
    return {
      ok: true,
      compacted: false,
      wouldCommit: false,
      dryRun: false,
      sessionId: activePlan.sid,
      reason: activePlan.reason,
      skippedReason: 'fidelity-blocked',
      fidelityBlockDetails,
      format: CHECKPOINT_TIMELINE_FORMAT,
      beforeTokens: activePlan.beforeTokens,
      afterTokens: activePlan.beforeTokens,
      savedTokens: 0,
      proposedSavedTokens: rawSavedTokens,
      toCompactTokens: activePlan.toCompactTokens,
      proposedAfterTokens: afterTokens,
      ptr,
      telemetry,
      fidelity,
      ...(cand.cacheBreakEven ? { cacheBreakEven: cand.cacheBreakEven } : {}),
      ...(adaptiveFallback ? { adaptiveFallback } : {}),
    };
  }

  if (cand.negativeSavingsBlocked) {
    return {
      ok: true,
      compacted: false,
      wouldCommit: false,
      dryRun: false,
      sessionId: activePlan.sid,
      reason: activePlan.reason,
      skippedReason: 'no-net-savings',
      fidelityBlockDetails: null,
      format: CHECKPOINT_TIMELINE_FORMAT,
      beforeTokens: activePlan.beforeTokens,
      afterTokens: activePlan.beforeTokens,
      proposedAfterTokens: afterTokens,
      savedTokens: 0,
      proposedSavedTokens: cand.signedSavedTokens ?? (activePlan.beforeTokens - afterTokens),
      toCompactTokens: activePlan.toCompactTokens,
      ptr,
      telemetry,
      fidelity,
      ...(cand.cacheBreakEven ? { cacheBreakEven: cand.cacheBreakEven } : {}),
    };
  }

  if (cand.lowSavingsBlocked) {
    return {
      ok: true,
      compacted: false,
      wouldCommit: false,
      dryRun: false,
      sessionId: activePlan.sid,
      reason: activePlan.reason,
      skippedReason: 'low-savings',
      fidelityBlockDetails: null,
      format: CHECKPOINT_TIMELINE_FORMAT,
      beforeTokens: activePlan.beforeTokens,
      afterTokens: activePlan.beforeTokens,
      proposedAfterTokens: afterTokens,
      savedTokens: 0,
      proposedSavedTokens: rawSavedTokens,
      toCompactTokens: activePlan.toCompactTokens,
      ptr,
      telemetry,
      fidelity,
      ...(cand.cacheBreakEven ? { cacheBreakEven: cand.cacheBreakEven } : {}),
    };
  }

  if (cand.cacheBreakEvenBlocked) {
    return {
      ok: true,
      compacted: false,
      wouldCommit: false,
      dryRun: false,
      sessionId: activePlan.sid,
      reason: activePlan.reason,
      skippedReason: 'cache-break-even-rejected',
      fidelityBlockDetails: null,
      format: CHECKPOINT_TIMELINE_FORMAT,
      beforeTokens: activePlan.beforeTokens,
      afterTokens: activePlan.beforeTokens,
      proposedAfterTokens: afterTokens,
      savedTokens: 0,
      proposedSavedTokens: rawSavedTokens,
      toCompactTokens: activePlan.toCompactTokens,
      ptr,
      telemetry,
      fidelity,
      cacheBreakEven: cand.cacheBreakEven,
    };
  }

  if (!sameCompactionSource(store, activePlan)) return staleCompaction(activePlan.sid,'source-changed');

  const pinned=activePlan.bindings?.refs.filter(r=>r.seq<=activePlan.coveredToSeq);
  const summaryFrame = store.append(activePlan.sid, SUMMARY_FRAME_TYPE, {
    text: finalSummaryText,
    kind: 'native-checkpoint',
    format: CHECKPOINT_TIMELINE_FORMAT,
    reason: activePlan.reason,
    coveredFromSeq: activePlan.coveredFromSeq,
    coveredToSeq: activePlan.coveredToSeq,
    coveredEndMs: cand.timelineState ? cand.timelineState.coveredEndMs : now.getTime(),
    tailStartSeq: activePlan.tailStartSeq,
    compactedFrames: activePlan.toCompact.length,
    keptTailFrames: activePlan.tailKept.length,
    beforeTokens: activePlan.beforeTokens,
    afterTokens,
    savedTokens: rawSavedTokens,
    ptr,
    timelineState: cand.timelineState,
    compactionFidelity: pinned?.length ? { ...fidelity,
      contextBindings:{version:1,sid:activePlan.sid,refs:pinned} } : fidelity,
    createdAt: now.toISOString(),
  });

  if (cand.workingThreadState) saveThreadSidecar(store, activePlan.sid, cand.workingThreadState);
  const eventFrame = store.append(activePlan.sid, FRAME.EVENT, {
    kind: 'huanqi-native-compact',
    reason: activePlan.reason,
    format: CHECKPOINT_TIMELINE_FORMAT,
    summarySeq: summaryFrame.seq,
    coveredFromSeq: activePlan.coveredFromSeq,
    coveredToSeq: activePlan.coveredToSeq,
    tailStartSeq: activePlan.tailStartSeq,
    compactedFrames: activePlan.toCompact.length,
    keptTailFrames: activePlan.tailKept.length,
    beforeTokens: activePlan.beforeTokens,
    afterTokens,
    savedTokens: rawSavedTokens,
    ptr,
    telemetry,
    compactionFidelity: fidelity,
    text: `[换气检查点压缩] reason=${activePlan.reason} 压缩 ${activePlan.toCompact.length} 帧 (${ptr})，节省约 ${rawSavedTokens} tokens，保真度=${fidelity.retention ?? 'off'}，守恒锚点=${fidelity.restoredAnchors}，检查点 seq=${summaryFrame.seq}`,
  });

  return {
    ok: true,
    compacted: true,
    wouldCommit: true,
    dryRun: false,
    sessionId: activePlan.sid,
    reason: activePlan.reason,
    skippedReason: null,
    fidelityBlockDetails: null,
    format: CHECKPOINT_TIMELINE_FORMAT,
    summarySeq: summaryFrame.seq,
    eventSeq: eventFrame.seq,
    coveredFromSeq: activePlan.coveredFromSeq,
    coveredToSeq: activePlan.coveredToSeq,
    tailStartSeq: activePlan.tailStartSeq,
    compactedFrames: activePlan.toCompact.length,
    keptTailFrames: activePlan.tailKept.length,
    beforeTokens: activePlan.beforeTokens,
    afterTokens,
    savedTokens: rawSavedTokens,
    ptr,
    timelineState: cand.timelineState,
    telemetry,
    fidelity,
    ...(cand.cacheBreakEven ? { cacheBreakEven: cand.cacheBreakEven } : {}),
    ...(adaptiveFallback ? { adaptiveFallback } : {}),
    preview: finalSummaryText.slice(0, 1600),
  };
}

/**
 * 同步版原生检查点压缩（纯确定性「线索 × 时间」规则骨架版，零 LLM 依赖、append-only）。
 */
export function compactNativeSession({
  store,
  sessionId,
  reason = 'manual',
  keepTailFrames = DEFAULT_CONTEXT_MANAGER_OPTS.keepTailFrames,
  ratio = undefined,
  compactRatio = undefined,
  maxFrames = 400,
  force = false,
  dryRun = false,
  budgetTokens = undefined,
  minCompactTokens = undefined,
  minSavedTokens = undefined,
  rejectNonPositiveSavings = false,
  cacheBreakEven = undefined,
  enforceCacheBreakEven = false,
  expectedTurnsRemaining = undefined,
  cacheBreakPenaltyRatio = undefined,
  usageRatio = undefined,
  checkpointOpts = {},
} = {}) {
  const effectiveRatio = ratio !== undefined
    ? ratio
    : (compactRatio !== undefined ? compactRatio : DEFAULT_CONTEXT_MANAGER_OPTS.compactRatio);
  const plan = planNativeCompaction({ store, sessionId, reason, keepTailFrames, ratio: effectiveRatio, maxFrames, force, dryRun, budgetTokens, minCompactTokens, minSavedTokens, rejectNonPositiveSavings, cacheBreakEven, enforceCacheBreakEven, expectedTurnsRemaining, cacheBreakPenaltyRatio, usageRatio });
  if (plan.done) return plan.result;

  const now = new Date();
  const threadState = syncSessionThreadsSync({
    store,
    sessionId: plan.sid,
    frames: plan.rawFrames,
    persist: false,
    opts: checkpointOpts,
  });
  const initialCandidate = buildDeterministicCandidateForPlan(store, plan, {
    threadState,
    now,
    checkpointOpts,
  });
  const { candidate, adaptiveFallback } = tryAdaptiveSafeBatchFallback(store, initialCandidate, {
    threadState,
    now,
    checkpointOpts,
  });
  return commitNativeCompaction(store, candidate.plan, {
    summaryText: candidate.summaryText,
    timelineState: candidate.timelineState,
    workingThreadState: candidate.workingThreadState,
    now,
    checkpointOpts,
    precomputedCandidate: candidate,
    adaptiveFallback,
  });
}

/**
 * 异步版原生检查点压缩（Design §6.2：两段式「确定性骨架 + 同步模型填写与严格校验」，硬超时退回规则版）。
 */
function evaluateLocalCompaction(store,{plan,skeleton,threadState,now,checkpointOpts}){
  const timelineState = finalizeTimelineState(skeleton, checkpointOpts);
  const summaryText = renderTimelineCheckpoint(timelineState, checkpointOpts);
  const initialCandidate = buildCompactionCandidate(store, plan, {
    summaryText,
    timelineState,
    workingThreadState: skeleton.workingThreadState,
    checkpointOpts,
  });
  const { candidate, adaptiveFallback } = tryAdaptiveSafeBatchFallback(store, initialCandidate, {
    threadState,
    now,
    checkpointOpts,
  });
  return {candidate,adaptiveFallback};
}

// Internal boundary. A worker holds no store, cannot write to a session,
// and can only evaluate options whose inputs are structured-cloneable.
export function evaluateIsolatedCompaction(payload){
  const readOnly={load(){throw Error('worker cannot load live sessions')}};
  const {candidate,adaptiveFallback}=evaluateLocalCompaction(readOnly,payload);
  const {plan,...safe}=candidate;
  return {candidate:safe,cut:plan.cut,coveredToSeq:plan.coveredToSeq,adaptiveFallback};
}

export async function compactNativeSessionAsync({
  store,
  sessionId,
  reason = 'manual',
  keepTailFrames = DEFAULT_CONTEXT_MANAGER_OPTS.keepTailFrames,
  ratio = undefined,
  compactRatio = undefined,
  maxFrames = 400,
  force = false,
  dryRun = false,
  budgetTokens = undefined,
  minCompactTokens = undefined,
  minSavedTokens = undefined,
  rejectNonPositiveSavings = false,
  cacheBreakEven = undefined,
  enforceCacheBreakEven = false,
  expectedTurnsRemaining = undefined,
  cacheBreakPenaltyRatio = undefined,
  usageRatio = undefined,
  llm = null,
  cachedMessages = null,
  callOpts = {},
  checkpointOpts = {},
} = {}) {
  const effectiveRatio = ratio !== undefined
    ? ratio
    : (compactRatio !== undefined ? compactRatio : DEFAULT_CONTEXT_MANAGER_OPTS.compactRatio);
  const plan = planNativeCompaction({ store, sessionId, reason, keepTailFrames, ratio: effectiveRatio, maxFrames, force, dryRun, budgetTokens, minCompactTokens, minSavedTokens, rejectNonPositiveSavings, cacheBreakEven, enforceCacheBreakEven, expectedTurnsRemaining, cacheBreakPenaltyRatio, usageRatio });
  if (plan.done) return plan.result;

  const now = new Date();
  const threadState = syncSessionThreadsSync({
    store,
    sessionId: plan.sid,
    frames: plan.rawFrames,
    persist: false,
    opts: checkpointOpts,
  });
  const skeleton = buildTimelineSkeleton({
    sessionId: plan.sid,
    toCompact: plan.toCompact,
    coveredFromSeq: plan.coveredFromSeq,
    coveredToSeq: plan.coveredToSeq,
    tailStartSeq: plan.tailStartSeq,
    reason: plan.reason,
    threadState,
    generatedAtMs: now.getTime(),
    opts: checkpointOpts,
  });

  if(callOpts?.signal?.aborted)return staleCompaction(plan.sid,'compaction-cancelled',dryRun);
  // Cached prompts may contain earlier bindings. Keep this checkpoint
  // deterministic when it carries revocable context.
  const wantModel = !plan.bindings && checkpointOpts.modelFill !== false && Boolean(llm);
  if (wantModel) {
    await fillTimelineWithModel(skeleton, {
      llm,
      cachedMessages,
      callOpts,
      timeoutMs: checkpointOpts.timeoutMs,
      opts: checkpointOpts,
    });
  }

  const signal=callOpts?.signal;
  if(signal?.aborted)return staleCompaction(plan.sid,'compaction-cancelled',dryRun);
  if(!sameCompactionSource(store,plan))return staleCompaction(plan.sid,'source-changed',dryRun);
  const payload={plan,skeleton,threadState,now,checkpointOpts};
  const useWorker=checkpointOpts.auditWorker!==false && !store.canReadOrigin && !checkpointOpts.canReadOrigin &&
    Boolean(plan.revision) && (checkpointOpts.auditWorker===true || plan.toCompactTokens>=6000 || plan.toCompact.length>=96);
  const job=useWorker ? await runCompactionJob(payload,signal) : null;
  if(job?.skipped)return staleCompaction(plan.sid,job.skipped,dryRun);
  const {candidate,adaptiveFallback}=job??evaluateLocalCompaction(store,payload);
  if(job){
    // Only scalar boundaries return across the worker boundary. Recompute
    // token counts on the caller side and bind to the same live revision.
    const cut=job.cut;
    if(!Number.isSafeInteger(cut)||cut<1||cut>plan.cut) return staleCompaction(plan.sid,'invalid-cut',dryRun);
    const activePlan=cut===plan.cut?plan:buildCompactionSlicePlan({...plan,cut});
    activePlan.revision=plan.revision;
    if(activePlan.coveredToSeq!==job.coveredToSeq ||
       activePlan.beforeTokens-(estimateTokens(candidate.finalSummaryText)+activePlan.tailTokens)!==candidate.signedSavedTokens ||
       (candidate.wouldCommit && candidate.fidelity.enabled && !candidate.fidelity.pass)) {
      return staleCompaction(plan.sid,'candidate-mismatch',dryRun);
    }
    candidate.plan=activePlan;
    candidate.workerMs=job.workerMs;
  }
  if(signal?.aborted)return staleCompaction(plan.sid,'compaction-cancelled',dryRun);
  if(!sameCompactionSource(store,plan))return staleCompaction(plan.sid,'source-changed',dryRun);
  return commitNativeCompaction(store, candidate.plan, {
    summaryText: candidate.summaryText,
    timelineState: candidate.timelineState,
    workingThreadState: candidate.workingThreadState,
    now,
    checkpointOpts,
    precomputedCandidate: candidate,
    adaptiveFallback,
  });
}

export { CHECKPOINT_TIMELINE_FORMAT };

/** 合并相邻同角色 user 消息（绝不产生连续两条 user，保护协议合法性与多模态块）。 */
function pushMergedUserMessage(msgs, text, images = null) {
  const txt = String(text == null ? '' : text);
  const imgs = Array.isArray(images) && images.length ? images : null;
  const prev = msgs.length ? msgs[msgs.length - 1] : null;
  if (prev && prev.role === 'user') {
    if (Array.isArray(prev.content)) {
      const blocks = prev.content.slice();
      if (txt) {
        const firstText = blocks.findIndex((b) => b && b.type === 'text');
        if (firstText >= 0) {
          blocks[firstText] = { ...blocks[firstText], text: [blocks[firstText].text, txt].filter(Boolean).join('\n\n') };
        } else {
          blocks.unshift({ type: 'text', text: txt });
        }
      }
      if (imgs) blocks.push(...imgs);
      prev.content = blocks;
    } else if (imgs) {
      const combinedText = [String(prev.content || ''), txt].filter(Boolean).join('\n\n');
      prev.content = [{ type: 'text', text: combinedText }, ...imgs];
    } else {
      prev.content = [String(prev.content || ''), txt].filter(Boolean).join('\n\n');
    }
    return;
  }

  if (imgs) {
    msgs.push({ role: 'user', content: [{ type: 'text', text: txt }, ...imgs] });
  } else {
    msgs.push({ role: 'user', content: txt });
  }
}

/**
 * 将一次性会话初始化上下文并入首条 user 消息前缀（或作为普通 user 消息入列）：
 * 与其余对话历史完全等同，绝不升格为 role='system' 或 leadingCheckpoint，
 * 以便跨协议留在对话正文且在预算裁剪 / 检查点压缩时被正常压缩。
 */
function prependToLastOrPushUser(msgs, text) {
  const txt = String(text == null ? '' : text).trim();
  if (!txt) return;
  const prev = msgs.length ? msgs[msgs.length - 1] : null;
  if (prev && prev.role === 'user') {
    if (Array.isArray(prev.content)) {
      const blocks = prev.content.slice();
      const firstText = blocks.findIndex((b) => b && b.type === 'text');
      if (firstText >= 0) {
        blocks[firstText] = {
          ...blocks[firstText],
          text: [txt, blocks[firstText].text].filter(Boolean).join('\n\n'),
        };
      } else {
        blocks.unshift({ type: 'text', text: txt });
      }
      prev.content = blocks;
    } else {
      prev.content = [txt, String(prev.content || '')].filter(Boolean).join('\n\n');
    }
    return;
  }
  pushMergedUserMessage(msgs, txt);
}

// Keep turn and step ownership through both projection and repair without adding wire fields.
const projectedToolTurns = new WeakMap();
const projectedToolOwners = new WeakMap();

function findLatestUnpairedOwner(candidates, turnId) {
  if (!Array.isArray(candidates) || candidates.length === 0) return undefined;
  for (let i = candidates.length - 1; i >= 0; i -= 1) {
    const candidate = candidates[i];
    if (!candidate.result && (turnId == null || candidate.turnId === turnId)) {
      return candidate;
    }
  }
  return undefined;
}

function pairToolMessages(messages, repair, frameOwners = null) {
  const groups = new Map();
  const owners = new Map();
  const paired = new Set();
  let missing = 0;
  let orphaned = 0;
  let invalidCalls = 0;
  for (const msg of messages) {
    if (msg?.role === 'user' || msg?.role === 'system') owners.clear();
    if (msg?.role === 'assistant' && Array.isArray(msg.tool_calls)) {
      const calls = new Map();
      for (const call of msg.tool_calls) {
        const id = call?.id;
        if (typeof id !== 'string' || !id.trim() || !call.function?.name || calls.has(id)) {
          invalidCalls += 1;
          continue;
        }
        const pair = { call, result: null, ownerMsg: msg, turnId: projectedToolTurns.get(msg) };
        calls.set(id, pair);
        let candidates = owners.get(id);
        if (!candidates) owners.set(id, candidates = []);
        candidates.push(pair);
      }
      groups.set(msg, calls);
    } else if (msg?.role === 'tool') {
      const id = msg.tool_call_id;
      const turnId = projectedToolTurns.get(msg);
      const explicitOwner = frameOwners?.has(msg)
        ? frameOwners.get(msg)
        : (projectedToolOwners.has(msg) ? projectedToolOwners.get(msg) : undefined);
      const pair = explicitOwner !== undefined
        ? groups.get(explicitOwner)?.get(id)
        : findLatestUnpairedOwner(owners.get(id), turnId);
      if (pair && !pair.result) {
        pair.result = msg;
        projectedToolOwners.set(msg, pair.ownerMsg);
        paired.add(msg);
      } else {
        orphaned += 1;
      }
    }
  }
  const out = [];
  for (const msg of messages) {
    if (msg?.role === 'tool' && (repair || paired.has(msg))) continue;
    const calls = groups.get(msg);
    if (repair && calls && calls.size !== msg.tool_calls.length) {
      if (calls.size) msg.tool_calls = Array.from(calls.values(), ({ call }) => call);
      else delete msg.tool_calls;
    }
    if (repair && calls?.size === 0 && !msg.content) continue;
    out.push(msg);
    if (calls) {
      for (const [id, { result }] of calls) {
        if (result) out.push(result);
        else if (repair) {
          out.push({ role: 'tool', tool_call_id: id, content: '[tool result unavailable]' });
          missing += 1;
        }
      }
    }
  }
  if (repair && (missing || orphaned || invalidCalls)) {
    console.warn(`[tool-protocol] repaired history: missing=${missing}, orphaned=${orphaned}, invalid_calls=${invalidCalls}`);
  }
  return out;
}

/** Repair history after budget trimming, immediately before passing it to the LLM. */
export function repairToolMessageProtocol(messages) {
  const repaired = pairToolMessages(messages, true);
  messages.length = 0;
  for (const msg of repaired) messages.push(msg);
  return messages;
}

function explicitToolStepKey(frame) {
  return frame.step == null ? null : JSON.stringify([frame.turnId ?? null, frame.step]);
}

export function toolCallStepKey(turnId, step, callId) {
  return JSON.stringify([turnId ?? null, step, callId]);
}

function normalizeHydratedImageResult(resolved, fallbackMime) {
  const defaultMime = String(fallbackMime || 'image/png').trim() || 'image/png';
  if (!resolved) return { ok: false, reason: 'missing_or_expired' };
  if (Buffer.isBuffer(resolved) || resolved instanceof Uint8Array) {
    const buf = Buffer.isBuffer(resolved) ? resolved : Buffer.from(resolved);
    if (!buf.length) return { ok: false, reason: 'empty_blob' };
    return {
      ok: true,
      block: { type: 'image_url', image_url: { url: `data:${defaultMime};base64,${buf.toString('base64')}` } },
    };
  }
  if (typeof resolved === 'string') {
    const s = resolved.trim();
    if (!s) return { ok: false, reason: 'empty_blob' };
    const url = /^data:[^;]+;base64,.+/i.test(s) ? s : `data:${defaultMime};base64,${s}`;
    return { ok: true, block: { type: 'image_url', image_url: { url } } };
  }
  if (typeof resolved !== 'object') return { ok: false, reason: 'invalid_resolver_result' };
  if (resolved.ok === false) {
    return { ok: false, reason: String(resolved.reason || 'missing_or_expired') };
  }
  if (resolved.type === 'image_url') {
    const url = typeof resolved.image_url === 'string'
      ? resolved.image_url.trim()
      : (resolved.image_url && typeof resolved.image_url.url === 'string' ? resolved.image_url.url.trim() : '');
    if (url) return { ok: true, block: { type: 'image_url', image_url: { url } } };
    return { ok: false, reason: 'invalid_image_url' };
  }
  const directUrl = typeof resolved.dataUrl === 'string'
    ? resolved.dataUrl.trim()
    : (typeof resolved.url === 'string' ? resolved.url.trim() : '');
  if (directUrl) {
    return { ok: true, block: { type: 'image_url', image_url: { url: directUrl } } };
  }
  const mime = String(resolved.mime || resolved.mediaType || resolved.mimeType || defaultMime).trim() || defaultMime;
  if (Buffer.isBuffer(resolved.buffer) || resolved.buffer instanceof Uint8Array) {
    const buf = Buffer.isBuffer(resolved.buffer) ? resolved.buffer : Buffer.from(resolved.buffer);
    if (!buf.length) return { ok: false, reason: 'empty_blob' };
    return {
      ok: true,
      block: { type: 'image_url', image_url: { url: `data:${mime};base64,${buf.toString('base64')}` } },
    };
  }
  const b64 = typeof resolved.dataBase64 === 'string'
    ? resolved.dataBase64.trim()
    : (typeof resolved.base64 === 'string'
      ? resolved.base64.trim()
      : (typeof resolved.data === 'string' ? resolved.data.trim() : ''));
  if (b64) {
    return {
      ok: true,
      block: { type: 'image_url', image_url: { url: `data:${mime};base64,${b64}` } },
    };
  }
  return { ok: false, reason: String(resolved.reason || 'missing_or_expired') };
}

function resolveImageAttachmentBlock(ref, frame, { attachmentResolver, attachmentsDir }) {
  if (!ref || !ATTACHMENT_ID_RE.test(ref.id)) {
    return { ok: false, reason: 'invalid_ref' };
  }
  if (typeof attachmentResolver === 'function') {
    try {
      const resolved = attachmentResolver(ref, frame);
      return normalizeHydratedImageResult(resolved, ref.mime);
    } catch {
      return { ok: false, reason: 'resolver_error' };
    }
  }
  const dirStr = typeof attachmentsDir === 'string' ? attachmentsDir.trim() : '';
  if (dirStr) {
    const binPath = path.join(dirStr, `${ref.id}.bin`);
    try {
      const buf = fs.readFileSync(binPath);
      if (!buf.length) return { ok: false, reason: 'empty_blob' };
      return {
        ok: true,
        block: {
          type: 'image_url',
          image_url: { url: `data:${ref.mime};base64,${buf.toString('base64')}` },
        },
      };
    } catch (err) {
      const code = err && err.code;
      return { ok: false, reason: code === 'ENOENT' ? 'blob_missing_on_disk' : 'blob_unreadable' };
    }
  }
  return { ok: false, reason: 'no_resolver_or_dir' };
}

function formatImageDegradedPlaceholder(ref) {
  return `[图片附件未水合/已过期: ${ref.id} (${ref.mime}, ${ref.bytes}B)]`;
}

function isProjectableImageItem(im) {
  if (!im || typeof im !== 'object') return false;
  return Boolean(
    im.data
    || im.url
    || im.image_url
    || (im.type === 'image_ref' && typeof im.relPath === 'string' && im.relPath.trim())
  );
}

/**
 * 从 <attachmentsDir>/<relPath> 安全水合 CAS image_ref 为标准 inline image 块。
 * 严格校验路径穿越与符号链接，绝不读取 attachmentsDir 之外的任何文件。
 */
function resolveCasImageRef(item, attachmentsDir) {
  if (!item || item.type !== 'image_ref' || typeof item.relPath !== 'string') {
    return { ok: false, reason: 'invalid_image_ref' };
  }
  const relRaw = item.relPath.trim();
  if (!relRaw || relRaw.includes('\0')) {
    return { ok: false, reason: 'invalid_image_ref' };
  }
  const dirStr = typeof attachmentsDir === 'string' ? attachmentsDir.trim() : '';
  if (!dirStr) {
    return { ok: false, reason: 'no_attachments_dir' };
  }
  const baseAbs = path.resolve(dirStr);
  const targetAbs = path.resolve(baseAbs, relRaw);
  const rel = path.relative(baseAbs, targetAbs);
  if (!rel || rel === '.' || rel === '..' || rel.startsWith('..' + path.sep) || path.isAbsolute(rel)) {
    return { ok: false, reason: 'path_traversal' };
  }
  try {
    const lst = fs.lstatSync(targetAbs);
    if (lst.isSymbolicLink() || !lst.isFile()) {
      return { ok: false, reason: 'invalid_blob_target' };
    }
    const buf = fs.readFileSync(targetAbs);
    if (!buf.length) return { ok: false, reason: 'empty_blob' };
    return {
      ok: true,
      block: {
        type: 'image',
        mediaType: String(item.mediaType || item.media_type || 'image/png'),
        data: buf.toString('base64'),
      },
    };
  } catch (err) {
    const code = err && err.code;
    return { ok: false, reason: code === 'ENOENT' ? 'blob_missing_on_disk' : 'blob_unreadable' };
  }
}

/** 将历史帧序列转为消息数组并定位锚点 user 索引（自动合并并发 TOOL_CALL，绝不产生连续两条 user，且 messages 中 0 条中间 system）。 */
export function framesToDialogWithMeta(frames, {
  latestImages = null,
  anchorUserSeq = null,
  turnThinkingMap = null,
  attachmentResolver = null,
  attachmentsDir = null,
  maxActiveImages = DEFAULT_MAX_ACTIVE_IMAGES,
  stickyImagesUntilEpoch = DEFAULT_CONTEXT_MANAGER_OPTS.stickyImagesUntilEpoch,
  maxStickyImages = DEFAULT_CONTEXT_MANAGER_OPTS.maxStickyImages,
  repairToolProtocol = false,
} = {}) {
  const list = Array.isArray(frames) ? frames : [];
  const msgs = [];
  let anchorUserIndex = -1;
  const targetSeq = Number.isFinite(Number(anchorUserSeq)) ? Number(anchorUserSeq) : null;
  const hasLatestImages = Array.isArray(latestImages) && latestImages.length > 0;
  const imageLimit = (maxActiveImages !== null && maxActiveImages !== undefined && Number.isFinite(Number(maxActiveImages)))
    ? Math.max(0, Math.floor(Number(maxActiveImages)))
    : DEFAULT_MAX_ACTIVE_IMAGES;
  const keepStickyImages = stickyImagesUntilEpoch === true;
  const imgBudget = Math.max(1, Math.floor(Number(maxStickyImages) || DEFAULT_CONTEXT_MANAGER_OPTS.maxStickyImages));
  const stepAssistants = new Map();
  const callGroups = new Map();
  const frameOwners = new WeakMap();
  const legacyResults = new Map();
  let legacyGroup = null;
  let previousAssistant = null;
  let turnBoundary = 0;
  const legacyKey = (turn, frame) => JSON.stringify([turn, frame.turnId ?? null, frame.callId]);
  for (const frame of list) {
    if (frame?.type === FRAME.USER) turnBoundary += 1;
    if (frame?.type === FRAME.TOOL_RESULT && frame.step == null) {
      const key = legacyKey(turnBoundary, frame);
      if (!legacyResults.has(key)) legacyResults.set(key, Number(frame.batchSize) || 0);
    }
  }
  turnBoundary = 0;

  // ★ 换气 v3.1 历史图片粘滞保护（stickyImagesUntilEpoch）：
  //   - true：在未超图上限且未触发 Epoch 压缩前，保留前序轮次旧图，防止跨轮发新消息/新图时原地抹除旧图击穿 KV Cache；
  //   - false：兼容旧策略，仅保留最新一条带图 user 帧（传入 latestImages 时丢弃历史旧图）。
  const keepImageIndices = new Set();
  if (keepStickyImages) {
    let remaining = Math.max(0, imgBudget - (hasLatestImages ? latestImages.length : 0));
    for (let i = list.length - 1; i >= 0; i--) {
      const fr = list[i];
      if (
        fr
        && fr.type === FRAME.USER
        && Array.isArray(fr.images)
        && fr.images.some((im) => isProjectableImageItem(im))
      ) {
        const validCount = fr.images.filter((im) => isProjectableImageItem(im)).length;
        if (validCount <= remaining || (keepImageIndices.size === 0 && !hasLatestImages)) {
          keepImageIndices.add(i);
          remaining = Math.max(0, remaining - validCount);
        }
      }
    }
  } else if (!hasLatestImages) {
    for (let i = list.length - 1; i >= 0; i--) {
      const fr = list[i];
      if (
        fr
        && fr.type === FRAME.USER
        && Array.isArray(fr.images)
        && fr.images.some((im) => isProjectableImageItem(im))
      ) {
        keepImageIndices.add(i);
        break;
      }
    }
  }

  let pendingClosureNotes = [];
  let pendingBusNotes = [];
  let hydratedImageCount = 0;
  const degradedAttachments = [];

  for (let idx = 0; idx < list.length; idx++) {
    const f = list[idx];
    if (!f) continue;

    if (isProjectedClosedEvent(f)) {
      pendingClosureNotes.push(f.projectedNote.trim());
      continue;
    }

    if (isProjectedBusNoteEvent(f)) {
      const clipped = clipBusProjectedNote(f.projectedNote);
      if (clipped) pendingBusNotes.push(clipped);
      continue;
    }

    switch (f.type) {
      case FRAME.USER: {
        turnBoundary += 1;
        legacyGroup = null;
        previousAssistant = null;
        stepAssistants.clear();
        callGroups.clear();
        const closurePrefix = pendingClosureNotes.length
          ? `[后台委派任务结案摘要]\n${pendingClosureNotes.join('\n')}`
          : '';
        pendingClosureNotes = [];

        let busNotesPrefix = '';
        if (pendingBusNotes.length) {
          const totalBus = pendingBusNotes.length;
          const keptBus = pendingBusNotes.slice(-MAX_PROJECTED_BUS_NOTES_PER_USER);
          const foldedBusCount = totalBus - keptBus.length;
          const lines = keptBus.map((n) => `- ${n}`);
          if (foldedBusCount > 0) {
            lines.unshift(`- （另有 ${foldedBusCount} 条较早的外部推送简记已自动折叠）`);
          }
          busNotesPrefix = `[桌宠近期外部推送记录]\n${lines.join('\n')}`;
        }
        pendingBusNotes = [];

        const rawAtts = Array.isArray(f.attachments) ? f.attachments : [];
        const imgsForFrame = [];
        const fallbackNotes = [];

        for (const rawAtt of rawAtts) {
          const ref = sanitizeAttachmentRef(rawAtt);
          if (!ref) {
            if (rawAtt && typeof rawAtt === 'object' && String(rawAtt.kind || '').trim().toLowerCase() === 'image') {
              fallbackNotes.push('[图片附件未水合/已过期: invalid]');
              degradedAttachments.push({ id: null, reason: 'invalid_ref' });
            }
            continue;
          }
          if (ref.kind !== 'image') {
            const label = ref.filename ? `${ref.filename} · ${ref.id}` : ref.id;
            fallbackNotes.push(`[文件附件引用: ${label} (${ref.mime}, ${ref.bytes}B)]`);
            continue;
          }
          if (hydratedImageCount >= imageLimit) {
            fallbackNotes.push(formatImageDegradedPlaceholder(ref));
            degradedAttachments.push({ id: ref.id, reason: 'active_cap_reached' });
            continue;
          }
          const resolved = resolveImageAttachmentBlock(ref, f, { attachmentResolver, attachmentsDir });
          if (resolved.ok && resolved.block) {
            imgsForFrame.push(resolved.block);
            hydratedImageCount += 1;
          } else {
            fallbackNotes.push(formatImageDegradedPlaceholder(ref));
            degradedAttachments.push({ id: ref.id, reason: resolved.reason || 'missing_or_expired' });
          }
        }

        if (keepImageIndices.has(idx) && Array.isArray(f.images) && f.images.length) {
          for (const im of f.images) {
            if (!im || typeof im !== 'object') continue;
            if (im.type === 'image_ref' && im.relPath) {
              const resolved = resolveCasImageRef(im, attachmentsDir);
              if (resolved.ok && resolved.block) {
                imgsForFrame.push(resolved.block);
              } else {
                const label = im.casSha256 ? String(im.casSha256).slice(0, 12) : 'cas';
                const mt = String(im.mediaType || im.media_type || 'image/png');
                const bytes = Number(im.bytes) || 0;
                fallbackNotes.push(`[图片附件未水合/已过期: ${label} (${mt}, ${bytes}B)]`);
                degradedAttachments.push({ id: im.casSha256 || null, reason: resolved.reason || 'blob_missing_on_disk' });
              }
            } else if (im.type === 'image_url' && im.image_url) {
              imgsForFrame.push({ type: 'image_url', image_url: im.image_url });
            } else if (im.data) {
              imgsForFrame.push({
                type: 'image',
                mediaType: String(im.mediaType || im.media_type || 'image/png'),
                data: String(im.data),
              });
            } else if (im.url) {
              imgsForFrame.push({ type: 'image_url', image_url: { url: String(im.url) } });
            }
          }
        }
        const prevBeforeUser = msgs.length ? msgs[msgs.length - 1] : null;
        const prevUserMeta = (prevBeforeUser && prevBeforeUser.role === 'user')
          ? getSyntheticCheckpointMeta(prevBeforeUser)
          : null;
        const combinedUserText = [closurePrefix, busNotesPrefix, String(f.text || ''), ...fallbackNotes].filter(Boolean).join('\n\n');
        pushMergedUserMessage(msgs, combinedUserText, imgsForFrame.length ? imgsForFrame : null);
        const curUserMsg = msgs[msgs.length - 1];
        if (curUserMsg && curUserMsg.role === 'user') {
          if (prevBeforeUser === curUserMsg && prevUserMeta && prevUserMeta.isSyntheticCheckpoint) {
            setSyntheticCheckpointMeta(curUserMsg, {
              isSyntheticCheckpoint: true,
              checkpointCount: prevUserMeta.checkpointCount,
              hasUserBody: true,
            });
          } else if (!prevUserMeta || !prevUserMeta.isSyntheticCheckpoint) {
            // 明确标记为非合成普通用户消息：即使用户手写 [CHECKPOINT_CONTEXT] 也不得冒充检查点逃避预算裁剪
            setSyntheticCheckpointMeta(curUserMsg, {
              isSyntheticCheckpoint: false,
              checkpointCount: 0,
              hasUserBody: true,
            });
          }
        }
        if (targetSeq !== null && Number(f.seq) === targetSeq) {
          anchorUserIndex = msgs.length - 1;
        }
        break;
      }
      case FRAME.ASSISTANT: {
        const aMsg = { role: 'assistant', content: f.text || '' };
        const key = explicitToolStepKey(f);
        const owner = key === null ? null : stepAssistants.get(key);
        if (owner) {
          owner.content = [owner.content, aMsg.content].filter(Boolean).join('\n\n');
          break;
        }
        if (key !== null) stepAssistants.set(key, aMsg);
        previousAssistant = { message: aMsg, turnId: f.turnId ?? null };
        msgs.push(aMsg);
        break;
      }
      case SUMMARY_FRAME_TYPE:
        if (f.transient === true) break;
        if (f.kind === 'dejavu-continuity') {
          prependToLastOrPushUser(msgs, String(f.text || ''));
          if (msgs.length && msgs[msgs.length - 1].role === 'user' && !getSyntheticCheckpointMeta(msgs[msgs.length - 1])) {
            setSyntheticCheckpointMeta(msgs[msgs.length - 1], { isSyntheticCheckpoint: false, checkpointCount: 0, hasUserBody: true });
          }
        } else {
          // ★ 换气 v3.1：检查点 role='user' 化（带 [CHECKPOINT_CONTEXT] 标记与内部合成元信息，自动合并相邻 user），
          //   彻底消灭 messages[1..N] 中的 role='system'（防止污染 Anthropic/Gemini 顶层 system 与严格模板 400）。
          const wrapped = wrapCheckpointContextText(f.text || '');
          if (wrapped) {
            const prevMsg = msgs.length ? msgs[msgs.length - 1] : null;
            const prevMeta = (prevMsg && prevMsg.role === 'user') ? getSyntheticCheckpointMeta(prevMsg) : null;
            pushMergedUserMessage(msgs, wrapped);
            const curMsg = msgs[msgs.length - 1];
            if (curMsg && curMsg.role === 'user') {
              if (prevMsg !== curMsg) {
                setSyntheticCheckpointMeta(curMsg, { isSyntheticCheckpoint: true, checkpointCount: 1, hasUserBody: false });
              } else if (prevMeta && prevMeta.isSyntheticCheckpoint && !prevMeta.hasUserBody) {
                setSyntheticCheckpointMeta(curMsg, {
                  isSyntheticCheckpoint: true,
                  checkpointCount: prevMeta.checkpointCount + 1,
                  hasUserBody: false,
                });
              }
            }
          }
        }
        break;
      case FRAME.SYSTEM:
        // ★ 包尾改造：transient 的 SYSTEM 帧只留档（如换气重开提示），内容只进下一次请求的包尾，不进正文
        if (f.transient === true) break;
        // 既视感 3.0 新会话初始化帧：只注入一次，作为普通对话上下文并入首轮 user 消息（与其余历史等同，可正常被压缩）
        if (f.kind === 'dejavu-continuity') {
          prependToLastOrPushUser(msgs, String(f.text || ''));
          if (msgs.length && msgs[msgs.length - 1].role === 'user' && !getSyntheticCheckpointMeta(msgs[msgs.length - 1])) {
            setSyntheticCheckpointMeta(msgs[msgs.length - 1], { isSyntheticCheckpoint: false, checkpointCount: 0, hasUserBody: true });
          }
          break;
        }
        {
          const wrapped = wrapCheckpointContextText(f.text || '');
          if (wrapped) {
            const prevMsg = msgs.length ? msgs[msgs.length - 1] : null;
            const prevMeta = (prevMsg && prevMsg.role === 'user') ? getSyntheticCheckpointMeta(prevMsg) : null;
            pushMergedUserMessage(msgs, wrapped);
            const curMsg = msgs[msgs.length - 1];
            if (curMsg && curMsg.role === 'user') {
              if (prevMsg !== curMsg) {
                setSyntheticCheckpointMeta(curMsg, { isSyntheticCheckpoint: true, checkpointCount: 1, hasUserBody: false });
              } else if (prevMeta && prevMeta.isSyntheticCheckpoint && !prevMeta.hasUserBody) {
                setSyntheticCheckpointMeta(curMsg, {
                  isSyntheticCheckpoint: true,
                  checkpointCount: prevMeta.checkpointCount + 1,
                  hasUserBody: false,
                });
              }
            }
          }
        }
        break;
      case FRAME.TOOL_CALL: {
        const rawArgsObj = f.__projectedArgs !== undefined ? f.__projectedArgs : (f.args || {});
        const canonArgs = canonicalizeJsonValue(rawArgsObj);
        const tc = {
          id: f.callId,
          type: 'function',
          function: { name: f.name, arguments: JSON.stringify(canonArgs) },
        };
        const key = explicitToolStepKey(f);
        const turnId = f.turnId ?? null;
        const callKey = legacyKey(turnBoundary, f);
        const batchSize = legacyResults.get(callKey) || 0;
        const startsAfterText = previousAssistant?.turnId === turnId
          && previousAssistant.message === msgs.at(-1) && !previousAssistant.message.tool_calls;
        let assistantMsg = key === null ? null : stepAssistants.get(key);
        // A declared batch is sealed by its calls, even if a result never arrived.
        if (key === null && legacyGroup?.turnId === turnId && batchSize !== 1
            && (legacyGroup.expected > 0
              ? legacyGroup.count < legacyGroup.expected
              : (legacyGroup.pending.size > 0
                && (!startsAfterText || !legacyGroup.hasOpeningText
                  || [...legacyGroup.pending].every((pending) => legacyResults.has(pending)))))) {
          assistantMsg = legacyGroup.message;
        }
        if (!assistantMsg) {
          // Older frames omit step. A text frame immediately before the first call
          // can supply its content, while subsequent calls use the inferred batch.
          assistantMsg = key === null && startsAfterText
            ? previousAssistant.message : { role: 'assistant', content: '' };
          if (assistantMsg !== msgs.at(-1)) msgs.push(assistantMsg);
          if (key !== null) stepAssistants.set(key, assistantMsg);
          else legacyGroup = { turnId, message: assistantMsg, hasOpeningText: startsAfterText, pending: new Set(), count: 0, expected: 0 };
        }
        projectedToolTurns.set(assistantMsg, turnId);
        (assistantMsg.tool_calls ??= []).push(tc);
        if (key === null) {
          legacyGroup.pending.add(callKey);
          legacyGroup.count += 1;
          legacyGroup.expected = Math.max(legacyGroup.expected, batchSize);
          callGroups.set(callKey, legacyGroup);
        }
        if (turnThinkingMap && typeof turnThinkingMap.get === 'function' && f.callId && !assistantMsg.__thinking) {
          const think = (key !== null ? turnThinkingMap.get(toolCallStepKey(f.turnId, f.step, f.callId)) : null)
            || turnThinkingMap.get(f.callId);
          if (think) assistantMsg.__thinking = think;
        }
        break;
      }
      case FRAME.TOOL_RESULT: {
        const key = explicitToolStepKey(f);
        const callKey = legacyKey(turnBoundary, f);
        callGroups.get(callKey)?.pending.delete(callKey);
        const message = { role: 'tool', tool_call_id: f.callId, content: frameToolText(f) };
        projectedToolTurns.set(message, f.turnId);
        if (key !== null) {
          const ownerAssistant = stepAssistants.get(key);
          frameOwners.set(message, ownerAssistant);
          if (ownerAssistant) projectedToolOwners.set(message, ownerAssistant);
        }
        msgs.push(message);
        break;
      }
      default:
        break;
    }
  }

  if (hasLatestImages && msgs.length) {
    let imgIdx = (anchorUserIndex >= 0 && msgs[anchorUserIndex] && msgs[anchorUserIndex].role === 'user')
      ? anchorUserIndex
      : -1;
    if (imgIdx < 0) {
      for (let i = msgs.length - 1; i >= 0; i--) {
        if (msgs[i].role === 'user') { imgIdx = i; break; }
      }
    }
    if (imgIdx >= 0) {
      // 去重：兼容 image 与 image_url 两种多模态块，避免同一张图重复叠加
      const alreadyHasImages = Array.isArray(msgs[imgIdx].content)
        && msgs[imgIdx].content.some((b) => b && (b.type === 'image' || b.type === 'image_url'));
      if (!alreadyHasImages) {
        if (typeof msgs[imgIdx].content === 'string') {
          msgs[imgIdx] = cloneWithCheckpointMeta(msgs[imgIdx], { ...msgs[imgIdx], content: [{ type: 'text', text: msgs[imgIdx].content }, ...latestImages] });
        } else if (Array.isArray(msgs[imgIdx].content)) {
          msgs[imgIdx] = cloneWithCheckpointMeta(msgs[imgIdx], { ...msgs[imgIdx], content: [...msgs[imgIdx].content, ...latestImages] });
        }
      }
    }
  }

  const danglingClosureNotesCount = pendingClosureNotes.length;

  const anchor = msgs[anchorUserIndex];
  const messages = pairToolMessages(msgs, repairToolProtocol, frameOwners);
  return {
    messages,
    anchorUserIndex: anchor ? messages.indexOf(anchor) : -1,
    hydratedImageCount,
    degradedAttachments,
    danglingClosureNotesCount,
  };
}

/** 将历史帧序列转为消息数组（自动合并并发 TOOL_CALL，绝不产生连续两条 user）。 */
export function framesToDialogMessages(frames, opts = {}) {
  return framesToDialogWithMeta(frames, opts).messages;
}

function attachBlocksToUserMessage(msg, matBlock, tailBlock) {
  if (!msg || (!matBlock && !tailBlock)) return msg;
  const combineText = (orig) => {
    const base = String(orig || '');
    const parts = [];
    if (matBlock) parts.push(matBlock);
    if (base) parts.push(base);
    if (tailBlock) parts.push(tailBlock);
    return parts.join('\n\n');
  };
  if (typeof msg.content === 'string') {
    return { ...msg, content: combineText(msg.content) };
  }
  if (Array.isArray(msg.content)) {
    const blocks = msg.content.slice();
    const idx = blocks.findIndex((b) => b && b.type === 'text');
    if (idx >= 0) {
      blocks[idx] = { ...blocks[idx], text: combineText(blocks[idx].text) };
    } else {
      blocks.unshift({ type: 'text', text: combineText('') });
    }
    return { ...msg, content: blocks };
  }
  return msg;
}

/**
 * 将 Slot ⑤ material 与瞬态 ephemeralTail 并入目标 user 消息：
 * - 有显式 input 时：拼成 [matBlock, input, tailBlock] 并追加为唯一尾 user；
 * - 无显式 input 且给出稳定 anchorUserIndex（单轮多步工具循环中锚定本轮起始 user）时：
 *   稳定附着在该锚点 user 上，保证单轮多步调用从头到尾 100% 逐字节 append-only，不破坏 KV Cache；
 * - 否则若尾部是 user 则并入尾 user，若尾部是 tool/assistant 则追加唯一尾 user（绝不改写旧历史）。
 */
function mergeMaterialIntoTail(
  messages,
  materialText,
  explicitInput = null,
  explicitInputImages = null,
  { ephemeralTail = '', anchorUserIndex = -1 } = {}
) {
  const out = messages.map((m) => (m ? { ...m } : m)).filter(Boolean);
  const mat = String(materialText || '').trim();
  const tail = String(ephemeralTail || '').trim();
  const hasExplicitInput = explicitInput !== null && explicitInput !== undefined;

  const matBlock = mat ? `【本轮背景素材】\n${mat}\n【本轮背景素材结束】` : '';
  const tailBlock = tail ? `【本轮时空与运行态】\n${tail}\n【本轮时空与运行态结束】` : '';

  if (hasExplicitInput) {
    const parts = [];
    if (matBlock) parts.push(matBlock);
    parts.push(String(explicitInput));
    if (tailBlock) parts.push(tailBlock);
    pushMergedUserMessage(out, parts.join('\n\n'), explicitInputImages);
    return out;
  }

  if (!matBlock && !tailBlock) return out;

  // 单轮多步工具调用循环锚定模式：始终附着在当前轮起始的同一条 user 消息，整轮 100% 逐字节冻结！
  if (
    Number.isInteger(anchorUserIndex)
    && anchorUserIndex >= 0
    && anchorUserIndex < out.length
    && out[anchorUserIndex]
    && out[anchorUserIndex].role === 'user'
  ) {
    out[anchorUserIndex] = attachBlocksToUserMessage(out[anchorUserIndex], matBlock, tailBlock);
    return out;
  }

  const last = out.length ? out[out.length - 1] : null;
  if (last && last.role === 'user') {
    out[out.length - 1] = attachBlocksToUserMessage(last, matBlock, tailBlock);
    return out;
  }

  // 尾部是 tool 或 assistant 且未提供稳定锚点时，不改写历史旧 user，在尾部追加唯一 user。
  const combined = [matBlock, tailBlock].filter(Boolean).join('\n\n');
  out.push({ role: 'user', content: combined });
  return out;
}

/** 把历史消息切分成「整轮单元」，确保裁剪历史时整轮裁切且不拆散 tool_calls/tool 对。 */
function groupHistoryIntoTurns(historyMessages) {
  const groups = [];
  let current = [];
  for (const m of historyMessages) {
    if (!m) continue;
    if (m.role === 'user' && current.length > 0) {
      groups.push(current);
      current = [m];
    } else {
      current.push(m);
    }
  }
  if (current.length) groups.push(current);
  return groups;
}

/**
 * 严格按星枢六槽位顺序拼装模型请求消息数组，并按星枢 §7 顺序做预算裁剪：
 *   ① persona  （永不剪裁）
 *   ② manual   （永不剪裁）
 *   ③ index    （慢变常驻，永不剪裁）
 *   ④ history  （只追加；超预算时在砍完素材后按整轮从最老裁剪，保留 minHistoryTurns）
 *   ⑤ material （超预算最先按 priority 降序裁剪；并入最后一条 user / 本轮锚点 user，绝不产生连续两条 user）
 *   ⑥ input    （永不剪裁）
 *
 * ★ runtimeTail=true（Harness 包尾模式）：⑤ 素材、ephemeralTail、一次性提醒与 tailSections 全部进包尾，
 *   messages 只含正文（system + 历史 + 显式 input），包尾由 buildRuntimeTail 生成并随 runtimeTail 返回；
 *   预算口径照旧把包尾算进总量，裁剪顺序不变（先素材、再时空运行态、再最老历史）。
 *   不传（默认 false）时保持旧行为：素材并入最后一条 user，提醒拼进 system。
 */
/**
 * Optional thin hook for Wave 3 Blume-Capel dSB / Greedy / Knapsack-Density memory candidate packing (W3-C + A4).
 *
 * Strictly observes A4 invariants:
 *   - Unified cost C(s) accounts for envelope + full (+1) + counterfactual warning (-1) + folded pointers (0).
 *   - Returns `{ ok: false, code: 'INFEASIBLE_HARD_BUDGET' }` if hard constraints exceed budget; NEVER silently drops them.
 *   - Marks packed hard-constraint items with `pinnedHardConstraint: true` so generic material trimming cannot remove them.
 */
export function packMemoryCandidatesForContext(candidates, couplings = [], opts = {}) {
  const rawMode = String(opts.packerMode || opts.mode || '').trim().toLowerCase();
  const mode = (rawMode === 'dsb' || rawMode === 'greedy' || rawMode === 'knapsack-density') ? rawMode : null;
  if (!mode || !Array.isArray(candidates) || candidates.length === 0) return null;

  const effectiveTokenizerId = opts.tokenizerId || 'estimate-tokens-v1';
  const countText = (txt) => estimateTokensForTokenizer(txt, effectiveTokenizerId);

  const normalized = candidates.map((c, idx) => {
    const id = c?.id ?? `mem-${idx}`;
    const ptr = c?.ptr ? String(c.ptr).trim() : null;
    const text = String(c?.text ?? c?.snippet ?? '').trim();
    const body = text || `${id}${ptr ? ` (${ptr})` : ''}`;
    const renderedFullText = ptr ? `[${ptr}] ${body}` : body;
    // P0-5 / A4: measure ACTUAL serialized text (including formatted `[ptr] ` prefix), never body-only
    const renderedFullTokens = Math.max(1, countText(renderedFullText));
    const callerCost = Number.isFinite(Number(c?.tokenCost)) && Number(c.tokenCost) > 0
      ? Math.round(Number(c.tokenCost))
      : 0;
    const tokenCost = Math.max(callerCost, renderedFullTokens);

    const renderedPtrTokens = Math.max(1, countText(formatFoldedPointer({ ...c, id, ptr }) + ', '));
    const callerPtrCost = Number.isFinite(Number(c?.pointerTokenCost)) && Number(c.pointerTokenCost) >= 0
      ? Math.round(Number(c.pointerTokenCost))
      : 0;
    const pointerTokenCost = Math.max(callerPtrCost, renderedPtrTokens);

    const renderedWarnTokens = Math.max(1, countText(`- ${formatCounterfactualWarning({ ...c, id, ptr })}`));
    const callerWarnCost = Number.isFinite(Number(c?.warningTokenCost)) && Number(c.warningTokenCost) > 0
      ? Math.round(Number(c.warningTokenCost))
      : 0;
    const warningTokenCost = Math.max(callerWarnCost, renderedWarnTokens);

    // ECHO v4.3 invariant: feed shallow copy prioritizing rankScore ?? score to dSB packer
    // without mutating the original candidate's evidenceScore / score in place.
    const rawEvidenceScore = c?.evidenceScore !== undefined && Number.isFinite(Number(c.evidenceScore))
      ? Number(c.evidenceScore)
      : (Number.isFinite(Number(c?.score)) ? Number(c.score) : 0);
    const packingScore = c?.rankScore !== undefined && Number.isFinite(Number(c.rankScore))
      ? Number(c.rankScore)
      : (Number.isFinite(Number(c?.score)) ? Number(c.score) : rawEvidenceScore);

    return {
      ...c,
      id,
      ptr,
      score: packingScore,
      evidenceScore: rawEvidenceScore,
      text: body,
      renderedFullText,
      tokenCost,
      pointerTokenCost,
      warningTokenCost,
    };
  });

  // P1-09: Forward ECHO candidate `atomicGroups` and `pairCouplings` into `packContextWithDsb`
  let resolvedAtomicGroups = Array.isArray(opts.atomicGroups)
    ? opts.atomicGroups
    : (Array.isArray(candidates.atomicGroups) ? candidates.atomicGroups : null);
  if (!resolvedAtomicGroups) {
    const byGroupId = new Map();
    for (let i = 0; i < normalized.length; i += 1) {
      const gid = normalized[i]?.atomicGroupId ?? normalized[i]?.bundleId ?? null;
      if (!gid) continue;
      const key = String(gid);
      let arr = byGroupId.get(key);
      if (!arr) { arr = []; byGroupId.set(key, arr); }
      arr.push(normalized[i].id);
    }
    const inferred = [];
    for (const [groupId, memberIds] of byGroupId.entries()) {
      if (memberIds.length >= 2) inferred.push({ groupId, memberIds });
    }
    if (inferred.length > 0) resolvedAtomicGroups = inferred;
  }
  const resolvedPairCouplings = Array.isArray(opts.pairCouplings)
    ? opts.pairCouplings
    : (Array.isArray(candidates.pairCouplings) ? candidates.pairCouplings : null);

  const envelopeTokens = Number.isFinite(Number(opts.envelopeTokens)) && Number(opts.envelopeTokens) >= 0
    ? Math.round(Number(opts.envelopeTokens))
    : 16;
  const budget = Math.max(0, Math.floor(Number.isFinite(Number(opts.budget)) ? Number(opts.budget) : 1200));

  const packRes = packContextWithDsb(normalized, couplings, {
    ...opts,
    mode,
    budget,
    envelopeTokens,
    ...(resolvedAtomicGroups && resolvedAtomicGroups.length > 0 ? { atomicGroups: resolvedAtomicGroups } : {}),
    ...(resolvedPairCouplings && resolvedPairCouplings.length > 0 ? { pairCouplings: resolvedPairCouplings } : {}),
  });

  if (!packRes.ok && packRes.code === INFEASIBLE_HARD_BUDGET) {
    return {
      ...packRes,
      materialItems: [],
    };
  }

  const outItems = [];
  for (const sel of packRes.selected) {
    const src = normalized[sel.originalIdx];
    outItems.push({
      id: `mem-full:${sel.id}`,
      priority: sel.isHardConstraint ? 0 : 20,
      pinnedHardConstraint: Boolean(sel.isHardConstraint),
      text: src.renderedFullText,
    });
  }
  if (packRes.counterfactuals.length > 0) {
    outItems.push({
      id: 'mem-counterfactuals',
      priority: 15,
      pinnedHardConstraint: false,
      text: packRes.counterfactuals.map((w) => `- ${w.warningLine}`).join('\n'),
    });
  }
  if (packRes.foldedPointers.length > 0) {
    outItems.push({
      id: 'mem-folded-pointers',
      priority: 80,
      pinnedHardConstraint: false,
      text: `Folded memory pointers: ${packRes.foldedPointers.map((f) => f.pointerRef).join(', ')}`,
    });
  }

  // Post-render token verification against budget (P0-5): trim non-hard items if formatting pushed over budget;
  // if hard constraints alone exceed budget after serialization, explicitly return INFEASIBLE_HARD_BUDGET.
  const measureOut = (items) => (items.length > 0 ? countText(items.map((x) => x.text).join('\n\n')) : 0) + envelopeTokens;
  let renderedTotal = measureOut(outItems);
  while (renderedTotal > budget && outItems.some((x) => !x.pinnedHardConstraint)) {
    let dropIdx = -1;
    for (let i = 0; i < outItems.length; i++) {
      if (outItems[i].pinnedHardConstraint) continue;
      if (dropIdx < 0 || outItems[i].priority >= outItems[dropIdx].priority) {
        dropIdx = i;
      }
    }
    if (dropIdx < 0) break;
    outItems.splice(dropIdx, 1);
    renderedTotal = measureOut(outItems);
  }
  if (renderedTotal > budget) {
    return {
      ...packRes,
      ok: false,
      code: INFEASIBLE_HARD_BUDGET,
      infeasible: true,
      usedTokens: renderedTotal,
      minRequiredTokens: renderedTotal,
      materialItems: [],
      metrics: {
        ...packRes.metrics,
        budgetCompliant: false,
        infeasibleHardBudget: true,
      },
    };
  }

  return {
    ...packRes,
    usedTokens: Math.max(packRes.usedTokens, renderedTotal),
    materialItems: outItems,
    decisionSummary: buildDsbDecisionSummary({
      ...packRes,
      usedTokens: Math.max(packRes.usedTokens, renderedTotal),
    }),
  };
}

/**
 * 构建可直出遥测/UI 消费的 dSB 三态记忆决策摘要（+1 全文 / 0 门牌指针 / -1 冲突警示，零静默丢原话）。
 */
export function buildDsbDecisionSummary(memoryPackerResult) {
  if (!memoryPackerResult || typeof memoryPackerResult !== 'object') return null;
  const decisions = [];
  for (const s of (Array.isArray(memoryPackerResult.selected) ? memoryPackerResult.selected : [])) {
    decisions.push({
      id: String(s.id ?? ''),
      ptr: s.ptr ?? null,
      state: 1,
      label: 'full',
      tokenCost: Number(s.tokenCost) || 0,
      score: Number(s.score) || 0,
      isHardConstraint: Boolean(s.isHardConstraint),
    });
  }
  for (const f of (Array.isArray(memoryPackerResult.foldedPointers) ? memoryPackerResult.foldedPointers : [])) {
    decisions.push({
      id: String(f.id ?? ''),
      ptr: f.ptr ?? f.pointerRef ?? null,
      pointerRef: f.pointerRef ?? null,
      state: 0,
      label: 'pointer',
      tokenCost: Number(f.tokenCost) || 0,
      score: Number(f.score) || 0,
      omitted: false,
    });
  }
  for (const o of (Array.isArray(memoryPackerResult.omittedPointers) ? memoryPackerResult.omittedPointers : [])) {
    decisions.push({
      id: String(o.id ?? ''),
      ptr: o.ptr ?? o.pointerRef ?? null,
      pointerRef: o.pointerRef ?? null,
      state: 0,
      label: 'pointer_omitted',
      tokenCost: 0,
      score: Number(o.score) || 0,
      omitted: true,
    });
  }
  for (const w of (Array.isArray(memoryPackerResult.counterfactuals) ? memoryPackerResult.counterfactuals : [])) {
    decisions.push({
      id: String(w.id ?? ''),
      ptr: w.ptr ?? null,
      state: -1,
      label: 'conflict_warning',
      tokenCost: Number(w.tokenCost) || 0,
      score: Number(w.score) || 0,
      warningLine: String(w.warningLine || ''),
    });
  }
  const counts = {
    full: (memoryPackerResult.selected || []).length,
    pointer: (memoryPackerResult.foldedPointers || []).length,
    omitted: (memoryPackerResult.omittedPointers || []).length,
    conflictWarning: (memoryPackerResult.counterfactuals || []).length,
  };
  return {
    ok: Boolean(memoryPackerResult.ok),
    code: memoryPackerResult.code || null,
    mode: String(memoryPackerResult.mode || 'dsb'),
    usedTokens: Number(memoryPackerResult.usedTokens) || 0,
    budgetTokens: Number(memoryPackerResult.effectiveBudget ?? memoryPackerResult.budget) || 0,
    envelopeTokens: Number(memoryPackerResult.envelopeTokens) || 0,
    counts,
    triStateCounts: {
      '+1': counts.full,
      '0': counts.pointer,
      '-1': counts.conflictWarning,
    },
    decisions: decisions.slice(0, 128),
    objectiveValue: Number(memoryPackerResult.objectiveValue) || 0,
    usedGreedyFallback: Boolean(memoryPackerResult.usedGreedyFallback),
    budgetCompliant: Boolean(memoryPackerResult.metrics?.budgetCompliant ?? memoryPackerResult.ok),
    zeroSilentDrop: true,
  };
}

function roundRatio(n) {
  if (!Number.isFinite(n) || n <= 0) return 0;
  return Math.round(n * 10000) / 10000;
}

/**
 * 构建 6 槽（system / tools / staticSkeleton / history / dynamicTail / memory）Token 占比、
 * Prefix Cache 锁死边界与 VCTX 两阶段仲裁遥测快照（供 /api/huanqi/panel 与 /api/sessions/:id/vitals 消费）。
 */
export function buildSixSlotsTelemetry({
  sixSlotBreakdown = null,
  toolsTokens = 0,
  memoryTokens = 0,
  budgetTokens = DEFAULT_CONTEXT_MANAGER_OPTS.maxTokens,
  totalTokens = null,
  systemPrefixHash = null,
  toolsHash = null,
  prefixHash = null,
  prefixStable = true,
  prefixMatchRatio = null,
  prefixCacheMode = DEFAULT_CONTEXT_MANAGER_OPTS.prefixCacheMode,
  vctxArbitration = null,
  toolsEstimation = null,
  exactComponents = null,
  sampled = true,
} = {}) {
  const b = sixSlotBreakdown && typeof sixSlotBreakdown === 'object' ? sixSlotBreakdown : {};
  const systemTok = Math.max(0, Math.round((Number(b.persona) || 0) + (Number(b.manual) || 0)));
  const toolsTok = Math.max(0, Math.round(Number(toolsTokens) || 0));
  const protocolOverheadTokens = toolsTok > 0 ? 8 : 0;
  const staticSkeletonTok = Math.max(0, Math.round(Number(b.index) || 0));
  const historyTok = Math.max(0, Math.round((Number(b.history) || 0) + (Number(b.input) || 0)));
  const rawMaterialTok = Math.max(0, Math.round(Number(b.material) || 0));
  const memTok = Math.max(0, Math.round(Number(memoryTokens) || 0));
  const dynamicTailTok = Math.max(0, rawMaterialTok - Math.min(rawMaterialTok, memTok));
  const sumSlots = systemTok + toolsTok + staticSkeletonTok + historyTok + dynamicTailTok + memTok;
  const compiledTotalTokens = Number.isFinite(Number(totalTokens)) && Number(totalTokens) > 0
    ? Math.round(Number(totalTokens))
    : sumSlots;
  const effTotal = Math.max(sumSlots, compiledTotalTokens);
  const effBudget = Math.max(1, Math.round(Number(budgetTokens) || DEFAULT_CONTEXT_MANAGER_OPTS.maxTokens));
  const denom = Math.max(1, effTotal);
  const lockedPrefixTokens = systemTok + toolsTok + staticSkeletonTok;
  const fiveSegmentSum = systemTok + staticSkeletonTok + historyTok + dynamicTailTok + memTok;
  const estimatorDeltaTokens = sumSlots - compiledTotalTokens;

  const reconciliation = {
    slotSumTokens: sumSlots,
    fiveSegmentSum,
    compiledTotalTokens,
    compiledBudgetTokens: effBudget,
    protocolOverheadTokens,
    estimatorDeltaTokens,
    estimatorSources: {
      slotText: 'estimateSegmentedTokens',
      messageEnvelope: 'charsPerToken+4',
      tools: toolsEstimation && toolsEstimation.stage ? toolsEstimation.stage : 'caller_or_canonical',
    },
    ...(toolsEstimation ? { toolsEstimation } : {}),
    ...(exactComponents ? { exactComponents } : {}),
  };

  const makeSlot = (tok, locked) => ({
    tokens: tok,
    ratio: roundRatio(tok / denom),
    budgetRatio: roundRatio(tok / effBudget),
    locked,
  });

  const slots = {
    system: makeSlot(systemTok, true),
    tools: makeSlot(toolsTok, true),
    staticSkeleton: makeSlot(staticSkeletonTok, true),
    history: makeSlot(historyTok, false),
    dynamicTail: makeSlot(dynamicTailTok, false),
    memory: makeSlot(memTok, false),
  };

  return {
    sampled: Boolean(sampled),
    budgetTokens: effBudget,
    totalTokens: effTotal,
    compiledTotalTokens,
    watermarkRatio: roundRatio(effTotal / effBudget),
    reconciliation,
    prefixCacheBoundary: {
      lockedPrefixTokens,
      lockedPrefixRatio: roundRatio(lockedPrefixTokens / denom),
      lockedBudgetRatio: roundRatio(lockedPrefixTokens / effBudget),
      boundarySlot: 'staticSkeleton',
      dynamicTailExcludedFromPrefix: true,
      systemPrefixHash: systemPrefixHash || null,
      toolsHash: toolsHash || null,
      prefixHash: prefixHash || null,
      prefixStable: Boolean(prefixStable),
      prefixMatchRatio: prefixMatchRatio === null || prefixMatchRatio === undefined ? null : roundRatio(Number(prefixMatchRatio)),
      prefixCacheMode: String(prefixCacheMode || DEFAULT_CONTEXT_MANAGER_OPTS.prefixCacheMode),
    },
    slots,
    tokens: {
      system: systemTok,
      tools: toolsTok,
      staticSkeleton: staticSkeletonTok,
      history: historyTok,
      dynamicTail: dynamicTailTok,
      memory: memTok,
      total: effTotal,
    },
    ratios: {
      system: slots.system.ratio,
      tools: slots.tools.ratio,
      staticSkeleton: slots.staticSkeleton.ratio,
      history: slots.history.ratio,
      dynamicTail: slots.dynamicTail.ratio,
      memory: slots.memory.ratio,
    },
    ...(vctxArbitration ? {
      vctxArbitration: {
        ok: Boolean(vctxArbitration.ok),
        mode: String(vctxArbitration.mode || 'unknown'),
        generationId: vctxArbitration.generationId ?? null,
        B_total: Number(vctxArbitration.B_total) || effBudget,
        B_page_in: Number(vctxArbitration.B_page_in) || 0,
        pageCap: Number(vctxArbitration.pageCap) || 0,
        singlePageTokens: Number(vctxArbitration.singlePageTokens) || 0,
        halved: Boolean(vctxArbitration.halved),
        overflow: Boolean(vctxArbitration.overflow),
      },
    } : {}),
  };
}

export function assembleSixSlotMessages({
  persona = '',
  manual = '',
  index = '',
  historyMessages = [],
  material = '',
  materialItems = [],
  ephemeralTail = '',
  anchorUserIndex = -1,
  input = null,
  inputImages = null,
  ephemeralSystemAlerts = '',
  tailSections = [],
  runtimeTail = false,
  maxTokens = DEFAULT_CONTEXT_MANAGER_OPTS.maxTokens,
  minHistoryTurns = DEFAULT_CONTEXT_MANAGER_OPTS.minHistoryTurns,
  packerMode = DEFAULT_CONTEXT_MANAGER_OPTS.packerMode,
  memoryCandidates = null,
  memoryCouplings = [],
  memoryAtomicGroups = null,
  memoryPairCouplings = null,
  memoryBudget = null,
  memoryEnvelopeTokens = 16,
  toolsTokens = 0,
  sessionId = 'default',
  generationId = null,
  budgetGeneration = null,
  pageCap = null,
  pageInTokens = null,
  singlePageTokens = null,
  stagedPageIns = [],
  activePtrs = null,
  pagedOutPtrs = [],
  onCommitActivePtrs = null,
  deferCommit = false,
  tokenizerId = 'estimate-tokens-v1',
} = {}) {
  const s1 = String(persona || '').trim();
  const s2 = String(manual || '').trim();
  const s3 = String(index || '').trim();
  const alerts = String(ephemeralSystemAlerts || '').trim();
  const tailText = String(ephemeralTail || '').trim();
  const tailMode = runtimeTail === true;

  // P0-06: Bind real tokenizer specification so tokenizerId actually governs token accounting
  const effectiveTokenizerId = String(budgetGeneration?.tokenizerId || tokenizerId || 'estimate-tokens-v1');
  const tokenizerSpec = resolveTokenizerSpec(effectiveTokenizerId);
  const countText = (txt) => estimateTokensForTokenizer(txt, effectiveTokenizerId);
  const countMsg = (msg) => estimateMessageTokensForTokenizer(msg, effectiveTokenizerId);
  const countCtx = (msgs) => estimateContextTokensForTokenizer(msgs, effectiveTokenizerId);

  // Slot ① → ② → ③ 固定顺序拼装 system 消息（按变化频率升序，严禁混入动态时钟/水位，保护前缀缓存）
  const stableSystemParts = [s1, s2, s3].filter(Boolean);
  const stableSystemContent = stableSystemParts.join('\n\n');
  // ★ 包尾模式下一次性提醒不再拼进 system（那会让 system 起的整段前缀失效），改进包尾
  const fullSystemContent = (alerts && !tailMode)
    ? (stableSystemContent ? `${stableSystemContent}\n\n${alerts}` : alerts)
    : stableSystemContent;

  const systemMsg = { role: 'system', content: fullSystemContent };

  const requestedBudget = Number.isFinite(Number(maxTokens)) && Number(maxTokens) > 0
    ? Number(maxTokens)
    : DEFAULT_CONTEXT_MANAGER_OPTS.maxTokens;
  // P1-05: Upstream generation budget is a strict ceiling; downstream callers may narrow it, NEVER expand it.
  const upstreamGenBudget = (budgetGeneration && Number.isFinite(Number(budgetGeneration.budgetTokens)) && Number(budgetGeneration.budgetTokens) > 0)
    ? Math.floor(Number(budgetGeneration.budgetTokens))
    : null;
  const budget = upstreamGenBudget !== null ? Math.min(requestedBudget, upstreamGenBudget) : requestedBudget;
  const normalizedToolsTokens = Math.max(0, Math.round(Number(toolsTokens) || 0));
  const toolsProtocolOverhead = normalizedToolsTokens > 0 ? 8 : 0;
  let memoryPackerResult = null;
  const effectiveMaterialItems = Array.isArray(materialItems) ? materialItems.slice() : [];

  // 归一 Slot ⑤ 素材条目列表（支持带 priority 的多块素材 + 单个字符串 material）
  const normalizedItems = [];
  if (Array.isArray(effectiveMaterialItems)) {
    for (let i = 0; i < effectiveMaterialItems.length; i++) {
      const item = effectiveMaterialItems[i];
      if (!item) continue;
      const text = typeof item === 'string' ? item.trim() : String(item.text || '').trim();
      if (!text) continue;
      normalizedItems.push({
        id: (typeof item === 'object' && item.id) ? String(item.id) : `mat-${i}`,
        priority: (typeof item === 'object' && Number.isFinite(Number(item.priority))) ? Number(item.priority) : 50,
        pinnedHardConstraint: Boolean(typeof item === 'object' && item.pinnedHardConstraint === true),
        order: i,
        text,
      });
    }
  }
  const extraMat = String(material || '').trim();
  if (extraMat) {
    normalizedItems.push({
      id: 'material',
      priority: 10,
      order: normalizedItems.length,
      text: extraMat,
    });
  }

  let keptMaterials = normalizedItems.slice();
  let keptHistory = Array.isArray(historyMessages) ? historyMessages.slice() : [];
  let keptTail = tailText;
  const droppedMaterials = [];
  let droppedHistoryMessages = 0;
  const fixedTailSections = tailMode ? normalizeTailSections(tailSections) : [];
  let builtTail = null;

  const minTurns = Math.max(0, Math.floor(Number(minHistoryTurns) ?? DEFAULT_CONTEXT_MANAGER_OPTS.minHistoryTurns));

  const buildCurrent = () => {
    const matStr = keptMaterials.map((x) => x.text).join('\n\n');
    if (tailMode) {
      // ★ 包尾模式：正文只追加（历史原样 + 显式 input），临时内容统一交给包尾构建器
      const dialog = keptHistory.map((m) => (m ? { ...m } : m)).filter(Boolean);
      if (input !== null && input !== undefined) pushMergedUserMessage(dialog, String(input), inputImages);
      builtTail = buildRuntimeTail([
        keptTail ? { id: 'runtime-state', title: '本轮时空与运行态', text: keptTail } : null,
        ...fixedTailSections,
        matStr ? { id: 'material', title: '本轮背景素材', text: matStr } : null,
        alerts ? { id: 'alerts', text: alerts } : null,
      ]);
      return [systemMsg, ...dialog];
    }
    const effAnchor = (Number.isInteger(anchorUserIndex) && anchorUserIndex >= 0)
      ? anchorUserIndex - droppedHistoryMessages
      : -1;
    const dialog = mergeMaterialIntoTail(keptHistory, matStr, input, inputImages, {
      ephemeralTail: keptTail,
      anchorUserIndex: effAnchor,
    });
    return [systemMsg, ...dialog];
  };
  // P0-06: 完整请求预算口径 = 正文消息 + 包尾（含角色信封） + 工具定义 + 工具协议封装
  const measure = (msgs) => countCtx(msgs)
    + (builtTail ? countMsg({ role: 'user', content: builtTail.text }) : 0)
    + normalizedToolsTokens
    + toolsProtocolOverhead;

  let assembled = buildCurrent();
  let totalTokens = measure(assembled);

  // 预算裁剪第 1 顺位：砍 Slot ⑤ 非硬红线素材（priority 大的先走；同优先级从后往前走；A4 #6 保护 pinnedHardConstraint 绝不被通用裁剪移除）
  while (totalTokens > budget && keptMaterials.some((x) => !x.pinnedHardConstraint)) {
    let dropIdx = -1;
    for (let i = 0; i < keptMaterials.length; i++) {
      const a = keptMaterials[i];
      if (a.pinnedHardConstraint) continue;
      if (dropIdx < 0) {
        dropIdx = i;
        continue;
      }
      const b = keptMaterials[dropIdx];
      if (a.priority > b.priority || (a.priority === b.priority && a.order > b.order)) {
        dropIdx = i;
      }
    }
    if (dropIdx < 0) break;
    const [removed] = keptMaterials.splice(dropIdx, 1);
    droppedMaterials.push(removed.id);
    assembled = buildCurrent();
    totalTokens = measure(assembled);
  }

  if (totalTokens > budget && keptTail) {
    keptTail = '';
    droppedMaterials.push('ephemeralTail');
    assembled = buildCurrent();
    totalTokens = measure(assembled);
  }

  // 预算裁剪第 2 顺位：整轮砍最老的 Slot ④ 历史（保留检查点首帧与至少 minTurns 轮，绝不动 ①②③⑥）
  // ★ 换气 v3.1 联动：同时识别旧 role='system' 与新 role='user' + [CHECKPOINT_CONTEXT] 检查点，
  //   既防止检查点被紧预算误裁，又确保裁剪后绝不出现连续两条 user。
  if (totalTokens > budget && keptHistory.length > 1) {
    const leadingCheckpoints = [];
    let pinnedUserCheckpointText = '';
    let pinnedUserCheckpointCount = 0;
    let bodyStart = 0;
    const workingBody = keptHistory.slice();

    while (bodyStart < workingBody.length && workingBody[bodyStart]) {
      const head = workingBody[bodyStart];
      if (head.role === 'system') {
        leadingCheckpoints.push(head);
        bodyStart++;
        continue;
      }
      if (head.role === 'user' && isCheckpointContextMessage(head)) {
        const split = splitMergedCheckpointUserMessage(head);
        if (split && split.restMessage) {
          // 检查点（支持连续多段）与首轮 user 合并在同一条消息：抽出全部合成检查点单独锁定，首轮正文留在 turns[0] 接受正常整轮裁剪
          pinnedUserCheckpointText = [pinnedUserCheckpointText, split.checkpointText].filter(Boolean).join('\n\n');
          pinnedUserCheckpointCount += split.checkpointCount || 1;
          workingBody[bodyStart] = split.restMessage;
          break;
        }
        // 纯检查点 user 消息（可能包含连续多段合成检查点，无合并的用户原话）
        pinnedUserCheckpointText = [pinnedUserCheckpointText, (split && split.checkpointText) || extractMessageFirstText(head)].filter(Boolean).join('\n\n');
        pinnedUserCheckpointCount += (split && split.checkpointCount) || 1;
        bodyStart++;
        continue;
      }
      break;
    }

    const rebuildWithLeadingCheckpoints = (flatTurns) => {
      const out = [...leadingCheckpoints];
      const rest = flatTurns.slice();
      if (pinnedUserCheckpointText) {
        if (rest.length > 0 && rest[0] && rest[0].role === 'user') {
          const first = rest[0];
          let mergedFirst = first;
          if (typeof first.content === 'string') {
            mergedFirst = { ...first, content: `${pinnedUserCheckpointText}\n\n${first.content}` };
          } else if (Array.isArray(first.content)) {
            const blocks = first.content.slice();
            const ti = blocks.findIndex((b) => b && b.type === 'text');
            if (ti >= 0) {
              blocks[ti] = { ...blocks[ti], text: `${pinnedUserCheckpointText}\n\n${blocks[ti].text || ''}` };
            } else {
              blocks.unshift({ type: 'text', text: pinnedUserCheckpointText });
            }
            mergedFirst = { ...first, content: blocks };
          }
          rest[0] = setSyntheticCheckpointMeta(mergedFirst, {
            isSyntheticCheckpoint: true,
            checkpointCount: Math.max(1, pinnedUserCheckpointCount),
            hasUserBody: true,
          });
        } else {
          out.push(setSyntheticCheckpointMeta(
            { role: 'user', content: pinnedUserCheckpointText },
            { isSyntheticCheckpoint: true, checkpointCount: Math.max(1, pinnedUserCheckpointCount), hasUserBody: false },
          ));
        }
      }
      return [...out, ...rest];
    };

    const turns = groupHistoryIntoTurns(workingBody.slice(bodyStart));
    const effectiveMinTurns = (input !== null && input !== undefined)
      ? Math.max(minTurns, 0)
      : Math.max(minTurns, 1); // 无独立 input 时，history 最后一轮包含 Slot ⑥ input，绝不能裁光
    if (tailMode && input == null && turns.length > effectiveMinTurns) {
      // No tail material is merged into history on this path. The tokenizer
      // charges a sum of per-message costs, so only a newly leading user
      // message can change (pinned checkpoint + its original content).
      // Evaluate *every* boundary in order; monotonicity isn't assumed.
      const fixed = totalTokens - countCtx(keptHistory);
      const costs = turns.map(countCtx);
      let remaining = costs.reduce((a, b) => a + b, 0);
      let cut = 0;
      while (turns.length - cut > effectiveMinTurns) {
        remaining -= costs[cut];
        droppedHistoryMessages += turns[cut++].length;
        const head = turns[cut][0];
        const boundary = countCtx(rebuildWithLeadingCheckpoints([head])) - countMsg(head);
        if (fixed + remaining + boundary <= budget) break;
      }
      keptHistory = rebuildWithLeadingCheckpoints(turns.slice(cut).flat());
      assembled = buildCurrent();
      totalTokens = measure(assembled);
    } else {
      // Explicit input or an older tail format can merge with the last
      // message. Keep the general serializer as the authority in these modes.
      while (totalTokens > budget && turns.length > effectiveMinTurns) {
        const dropped = turns.shift();
        droppedHistoryMessages += dropped.length;
        keptHistory = rebuildWithLeadingCheckpoints(turns.flat());
        assembled = buildCurrent();
        totalTokens = measure(assembled);
      }
    }
  }

  // Optional Wave 3 memory packer hook — STRICT A4 / P0-5 / P1-7 / P1-8 INVARIANT:
  //   Runs AFTER history trimming locks stable `messages` and `computePrefixFingerprint`.
  //   Consumes ONLY the remaining budget window (`budget - baseTotalTokens`) capped by explicit `memoryBudget`
  //   (when explicitly provided, i.e. not null/undefined). NEVER retroactively trims extra history turns or
  //   alters prefix fingerprint, and verifies final rendered `totalTokens <= budget` (returning
  //   `INFEASIBLE_HARD_BUDGET` if hard constraints cannot fit after full serialization).
  const normalizedPackerMode = (packerMode === false || packerMode === null || packerMode === 'off' || packerMode === 'none')
    ? null
    : (String(packerMode).trim().toLowerCase() || null);
  let vctxArbitration = null;
  let activeBudgetGeneration = null;
  let budgetSettlement = null;

  const hasExplicitSinglePage = (singlePageTokens !== null && singlePageTokens !== undefined && singlePageTokens !== '')
    || (budgetGeneration && budgetGeneration.caps && Number.isFinite(Number(budgetGeneration.caps.singlePageTokens)));
  const hasExplicitPageCap = (pageInTokens !== null && pageInTokens !== undefined && pageInTokens !== '')
    || (pageCap !== null && pageCap !== undefined && pageCap !== '')
    || (budgetGeneration && budgetGeneration.caps && Number.isFinite(Number(budgetGeneration.caps.pageInTokens)));
  const rawPageCap = pageInTokens ?? pageCap ?? budgetGeneration?.caps?.pageInTokens;
  const rawSinglePage = singlePageTokens ?? budgetGeneration?.caps?.singlePageTokens ?? (pageCap !== null && pageCap !== undefined && pageCap !== '' ? pageCap : undefined);
  const resolvedGenId = (generationId != null && String(generationId).trim() !== '')
    ? String(generationId).trim()
    : (budgetGeneration?.generationId ?? null);
  const hasStagedPages = Array.isArray(stagedPageIns) && stagedPageIns.length > 0;
  const hasMemoryCands = Boolean(normalizedPackerMode && Array.isArray(memoryCandidates) && memoryCandidates.length > 0);
  const runUnifiedBudgetAccount = hasMemoryCands || hasStagedPages || Boolean(budgetGeneration) || Boolean(resolvedGenId) || hasExplicitSinglePage || hasExplicitPageCap;

  if (runUnifiedBudgetAccount) {
    const baseTotalTokens = totalTokens;
    const baseMaterialsSnapshot = keptMaterials.slice();
    const availableWindow = Math.max(0, budget - baseTotalTokens);
    const estS123 = countText(s1) + countText(s2) + countText(s3) + normalizedToolsTokens + toolsProtocolOverhead;
    const estInputReserve = input != null ? countText(String(input)) : 0;
    const estS4 = Math.max(0, baseTotalTokens - estS123 - estInputReserve);

    // P1-05: Strict validation of upstream `budgetGeneration` consistency (`sessionId`, `generationId`, snapshot, budget ceiling)
    const genIntegrityViolations = [];
    if (budgetGeneration && typeof budgetGeneration === 'object') {
      const genSid = budgetGeneration.sessionId != null ? String(budgetGeneration.sessionId) : null;
      const reqSid = sessionId != null ? String(sessionId) : null;
      if (genSid && reqSid && reqSid !== 'default' && reqSid !== genSid) {
        genIntegrityViolations.push({
          constraint: 'GENERATION_SESSION_MISMATCH',
          code: 'GENERATION_SESSION_MISMATCH',
          expectedSessionId: genSid,
          actualSessionId: reqSid,
          excessTokens: 0,
        });
      }
      if (generationId != null && String(generationId).trim() !== ''
        && budgetGeneration.generationId
        && String(generationId).trim() !== String(budgetGeneration.generationId)) {
        genIntegrityViolations.push({
          constraint: 'GENERATION_ID_MISMATCH',
          code: 'GENERATION_ID_MISMATCH',
          expectedGenerationId: budgetGeneration.generationId,
          actualGenerationId: String(generationId).trim(),
          excessTokens: 0,
        });
      }
      // Snapshot consistency: if caller supplies an explicit non-empty activePtrs array conflicting with generation snapshot
      if (Array.isArray(activePtrs) && activePtrs.length > 0 && Array.isArray(budgetGeneration.activePtrSnapshot)) {
        const snapSet = new Set(budgetGeneration.activePtrSnapshot.map((p) => String(typeof p === 'object' && p !== null ? p.ptr : p).trim()).filter(Boolean));
        const callerList = activePtrs.map((p) => String(typeof p === 'object' && p !== null ? p.ptr : p).trim()).filter(Boolean);
        const mismatch = callerList.length !== snapSet.size || callerList.some((p) => !snapSet.has(p));
        if (mismatch) {
          genIntegrityViolations.push({
            constraint: 'ACTIVE_PTR_SNAPSHOT_MISMATCH',
            code: 'ACTIVE_PTR_SNAPSHOT_MISMATCH',
            excessTokens: 0,
          });
        }
      }
    }

    const upstreamPageInCap = (budgetGeneration?.caps && Number.isFinite(Number(budgetGeneration.caps.pageInTokens)))
      ? Math.max(0, Math.floor(Number(budgetGeneration.caps.pageInTokens)))
      : null;
    const upstreamSinglePageCap = (budgetGeneration?.caps && Number.isFinite(Number(budgetGeneration.caps.singlePageTokens)))
      ? Math.max(0, Math.floor(Number(budgetGeneration.caps.singlePageTokens)))
      : null;
    const upstreamMemCap = (budgetGeneration?.caps && Number.isFinite(Number(budgetGeneration.caps.memoryTokens)))
      ? Math.max(0, Math.floor(Number(budgetGeneration.caps.memoryTokens)))
      : null;

    const reqPageCapNum = (pageInTokens !== null && pageInTokens !== undefined && pageInTokens !== '' && Number.isFinite(Number(pageInTokens)))
      ? Math.max(0, Math.floor(Number(pageInTokens)))
      : ((pageCap !== null && pageCap !== undefined && pageCap !== '' && Number.isFinite(Number(pageCap)))
        ? Math.max(0, Math.floor(Number(pageCap)))
        : null);
    const boundedPageCap = reqPageCapNum !== null
      ? (upstreamPageInCap !== null ? Math.min(reqPageCapNum, upstreamPageInCap) : reqPageCapNum)
      : upstreamPageInCap;

    const reqSingleCapNum = (singlePageTokens !== null && singlePageTokens !== undefined && singlePageTokens !== '' && Number.isFinite(Number(singlePageTokens)))
      ? Math.max(0, Math.floor(Number(singlePageTokens)))
      : ((pageCap !== null && pageCap !== undefined && pageCap !== '' && Number.isFinite(Number(pageCap)))
        ? Math.max(0, Math.floor(Number(pageCap)))
        : null);
    const boundedSingleCap = reqSingleCapNum !== null
      ? (upstreamSinglePageCap !== null ? Math.min(reqSingleCapNum, upstreamSinglePageCap) : reqSingleCapNum)
      : upstreamSinglePageCap;

    vctxArbitration = arbitrateTurnBudget({
      B_total: budget,
      C_S123: estS123,
      C_S4: estS4,
      C_nav: 0,
      C_S6_reserve: estInputReserve,
      generationId: resolvedGenId,
      ...(boundedPageCap !== null ? { pageCap: boundedPageCap } : {}),
      ...(boundedSingleCap !== null ? { singlePageTokens: boundedSingleCap } : {}),
    });

    const activeSnapshotList = Array.isArray(budgetGeneration?.activePtrSnapshot)
      ? budgetGeneration.activePtrSnapshot
      : (activePtrs instanceof Set
        ? Array.from(activePtrs)
        : (Array.isArray(activePtrs) ? activePtrs : []));
    const pagedOutSnapshotList = Array.isArray(budgetGeneration?.pagedOutPtrSnapshot)
      ? budgetGeneration.pagedOutPtrSnapshot
      : (Array.isArray(pagedOutPtrs) ? pagedOutPtrs : []);

    const effectivePageInCap = !vctxArbitration.ok
      ? 0
      : (boundedPageCap !== null
        ? Math.min(boundedPageCap, budget)
        : vctxArbitration.B_page_in);
    const effectiveSinglePageCap = !vctxArbitration.ok
      ? 0
      : (boundedSingleCap !== null
        ? Math.min(boundedSingleCap, effectivePageInCap)
        : (vctxArbitration.singlePageTokens ?? effectivePageInCap));

    const hasExplicitMemBudget = memoryBudget !== null
      && memoryBudget !== undefined
      && memoryBudget !== ''
      && Number.isFinite(Number(memoryBudget))
      && Number(memoryBudget) >= 0;
    const reqMemCap = hasExplicitMemBudget ? Math.floor(Number(memoryBudget)) : null;
    const effectiveMemCap = reqMemCap !== null
      ? (upstreamMemCap !== null ? Math.min(reqMemCap, upstreamMemCap, budget) : Math.min(reqMemCap, budget))
      : (upstreamMemCap !== null ? Math.min(upstreamMemCap, budget) : budget);

    activeBudgetGeneration = createTurnBudgetGeneration({
      generationId: resolvedGenId ?? vctxArbitration.generationId,
      sessionId: budgetGeneration?.sessionId ?? sessionId,
      budgetTokens: budget,
      tokenizerId: effectiveTokenizerId,
      fixedCosts: {
        s123: estS123,
        history: estS4,
        nav: 0,
        inputReserve: estInputReserve,
        total: Math.max(baseTotalTokens, vctxArbitration.fixedRequiredTotal),
      },
      caps: {
        echoTokens: budgetGeneration?.caps?.echoTokens != null
          ? Math.min(budgetGeneration.caps.echoTokens, budget)
          : budget,
        pageInTokens: effectivePageInCap,
        singlePageTokens: effectiveSinglePageCap,
        memoryTokens: effectiveMemCap,
      },
      activePtrSnapshot: activeSnapshotList,
      pagedOutPtrSnapshot: pagedOutSnapshotList,
      reservations: budgetGeneration?.reservations ?? [],
      stagedPageIns: hasStagedPages ? stagedPageIns : (budgetGeneration?.stagedPageIns ?? []),
    });

    const normalizedStagedPages = (Array.isArray(activeBudgetGeneration.stagedPageIns) ? activeBudgetGeneration.stagedPageIns : [])
      .map((p, idx) => {
        if (!p || typeof p !== 'object') return null;
        const ptr = p.ptr ? String(p.ptr).trim() : null;
        const rawText = String(p.text ?? p.snippet ?? '').trim();
        const renderedText = rawText
          ? (ptr ? `[COLD_PAGE_IN ${ptr}] ${rawText}` : rawText)
          : (ptr ? `[COLD_PAGE_IN ${ptr}]` : '');
        const measured = renderedText ? countText(renderedText) : 0;
        const callerTok = Number.isFinite(Number(p.tokens ?? p.tokenCost ?? p.tokenReservation))
          ? Math.max(0, Math.round(Number(p.tokens ?? p.tokenCost ?? p.tokenReservation)))
          : 0;
        return {
          ...p,
          id: p.id != null ? String(p.id) : `pagein-${idx}`,
          ptr,
          renderedText,
          tokens: Math.max(callerTok, measured),
          priority: Number.isFinite(Number(p.priority)) ? Number(p.priority) : 35,
          required: Boolean(p.required === true || p.isHardConstraint === true),
        };
      })
      .filter(Boolean);

    const mergeRevokedList = (...lists) => {
      const out = [];
      const seenKey = new Set();
      for (const lst of lists) {
        if (!Array.isArray(lst)) continue;
        for (const item of lst) {
          if (!item || typeof item !== 'object') continue;
          const k = `${item.id ?? ''}\u0000${item.ptr ?? ''}`;
          if (seenKey.has(k)) continue;
          seenKey.add(k);
          out.push(item);
        }
      }
      return out;
    };

    const failGenerationIntegrity = () => {
      const fixedVal = Math.max(baseTotalTokens, vctxArbitration.fixedRequiredTotal);
      const costs = Object.freeze({
        fixed: fixedVal,
        echo: 0,
        pageIn: 0,
        memory: 0,
        tail: 0,
        total: fixedVal,
      });
      const revokedAll = normalizedStagedPages.map((p) => ({
        ...p,
        revokedReason: genIntegrityViolations[0]?.code || 'GENERATION_MISMATCH',
      }));
      const certificate = Object.freeze({
        code: BUDGET_ERROR_CODES.INFEASIBLE_HARD_BUDGET,
        generationId: activeBudgetGeneration.generationId,
        sessionId: activeBudgetGeneration.sessionId,
        tokenizerId: effectiveTokenizerId,
        tokenizerSpec,
        budgetTokens: budget,
        caps: { ...activeBudgetGeneration.caps },
        costs,
        excessTokens: Math.max(0, fixedVal - budget),
        violations: genIntegrityViolations,
      });
      return {
        ok: false,
        infeasible: true,
        code: genIntegrityViolations[0]?.code || BUDGET_ERROR_CODES.INFEASIBLE_HARD_BUDGET,
        generationId: activeBudgetGeneration.generationId,
        sessionId: activeBudgetGeneration.sessionId,
        tokenizerId: effectiveTokenizerId,
        tokenizerSpec,
        budgetTokens: budget,
        caps: { ...activeBudgetGeneration.caps },
        costs,
        committedPageIns: [],
        revokedPageIns: revokedAll,
        acceptedMemoryItems: [],
        revokedMemoryItems: [],
        acceptedEchoItems: [],
        revokedEchoItems: [],
        certificate,
      };
    };

    if (genIntegrityViolations.length > 0) {
      budgetSettlement = failGenerationIntegrity();
      keptMaterials = baseMaterialsSnapshot;
      assembled = buildCurrent();
      totalTokens = measure(assembled);
    } else if (!vctxArbitration.ok || vctxArbitration.infeasible === true) {
      // P0-06: Fixed slots (including toolsTokens + protocol overhead) already exceed B_total.
      // NEVER bypass with a smaller baseTotalTokens or commit any cold pages!
      const trueFixed = Math.max(baseTotalTokens, vctxArbitration.fixedRequiredTotal);
      budgetSettlement = settleTurnBudgetGeneration(activeBudgetGeneration, {
        fixedTokens: trueFixed,
        pageInItems: normalizedStagedPages,
        memoryItems: [],
        tailTokens: 0,
        tokenizerId: effectiveTokenizerId,
      });
      keptMaterials = baseMaterialsSnapshot;
      assembled = buildCurrent();
      totalTokens = measure(assembled);
    } else {
      const vctxSuggested = (vctxArbitration && vctxArbitration.ok && vctxArbitration.B_page_in > 0)
        ? vctxArbitration.B_page_in
        : (boundedPageCap !== null || boundedSingleCap !== null ? 0 : availableWindow);
      const requestedMemBudget = hasExplicitMemBudget
        ? Math.min(Math.floor(Number(memoryBudget)), effectiveMemCap)
        : Math.min(6000, availableWindow, vctxSuggested, effectiveMemCap);
      const effectiveMemBudget = Math.min(
        requestedMemBudget,
        availableWindow,
        effectiveMemCap,
        (boundedPageCap !== null || boundedSingleCap !== null) && !hasExplicitMemBudget ? vctxSuggested : availableWindow,
      );

      if (hasMemoryCands) {
        let tailEnvelopeDelta = 0;
        if (tailMode) {
          const probeTail = buildRuntimeTail([
            keptTail ? { id: 'runtime-state', title: '本轮时空与运行态', text: keptTail } : null,
            ...fixedTailSections,
            { id: 'material', title: '本轮背景素材', text: keptMaterials.length > 0 ? `${keptMaterials.map((x) => x.text).join('\n\n')}\n\nPROBE` : 'PROBE' },
            alerts ? { id: 'alerts', text: alerts } : null,
          ]);
          const probeTokens = probeTail ? countMsg({ role: 'user', content: probeTail.text }) : 0;
          const curTailTokens = builtTail ? countMsg({ role: 'user', content: builtTail.text }) : 0;
          tailEnvelopeDelta = Math.max(0, probeTokens - curTailTokens - countText('PROBE'));
        }
        const effEnvelope = Math.max(
          Number.isFinite(Number(memoryEnvelopeTokens)) && Number(memoryEnvelopeTokens) >= 0 ? Math.round(Number(memoryEnvelopeTokens)) : 16,
          tailEnvelopeDelta,
        );

        memoryPackerResult = packMemoryCandidatesForContext(memoryCandidates, memoryCouplings, {
          packerMode: normalizedPackerMode,
          budget: effectiveMemBudget,
          envelopeTokens: effEnvelope,
          tokenizerId: effectiveTokenizerId,
          ...(memoryAtomicGroups ? { atomicGroups: memoryAtomicGroups } : {}),
          ...(memoryPairCouplings ? { pairCouplings: memoryPairCouplings } : {}),
        });
      }

      const packedMaterialItems = (memoryPackerResult && memoryPackerResult.ok && Array.isArray(memoryPackerResult.materialItems))
        ? memoryPackerResult.materialItems.map((item, idx) => ({
            id: item.id || `mem-packed-${idx}`,
            priority: Number.isFinite(Number(item.priority)) ? Number(item.priority) : 50,
            pinnedHardConstraint: Boolean(item.pinnedHardConstraint === true),
            required: Boolean(item.pinnedHardConstraint === true),
            order: baseMaterialsSnapshot.length + idx,
            text: String(item.text || '').trim(),
            tokens: countText(String(item.text || '').trim()),
          })).filter((x) => x.text)
        : [];

      const renderWithSelection = (memItems, pageItems) => {
        const pageMaterials = pageItems
          .filter((p) => p.renderedText)
          .map((p, idx) => ({
            id: `pagein:${p.ptr || p.id || idx}`,
            priority: p.priority,
            pinnedHardConstraint: Boolean(p.required),
            order: baseMaterialsSnapshot.length + memItems.length + idx,
            text: p.renderedText,
          }));
        keptMaterials = [...baseMaterialsSnapshot, ...memItems, ...pageMaterials];
        assembled = buildCurrent();
        totalTokens = measure(assembled);
        return totalTokens;
      };

      const preSettlement = settleTurnBudgetGeneration(activeBudgetGeneration, {
        fixedTokens: baseTotalTokens,
        pageInItems: normalizedStagedPages,
        memoryItems: packedMaterialItems,
        tailTokens: 0,
        tokenizerId: effectiveTokenizerId,
      });

      // P1-04: Transaction-scoped accumulated revocations shared across pre-settlement, serialization trim, and final settlement
      const txnRevokedPages = Array.isArray(preSettlement.revokedPageIns) ? preSettlement.revokedPageIns.slice() : [];
      const txnRevokedMem = Array.isArray(preSettlement.revokedMemoryItems) ? preSettlement.revokedMemoryItems.slice() : [];
      const txnRevokedEcho = Array.isArray(preSettlement.revokedEchoItems) ? preSettlement.revokedEchoItems.slice() : [];

      if (memoryPackerResult && !memoryPackerResult.ok && memoryPackerResult.code === INFEASIBLE_HARD_BUDGET) {
        // P1-03: Report TRUE minimum required tokens (NEVER fabricate `budget - baseTotalTokens + 1`)
        // so MEMORY_CAP vs TOTAL_BUDGET violations are reported independently and accurately!
        const trueRequiredHardTokens = Math.max(
          1,
          Math.round(Number(memoryPackerResult.minRequiredTokens ?? memoryPackerResult.usedTokens ?? 1)),
        );
        const memHardSettlement = settleTurnBudgetGeneration(
          createTurnBudgetGeneration({
            ...activeBudgetGeneration,
            caps: {
              ...activeBudgetGeneration.caps,
              memoryTokens: Math.min(activeBudgetGeneration.caps.memoryTokens, effectiveMemBudget),
            },
          }),
          {
            fixedTokens: baseTotalTokens,
            pageInItems: normalizedStagedPages,
            memoryItems: [{ id: 'dsb-hard-constraints', tokens: trueRequiredHardTokens, required: true }],
            tailTokens: 0,
            tokenizerId: effectiveTokenizerId,
          },
        );
        budgetSettlement = {
          ...memHardSettlement,
          revokedPageIns: mergeRevokedList(txnRevokedPages, memHardSettlement.revokedPageIns),
          revokedMemoryItems: mergeRevokedList(txnRevokedMem, memHardSettlement.revokedMemoryItems),
          revokedEchoItems: mergeRevokedList(txnRevokedEcho, memHardSettlement.revokedEchoItems),
        };
        keptMaterials = baseMaterialsSnapshot;
        assembled = buildCurrent();
        totalTokens = measure(assembled);
      } else if (!preSettlement.ok) {
        budgetSettlement = preSettlement;
        keptMaterials = baseMaterialsSnapshot;
        assembled = buildCurrent();
        totalTokens = measure(assembled);
        if (memoryPackerResult) {
          memoryPackerResult = {
            ...memoryPackerResult,
            ok: false,
            code: INFEASIBLE_HARD_BUDGET,
            infeasible: true,
            materialItems: [],
            certificate: preSettlement.certificate,
            metrics: {
              ...memoryPackerResult.metrics,
              budgetCompliant: false,
              infeasibleHardBudget: true,
            },
          };
        }
      } else {
        let workingMem = packedMaterialItems.filter((m) => preSettlement.acceptedMemoryItems.some((a) => a.id === m.id));
        let workingPages = preSettlement.committedPageIns.slice();
        renderWithSelection(workingMem, workingPages);

        while (totalTokens > budget && (workingPages.some((p) => !p.required) || workingMem.some((m) => !m.pinnedHardConstraint))) {
          if (workingPages.some((p) => !p.required)) {
            let dropIdx = -1;
            for (let i = 0; i < workingPages.length; i += 1) {
              if (workingPages[i].required) continue;
              if (dropIdx < 0 || workingPages[i].priority >= workingPages[dropIdx].priority) dropIdx = i;
            }
            if (dropIdx >= 0) {
              const [removed] = workingPages.splice(dropIdx, 1);
              droppedMaterials.push(`pagein:${removed.ptr || removed.id}`);
              txnRevokedPages.push({ ...removed, revokedReason: 'TOTAL_BUDGET_EXCEEDED', budgetTokens: budget });
              renderWithSelection(workingMem, workingPages);
              continue;
            }
          }
          let dropIdx = -1;
          for (let i = 0; i < workingMem.length; i += 1) {
            if (workingMem[i].pinnedHardConstraint) continue;
            if (dropIdx < 0 || workingMem[i].priority >= workingMem[dropIdx].priority) dropIdx = i;
          }
          if (dropIdx < 0) break;
          const [removed] = workingMem.splice(dropIdx, 1);
          droppedMaterials.push(removed.id);
          txnRevokedMem.push({ ...removed, revokedReason: 'TOTAL_BUDGET_EXCEEDED', budgetTokens: budget });
          renderWithSelection(workingMem, workingPages);
        }

        const serializedExtraTokens = Math.max(0, totalTokens - baseTotalTokens);
        const sumPageTok = workingPages.reduce((acc, p) => acc + p.tokens, 0);
        const sumMemTok = workingMem.reduce((acc, m) => acc + m.tokens, 0);
        const envelopeTailDelta = Math.max(0, serializedExtraTokens - sumPageTok - sumMemTok);

        let finalSettle = settleTurnBudgetGeneration(activeBudgetGeneration, {
          fixedTokens: baseTotalTokens,
          pageInItems: workingPages,
          memoryItems: workingMem,
          tailTokens: envelopeTailDelta,
          tokenizerId: effectiveTokenizerId,
        });

        if (!finalSettle.ok || totalTokens > budget) {
          const overflowTokens = totalTokens;
          keptMaterials = baseMaterialsSnapshot;
          assembled = buildCurrent();
          totalTokens = measure(assembled);
          if (finalSettle.ok) {
            finalSettle = settleTurnBudgetGeneration(activeBudgetGeneration, {
              fixedTokens: baseTotalTokens,
              pageInItems: workingPages.map((p) => ({ ...p, required: true })),
              memoryItems: workingMem.map((m) => ({ ...m, required: true })),
              tailTokens: Math.max(envelopeTailDelta, overflowTokens - baseTotalTokens - sumPageTok - sumMemTok),
              tokenizerId: effectiveTokenizerId,
            });
          }
          budgetSettlement = {
            ...finalSettle,
            revokedPageIns: mergeRevokedList(txnRevokedPages, finalSettle.revokedPageIns),
            revokedMemoryItems: mergeRevokedList(txnRevokedMem, finalSettle.revokedMemoryItems),
            revokedEchoItems: mergeRevokedList(txnRevokedEcho, finalSettle.revokedEchoItems),
          };
          if (memoryPackerResult) {
            memoryPackerResult = {
              ...memoryPackerResult,
              ok: false,
              code: INFEASIBLE_HARD_BUDGET,
              infeasible: true,
              usedTokens: overflowTokens - baseTotalTokens,
              totalTokens: overflowTokens,
              budgetTokens: budget,
              materialItems: [],
              certificate: budgetSettlement.certificate,
              metrics: {
                ...memoryPackerResult.metrics,
                budgetCompliant: false,
                infeasibleHardBudget: true,
              },
            };
          }
        } else {
          budgetSettlement = {
            ...finalSettle,
            revokedPageIns: mergeRevokedList(txnRevokedPages, finalSettle.revokedPageIns),
            revokedMemoryItems: mergeRevokedList(txnRevokedMem, finalSettle.revokedMemoryItems),
            revokedEchoItems: mergeRevokedList(txnRevokedEcho, finalSettle.revokedEchoItems),
          };
          if (memoryPackerResult) {
            const actualMemoryDelta = Math.max(0, totalTokens - baseTotalTokens - sumPageTok);
            memoryPackerResult = {
              ...memoryPackerResult,
              usedTokens: Math.max(memoryPackerResult.usedTokens, actualMemoryDelta),
              effectiveBudget: effectiveMemBudget,
            };
          }
          // P1-04: Only commit activePtrs when caller is NOT deferring commit until post-compaction finalization
          if (!deferCommit && budgetSettlement.committedPageIns.length > 0) {
            if (activePtrs instanceof Set) {
              for (const p of budgetSettlement.committedPageIns) {
                if (p.ptr) activePtrs.add(p.ptr);
              }
            } else if (activePtrs && typeof activePtrs.commitActivePtrs === 'function') {
              activePtrs.commitActivePtrs(activeBudgetGeneration.sessionId, budgetSettlement);
            }
            if (typeof onCommitActivePtrs === 'function') {
              onCommitActivePtrs(budgetSettlement.committedPageIns, budgetSettlement);
            }
          }
        }
      }
    }
  }

  // 计算六槽位精确分布（无显式 input 时，从锚点/末条 user 分离出 Slot ⑥ input token，便于观测）
  const rawHistoryTokens = keptHistory.reduce((acc, m) => acc + countMsg(m), 0);
  let inputTokens = input != null ? countText(String(input)) : 0;
  let historyTokens = rawHistoryTokens;
  if (input == null && keptHistory.length > 0) {
    const effAnchor = (Number.isInteger(anchorUserIndex) && anchorUserIndex >= 0)
      ? anchorUserIndex - droppedHistoryMessages
      : -1;
    let userIdx = (effAnchor >= 0 && effAnchor < keptHistory.length && keptHistory[effAnchor]?.role === 'user')
      ? effAnchor
      : -1;
    if (userIdx < 0) {
      for (let i = keptHistory.length - 1; i >= 0; i--) {
        if (keptHistory[i] && keptHistory[i].role === 'user') { userIdx = i; break; }
      }
    }
    if (userIdx >= 0) {
      inputTokens = countMsg(keptHistory[userIdx]);
      historyTokens = Math.max(0, rawHistoryTokens - inputTokens);
    }
  }

  // 包尾模式下 Slot ⑤ 的观测口径 = 整个包尾（素材 + 时空运行态 + 记忆召回 + 提醒）
  const materialTokens = tailMode
    ? (builtTail ? countText(builtTail.text) : 0)
    : keptMaterials.reduce((acc, x) => acc + countText(x.text), 0)
      + (keptTail ? countText(keptTail) : 0);

  const sixSlotBreakdown = {
    persona: countText(s1),
    manual: countText(s2),
    index: countText(s3),
    history: historyTokens,
    material: materialTokens,
    input: inputTokens,
  };

  const slotTokens = {
    ...sixSlotBreakdown,
    total: totalTokens,
  };

  const dsbDecisionSummary = memoryPackerResult ? buildDsbDecisionSummary(memoryPackerResult) : null;
  const sysPrefixHash = sha1Short(stableSystemContent);
  const exactComponents = {
    systemMsgTokens: countMsg(systemMsg),
    historyMsgTokens: countCtx(assembled.slice(1)),
    runtimeTailMsgTokens: builtTail ? countMsg({ role: 'user', content: builtTail.text }) : 0,
    toolsTokens: normalizedToolsTokens,
    toolsProtocolOverheadTokens: toolsProtocolOverhead,
  };
  const sixSlots = buildSixSlotsTelemetry({
    sixSlotBreakdown,
    toolsTokens: normalizedToolsTokens,
    memoryTokens: memoryPackerResult && memoryPackerResult.ok ? Number(memoryPackerResult.usedTokens) || 0 : 0,
    budgetTokens: budget,
    totalTokens,
    systemPrefixHash: sysPrefixHash,
    vctxArbitration,
    exactComponents,
    sampled: true,
  });

  return {
    messages: assembled,
    slotOrder: SIX_SLOT_ORDER,
    slotTokens,
    sixSlotBreakdown,
    sixSlots,
    totalTokens,
    budgetTokens: budget,
    tokenizerId: effectiveTokenizerId,
    tokenizerSpec,
    watermarkRatio: budget > 0 ? totalTokens / budget : 0,
    stableSystemPrefix: stableSystemContent,
    systemPrefixHash: sysPrefixHash,
    droppedMaterials,
    droppedHistoryMessages,
    runtimeTail: builtTail,
    ...(activeBudgetGeneration ? { budgetGeneration: activeBudgetGeneration } : {}),
    ...(budgetSettlement ? { budgetSettlement } : {}),
    ...(dsbDecisionSummary ? { dsbDecisionSummary } : {}),
    ...(memoryPackerResult ? { memoryPacker: memoryPackerResult } : {}),
  };
}

/**
 * 一站式内嵌 Harness 上下文准备入口（供 AgentLoop 每步调用）：
 *   1. 读取最近窗口并从最新检查点 summary 起步；
 *   2. 默认启用 Sticky Append-Only Epoch（prefixCacheMode='sticky-epoch'）：
 *      绝不滑动改写历史帧，仅对单帧超巨型 TOOL_RESULT（>32000 字）做确定性门牌截断，
 *      只有达到 72% 水位触发整段检查点压缩时才切换新 epoch 一次性重建紧凑前缀；
 *      （显式传 prefixCacheMode='sliding-fold' 时可回退旧滑动窗口折卷策略）
 *   3. 按板栗「星枢」六槽位顺序拼装最终 messages，保前缀缓存且不产生连续两条 user。
 *   4. 默认包尾模式（runtimeTail=true）：messages 只是正文；素材 / 时空运行态 / 提醒 / tailSections
 *      交给包尾构建器，随 runtimeTail 返回，由 LlmClient 在报文最后接上（callOpts.runtimeTail）。
 */
export function prepareHarnessContext({
  store,
  sessionId,
  persona = '',
  manual = '',
  index = '',
  material = '',
  materialItems = [],
  ephemeralTail = '',
  anchorUserSeq = null,
  latestImages = null,
  attachmentResolver = null,
  attachmentsDir = null,
  maxActiveImages = DEFAULT_MAX_ACTIVE_IMAGES,
  ephemeralSystemAlerts = '',
  tailSections = [],
  runtimeTail = true,
  prefixCacheMode = DEFAULT_CONTEXT_MANAGER_OPTS.prefixCacheMode,
  foldingMode = undefined,
  greenRatio = DEFAULT_CONTEXT_MANAGER_OPTS.greenRatio,
  yellowRatio = DEFAULT_CONTEXT_MANAGER_OPTS.yellowRatio,
  prevBand = 'GREEN',
  usageRatio = undefined,
  stepMaskEnabled = DEFAULT_CONTEXT_MANAGER_OPTS.stepMaskEnabled,
  stepMaskKeepSteps = DEFAULT_CONTEXT_MANAGER_OPTS.stepMaskKeepSteps,
  stepMaskMinChars = DEFAULT_CONTEXT_MANAGER_OPTS.stepMaskMinChars,
  stepMaskPressureChars = DEFAULT_CONTEXT_MANAGER_OPTS.stepMaskPressureChars,
  turnFoldPressureChars = DEFAULT_CONTEXT_MANAGER_OPTS.turnFoldPressureChars,
  stepMaskBatchStride = DEFAULT_CONTEXT_MANAGER_OPTS.stepMaskBatchStride,
  stepMaskBatchStrideOverride = undefined,
  stepMaskMinCharsOverride = undefined,
  pinRegistry = null,
  foldingFeedbackState = null,
  committedMaskedKeys = null,
  stickyImagesUntilEpoch = DEFAULT_CONTEXT_MANAGER_OPTS.stickyImagesUntilEpoch,
  maxStickyImages = DEFAULT_CONTEXT_MANAGER_OPTS.maxStickyImages,
  stickyMaxToolChars = DEFAULT_CONTEXT_MANAGER_OPTS.stickyMaxToolChars,
  stickyHeadChars = DEFAULT_CONTEXT_MANAGER_OPTS.stickyHeadChars,
  stickyTailChars = DEFAULT_CONTEXT_MANAGER_OPTS.stickyTailChars,
  maxFrames = 160,
  maxTokens = DEFAULT_CONTEXT_MANAGER_OPTS.maxTokens,
  keepTailFrames = DEFAULT_CONTEXT_MANAGER_OPTS.keepTailFrames,
  keepRawTail = DEFAULT_CONTEXT_MANAGER_OPTS.keepRawTail,
  foldToolChars = DEFAULT_CONTEXT_MANAGER_OPTS.foldToolChars,
  compactWatermarkRatio = DEFAULT_CONTEXT_MANAGER_OPTS.compactWatermarkRatio,
  compactRatio = DEFAULT_CONTEXT_MANAGER_OPTS.compactRatio,
  autoCompact = true,
  readonly = false,
  tools = null,
  toolLoadMode = undefined,
  preserveToolOrder = false,
  currentTurnId = null,
  isLifecycleActive = null,
  getActiveRawOutput = null,
  getActiveRawArgs = null,
  turnThinkingMap = null,
  checkpointOpts = {},
  packerMode = DEFAULT_CONTEXT_MANAGER_OPTS.packerMode,
  memoryCandidates = null,
  memoryCouplings = [],
  memoryAtomicGroups = null,
  memoryPairCouplings = null,
  memoryBudget = null,
  memoryEnvelopeTokens = 16,
  toolsTokens = 0,
  generationId = null,
  budgetGeneration = null,
  pageCap = null,
  pageInTokens = null,
  singlePageTokens = null,
  stagedPageIns = [],
  activePtrs = null,
  pagedOutPtrs = [],
  onCommitActivePtrs = null,
  deferCommit = false,
  tokenizerId = 'estimate-tokens-v1',
} = {}) {
  const sid = String(sessionId || '');
  // maxFrames is a storage page hint. It must never truncate the active history
  // before checkpoint selection, otherwise the prefix slides on every turn.
  const fetchLimit = Number.MAX_SAFE_INTEGER;
  const effectiveTokenizerId = String(budgetGeneration?.tokenizerId || tokenizerId || 'estimate-tokens-v1');
  const rawMaxTok = Math.max(2000, Number(maxTokens) || DEFAULT_CONTEXT_MANAGER_OPTS.maxTokens);
  const budget = (budgetGeneration && Number.isFinite(Number(budgetGeneration.budgetTokens)) && Number(budgetGeneration.budgetTokens) > 0)
    ? Math.min(rawMaxTok, Math.floor(Number(budgetGeneration.budgetTokens)))
    : rawMaxTok;
  const watermark = clamp(
    Number(compactWatermarkRatio) || DEFAULT_CONTEXT_MANAGER_OPTS.compactWatermarkRatio,
    0.4,
    0.98
  );
  const effectiveCacheMode = prefixCacheMode === 'sliding-fold'
    ? 'sliding-fold'
    : (prefixCacheMode === 'sticky-epoch'
      ? 'sticky-epoch'
      : (prefixCacheMode === 'turn-fold' ? 'turn-fold' : 'cache-aware-turn-fold'));
  const effectiveFoldingMode = foldingMode !== undefined
    ? foldingMode
    : (effectiveCacheMode === 'cache-aware-turn-fold' ? DEFAULT_CONTEXT_MANAGER_OPTS.foldingMode : 'fixed');
  // ★ 自动推导暂存附件目录：<dataDir>/attachments（store.root 为 <dataDir>/sessions），保证 loop.mjs 零改动即可端到端水合
  const effectiveAttachmentsDir = (typeof attachmentsDir === 'string' && attachmentsDir.trim())
    ? attachmentsDir.trim()
    : (store && typeof store.root === 'string' && store.root.trim()
      ? path.join(path.dirname(store.root), 'attachments')
      : null);

  const loadAndProject = (forceBatchFold = false) => {
    const paged = readActiveFramesPaged(store, sid);
    let raw = paged ? paged.frames : [];
    if (paged === null && store && typeof store.load === 'function' && (typeof store.exists !== 'function' || store.exists(sid))) {
      const full = store.load(sid);
      if (full && Array.isArray(full.frames)) raw = full.frames;
    }
    if (paged === null && !raw.length && store && typeof store.recent === 'function' && (typeof store.exists !== 'function' || store.exists(sid))) {
      raw = store.recent(sid, fetchLimit);
    }
    let win = selectActiveWindowFrames(raw);
    // A checkpoint whose original is gone must not reconstruct it on a read.
    if (verifyQuotes(win.checkpoint,raw,sid,store.canReadOrigin?.bind(store)) ||
        (win.checkpoint?.compactionFidelity?.origins &&
        !verifyOrigins(win.checkpoint.compactionFidelity.origins, raw, sid, stripRuntimeInjectForFidelity, store.canReadOrigin?.bind(store)).ok)) {
      win.frames=win.frames.filter(f=>f!==win.checkpoint);
      win.checkpoint=null;
    }
    // Fault-isolated Open-Questions re-verification: revoking or mutating a single
    // open question's origin quarantines only that entry and NEVER discards a valid checkpoint.
    const openQuestionsState = win.checkpoint?.compactionFidelity?.openQuestions
      ? verifyOpenQuestionsHandoff(
          win.checkpoint.compactionFidelity.openQuestions,
          raw,
          sid,
          stripRuntimeInjectForFidelity,
          store?.canReadOrigin?.bind(store)
        )
      : null;
    win=projectBoundEvidence(win,inspectBoundEvidence(raw,sid,store.canReadOrigin?.bind(store)));
    if (paged) win.skippedBeforeCheckpoint = paged.skippedBeforeCheckpoint;
    const projected = effectiveCacheMode === 'sliding-fold'
      ? foldOldToolResultFrames(win.frames, {
          sessionId: sid,
          keepRawTail,
          foldToolChars,
        })
      : (effectiveCacheMode === 'sticky-epoch'
          ? projectStickyToolResultFrames(win.frames, {
              sessionId: sid,
              stickyMaxToolChars,
              stickyHeadChars,
              stickyTailChars,
            })
          : projectTurnFoldFrames(win.frames, {
              sessionId: sid,
              currentTurnId,
              isLifecycleActive,
              getActiveRawOutput,
              getActiveRawArgs,
              prefixCacheMode: effectiveCacheMode,
              foldingMode: effectiveFoldingMode,
              greenRatio,
              yellowRatio,
              prevBand,
              usageRatio,
              budgetTokens: budget,
              basePrefixTokens: estimateTokens(String(persona || '') + String(manual || '') + String(index || '')),
              stepMaskEnabled,
              stepMaskKeepSteps,
              stepMaskMinChars,
              stepMaskPressureChars,
              turnFoldPressureChars,
              stepMaskBatchStride,
              stepMaskBatchStrideOverride,
              stepMaskMinCharsOverride,
              pinRegistry,
              foldingFeedbackState,
              committedMaskedKeys,
              forceBatchFold,
              stickyMaxToolChars,
              stickyHeadChars,
              stickyTailChars,
            }));
    const dialogMeta = framesToDialogWithMeta(projected.frames, {
      latestImages,
      anchorUserSeq,
      turnThinkingMap: turnThinkingMap && turnThinkingMap.size > 0 ? turnThinkingMap : null,
      attachmentResolver,
      attachmentsDir: effectiveAttachmentsDir,
      maxActiveImages,
      stickyImagesUntilEpoch,
      maxStickyImages,
      repairToolProtocol: true,
    });
    const effectivePreserveToolOrder = Boolean(preserveToolOrder || String(toolLoadMode || '').trim().toLowerCase() === 'tiered');
    const fpReadyTools = effectivePreserveToolOrder ? canonicalizeToolsPreserveOrder(tools) : canonicalizeTools(tools);
    const computedToolsTokens = Array.isArray(tools) && tools.length > 0
      ? estimateTokensForTokenizer(JSON.stringify(fpReadyTools), effectiveTokenizerId)
      : 0;
    const callerToolsTokens = Number.isFinite(Number(toolsTokens)) && Number(toolsTokens) > 0
      ? Math.round(Number(toolsTokens))
      : 0;
    const toolsEstimatedTokens = Math.max(computedToolsTokens, callerToolsTokens);
    const toolsEstimation = {
      stage: 'prepareHarnessContext',
      tokenizerId: effectiveTokenizerId,
      computedToolsTokens,
      callerToolsTokens,
      toolsEstimatedTokens,
      protocolOverheadTokens: toolsEstimatedTokens > 0 ? 8 : 0,
    };
    const assembled = assembleSixSlotMessages({
      persona,
      manual,
      index,
      historyMessages: dialogMeta.messages,
      material,
      materialItems,
      ephemeralTail,
      anchorUserIndex: dialogMeta.anchorUserIndex,
      ephemeralSystemAlerts,
      tailSections,
      runtimeTail: runtimeTail !== false,
      maxTokens: budget,
      minHistoryTurns: 1,
      packerMode,
      memoryCandidates,
      memoryCouplings,
      memoryAtomicGroups,
      memoryPairCouplings,
      memoryBudget,
      memoryEnvelopeTokens,
      toolsTokens: toolsEstimatedTokens,
      sessionId: sid || 'default',
      generationId,
      budgetGeneration,
      pageCap,
      pageInTokens,
      singlePageTokens,
      stagedPageIns,
      activePtrs,
      pagedOutPtrs,
      onCommitActivePtrs,
      // P1-04: Always defer activePtrs commit until auto-compaction & second pass have finalized
      deferCommit: true,
      tokenizerId: effectiveTokenizerId,
    });
    return { raw, win, openQuestionsState, folded: projected, dialogMeta, assembled, toolsEstimation };
  };

  let pass = loadAndProject(false);
  let compacted = null;

  // 水位线超限自动触发整段检查点压缩（切换新 epoch，不破坏原帧，只追加 summary + event）
  // 护栏：仅当历史帧体量足够大（>= max(4000, 15% 预算)）才触发，绝不因固定系统提示词占高比例而空压历史
  const activeCount = pass.win.frames.length;
  const tailKeep = Math.max(2, Math.floor(Number(keepTailFrames) || DEFAULT_CONTEXT_MANAGER_OPTS.keepTailFrames));
  const historyTokens = Number(pass.assembled?.slotTokens?.history || 0) + Number(pass.assembled?.slotTokens?.input || 0);
  const minHistoryForAutoCompact = Math.min(Math.floor(budget * 0.45), Math.max(4000, Math.floor(budget * 0.15)));
  if (
    autoCompact
    && !readonly
    && store
    && sid
    && pass.assembled.watermarkRatio >= watermark
    && historyTokens >= minHistoryForAutoCompact
    && activeCount > tailKeep
  ) {
    const cRes = compactNativeSession({
      store,
      sessionId: sid,
      reason: 'watermark',
      keepTailFrames: tailKeep,
      ratio: compactRatio,
      maxFrames: Math.max(fetchLimit, 400),
      budgetTokens: budget,
      checkpointOpts,
    });
    if (cRes && cRes.ok && cRes.compacted) {
      compacted = cRes;
      // 轮内触发检查点压缩：同步清空本轮临时思考缓存（Design §6.4 兜底红线 2）
      if (turnThinkingMap && typeof turnThinkingMap.clear === 'function') {
        turnThinkingMap.clear();
      }
      pass = loadAndProject(true);
    }
  }

  // P1-04: Single commit after auto-compaction / second assembly pass has completely finished
  const finalSettlement = pass.assembled?.budgetSettlement || null;
  const finalGen = pass.assembled?.budgetGeneration || null;
  if (!deferCommit && finalSettlement && finalSettlement.ok === true && Array.isArray(finalSettlement.committedPageIns) && finalSettlement.committedPageIns.length > 0) {
    if (activePtrs instanceof Set) {
      for (const p of finalSettlement.committedPageIns) {
        if (p.ptr) activePtrs.add(p.ptr);
      }
    } else if (activePtrs && typeof activePtrs.commitActivePtrs === 'function') {
      activePtrs.commitActivePtrs(finalGen?.sessionId || sid || 'default', finalSettlement);
    }
    if (typeof onCommitActivePtrs === 'function') {
      onCommitActivePtrs(finalSettlement.committedPageIns, finalSettlement);
    }
  }

  const effectivePreserveToolOrder = Boolean(preserveToolOrder || String(toolLoadMode || '').trim().toLowerCase() === 'tiered');
  const prefixFingerprint = Array.isArray(tools)
    ? computePrefixFingerprint(pass.assembled.messages, tools, { preserveToolOrder: effectivePreserveToolOrder })
    : null;
  const enrichedSixSlots = pass.assembled.sixSlots
    ? {
      ...pass.assembled.sixSlots,
      reconciliation: {
        ...(pass.assembled.sixSlots.reconciliation || {}),
        ...(pass.toolsEstimation ? {
          toolsEstimation: pass.toolsEstimation,
          estimatorSources: {
            ...((pass.assembled.sixSlots.reconciliation && pass.assembled.sixSlots.reconciliation.estimatorSources) || {}),
            tools: 'prepareHarnessContext.canonicalizeTools',
          },
        } : {}),
      },
      prefixCacheBoundary: {
        ...pass.assembled.sixSlots.prefixCacheBoundary,
        prefixCacheMode: effectiveCacheMode,
        ...(prefixFingerprint ? {
          prefixHash: prefixFingerprint.fullHash.slice(0, 16),
          toolsHash: prefixFingerprint.toolsHash.slice(0, 16),
        } : {}),
      },
    }
    : null;

  const stepMaskedObj = {
    count: pass.folded.stepMaskedCount || 0,
    savedChars: pass.folded.stepMaskedSavedChars || 0,
    savedTokens: pass.folded.stepMaskedSavedTokens || 0,
    batchStride: pass.folded.stepMaskBatchStride ?? stepMaskBatchStride,
    items: Array.isArray(pass.folded.stepMaskedItems) ? pass.folded.stepMaskedItems : [],
  };
  const foldedToolsObj = {
    count: pass.folded.foldedCount,
    virtualFoldedCount: pass.folded.virtualFoldedCount || 0,
    savedChars: pass.folded.savedChars,
    savedTokens: pass.folded.savedTokens,
    ptrs: pass.folded.foldedPtrs,
    items: Array.isArray(pass.folded.foldedItems) ? pass.folded.foldedItems : [],
    activeLifecycleLocks: pass.folded.activeLifecycleLocks || 0,
    supersededCount: pass.folded.supersededCount || 0,
    stepMaskedCount: stepMaskedObj.count,
    turnFoldDeferred: Boolean(pass.folded.turnFoldDeferred),
    pastTurnToolChars: Number(pass.folded.pastTurnToolChars) || 0,
    turnFoldPressureChars: Number(pass.folded.turnFoldPressureChars ?? turnFoldPressureChars) || 0,
  };
  const workingSet = {
    ...computeWorkingSetBreakdown({
      slotTokens: pass.assembled.slotTokens,
      totalTokens: pass.assembled.totalTokens,
      budgetTokens: budget,
      foldedTools: foldedToolsObj,
      stepMasked: stepMaskedObj,
    }),
    ccpVersion: 'ccp/1.0',
  };

  return {
    messages: pass.assembled.messages,
    frames: pass.folded.frames,
    checkpoint: pass.win.checkpoint,
    epochCheckpointSeq: pass.win.checkpoint ? pass.win.checkpoint.seq : null,
    skippedBeforeCheckpoint: pass.win.skippedBeforeCheckpoint,
    ...(pass.openQuestionsState ? { openQuestionsState: pass.openQuestionsState } : {}),
    prefixCacheMode: effectiveCacheMode,
    anchorUserIndex: pass.dialogMeta.anchorUserIndex,
    hydratedImageCount: pass.dialogMeta.hydratedImageCount,
    degradedAttachments: pass.dialogMeta.degradedAttachments,
    danglingClosureNotesCount: pass.dialogMeta.danglingClosureNotesCount,
    foldedTools: foldedToolsObj,
    stepMasked: stepMaskedObj,
    foldingState: pass.folded.foldingState || null,
    workingSet,
    compacted,
    keptTokens: pass.assembled.slotTokens.history + pass.assembled.slotTokens.input,
    totalTokens: pass.assembled.totalTokens,
    budgetTokens: budget,
    watermarkRatio: pass.assembled.watermarkRatio,
    slotOrder: SIX_SLOT_ORDER,
    slotTokens: pass.assembled.slotTokens,
    sixSlotBreakdown: pass.assembled.sixSlotBreakdown,
    sixSlots: enrichedSixSlots || pass.assembled.sixSlots,
    systemPrefixHash: pass.assembled.systemPrefixHash,
    ...(prefixFingerprint ? { prefixFingerprint } : {}),
    droppedMaterials: pass.assembled.droppedMaterials,
    droppedHistoryMessages: pass.assembled.droppedHistoryMessages,
    // 包尾（buildRuntimeTail 的产物；全空时为 null = 不发信封）。指纹只覆盖正文，包尾永远不进前缀统计。
    runtimeTail: pass.assembled.runtimeTail || null,
    ...(pass.assembled.budgetGeneration ? { budgetGeneration: pass.assembled.budgetGeneration } : {}),
    ...(pass.assembled.budgetSettlement ? { budgetSettlement: pass.assembled.budgetSettlement } : {}),
    ...(pass.assembled.dsbDecisionSummary ? { dsbDecisionSummary: pass.assembled.dsbDecisionSummary } : {}),
    ...(pass.assembled.memoryPacker ? { memoryPacker: pass.assembled.memoryPacker } : {}),
  };
}
