/**
 * AgentSoul v4.3.2 — Companion / Zhixin v0.1 Native Adapter Barrel
 *
 * 零副作用独立包：仅在显式导入并挂载时生效，100% 保持原版单用户 AgentSoul 桌面行为。
 */

export {
  SYNTHETIC_PERSONAS,
  SelfRegistry,
  validateScopeShape,
  createDefaultSelfRegistry,
} from './self-registry.mjs';

export {
  ScopedMemoryStore,
  InMemoryScopedMemory,
  formatEchoEnvelope,
  redactSuppressedText,
} from './scoped-memory.mjs';

export {
  SceneStateMachine,
} from './scene-state.mjs';

export {
  FORBIDDEN_CONTEXT_KEYS,
  CORE_COMPANION_BOUNDARIES,
  sanitizeVisibleContext,
  assembleB0,
  assembleB1,
  assembleCompanionPrompt,
} from './prompt-assembler.mjs';

export {
  ZHIXIN_PROVIDER_ID,
  ZHIXIN_CLOUD_PROVIDER_ID,
  ZHIXIN_SAMPLING_DEFAULTS,
  ZHIXIN_REQUEST_DEFAULTS,
  ZHIXIN_SINGLE_CARD_GUIDANCE,
  ZHIXIN_MODELS,
  ZHIXIN_PROVIDER_PRESET,
  ZHIXIN_PROVIDER_PRESETS,
  isCompanionModeEnabled,
  resolveCompanionRuntimeConfig,
  buildZhixinChatCompletionPayload,
  getZhixinPreset,
} from './zhixin-model-preset.mjs';

export {
  isCompanionRoutePath,
  createCompanionRouter,
} from './http-routes.mjs';
