// 内置 LLM 供应商与模型目录（仅元数据，绝不含密钥）
//
// ★ 用途：
//   1. 为 LlmClient 提供多协议 / 多供应商默认端点与模型能力元数据
//      （inputModalities / reasoning.efforts / contextWindow / maxTokens）；
//   2. 供 /api/llm/providers、设置页与 Aurabot 按模型查能力，
//      避免向不支持的模型发送 reasoning_effort 或图片块。

export const PROTOCOLS = Object.freeze(['openai', 'anthropic', 'gemini']);

export const REASONING_EFFORT_LEVELS = Object.freeze(['off', 'low', 'medium', 'high', 'max']);
export const CUSTOM_REASONING_EFFORT_LEVELS = Object.freeze(['minimal', 'low', 'medium', 'high', 'max', 'xhigh']);
export const VALID_INPUT_MODALITIES = Object.freeze(['text', 'image', 'audio', 'pdf']);
export const DEFAULT_CONTEXT_WINDOW_FALLBACK = 1048576;

/** 归一化思考强度（off | minimal | low | medium | high | max | xhigh），无效值返回空串。 */
export function normalizeReasoningEffort(raw) {
  if (raw === false || raw === 0) return 'off';
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  if (!s) return '';
  if (s === 'none' || s === 'disabled' || s === 'false' || s === '0') return 'off';
  if (REASONING_EFFORT_LEVELS.includes(s) || CUSTOM_REASONING_EFFORT_LEVELS.includes(s)) return s;
  return '';
}

/** 归一化单个模型的自定义配置对象（兼容 string 与结构化对象，严格钳制范围）。 */
export function normalizeModelOverrideEntry(raw, { maxIdLen = 160 } = {}) {
  if (typeof raw === 'string') {
    const id = raw.trim();
    if (!id || id.toLowerCase() === '[object object]') return null;
    if (id.length > maxIdLen || /[\r\n\0]/.test(id)) return { error: '模型名格式不合法或过长' };
    return { id, hasCustomOverride: false };
  }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const id = String(raw.id || raw.model || '').trim();
  if (!id || id.toLowerCase() === '[object object]') return null;
  if (id.length > maxIdLen || /[\r\n\0]/.test(id)) return { error: '模型名格式不合法或过长' };

  const out = { id };
  let hasCustom = false;

  if (typeof raw.label === 'string' && raw.label.trim()) {
    out.label = raw.label.trim().slice(0, 120);
    hasCustom = true;
  } else if (typeof raw.name === 'string' && raw.name.trim() && raw.name.trim() !== id) {
    out.label = raw.name.trim().slice(0, 120);
    hasCustom = true;
  }

  if (Array.isArray(raw.inputModalities)) {
    const mods = [];
    for (const m of raw.inputModalities) {
      const k = String(m == null ? '' : m).trim().toLowerCase();
      if (VALID_INPUT_MODALITIES.includes(k) && !mods.includes(k)) mods.push(k);
    }
    if (!mods.includes('text')) mods.unshift('text');
    out.inputModalities = mods;
    hasCustom = true;
  } else if (typeof raw.supportsVision === 'boolean') {
    out.inputModalities = raw.supportsVision ? ['text', 'image'] : ['text'];
    hasCustom = true;
  }

  if (raw.contextWindow !== undefined && raw.contextWindow !== null && raw.contextWindow !== '') {
    const cw = Math.floor(Number(raw.contextWindow));
    if (Number.isFinite(cw) && cw >= 2048 && cw <= 10485760) {
      out.contextWindow = cw;
      hasCustom = true;
    }
  }

  if (raw.maxTokens !== undefined && raw.maxTokens !== null && raw.maxTokens !== '') {
    const mt = Math.floor(Number(raw.maxTokens));
    if (Number.isFinite(mt) && mt >= 256 && mt <= 1048576) {
      out.maxTokens = mt;
      hasCustom = true;
    }
  }

  if (typeof raw.supportsReasoning === 'boolean') {
    out.supportsReasoning = raw.supportsReasoning;
    hasCustom = true;
  }

  if (Array.isArray(raw.reasoningEfforts)) {
    const effs = [];
    for (const e of raw.reasoningEfforts) {
      const ne = normalizeReasoningEffort(e);
      if (ne && ne !== 'off' && !effs.includes(ne)) effs.push(ne);
    }
    out.reasoningEfforts = effs;
    if (out.supportsReasoning === undefined) out.supportsReasoning = effs.length > 0;
    hasCustom = true;
  } else if (raw.reasoning && typeof raw.reasoning === 'object' && Array.isArray(raw.reasoning.efforts)) {
    const effs = [];
    for (const e of raw.reasoning.efforts) {
      const ne = normalizeReasoningEffort(e);
      if (ne && ne !== 'off' && !effs.includes(ne)) effs.push(ne);
    }
    out.reasoningEfforts = effs;
    if (out.supportsReasoning === undefined) out.supportsReasoning = effs.length > 0;
    hasCustom = true;
  }

  const rawDefEff = raw.defaultReasoningEffort !== undefined
    ? raw.defaultReasoningEffort
    : (raw.reasoning && typeof raw.reasoning === 'object' ? raw.reasoning.defaultEffort : undefined);
  if (rawDefEff !== undefined && rawDefEff !== null && rawDefEff !== '') {
    const defEff = normalizeReasoningEffort(rawDefEff);
    if (defEff) {
      out.defaultReasoningEffort = defEff;
      hasCustom = true;
    }
  }

  if (typeof raw.disableThinkingCompat === 'boolean') {
    out.disableThinkingCompat = raw.disableThinkingCompat;
    hasCustom = true;
  }

  out.hasCustomOverride = hasCustom;
  return out;
}

