// src/companion/profile.mjs —— 独立常驻陪伴桌宠后端配置档、独立轻量人格与 v41f/DeepSeek 短回复适配
//
// ★ 核心设计原则：
//   1. 独立轻量人格（默认 personaMode = 'custom'）：不沿用主会话完整 SELF / IDENTITY.md，
//      由用户自行填写精简人格设定（<dataDir>/companion-persona.md），简化行为逻辑并维持最基本身份一致性；
//      同时提供可选 'inherit-main' 供需要沿用主会话完整人格的用户显式切换。
//   2. 面向 v41f / DeepSeek 五重短回复控制：
//      · 独立陪伴会话与静态冻结 Slot ② 行为协议（含授权不完整回答、禁复述、禁 Markdown、4 组极简 Few-shot）；
//      · 思考强度与 max_tokens 联动防截空（支持关思考时设紧额度，强制思考模型自动抬升安全保底额度）；
//      · 工具面默认裁剪为 none（或只读记忆工具），避免 75+ 工程工具诱发分析模式；
//      · 动态心情仅走 <runtime_tail> 包尾，100% 保护 95–99% Prompt Prefix Cache。

import fs from 'node:fs';
import path from 'node:path';
import { normalizeReasoningEffort } from '../llm/providers.mjs';
import { COMPANION_ACTIONS } from './reply-parser.mjs';
import { normalizeAsrEngine, normalizeAsrLanguage, sanitizeAsrEndpoint } from './asr.mjs';

export const COMPANION_PERSONA_MODES = Object.freeze(['custom', 'inherit-main']);
export const COMPANION_BRAIN_MODES = Object.freeze(['route_a', 'route_b']);
export const COMPANION_LENGTH_PRESETS = Object.freeze({
  compact: Object.freeze({ id: 'compact', label: '极简', maxTokens: 160, charHint: '10~35 字' }),
  normal: Object.freeze({ id: 'normal', label: '日常', maxTokens: 240, charHint: '15~65 字' }),
  free: Object.freeze({ id: 'free', label: '舒展', maxTokens: 512, charHint: '20~120 字' }),
});
export const COMPANION_TOOL_POLICIES = Object.freeze(['none', 'memory-readonly', 'delegate-only']);
export const DELEGATE_TOOL_NAME = 'delegate_to_backend';
export const DELEGATE_EMOTIONS = Object.freeze([
  'neutral',
  'happy',
  'tease',
  'warm',
  'think',
  'curious',
  'shock',
  'shy',
  'pout',
  'sleepy',
]);
export const DELEGATE_EMOTION_TO_ACTION = Object.freeze({
  neutral: 'idle',
  happy: 'happy',
  tease: 'happy',
  warm: 'happy',
  think: 'think',
  curious: 'focus',
  shock: 'alert',
  shy: 'shy',
  pout: 'alert',
  sleepy: 'sleepy',
});
export const DEFAULT_DELEGATE_TOOL_DESCRIPTION = [
  '当且仅当用户请求需要后台代理执行重活时调用本工具转交后台；日常闲聊、情绪互动、B站/游戏杂谈、安慰夸奖或简单寒暄严禁调用。',
  '【必须调用的场景】查看或修改本地文件/代码/配置/日志、执行命令/测试/构建、排查报错原因、联网搜索或深度长资料整理、跨多步深度分析或记忆深查。',
  '【严禁调用的场景】普通聊天接梗、打招呼、晚安、吐槽日常、聊动漫/游戏/B站感受、未要求实际动手查改文件的口头提及（例如只随口说“今天写代码好累”）。',
].join('\n');
export const COMPANION_DELEGATE_MIN_MAX_TOKENS = 220;
export const COMPANION_WATCH_LLM_MODES = Object.freeze(['off', 'low', 'active']);
export const COMPANION_DESKTOP_PACES = Object.freeze(['quiet', 'normal', 'chatty']);
export const COMPANION_THINKING_SAFE_MAX_TOKENS = 1024;
export const COMPANION_PERSONA_MAX_CHARS = 8000;

export const COMPANION_READONLY_MEMORY_TOOLS = Object.freeze(new Set([
  'soul_echo_search',
  'soul_echo_open',
  'soul_ledger',
]));

