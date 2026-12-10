// src/llm/context-window.mjs —— 模型有效上下文窗口解析、上游元数据提取、动态预算计算与超长 400 识别（Design §8.1）
//
// 解析优先级（铁律）：
//   1. 用户手动覆盖（providers[pid].models[{id, contextWindow}] / llm.modelWindows / providers[pid].contextWindow / llm.contextWindow）→ source: 'user'
//   2. 上游模型元数据接口自动拉取并缓存的真实窗口（/models、/api/show、Gemini inputTokenLimit 等）→ source: 'upstream'
//   3. 内置已知模型预设表精确匹配 → source: 'preset'
//   4. 上游获取不到且未命中已知预设 → 默认 1M（1,048,576 tokens，source: 'default'）

import { resolveStaticModelInfo } from './providers.mjs';

export const DEFAULT_BUDGET_RATIO = 0.90;
export const DEFAULT_SAFETY_MARGIN = 4096;
export const DEFAULT_FALLBACK_CONTEXT_WINDOW = 1048576; // 上游获取不到时默认 1M
export const MIN_CONTEXT_WINDOW = 2048;
export const MAX_CONTEXT_WINDOW = 10_000_000;

export function validPositiveWindow(val) {
  const n = Number(val);
  if (!Number.isFinite(n) || n < MIN_CONTEXT_WINDOW || n > MAX_CONTEXT_WINDOW) return null;
  return Math.floor(n);
}

