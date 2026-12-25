// src/memory/huanqi/context-compiler.mjs —— 逻辑 5 段式上下文编译协议（CCP v1.0）
// ============================================================================
// 核心架构（RFC v3.3 §6.2）：
//   1. 逻辑 / 预算 / Manifest 严格拆解为 5 段：
//        · s0_staticCore     ：静态核心（persona + manual + index + 规范排序 tools）
//        · s1_focusState     ：动态聚焦态（FocusState，硬封顶 400 tokens，永不裁 pinned）
//        · s2_compiledMemory ：统一编译记忆块（ECHO / HMM / 冻结插件段 / 问答 / 素材）
//        · s3_hotDialog      ：热对话历史（append-only，检查点已 user 化，0 中间 system）
//        · s4_currentInput   ：当前轮输入（锚点 user 原话与多模态附件）
//   2. 物理发送顺序严格按变化频率升序，最大化 KV Prefix Cache 命中率：
//        [S0 唯一 system + 排序 tools] → [S3 热对话历史] → [S4 当前轮输入]
//        → [<runtime_tail>: S1 FocusState + S2 统一编译记忆块 (+ 瞬态提醒)]
//   3. 100% 保护既有 assembleSixSlotMessages 契约与 workingSet.version === 'huanqi-vm/3.0'（新增 ccpVersion: 'ccp/1.0'）。

import crypto from 'node:crypto';
import { estimateTokens } from '../../agent/context-budget.mjs';
import {
  prepareHarnessContext,
  canonicalizeTools,
  computePrefixFingerprint,
} from '../../agent/context-manager.mjs';
import { renderFocusState, loadFocusState } from './focus-state.mjs';
import {
  MANIFEST_MAX_INJECTED_MEMORIES,
  MANIFEST_MAX_FOLDED_STEPS,
} from './compile-manifest.mjs';
import {
  transitionCompactionEpoch,
  verifyCompactionTransition,
} from './lineage-epoch-guard.mjs';

export const CCP_VERSION = 'ccp/1.0';

export const CCP_LOGICAL_SEGMENTS = Object.freeze([
  's0_staticCore',
  's1_focusState',
  's2_compiledMemory',
  's3_hotDialog',
  's4_currentInput',
]);

export const CCP_PHYSICAL_ORDER = Object.freeze([
  's0_staticCore',
  's3_hotDialog',
  's4_currentInput',
  's1_focusState',
  's2_compiledMemory',
]);