export const DEFAULT_MINIMAL_COMPANION_PERSONA =
  '你是常驻在用户桌面角落的陪伴角色。语气自然亲切、简短随和，像熟悉的朋友或伴侣随口搭话，不端着、不说教、不自称 AI 助手。';

const COMPANION_PREFS_FILENAME = 'companion-prefs.json';
const COMPANION_PERSONA_FILENAME = 'companion-persona.md';

export function resolveCompanionDataDir(config) {
  const dir = (config && typeof config.dataDir === 'string' && config.dataDir.trim())
    ? config.dataDir.trim()
    : (process.env.AGENT_SOUL_DATA || 'data');
  return path.resolve(dir);
}

export function resolveCompanionPrefsPath(config) {
  return path.join(resolveCompanionDataDir(config), COMPANION_PREFS_FILENAME);
}

export function resolveCompanionPersonaPath(config) {
  const dataDir = resolveCompanionDataDir(config);
  const customRel = config && config.companion && typeof config.companion.personaFile === 'string'
    ? config.companion.personaFile.trim()
    : '';
  if (customRel && !path.isAbsolute(customRel) && !customRel.includes('..')) {
    return path.join(dataDir, customRel);
  }
  return path.join(dataDir, COMPANION_PERSONA_FILENAME);
}

export function normalizePersonaMode(raw) {
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  if (s === 'inherit-main' || s === 'inherit' || s === 'main') return 'inherit-main';
  return 'custom';
}

export function normalizeLengthPreset(raw) {
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  if (Object.prototype.hasOwnProperty.call(COMPANION_LENGTH_PRESETS, s)) return s;
  return 'normal';
}

export function normalizeBrainMode(raw) {
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  if (s === 'route_b' || s === 'focus' || s === 'attach') return 'route_b';
  return 'route_a';
}

export function sanitizeBoundSessionId(raw) {
  if (raw === null || raw === undefined) return null;
  const s = String(raw).replace(/[\x00-\x1f\x7f]/g, '').trim().slice(0, 120);
  return s || null;
}

export function normalizeToolPolicy(raw) {
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  if (s === 'delegate-only' || s === 'delegate' || s === 'delegate_only') return 'delegate-only';
  if (s === 'memory-readonly' || s === 'memory' || s === 'readonly') return 'memory-readonly';
  return 'none';
}

export function normalizeDelegateEmotion(raw, fallback = 'think') {
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  if (DELEGATE_EMOTIONS.includes(s)) return s;
  return DELEGATE_EMOTIONS.includes(fallback) ? fallback : 'think';
}

export function mapDelegateEmotionToAction(rawEmotion) {
  const emotion = normalizeDelegateEmotion(rawEmotion, 'think');
  const action = DELEGATE_EMOTION_TO_ACTION[emotion] || 'think';
  return {
    emotion,
    action,
    shy: emotion === 'shy',
  };
}

/** 构造路线 A 唯一工具定义（仅含 reply_to_user 与 emotion，严禁包含 task_description）。 */
export function buildDelegateOnlyToolSpec({ description = DEFAULT_DELEGATE_TOOL_DESCRIPTION } = {}) {
  const desc = typeof description === 'string' && description.trim()
    ? description
    : DEFAULT_DELEGATE_TOOL_DESCRIPTION;
  return {
    function: {
      description: desc,
      name: DELEGATE_TOOL_NAME,
      parameters: {
        additionalProperties: false,
        properties: {
          emotion: {
            description: '此刻角色的情绪表情（从 10 类基础情绪中选 1 个）。',
            enum: [...DELEGATE_EMOTIONS],
            type: 'string',
          },
          reply_to_user: {
            description: '给用户看的简短口语第一反应（1句以内，自然安抚/接话并告知正在处理，不要分析技术细节也不要复述任务）。',
            type: 'string',
          },
        },
        required: ['reply_to_user', 'emotion'],
        type: 'object',
      },
    },
    type: 'function',
  };
}

export function normalizeWatchLlmMode(raw) {
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  if (s === 'off' || s === 'none' || s === 'silent') return 'off';
  if (s === 'active' || s === 'high' || s === 'chatty') return 'active';
  return 'low';
}

function clampInt(val, min, max, fallback) {
  const n = Number(val);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, Math.round(n)));
}

