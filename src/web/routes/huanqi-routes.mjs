// src/web/routes/huanqi-routes.mjs —— AgentSoul v3.0 换气与虚拟内存领域 HTTP 路由
// ============================================================================
// 从巨型单体 src/web/server.mjs 拆解出的高内聚换气路由模块：
//   - GET  /api/context/vitals  （返回统一标尺有效预算 + v3.0 热/温/冷三层 workingSet + stepMasked + cacheShield）
//   - POST /api/context/huanqi  （手动一键换气整理 + 同步登记 pagedOutPtrs 至 ECHO 双向回页契约）

import { resolveEffectiveContextWindow, computeEffectiveContextBudget } from '../../llm/context-window.mjs';
import { estimateTokens, frameTokens } from '../../agent/context-budget.mjs';
import { compactNativeSession } from '../../agent/context-manager.mjs';
import {
  computeWorkingSetBreakdown,
  extractPagedOutContract,
  createPagedOutRegistry,
} from '../../memory/huanqi/working-set.mjs';

export function isHuanqiRoutePath(pathname) {
  return pathname === '/api/context/vitals' || pathname === '/api/context/huanqi';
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

  if (p === '/api/context/vitals' && req.method === 'GET') {
    const reqSid = String(url.searchParams.get('session') || url.searchParams.get('sessionId') || '').trim();
    let targetSid = reqSid;
    if (!targetSid && store && typeof store.list === 'function') {
      try {
        const ls = store.list();
        if (Array.isArray(ls) && ls.length) targetSid = String(ls[0].id || ls[0].sessionId || '');
      } catch { /* ignore */ }
    }
    const ctxCfg = (config && config.context) || {};
    const wmCfg = (ctxCfg.watermark && typeof ctxCfg.watermark === 'object') ? ctxCfg.watermark : {};
    const warnTh = Number.isFinite(Number(wmCfg.warn)) ? Number(wmCfg.warn) : 0.45;
    const alertTh = Number.isFinite(Number(wmCfg.alert)) ? Number(wmCfg.alert) : 0.60;
    const emergencyTh = Number.isFinite(Number(wmCfg.emergency)) ? Number(wmCfg.emergency) : 0.80;
    const compactTh = Number.isFinite(Number(ctxCfg.compactWatermarkRatio)) ? Number(ctxCfg.compactWatermarkRatio) : 0.72;
    const maxFrames = Number(ctxCfg.maxFrames) || 60;

    const sessionModelCfg = (loop && typeof loop.getSessionModelConfig === 'function' && targetSid)
      ? loop.getSessionModelConfig(targetSid)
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
    let estimatedTokens = 0;
    let source = 'estimated';

    if (targetSid && store) {
      try {
        const frames = typeof store.readAll === 'function'
          ? store.readAll(targetSid)
          : (typeof store.recent === 'function' ? store.recent(targetSid, Math.max(maxFrames, 200)) : []);
        if (Array.isArray(frames)) {
          frameCount = frames.length;
          let startIdx = 0;
          for (let i = frames.length - 1; i >= 0; i--) {
            if (frames[i] && frames[i].type === 'summary') { startIdx = i; break; }
          }
          for (let i = startIdx; i < frames.length; i++) {
            historyTokens += frameTokens(frames[i]);
          }
        }
      } catch { /* ignore */ }
    }

    const liveBudget = targetSid && loop
      ? (typeof loop.getSessionBudget === 'function'
        ? loop.getSessionBudget(targetSid)
        : ((loop.__sessionBudgets instanceof Map && loop.__sessionBudgets.get(targetSid))
          || (loop.__lastBudget && loop.__budgetSession === targetSid ? loop.__lastBudget : null)))
      : null;
    if (liveBudget && Number.isFinite(Number(liveBudget.budgetTokens)) && Number(liveBudget.budgetTokens) > 0) {
      source = 'live-budget';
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
        if (loop && typeof loop.systemPrompt === 'function' && targetSid) {
          const sysText = loop.systemPrompt(targetSid, { tools });
          if (sysText) systemPrefixTokens += estimateTokens(sysText);
        }
      } catch { /* ignore */ }
      try {
        const specs = tools && typeof tools.specs === 'function' ? tools.specs() : [];
        if (Array.isArray(specs) && specs.length > 0) {
          systemPrefixTokens += estimateTokens(JSON.stringify(specs));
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

    const engineSnap = (loop && loop.__sessionEngineSnapshots && targetSid)
      ? loop.__sessionEngineSnapshots.get(targetSid)
      : null;
    const workingSet = (engineSnap && engineSnap.workingSet) || computeWorkingSetBreakdown({
      slotTokens: { persona: systemPrefixTokens, history: historyTokens, input: 0, material: 0 },
      totalTokens: estimatedTokens,
      budgetTokens,
      foldedTools: engineSnap ? engineSnap.foldedTools : {},
      stepMasked: engineSnap ? engineSnap.stepMasked : {},
      cacheHitRatio: engineSnap && engineSnap.usage ? engineSnap.usage.cacheHitRatio : null,
    });
    const pagedOutCount = (loop && loop.__pagedOutRegistry && targetSid)
      ? loop.__pagedOutRegistry.list(targetSid).length
      : 0;

    json(res, 200, {
      ok: true,
      sessionId: targetSid || null,
      model: winInfo.modelId || (llm && llm.model) || (config && config.llm && config.llm.model) || null,
      contextWindowSource,
      source,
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
      cacheHitRatio: engineSnap && engineSnap.usage ? engineSnap.usage.cacheHitRatio : null,
      pagedOutCount,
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
    const ctxCfg = (config && config.context) || {};
    const keepTailFrames = Number.isFinite(Number(body && body.keepTailFrames))
      ? Math.max(2, Math.floor(Number(body.keepTailFrames)))
      : (Number(ctxCfg.keepTailFrames) || 12);
    const rawRatio = body && body.compactRatio !== undefined ? body.compactRatio : (body && body.ratio);
    const compactRatio = Number.isFinite(Number(rawRatio))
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

    let preCompactFrames = [];
    try {
      if (store && typeof store.recent === 'function') {
        const recent = store.recent(sessionId, 200);
        if (Array.isArray(recent) && recent.length > keepTailFrames) {
          preCompactFrames = recent.slice(0, recent.length - keepTailFrames);
        }
      }
    } catch { /* ignore */ }

    const cRes = compactNativeSession({
      store,
      sessionId,
      reason: String((body && body.reason) || 'manual-lung-huanqi').slice(0, 64),
      keepTailFrames,
      ratio: compactRatio,
      compactRatio,
      budgetTokens: effectiveBudgetTokens,
      force: body && body.force !== undefined ? Boolean(body.force) : true,
    });

    let pagedOutRecorded = 0;
    if (cRes && cRes.ok && cRes.compacted && loop) {
      if (!loop.__pagedOutRegistry) loop.__pagedOutRegistry = createPagedOutRegistry();
      const contract = extractPagedOutContract(preCompactFrames, sessionId);
      pagedOutRecorded = loop.__pagedOutRegistry.record(sessionId, contract.pagedOutPtrs);
    }

    json(res, cRes && cRes.ok ? 200 : 400, {
      ok: Boolean(cRes && cRes.ok),
      sessionId,
      pagedOutRecorded,
      ...cRes,
    });
    return true;
  }

  return false;
}

export default { isHuanqiRoutePath, handleHuanqiRoutes };
