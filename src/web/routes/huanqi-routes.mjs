// src/web/routes/huanqi-routes.mjs —— AgentSoul v3.0 换气与虚拟内存领域 HTTP 路由
// ============================================================================
// 从巨型单体 src/web/server.mjs 拆解出的高内聚换气路由模块：
//   - GET  /api/context/vitals  （返回统一标尺有效预算 + v3.0 热/温/冷三层 workingSet + stepMasked + cacheShield）
//   - POST /api/context/huanqi  （手动一键换气整理 + 同步登记 pagedOutPtrs 至 ECHO 双向回页契约）

import fs from 'node:fs';
import path from 'node:path';
import { resolveEffectiveContextWindow, computeEffectiveContextBudget } from '../../llm/context-window.mjs';
import { estimateTokens, frameTokens } from '../../agent/context-budget.mjs';
import {
  compactNativeSession,
  buildSixSlotsTelemetry,
  selectActiveWindowFrames,
  prepareHarnessContext,
  computeManualHuanqiDualMetrics,
} from '../../agent/context-manager.mjs';
import { createCheckpoint, diffCheckpoints, listCheckpoints, rewindToCheckpoint } from '../../agent/checkpoint-timeline.mjs';
import {
  computeWorkingSetBreakdown,
  extractPagedOutContract,
  createPagedOutRegistry,
} from '../../memory/huanqi/working-set.mjs';

function readPersistedLiveBudget(store, sessionId) {
  const sid = safePathId(sessionId);
  if (!sid || !store) return null;
  const rootDir = (typeof store.root === 'string' && store.root.trim())
    ? store.root.trim()
    : (typeof store.dataDir === 'string' && store.dataDir.trim() ? path.join(store.dataDir.trim(), 'sessions') : '');
  if (!rootDir) return null;
  const fp = path.join(rootDir, sid, 'live-budget.json');
  try {
    if (!fs.existsSync(fp)) return null;
    const parsed = JSON.parse(fs.readFileSync(fp, 'utf8'));
    if (!parsed || typeof parsed !== 'object' || !(Number(parsed.budgetTokens) > 0)) return null;
    return { ...parsed, persisted: true };
  } catch {
    return null;
  }
}

const SESSION_VITALS_RE = /^\/api\/sessions\/([^/]+)\/vitals$/;
const SESSION_CHECKPOINTS_RE = /^\/api\/sessions\/([^/]+)\/checkpoints(?:\/diff|\/([^/]+)\/rewind)?$/;

function safePathId(raw) {
  if (!raw || /%2f|%5c/i.test(raw)) return null;
  let value;
  try { value = decodeURIComponent(raw); } catch { return null; }
  if (!value || value === '.' || value === '..' || /[\\/\0%]/.test(value) || value.includes('..')) return null;
  return value;
}

function checkpointWritesBlocked(readonlyEnabled) {
  try { return typeof readonlyEnabled !== 'function' || Boolean(readonlyEnabled()); }
  catch { return true; }
}

export function extractSessionVitalsId(pathname) {
  const m = SESSION_VITALS_RE.exec(String(pathname || ''));
  if (!m) return null;
  try {
    return decodeURIComponent(m[1]).trim() || null;
  } catch {
    return m[1].trim() || null;
  }
}

export function isHuanqiRoutePath(pathname) {
  const p = String(pathname || '');
  return p === '/api/context/vitals'
    || p === '/api/context/huanqi'
    || p === '/api/huanqi/panel'
    || SESSION_VITALS_RE.test(p)
    || SESSION_CHECKPOINTS_RE.test(p);
}

/**
 * 单一权威口径：为指定会话（或最新活跃采样会话）提取六槽遥测、Prefix Cache 锁死边界与 dSB 三态决策快照。
 * 供 GET /api/context/vitals、GET /api/sessions/:id/vitals 与 GET /api/huanqi/panel 共同复用，杜绝两把尺子。
 */