export function normalizeDesktopPace(raw) {
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  if (s === 'quiet' || s === 'low' || s === 'slow') return 'quiet';
  if (s === 'chatty' || s === 'high' || s === 'fast') return 'chatty';
  return 'normal';
}

export function normalizeDesktopWatchPrefs(raw) {
  const src = raw && typeof raw === 'object' ? raw : {};
  return {
    enabled: src.enabled !== false,
    chatterEnabled: src.chatterEnabled !== false,
    pace: normalizeDesktopPace(src.pace),
    biliEnrich: src.biliEnrich !== false,
    mediaProbe: src.mediaProbe !== false,
    hostIdleGraceSec: clampInt(src.hostIdleGraceSec, 5, 300, 30),
    minStableSec: clampInt(src.minStableSec, 15, 900, 120),
  };
}

export function normalizeWatchPrefs(raw) {
  const src = raw && typeof raw === 'object' ? raw : {};
  return {
    enabled: src.enabled !== false,
    llmMode: normalizeWatchLlmMode(src.llmMode),
    minTurnSec: clampInt(src.minTurnSec, 0, 300, 10),
    deepThinkSec: clampInt(src.deepThinkSec, 5, 180, 15),
    highFreqTools: clampInt(src.highFreqTools, 2, 30, 5),
    cooldownSec: clampInt(src.cooldownSec, 10, 600, 60),
    includeFederation: src.includeFederation !== false,
    includeSubtask: src.includeSubtask === true,
    desktop: normalizeDesktopWatchPrefs(src.desktop),
  };
}

export function sanitizeBusSourceId(raw) {
  const s = String(raw == null ? '' : raw)
    .replace(/[\x00-\x1f\x7f]/g, '')
    .trim()
    .slice(0, 48);
  if (!s) return '';
  return s.replace(/[^a-zA-Z0-9._:/-]/g, '_');
}

export function normalizeBusPrefs(raw) {
  const src = raw && typeof raw === 'object' ? raw : {};
  const muted = [];
  const seen = new Set();
  if (Array.isArray(src.mutedSources)) {
    for (const item of src.mutedSources) {
      const clean = sanitizeBusSourceId(item).toLowerCase();
      if (!clean || seen.has(clean)) continue;
      seen.add(clean);
      muted.push(clean);
      if (muted.length >= 64) break;
    }
  }
  return {
    enabled: src.enabled !== false,
    allowLlm: src.allowLlm !== false,
    allowDelegate: src.allowDelegate === true,
    emitCooldownSec: clampInt(src.emitCooldownSec, 1, 300, 10),
    askCooldownSec: clampInt(src.askCooldownSec, 5, 600, 60),
    globalAskCooldownSec: clampInt(src.globalAskCooldownSec, 3, 300, 15),
    mutedSources: muted,
  };
}

function readJsonSafe(file) {
  try {
    if (!fs.existsSync(file)) return null;
    const raw = fs.readFileSync(file, 'utf8');
    const obj = JSON.parse(raw);
    return obj && typeof obj === 'object' && !Array.isArray(obj) ? obj : null;
  } catch {
    return null;
  }
}

function writeAtomicText(file, content) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = file + '.tmp.' + process.pid + '.' + Date.now();
  fs.writeFileSync(tmp, content, 'utf8');
  fs.renameSync(tmp, file);
}

