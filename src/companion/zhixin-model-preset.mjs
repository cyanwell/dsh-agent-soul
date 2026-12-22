/**
 * AgentSoul v4.3.2 — Companion Native Adapter: Zhixin Model Preset
 *
 * 内置第一方供应商预设：「知心 · Qwen4-A-KF (QEngine 本地/云端)」
 * - 100% 兼容 src/llm/providers.mjs 的 PROVIDER_PRESETS 元数据形状；
 * - 强制默认关闭思考链（enable_thinking: false / disableThinkingCompat: true）；
 * - 256K 上下文窗口（262144 tokens）+ 调优采样参数（temperature: 0.72, top_p: 0.85, repetition_penalty: 1.05）；
 * - 提供单卡 FLASH_KV=vram 部署指引；
 * - 提供干净的 Companion 模式开关（默认关闭，100% 保持原版单用户 AgentSoul 桌面行为）。
 */

export const ZHIXIN_PROVIDER_ID = 'zhixin-qengine';
export const ZHIXIN_CLOUD_PROVIDER_ID = 'zhixin-qengine-cloud';

export const ZHIXIN_SAMPLING_DEFAULTS = Object.freeze({
  temperature: 0.72,
  top_p: 0.85,
  repetition_penalty: 1.05,
});

export const ZHIXIN_REQUEST_DEFAULTS = Object.freeze({
  enable_thinking: false,
  chat_template_kwargs: Object.freeze({ enable_thinking: false }),
  ...ZHIXIN_SAMPLING_DEFAULTS,
});

export const ZHIXIN_SINGLE_CARD_GUIDANCE = Object.freeze({
  engine: 'QEngine',
  kvCacheMode: 'FLASH_KV=vram',
  env: Object.freeze({
    FLASH_KV: 'vram',
    CUDA_VISIBLE_DEVICES: '0',
  }),
  contextWindow: 262144,
  recommendedHardware: 'Single 24GB+ VRAM GPU (e.g. RTX 4090 / A10G / L40S) or quantized local QEngine',
  notes: Object.freeze([
    '启动 QEngine 时设置 FLASH_KV=vram 以在单卡上开启 256K 上下文 KV 驻留显存加速。',
    '知心模型在对话陪伴模式下默认 enable_thinking=false，避免思维链外泄破坏自然口吻并降低首字延迟。',
    '搭配 PromptAssembler 静态前缀（CORE + SELF 骨架）可稳定复用 KV Prefix Cache。',
  ]),
});

export const ZHIXIN_MODELS = Object.freeze([
  Object.freeze({
    id: 'Qwen4-A-KF-zhixin-v3',
    name: '知心 v3 · Qwen4-A-KF (256K)',
    label: '知心 v3 · Qwen4-A-KF (256K)',
    contextWindow: 262144,
    contextWindowSource: 'preset',
    maxTokens: 65536,
    inputModalities: Object.freeze(['text', 'image']),
    supportsVision: true,
    reasoning: Object.freeze({
      efforts: Object.freeze(['low', 'medium', 'high', 'xhigh']),
      defaultEffort: 'off',
    }),
    supportsReasoning: true,
    reasoningEfforts: Object.freeze(['low', 'medium', 'high', 'xhigh']),
    defaultReasoningEffort: 'off',
    enable_thinking: false,
    disableThinkingCompat: false,
    supportsCache: true,
    sampling: ZHIXIN_SAMPLING_DEFAULTS,
  }),
  Object.freeze({
    id: 'Qwen4-A-KF-zhixin-v2',
    name: '知心 v2 · Qwen4-A-KF (256K)',
    label: '知心 v2 · Qwen4-A-KF (256K)',
    contextWindow: 262144,
    contextWindowSource: 'preset',
    maxTokens: 4096,
    inputModalities: Object.freeze(['text']),
    supportsVision: false,
    reasoning: null,
    supportsReasoning: false,
    reasoningEfforts: Object.freeze([]),
    defaultReasoningEffort: 'off',
    enable_thinking: false,
    disableThinkingCompat: true,
    supportsCache: true,
    sampling: ZHIXIN_SAMPLING_DEFAULTS,
  }),
]);

export const ZHIXIN_PROVIDER_PRESET = Object.freeze({
  id: ZHIXIN_PROVIDER_ID,
  name: '知心 · Qwen4-A-KF (QEngine 本地/云端)',
  protocol: 'openai',
  chatCompletionsPath: '/v1/chat/completions',
  baseUrl: 'http://127.0.0.1:8000/v1',
  cloudBaseUrlTemplate: 'https://<your-qengine-endpoint>/v1',
  defaultModel: 'Qwen4-A-KF-zhixin-v3',
  apiKeyRequired: false,
  enable_thinking: false,
  disableThinkingCompat: true,
  sampling: ZHIXIN_SAMPLING_DEFAULTS,
  defaultRequestParams: ZHIXIN_REQUEST_DEFAULTS,
  deployment: ZHIXIN_SINGLE_CARD_GUIDANCE,
  companionModeCompatible: true,
  models: ZHIXIN_MODELS,
});