const PTR_EXTRACT_RE = /\b(?:v4log:[A-Za-z0-9._~:-]+#seq=\d+(?:-\d+)?|log:[A-Za-z0-9._~:-]+#seq=\d+(?:-\d+)?|tool:[A-Za-z0-9._~:/-]+|echo:[A-Za-z0-9._~:#/-]+|墨:\d+)\b/;

function sha1Short(text) {
  if (!text) return null;
  return crypto.createHash('sha1').update(String(text), 'utf8').digest('hex').slice(0, 16);
}

/**
 * 校验物理报文不变式：
 *   - middleSystemCount：messages[1..N] 中 role === 'system' 的条数（应恒为 0）；
 *   - consecutiveUserCount：相邻两条均为 role === 'user' 的次数（应恒为 0）。
 */
export function inspectDialogInvariants(messages) {
  const list = Array.isArray(messages) ? messages : [];
  let middleSystemCount = 0;
  let consecutiveUserCount = 0;
  for (let i = 1; i < list.length; i++) {
    const cur = list[i];
    const prev = list[i - 1];
    if (!cur) continue;
    if (cur.role === 'system') middleSystemCount += 1;
    if (cur.role === 'user' && prev && prev.role === 'user') consecutiveUserCount += 1;
  }
  return { middleSystemCount, consecutiveUserCount };
}

/**
 * 统一编译记忆段（S2）与提取零正文审计元数据（injectedMemories <= 16）。
 */
export function extractInjectedMemoriesAudit({
  tailSections = [],
  material = '',
  materialItems = [],
  echoTrace = null,
} = {}) {
  const items = [];
  const seen = new Set();

  const pushItem = ({ id, source, ptr = null, tokens = 0, score = null }) => {
    if (items.length >= MANIFEST_MAX_INJECTED_MEMORIES) return;
    const key = `${source}:${id}:${ptr || ''}`;
    if (seen.has(key)) return;
    seen.add(key);
    items.push({
      id: String(id || 'mem').slice(0, 32),
      source: String(source || 'memory').slice(0, 24),
      ...(ptr ? { ptr: String(ptr).slice(0, 48) } : {}),
      tokens: Math.max(0, Math.floor(Number(tokens) || 0)),
      ...(Number.isFinite(Number(score)) ? { score: Number(score) } : {}),
    });
  };

  // 1. 若有结构化 ECHO 反射 trace，优先提取其精准门牌与分数（零正文）
  if (echoTrace && typeof echoTrace === 'object') {
    const candidates = Array.isArray(echoTrace.selected)
      ? echoTrace.selected
      : (Array.isArray(echoTrace.hits) ? echoTrace.hits : (Array.isArray(echoTrace.items) ? echoTrace.items : []));
    for (let i = 0; i < candidates.length; i++) {
      const c = candidates[i];
      if (!c || typeof c !== 'object') continue;
      pushItem({
        id: c.slotId || c.id || c.nodeId || `echo-${i}`,
        source: c.layer || c.source || 'echo-reflex',
        ptr: c.ptr || c.ref || null,
        tokens: Number(c.tokens) || (typeof c.text === 'string' ? estimateTokens(c.text) : 0),
        score: c.score ?? c.fusedScore ?? c.weight ?? null,
      });
    }
  }

  // 2. 扫描 tailSections（跳过 focus-state 与非记忆纯控制段）
  for (const raw of Array.isArray(tailSections) ? tailSections : []) {
    if (!raw || typeof raw !== 'object') continue;
    const id = String(raw.id || '').trim();
    const text = String(raw.text || '').trim();
    if (!text) continue;
    if (id === 'focus-state' || id === 'runtime-state' || id === 'alerts' || id === 'steer' || id === 'huanqi-void') {
      continue;
    }
    const ptrMatch = PTR_EXTRACT_RE.exec(text);
    const source = raw.pluginId
      ? `plugin:${raw.pluginId}`
      : (id.startsWith('echo') ? 'echo-reflex'
        : (id.startsWith('hmm') ? 'hmm-chain'
          : (id.startsWith('dejavu') ? 'dejavu'
            : (id === 'questions' ? 'questions' : (id || 'tail-section')))));
    pushItem({
      id: id || 'tail-mem',
      source,
      ptr: raw.ptr || (ptrMatch ? ptrMatch[0] : null),
      tokens: estimateTokens(text),
      score: raw.score ?? null,
    });
  }

  // 3. materialItems / material（如 HMM 主动联想 Top-1）
  for (let i = 0; i < (Array.isArray(materialItems) ? materialItems.length : 0); i++) {
    const m = materialItems[i];
    if (!m) continue;
    const txt = typeof m === 'string' ? m.trim() : String(m.text || '').trim();
    if (!txt) continue;
    const ptrMatch = PTR_EXTRACT_RE.exec(txt);
    pushItem({
      id: (typeof m === 'object' && m.id) ? m.id : `mat-${i}`,
      source: 'material',
      ptr: ptrMatch ? ptrMatch[0] : null,
      tokens: estimateTokens(txt),
    });
  }
  const matText = String(material || '').trim();
  if (matText) {
    const ptrMatch = PTR_EXTRACT_RE.exec(matText);
    pushItem({
      id: matText.includes('ECHO 图记忆主动联想') ? 'hmm-proactive' : 'material',
      source: matText.includes('ECHO 图记忆主动联想') ? 'hmm-proactive' : 'material',
      ptr: ptrMatch ? ptrMatch[0] : null,
      tokens: estimateTokens(matText),
    });
  }

  return items;
}

/**
 * 构建物理最优顺序的包尾分段列表：
 *   S1 FocusState（聚焦态，硬封顶 400 tokens）
 *   → S2 CompiledMemory（HMM 活跃链 / ECHO 神经反射 / 整轮冻结插件段 / 问答 / 运行时上下文）
 *   → 瞬态尾注（_hmmChain 回执 / 换气提醒 / 插话纠偏）
 */
export function reconcileHandoff(sections, presented = [], cold = [], denied = []) {
  const pool = [...presented, ...cold, ...denied];
  if (!pool.length) return sections;
  return sections.filter(section => {
    if (section?.id !== 'hmm-chain' || !section.ptr) return true;
    // Do not alias log: and v4log:, pointer ranges, or different sources.
    // A pending or refused cold page must never re-enter via the graph.
    return !pool.some(entry => entry?.ptr === section.ptr &&
      (!entry.sourceId || !section.sourceId || entry.sourceId === section.sourceId));
  });
}

/**
 * Theorem 6 compaction epoch transition wrapper over reconcileHandoff:
 *   D_{e+1} = D_e ∪ D_new
 *   P_{e+1} = (P_e ∩ H_{e+1}) \ D_{e+1}
 */
export function reconcileCompactionEpochHandoff({
  sections = [],
  prevPresented = [],
  prevDenied = [],
  nextHotWindow = [],
  newDenied = [],
  cold = [],
} = {}) {
  const { nextPresented, nextDenied } = transitionCompactionEpoch({
    prevPresented,
    prevDenied,
    nextHotWindow,
    newDenied,
  });
  verifyCompactionTransition({
    prevPresented,
    prevDenied,
    nextHotWindow,
    newDenied,
    nextPresented,
    nextDenied,
  });
  const filtered = reconcileHandoff(sections, nextPresented, cold, nextDenied);
  return {
    sections: filtered,
    nextPresented,
    nextDenied,
  };
}

export function buildCcpTailSections({
  focusSection = null,
  memorySections = [],
  transientSections = [],
} = {}) {
  const out = [];
  if (focusSection && focusSection.text && String(focusSection.text).trim()) {
    out.push({
      id: focusSection.id || 'focus-state',
      title: focusSection.title || '',
      text: String(focusSection.text).trim(),
    });
  }
  for (const s of Array.isArray(memorySections) ? memorySections : []) {
    if (!s) continue;
    if (typeof s === 'string') {
      if (s.trim()) out.push({ id: 'compiled-memory', text: s.trim() });
    } else if (typeof s === 'object' && String(s.text || '').trim()) {
      out.push(s);
    }
  }
  for (const t of Array.isArray(transientSections) ? transientSections : []) {
    if (!t) continue;
    if (typeof t === 'string') {
      if (t.trim()) out.push({ id: 'transient', text: t.trim() });
    } else if (typeof t === 'object' && String(t.text || '').trim()) {
      out.push(t);
    }
  }
  return out;
}

/**
 * 从 prepareHarnessContext 产物与 FocusState 合成 CCP 逻辑 5 段分析结果与 CompileManifest 草案。
 */
export function buildCcpReport({
  prepared,
  focusState = null,
  focusRender = null,
  tailSections = [],
  material = '',
  materialItems = [],
  echoTrace = null,
  sessionId = '',
  turnId = null,
  step = 0,
  provider = '',
  protocol = 'openai',
  model = '',
  prefixFingerprint = null,
  stability = null,
  compacted = false,
  overflowRetried = false,
  thrashDiagnostics = null,
  autoCompactTelemetry = null,
  providerUsage = null,
} = {}) {
  const slots = (prepared && prepared.sixSlotBreakdown) || {};
  const s0 = (Number(slots.persona) || 0) + (Number(slots.manual) || 0) + (Number(slots.index) || 0);
  const s1 = focusRender && Number.isFinite(Number(focusRender.tokens)) ? Math.max(0, Math.floor(Number(focusRender.tokens))) : 0;
  const rawMaterial = Number(slots.material) || 0;
  const s2 = Math.max(0, rawMaterial - s1);
  const s3 = Number(slots.history) || 0;
  const s4 = Number(slots.input) || 0;
  const total = Number(prepared && prepared.totalTokens) || (s0 + s1 + s2 + s3 + s4);
  const budget = Number(prepared && prepared.budgetTokens) || 40000;

  const segments = {
    s0_staticCore: s0,
    s1_focusState: s1,
    s2_compiledMemory: s2,
    s3_hotDialog: s3,
    s4_currentInput: s4,
    total,
    budget,
  };

  const sixSlotRec = prepared && prepared.sixSlots && prepared.sixSlots.reconciliation
    ? prepared.sixSlots.reconciliation
    : null;
  const toolsTokens = Number((prepared && prepared.sixSlots && prepared.sixSlots.tokens && prepared.sixSlots.tokens.tools) || 0);
  const protocolOverheadTokens = sixSlotRec && Number.isFinite(Number(sixSlotRec.protocolOverheadTokens))
    ? Number(sixSlotRec.protocolOverheadTokens)
    : (toolsTokens > 0 ? 8 : 0);
  const fiveSegmentSum = s0 + s1 + s2 + s3 + s4;
  const slotSumTokens = sixSlotRec && Number.isFinite(Number(sixSlotRec.slotSumTokens))
    ? Number(sixSlotRec.slotSumTokens)
    : (fiveSegmentSum + toolsTokens);
  const estimatorDeltaTokens = sixSlotRec && Number.isFinite(Number(sixSlotRec.estimatorDeltaTokens))
    ? Number(sixSlotRec.estimatorDeltaTokens)
    : (slotSumTokens - total);
  const rawProvIn = providerUsage && (providerUsage.inputTokens ?? providerUsage.promptTokens);
  const providerInputTokens = rawProvIn !== undefined && rawProvIn !== null && Number.isFinite(Number(rawProvIn))
    ? Math.max(0, Math.round(Number(rawProvIn)))
    : null;
  const reconciliation = {
    fiveSegmentSum,
    slotSumTokens,
    toolsTokens,
    toolsProtocolOverheadTokens: protocolOverheadTokens,
    estimatorDeltaTokens,
    compiledTotalTokens: total,
    compiledBudgetTokens: budget,
    compiledUsageRatio: budget > 0 ? Number((total / budget).toFixed(4)) : 0,
    providerInputTokens,
    providerDeltaFromCompiled: providerInputTokens !== null ? (providerInputTokens - total) : null,
    denominators: {
      compiled: 'budgetTokens',
      provider: 'providerReportedInputTokens',
    },
    ...(sixSlotRec && sixSlotRec.toolsEstimation ? { toolsEstimation: sixSlotRec.toolsEstimation } : {}),
    ...(sixSlotRec && sixSlotRec.estimatorSources ? { estimatorSources: sixSlotRec.estimatorSources } : {}),
    ...(sixSlotRec && sixSlotRec.exactComponents ? { exactComponents: sixSlotRec.exactComponents } : {}),
  };

  const invariants = inspectDialogInvariants(prepared && prepared.messages);
  const injectedMemories = extractInjectedMemoriesAudit({
    tailSections,
    material,
    materialItems,
    echoTrace,
  });

  const rawFoldedItems = Array.isArray(prepared?.foldedTools?.items) ? prepared.foldedTools.items : [];
  const foldedSteps = rawFoldedItems.slice(0, MANIFEST_MAX_FOLDED_STEPS);

  const fp = prefixFingerprint || (prepared && prepared.prefixFingerprint) || null;
  const rtTailText = prepared && prepared.runtimeTail && prepared.runtimeTail.text ? prepared.runtimeTail.text : '';

  const manifestDraft = {
    sessionId,
    turnId,
    step,
    provider,
    protocol,
    model,
    prefixCacheMode: (prepared && prepared.prefixCacheMode) || 'cache-aware-turn-fold',
    hashes: {
      prefixHash: fp && fp.fullHash ? fp.fullHash.slice(0, 16) : null,
      systemPrefixHash: (prepared && prepared.systemPrefixHash) || null,
      toolsHash: fp && fp.toolsHash ? fp.toolsHash.slice(0, 16) : null,
      runtimeTailHash: rtTailText ? sha1Short(rtTailText) : null,
      focusHash: (focusRender && focusRender.hash) || null,
    },
    segments,
    reconciliation,
    cache: {
      prefixStable: stability ? Boolean(stability.prefixStable) : true,
      prefixMatchTokens: stability ? Number(stability.prefixMatchTokens) || 0 : 0,
      prefixMatchRatio: stability ? Number(stability.prefixMatchRatio) || 0 : 0,
      currPrefixRatio: stability ? Number(stability.currPrefixRatio) || 0 : 0,
      breakReason: stability ? (stability.breakReason || null) : null,
      firstDiffSlot: stability ? (stability.firstDiffSlot || 'none') : 'none',
      historyBoundaryChanged: stability ? Boolean(stability.historyBoundaryChanged) : false,
      toolSchemaVersionChanged: stability ? Boolean(stability.toolSchemaVersionChanged) : false,
    },
    injectedMemories,
    foldedSteps,
    flags: {
      turnFoldDeferred: Boolean(prepared?.foldedTools?.turnFoldDeferred),
      stepMaskedCount: Number(prepared?.stepMasked?.count) || 0,
      compacted: Boolean(compacted || (prepared && prepared.compacted && prepared.compacted.compacted)),
      overflowRetried: Boolean(overflowRetried),
      middleSystemCount: invariants.middleSystemCount,
      consecutiveUserCount: invariants.consecutiveUserCount,
      ...(prepared?.budgetGeneration?.generationId ? { budgetGenerationId: prepared.budgetGeneration.generationId } : {}),
      ...(prepared?.budgetSettlement ? { budgetFeasible: Boolean(prepared.budgetSettlement.ok) } : {}),
    },
    ...(prepared?.budgetSettlement ? {
      budgetAccount: {
        generationId: prepared.budgetSettlement.generationId,
        ok: Boolean(prepared.budgetSettlement.ok),
        code: prepared.budgetSettlement.code || null,
        tokenizerId: prepared.budgetSettlement.tokenizerId || null,
        costs: prepared.budgetSettlement.costs,
        committedPageInCount: Array.isArray(prepared.budgetSettlement.committedPageIns)
          ? prepared.budgetSettlement.committedPageIns.length
          : 0,
        revokedPageInCount: Array.isArray(prepared.budgetSettlement.revokedPageIns)
          ? prepared.budgetSettlement.revokedPageIns.length
          : 0,
      },
    } : {}),
    ...(autoCompactTelemetry ? { autoCompactTelemetry } : {}),
    ...(thrashDiagnostics ? { thrashDiagnostics } : {}),
  };

  return {
    ccpVersion: CCP_VERSION,
    logicalOrder: CCP_LOGICAL_SEGMENTS,
    physicalOrder: CCP_PHYSICAL_ORDER,
    segments,
    reconciliation,
    invariants,
    injectedMemories,
    foldedSteps,
    focusState: focusState || null,
    focusRender: focusRender || { text: '', tokens: 0, truncated: false, pinnedCount: 0, hash: '' },
    ...(prepared?.budgetGeneration ? { budgetGeneration: prepared.budgetGeneration } : {}),
    ...(prepared?.budgetSettlement ? { budgetSettlement: prepared.budgetSettlement } : {}),
    ...(autoCompactTelemetry ? { autoCompactTelemetry } : {}),
    ...(thrashDiagnostics ? { thrashDiagnostics } : {}),
    manifestDraft,
  };
}

/**
 * 独立一站式 CCP 上下文编译入口（便于单测与外部模块直接按 5 段式 CCP 编译上下文）。
 */
export function compileCcpContext({
  store,
  sessionId,
  persona = '',
  manual = '',
  index = '',
  focusState = null,
  memorySections = [],
  transientSections = [],
  material = '',
  materialItems = [],
  ephemeralTail = '',
  ephemeralSystemAlerts = '',
  tools = [],
  echoTrace = null,
  latestUserText = '',
  hasPriorHistory = true,
  forRuntimeTail = false,
  thrashDiagnostics = null,
  ...prepareOpts
} = {}) {
  const resolvedFocus = focusState || (store && sessionId ? loadFocusState(store, sessionId) : null);
  const focusRender = renderFocusState(resolvedFocus, {
    forRuntimeTail,
    latestUserText,
    hasPriorHistory,
  });
  const focusSection = focusRender.text
    ? { id: 'focus-state', text: focusRender.text }
    : null;
  const tailSections = buildCcpTailSections({
    focusSection,
    memorySections,
    transientSections,
  });
  const canonTools = canonicalizeTools(tools);
  const prepared = prepareHarnessContext({
    store,
    sessionId,
    persona,
    manual,
    index,
    material,
    materialItems,
    ephemeralTail,
    ephemeralSystemAlerts,
    tailSections,
    runtimeTail: true,
    tools: canonTools,
    ...prepareOpts,
  });
  const fp = prepared.prefixFingerprint || computePrefixFingerprint(prepared.messages, canonTools);
  const report = buildCcpReport({
    prepared,
    focusState: resolvedFocus,
    focusRender,
    tailSections,
    material,
    materialItems,
    echoTrace,
    sessionId,
    prefixFingerprint: fp,
    thrashDiagnostics,
  });

  return {
    ...prepared,
    tools: canonTools,
    ccp: report,
    ccpVersion: CCP_VERSION,
    segments: report.segments,
    invariants: report.invariants,
    manifestDraft: report.manifestDraft,
    ...(thrashDiagnostics ? { thrashDiagnostics } : {}),
  };
}

export default {
  CCP_VERSION,
  CCP_LOGICAL_SEGMENTS,
  CCP_PHYSICAL_ORDER,
  inspectDialogInvariants,
  extractInjectedMemoriesAudit,
  buildCcpTailSections,
  buildCcpReport,
  compileCcpContext,
};