/** 读取已持久化的桌宠偏好（与 config.companion 合并，绝不改写主 config.json）。 */
export function loadCompanionPrefs(config) {
  const baseCfg = (config && config.companion && typeof config.companion === 'object') ? config.companion : {};
  const disk = readJsonSafe(resolveCompanionPrefsPath(config)) || {};
  const merged = { ...baseCfg, ...disk };
  const modelOv = merged.modelOverride && typeof merged.modelOverride === 'object'
    ? {
        provider: String(merged.modelOverride.provider || '').trim(),
        model: String(merged.modelOverride.model || '').trim(),
        reasoningEffort: merged.modelOverride.reasoningEffort
          ? normalizeReasoningEffort(merged.modelOverride.reasoningEffort)
          : '',
      }
    : null;

  const rawAsr = merged.asr && typeof merged.asr === 'object' ? merged.asr : {};
  const asr = {
    engine: normalizeAsrEngine(rawAsr.engine),
    language: normalizeAsrLanguage(rawAsr.language),
    endpoint: sanitizeAsrEndpoint(rawAsr.endpoint),
    model: String(rawAsr.model || 'FunAudioLLM/SenseVoiceSmall').trim().slice(0, 120) || 'FunAudioLLM/SenseVoiceSmall',
  };
  const watch = normalizeWatchPrefs(merged.watch);
  const bus = normalizeBusPrefs(merged.bus);

  const rawToolPolicy = typeof merged.toolPolicy === 'string' ? merged.toolPolicy.trim().toLowerCase() : '';
  const toolPolicyExplicit = merged.toolPolicyExplicit === true
    || (rawToolPolicy !== '' && rawToolPolicy !== 'none');

  return {
    personaMode: normalizePersonaMode(merged.personaMode),
    brainMode: normalizeBrainMode(merged.brainMode),
    boundSessionId: sanitizeBoundSessionId(merged.boundSessionId),
    lengthPreset: normalizeLengthPreset(merged.lengthPreset),
    toolPolicy: normalizeToolPolicy(merged.toolPolicy),
    toolPolicyExplicit,
    enableActionTag: merged.enableActionTag !== false,
    enableMood: merged.enableMood === true,
    temperature: Number.isFinite(Number(merged.temperature))
      ? Math.max(0, Math.min(1.5, Number(merged.temperature)))
      : 0.8,
    modelOverride: (modelOv && (modelOv.provider || modelOv.model || modelOv.reasoningEffort)) ? modelOv : null,
    asr,
    watch,
    bus,
  };
}

/** 原子保存桌宠偏好至 <dataDir>/companion-prefs.json（绝不保存任何 API Key 明文）。 */
export function saveCompanionPrefs(config, patch = {}) {
  const cur = loadCompanionPrefs(config);
  const next = {
    ...cur,
    asr: { ...(cur.asr || {}) },
    watch: { ...(cur.watch || {}) },
    bus: normalizeBusPrefs(cur.bus),
  };
  if (patch.personaMode !== undefined) next.personaMode = normalizePersonaMode(patch.personaMode);
  if (patch.brainMode !== undefined) next.brainMode = normalizeBrainMode(patch.brainMode);
  if (patch.boundSessionId !== undefined) next.boundSessionId = sanitizeBoundSessionId(patch.boundSessionId);
  if (patch.lengthPreset !== undefined) next.lengthPreset = normalizeLengthPreset(patch.lengthPreset);
  if (patch.toolPolicy !== undefined) {
    next.toolPolicy = normalizeToolPolicy(patch.toolPolicy);
    next.toolPolicyExplicit = true;
  }
  if (patch.enableActionTag !== undefined) next.enableActionTag = Boolean(patch.enableActionTag);
  if (patch.enableMood !== undefined) next.enableMood = Boolean(patch.enableMood);
  if (patch.temperature !== undefined && Number.isFinite(Number(patch.temperature))) {
    next.temperature = Math.max(0, Math.min(1.5, Number(patch.temperature)));
  }
  if (patch.modelOverride !== undefined) {
    if (!patch.modelOverride) {
      next.modelOverride = null;
    } else if (typeof patch.modelOverride === 'object') {
      const ov = {
        provider: String(patch.modelOverride.provider || '').trim(),
        model: String(patch.modelOverride.model || '').trim(),
        reasoningEffort: patch.modelOverride.reasoningEffort
          ? normalizeReasoningEffort(patch.modelOverride.reasoningEffort)
          : '',
      };
      next.modelOverride = (ov.provider || ov.model || ov.reasoningEffort) ? ov : null;
    }
  }
  if (patch.asr && typeof patch.asr === 'object') {
    if (patch.asr.engine !== undefined) next.asr.engine = normalizeAsrEngine(patch.asr.engine);
    if (patch.asr.language !== undefined) next.asr.language = normalizeAsrLanguage(patch.asr.language);
    if (patch.asr.endpoint !== undefined) next.asr.endpoint = sanitizeAsrEndpoint(patch.asr.endpoint);
    if (patch.asr.model !== undefined) {
      const m = String(patch.asr.model || '').trim().slice(0, 120);
      next.asr.model = m || 'FunAudioLLM/SenseVoiceSmall';
    }
  }
  if (patch.watch && typeof patch.watch === 'object') {
    const mergedDesktop = patch.watch.desktop && typeof patch.watch.desktop === 'object'
      ? { ...(next.watch && next.watch.desktop ? next.watch.desktop : {}), ...patch.watch.desktop }
      : (next.watch && next.watch.desktop ? next.watch.desktop : undefined);
    next.watch = normalizeWatchPrefs({
      ...next.watch,
      ...patch.watch,
      ...(mergedDesktop ? { desktop: mergedDesktop } : {}),
    });
  }
  if (patch.desktop && typeof patch.desktop === 'object') {
    next.watch = normalizeWatchPrefs({
      ...next.watch,
      desktop: { ...(next.watch && next.watch.desktop ? next.watch.desktop : {}), ...patch.desktop },
    });
  }
  if (patch.bus && typeof patch.bus === 'object') {
    next.bus = normalizeBusPrefs({
      ...next.bus,
      ...patch.bus,
    });
  }
  writeAtomicText(resolveCompanionPrefsPath(config), JSON.stringify(next, null, 2) + '\n');
  return next;
}