export function buildSessionVitalsPayload({ targetSid = '', config, llm, store, loop, tools } = {}) {
  let resolvedSid = String(targetSid || '').trim();
  if (!resolvedSid && loop && loop.__sessionEngineSnapshots instanceof Map && loop.__sessionEngineSnapshots.size > 0) {
    let bestSid = '';
    let bestAt = -1;
    for (const [sid, snap] of loop.__sessionEngineSnapshots.entries()) {
      const ts = snap && snap.updatedAt ? Date.parse(snap.updatedAt) : 0;
      if (!bestSid || ts >= bestAt) {
        bestSid = sid;
        bestAt = ts;
      }
    }
    if (bestSid) resolvedSid = bestSid;
  }
  if (!resolvedSid && store && typeof store.list === 'function') {
    try {
      const ls = store.list();
      if (Array.isArray(ls) && ls.length) resolvedSid = String(ls[0].id || ls[0].sessionId || '');
    } catch { /* ignore */ }
  }

  const ctxCfg = (config && config.context) || {};
  const wmCfg = (ctxCfg.watermark && typeof ctxCfg.watermark === 'object') ? ctxCfg.watermark : {};
  const warnTh = Number.isFinite(Number(wmCfg.warn)) ? Number(wmCfg.warn) : 0.45;
  const alertTh = Number.isFinite(Number(wmCfg.alert)) ? Number(wmCfg.alert) : 0.60;
  const emergencyTh = Number.isFinite(Number(wmCfg.emergency)) ? Number(wmCfg.emergency) : 0.80;
  const compactTh = Number.isFinite(Number(ctxCfg.compactWatermarkRatio)) ? Number(ctxCfg.compactWatermarkRatio) : 0.72;
  const maxFrames = Number(ctxCfg.maxFrames) || 60;

  const sessionModelCfg = (loop && typeof loop.getSessionModelConfig === 'function' && resolvedSid)
    ? loop.getSessionModelConfig(resolvedSid)
    : null;
  const winInfo = resolveEffectiveContextWindow({
    config,
    llm,
    providerId: (sessionModelCfg && sessionModelCfg.provider) || undefined,
    modelId: (sessionModelCfg && sessionModelCfg.model) || undefined,
  });
  const explicitCfgBudget = Number(ctxCfg.maxTokens) > 0 ? Math.floor(Number(ctxCfg.maxTokens)) : null;
  const budgetCalc = computeEffectiveContextBudget({
    contextWindow: winInfo.contextWindow,
    maxOutputTokens: Number(config && config.llm && config.llm.maxTokens) || 4096,
    userMaxTokens: explicitCfgBudget,
    budgetRatio: ctxCfg.budgetRatio,
    safetyMargin: ctxCfg.safetyMargin,
  });

  let windowTokens = winInfo.contextWindow;
  let budgetTokens = budgetCalc.budgetTokens;
  let contextWindowSource = winInfo.contextWindowSource || 'default';
  let frameCount = 0;
  let historyTokens = 0;
  let systemPrefixTokens = 0;
  let toolsTokens = 0;
  let estimatedTokens = 0;
  let source = 'estimated';

  if (resolvedSid && store) {
    try {
      const frames = typeof store.readAll === 'function'
        ? store.readAll(resolvedSid)
        : (typeof store.recent === 'function' ? store.recent(resolvedSid, Math.max(maxFrames, 200)) : []);
      if (Array.isArray(frames)) {
        frameCount = frames.length;
        const win = selectActiveWindowFrames(frames);
        const activeFrames = Array.isArray(win && win.frames) ? win.frames : frames;
        for (let i = 0; i < activeFrames.length; i++) {
          historyTokens += frameTokens(activeFrames[i]);
        }
      }
    } catch { /* ignore */ }
  }

  let liveBudget = resolvedSid && loop
    ? (typeof loop.getSessionBudget === 'function'
      ? loop.getSessionBudget(resolvedSid)
      : ((loop.__sessionBudgets instanceof Map && loop.__sessionBudgets.get(resolvedSid))
        || (loop.__lastBudget && loop.__budgetSession === resolvedSid ? loop.__lastBudget : null)))
    : null;
  if (!liveBudget && resolvedSid) {
    liveBudget = readPersistedLiveBudget(store, resolvedSid);
  }
  if (liveBudget && Number.isFinite(Number(liveBudget.budgetTokens)) && Number(liveBudget.budgetTokens) > 0) {
    source = liveBudget.persisted ? 'live-budget-persisted' : 'live-budget';
    windowTokens = Number(liveBudget.contextWindow) >= 2048 ? Number(liveBudget.contextWindow) : windowTokens;
    budgetTokens = Number(liveBudget.budgetTokens);
    contextWindowSource = liveBudget.contextWindowSource || contextWindowSource;
    const cal = Number(liveBudget.calibratedTotalTokens);
    const rawTot = Number(liveBudget.totalTokens);
    estimatedTokens = Number.isFinite(cal) && cal > 0 ? Math.round(cal) : (Number.isFinite(rawTot) ? Math.round(rawTot) : historyTokens);
    const liveKept = Number(liveBudget.keptTokens);
    if (Number.isFinite(liveKept) && liveKept >= 0) {
      historyTokens = Math.round(liveKept);
      systemPrefixTokens = Math.max(0, estimatedTokens - historyTokens);
    }
  } else {
    try {
      if (loop && typeof loop.systemPrompt === 'function' && resolvedSid) {
        const sysText = loop.systemPrompt(resolvedSid, { tools });
        if (sysText) systemPrefixTokens += estimateTokens(sysText);
      }
    } catch { /* ignore */ }
    try {
      const specs = tools && typeof tools.specs === 'function' ? tools.specs() : [];
      if (Array.isArray(specs) && specs.length > 0) {
        toolsTokens = estimateTokens(JSON.stringify(specs));
        systemPrefixTokens += toolsTokens;
      }
    } catch { /* ignore */ }
    estimatedTokens = historyTokens + systemPrefixTokens;
  }

  const usageRatio = budgetTokens > 0
    ? Number(Math.min(1.5, estimatedTokens / budgetTokens).toFixed(4))
    : 0;
  const level = usageRatio >= emergencyTh ? 'emergency'
    : (usageRatio >= alertTh ? 'alert'
      : (usageRatio >= warnTh ? 'warn' : 'ok'));

  const engineSnap = (loop && loop.__sessionEngineSnapshots && resolvedSid)
    ? loop.__sessionEngineSnapshots.get(resolvedSid)
    : null;
  const workingSet = (engineSnap && engineSnap.workingSet) || computeWorkingSetBreakdown({
    slotTokens: { persona: systemPrefixTokens, history: historyTokens, input: 0, material: 0 },
    totalTokens: estimatedTokens,
    budgetTokens,
    foldedTools: engineSnap ? engineSnap.foldedTools : {},
    stepMasked: engineSnap ? engineSnap.stepMasked : {},
    cacheHitRatio: engineSnap && engineSnap.usage ? engineSnap.usage.cacheHitRatio : null,
  });
  const pagedOutCount = (loop && loop.__pagedOutRegistry && resolvedSid)
    ? loop.__pagedOutRegistry.list(resolvedSid).length
    : 0;

  const dsbDecisionSummary = (engineSnap && engineSnap.dsbDecisionSummary)
    || (liveBudget && liveBudget.dsbDecisionSummary)
    || null;
  const rawSixSlotBreakdown = (engineSnap && engineSnap.sixSlotBreakdown)
    || (liveBudget && liveBudget.sixSlotBreakdown)
    || null;
  const sixSlots = (engineSnap && engineSnap.sixSlots)
    || (liveBudget && liveBudget.sixSlots)
    || buildSixSlotsTelemetry({
      sixSlotBreakdown: rawSixSlotBreakdown || {
        persona: Math.max(0, systemPrefixTokens - toolsTokens),
        manual: 0,
        index: 0,
        history: historyTokens,
        material: 0,
        input: 0,
      },
      toolsTokens,
      memoryTokens: dsbDecisionSummary ? Number(dsbDecisionSummary.usedTokens) || 0 : 0,
      budgetTokens,
      totalTokens: estimatedTokens,
      systemPrefixHash: (engineSnap && engineSnap.systemPrefixHash) || null,
      toolsHash: (engineSnap && engineSnap.toolsHash) || null,
      prefixHash: (engineSnap && engineSnap.prefixHash) || null,
      prefixStable: engineSnap ? engineSnap.prefixStable !== false : true,
      prefixMatchRatio: engineSnap && engineSnap.prefixMatchRatio !== undefined ? engineSnap.prefixMatchRatio : null,
      prefixCacheMode: (engineSnap && engineSnap.prefixCacheMode) || undefined,
      sampled: Boolean(engineSnap || liveBudget),
    });

  return {
    ok: true,
    sessionId: resolvedSid || null,
    model: winInfo.modelId || (llm && llm.model) || (config && config.llm && config.llm.model) || null,
    contextWindowSource,
    source,
    sampledAt: (liveBudget && liveBudget.at) || (engineSnap && engineSnap.updatedAt) || new Date().toISOString(),
    estimatedTokens,
    historyTokens,
    systemPrefixTokens,
    budgetTokens,
    windowTokens,
    frameCount,
    maxFrames,
    usageRatio,
    watermark: { warn: warnTh, alert: alertTh, emergency: emergencyTh, compact: compactTh },
    level,
    workingSet,
    stepMasked: (engineSnap && engineSnap.stepMasked) || { count: 0, savedChars: 0, savedTokens: 0, items: [] },
    foldingState: (engineSnap && engineSnap.foldingState) || (liveBudget && liveBudget.foldingState) || null,
    cacheHitRatio: engineSnap && engineSnap.usage ? engineSnap.usage.cacheHitRatio : null,
    pagedOutCount,
    sixSlots,
    prefixCacheBoundary: sixSlots ? sixSlots.prefixCacheBoundary : null,
    dsbDecisionSummary,
    ...(engineSnap && engineSnap.watchdog ? { watchdog: engineSnap.watchdog } : {}),
  };
}

