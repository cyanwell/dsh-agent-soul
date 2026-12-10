/**
 * 实时语音插件 · 配置与路径解析
 *
 * 原则：**零个人硬编码**。本文件不出现任何个人目录、个人密钥路径、个人音色 id。
 * 所有可变项按「默认值 → 环境变量 → <pluginDataDir>/config.json」三级覆盖。
 *
 * 运行时可在 <pluginDataDir>/config.json 覆写任意字段，例如：
 * {
 *   "asr": { "provider": "openai-compatible", "endpoint": "https://api.example.com/v1/audio/transcriptions", "apiKeyEnv": "MY_ASR_KEY", "model": "whisper-1" },
 *   "tts": { "provider": "http", "endpoint": "http://127.0.0.1:18767", "voice": "neutral" },
 *   "turn": { "endpoint": "http://127.0.0.1:7310/api/turn" }
 * }
 */

import fs from 'node:fs';
import path from 'node:path';

export const DEFAULT_PLUGIN_CONFIG = Object.freeze({
  // —— 语音识别 ——
  asr: Object.freeze({
    // 'deepseek' | 'openai-compatible' | 'none'
    provider: 'deepseek',
    // 自定义端点；为空则用 provider 的内置默认
    endpoint: '',
    // 从哪个环境变量取 key；为空则按 provider 的惯例变量名依次尝试
    apiKeyEnv: '',
    model: '',
    timeoutMs: 30000,
    maxBytes: 8 * 1024 * 1024,
    // 空转写重试一次（短句偶发丢字）
    retryOnEmpty: true,
  }),

  // —— 语音合成 ——
  tts: Object.freeze({
    // 'local-gsv' | 'http' | 'none'
    provider: 'local-gsv',
    endpoint: 'http://127.0.0.1:18767',
    voice: 'neutral',
    speed: 1.0,
    timeoutMs: 30000,
    // 分句播报：单句最长字符数，超过则按标点再切
    maxCharsPerSentence: 60,
    // 是否在句间插入短停顿
    sentenceGapMs: 120,
  }),

  // —— 回合投递 ——
  turn: Object.freeze({
    // 宿主回合入口；默认同源相对路径，由前端直接 POST
    endpoint: '/api/turn',
    // 单轮超时
    timeoutMs: 180000,
  }),

  // —— 前端行为 ——
  client: Object.freeze({
    // VAD 能量门限（0~1）
    vadThreshold: 0.009,
    // 底噪上限封顶
    vadNoiseCap: 0.015,
    // 静音多久判一句结束（毫秒）
    silenceMs: 900,
    // 单句最短时长（毫秒），太短丢弃
    minSpeechMs: 250,
    // 单句最长时长（毫秒），到点强制切句
    maxSpeechMs: 30000,
    sampleRate: 16000,
  }),

  // —— 记账 ——
  ledger: Object.freeze({
    // 相对 pluginDataDir 的文件名；空字符串 = 不记账
    file: 'asr-usage.jsonl',
    // 单价（每音频小时），仅用于成本估算展示，不参与计费
    pricePerHour: 0,
  }),
});

function isPlainObject(v) {
  return Boolean(v) && typeof v === 'object' && !Array.isArray(v);
}

/** 深合并：只覆盖对象字面量，数组与标量整体替换 */
export function deepMerge(base, patch) {
  if (!isPlainObject(patch)) return base;
  const out = isPlainObject(base) ? { ...base } : {};
  for (const [k, v] of Object.entries(patch)) {
    if (isPlainObject(v) && isPlainObject(out[k])) out[k] = deepMerge(out[k], v);
    else if (v !== undefined) out[k] = v;
  }
  return out;
}

/**
 * 读取插件配置。任何异常都退回默认值 —— 配置坏了不该让插件起不来。
 * @param {string} pluginDataDir
 * @returns {object}
 */
export function loadPluginConfig(pluginDataDir) {
  let userCfg = {};
  if (pluginDataDir) {
    const cfgPath = path.join(pluginDataDir, 'config.json');
    try {
      if (fs.existsSync(cfgPath)) {
        const raw = fs.readFileSync(cfgPath, 'utf8').replace(/^\uFEFF/, '');
        const parsed = JSON.parse(raw);
        if (isPlainObject(parsed)) userCfg = parsed;
      }
    } catch {
      // 配置损坏时静默退回默认，由 status 接口暴露 degraded 原因
    }
  }
  return deepMerge(DEFAULT_PLUGIN_CONFIG, userCfg);
}

/** 确保插件数据目录存在 */
export function ensurePluginDataDir(pluginDataDir) {
  if (!pluginDataDir) return '';
  try {
    fs.mkdirSync(pluginDataDir, { recursive: true });
  } catch {
    // 权限不足时由调用方降级处理
  }
  return pluginDataDir;
}

/**
 * 解析 ASR 凭据。
 * 顺序：config.asr.apiKeyEnv 指定的变量 → 按 provider 惯例变量名 → 环境里的通用名。
 * **不读任何个人文件**；需要文件凭据时由部署方自行 export 到环境变量。
 */
export function resolveAsrApiKey(cfg) {
  const env = (typeof process !== 'undefined' && process.env) || {};
  const explicit = String(cfg?.asr?.apiKeyEnv || '').trim();
  if (explicit) {
    const v = String(env[explicit] || '').trim();
    if (v) return { key: v, from: `env:${explicit}` };
  }
  const provider = String(cfg?.asr?.provider || '').toLowerCase();
  const conventional = provider === 'deepseek'
    ? ['DEEPSEEK_API_KEY']
    : ['OPENAI_API_KEY', 'ASR_API_KEY', 'WHISPER_API_KEY'];
  for (const name of conventional) {
    const v = String(env[name] || '').trim();
    if (v) return { key: v, from: `env:${name}` };
  }
  return { key: '', from: '' };
}

/** provider 的内置默认端点 */
export function resolveAsrEndpoint(cfg) {
  const custom = String(cfg?.asr?.endpoint || '').trim();
  if (custom) return custom;
  const provider = String(cfg?.asr?.provider || '').toLowerCase();
  if (provider === 'deepseek') return 'https://api.deepseek.com/v1/tools/asr';
  if (provider === 'openai-compatible') return 'https://api.openai.com/v1/audio/transcriptions';
  return '';
}

/** 估算 16k/16bit/单声道 WAV 时长（秒） */
export function estimateWavDurationSec(buf) {
  if (!buf || buf.length <= 44) return 0;
  return Number(Math.max(0.1, (buf.length - 44) / 32000).toFixed(2));
}