/** 从上游 /models 单条原始 JSON 提取保守安全的 ModelProfile（未知视觉默认仅 ['text']）。 */
export function extractUpstreamModelProfile(rawItem, providerId = '') {
  if (typeof rawItem === 'string') {
    const clean = rawItem.replace(/^models\//, '').trim();
    if (!clean) return null;
    const base = resolveStaticModelInfo(providerId, clean);
    return {
      id: clean,
      label: base.name || clean,
      inputModalities: Array.isArray(base.inputModalities) && base.inputModalities.length ? [...base.inputModalities] : ['text'],
      supportsVision: Boolean(Array.isArray(base.inputModalities) && base.inputModalities.includes('image')),
      contextWindow: Number(base.contextWindow) || DEFAULT_CONTEXT_WINDOW_FALLBACK,
      contextWindowSource: base.contextWindowSource || 'default',
      maxTokens: Number(base.maxTokens) || 4096,
      supportsReasoning: Boolean(base.supportsReasoning || base.reasoning),
      reasoningEfforts: (base.reasoning && Array.isArray(base.reasoning.efforts) && base.reasoning.efforts.length)
        ? [...base.reasoning.efforts]
        : (base.supportsReasoning ? ['low', 'medium', 'high'] : []),
      defaultReasoningEffort: (base.reasoning && base.reasoning.defaultEffort) || (base.supportsReasoning ? 'medium' : 'off'),
    };
  }
  if (!rawItem || typeof rawItem !== 'object') return null;
  const rawId = String(rawItem.id || rawItem.name || rawItem.model || '').trim();
  const clean = rawId.replace(/^models\//, '').trim();
  if (!clean) return null;
  const base = resolveStaticModelInfo(providerId, clean);

  const pickPosInt = (...vals) => {
    for (const v of vals) {
      const n = Math.floor(Number(v));
      if (Number.isFinite(n) && n >= 256 && n <= 10485760) return n;
    }
    return null;
  };

  const upCtx = pickPosInt(
    rawItem.context_length,
    rawItem.context_window,
    rawItem.max_context_length,
    rawItem.max_model_len,
    rawItem.inputTokenLimit,
    rawItem.input_token_limit,
    rawItem.top_provider && rawItem.top_provider.context_length,
  );
  const upMaxOut = pickPosInt(
    rawItem.max_output_tokens,
    rawItem.max_completion_tokens,
    rawItem.outputTokenLimit,
    rawItem.output_token_limit,
    rawItem.top_provider && rawItem.top_provider.max_completion_tokens,
  );

  let mods = null;
  const rawMods = Array.isArray(rawItem.input_modalities)
    ? rawItem.input_modalities
    : (rawItem.architecture && Array.isArray(rawItem.architecture.input_modalities)
        ? rawItem.architecture.input_modalities
        : (Array.isArray(rawItem.modalities) ? rawItem.modalities : null));
  if (rawMods && rawMods.length) {
    mods = [];
    for (const x of rawMods) {
      const k = String(x || '').trim().toLowerCase();
      if (VALID_INPUT_MODALITIES.includes(k) && !mods.includes(k)) mods.push(k);
    }
    if (!mods.includes('text')) mods.unshift('text');
  } else if (typeof rawItem.architecture?.modality === 'string') {
    const mStr = rawItem.architecture.modality.toLowerCase();
    mods = mStr.includes('image') ? ['text', 'image'] : ['text'];
  } else if (base.contextWindowSource === 'preset' && Array.isArray(base.inputModalities) && base.inputModalities.length) {
    mods = [...base.inputModalities];
  } else {
    // DSH 保守安全原则：上游未明确声明视觉能力时默认 ['text']，由用户按需勾选开启
    mods = ['text'];
  }

  const supportedParams = Array.isArray(rawItem.supported_parameters)
    ? rawItem.supported_parameters.map((x) => String(x || '').toLowerCase())
    : [];
  const upReasoning = supportedParams.includes('reasoning')
    || supportedParams.includes('reasoning_effort')
    || supportedParams.includes('include_reasoning')
    || Boolean(rawItem.supports_reasoning || rawItem.thinking);
  const supportsReasoning = upReasoning || Boolean(base.supportsReasoning || base.reasoning);
  let upEfforts = [];
  if (Array.isArray(rawItem.reasoning_efforts) && rawItem.reasoning_efforts.length) {
    for (const e of rawItem.reasoning_efforts) {
      const ne = normalizeReasoningEffort(e);
      if (ne && ne !== 'off' && !upEfforts.includes(ne)) upEfforts.push(ne);
    }
  }
  const reasoningEfforts = upEfforts.length
    ? upEfforts
    : (
        (base.reasoning && Array.isArray(base.reasoning.efforts) && base.reasoning.efforts.length)
          ? [...base.reasoning.efforts]
          : (supportsReasoning ? ['low', 'medium', 'high'] : [])
      );
  const upDefaultEffort = rawItem.default_reasoning_effort !== undefined && rawItem.default_reasoning_effort !== null && rawItem.default_reasoning_effort !== ''
    ? normalizeReasoningEffort(rawItem.default_reasoning_effort)
    : '';

  const label = String(rawItem.displayName || rawItem.display_name || (rawItem.name && rawItem.name !== rawId ? rawItem.name : '') || base.name || clean).trim();

  return {
    id: clean,
    label,
    inputModalities: mods,
    supportsVision: mods.includes('image'),
    contextWindow: upCtx || Number(base.contextWindow) || DEFAULT_CONTEXT_WINDOW_FALLBACK,
    contextWindowSource: upCtx ? 'upstream' : (base.contextWindowSource || 'default'),
    maxTokens: upMaxOut || Number(base.maxTokens) || 4096,
    supportsReasoning,
    reasoningEfforts,
    defaultReasoningEffort: upDefaultEffort || (base.reasoning && base.reasoning.defaultEffort) || (supportsReasoning ? 'medium' : 'off'),
  };
}

/** 合并「用户逐模型覆写 > 上游探测 > 静态预设 > 保守默认」产出完整模型能力对象。 */
export function mergeModelProfile(baseInfo, userOverride = null, upstreamInfo = null) {
  const base = baseInfo || {};
  const up = upstreamInfo && typeof upstreamInfo === 'object' ? upstreamInfo : null;
  const ov = userOverride && typeof userOverride === 'object' ? userOverride : null;

  // 视觉模态：用户覆写 > 上游明确声明 > 预设静态声明 > 保守 ['text']
  let inputModalities;
  if (ov && Array.isArray(ov.inputModalities) && ov.inputModalities.length) {
    inputModalities = [...ov.inputModalities];
  } else if (up && Array.isArray(up.inputModalities) && up.inputModalities.length) {
    inputModalities = [...up.inputModalities];
  } else if (Array.isArray(base.inputModalities) && base.inputModalities.length) {
    inputModalities = [...base.inputModalities];
  } else {
    inputModalities = ['text'];
  }
  if (!inputModalities.includes('text')) inputModalities.unshift('text');

  let contextWindow = Number(base.contextWindow) || DEFAULT_CONTEXT_WINDOW_FALLBACK;
  let contextWindowSource = base.contextWindowSource || 'default';
  if (up && Number(up.contextWindow) >= 2048) {
    contextWindow = Math.floor(Number(up.contextWindow));
    contextWindowSource = 'upstream';
  }
  if (ov && Number(ov.contextWindow) >= 2048) {
    contextWindow = Math.floor(Number(ov.contextWindow));
    contextWindowSource = 'user';
  }

  let maxTokens = Number(base.maxTokens) || 4096;
  if (up && Number(up.maxTokens) >= 256) maxTokens = Math.floor(Number(up.maxTokens));
  if (ov && Number(ov.maxTokens) >= 256) maxTokens = Math.floor(Number(ov.maxTokens));

  const baseSupportsReasoning = Boolean(base.supportsReasoning || base.reasoning);
  const supportsReasoning = (ov && typeof ov.supportsReasoning === 'boolean')
    ? ov.supportsReasoning
    : ((up && typeof up.supportsReasoning === 'boolean') ? up.supportsReasoning : baseSupportsReasoning);

  let reasoningEfforts;
  if (!supportsReasoning) {
    reasoningEfforts = [];
  } else if (ov && Array.isArray(ov.reasoningEfforts) && ov.reasoningEfforts.length) {
    reasoningEfforts = [...ov.reasoningEfforts];
  } else if (up && Array.isArray(up.reasoningEfforts) && up.reasoningEfforts.length) {
    reasoningEfforts = [...up.reasoningEfforts];
  } else if (base.reasoning && Array.isArray(base.reasoning.efforts) && base.reasoning.efforts.length) {
    reasoningEfforts = [...base.reasoning.efforts];
  } else {
    reasoningEfforts = ['low', 'medium', 'high', 'max'];
  }

  const defaultReasoningEffort = !supportsReasoning
    ? 'off'
    : (
        (ov && ov.defaultReasoningEffort)
        || (up && up.defaultReasoningEffort)
        || (base.reasoning && base.reasoning.defaultEffort)
        || (reasoningEfforts.includes('medium') ? 'medium' : (reasoningEfforts[0] || 'off'))
      );

  const label = (ov && ov.label) || (up && up.label) || base.name || base.id || '';
  const disableThinkingCompat = Boolean(ov && ov.disableThinkingCompat);

  return {
    ...base,
    name: label || base.id || 'custom-model',
    label: label || base.id || 'custom-model',
    inputModalities,
    supportsVision: inputModalities.includes('image'),
    contextWindow,
    contextWindowSource,
    maxTokens,
    supportsReasoning,
    reasoningEfforts,
    defaultReasoningEffort,
    reasoning: supportsReasoning ? { efforts: reasoningEfforts, defaultEffort: defaultReasoningEffort } : null,
    disableThinkingCompat,
    hasCustomOverride: Boolean(ov && ov.hasCustomOverride),
  };
}

export const DEFAULT_BASE = Object.freeze({
  openai: 'https://api.deepseek.com',
  anthropic: 'https://api.deepseek.com/anthropic',
  gemini: 'https://generativelanguage.googleapis.com/v1beta',
});

const DEEPSEEK_MODELS = [
  {
    id: 'deepseek-flash',
    name: 'DeepSeek V4.1 Flash',
    contextWindow: 1048576,
    maxTokens: 32768,
    inputModalities: ['text'],
    reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' },
    supportsReasoning: true,
    supportsCache: true,
  },
  {
    id: 'deepseek-v4-pro',
    name: 'DeepSeek V4 Pro',
    contextWindow: 1048576,
    maxTokens: 32768,
    inputModalities: ['text'],
    reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'high' },
    supportsReasoning: true,
    supportsCache: true,
  },
  {
    id: 'deepseek-chat',
    name: 'DeepSeek Chat (Legacy V3)',
    contextWindow: 131072,
    maxTokens: 8192,
    inputModalities: ['text'],
    reasoning: null,
    supportsReasoning: true,
    supportsCache: true,
  },
  {
    id: 'deepseek-reasoner',
    name: 'DeepSeek Reasoner (Legacy R1)',
    contextWindow: 131072,
    maxTokens: 16384,
    inputModalities: ['text'],
    reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' },
    supportsReasoning: true,
    supportsCache: true,
  },
];

export const PROVIDER_PRESETS = Object.freeze([
  {
    id: 'deepseek-official',
    name: 'DeepSeek 官方',
    protocol: 'openai',
    baseUrl: 'https://api.deepseek.com',
    models: DEEPSEEK_MODELS,
  },
  {
    id: 'deepseek-anthropic',
    name: 'DeepSeek (Anthropic 兼容)',
    protocol: 'anthropic',
    baseUrl: 'https://api.deepseek.com/anthropic',
    models: DEEPSEEK_MODELS,
  },
  {
    id: 'openai',
    name: 'OpenAI 官方',
    protocol: 'openai',
    baseUrl: 'https://api.openai.com/v1',
    models: [
      { id: 'gpt-5.2', name: 'GPT-5.2', contextWindow: 1048576, maxTokens: 32768, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' }, supportsReasoning: true, supportsCache: true },
      { id: 'gpt-5-mini', name: 'GPT-5 Mini', contextWindow: 400000, maxTokens: 16384, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
      { id: 'gpt-4.1', name: 'GPT-4.1', contextWindow: 1047576, maxTokens: 32768, inputModalities: ['text', 'image'], reasoning: null, supportsReasoning: false, supportsCache: true },
      { id: 'gpt-4.1-mini', name: 'GPT-4.1 Mini', contextWindow: 1047576, maxTokens: 16384, inputModalities: ['text', 'image'], reasoning: null, supportsReasoning: false, supportsCache: true },
      { id: 'o4-mini', name: 'o4-mini', contextWindow: 200000, maxTokens: 32768, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' }, supportsReasoning: true, supportsCache: true },
      { id: 'o3-mini', name: 'o3-mini', contextWindow: 200000, maxTokens: 32768, inputModalities: ['text'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' }, supportsReasoning: true, supportsCache: true },
      { id: 'gpt-4o', name: 'GPT-4o (Legacy)', contextWindow: 128000, maxTokens: 16384, inputModalities: ['text', 'image'], reasoning: null, supportsReasoning: false, supportsCache: true },
    ],
  },
  {
    id: 'anthropic',
    name: 'Anthropic Claude',
    protocol: 'anthropic',
    baseUrl: 'https://api.anthropic.com',
    models: [
      { id: 'claude-opus-4-6', name: 'Claude Opus 4.6', contextWindow: 1000000, maxTokens: 32768, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' }, supportsReasoning: true, supportsCache: true },
      { id: 'claude-sonnet-4-6', name: 'Claude Sonnet 4.6', contextWindow: 1000000, maxTokens: 32768, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
      { id: 'claude-sonnet-4-5', name: 'Claude Sonnet 4.5', contextWindow: 200000, maxTokens: 16384, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
      { id: 'claude-haiku-4-5', name: 'Claude Haiku 4.5', contextWindow: 200000, maxTokens: 16384, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
      { id: 'claude-opus-4-1', name: 'Claude Opus 4.1', contextWindow: 200000, maxTokens: 16384, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
    ],
  },
  {
    id: 'gemini',
    name: 'Google Gemini',
    protocol: 'gemini',
    baseUrl: 'https://generativelanguage.googleapis.com/v1beta',
    models: [
      { id: 'gemini-3.5-pro', name: 'Gemini 3.5 Pro', contextWindow: 1048576, maxTokens: 32768, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' }, supportsReasoning: true, supportsCache: true },
      { id: 'gemini-3.0-flash', name: 'Gemini 3.0 Flash', contextWindow: 1048576, maxTokens: 32768, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
      { id: 'gemini-2.5-pro', name: 'Gemini 2.5 Pro', contextWindow: 1048576, maxTokens: 16384, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
      { id: 'gemini-2.5-flash', name: 'Gemini 2.5 Flash', contextWindow: 1048576, maxTokens: 16384, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
    ],
  },
  {
    id: 'openrouter',
    name: 'OpenRouter',
    protocol: 'openai',
    baseUrl: 'https://openrouter.ai/api/v1',
    models: [
      { id: 'deepseek/deepseek-v4.1-flash', name: 'DeepSeek V4.1 Flash (OpenRouter)', contextWindow: 1048576, maxTokens: 32768, inputModalities: ['text'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' }, supportsReasoning: true, supportsCache: true },
      { id: 'anthropic/claude-sonnet-4.6', name: 'Claude Sonnet 4.6 (OpenRouter)', contextWindow: 1000000, maxTokens: 32768, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
      { id: 'google/gemini-3.0-flash', name: 'Gemini 3.0 Flash (OpenRouter)', contextWindow: 1048576, maxTokens: 32768, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
      { id: 'openai/gpt-5.2', name: 'GPT-5.2 (OpenRouter)', contextWindow: 1048576, maxTokens: 32768, inputModalities: ['text', 'image'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' }, supportsReasoning: true, supportsCache: true },
    ],
  },
  {
    id: 'siliconflow',
    name: '硅基流动 SiliconFlow',
    protocol: 'openai',
    baseUrl: 'https://api.siliconflow.cn/v1',
    models: [
      { id: 'deepseek-ai/DeepSeek-V4.1-Flash', name: 'DeepSeek V4.1 Flash', contextWindow: 1048576, maxTokens: 32768, inputModalities: ['text'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' }, supportsReasoning: true, supportsCache: true },
      { id: 'deepseek-ai/DeepSeek-V3', name: 'DeepSeek V3', contextWindow: 65536, maxTokens: 8192, inputModalities: ['text'], reasoning: null, supportsReasoning: false, supportsCache: true },
      { id: 'deepseek-ai/DeepSeek-R1', name: 'DeepSeek R1', contextWindow: 65536, maxTokens: 8192, inputModalities: ['text'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' }, supportsReasoning: true, supportsCache: true },
      { id: 'Qwen/Qwen3-32B', name: 'Qwen3 32B', contextWindow: 131072, maxTokens: 8192, inputModalities: ['text'], reasoning: { efforts: ['low', 'medium', 'high'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
    ],
  },
  {
    id: 'zhipu',
    name: '智谱 GLM',
    protocol: 'openai',
    baseUrl: 'https://open.bigmodel.cn/api/paas/v4',
    models: [
      { id: 'glm-4.7', name: 'GLM-4.7', contextWindow: 200000, maxTokens: 16384, inputModalities: ['text'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' }, supportsReasoning: true, supportsCache: true },
      { id: 'glm-4.6', name: 'GLM-4.6', contextWindow: 200000, maxTokens: 16384, inputModalities: ['text'], reasoning: { efforts: ['low', 'medium', 'high'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
      { id: 'glm-4.5-air', name: 'GLM-4.5 Air', contextWindow: 128000, maxTokens: 8192, inputModalities: ['text'], reasoning: null, supportsReasoning: true, supportsCache: true },
      { id: 'glm-4-plus', name: 'GLM-4 Plus (Legacy)', contextWindow: 128000, maxTokens: 4096, inputModalities: ['text'], reasoning: null, supportsReasoning: false, supportsCache: true },
    ],
  },
  {
    id: 'dashscope',
    name: '阿里百炼 Qwen',
    protocol: 'openai',
    baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    models: [
      { id: 'qwen3-max', name: 'Qwen3 Max', contextWindow: 262144, maxTokens: 16384, inputModalities: ['text'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' }, supportsReasoning: true, supportsCache: true },
      { id: 'qwen3-plus', name: 'Qwen3 Plus', contextWindow: 131072, maxTokens: 16384, inputModalities: ['text'], reasoning: { efforts: ['low', 'medium', 'high'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
      { id: 'qwen3-coder-plus', name: 'Qwen3 Coder Plus', contextWindow: 262144, maxTokens: 16384, inputModalities: ['text'], reasoning: null, supportsReasoning: true, supportsCache: true },
      { id: 'qwen-vl-max', name: 'Qwen VL Max', contextWindow: 131072, maxTokens: 8192, inputModalities: ['text', 'image'], reasoning: null, supportsReasoning: false, supportsCache: true },
    ],
  },
  {
    id: 'moonshot',
    name: '月之暗面 Kimi',
    protocol: 'openai',
    baseUrl: 'https://api.moonshot.cn/v1',
    models: [
      { id: 'kimi-k2', name: 'Kimi K2', contextWindow: 262144, maxTokens: 16384, inputModalities: ['text'], reasoning: null, supportsReasoning: false, supportsCache: true },
      { id: 'kimi-k2-thinking', name: 'Kimi K2 Thinking', contextWindow: 262144, maxTokens: 16384, inputModalities: ['text'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' }, supportsReasoning: true, supportsCache: true },
      { id: 'kimi-latest', name: 'Kimi Latest', contextWindow: 131072, maxTokens: 8192, inputModalities: ['text', 'image'], reasoning: null, supportsReasoning: true, supportsCache: true },
    ],
  },
  {
    id: 'ollama',
    name: 'Ollama 本地模型',
    protocol: 'openai',
    baseUrl: 'http://127.0.0.1:11434/v1',
    models: [
      { id: 'qwen3:14b', name: 'Qwen3 14B (Ollama)', contextWindow: 65536, maxTokens: 8192, inputModalities: ['text'], reasoning: { efforts: ['low', 'medium', 'high'], defaultEffort: 'low' }, supportsReasoning: true, supportsCache: true },
      { id: 'deepseek-r1:14b', name: 'DeepSeek R1 14B (Ollama)', contextWindow: 32768, maxTokens: 8192, inputModalities: ['text'], reasoning: { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' }, supportsReasoning: true, supportsCache: true },
      { id: 'qwen2.5:14b', name: 'Qwen 2.5 14B (Ollama)', contextWindow: 32768, maxTokens: 4096, inputModalities: ['text'], reasoning: null, supportsReasoning: false, supportsCache: true },
      { id: 'llama3.3', name: 'Llama 3.3 (Ollama)', contextWindow: 131072, maxTokens: 4096, inputModalities: ['text'], reasoning: null, supportsReasoning: false, supportsCache: true },
    ],
  },
  // ★ 2026-12-02：LM Studio（本机 OpenAI 兼容服务，默认端口 1234，不需要 key）。
  //   模型名要填 LM Studio 里「已加载」的那个标识；这里给一个常见的占位，设置页可改。
  {
    id: 'lmstudio',
    name: 'LM Studio 本地模型',
    protocol: 'openai',
    baseUrl: 'http://127.0.0.1:1234/v1',
    models: [
      { id: 'qwen3-8b', name: 'Qwen3 8B (LM Studio)', contextWindow: 65536, maxTokens: 8192, inputModalities: ['text'], reasoning: null, supportsReasoning: true, supportsCache: true },
    ],
  },
  // ★ vLLM / 本地 OpenAI 兼容推理服务（默认 8000 端口，免 key）
  {
    id: 'vllm',
    name: 'vLLM 本地模型',
    protocol: 'openai',
    baseUrl: 'http://127.0.0.1:8000/v1',
    models: [
      { id: 'Qwen/Qwen3-8B', name: 'Qwen3 8B (vLLM)', contextWindow: 65536, maxTokens: 8192, inputModalities: ['text'], reasoning: null, supportsReasoning: true, supportsCache: true },
    ],
  },
]);

const PRESET_INDEX = new Map(PROVIDER_PRESETS.map((p) => [p.id, p]));
const PRESET_ALIAS = new Map([
  ['deepseek', 'deepseek-official'],
  ['google', 'gemini'],
  ['google-gemini', 'gemini'],
  ['claude', 'anthropic'],
  ['qwen', 'dashscope'],
  ['kimi', 'moonshot'],
  ['lm-studio', 'lmstudio'],
]);

/** 按 id 或常见别名查找内置供应商预设；找不到返回 null。 */
export function resolveProviderPreset(providerId) {
  const key = String(providerId || '').trim().toLowerCase();
  if (!key) return null;
  const canonical = PRESET_ALIAS.get(key) || key;
  return PRESET_INDEX.get(canonical) || null;
}

function resolveDeepSeekV4FriendlyName(modelId) {
  const raw = String(modelId || '').trim();
  if (!raw) return '';
  const tail = raw.includes('/') ? raw.slice(raw.lastIndexOf('/') + 1) : raw;
  const low = tail.toLowerCase();
  if (/^deepseek[-_ ]?flash$/i.test(low)) return 'DeepSeek V4.1 Flash';
  const m = /^deepseek[-_ ]?v(4(?:\.\d+)?)(?:[-_ ]?(flash|pro|lite|chat|reasoner|thinking))?(?:[-_ ]?(.+))?$/i.exec(low);
  if (!m) return '';
  const ver = m[1];
  const variant = m[2] ? (m[2][0].toUpperCase() + m[2].slice(1).toLowerCase()) : '';
  const extra = m[3] ? m[3].trim() : '';
  const parts = ['DeepSeek', 'V' + ver];
  if (variant) parts.push(variant);
  if (extra) parts.push(extra);
  return parts.join(' ');
}

/** 推断已知模型的能力元数据；对于未收录的自定义模型返回保守默认值（不猜图片或思考强度支持）。 */
export function resolveStaticModelInfo(providerId, modelId) {
  const mKey = String(modelId || '').trim();
  const preset = resolveProviderPreset(providerId);
  if (preset && mKey) {
    const exact = preset.models.find((m) => m.id === mKey);
    if (exact) {
      return {
        provider: preset.id,
        ...exact,
        contextWindowSource: 'preset',
        supportsReasoning: exact.supportsReasoning !== undefined ? Boolean(exact.supportsReasoning) : Boolean(exact.reasoning),
        supportsCache: exact.supportsCache !== undefined ? Boolean(exact.supportsCache) : true,
      };
    }
  }
  if (mKey) {
    for (const p of PROVIDER_PRESETS) {
      const hit = p.models.find((m) => m.id === mKey);
      if (hit) {
        return {
          provider: providerId || p.id,
          ...hit,
          contextWindowSource: 'preset',
          supportsReasoning: hit.supportsReasoning !== undefined ? Boolean(hit.supportsReasoning) : Boolean(hit.reasoning),
          supportsCache: hit.supportsCache !== undefined ? Boolean(hit.supportsCache) : true,
        };
      }
    }
  }
  // 未知自定义模型：按名称关键词仅给出安全启发式（vision 留空 null = 默认保守 ['text']，由用户勾选开启）
  const low = mKey.toLowerCase();
  // 知心系列（Qwen4-A-KF / zhixin-v3*）内置静态能力档案：原生视觉 + 四挡可切换思考（默认 off，-thinking 默认 high）
  if (/^(?:zhixin[-_]?v[23](?:[-_].+)?|qwen4[-_]?a[-_]?kf[-_]?zhixin(?:[-_].+)?)$/i.test(low)) {
    const isV2 = /zhixin[-_]?v2/i.test(low);
    const isThinking = /thinking/i.test(low);
    const ctx = /(?:350k|ultra)/i.test(low) ? 358400 : (/256k/i.test(low) ? 262144 : 307200);
    return {
      provider: String(providerId || 'qwen4'),
      id: mKey,
      name: mKey,
      contextWindow: ctx,
      contextWindowSource: 'preset',
      maxTokens: isV2 ? 4096 : 65536,
      inputModalities: isV2 ? ['text'] : ['text', 'image'],
      reasoning: isV2 ? null : { efforts: ['low', 'medium', 'high', 'xhigh'], defaultEffort: isThinking ? 'high' : 'off' },
      supportsReasoning: !isV2,
      supportsCache: true,
    };
  }
  const isDeepSeekV4 = /deepseek[-_/]?(?:v4|flash)/i.test(low);
  const deepSeekV4Name = isDeepSeekV4 ? resolveDeepSeekV4FriendlyName(mKey) : '';
  const visionGuess = /claude-3|claude-(?:sonnet|opus|haiku)-4|gemini|gpt-4o|gpt-4\.1|gpt-5|qwen4|qwen.*vl|glm-4v/i.test(low) ? ['text', 'image'] : null;
  const reasoningGuess = /(?:reasoner|r1|o1|o3|o4|thinking|claude-3-7|claude-(?:sonnet|opus|haiku)-4|gemini-(?:2\.5|3)|deepseek-(?:chat|flash|v4)|gpt-5|qwen[34]|glm-4\.[567])/i.test(low);
  const cacheGuess = /(?:deepseek|claude|gpt-4|gpt-5|o1|o3|o4|gemini|kimi|qwen|glm)/i.test(low);
  return {
    provider: String(providerId || 'custom'),
    id: mKey,
    name: deepSeekV4Name || mKey || 'custom-model',
    contextWindow: DEFAULT_CONTEXT_WINDOW_FALLBACK,
    contextWindowSource: isDeepSeekV4 ? 'preset' : 'default',
    maxTokens: isDeepSeekV4 ? 32768 : 4096,
    inputModalities: visionGuess,
    reasoning: isDeepSeekV4 ? { efforts: ['low', 'medium', 'high', 'max'], defaultEffort: 'medium' } : null,
    supportsReasoning: isDeepSeekV4 || reasoningGuess,
    supportsCache: isDeepSeekV4 || cacheGuess,
  };
}

function isLocalKeylessEndpoint(providerId, baseUrl) {
  const raw = String(baseUrl || '').trim();
  if (!raw) return false;
  let host = '';
  try { host = new URL(raw).hostname.replace(/^\[|\]$/g, '').toLowerCase(); } catch { return false; }
  if (host === 'localhost' || host === '::1' || /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(host)) return true;
  const pid = String(providerId || '').trim().toLowerCase();
  return pid === 'ollama' || pid === 'lmstudio' || pid === 'lm-studio' || pid === 'vllm' || pid === 'local';
}

/**
 * 列出供前端对话台与 Harness 动态切换的可选模型目录（绝不回显任何 apiKey / token）。
 *
 * 兼容接收完整 config ({ llm: {...} }) 或直接接收 llm 配置对象。
 */
export function listSelectableModels(config = {}, opts = {}) {
  const llm = (config && config.llm && typeof config.llm === 'object')
    ? config.llm
    : (config && typeof config === 'object' ? config : {});
  const includeUnconfigured = opts && opts.includeUnconfigured !== undefined ? Boolean(opts.includeUnconfigured) : true;

  const activeProtocol = String(llm.protocol || 'openai').trim().toLowerCase() || 'openai';
  const activeProvider = String(
    llm.provider
    || (activeProtocol === 'anthropic' ? 'anthropic' : (activeProtocol === 'gemini' ? 'gemini' : 'deepseek-official'))
  ).trim();
  const activeModel = String(llm.model || 'deepseek-chat').trim();

  const providerMap = new Map();
  const registerProfile = (rawId, spec, isPrimary = false) => {
    const id = String(rawId || (spec && spec.provider) || '').trim();
    if (!id) return;
    const preset = resolveProviderPreset(id);
    const protocol = String((spec && spec.protocol) || (preset && preset.protocol) || 'openai').trim().toLowerCase();
    const baseUrl = String((spec && spec.baseUrl) || (preset && preset.baseUrl) || DEFAULT_BASE[protocol] || DEFAULT_BASE.openai).trim();
    const hasKey = Boolean(
      (spec && typeof spec.apiKey === 'string' && spec.apiKey.trim())
      || (spec && typeof spec.apiKeyRef === 'string' && spec.apiKeyRef.trim())
      || (isPrimary && (llm.apiKey || llm.apiKeyRef))
    );
    const enabled = !spec || spec.enabled !== false;
    const configured = enabled && Boolean(baseUrl) && (hasKey || isLocalKeylessEndpoint(id, baseUrl));
    const modelIds = [];
    const modelOverrides = {};
    const pushModel = (m) => {
      const parsed = normalizeModelOverrideEntry(m);
      if (!parsed || parsed.error || !parsed.id) return;
      if (!modelIds.includes(parsed.id)) modelIds.push(parsed.id);
      if (parsed.hasCustomOverride) {
        modelOverrides[parsed.id] = { ...(modelOverrides[parsed.id] || {}), ...parsed };
      }
    };
    if (spec && (spec.model || spec.defaultModel)) pushModel(spec.model || spec.defaultModel);
    if (spec && Array.isArray(spec.models)) spec.models.forEach(pushModel);
    if (spec && spec.modelOverrides && typeof spec.modelOverrides === 'object' && !Array.isArray(spec.modelOverrides)) {
      for (const [mid, ov] of Object.entries(spec.modelOverrides)) {
        if (!ov || typeof ov !== 'object') continue;
        pushModel({ ...ov, id: ov.id || mid });
      }
    }
    if (preset && Array.isArray(preset.models)) preset.models.forEach((m) => pushModel(m.id));

    providerMap.set(id, {
      id,
      name: String((spec && (spec.providerName || spec.name)) || (preset && preset.name) || id),
      protocol,
      baseUrl,
      enabled,
      configured,
      models: modelIds,
      modelOverrides,
      defaultModel: String((spec && (spec.model || spec.defaultModel)) || modelIds[0] || ''),
    });
  };

  registerProfile(activeProvider, {
    provider: activeProvider,
    providerName: llm.providerName,
    protocol: activeProtocol,
    baseUrl: llm.baseUrl,
    apiKey: llm.apiKey,
    apiKeyRef: llm.apiKeyRef,
    model: activeModel,
    models: llm.models,
    enabled: true,
  }, true);

  if (llm.providers && typeof llm.providers === 'object') {
    const entries = Array.isArray(llm.providers)
      ? llm.providers.filter((x) => x && x.id).map((x) => [x.id, x])
      : Object.entries(llm.providers);
    for (const [id, spec] of entries) {
      if (!spec || typeof spec !== 'object') continue;
      registerProfile(id, spec, id === activeProvider);
    }
  }

  if (includeUnconfigured) {
    for (const preset of PROVIDER_PRESETS) {
      if (providerMap.has(preset.id)) continue;
      registerProfile(preset.id, {
        provider: preset.id,
        providerName: preset.name,
        protocol: preset.protocol,
        baseUrl: preset.baseUrl,
        models: preset.models.map((m) => m.id),
        enabled: true,
      }, false);
    }
  }

  const out = [];
  const seen = new Set();
  for (const prof of providerMap.values()) {
    if (!prof.enabled) continue;
    if (!includeUnconfigured && !prof.configured) continue;
    for (const modelId of prof.models) {
      const key = prof.id + '/' + modelId;
      if (seen.has(key)) continue;
      seen.add(key);
      const staticInfo = resolveStaticModelInfo(prof.id, modelId);
      const userOv = (prof.modelOverrides && prof.modelOverrides[modelId]) || null;
      const info = mergeModelProfile(staticInfo, userOv, null);
      const supportsReasoning = Boolean(info.supportsReasoning);
      const effortsOut = supportsReasoning
        ? (Array.isArray(info.reasoningEfforts) && info.reasoningEfforts.length ? ['off', ...info.reasoningEfforts.filter((e) => e !== 'off')] : [...REASONING_EFFORT_LEVELS])
        : ['off'];
      out.push({
        id: key,
        provider: prof.id,
        providerName: prof.name,
        protocol: prof.protocol,
        model: modelId,
        name: info.label || modelId,
        label: info.label || modelId,
        configured: prof.configured,
        active: prof.id === activeProvider && modelId === activeModel,
        supportsReasoning,
        reasoningEfforts: effortsOut,
        defaultReasoningEffort: info.defaultReasoningEffort || (supportsReasoning ? 'medium' : 'off'),
        supportsCache: Boolean(info.supportsCache),
        supportsVision: Boolean(info.supportsVision),
        contextWindow: Number(info.contextWindow) || DEFAULT_CONTEXT_WINDOW_FALLBACK,
        contextWindowSource: info.contextWindowSource || 'default',
        maxTokens: Number(info.maxTokens) || 4096,
        inputModalities: info.inputModalities || ['text'],
        disableThinkingCompat: Boolean(info.disableThinkingCompat),
        hasCustomOverride: Boolean(info.hasCustomOverride),
      });
    }
  }

  // 当前激活模型置顶，其次已配置供应商，最后未配置预设
  out.sort((a, b) => {
    if (a.active !== b.active) return a.active ? -1 : 1;
    if (a.configured !== b.configured) return a.configured ? -1 : 1;
    return 0;
  });

  return out;
}