/** 读取桌宠独立轻量人格设定（默认不继承主会话 SELF / IDENTITY.md）。 */
export function readCompanionPersona(config) {
  const prefs = loadCompanionPrefs(config);
  const file = resolveCompanionPersonaPath(config);
  let text = '';
  let updatedAt = null;
  try {
    if (fs.existsSync(file)) {
      text = String(fs.readFileSync(file, 'utf8') || '').replace(/^\uFEFF/, '').trim();
      const st = fs.statSync(file);
      updatedAt = new Date(st.mtimeMs).toISOString();
    }
  } catch { /* ignore */ }

  const hasCustom = text.length > 0;
  return {
    mode: prefs.personaMode,
    fileName: path.basename(file),
    hasCustom,
    text,
    effectiveText: hasCustom ? text : DEFAULT_MINIMAL_COMPANION_PERSONA,
    chars: text.length,
    maxChars: COMPANION_PERSONA_MAX_CHARS,
    updatedAt,
  };
}

/** 原子保存桌宠独立人格文本，并可同步更新 personaMode。 */
export function writeCompanionPersona(config, text, { personaMode } = {}) {
  const clean = String(text == null ? '' : text).replace(/\r\n/g, '\n').trim();
  if (clean.length > COMPANION_PERSONA_MAX_CHARS) {
    throw new Error(`桌宠人格设定过长（上限 ${COMPANION_PERSONA_MAX_CHARS} 字符，建议 50~300 字）`);
  }
  const file = resolveCompanionPersonaPath(config);
  writeAtomicText(file, clean ? clean + '\n' : '');
  if (personaMode !== undefined) {
    saveCompanionPrefs(config, { personaMode });
  }
  return readCompanionPersona(config);
}

/** 判断目标模型是否属于固定强制思考/推理型（避免 max_tokens 过小导致思考吃光额度返回空正文）。 */
export function isFixedThinkingModel(effectiveProfile) {
  const model = String((effectiveProfile && effectiveProfile.model) || '').trim().toLowerCase();
  if (!model) return false;
  return /reasoner|\br1\b|thinking|^o1\b|^o3\b|^o4-mini\b/.test(model);
}

/**
 * 解析面向 v41f / DeepSeek 等底模的陪伴轨 LLM 调用参数：
 * - 支持关思考的模型默认下发 reasoningEffort='off'（DeepSeek 下发 thinking:{type:'disabled'}）+ 紧输出上限；
 * - 固定推理型或显式开思考的模型，自动把 API max_tokens 抬升至 1024 安全保底，避免截空正文。
 */