const FIDELITY_REASON_LABELS = Object.freeze({
  condition_missing: '关键条件原文缺失',
  critical_units_require_exact_restore: '关键信息需精确还原',
  conflicts_detected: '摘要与原文存在冲突',
  retention_below_threshold: '保留度低于安全阈值',
  critical_retention_below_threshold: '关键信息保留度不足',
  unresolved_binding: '存在未消解的值冲突',
  reverse_binding_conflict: '摘要出现已作废或冲突值',
  retired_decision: '摘要复述了已撤回决策',
  withdrawal_missing: '缺少撤回/更正记录',
  origin_unavailable: '原话帧不可读取',
  origin_changed: '原话帧摘要校验不一致',
  origin_budget: '原话引用超出安全预算',
  empty_summary: '候选摘要为空',
});

const INTERNAL_COMPACT_TRIGGER_REASONS = new Set([
  'manual',
  'manual-compact',
  'manual-lung-huanqi',
  'desktop-vitals-bar',
  'watermark',
  'huanqi-intervene',
  'huanqi-break',
]);

export function invalidateSessionBudgetCache(loop, sessionId) {
  const sid = String(sessionId || '').trim();
  if (!loop || !sid) return false;
  let cleared = false;
  if (loop.__sessionBudgets instanceof Map && loop.__sessionBudgets.has(sid)) {
    loop.__sessionBudgets.delete(sid);
    cleared = true;
  }
  if (loop.__budgetSession === sid) {
    loop.__lastBudget = null;
    loop.__budgetSession = null;
    cleared = true;
  }
  return cleared;
}