function normalizeModelLookupId(id) {
  return String(id || '').replace(/^models\//i, '').trim().toLowerCase();
}

/**
 * 从单个模型元数据对象（OpenAI / OpenRouter / vLLM / LM Studio / Gemini / Anthropic / Ollama）提取有效上下文窗口。
 */
export function extractContextWindowFromModelEntry(entry) {
  if (!entry || typeof entry !== 'object') return null;
  const directCandidates = [
    entry.context_length,
    entry.context_window,
    entry.contextWindow,
    entry.max_context_length,
    entry.max_model_len,
    entry.inputTokenLimit,
    entry.input_token_limit,
    entry.max_input_tokens,
    entry.max_context_tokens,
    entry.n_ctx_train,
    entry.top_provider && entry.top_provider.context_length,
    entry.limits && entry.limits.context,
    entry.architecture && entry.architecture.context_length,
  ];
  for (const c of directCandidates) {
    const w = validPositiveWindow(c);
    if (w) return w;
  }

  // Ollama /api/show：model_info 中的 "<arch>.context_length"
  if (entry.model_info && typeof entry.model_info === 'object') {
    for (const [k, v] of Object.entries(entry.model_info)) {
      if (/(?:^|\.)context_length$/i.test(k)) {
        const w = validPositiveWindow(v);
        if (w) return w;
      }
    }
  }
  // Ollama /api/show：parameters 文本中的 "num_ctx 32768"
  if (typeof entry.parameters === 'string' && entry.parameters) {
    const m = /\bnum_ctx\s+(\d{4,8})\b/i.exec(entry.parameters);
    if (m) {
      const w = validPositiveWindow(m[1]);
      if (w) return w;
    }
  }
  return null;
}

/**
 * 从上游接口响应体（单模型对象或模型列表 { data / models }）中提取指定模型的上下文窗口。
 */
export function extractUpstreamContextWindowFromModelPayload(payload, targetModelId = '') {
  if (!payload || typeof payload !== 'object') return null;
  const list = Array.isArray(payload.data)
    ? payload.data
    : (Array.isArray(payload.models) ? payload.models : (Array.isArray(payload) ? payload : null));

  if (list) {
    const want = normalizeModelLookupId(targetModelId);
    if (!want) return null;
    // 优先精确匹配 id/name/model，再匹配去掉 provider 前缀后的裸名（例如 openrouter 的 "deepseek/deepseek-v4"）
    let looseHit = null;
    for (const item of list) {
      if (!item || typeof item !== 'object') continue;
      const rawId = item.id || item.name || item.model || '';
      const norm = normalizeModelLookupId(rawId);
      if (!norm) continue;
      if (norm === want) {
        const w = extractContextWindowFromModelEntry(item);
        if (w) return w;
      } else if (!looseHit && (norm.endsWith('/' + want) || want.endsWith('/' + norm))) {
        const w = extractContextWindowFromModelEntry(item);
        if (w) looseHit = w;
      }
    }
    return looseHit;
  }

  return extractContextWindowFromModelEntry(payload);
}

function findProviderConfig(llmCfg, providerId) {
  if (!llmCfg || typeof llmCfg !== 'object' || !llmCfg.providers || typeof llmCfg.providers !== 'object') {
    return null;
  }
  const pid = String(providerId || '').trim();
  if (!pid) return null;
  if (Array.isArray(llmCfg.providers)) {
    return llmCfg.providers.find((x) => x && String(x.id || '').trim() === pid) || null;
  }
  return llmCfg.providers[pid] && typeof llmCfg.providers[pid] === 'object' ? llmCfg.providers[pid] : null;
}

function findUserModelWindowOverride(llmCfg, providerId, modelId) {
  if (!llmCfg || typeof llmCfg !== 'object') return null;
  const pid = String(providerId || '').trim();
  const mid = String(modelId || '').trim();

  // 1a. 供应商配置里的 models 数组项：{ id, contextWindow } 与 modelOverrides[mid]
  const prof = findProviderConfig(llmCfg, pid);
  if (prof && prof.modelOverrides && typeof prof.modelOverrides === 'object' && !Array.isArray(prof.modelOverrides) && mid) {
    const ov = prof.modelOverrides[mid];
    if (ov && typeof ov === 'object') {
      const w = validPositiveWindow(ov.contextWindow);
      if (w) return { contextWindow: w, overrideScope: 'provider-model-override' };
    }
  }
  if (prof && Array.isArray(prof.models) && mid) {
    for (const item of prof.models) {
      if (item && typeof item === 'object' && String(item.id || '').trim() === mid) {
        const w = validPositiveWindow(item.contextWindow);
        if (w) return { contextWindow: w, overrideScope: 'provider-model' };
      }
    }
  }

  // 1a-2. 顶层 llm.modelOverrides[mid] / llm.modelOverrides["provider/model"]
  if (llmCfg.modelOverrides && typeof llmCfg.modelOverrides === 'object' && !Array.isArray(llmCfg.modelOverrides) && mid) {
    const composite = pid ? `${pid}/${mid}` : '';
    const ovComp = composite ? llmCfg.modelOverrides[composite] : null;
    if (ovComp && typeof ovComp === 'object') {
      const wComp = validPositiveWindow(ovComp.contextWindow);
      if (wComp) return { contextWindow: wComp, overrideScope: 'llm-model-override' };
    }
    const ovBare = llmCfg.modelOverrides[mid];
    if (ovBare && typeof ovBare === 'object') {
      const wBare = validPositiveWindow(ovBare.contextWindow);
      if (wBare) return { contextWindow: wBare, overrideScope: 'llm-model-override' };
    }
  }

  // 1b. llm.modelWindows 显式映射（支持 "provider/model" 与裸 "model" 两种键）
  if (llmCfg.modelWindows && typeof llmCfg.modelWindows === 'object' && mid) {
    const composite = pid ? `${pid}/${mid}` : '';
    const wComp = composite ? validPositiveWindow(llmCfg.modelWindows[composite]) : null;
    if (wComp) return { contextWindow: wComp, overrideScope: 'model-map' };
    const wBare = validPositiveWindow(llmCfg.modelWindows[mid]);
    if (wBare) return { contextWindow: wBare, overrideScope: 'model-map' };
  }

  // 2a. 供应商级默认窗口覆盖
  if (prof) {
    const wProf = validPositiveWindow(prof.contextWindow);
    if (wProf) return { contextWindow: wProf, overrideScope: 'provider' };
  }

  // 2b. 全局主配置 llm.contextWindow（Web 设置页直配入口；当 providerId 与当前主供应商一致或未指定时生效）
  const activePid = String(llmCfg.provider || '').trim();
  if (!pid || !activePid || pid === activePid) {
    const wTop = validPositiveWindow(llmCfg.contextWindow);
    if (wTop) return { contextWindow: wTop, overrideScope: 'global-llm' };
  }

  return null;
}

/**
 * 解析指定 provider + model 的有效上下文窗口与来源（user > upstream > preset > default(1M)）。
 */
export function resolveEffectiveContextWindow({
  config = null,
  llm = null,
  providerId = '',
  modelId = '',
} = {}) {
  const llmCfg = (config && config.llm && typeof config.llm === 'object')
    ? config.llm
    : (config && typeof config === 'object' && ('provider' in config || 'model' in config || 'providers' in config)
        ? config
        : null);

  const effProvider = String(providerId || (llm && llm.provider) || (llmCfg && llmCfg.provider) || '').trim();
  const effModel = String(modelId || (llm && llm.model) || (llmCfg && llmCfg.model) || '').trim();

  // 1. 用户手动覆盖（优先级最高）
  const userHit = findUserModelWindowOverride(llmCfg, effProvider, effModel);
  if (userHit) {
    return {
      providerId: effProvider,
      modelId: effModel,
      contextWindow: userHit.contextWindow,
      contextWindowSource: 'user',
      overrideScope: userHit.overrideScope,
      warning: null,
    };
  }

  // 2. 上游接口自动拉取的真实窗口（优先于静态预设）
  if (llm && typeof llm.getCachedUpstreamContextWindow === 'function') {
    const upstreamWin = validPositiveWindow(llm.getCachedUpstreamContextWindow(effProvider, effModel));
    if (upstreamWin) {
      return {
        providerId: effProvider,
        modelId: effModel,
        contextWindow: upstreamWin,
        contextWindowSource: 'upstream',
        overrideScope: null,
        warning: null,
      };
    }
  }

  // 3. 委托 LlmClient.resolveModelInfo 或静态预设表（若未命中预设则默认 1M）
  const staticInfo = (llm && typeof llm.resolveModelInfo === 'function')
    ? llm.resolveModelInfo(effProvider, effModel)
    : resolveStaticModelInfo(effProvider, effModel);

  const rawWin = validPositiveWindow(staticInfo && staticInfo.contextWindow) || DEFAULT_FALLBACK_CONTEXT_WINDOW;
  const rawSrc = staticInfo && staticInfo.contextWindowSource;
  const source = (rawSrc === 'user' || rawSrc === 'upstream' || rawSrc === 'preset')
    ? rawSrc
    : 'default';

  // 4. 若未命中显式 llm 覆盖 / 上游 / 已知预设，联动设置窗 context.windowTokens（非默认 1M 时视为用户指定）
  if (source === 'default') {
    const cfgCtxWin = validPositiveWindow(config && config.context && config.context.windowTokens);
    if (cfgCtxWin && cfgCtxWin !== DEFAULT_FALLBACK_CONTEXT_WINDOW) {
      return {
        providerId: effProvider || (staticInfo && staticInfo.provider) || '',
        modelId: effModel || (staticInfo && staticInfo.id) || '',
        contextWindow: cfgCtxWin,
        contextWindowSource: 'user',
        overrideScope: 'context-window',
        warning: null,
      };
    }
  }

  return {
    providerId: effProvider || (staticInfo && staticInfo.provider) || '',
    modelId: effModel || (staticInfo && staticInfo.id) || '',
    contextWindow: source === 'default' ? DEFAULT_FALLBACK_CONTEXT_WINDOW : rawWin,
    contextWindowSource: source,
    overrideScope: null,
    warning: source === 'default'
      ? `未能从上游获取模型（${effModel || 'custom'}）的上下文窗口，已默认按 1M 处理；如实际窗口更小可在设置页手动指定`
      : null,
  };
}

/**
 * 按有效窗口计算实际压缩预算（Design §8.1.1）：
 *   windowBudget = floor(contextWindow * budgetRatio) - maxOutputTokens - safetyMargin
 *   若用户显式设置了 context.maxTokens (>0)，取 min(userMaxTokens, windowBudget)；
 *   否则直接使用 windowBudget（自动贴合当前模型窗口）。
 */
export function computeEffectiveContextBudget({
  contextWindow = DEFAULT_FALLBACK_CONTEXT_WINDOW,
  maxOutputTokens = 4096,
  userMaxTokens = null,
  budgetRatio = DEFAULT_BUDGET_RATIO,
  safetyMargin = undefined,
} = {}) {
  const win = validPositiveWindow(contextWindow) || DEFAULT_FALLBACK_CONTEXT_WINDOW;
  const ratio = Number.isFinite(Number(budgetRatio))
    ? Math.min(0.95, Math.max(0.40, Number(budgetRatio)))
    : DEFAULT_BUDGET_RATIO;
  // 单步实际输出极少吃满 64K，输出预留封顶在 min(15% 窗口, maxOutputTokens, 16K/32K)，避免把 128K 砍到 48K
  const outHardCap = win >= 512000 ? 32768 : 16384;
  const rawOut = Number(maxOutputTokens);
  const outReserve = Number.isFinite(rawOut) && rawOut > 0
    ? Math.min(Math.floor(win * 0.15), Math.min(Math.floor(rawOut), outHardCap))
    : Math.min(Math.floor(win * 0.15), 4096);
  const hasExplicitMargin = safetyMargin !== undefined && safetyMargin !== null && Number.isFinite(Number(safetyMargin)) && Number(safetyMargin) >= 0;
  const margin = hasExplicitMargin
    ? Math.min(Math.floor(win * 0.20), Math.min(DEFAULT_SAFETY_MARGIN, Math.floor(Number(safetyMargin))))
    : Math.min(Math.floor(win * 0.05), DEFAULT_SAFETY_MARGIN);

  const rawBudget = Math.floor(win * ratio) - outReserve - margin;
  // 极小窗口保护（如 8K/16K 本地模型），绝不算成负数或过小不可用值
  const minFloor = Math.min(Math.floor(win * 0.50), 4096);
  const windowBudget = Math.max(minFloor, rawBudget);

  const explicitCap = Number.isFinite(Number(userMaxTokens)) && Number(userMaxTokens) > 0
    ? Math.floor(Number(userMaxTokens))
    : null;

  const budgetTokens = explicitCap !== null ? Math.min(explicitCap, windowBudget) : windowBudget;

  return {
    contextWindow: win,
    windowBudget,
    budgetTokens: Math.max(2000, budgetTokens),
    cappedByUserMaxTokens: explicitCap !== null && explicitCap < windowBudget,
    budgetRatio: ratio,
    outputReserve: outReserve,
    safetyMargin: margin,
  };
}

// ── 三协议上下文超长 400 错误识别（Design §8.1.3） ────────────────────────

const OPENAI_OVERFLOW_RE = /(?:context_length_exceeded|maximum\s+context\s+length|too\s+many\s+tokens|reduce\s+the\s+length\s+of\s+the\s+messages|prompt\s+is\s+too\s+long|input\s+(?:length|tokens?)\s+exceeds?|token\s+limit\s+exceeded|exceeds?\s+(?:the\s+)?(?:model'?s?\s+)?(?:maximum\s+)?context)/i;
const ANTHROPIC_OVERFLOW_RE = /(?:prompt\s+is\s+too\s+long|input\s+(?:is\s+)?too\s+long|exceed(?:s|ed)?\s+(?:the\s+)?maximum\s+(?:allowed\s+)?(?:number\s+of\s+)?tokens|max_tokens.*context|context\s+window\s+exceeded)/i;
const GEMINI_OVERFLOW_RE = /(?:exceeds?\s+the\s+maximum\s+number\s+of\s+tokens|input\s+token\s+count.*exceeds?|token\s+count\s+exceeds|request\s+payload\s+size\s+exceeds|context\s+length\s+exceeded)/i;
const GENERIC_OVERFLOW_RE = /(?:context_length_exceeded|prompt\s+is\s+too\s+long|maximum\s+context\s+length|exceeds?\s+the\s+maximum\s+number\s+of\s+tokens)/i;

/**
 * 严格判定上游错误是否属于「上下文超长 / Token 超限」类错误（供单次强制再压重试使用）。
 * 普通 400（参数错误、非法 tool schema、鉴权 401/403、网络超时）一律返回 false。
 */
export function isContextLengthOverflowError(err, protocol = 'openai') {
  if (!err) return false;
  const status = Number(err.status ?? err.statusCode ?? err.httpStatus ?? 0);
  // 鉴权/权限/404/5xx 等明确不是上下文超长 400
  if (status && status !== 400 && status !== 413 && status !== 422) {
    return false;
  }
  const code = String(err.code || err.type || '').trim();
  const msg = String(err.message || err.body || err || '');
  const combined = `${code} ${msg}`;
  if (!combined.trim()) return false;

  const proto = String(protocol || 'openai').trim().toLowerCase();
  if (proto === 'anthropic') return ANTHROPIC_OVERFLOW_RE.test(combined) || GENERIC_OVERFLOW_RE.test(combined);
  if (proto === 'gemini') return GEMINI_OVERFLOW_RE.test(combined) || GENERIC_OVERFLOW_RE.test(combined);
  return OPENAI_OVERFLOW_RE.test(combined) || GENERIC_OVERFLOW_RE.test(combined);
}