export function resolveCompanionLlmParams(effectiveProfile, {
  lengthPreset = 'normal',
  toolPolicy = 'none',
  explicitMaxOutputTokens = undefined,
  explicitReasoningEffort = undefined,
  temperature = 0.8,
} = {}) {
  const presetKey = normalizeLengthPreset(lengthPreset);
  const normPolicy = normalizeToolPolicy(toolPolicy);
  const preset = COMPANION_LENGTH_PRESETS[presetKey];
  const rawMax = Number(explicitMaxOutputTokens);
  let desiredMax = (Number.isFinite(rawMax) && rawMax >= 32)
    ? Math.min(2048, Math.floor(rawMax))
    : preset.maxTokens;
  if (normPolicy === 'delegate-only' && presetKey === 'compact') {
    desiredMax = Math.max(desiredMax, COMPANION_DELEGATE_MIN_MAX_TOKENS);
  }

  const fixedReasoner = isFixedThinkingModel(effectiveProfile);
  const normExplicitEffort = explicitReasoningEffort !== undefined && explicitReasoningEffort !== ''
    ? normalizeReasoningEffort(explicitReasoningEffort)
    : '';

  let reasoningEffort;
  let thinkingSafeMode = false;
  if (fixedReasoner) {
    reasoningEffort = (normExplicitEffort && normExplicitEffort !== 'off') ? normExplicitEffort : 'low';
    thinkingSafeMode = true;
  } else if (normExplicitEffort && normExplicitEffort !== 'off') {
    reasoningEffort = normExplicitEffort;
    thinkingSafeMode = true;
  } else {
    reasoningEffort = 'off';
    thinkingSafeMode = false;
  }

  const maxTokens = thinkingSafeMode
    ? Math.max(desiredMax, COMPANION_THINKING_SAFE_MAX_TOKENS)
    : desiredMax;

  return {
    lengthPreset: presetKey,
    reasoningEffort,
    maxTokens,
    softMaxChars: presetKey === 'compact' ? 75 : (presetKey === 'free' ? 220 : 120),
    temperature: Number.isFinite(Number(temperature)) ? Number(temperature) : 0.8,
    thinkingSafeMode,
  };
}

/**
 * 构造桌宠陪伴轨的静态 Slot ① 人格文本（当 personaMode='custom' 时不沿用主会话 SELF/IDENTITY）。
 */
export function buildCompanionSlotPersona(config, opts = {}) {
  const persona = readCompanionPersona(config);
  const mode = opts.personaMode !== undefined ? normalizePersonaMode(opts.personaMode) : persona.mode;
  if (mode === 'inherit-main') {
    return { mode, inheritMain: true, text: '' };
  }
  const body = (typeof opts.customPersonaText === 'string' && opts.customPersonaText.trim())
    ? opts.customPersonaText.trim()
    : persona.effectiveText;
  return {
    mode: 'custom',
    inheritMain: false,
    text: '===== 桌宠人格设定 =====\n' + body,
  };
}

/**
 * 构造桌宠陪伴轨静态冻结 Slot ② 行为协议（仅管“怎么说话”，不管身份；不含时间戳以保持前缀缓存 100% 稳定）。
 */