const inFlightHuanqiSessions = new Map();

export function isHuanqiInFlight(sessionId) {
  return inFlightHuanqiSessions.has(String(sessionId || '').trim());
}

/** 获取按 sessionId 隔离的手动换气 in-flight 互斥锁（测试与并发防重入共用）。 */
export function tryAcquireHuanqiLock(sessionId) {
  const sid = String(sessionId || '').trim();
  if (!sid || inFlightHuanqiSessions.has(sid)) return null;
  inFlightHuanqiSessions.set(sid, Date.now());
  return () => { inFlightHuanqiSessions.delete(sid); };
}

function measureNextTurnPreparedTokens({ store, sessionId, budgetTokens, tools, loop, keepTailFrames }) {
  try {
    if (!store || !sessionId) return null;
    const sysText = (loop && typeof loop.systemPrompt === 'function')
      ? String(loop.systemPrompt(sessionId, { tools }) || '')
      : '';
    const specs = (tools && typeof tools.specs === 'function') ? tools.specs() : [];
    const prepared = prepareHarnessContext({
      store,
      sessionId,
      persona: sysText,
      maxTokens: budgetTokens,
      keepTailFrames,
      autoCompact: false,
      readonly: true,
      tools: Array.isArray(specs) ? specs : [],
    });
    return Number.isFinite(Number(prepared?.totalTokens)) ? Math.round(Number(prepared.totalTokens)) : null;
  } catch {
    return null;
  }
}