export const ZHIXIN_PROVIDER_PRESETS = Object.freeze([
  ZHIXIN_PROVIDER_PRESET,
  Object.freeze({
    ...ZHIXIN_PROVIDER_PRESET,
    id: ZHIXIN_CLOUD_PROVIDER_ID,
    name: '知心 · Qwen4-A-KF (QEngine 云端)',
    baseUrl: 'https://qengine.local.placeholder/v1',
    apiKeyRequired: true,
  }),
]);

/**
 * 陪伴模式开关：默认严格关闭（false），确保原版单用户 AgentSoul 桌面行为 100% 不受影响。
 */
export function isCompanionModeEnabled(config = null) {
  if (!config || typeof config !== 'object') return false;
  if (config.companion && typeof config.companion === 'object') {
    return config.companion.enabled === true;
  }
  return config.companionMode === true;
}

/**
 * 解析陪伴运行时配置（仅在显式开启时启用，且不修改原对象）。
 */
export function resolveCompanionRuntimeConfig(config = null) {
  const c = (config && typeof config === 'object' && config.companion && typeof config.companion === 'object')
    ? config.companion
    : {};
  const enabled = isCompanionModeEnabled(config);
  const providerId = typeof c.providerId === 'string' && c.providerId.trim()
    ? c.providerId.trim()
    : ZHIXIN_PROVIDER_ID;
  const model = typeof c.model === 'string' && c.model.trim()
    ? c.model.trim()
    : ZHIXIN_PROVIDER_PRESET.defaultModel;
  const baseUrl = typeof c.baseUrl === 'string' && c.baseUrl.trim()
    ? c.baseUrl.trim()
    : ZHIXIN_PROVIDER_PRESET.baseUrl;

  return {
    enabled,
    mode: enabled ? 'companion' : 'default_single_owner',
    providerId,
    model,
    baseUrl,
    chatCompletionsUrl: `${baseUrl.replace(/\/+$/, '')}/chat/completions`,
    enable_thinking: false,
    sampling: {
      temperature: Number.isFinite(Number(c.temperature)) ? Number(c.temperature) : ZHIXIN_SAMPLING_DEFAULTS.temperature,
      top_p: Number.isFinite(Number(c.top_p)) ? Number(c.top_p) : ZHIXIN_SAMPLING_DEFAULTS.top_p,
      repetition_penalty: Number.isFinite(Number(c.repetition_penalty))
        ? Number(c.repetition_penalty)
        : ZHIXIN_SAMPLING_DEFAULTS.repetition_penalty,
    },
    contextWindow: 262144,
    kvCacheGuidance: ZHIXIN_SINGLE_CARD_GUIDANCE.kvCacheMode,
  };
}

/**
 * 构造 OpenAI 兼容 /v1/chat/completions 请求体，确保默认关闭 thinking 并带入调优采样参数。
 */
export function buildZhixinChatCompletionPayload({
  model = ZHIXIN_PROVIDER_PRESET.defaultModel,
  messages = [],
  stream = true,
  maxTokens = 2048,
  temperature = ZHIXIN_SAMPLING_DEFAULTS.temperature,
  top_p = ZHIXIN_SAMPLING_DEFAULTS.top_p,
  repetition_penalty = ZHIXIN_SAMPLING_DEFAULTS.repetition_penalty,
  enable_thinking = false,
  extra = {},
} = {}) {
  const thinkingFlag = Boolean(enable_thinking);
  return {
    ...extra,
    model,
    messages,
    stream: Boolean(stream),
    max_tokens: Math.max(1, Math.floor(Number(maxTokens) || 2048)),
    temperature,
    top_p,
    repetition_penalty,
    enable_thinking: thinkingFlag,
    chat_template_kwargs: {
      ...(extra && typeof extra.chat_template_kwargs === 'object' ? extra.chat_template_kwargs : {}),
      enable_thinking: thinkingFlag,
    },
  };
}

export function getZhixinPreset(providerId = ZHIXIN_PROVIDER_ID) {
  const norm = String(providerId || '').trim().toLowerCase();
  return ZHIXIN_PROVIDER_PRESETS.find((p) => p.id === norm) || ZHIXIN_PROVIDER_PRESET;
}