export function buildCompanionSlotManual({
  lengthPreset = 'normal',
  enableActionTag = true,
  toolPolicy = 'none',
  tools = null,
} = {}) {
  const preset = COMPANION_LENGTH_PRESETS[normalizeLengthPreset(lengthPreset)];
  const lines = [
    '===== 桌宠陪伴对话协议 =====',
    '你此刻在桌面角落陪用户随口聊天，不是在写文章、写分析报告或当客服。',
    '',
    '【说话习惯】',
    `- 每次回复简短自然，控制在 1~2 句口语（约 ${preset.charHint}）；想轻快分两句说时，用 ||| 隔开，最多 2~3 条短气泡。`,
    '- 允许不完整回答：对方随口搭话或感叹时，可以只回三五个字，等对方追问再展开。',
    '- 直接给第一反应或接话：禁止复述对方原话，禁止分析对方意图，禁止总结对话。',
    '- 禁止 Markdown（不要加粗、不要 # 标题、不要列表编号、不要代码块），禁止「首先/其次/综上所述/建议如下」等书面骨架。',
    '- 禁止播报内部过程（不要说「我正在思考」「让我想想」「根据我的记忆」）。',
    '- 对方回得很短说明可能在忙，少说两句，别每句都反问查户口。',
  ];

  if (enableActionTag !== false) {
    lines.push(
      '',
      '【首部动作标记】',
      '- 每轮回复最开头贴一个动作标记（不加解释、紧接正文），仅限以下 8 个之一：',
      '  ' + COMPANION_ACTIONS.map((a) => `[act:${a}]`).join(' '),
      '- 示例（模仿这个简洁节奏即可）：',
      '  用户：刚忙完好累',
      '  回复：[act:sleepy]辛苦啦|||快喝口水歇会儿',
      '  用户：今天卡了一下午的 bug 终于过了！',
      '  回复：[act:happy]好耶！终于搞定啦',
      '  用户：在干嘛呢',
      '  回复：[act:idle]在桌面角落发呆等你呀',
      '  用户：你今天真好看',
      '  回复：[act:shy]哼 突然夸人干嘛啦',
    );
  } else {
    lines.push(
      '',
      '【对话节奏示例】',
      '  用户：刚忙完好累 → 辛苦啦|||快喝口水歇会儿',
      '  用户：在干嘛呢 → 在桌面角落发呆等你呀',
    );
  }

  const normalizedPolicy = normalizeToolPolicy(toolPolicy);
  if (normalizedPolicy === 'delegate-only') {
    lines.push(
      '',
      '【后台委派规则】',
      `- 你仅拥有唯一工具 ${DELEGATE_TOOL_NAME}。只有当用户明确要求动手查改文件/代码/日志、运行命令/测试、排查报错、联网深查或深度长文整理时，才调用该工具转交后台执行。`,
      '- 调用时只需在 reply_to_user 里给一句简短自然的口语回应，并选择合适 emotion；不要在调用前重复输出相同文本。',
      '- 日常闲聊、情绪互动、打招呼、夸奖吐槽、随口聊游戏/B站/动漫时严禁调用工具，直接像平常一样简短聊天。',
    );
  } else if (normalizedPolicy === 'memory-readonly' && tools && tools.tools && tools.tools.size) {
    lines.push(
      '',
      '【工具使用约束】',
      '- 仅在用户明确问起过去发生过的事时，才可调用只读记忆工具：' + [...tools.tools.keys()].sort().join('、') + '。',
      '- 日常闲聊严禁调用工具，查完也只用一两句口语自然带过。',
    );
  } else {
    lines.push('', '当前处于纯陪伴聊天模式，不调用任何工具，直接自然回复。');
  }

  return lines.join('\n');
}

/**
 * 按 toolPolicy 构造裁剪后的只读/空/唯一委派工具视图（隔离全部本机执行与编程工具）。
 */
export function buildCompanionToolView(baseTools, toolPolicy = 'none') {
  const policy = normalizeToolPolicy(toolPolicy);
  if (policy === 'delegate-only') {
    const delegateSpec = buildDelegateOnlyToolSpec();
    return {
      get tools() {
        return new Map([[
          DELEGATE_TOOL_NAME,
          {
            name: DELEGATE_TOOL_NAME,
            description: delegateSpec.function.description,
            parameters: delegateSpec.function.parameters,
          },
        ]]);
      },
      specs() {
        return [buildDelegateOnlyToolSpec()];
      },
      execute(name) {
        const toolName = String(name || '');
        if (toolName === DELEGATE_TOOL_NAME) {
          return Promise.resolve({
            ok: false,
            code: 'DELEGATE_TOOL_LOOP_INTERCEPTED',
            error: 'delegate_to_backend 由单轮陪伴轨直接拦截处理，不可走常规工具回环执行',
          });
        }
        return Promise.resolve({
          ok: false,
          code: 'TOOL_DISABLED_IN_COMPANION',
          error: `桌宠委派模式禁用其他工具：${toolName}`,
        });
      },
    };
  }
  if (policy === 'none' || !baseTools) {
    return {
      tools: new Map(),
      specs() { return []; },
      execute(name) {
        return Promise.resolve({
          ok: false,
          code: 'TOOL_DISABLED_IN_COMPANION',
          error: `桌宠纯陪伴模式禁用工具：${String(name || '')}`,
        });
      },
    };
  }

  const allowed = (name) => COMPANION_READONLY_MEMORY_TOOLS.has(String(name || ''));

  return {
    get tools() {
      const m = new Map();
      if (baseTools.tools && typeof baseTools.tools[Symbol.iterator] === 'function') {
        for (const [k, v] of baseTools.tools) {
          if (allowed(k)) m.set(k, v);
        }
      }
      return m;
    },
    specs() {
      if (typeof baseTools.specs === 'function') {
        return baseTools.specs().filter((sp) => allowed(sp && sp.function && sp.function.name));
      }
      const out = [];
      for (const [, t] of this.tools) {
        out.push({
          type: 'function',
          function: {
            name: t.name,
            description: t.description || '',
            parameters: t.parameters || { type: 'object', properties: {} },
          },
        });
      }
      return out;
    },
    execute(name, args, ctx) {
      if (!allowed(name)) {
        return Promise.resolve({
          ok: false,
          code: 'TOOL_DISABLED_IN_COMPANION',
          error: `桌宠只读陪伴模式禁止调用工具：${String(name || '')}`,
        });
      }
      if (name === 'soul_ledger' && args && String(args.action || '').toLowerCase() === 'write') {
        return Promise.resolve({
          ok: false,
          code: 'TOOL_READONLY_IN_COMPANION',
          error: '桌宠陪伴模式仅允许只读查阅账本',
        });
      }
      return baseTools.execute(name, args, ctx);
    },
  };
}