export function formatHuanqiCompactMessage(cRes) {
  if (!cRes || cRes.ok === false) {
    return (cRes && (cRes.error || cRes.message)) || '换气整理未执行';
  }
  if (cRes.inFlight === true) {
    return '换气整理正在进行中，已忽略重复点击（不重复写入检查点）';
  }
  if (cRes.compacted === true) {
    const saved = Math.max(0, Number(cRes.compactorSavedTokens ?? cRes.savedTokens ?? 0));
    const folded = Math.max(0, Number(cRes.compactedFrames || 0));
    const hasDual = cRes.nextTurnNetFreedTokens !== undefined && cRes.nextTurnNetFreedTokens !== null && cRes.nextTurnBeforeTokens !== null;
    if (hasDual) {
      const net = Number(cRes.nextTurnNetFreedTokens);
      const backfillHint = cRes.backfilledByCandidateHistory
        ? '（部分空间已被候选历史回填，可设置目标水位/预留空间）'
        : '';
      return `换气整理完成：折叠 ${folded} 帧，历史整理节省约 ${saved} tokens，下一轮净释放 ${net} tokens${backfillHint}`;
    }
    return `换气整理完成：折叠 ${folded} 帧，释放约 ${saved} tokens`;
  }
  const rawReason = cRes.reason && !INTERNAL_COMPACT_TRIGGER_REASONS.has(String(cRes.reason))
    ? String(cRes.reason)
    : null;
  const skippedReason = cRes.skippedReason || rawReason || null;
  if (skippedReason === 'fidelity-blocked') {
    const rawReasons = (cRes.fidelityBlockDetails && Array.isArray(cRes.fidelityBlockDetails.reasons) && cRes.fidelityBlockDetails.reasons.length)
      ? cRes.fidelityBlockDetails.reasons
      : (cRes.fidelity && Array.isArray(cRes.fidelity.reasons) ? cRes.fidelity.reasons : []);
    const labels = [...new Set(rawReasons.map((code) => FIDELITY_REASON_LABELS[code] || String(code)))].slice(0, 4);
    const reasonText = labels.length ? labels.join('、') : '保真度未达标';
    return `换气未保存：保真保护拦截（${reasonText}），本次释放 0 tokens`;
  }
  if (skippedReason === 'below-min-frames') {
    return '换气未保存：当前对话帧数较少，无需压缩，本次释放 0 tokens';
  }
  if (skippedReason === 'no-net-savings') {
    return '换气未保存：当前会话仍较紧凑，生成检查点的开销不低于可释放空间，本次已自动跳过换气，避免上下文倒涨（释放 0 tokens）';
  }
  if (skippedReason === 'low-savings') {
    return '换气未保存：预计可释放空间过小（low-savings），本次释放 0 tokens';
  }
  if (skippedReason === 'no-safe-cut-point') {
    return '换气未保存：未找到安全切点（保护工具调用配对），本次释放 0 tokens';
  }
  if (cRes.dryRun) {
    return cRes.wouldCommit
      ? `换气预演通过：预计可释放约 ${Math.max(0, Number(cRes.savedTokens || 0))} tokens（dryRun 未落盘）`
      : '换气预演未通过：不会落盘，预计释放 0 tokens';
  }
  return `换气未保存（${skippedReason || '未执行压缩'}），本次释放 0 tokens`;
}