/**
 * 综合一次 `/api/turn(profile='companion')` 回合的全部陪伴轨生效配置。
 */
export function resolveCompanionTurnProfile({ config, baseTools, effectiveProfile, turnOpts = {} } = {}) {
  const prefs = loadCompanionPrefs(config);
  const compOpts = (turnOpts && turnOpts.companionOptions && typeof turnOpts.companionOptions === 'object')
    ? turnOpts.companionOptions
    : {};

  const personaMode = compOpts.personaMode !== undefined
    ? normalizePersonaMode(compOpts.personaMode)
    : prefs.personaMode;
  const brainMode = compOpts.brainMode !== undefined
    ? normalizeBrainMode(compOpts.brainMode)
    : prefs.brainMode;
  const boundSessionId = compOpts.boundSessionId !== undefined
    ? sanitizeBoundSessionId(compOpts.boundSessionId)
    : prefs.boundSessionId;
  const lengthPreset = compOpts.lengthPreset !== undefined
    ? normalizeLengthPreset(compOpts.lengthPreset)
    : prefs.lengthPreset;
  const toolPolicy = turnOpts.toolPolicy !== undefined
    ? normalizeToolPolicy(turnOpts.toolPolicy)
    : (compOpts.toolPolicy !== undefined ? normalizeToolPolicy(compOpts.toolPolicy) : prefs.toolPolicy);
  const enableActionTag = compOpts.enableActionTag !== undefined
    ? Boolean(compOpts.enableActionTag)
    : prefs.enableActionTag;
  const enableMood = compOpts.enableMood !== undefined
    ? Boolean(compOpts.enableMood)
    : prefs.enableMood;

  const toolView = buildCompanionToolView(baseTools, toolPolicy);
  const personaSlot = buildCompanionSlotPersona(config, {
    personaMode,
    customPersonaText: compOpts.personaText,
  });
  const manualText = buildCompanionSlotManual({
    lengthPreset,
    enableActionTag,
    toolPolicy,
    tools: toolView,
  });

  const explicitEffort = turnOpts.reasoningEffort !== undefined
    ? turnOpts.reasoningEffort
    : (prefs.modelOverride && prefs.modelOverride.reasoningEffort ? prefs.modelOverride.reasoningEffort : undefined);

  const llmParams = resolveCompanionLlmParams(effectiveProfile, {
    lengthPreset,
    toolPolicy,
    explicitMaxOutputTokens: turnOpts.maxOutputTokens,
    explicitReasoningEffort: explicitEffort,
    temperature: prefs.temperature,
  });

  const defaultMaxSteps = (toolPolicy === 'none' || toolPolicy === 'delegate-only') ? 1 : 2;
  const maxSteps = toolPolicy === 'delegate-only'
    ? 1
    : ((turnOpts.maxSteps !== undefined && turnOpts.maxSteps !== null && turnOpts.maxSteps !== '')
      ? Math.max(1, Math.min(8, Math.floor(Number(turnOpts.maxSteps) || defaultMaxSteps)))
      : defaultMaxSteps);

  return {
    profile: 'companion',
    personaMode,
    brainMode,
    boundSessionId,
    inheritMainPersona: personaSlot.inheritMain,
    slotPersonaText: personaSlot.text,
    slotManualText: manualText,
    lengthPreset: llmParams.lengthPreset,
    toolPolicy,
    enableActionTag,
    enableMood,
    maxSteps,
    tools: toolView,
    llmParams,
    modelOverride: prefs.modelOverride,
  };
}