export async function handleHuanqiRoutes(req, res, url, deps = {}) {
  const {
    config,
    llm,
    store,
    loop,
    tools,
    json,
    readBody,
    isLoopbackReq,
    readonlyEnabled,
    rejection,
  } = deps;
  const p = url.pathname;

  const checkpointMatch = SESSION_CHECKPOINTS_RE.exec(p);
  if (checkpointMatch && ['GET', 'POST'].includes(req.method)) {
    const sessionId = safePathId(checkpointMatch[1]);
    const checkpointParam = checkpointMatch[2] ? safePathId(checkpointMatch[2]) : null;
    if (!sessionId || (checkpointMatch[2] && !checkpointParam)) {
      json(res, 400, { ok: false, error: 'INVALID_PATH_ID' });
      return true;
    }
    const entry = store && typeof store.load === 'function' ? store.load(sessionId) : null;
    if (!entry) {
      json(res, 404, { ok: false, error: 'SESSION_NOT_FOUND' });
      return true;
    }
    if (req.method === 'GET' && p.endsWith('/diff')) {
      const from = String(url.searchParams.get('from') || '');
      const to = String(url.searchParams.get('to') || '');
      if (!from || !to || !safePathId(from) || (to !== 'current' && !safePathId(to))) {
        json(res, 400, { ok: false, error: 'INVALID_CHECKPOINT_ID' });
        return true;
      }
      const diff = diffCheckpoints(store, sessionId, from, to);
      if (diff === undefined) json(res, 404, { ok: false, error: 'CHECKPOINT_NOT_FOUND' });
      else if (!diff) json(res, 404, { ok: false, error: 'SESSION_NOT_FOUND' });
      else json(res, 200, { ok: true, diff });
      return true;
    }
    if (req.method === 'GET' && p.endsWith('/checkpoints')) {
      const checkpoints = listCheckpoints(store, sessionId) || [];
      const currentEstimatedTokens = entry.frames.filter((frame) => frame && frame.type !== 'session' && frame.type !== 'event').reduce((sum, frame) => sum + frameTokens(frame), 0);
      const active = checkpoints.length ? diffCheckpoints(store, sessionId, checkpoints[checkpoints.length - 1].checkpointId, 'current') : null;
      const currentFrameCount = active ? active.to.frameCount : entry.frames.filter((frame) => frame && frame.type !== 'session' && frame.type !== 'event').length;
      json(res, 200, { ok: true, sessionId, currentFrameCount, currentEstimatedTokens: active ? active.to.estimatedTokens : currentEstimatedTokens, checkpoints });
      return true;
    }
    if (req.method === 'POST' && p.endsWith('/checkpoints')) {
      if (typeof isLoopbackReq === 'function' && !isLoopbackReq(req)) { json(res, 403, { ok: false, error: 'LOOPBACK_ONLY' }); return true; }
      if (checkpointWritesBlocked(readonlyEnabled)) { json(res, 403, typeof rejection === 'function' ? rejection('http', { key: 'POST /api/sessions/:id/checkpoints' }) : { ok: false, code: 'SOUL_READONLY' }); return true; }
      const body = await readBody(req);
      const checkpoint = createCheckpoint(store, sessionId, { label: body && body.label, reason: body && body.reason || 'manual' });
      json(res, checkpoint ? 201 : 404, checkpoint ? { ok: true, sessionId, checkpoint } : { ok: false, error: 'SESSION_NOT_FOUND' });
      return true;
    }
    if (req.method === 'POST' && checkpointParam && p.endsWith('/rewind')) {
      if (typeof isLoopbackReq === 'function' && !isLoopbackReq(req)) { json(res, 403, { ok: false, error: 'LOOPBACK_ONLY' }); return true; }
      if (checkpointWritesBlocked(readonlyEnabled)) { json(res, 403, typeof rejection === 'function' ? rejection('http', { key: 'POST /api/sessions/:id/checkpoints/:cpId/rewind' }) : { ok: false, code: 'SOUL_READONLY' }); return true; }
      const known = listCheckpoints(store, sessionId) || [];
      if (!known.some((cp) => cp.checkpointId === checkpointParam)) { json(res, 404, { ok: false, error: 'CHECKPOINT_NOT_FOUND' }); return true; }
      const body = await readBody(req);
      const result = rewindToCheckpoint(store, sessionId, checkpointParam, { reason: body && body.reason });
      if (!result) { json(res, 404, { ok: false, error: 'CHECKPOINT_NOT_FOUND' }); return true; }
      json(res, 200, { ok: true, sessionId, rewoundTo: checkpointParam, safetyCheckpointId: result.safetyCheckpointId, activeFrameCount: result.activeFrameCount, preservedOriginalFrames: true });
      return true;
    }
  }

  if ((p === '/api/context/vitals' || SESSION_VITALS_RE.test(p)) && (req.method === 'GET' || req.method === 'HEAD')) {
    const pathSid = extractSessionVitalsId(p);
    const reqSid = pathSid || String(url.searchParams.get('session') || url.searchParams.get('sessionId') || '').trim();
    const payload = buildSessionVitalsPayload({ targetSid: reqSid, config, llm, store, loop, tools });
    json(res, 200, payload);
    return true;
  }

  if (p === '/api/huanqi/panel' && (req.method === 'GET' || req.method === 'HEAD')) {
    const t0 = Date.now();
    const reqSid = String(url.searchParams.get('session') || url.searchParams.get('sessionId') || '').trim();
    const vitals = buildSessionVitalsPayload({ targetSid: reqSid, config, llm, store, loop, tools });
    json(res, 200, {
      ok: true,
      at: new Date().toISOString(),
      activeMinutes: 180,
      scanned: 0,
      viaBridge: false,
      degraded: true,
      degradedReason: '独立 Web 服务模式，已返回原生六槽与 dSB 实时遥测视图',
      judged: 0,
      byLevel: {},
      sessions: [],
      purged: [],
      purgedCount: 0,
      thresholds: { watch: 0.25, warn: 0.15, intervene: 0.10 },
      recentRuns: { ok: true, count: 0, runs: [], intervalMinutes: 30 },
      telemetrySessionId: vitals.sessionId,
      sixSlots: vitals.sixSlots,
      prefixCacheBoundary: vitals.prefixCacheBoundary,
      dsbDecisionSummary: vitals.dsbDecisionSummary,
      ...(vitals.watchdog ? { watchdog: vitals.watchdog } : {}),
      ms: Date.now() - t0,
    });
    return true;
  }

  if (p === '/api/context/huanqi' && req.method === 'POST') {
    if (!isLoopbackReq(req)) {
      json(res, 403, { ok: false, error: '只接受本机操作' });
      return true;
    }
    if (readonlyEnabled()) {
      json(res, 403, rejection('http', { key: 'POST /api/context/huanqi' }));
      return true;
    }
    const body = await readBody(req);
    const sessionId = String((body && (body.sessionId || body.session)) || '').trim();
    if (!sessionId) {
      json(res, 400, { ok: false, error: '缺少 sessionId' });
      return true;
    }
    if (inFlightHuanqiSessions.has(sessionId)) {
      const msg = formatHuanqiCompactMessage({ ok: true, inFlight: true });
      json(res, 200, {
        ok: true,
        inFlight: true,
        sessionId,
        compacted: false,
        wouldCommit: false,
        skipped: true,
        skippedReason: 'in_flight',
        savedTokens: 0,
        compactorSavedTokens: 0,
        nextTurnNetFreedTokens: 0,
        backfilledByCandidateHistory: false,
        message: msg,
      });
      return true;
    }

    inFlightHuanqiSessions.set(sessionId, Date.now());
    try {
      const ctxCfg = (config && config.context) || {};
      const keepTailFrames = Number.isFinite(Number(body && body.keepTailFrames))
        ? Math.max(2, Math.floor(Number(body.keepTailFrames)))
        : (Number(ctxCfg.keepTailFrames) || 12);
      const rawRatio = body && body.compactRatio !== undefined ? body.compactRatio : (body && body.ratio);
      let compactRatio = Number.isFinite(Number(rawRatio))
        ? Math.max(0.2, Math.min(0.85, Number(rawRatio)))
        : (Number(ctxCfg.compactRatio) || 0.50);

      const sessionModelCfg = (loop && typeof loop.getSessionModelConfig === 'function')
        ? loop.getSessionModelConfig(sessionId)
        : null;
      const winInfo = resolveEffectiveContextWindow({
        config,
        llm,
        providerId: (sessionModelCfg && sessionModelCfg.provider) || undefined,
        modelId: (sessionModelCfg && sessionModelCfg.model) || undefined,
      });
      const explicitCfgBudget = Number(ctxCfg.maxTokens) > 0 ? Math.floor(Number(ctxCfg.maxTokens)) : null;
      const calcBudget = computeEffectiveContextBudget({
        contextWindow: winInfo.contextWindow,
        maxOutputTokens: Number(config && config.llm && config.llm.maxTokens) || 4096,
        userMaxTokens: explicitCfgBudget,
        budgetRatio: ctxCfg.budgetRatio,
        safetyMargin: ctxCfg.safetyMargin,
      });
      const liveBudgetForCompact = loop
        ? (typeof loop.getSessionBudget === 'function'
          ? loop.getSessionBudget(sessionId)
          : ((loop.__sessionBudgets instanceof Map && loop.__sessionBudgets.get(sessionId))
            || (loop.__lastBudget && loop.__budgetSession === sessionId ? loop.__lastBudget : null)))
        : null;
      const requestedBudgetTokens = Number(body && body.budgetTokens);
      const effectiveBudgetTokens = Number.isFinite(requestedBudgetTokens) && requestedBudgetTokens > 0
        ? Math.floor(requestedBudgetTokens)
        : (liveBudgetForCompact && Number(liveBudgetForCompact.budgetTokens) > 0
          ? Math.floor(Number(liveBudgetForCompact.budgetTokens))
          : calcBudget.budgetTokens);

      const rawTargetWatermark = body && body.targetWatermark !== undefined ? Number(body.targetWatermark) : null;
      const targetWatermark = rawTargetWatermark !== null && Number.isFinite(rawTargetWatermark)
        ? Math.min(0.95, Math.max(0.1, rawTargetWatermark))
        : null;
      const rawReserveTokens = body && body.reserveTokens !== undefined ? Number(body.reserveTokens) : null;
      const reserveTokens = rawReserveTokens !== null && Number.isFinite(rawReserveTokens) && rawReserveTokens >= 0
        ? Math.round(rawReserveTokens)
        : null;

      let preCompactFrames = [];
      try {
        if (store && typeof store.recent === 'function') {
          const recent = store.recent(sessionId, 200);
          if (Array.isArray(recent) && recent.length > keepTailFrames) {
            preCompactFrames = recent.slice(0, recent.length - keepTailFrames);
          }
        }
      } catch { /* ignore */ }

      const beforeNextTurnTokens = measureNextTurnPreparedTokens({
        store,
        sessionId,
        budgetTokens: effectiveBudgetTokens,
        tools,
        loop,
        keepTailFrames,
      });

      // If caller specified targetWatermark or reserveTokens and no explicit ratio override,
      // derive a bounded compactRatio targeting that headroom (never bypassing fidelity gates).
      if (rawRatio === undefined && (targetWatermark !== null || reserveTokens !== null) && beforeNextTurnTokens !== null && effectiveBudgetTokens > 0) {
        const wmCeiling = targetWatermark !== null ? Math.floor(effectiveBudgetTokens * targetWatermark) : effectiveBudgetTokens;
        const rsvCeiling = reserveTokens !== null ? Math.max(0, effectiveBudgetTokens - reserveTokens) : effectiveBudgetTokens;
        const ceiling = Math.min(wmCeiling, rsvCeiling);
        if (beforeNextTurnTokens > ceiling && beforeNextTurnTokens > 0) {
          const desiredDropRatio = (beforeNextTurnTokens - ceiling) / beforeNextTurnTokens;
          compactRatio = Math.max(compactRatio, Math.min(0.85, Math.max(0.2, desiredDropRatio)));
        }
      }

      const dryRun = Boolean(body && body.dryRun);
      const allowNegativeSavings = body && body.allowNegativeSavings === true;
      const cRes = compactNativeSession({
        store,
        sessionId,
        reason: String((body && body.reason) || 'manual-lung-huanqi').slice(0, 64),
        keepTailFrames,
        ratio: compactRatio,
        compactRatio,
        budgetTokens: effectiveBudgetTokens,
        force: body && body.force !== undefined ? Boolean(body.force) : true,
        rejectNonPositiveSavings: !allowNegativeSavings,
        dryRun,
      });

      let pagedOutRecorded = 0;
      if (cRes && cRes.ok && cRes.compacted && loop) {
        invalidateSessionBudgetCache(loop, sessionId);
        if (!loop.__pagedOutRegistry) loop.__pagedOutRegistry = createPagedOutRegistry();
        const coveredToSeq = Number(cRes.coveredToSeq);
        const actualCompactedFrames = Number.isFinite(coveredToSeq)
          ? preCompactFrames.filter((f) => !f || !Number.isFinite(Number(f.seq)) || Number(f.seq) <= coveredToSeq)
          : preCompactFrames;
        const contract = extractPagedOutContract(actualCompactedFrames, sessionId);
        pagedOutRecorded = loop.__pagedOutRegistry.record(sessionId, contract.pagedOutPtrs);
      }

      const compacted = Boolean(cRes && cRes.compacted === true);
      const wouldCommit = Boolean(cRes && (cRes.wouldCommit !== undefined ? cRes.wouldCommit : compacted));
      const skipped = Boolean(cRes && cRes.ok && !compacted && !dryRun);
      const skippedReason = (cRes && cRes.skippedReason)
        || (skipped && cRes && cRes.reason && !INTERNAL_COMPACT_TRIGGER_REASONS.has(String(cRes.reason)) ? String(cRes.reason) : null);
      const fidelityBlockDetails = (cRes && cRes.fidelityBlockDetails) || null;
      const reportedSavedTokens = (compacted || (dryRun && wouldCommit))
        ? Math.max(0, Number((cRes && cRes.savedTokens) || 0))
        : 0;

      const afterNextTurnTokens = compacted
        ? measureNextTurnPreparedTokens({
            store,
            sessionId,
            budgetTokens: effectiveBudgetTokens,
            tools,
            loop,
            keepTailFrames,
          })
        : beforeNextTurnTokens;

      const dualMetrics = computeManualHuanqiDualMetrics({
        compactorSavedTokens: reportedSavedTokens,
        beforeNextTurnTokens,
        afterNextTurnTokens,
        budgetTokens: effectiveBudgetTokens,
        targetWatermark,
        reserveTokens,
      });

      const message = formatHuanqiCompactMessage({
        ...cRes,
        compacted,
        wouldCommit,
        dryRun,
        skippedReason,
        fidelityBlockDetails,
        savedTokens: reportedSavedTokens,
        ...dualMetrics,
      });

      json(res, cRes && cRes.ok ? 200 : 400, {
        ...cRes,
        ok: Boolean(cRes && cRes.ok),
        sessionId,
        inFlight: false,
        pagedOutRecorded,
        compacted,
        wouldCommit,
        skipped,
        skippedReason,
        fidelityBlockDetails,
        savedTokens: reportedSavedTokens,
        ...dualMetrics,
        message,
      });
      return true;
    } finally {
      inFlightHuanqiSessions.delete(sessionId);
    }
  }

  return false;
}

export default {
  isHuanqiRoutePath,
  extractSessionVitalsId,
  buildSessionVitalsPayload,
  invalidateSessionBudgetCache,
  isHuanqiInFlight,
  tryAcquireHuanqiLock,
  formatHuanqiCompactMessage,
  handleHuanqiRoutes,
};
