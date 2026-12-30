// LLM 客户端 —— 多协议 / 多供应商：OpenAI Chat Completions、Anthropic Messages 与 Google Gemini
//
// ★ 支持三种协议：
//     protocol=openai      POST <base>/chat/completions
//     protocol=anthropic   POST <base>/v1/messages           （x-api-key + anthropic-version）
//     protocol=gemini      POST <base>/models/<model>:streamGenerateContent?alt=sse
//
// ★ 同时支持：
//   · tools 完整映射（tool_calls / tool_use / functionCall）与多模态图片块；
//   · 多供应商档案（config.llm.providers）+ 单次调用动态覆盖 provider / model；
//   · 未知协议直接报错，不做「猜一个继续跑」的降级。

import crypto from 'node:crypto';
import {
  DEFAULT_BASE as PRESET_DEFAULT_BASE,
  PROVIDER_PRESETS,
  resolveProviderPreset,
  resolveStaticModelInfo,
  normalizeReasoningEffort,
  normalizeModelOverrideEntry,
  mergeModelProfile,
} from './providers.mjs';
import {
  isContextLengthOverflowError,
  extractUpstreamContextWindowFromModelPayload,
  validPositiveWindow,
  DEFAULT_FALLBACK_CONTEXT_WINDOW,
} from './context-window.mjs';
import { canonicalizeTools } from '../agent/context-manager.mjs';
import {
  attachRuntimeTail,
  cutRuntimeTail,
  resolveRuntimeTail,
  markRuntimeTail,
  readRuntimeTailMeta,
} from '../agent/runtime-tail.mjs';
import { tapLlmRequest } from '../powertools/telemetry.mjs';

export const ANTHROPIC_THINKING_BUDGETS = Object.freeze({
  minimal: 1024,
  low: 2048,
  medium: 6144,
  high: 12288,
  max: 24576,
  xhigh: 32768,
});

export const GEMINI_THINKING_BUDGETS = Object.freeze({
  off: 0,
  minimal: 512,
  low: 1024,
  medium: 4096,
  high: 10240,
  max: 20480,
  xhigh: 24576,
});

function isDeepSeekProfile(prof) {
  if (!prof) return false;
  const id = String(prof.id || prof.provider || '').toLowerCase();
  const model = String(prof.model || '').toLowerCase();
  const base = String(prof.baseUrl || '').toLowerCase();
  return id.includes('deepseek') || model.includes('deepseek') || base.includes('api.deepseek.com');
}

function isOfficialDeepSeekEndpoint(prof) {
  if (!prof || !prof.baseUrl) return false;
  try {
    const host = new URL(String(prof.baseUrl)).hostname.toLowerCase();
    return host === 'api.deepseek.com' || host.endsWith('.deepseek.com');
  } catch {
    return String(prof.baseUrl).toLowerCase().includes('api.deepseek.com');
  }
}

function isDeepSeekV4OrFlashModel(model) {
  return /deepseek[-_/]?v4|deepseek[-_/]?flash/i.test(String(model || ''));
}

function isNativeOpenAIProfile(prof) {
  if (!prof) return false;
  const id = String(prof.id || prof.provider || '').toLowerCase();
  const base = String(prof.baseUrl || '').toLowerCase();
  return id === 'openai' || base.includes('api.openai.com');
}

function isZhixinOrQwen4Profile(prof) {
  if (!prof) return false;
  const id = String(prof.id || prof.provider || '').toLowerCase();
  const model = String(prof.model || '').toLowerCase();
  const base = String(prof.baseUrl || '').toLowerCase();
  return id.includes('zhixin') || id === 'qwen4' || model.startsWith('zhixin-v') || model.includes('qwen4') || base.includes('agentsoul.ink');
}

// ★ 2026-12-02：本机免 key 端点（PR #37 M7A）。
//   判断依据看实际地址：
//     · 回环地址（localhost / 127.x / ::1）一律允许免 key；
//     · 内置本地供应商（ollama / lmstudio / vllm / local）在 OpenAI 兼容协议下也放行局域网私网地址。
const KEYLESS_PROVIDER_IDS = new Set(['ollama', 'lmstudio', 'lm-studio', 'vllm', 'local']);
const isLoopbackHostname = (h) => h === 'localhost' || h === '::1' || /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(h);

function isPrivateHostname(h) {
  const m = /^(\d{1,3})\.(\d{1,3})\.\d{1,3}\.\d{1,3}$/.exec(h);
  if (m) {
    const a = Number(m[1]), b = Number(m[2]);
    return a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168) || (a === 169 && b === 254);
  }
  return /^f[cd][0-9a-f]{2}:/.test(h) || /^fe80:/.test(h) || /\.local$/.test(h);
}

export function isKeylessProfile(p) {
  if (!p || !p.baseUrl) return false;
  let host;
  try { host = new URL(String(p.baseUrl)).hostname.replace(/^\[|\]$/g, '').toLowerCase(); } catch { return false; }
  if (isLoopbackHostname(host)) return true;
  const id = String(p.id || p.provider || '').trim().toLowerCase();
  const proto = String(p.protocol || 'openai').trim().toLowerCase();
  return KEYLESS_PROVIDER_IDS.has(id) && proto === 'openai' && isPrivateHostname(host);
}

/** 按协议决定默认 authStyle：Anthropic 默认 'x-api-key'（避免同时发双头导致严格网关 401）。 */
export function defaultAuthStyleFor(protocol) {
  const p = normalizeProtocol(protocol);
  if (p === 'anthropic') return 'x-api-key';
  return 'bearer';
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * 换气掐断信号（2026-11-13）。
 *
 * ★ `partial` 是掐断前已经累积的部分内容 —— 不丢，留给调用方决定要不要落盘。
 */
export class HuanqiBreak extends Error {
  constructor(info) {
    const i = info || {};
    super('换气掐断：' + (i.reason || '推理在收敛') + '（' + (i.chars || 0) + ' 字符）');
    this.name = 'HuanqiBreak';
    this.__huanqiBreak = true;
    this.detail = i;
  }
}

export const DEFAULT_BASE = {
  openai: PRESET_DEFAULT_BASE.openai,
  anthropic: PRESET_DEFAULT_BASE.anthropic,
  gemini: PRESET_DEFAULT_BASE.gemini,
};

/** Anthropic Messages API 要求这个版本头，且是必填。 */
export const ANTHROPIC_VERSION = '2023-06-01';

const REDACT_RULES = [
  [/bearer\s+[A-Za-z0-9._\-]{6,}/gi, 'Bearer ***'],
  [/\b(?:sk|rk|pk)-[A-Za-z0-9._\-]{6,}/g, 'key-***'],
  [/\bAIza[0-9A-Za-z\-_]{12,}/g, 'key-***'],
  [/\b(api[_-]?key|token|secret|password|passwd|key)\s*[=:]\s*[^\s,;'"}]+/gi, '$1=***'],
  [/https?:\/\/[^/\s@]+@/g, 'http://***@'],
];
export function safeErrorText(e) {
  let s = String((e && e.message) || e || '未知错误');
  for (const [re, rep] of REDACT_RULES) s = s.replace(re, rep);
  return s.slice(0, 300);
}

/**
 * 服务商报错正文 → 写进错误消息的摘录（≤500 字）。
 * ★ 有的网关报错时会把请求原样回显：包尾（运行时附注）跟着进了错误消息，就会随 FRAME.ERROR 落盘、进统计。
 *   这里把回显出来的包尾折叠掉（含 JSON 的 < 转义与 HTML 转义写法）。这不是切包尾 ——
 *   请求进上下文仍只按 tailStart 一次切片；这里处理的是服务商回给我们的一段不可信文字。
 */
const TAIL_ECHO_RE = /(?:<|\\u003c|&lt;)runtime_tail(?:>|\\u003e|&gt;)[\s\S]*?(?:(?:<|\\u003c|&lt;)\/runtime_tail(?:>|\\u003e|&gt;)|$)/gi;
function providerErrorExcerpt(t) {
  return String(t == null ? '' : t).replace(TAIL_ECHO_RE, '〔回显的包尾已省略〕').slice(0, 500);
}

/** 发出前就注定失败、重试也不会变好的配置错误（与 Powertools 的 preflight 口径一致）。 */
const PREFLIGHT_CONFIG_ERROR_RE = /^(?:LLM 未配置|未知协议)/;

/** 可被 signal 提前叫醒的退避等待：中止后不再干等完整个退避间隔。 */
function sleepUnlessAborted(ms, signal) {
  if (!signal) return sleep(ms);
  if (signal.aborted) return Promise.resolve();
  return new Promise((resolve) => {
    const done = () => { clearTimeout(timer); signal.removeEventListener('abort', done); resolve(); };
    const timer = setTimeout(done, ms);
    signal.addEventListener('abort', done, { once: true });
  });
}

/**
 * 协议名归一化。不认识的写法抛错（不静默退回 openai）。
 */
export function normalizeProtocol(p) {
  const s = String(p == null ? '' : p).trim().toLowerCase();
  if (!s) return 'openai';
  if (s === 'openai' || s === 'openai-chat' || s === 'chat-completions' || s === 'openai-completions') return 'openai';
  if (s === 'anthropic' || s === 'anthropic-messages' || s === 'messages' || s === 'claude') return 'anthropic';
  if (s === 'gemini' || s === 'google' || s === 'google-gemini' || s === 'generative-language') return 'gemini';
  throw new Error('未知协议：' + p + '（只支持 openai / anthropic / gemini）');
}

/**
 * 地址规范化：去尾斜杠、去掉「用户把端点整条粘进来」造成的重复；留空按预设或协议取默认地址。
 */
export function normalizeBaseUrl(baseUrl, protocol, providerId) {
  const p = normalizeProtocol(protocol);
  let s = String(baseUrl == null ? '' : baseUrl).trim();
  if (!s) {
    const preset = providerId ? resolveProviderPreset(providerId) : null;
    if (preset && normalizeProtocol(preset.protocol) === p && preset.baseUrl) return preset.baseUrl;
    return DEFAULT_BASE[p];
  }
  s = s.replace(/\/+$/, '');
  if (p === 'anthropic') {
    s = s.replace(/\/v1\/messages$/i, '');
    s = s.replace(/\/messages$/i, '');
    s = s.replace(/\/v1$/i, '');
  } else if (p === 'gemini') {
    s = s.replace(/\/models\/[^/]+:(?:stream)?generateContent$/i, '');
    s = s.replace(/\/models$/i, '');
  } else {
    s = s.replace(/\/chat\/completions$/i, '');
    s = s.replace(/\/v1\/chat\/completions$/i, '/v1');
  }
  return s.replace(/\/+$/, '');
}

function splitDataUrl(url) {
  const m = String(url || '').match(/^data:([^;]+);base64,(.+)$/i);
  return m ? { mediaType: m[1], data: m[2] } : null;
}

function normalizeImageBlock(b) {
  if (!b || typeof b !== 'object') return null;
  if (b.type === 'image') {
    const data = String(b.data || b.base64 || '').trim();
    if (!data) return null;
    return { mediaType: String(b.mediaType || b.mimeType || 'image/png'), data };
  }
  if (b.type === 'image_url') {
    const u = typeof b.image_url === 'string' ? b.image_url : (b.image_url && b.image_url.url) || '';
    const d = splitDataUrl(u);
    if (d) return d;
    if (u) return { url: u };
  }
  return null;
}

/** 把通用内容块归一化为 OpenAI chat.completions 消息数组（兼容 string 与多模态块，并透传同轮 reasoning_content）。 */
export function toOpenAIMessages(messages, { stripReasoningContent = false } = {}) {
  const out = [];
  for (const m of (messages || [])) {
    if (!m) continue;
    const { __thinking, reasoning_content: rawRc, ...cleanBase } = m;
    const inTurnRc = !stripReasoningContent && m.role === 'assistant'
      ? (typeof rawRc === 'string' && rawRc
          ? rawRc
          : (__thinking && __thinking.protocol === 'openai' && typeof __thinking.reasoningContent === 'string' && __thinking.reasoningContent
              ? __thinking.reasoningContent
              : ''))
      : '';
    const extraRc = inTurnRc ? { reasoning_content: inTurnRc } : {};

    if (!Array.isArray(cleanBase.content)) {
      out.push(inTurnRc || __thinking !== undefined || (stripReasoningContent && rawRc !== undefined)
        ? { ...cleanBase, ...extraRc }
        : m);
      continue;
    }
    const parts = [];
    for (const b of cleanBase.content) {
      if (!b) continue;
      if (b.type === 'text') {
        if (b.text != null) parts.push({ type: 'text', text: String(b.text) });
      } else if (b.type === 'image' || b.type === 'image_url') {
        const img = normalizeImageBlock(b);
        if (!img) continue;
        const url = img.url || ('data:' + img.mediaType + ';base64,' + img.data);
        parts.push({ type: 'image_url', image_url: { url } });
      }
    }
    out.push({
      ...cleanBase,
      ...extraRc,
      content: parts.length === 1 && parts[0].type === 'text' ? parts[0].text : parts,
    });
  }
  return out;
}

/** 线上报文里的缓存边界诊断元数据挂在这个 Symbol 上（不可枚举 → 不会被 JSON.stringify 发出去）。 */
export const CACHE_BOUNDARY_META = Symbol.for('agent-soul.cacheBoundary');

function markCacheBoundary(target, meta) {
  if (!target || typeof target !== 'object' || !meta) return target;
  try {
    Object.defineProperty(target, CACHE_BOUNDARY_META, {
      value: Object.freeze({ ...meta }),
      enumerable: false,
      configurable: true,
    });
  } catch { /* ignore */ }
  return target;
}

/** 读取线上报文上挂载的缓存边界诊断元数据（无正文、无密钥）；未挂载时返回 null。 */
export function readCacheBoundaryMeta(target) {
  return (target && typeof target === 'object' && target[CACHE_BOUNDARY_META]) || null;
}

function sha256Short16(val) {
  return crypto.createHash('sha256').update(typeof val === 'string' ? val : JSON.stringify(val ?? null), 'utf8').digest('hex').slice(0, 16);
}

function estimatePayloadChars(val) {
  if (val == null) return 0;
  if (typeof val === 'string') return val.length;
  try { return JSON.stringify(val).length; } catch { return 0; }
}

function normalizeTailBoundaryMode(opts = {}) {
  const rawMode = typeof opts.tailBoundaryMode === 'string' ? opts.tailBoundaryMode.trim().toLowerCase() : '';
  if (rawMode === 'separate-message' || rawMode === 'separate' || rawMode === 'message' || rawMode === 'boundary-message') {
    return 'separate-message';
  }
  if (rawMode === 'part' || rawMode === 'boundary-part' || rawMode === 'content-part') {
    return 'part';
  }
  if (rawMode === 'default' || rawMode === 'merge-user') {
    return 'default';
  }
  const preserve = opts.preserveStablePrefixBoundary;
  if (preserve === true) return 'separate-message';
  if (typeof preserve === 'string') {
    const s = preserve.trim().toLowerCase();
    if (s === 'part' || s === 'boundary-part' || s === 'content-part') return 'part';
    if (s === 'separate-message' || s === 'separate' || s === 'message' || s === 'boundary-message') return 'separate-message';
  }
  return 'default';
}

function longestCommonPrefixLength(prevList, curList) {
  if (!Array.isArray(prevList) || !Array.isArray(curList)) return 0;
  const lim = Math.min(prevList.length, curList.length);
  let k = 0;
  while (k < lim && prevList[k] === curList[k]) k++;
  return k;
}

function extractWireMessagesForProtocol(body, protocol) {
  if (!body || typeof body !== 'object') return [];
  if (protocol === 'gemini') {
    const list = [];
    if (body.systemInstruction) list.push({ role: 'system', content: body.systemInstruction });
    if (Array.isArray(body.contents)) {
      for (const c of body.contents) list.push({ role: (c && c.role) || 'user', content: c && c.parts });
    }
    return list;
  }
  if (protocol === 'anthropic') {
    const list = [];
    if (body.system) list.push({ role: 'system', content: body.system });
    if (Array.isArray(body.messages)) {
      for (const m of body.messages) list.push(m);
    }
    return list;
  }
  return Array.isArray(body.messages) ? body.messages : [];
}

/**
 * 计算无正文、无密钥泄露的结构化缓存边界诊断统计（Issue #80）：
 *   - 仅输出角色序列、包尾位置元数据、稳定正文前缀指纹/最长一致前缀统计，以及与 cached_tokens 对照字段；
 *   - 绝不包含任何用户/助手/工具正文、包尾文本、API 密钥或凭据。
 */
export function computeCacheBoundaryDiagnostics(body, {
  protocol = 'openai',
  stableBodyMessages = null,
  tools = null,
  previous = null,
  usage = null,
  model = null,
  provider = null,
} = {}) {
  const wireMessages = extractWireMessagesForProtocol(body, protocol);
  const tailMeta = readRuntimeTailMeta(body);
  const hasRuntimeTail = Boolean(tailMeta);
  const mode = tailMeta ? String(tailMeta.mode || 'message') : null;

  let stableMsgs;
  if (Array.isArray(stableBodyMessages)) {
    stableMsgs = stableBodyMessages;
  } else if (!hasRuntimeTail) {
    stableMsgs = wireMessages;
  } else if (mode === 'message' || mode === 'boundary-message') {
    stableMsgs = wireMessages.slice(0, Math.max(0, wireMessages.length - 1));
  } else {
    stableMsgs = wireMessages.slice(0, Math.max(0, wireMessages.length - 1));
  }

  const roleSequence = wireMessages.map((m) => String((m && m.role) || 'unknown'));
  const stableRoleSequence = stableMsgs.map((m) => String((m && m.role) || 'unknown'));
  const stableMessageFingerprints = stableMsgs.map((m) => sha256Short16(m));
  const wireMessageFingerprints = wireMessages.map((m) => sha256Short16(m));
  const toolsList = Array.isArray(tools) ? tools : (Array.isArray(body && body.tools) ? body.tools : []);
  const toolsFingerprint = toolsList.length ? sha256Short16(toolsList) : null;
  const prefixFingerprint = sha256Short16({ tools: toolsFingerprint, stable: stableMessageFingerprints });

  const mutatesLastBodyMessage = Boolean(
    hasRuntimeTail && (
      mode === 'merged-text'
      || mode === 'merged-part'
      || mode === 'merged-block'
      || mode === 'merged-tool'
      || mode === 'merged-tool-part'
      || mode === 'boundary-part'
    )
  );
  const tailSeparatedFromBodyText = Boolean(
    !hasRuntimeTail
    || mode === 'message'
    || mode === 'boundary-message'
    || mode === 'boundary-part'
    || mode === 'merged-part'
    || mode === 'merged-block'
    || mode === 'merged-tool-part'
  );
  const tailSeparatedAsMessage = Boolean(
    !hasRuntimeTail || mode === 'message' || mode === 'boundary-message'
  );

  const boundaryIndex = tailMeta && Number.isInteger(tailMeta.stablePrefixEndIndex)
    ? tailMeta.stablePrefixEndIndex
    : (stableMsgs.length - 1);
  const boundaryPartIndex = tailMeta && Number.isInteger(tailMeta.stablePrefixPartIndex)
    ? tailMeta.stablePrefixPartIndex
    : (hasRuntimeTail && Number.isInteger(tailMeta.partIndex) && tailMeta.partIndex > 0 ? tailMeta.partIndex - 1 : null);

  const prevStableFps = previous && previous.stablePrefix && Array.isArray(previous.stablePrefix.messageFingerprints)
    ? previous.stablePrefix.messageFingerprints
    : null;
  const prevWireFps = previous && previous.stablePrefix && Array.isArray(previous.stablePrefix.wireMessageFingerprints)
    ? previous.stablePrefix.wireMessageFingerprints
    : null;
  const hasPrevious = Boolean(prevStableFps && prevWireFps);
  const toolsMatched = hasPrevious
    ? ((previous.stablePrefix.toolsFingerprint || null) === toolsFingerprint)
    : null;
  const lcpStable = hasPrevious && toolsMatched !== false
    ? longestCommonPrefixLength(prevStableFps, stableMessageFingerprints)
    : 0;
  const lcpWire = hasPrevious && toolsMatched !== false
    ? longestCommonPrefixLength(prevWireFps, wireMessageFingerprints)
    : 0;
  const prevStableCount = prevStableFps ? prevStableFps.length : 0;
  const prevWireCount = prevWireFps ? prevWireFps.length : 0;
  const stablePrefixMatchRatio = prevStableCount > 0 ? Number((lcpStable / prevStableCount).toFixed(4)) : 0;
  const wirePrefixMatchRatio = prevWireCount > 0 ? Number((lcpWire / prevWireCount).toFixed(4)) : 0;
  const stablePrefixExactMatch = Boolean(hasPrevious && toolsMatched !== false && lcpStable === prevStableCount);
  const tailDisruptedWirePrefix = Boolean(hasPrevious && lcpWire < lcpStable);

  const cachedTokens = usage && Number.isFinite(Number(usage.cacheReadTokens))
    ? Number(usage.cacheReadTokens)
    : null;
  const promptTokens = usage && Number.isFinite(Number(usage.promptTokens ?? usage.inputTokens))
    ? Number(usage.promptTokens ?? usage.inputTokens)
    : null;

  return {
    protocol,
    provider: provider || null,
    model: model || (body && body.model) || null,
    at: new Date().toISOString(),
    messageCount: wireMessages.length,
    roleSequence,
    hasRuntimeTail,
    tailPlacement: tailMeta
      ? {
          mode,
          tailStart: Number.isInteger(tailMeta.tailStart) ? tailMeta.tailStart : null,
          wireIndex: Number.isInteger(tailMeta.wireIndex) ? tailMeta.wireIndex : null,
          partIndex: Number.isInteger(tailMeta.partIndex) ? tailMeta.partIndex : null,
          blockIndex: Number.isInteger(tailMeta.blockIndex) ? tailMeta.blockIndex : null,
          charOffset: Number.isInteger(tailMeta.charOffset) ? tailMeta.charOffset : null,
          chars: Number.isFinite(Number(tailMeta.chars)) ? Number(tailMeta.chars) : 0,
          sectionIds: Array.isArray(tailMeta.sections) ? tailMeta.sections.slice() : [],
          boundaryProtected: Boolean(tailMeta.boundaryProtected),
          boundaryMode: tailMeta.boundaryMode || 'default',
        }
      : null,
    stablePrefix: {
      messageCount: stableMsgs.length,
      roleSequence: stableRoleSequence,
      boundaryIndex,
      boundaryPartIndex,
      mutatesLastBodyMessage,
      tailSeparatedFromBodyText,
      tailSeparatedAsMessage,
      toolsFingerprint,
      prefixFingerprint,
      messageFingerprints: stableMessageFingerprints,
      wireMessageFingerprints,
      estimatedChars: stableMsgs.reduce((acc, m) => acc + estimatePayloadChars(m), 0),
    },
    prefixContinuity: {
      hasPrevious,
      toolsMatched,
      stablePrefixExactMatch,
      longestCommonStableMessages: lcpStable,
      longestCommonWireMessages: lcpWire,
      previousStableMessages: prevStableCount,
      previousWireMessages: prevWireCount,
      stablePrefixMatchRatio,
      wirePrefixMatchRatio,
      tailDisruptedWirePrefix,
    },
    cacheUsage: usage
      ? {
          status: 'available',
          promptTokens,
          cachedTokens,
          cacheReadTokens: cachedTokens,
          cacheWriteTokens: Number.isFinite(Number(usage.cacheWriteTokens)) ? Number(usage.cacheWriteTokens) : 0,
          cacheMissTokens: Number.isFinite(Number(usage.cacheMissTokens)) ? Number(usage.cacheMissTokens) : null,
          cacheHitRatio: Number.isFinite(Number(usage.cacheHitRatio)) ? Number(usage.cacheHitRatio) : null,
        }
      : {
          status: 'pending',
          promptTokens: null,
          cachedTokens: null,
          cacheReadTokens: null,
          cacheWriteTokens: null,
          cacheMissTokens: null,
          cacheHitRatio: null,
        },
  };
}

/**
 * 包尾（OpenAI / DeepSeek 形状）：把包尾接在已转换好的正文消息最后。
 * ★ 默认模式（'default'）：正文最后一条是 user 时并进这一条（字符串内容追加在原文之后、多模态内容追加一个 text 块），
 *   不产生连续两条 user（DeepSeek reasoner / 严格模板会拒）；其余情况（tool / assistant / system）
 *   追加一条独立 user —— 工具结果之后的包尾就落在工具结果后面。原消息对象一律不改，只换成新对象。
 * ★ 稳定前缀边界保护选项（Issue #80）：
 *   · `preserveStablePrefixBoundary: true` 或 `tailBoundaryMode: 'separate-message'`：
 *     始终将临时包尾作为独立末尾 user 帧追加（mode='boundary-message'），绝不修改任何历史正文消息，
 *     使 OpenAI / Responses 适配层可直接把稳定正文末尾作为隐式缓存断点，跨步逐字节复用前缀；
 *   · `tailBoundaryMode: 'part'` 或 `preserveStablePrefixBoundary: 'part'`：
 *     正文末为 user 时保留原正文为独立前置 text 块、临时包尾作为末尾独立 text 块（mode='boundary-part'），
 *     既不产生连续两条 user，也让稳定正文块与临时包尾块边界清晰可辨。
 * @returns {{ wireIndex:number, mode:'message'|'merged-text'|'merged-part'|'boundary-message'|'boundary-part', charOffset?:number, partIndex?:number, boundaryProtected:boolean, boundaryMode:string, stablePrefixEndIndex:number, stablePrefixPartIndex:number|null }}
 */
export function appendTailToOpenAIMessages(out, tailText, opts = {}) {
  const boundaryMode = normalizeTailBoundaryMode(opts);
  const last = out.length ? out[out.length - 1] : null;

  if (boundaryMode === 'separate-message') {
    const stablePrefixEndIndex = out.length - 1;
    out.push({ role: 'user', content: tailText });
    return {
      wireIndex: out.length - 1,
      mode: 'boundary-message',
      boundaryProtected: true,
      boundaryMode: 'separate-message',
      stablePrefixEndIndex,
      stablePrefixPartIndex: null,
    };
  }

  if (boundaryMode === 'part') {
    if (last && last.role === 'user') {
      if (Array.isArray(last.content)) {
        const partIndex = last.content.length;
        out[out.length - 1] = { ...last, content: [...last.content, { type: 'text', text: tailText }] };
        return {
          wireIndex: out.length - 1,
          mode: 'boundary-part',
          partIndex,
          boundaryProtected: true,
          boundaryMode: 'part',
          stablePrefixEndIndex: out.length - 1,
          stablePrefixPartIndex: partIndex > 0 ? partIndex - 1 : null,
        };
      }
      const base = String(last.content == null ? '' : last.content);
      const parts = base
        ? [{ type: 'text', text: base }, { type: 'text', text: tailText }]
        : [{ type: 'text', text: tailText }];
      out[out.length - 1] = { ...last, content: parts };
      return {
        wireIndex: out.length - 1,
        mode: 'boundary-part',
        partIndex: parts.length - 1,
        boundaryProtected: true,
        boundaryMode: 'part',
        stablePrefixEndIndex: base ? out.length - 1 : out.length - 2,
        stablePrefixPartIndex: base ? 0 : null,
      };
    }
    const stablePrefixEndIndex = out.length - 1;
    out.push({ role: 'user', content: tailText });
    return {
      wireIndex: out.length - 1,
      mode: 'boundary-message',
      boundaryProtected: true,
      boundaryMode: 'part',
      stablePrefixEndIndex,
      stablePrefixPartIndex: null,
    };
  }

  if (last && last.role === 'user') {
    if (Array.isArray(last.content)) {
      const partIndex = last.content.length;
      out[out.length - 1] = { ...last, content: [...last.content, { type: 'text', text: tailText }] };
      return {
        wireIndex: out.length - 1,
        mode: 'merged-part',
        partIndex,
        boundaryProtected: false,
        boundaryMode: 'default',
        stablePrefixEndIndex: out.length - 1,
        stablePrefixPartIndex: partIndex > 0 ? partIndex - 1 : null,
      };
    }
    const base = String(last.content == null ? '' : last.content);
    const sep = base ? '\n\n' : '';
    out[out.length - 1] = { ...last, content: base + sep + tailText };
    return {
      wireIndex: out.length - 1,
      mode: 'merged-text',
      charOffset: base.length + sep.length,
      boundaryProtected: false,
      boundaryMode: 'default',
      stablePrefixEndIndex: out.length - 2,
      stablePrefixPartIndex: null,
    };
  }
  const stablePrefixEndIndex = out.length - 1;
  out.push({ role: 'user', content: tailText });
  return {
    wireIndex: out.length - 1,
    mode: 'message',
    boundaryProtected: false,
    boundaryMode: 'default',
    stablePrefixEndIndex,
    stablePrefixPartIndex: null,
  };
}

/**
 * 严格聊天模板的拒绝报文：少数本地模型（Mistral / Gemma 一类的 Jinja 模板、mistral-common 分词器）
 * 要求工具结果之后只能是 assistant，见到「tool → user」就报错，例如
 *   "After the optional system message, conversation roles must alternate user/assistant/..."
 *   "Unexpected role 'user' after role 'tool'"
 *   "Error rendering prompt with jinja template: ..."
 * ★ 只认这类明确的「角色顺序 / 模板渲染」报错；别的 4xx/5xx 照旧走原来的处理。
 */
const STRICT_TEMPLATE_REJECT_RE = /roles must alternate|must alternate (?:between )?(?:user|roles)|after the optional system message|unexpected (?:message )?role|after role ['"]?tool|(?:jinja|chat[ _-]?template)[^\n]{0,80}(?:error|exception|fail|raise)|error rendering prompt/i;
const STRICT_TEMPLATE_STATUSES = new Set([400, 422, 500]);

function strictTemplateKey(prof) {
  return String((prof && prof.baseUrl) || '') + '\n' + String((prof && prof.model) || '');
}

/**
 * 严格模板兜底：把「工具结果之后单独一条 user」的包尾并进最后一条工具结果的文本末尾（不再多出一条 user）。
 * ★ 只改线上报文：正文消息对象不动，元数据照旧记下包尾起点（mode = merged-tool / merged-tool-part）。
 *   不适用（没有包尾、包尾不是单独一条、前一条不是 tool）时返回 null。
 */
function mergeTailIntoToolResult(body) {
  const meta = readRuntimeTailMeta(body);
  if (!meta || meta.protocol !== 'openai' || (meta.mode !== 'message' && meta.mode !== 'boundary-message')) return null;
  const msgs = Array.isArray(body.messages) ? body.messages : [];
  const ti = meta.wireIndex;
  const tool = msgs[ti - 1];
  const tailMsg = msgs[ti];
  if (ti !== msgs.length - 1 || !tool || tool.role !== 'tool' || !tailMsg || typeof tailMsg.content !== 'string') return null;
  let merged;
  let placement;
  if (Array.isArray(tool.content)) {
    merged = { ...tool, content: [...tool.content, { type: 'text', text: tailMsg.content }] };
    placement = {
      mode: 'merged-tool-part',
      partIndex: tool.content.length,
      boundaryProtected: false,
      stablePrefixEndIndex: ti - 1,
      stablePrefixPartIndex: tool.content.length - 1,
    };
  } else {
    const base = String(tool.content == null ? '' : tool.content);
    const sep = base ? '\n\n' : '';
    merged = { ...tool, content: base + sep + tailMsg.content };
    placement = {
      mode: 'merged-tool',
      charOffset: base.length + sep.length,
      boundaryProtected: false,
      stablePrefixEndIndex: ti - 2,
      stablePrefixPartIndex: null,
    };
  }
  const next = { ...body, messages: [...msgs.slice(0, ti - 1), merged] };
  markRuntimeTail(next, { ...meta, wireIndex: ti - 1, ...placement });
  const prevBoundary = readCacheBoundaryMeta(body);
  const stableBody = msgs.slice(0, ti);
  markCacheBoundary(next, computeCacheBoundaryDiagnostics(next, {
    protocol: 'openai',
    stableBodyMessages: stableBody,
    tools: next.tools,
    model: next.model,
    provider: prevBoundary ? prevBoundary.provider : null,
  }));
  return next;
}

/**
 * 包尾（Anthropic 形状）：包尾永远是最后一条消息的最后一个块；
 * 断点 3 打在它之前最后一个非 thinking 块上 —— 也就是正文末尾，绝不落在包尾里。
 */
function markAnthropicBodyEndBreakpoint(msgs) {
  for (let mi = msgs.length - 1; mi >= 0; mi--) {
    const m = msgs[mi];
    if (!m || !Array.isArray(m.content)) continue;
    const start = mi === msgs.length - 1 ? m.content.length - 2 : m.content.length - 1;
    for (let bi = start; bi >= 0; bi--) {
      const blk = m.content[bi];
      if (blk && typeof blk === 'object' && blk.type !== 'thinking' && blk.type !== 'redacted_thinking') {
        m.content[bi] = { ...blk, cache_control: { type: 'ephemeral' } };
        return { wireIndex: mi, blockIndex: bi };
      }
    }
  }
  return null;
}

/** 一次 SSE 读取：把 "event: x / data: {...}" 拆成 { event, data }。 */
async function* sseEvents(resp) {
  const reader = resp.body.getReader();
  const dec = new TextDecoder();
  let buf = '';
  let ev = '';
  while (true) {
    const { value, done } = await reader.read();
    if (done) break;
    buf += dec.decode(value, { stream: true });
    let idx;
    while ((idx = buf.indexOf('\n')) >= 0) {
      let line = buf.slice(0, idx);
      buf = buf.slice(idx + 1);
      if (line.endsWith('\r')) line = line.slice(0, -1);
      if (line === '') { ev = ''; continue; }
      if (line.startsWith('event:')) { ev = line.slice(6).trim(); continue; }
      if (line.startsWith('data:')) { yield { event: ev, data: line.slice(5).trim() }; continue; }
    }
  }
}

/**
 * OpenAI 形状的 messages → Anthropic 的 { system, messages }。
 * ① system 不是一条 message，是顶层字段；
 * ② 相邻同角色消息必须合并；支持 text + image base64 / url；
 * ③ 同轮内存态带有效签名的 thinking / redacted_thinking 块原序置于 tool_use 之前（无签名不伪造）。
 */
export function toAnthropicMessages(messages, { includeThinking = true } = {}) {
  const sysParts = [];
  const out = [];
  const push = (role, blocks) => {
    if (!blocks.length) return;
    const last = out[out.length - 1];
    if (last && last.role === role) { last.content = last.content.concat(blocks); return; }
    out.push({ role, content: blocks });
  };

  for (const m of (messages || [])) {
    if (!m) continue;
    if (m.role === 'system') {
      const s = Array.isArray(m.content)
        ? m.content.filter((b) => b && b.type === 'text').map((b) => b.text).join('\n')
        : String(m.content || '');
      if (s) sysParts.push(s);
      continue;
    }

    if (m.role === 'assistant') {
      const blocks = [];
      if (includeThinking && m.__thinking && m.__thinking.protocol === 'anthropic' && Array.isArray(m.__thinking.blocks)) {
        for (const blk of m.__thinking.blocks) {
          if (!blk || typeof blk !== 'object') continue;
          if (blk.type === 'thinking' && typeof blk.signature === 'string' && blk.signature) {
            blocks.push({ type: 'thinking', thinking: String(blk.thinking || ''), signature: blk.signature });
          } else if (blk.type === 'redacted_thinking' && typeof blk.data === 'string' && blk.data) {
            blocks.push({ type: 'redacted_thinking', data: blk.data });
          }
        }
      }
      const t = typeof m.content === 'string' ? m.content : '';
      if (t) blocks.push({ type: 'text', text: t });
      for (const c of (Array.isArray(m.tool_calls) ? m.tool_calls : [])) {
        const fn = (c && c.function) || {};
        let input = {};
        try { input = fn.arguments ? JSON.parse(fn.arguments) : {}; }
        catch { input = { __raw: String(fn.arguments || '') }; }
        blocks.push({
          type: 'tool_use',
          id: c.id || ('toolu_' + Math.random().toString(36).slice(2, 12)),
          name: fn.name || '',
          input,
        });
      }
      push('assistant', blocks);
      continue;
    }

    if (m.role === 'tool') {
      push('user', [{
        type: 'tool_result',
        tool_use_id: m.tool_call_id || '',
        content: String(m.content == null ? '' : m.content),
      }]);
      continue;
    }

    if (Array.isArray(m.content)) {
      const blocks = [];
      for (const b of m.content) {
        if (!b) continue;
        if (b.type === 'text' && b.text) blocks.push({ type: 'text', text: String(b.text) });
        else if (b.type === 'image' || b.type === 'image_url') {
          const img = normalizeImageBlock(b);
          if (!img) continue;
          if (img.data) {
            blocks.push({ type: 'image', source: { type: 'base64', media_type: img.mediaType, data: img.data } });
          } else if (img.url) {
            blocks.push({ type: 'image', source: { type: 'url', url: img.url } });
          }
        }
      }
      push('user', blocks);
      continue;
    }

    const t = typeof m.content === 'string' ? m.content : '';
    if (t) push('user', [{ type: 'text', text: t }]);
  }

  if (out.length && out[0].role !== 'user') {
    out.unshift({ role: 'user', content: [{ type: 'text', text: '（会话开始）' }] });
  }
  return { system: sysParts.join('\n\n'), messages: out };
}

/** OpenAI 形状的 tools → Anthropic 的 { name, description, input_schema }。 */
export function toAnthropicTools(tools) {
  const out = [];
  for (const t of (tools || [])) {
    if (!t) continue;
    const fn = t.function || t;
    if (!fn.name) continue;
    out.push({
      name: fn.name,
      description: fn.description || '',
      input_schema: fn.parameters || fn.input_schema || { type: 'object', properties: {} },
    });
  }
  return out;
}

/** OpenAI 形状的 messages / tools → Gemini generateContent 请求体。 */
export function toGeminiRequest(messages, tools, opts = {}) {
  const sysParts = [];
  const contents = [];
  const callNames = new Map();
  const push = (role, parts) => {
    if (!parts.length) return;
    const last = contents[contents.length - 1];
    if (last && last.role === role) { last.parts = last.parts.concat(parts); return; }
    contents.push({ role, parts });
  };
  // ★ 包尾：作为最后一条 user 接在正文后（与前一个 user 回合合并成最后一个 part），systemInstruction 只含正文
  const composed = attachRuntimeTail(messages || [], opts.runtimeTail);

  const effForParts = normalizeReasoningEffort(opts.reasoningEffort);
  for (const m of composed.messages) {
    if (!m) continue;
    if (m.role === 'system') {
      const s = Array.isArray(m.content)
        ? m.content.filter((b) => b && b.type === 'text').map((b) => b.text).join('\n')
        : String(m.content || '');
      if (s) sysParts.push(s);
      continue;
    }

    if (m.role === 'assistant') {
      const parts = [];
      const gThink = (effForParts !== 'off' && m.__thinking && m.__thinking.protocol === 'gemini')
        ? m.__thinking
        : null;
      if (gThink && Array.isArray(gThink.thoughtParts)) {
        for (const tp of gThink.thoughtParts) {
          if (!tp || typeof tp !== 'object') continue;
          const part = { thought: true };
          if (typeof tp.text === 'string' && tp.text) part.text = tp.text;
          if (typeof tp.thoughtSignature === 'string' && tp.thoughtSignature) {
            part.thoughtSignature = tp.thoughtSignature;
          }
          if (part.text || part.thoughtSignature) parts.push(part);
        }
      }
      const t = typeof m.content === 'string' ? m.content : '';
      if (t) parts.push({ text: t });
      const callSigs = (gThink && gThink.callSignatures && typeof gThink.callSignatures === 'object')
        ? gThink.callSignatures
        : null;
      for (const c of (Array.isArray(m.tool_calls) ? m.tool_calls : [])) {
        const fn = (c && c.function) || {};
        let args = {};
        try { args = fn.arguments ? JSON.parse(fn.arguments) : {}; } catch { args = { __raw: String(fn.arguments || '') }; }
        if (c.id && fn.name) callNames.set(c.id, fn.name);
        const fcPart = { functionCall: { name: fn.name || '', args } };
        if (callSigs && c.id && typeof callSigs[c.id] === 'string' && callSigs[c.id]) {
          fcPart.thoughtSignature = callSigs[c.id];
        }
        parts.push(fcPart);
      }
      push('model', parts);
      continue;
    }

    if (m.role === 'tool') {
      const fnName = m.name || callNames.get(m.tool_call_id) || 'tool_result';
      let responseObj;
      try {
        const parsed = typeof m.content === 'string' ? JSON.parse(m.content) : m.content;
        responseObj = parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : { result: parsed };
      } catch {
        responseObj = { result: String(m.content == null ? '' : m.content) };
      }
      push('user', [{ functionResponse: { name: fnName, response: responseObj } }]);
      continue;
    }

    if (Array.isArray(m.content)) {
      const parts = [];
      for (const b of m.content) {
        if (!b) continue;
        if (b.type === 'text' && b.text) parts.push({ text: String(b.text) });
        else if (b.type === 'image' || b.type === 'image_url') {
          const img = normalizeImageBlock(b);
          if (img && img.data) {
            parts.push({ inlineData: { mimeType: img.mediaType || 'image/png', data: img.data } });
          } else if (img && img.url) {
            parts.push({ fileData: { fileUri: img.url } });
          }
        }
      }
      push('user', parts);
      continue;
    }

    const t = typeof m.content === 'string' ? m.content : '';
    if (t) push('user', [{ text: t }]);
  }

  if (!contents.length) contents.push({ role: 'user', parts: [{ text: '（会话开始）' }] });
  const req = {
    contents,
    generationConfig: {
      maxOutputTokens: opts.maxTokens == null ? 4096 : opts.maxTokens,
      temperature: opts.temperature == null ? 0.7 : opts.temperature,
    },
  };
  const eff = normalizeReasoningEffort(opts.reasoningEffort);
  if (eff && Object.prototype.hasOwnProperty.call(GEMINI_THINKING_BUDGETS, eff)) {
    const budget = GEMINI_THINKING_BUDGETS[eff];
    req.generationConfig.thinkingConfig = eff === 'off'
      ? { thinkingBudget: 0 }
      : { thinkingBudget: budget, includeThoughts: true };
  }
  if (sysParts.length) req.systemInstruction = { parts: [{ text: sysParts.join('\n\n') }] };
  const decls = [];
  const normalizedTools = canonicalizeTools(tools);
  for (const t of normalizedTools) {
    if (!t) continue;
    const fn = t.function || t;
    if (!fn.name) continue;
    decls.push({
      name: fn.name,
      description: fn.description || '',
      parameters: fn.parameters || fn.input_schema || { type: 'object', properties: {} },
    });
  }
  if (decls.length) req.tools = [{ functionDeclarations: decls }];
  if (composed.tail) {
    const lastContent = contents[contents.length - 1];
    markRuntimeTail(req, {
      protocol: 'gemini',
      tailStart: composed.tailStart,
      wireIndex: contents.length - 1,
      partIndex: lastContent ? lastContent.parts.length - 1 : 0,
      mode: lastContent && lastContent.parts.length > 1 ? 'merged-part' : 'message',
      chars: composed.tail.chars,
      sections: composed.tail.sections.map((s) => s.id),
    });
  }
  const geminiStableMsgs = composed.tail
    ? (() => {
        const plain = toGeminiRequest(cutRuntimeTail(composed.messages, composed.tailStart), tools, { ...opts, runtimeTail: null });
        return extractWireMessagesForProtocol(plain, 'gemini');
      })()
    : extractWireMessagesForProtocol(req, 'gemini');
  markCacheBoundary(req, computeCacheBoundaryDiagnostics(req, {
    protocol: 'gemini',
    stableBodyMessages: geminiStableMsgs,
    tools: req.tools,
    model: opts.model || null,
    provider: opts.provider || null,
  }));
  return req;
}

function normalizeProviderProfile(id, raw, fallbackAuthStyle = '') {
  const r = raw || {};
  const protocol = normalizeProtocol(r.protocol);
  const pid = String(id || r.provider || (protocol === 'anthropic' ? 'anthropic' : protocol === 'gemini' ? 'gemini' : 'deepseek-official')).trim();
  const preset = resolveProviderPreset(pid);
  const modelContextWindows = {};
  const modelOverrides = {};
  const modelIds = [];
  const ingestModel = (m) => {
    const parsed = normalizeModelOverrideEntry(m);
    if (!parsed || parsed.error || !parsed.id) return;
    if (!modelIds.includes(parsed.id)) modelIds.push(parsed.id);
    if (parsed.hasCustomOverride) {
      modelOverrides[parsed.id] = { ...(modelOverrides[parsed.id] || {}), ...parsed };
    }
    if (Number.isFinite(Number(parsed.contextWindow)) && Number(parsed.contextWindow) >= 2048) {
      modelContextWindows[parsed.id] = Math.floor(Number(parsed.contextWindow));
    }
  };
  if (Array.isArray(r.models)) r.models.forEach(ingestModel);
  if (r.modelOverrides && typeof r.modelOverrides === 'object' && !Array.isArray(r.modelOverrides)) {
    for (const [mid, ov] of Object.entries(r.modelOverrides)) {
      if (!ov || typeof ov !== 'object') continue;
      ingestModel({ ...ov, id: ov.id || mid });
    }
  }
  const models = modelIds.length
    ? modelIds
    : (preset ? preset.models.map((m) => m.id) : ((r.model || r.defaultModel) ? [String(r.model || r.defaultModel)] : []));
  const providerContextWindow = Number.isFinite(Number(r.contextWindow)) && Number(r.contextWindow) >= 2048
    ? Math.floor(Number(r.contextWindow))
    : null;
  const explicitAuth = r.authStyle != null && String(r.authStyle).trim()
    ? String(r.authStyle).trim().toLowerCase()
    : (fallbackAuthStyle ? String(fallbackAuthStyle).trim().toLowerCase() : '');
  return {
    id: pid,
    name: String(r.providerName || r.name || (preset && preset.name) || pid),
    protocol,
    baseUrl: normalizeBaseUrl(r.baseUrl, protocol, pid),
    apiKey: typeof r.apiKey === 'string' ? r.apiKey : '',
    apiKeySource: r.apiKeySource || (r.apiKey ? 'config' : 'none'),
    apiKeyRef: typeof r.apiKeyRef === 'string' ? r.apiKeyRef : '',
    model: String(r.model || r.defaultModel || (models[0] || (protocol === 'gemini' ? 'gemini-2.5-flash' : protocol === 'anthropic' ? 'claude-sonnet-4-5' : 'deepseek-chat'))),
    models,
    modelOverrides,
    contextWindow: providerContextWindow,
    modelContextWindows,
    maxTokens: r.maxTokens == null ? 4096 : Number(r.maxTokens),
    temperature: r.temperature == null ? 0.7 : Number(r.temperature),
    authStyle: explicitAuth || defaultAuthStyleFor(protocol),
    enabled: r.enabled !== false,
    custom: Boolean(r.custom) && !preset,
    createdAt: Number.isFinite(Number(r.createdAt)) && Number(r.createdAt) > 0 ? Number(r.createdAt) : 0,
  };
}

export class LlmClient {
  /**
   * @param {object} opts
   *   兼容单模型写法 { protocol, baseUrl, apiKey, model, maxTokens, temperature, authStyle, stream }
   *   并支持多供应商表 opts.providers ({ [id]: { protocol, baseUrl, apiKey, model, models, ... } } 或数组)
   */
  constructor(opts) {
    this.stat = {
      callSeq: 0,
      calls: 0,
      failures: 0,
      lastCallAt: null,
      lastOkAt: null,
      lastLatencyMs: null,
      lastError: null,
      lastErrorAt: null,
      usage: null,
      usageSeq: 0,
      cacheBoundary: null,
    };
    this.reconfigure(opts);
  }

  /**
   * 原子热重载 LLM 客户端配置（协议 / 供应商 / 端点 / 密钥 / 模型 / 参数 / 多供应商档案）。
   * ★ 完整保留 this.stat 运行统计；若新协议非法则先抛错，不把实例改到半残态。
   */
  reconfigure(nextLlmOpts) {
    const o = nextLlmOpts || {};
    const nextProtocol = normalizeProtocol(o.protocol);
    const nextProvider = String(
      o.provider || (nextProtocol === 'anthropic' ? 'anthropic' : nextProtocol === 'gemini' ? 'gemini' : 'deepseek-official')
    ).trim();
    const nextProviderName = String(o.providerName || (resolveProviderPreset(nextProvider)?.name) || nextProvider);
    const nextBaseUrl = normalizeBaseUrl(o.baseUrl, nextProtocol, o.provider ? nextProvider : undefined);
    const nextApiKey = o.apiKey || '';
    const nextModel = o.model || 'deepseek-chat';
    const nextMaxTokens = o.maxTokens == null ? 4096 : Number(o.maxTokens);
    const nextContextWindow = Number.isFinite(Number(o.contextWindow)) && Number(o.contextWindow) >= 2048
      ? Math.floor(Number(o.contextWindow))
      : null;
    const nextModelWindows = (o.modelWindows && typeof o.modelWindows === 'object' && !Array.isArray(o.modelWindows))
      ? { ...o.modelWindows }
      : {};
    const nextTemperature = o.temperature == null ? 0.7 : Number(o.temperature);
    const nextReasoningEffort = normalizeReasoningEffort(o.reasoningEffort);
    const nextPromptCache = o.promptCache !== undefined
      ? o.promptCache !== false
      : (this.promptCache !== undefined ? this.promptCache : true);
    const nextPromptCacheKey = o.promptCacheKey !== undefined
      ? String(o.promptCacheKey || '').trim()
      : (this.promptCacheKey || '');
    const nextPreserveStablePrefixBoundary = o.preserveStablePrefixBoundary !== undefined
      ? o.preserveStablePrefixBoundary
      : (this.preserveStablePrefixBoundary !== undefined ? this.preserveStablePrefixBoundary : false);
    const nextTailBoundaryMode = o.tailBoundaryMode !== undefined
      ? normalizeTailBoundaryMode({ tailBoundaryMode: o.tailBoundaryMode })
      : (o.preserveStablePrefixBoundary !== undefined
        ? normalizeTailBoundaryMode({ preserveStablePrefixBoundary: nextPreserveStablePrefixBoundary })
        : (this.tailBoundaryMode || normalizeTailBoundaryMode({ preserveStablePrefixBoundary: nextPreserveStablePrefixBoundary })));
    // ★ 2026-12-02 P1 修复：仅显式传了 authStyle 时才跨协议透传；否则按协议选默认值（Anthropic → 'x-api-key'）
    const nextExplicitAuthStyle = o.authStyle != null && String(o.authStyle).trim()
      ? String(o.authStyle).trim().toLowerCase()
      : '';
    const nextAuthStyle = nextExplicitAuthStyle || defaultAuthStyleFor(nextProtocol);
    const nextStream = o.stream !== undefined
      ? o.stream !== false
      : (this.stream !== undefined ? this.stream : true);

    const nextProviders = new Map();
    const defaultProfile = normalizeProviderProfile(nextProvider, {
      provider: nextProvider,
      providerName: nextProviderName,
      protocol: nextProtocol,
      baseUrl: o.baseUrl,
      apiKey: nextApiKey,
      apiKeySource: o.apiKeySource || (nextApiKey ? 'config' : 'none'),
      apiKeyRef: o.apiKeyRef || '',
      model: nextModel,
      models: o.models,
      modelOverrides: o.modelOverrides,
      contextWindow: nextContextWindow,
      maxTokens: nextMaxTokens,
      temperature: nextTemperature,
      authStyle: nextAuthStyle,
      enabled: true,
      custom: Boolean(o.custom),
      createdAt: Number(o.createdAt || 0),
    }, nextExplicitAuthStyle);
    defaultProfile.baseUrl = nextBaseUrl;
    nextProviders.set(defaultProfile.id, defaultProfile);

    if (o.providers && typeof o.providers === 'object') {
      const entries = Array.isArray(o.providers)
        ? o.providers.filter((x) => x && x.id).map((x) => [x.id, x])
        : Object.entries(o.providers);
      for (const [id, spec] of entries) {
        if (!spec || typeof spec !== 'object') continue;
        try {
          // ★ 若 o.providers[id] 正是当前激活的顶层供应商，缺失的端点/协议/密钥必须继承 defaultProfile，
          //   严禁空字段回退到 DEFAULT_BASE（否则中转站点保存一次模型清单就会被洗回 api.deepseek.com 报 401！）
          const isSameAsActive = String(id || spec.provider || '').trim() === defaultProfile.id;
          const mergedSpec = isSameAsActive
            ? {
                ...spec,
                protocol: spec.protocol || defaultProfile.protocol,
                baseUrl: (typeof spec.baseUrl === 'string' && spec.baseUrl.trim()) ? spec.baseUrl : defaultProfile.baseUrl,
                apiKey: (typeof spec.apiKey === 'string' && spec.apiKey.trim()) ? spec.apiKey : defaultProfile.apiKey,
                apiKeySource: spec.apiKeySource || (spec.apiKey ? 'config' : defaultProfile.apiKeySource),
                apiKeyRef: (typeof spec.apiKeyRef === 'string' && spec.apiKeyRef.trim()) ? spec.apiKeyRef : defaultProfile.apiKeyRef,
                model: (typeof spec.model === 'string' && spec.model.trim())
                  ? spec.model
                  : ((typeof spec.defaultModel === 'string' && spec.defaultModel.trim()) ? spec.defaultModel : defaultProfile.model),
                maxTokens: spec.maxTokens != null ? spec.maxTokens : defaultProfile.maxTokens,
                temperature: spec.temperature != null ? spec.temperature : defaultProfile.temperature,
                authStyle: (typeof spec.authStyle === 'string' && spec.authStyle.trim()) ? spec.authStyle : defaultProfile.authStyle,
              }
            : spec;
          const prof = normalizeProviderProfile(id, mergedSpec, nextExplicitAuthStyle);
          nextProviders.set(prof.id, prof);
        } catch { /* 坏 provider 项跳过，不炸启动或热重载 */ }
      }
    }

    // 全部计算完成后一次性原子提交，保留 this.stat 不丢失
    this.protocol = nextProtocol;
    this.provider = nextProvider;
    this.providerName = nextProviderName;
    this.baseUrl = nextBaseUrl;
    this.apiKey = nextApiKey;
    this.model = nextModel;
    this.contextWindow = nextContextWindow;
    this.modelWindows = nextModelWindows;
    this.maxTokens = nextMaxTokens;
    this.temperature = nextTemperature;
    this.reasoningEffort = nextReasoningEffort;
    this.promptCache = nextPromptCache;
    this.promptCacheKey = nextPromptCacheKey;
    this.preserveStablePrefixBoundary = nextPreserveStablePrefixBoundary;
    this.tailBoundaryMode = nextTailBoundaryMode;
    this._explicitAuthStyle = nextExplicitAuthStyle;
    this.authStyle = nextAuthStyle;
    this.stream = nextStream;
    this.providers = nextProviders;

    return {
      ok: true,
      provider: this.provider,
      protocol: this.protocol,
      model: this.model,
      ready: this.ready(),
    };
  }

  /** 按「地址 + 模型」缓存上游元数据接口拉取到的上下文窗口：{ contextWindow:number|null, fetchedAt:number }。 */
  #upstreamContextWindows = new Map();
  /** 上游上下文窗口并发探测去重表。 */
  #upstreamWindowInflight = new Map();
  /** 拒收「工具结果 → user」的严格模板端点（地址 + 模型）；记住后包尾直接并进工具结果，不再先吃一次 400。 */
  #strictTailTemplates = new Set();
  /** 拒收输入消息里带 reasoning_content 的 OpenAI 兼容端点（地址 + 模型）；记住后直接剥离不再吃 400。 */
  #noInputReasoningContent = new Set();
  /** 拒收 `reasoning_effort` 参数的端点（地址 + 模型）；记住后不再发送该字段，避免每轮先吃一次 400。 */
  #noReasoningEffortEndpoints = new Set();
  /** 按「地址 + 模型」缓存 strictNoThinking(off) 实测有效的关闭思考方言：'reasoning_effort_none' | 'thinking_disabled' | 'omit'。 */
  #offThinkingModes = new Map();
  /** 拒收 Gemini thinkingConfig(thinkingBudget:0) 的端点；记住后直接省略不吃 400。 */
  #noGeminiThinkingOff = new Set();
  /** 按「协议 + 地址 + 模型 + promptCacheKey」记录最近一次无正文缓存边界诊断，用于计算跨步最长一致前缀。 */
  #cacheBoundaryHistory = new Map();

  #cacheBoundaryHistoryKey(prof) {
    return [
      String((prof && prof.protocol) || this.protocol || 'openai'),
      String((prof && prof.baseUrl) || this.baseUrl || ''),
      String((prof && prof.model) || this.model || ''),
      String((prof && prof.promptCacheKey) || ''),
    ].join('\n');
  }

  #finalizeCacheBoundary(body, prof, usage = null) {
    if (!body || typeof body !== 'object') return null;
    const baseMeta = readCacheBoundaryMeta(body);
    const key = this.#cacheBoundaryHistoryKey(prof);
    const prev = this.#cacheBoundaryHistory.get(key) || null;
    let diag;
    if (baseMeta && baseMeta.stablePrefix && Array.isArray(baseMeta.stablePrefix.messageFingerprints)) {
      const prevStableFps = prev && prev.stablePrefix && Array.isArray(prev.stablePrefix.messageFingerprints)
        ? prev.stablePrefix.messageFingerprints
        : null;
      const prevWireFps = prev && prev.stablePrefix && Array.isArray(prev.stablePrefix.wireMessageFingerprints)
        ? prev.stablePrefix.wireMessageFingerprints
        : null;
      const hasPrevious = Boolean(prevStableFps && prevWireFps);
      const toolsMatched = hasPrevious
        ? ((prev.stablePrefix.toolsFingerprint || null) === (baseMeta.stablePrefix.toolsFingerprint || null))
        : null;
      const lcpStable = hasPrevious && toolsMatched !== false
        ? longestCommonPrefixLength(prevStableFps, baseMeta.stablePrefix.messageFingerprints)
        : 0;
      const lcpWire = hasPrevious && toolsMatched !== false
        ? longestCommonPrefixLength(prevWireFps, baseMeta.stablePrefix.wireMessageFingerprints)
        : 0;
      const prevStableCount = prevStableFps ? prevStableFps.length : 0;
      const prevWireCount = prevWireFps ? prevWireFps.length : 0;
      const cachedTokens = usage && Number.isFinite(Number(usage.cacheReadTokens))
        ? Number(usage.cacheReadTokens)
        : null;
      const promptTokens = usage && Number.isFinite(Number(usage.promptTokens ?? usage.inputTokens))
        ? Number(usage.promptTokens ?? usage.inputTokens)
        : null;
      diag = {
        ...baseMeta,
        provider: (prof && prof.id) || baseMeta.provider || this.provider || null,
        model: (prof && prof.model) || baseMeta.model || body.model || null,
        at: new Date().toISOString(),
        prefixContinuity: {
          hasPrevious,
          toolsMatched,
          stablePrefixExactMatch: Boolean(hasPrevious && toolsMatched !== false && lcpStable === prevStableCount),
          longestCommonStableMessages: lcpStable,
          longestCommonWireMessages: lcpWire,
          previousStableMessages: prevStableCount,
          previousWireMessages: prevWireCount,
          stablePrefixMatchRatio: prevStableCount > 0 ? Number((lcpStable / prevStableCount).toFixed(4)) : 0,
          wirePrefixMatchRatio: prevWireCount > 0 ? Number((lcpWire / prevWireCount).toFixed(4)) : 0,
          tailDisruptedWirePrefix: Boolean(hasPrevious && lcpWire < lcpStable),
        },
        cacheUsage: usage
          ? {
              status: 'available',
              promptTokens,
              cachedTokens,
              cacheReadTokens: cachedTokens,
              cacheWriteTokens: Number.isFinite(Number(usage.cacheWriteTokens)) ? Number(usage.cacheWriteTokens) : 0,
              cacheMissTokens: Number.isFinite(Number(usage.cacheMissTokens)) ? Number(usage.cacheMissTokens) : null,
              cacheHitRatio: Number.isFinite(Number(usage.cacheHitRatio)) ? Number(usage.cacheHitRatio) : null,
            }
          : baseMeta.cacheUsage,
      };
    } else {
      diag = computeCacheBoundaryDiagnostics(body, {
        protocol: (prof && prof.protocol) || 'openai',
        tools: body.tools,
        previous: prev,
        usage,
        model: (prof && prof.model) || body.model || null,
        provider: (prof && prof.id) || this.provider || null,
      });
    }
    if (this.#cacheBoundaryHistory.size >= 64 && !this.#cacheBoundaryHistory.has(key)) {
      this.#cacheBoundaryHistory.clear();
    }
    this.#cacheBoundaryHistory.set(key, diag);
    this.stat.cacheBoundary = diag;
    return diag;
  }

  /** 返回最近一次调用的缓存边界诊断统计（无正文、无密钥）。 */
  getCacheBoundaryDiagnostics() {
    return this.stat.cacheBoundary || null;
  }

  #rememberOffThinkingMode(prof, mode) {
    const key = strictTemplateKey(prof);
    if (!key || !mode) return;
    if (this.#offThinkingModes.size >= 64 && !this.#offThinkingModes.has(key)) {
      this.#offThinkingModes.clear();
    }
    this.#offThinkingModes.set(key, mode);
  }

  /** 解析单次调用最终生效的供应商档案（支持传 provider / model / protocol / baseUrl / apiKey / reasoningEffort 覆盖）。 */
  resolveProfile(callOpts) {
    const c = callOpts && typeof callOpts === 'object' ? callOpts : {};
    const activeProviderProf = (this.providers && this.provider && this.providers.has(this.provider))
      ? this.providers.get(this.provider)
      : null;
    const defaultProf = {
      ...(activeProviderProf || {}),
      id: this.provider,
      name: this.providerName,
      protocol: this.protocol,
      baseUrl: this.baseUrl,
      apiKey: this.apiKey,
      model: this.model,
      maxTokens: this.maxTokens,
      temperature: this.temperature,
      reasoningEffort: this.reasoningEffort || '',
      promptCache: this.promptCache,
      promptCacheKey: this.promptCacheKey || '',
      authStyle: this.authStyle,
      modelOverrides: (activeProviderProf && activeProviderProf.modelOverrides) ? activeProviderProf.modelOverrides : {},
      modelContextWindows: (activeProviderProf && activeProviderProf.modelContextWindows) ? activeProviderProf.modelContextWindows : {},
      contextWindow: (activeProviderProf && activeProviderProf.contextWindow) ?? this.contextWindow ?? null,
      signal: null,
    };

    const reqProvider = c.provider ? String(c.provider).trim() : '';
    let baseProf = defaultProf;
    if (reqProvider && this.providers.has(reqProvider)) {
      baseProf = this.providers.get(reqProvider);
    } else if (reqProvider) {
      const preset = resolveProviderPreset(reqProvider);
      if (preset && this.providers.has(preset.id)) {
        baseProf = this.providers.get(preset.id);
      } else if (c.apiKey || c.baseUrl || (preset && isKeylessProfile(preset))) {
        const resolvedId = (preset && preset.id) || reqProvider;
        const protocol = c.protocol ? normalizeProtocol(c.protocol) : (preset ? normalizeProtocol(preset.protocol) : this.protocol);
        baseProf = {
          id: resolvedId,
          name: (preset && preset.name) || reqProvider,
          protocol,
          baseUrl: normalizeBaseUrl(c.baseUrl, protocol, resolvedId),
          apiKey: c.apiKey || '',
          model: c.model || (preset && preset.models[0] && preset.models[0].id) || this.model,
          maxTokens: this.maxTokens,
          temperature: this.temperature,
          authStyle: this._explicitAuthStyle || defaultAuthStyleFor(protocol),
          modelOverrides: {},
          modelContextWindows: {},
          contextWindow: null,
        };
      }
    }

    const protocol = c.protocol ? normalizeProtocol(c.protocol) : baseProf.protocol;
    const baseUrl = c.baseUrl != null && String(c.baseUrl).trim()
      ? normalizeBaseUrl(c.baseUrl, protocol, baseProf.id)
      : baseProf.baseUrl;
    const explicitCallAuth = c.authStyle != null && String(c.authStyle).trim()
      ? String(c.authStyle).trim().toLowerCase()
      : '';
    // 如果调用时切了协议且没显式指定 authStyle，按新协议取默认值（而不是沿用旧协议默认）
    const resolvedAuthStyle = explicitCallAuth
      || (c.protocol && protocol !== baseProf.protocol ? (this._explicitAuthStyle || defaultAuthStyleFor(protocol)) : (baseProf.authStyle || defaultAuthStyleFor(protocol)));
    const resolvedModel = c.model ? String(c.model) : baseProf.model;
    const modelOv = (baseProf.modelOverrides && resolvedModel && baseProf.modelOverrides[resolvedModel]) || null;
    const rawEffort = c.reasoningEffort !== undefined
      ? c.reasoningEffort
      : ((modelOv && modelOv.defaultReasoningEffort) ? modelOv.defaultReasoningEffort : this.reasoningEffort);
    const resolvedEffort = normalizeReasoningEffort(rawEffort);
    const baseMaxTokens = baseProf.maxTokens != null ? Number(baseProf.maxTokens) : this.maxTokens;
    const resolvedMaxTokens = c.maxTokens != null
      ? Number(c.maxTokens)
      : ((modelOv && Number(modelOv.maxTokens) >= 256) ? Number(modelOv.maxTokens) : baseMaxTokens);
    const resolvedStrictNoThinking = Boolean(c.strictNoThinking) || Boolean(modelOv && modelOv.disableThinkingCompat);
    const resolvedContextWindow = (modelOv && Number(modelOv.contextWindow) >= 2048)
      ? Math.floor(Number(modelOv.contextWindow))
      : ((baseProf.modelContextWindows && resolvedModel && Number(baseProf.modelContextWindows[resolvedModel]) >= 2048)
          ? Math.floor(Number(baseProf.modelContextWindows[resolvedModel]))
          : (Number(baseProf.contextWindow) >= 2048 ? Math.floor(Number(baseProf.contextWindow)) : null));
    const resolvedCacheKey = c.promptCacheKey !== undefined
      ? String(c.promptCacheKey || '').trim()
      : (this.promptCacheKey || '');
    return {
      id: baseProf.id,
      name: baseProf.name,
      protocol,
      baseUrl,
      apiKey: c.apiKey != null ? String(c.apiKey) : baseProf.apiKey,
      model: resolvedModel,
      maxTokens: resolvedMaxTokens,
      contextWindow: resolvedContextWindow,
      temperature: c.temperature != null ? Number(c.temperature) : baseProf.temperature,
      reasoningEffort: resolvedEffort,
      strictNoThinking: resolvedStrictNoThinking,
      promptCache: c.promptCache !== undefined ? Boolean(c.promptCache) : this.promptCache,
      promptCacheKey: resolvedCacheKey,
      preserveStablePrefixBoundary: c.preserveStablePrefixBoundary !== undefined
        ? c.preserveStablePrefixBoundary
        : (this.preserveStablePrefixBoundary !== undefined ? this.preserveStablePrefixBoundary : false),
      tailBoundaryMode: c.tailBoundaryMode !== undefined
        ? normalizeTailBoundaryMode({ tailBoundaryMode: c.tailBoundaryMode })
        : (c.preserveStablePrefixBoundary !== undefined
          ? normalizeTailBoundaryMode({ preserveStablePrefixBoundary: c.preserveStablePrefixBoundary })
          : (this.tailBoundaryMode || 'default')),
      authStyle: resolvedAuthStyle,
      signal: c.signal || null,
      // ★ 包尾（agent/runtime-tail.mjs）：只随单次调用走，由各协议的报文组装接在正文最后
      runtimeTail: resolveRuntimeTail(c.runtimeTail),
    };
  }

  /** 是否至少有一个可用供应商（或默认配置已配 key；本机免 key 端点也算 —— 见 isKeylessProfile）。 */
  ready(providerId) {
    if (providerId) {
      const key = String(providerId).trim();
      let p = this.providers.get(key);
      if (!p) {
        const preset = resolveProviderPreset(key);
        if (preset) p = this.providers.get(preset.id);
      }
      return Boolean(p && p.enabled && p.baseUrl && (p.apiKey || isKeylessProfile(p)));
    }
    if (this.baseUrl && (this.apiKey || isKeylessProfile({ id: this.provider, baseUrl: this.baseUrl, protocol: this.protocol }))) return true;
    for (const p of this.providers.values()) {
      if (p.enabled && p.baseUrl && (p.apiKey || isKeylessProfile(p))) return true;
    }
    return false;
  }

  /** 返回所有已配供应商与内置预设清单（绝不含密钥原文，附带逐模型完整能力档案）。 */
  listProviders() {
    const seen = new Set();
    const out = [];
    for (const p of this.providers.values()) {
      seen.add(p.id);
      const modelProfiles = p.models.map((mid) => {
        const info = this.resolveModelInfo(p.id, mid);
        return {
          id: mid,
          label: info.label || info.name || mid,
          inputModalities: info.inputModalities || ['text'],
          supportsVision: Boolean(info.supportsVision),
          contextWindow: info.contextWindow,
          contextWindowSource: info.contextWindowSource || 'default',
          maxTokens: info.maxTokens,
          supportsReasoning: Boolean(info.supportsReasoning),
          reasoningEfforts: Array.isArray(info.reasoningEfforts) ? info.reasoningEfforts : [],
          defaultReasoningEffort: info.defaultReasoningEffort || 'off',
          disableThinkingCompat: Boolean(info.disableThinkingCompat),
          hasCustomOverride: Boolean(info.hasCustomOverride),
        };
      });
      out.push({
        id: p.id,
        name: p.name,
        protocol: p.protocol,
        baseUrl: p.baseUrl,
        defaultModel: p.model,
        models: p.models.slice(),
        modelProfiles,
        configured: Boolean(p.enabled && p.baseUrl && (p.apiKey || isKeylessProfile(p))),
        keyless: isKeylessProfile(p),
        active: p.id === this.provider,
        apiKeySource: p.apiKeySource || (p.apiKey ? 'config' : 'none'),
        preset: Boolean(resolveProviderPreset(p.id)),
        custom: Boolean(p.custom),
        createdAt: Number(p.createdAt || 0),
      });
    }
    for (const pre of PROVIDER_PRESETS) {
      if (seen.has(pre.id)) continue;
      const modelProfiles = pre.models.map((m) => {
        const info = this.resolveModelInfo(pre.id, m.id);
        return {
          id: m.id,
          label: info.label || info.name || m.id,
          inputModalities: info.inputModalities || ['text'],
          supportsVision: Boolean(info.supportsVision),
          contextWindow: info.contextWindow,
          contextWindowSource: info.contextWindowSource || 'preset',
          maxTokens: info.maxTokens,
          supportsReasoning: Boolean(info.supportsReasoning),
          reasoningEfforts: Array.isArray(info.reasoningEfforts) ? info.reasoningEfforts : [],
          defaultReasoningEffort: info.defaultReasoningEffort || 'off',
          disableThinkingCompat: false,
          hasCustomOverride: false,
        };
      });
      out.push({
        id: pre.id,
        name: pre.name,
        protocol: pre.protocol,
        baseUrl: pre.baseUrl,
        defaultModel: pre.models[0] ? pre.models[0].id : '',
        models: pre.models.map((m) => m.id),
        modelProfiles,
        configured: false,
        keyless: isKeylessProfile(pre),
        active: false,
        apiKeySource: 'none',
        preset: true,
        custom: false,
        createdAt: 0,
      });
    }
    return out;
  }

  /** 返回当前已配与可用的模型列表。 */
  listModels(filterProvider) {
    const out = [];
    const want = filterProvider ? String(filterProvider).trim() : '';
    for (const p of this.providers.values()) {
      if (want && p.id !== want) continue;
      if (!p.enabled) continue;
      const list = p.models.length ? p.models : (p.model ? [p.model] : []);
      for (const m of list) {
        const info = this.resolveModelInfo(p.id, m);
        out.push({
          id: m,
          provider: p.id,
          providerName: p.name,
          protocol: p.protocol,
          model: m,
          name: info.label || info.name || m,
          label: info.label || info.name || m,
          configured: Boolean(p.baseUrl && (p.apiKey || isKeylessProfile(p))),
          inputModalities: info.inputModalities || ['text'],
          supportsVision: Boolean(info.supportsVision),
          reasoning: info.reasoning,
          supportsReasoning: Boolean(info.supportsReasoning),
          reasoningEfforts: Array.isArray(info.reasoningEfforts) ? info.reasoningEfforts : [],
          defaultReasoningEffort: info.defaultReasoningEffort || 'off',
          supportsCache: Boolean(info.supportsCache),
          contextWindow: info.contextWindow,
          contextWindowSource: info.contextWindowSource || 'default',
          maxTokens: info.maxTokens,
          disableThinkingCompat: Boolean(info.disableThinkingCompat),
          hasCustomOverride: Boolean(info.hasCustomOverride),
        });
      }
    }
    return out;
  }

  /** 同步读取已缓存的上游接口上下文窗口（零 I/O，命中返回正整数，否则返回 null）。 */
  getCachedUpstreamContextWindow(providerId, modelId) {
    const pid = String(providerId || this.provider || '').trim();
    const mid = String(modelId || this.model || '').trim();
    if (!mid) return null;
    const prof = this.resolveProfile({ ...(pid ? { provider: pid } : {}), model: mid });
    const key = strictTemplateKey(prof);
    const hit = this.#upstreamContextWindows.get(key);
    if (!hit) return null;
    const ttl = hit.contextWindow ? (30 * 60 * 1000) : (10 * 60 * 1000);
    if (Date.now() - hit.fetchedAt > ttl) return null;
    return hit.contextWindow || null;
  }

  /** 将从上游 /models 等探针拿到的模型上下文窗口记入内存缓存（供 resolveModelInfo 直接命中）。 */
  recordUpstreamContextWindow(providerId, modelId, contextWindow, baseUrlOverride = '') {
    const win = validPositiveWindow(contextWindow);
    const pid = String(providerId || this.provider || '').trim();
    const mid = String(modelId || this.model || '').trim();
    if (!win || !mid) return false;
    const prof = this.resolveProfile({
      ...(pid ? { provider: pid } : {}),
      model: mid,
      ...(baseUrlOverride ? { baseUrl: baseUrlOverride } : {}),
    });
    const key = strictTemplateKey(prof);
    if (this.#upstreamContextWindows.size >= 128 && !this.#upstreamContextWindows.has(key)) {
      this.#upstreamContextWindows.clear();
    }
    this.#upstreamContextWindows.set(key, { contextWindow: win, fetchedAt: Date.now() });
    return true;
  }

  /** 主动从当前上游只读元数据接口拉取模型上下文窗口并缓存。 */
  async probeUpstreamContextWindow({ providerId = '', modelId = '', force = false, timeoutMs = 4000 } = {}) {
    const pid = String(providerId || this.provider || '').trim();
    const mid = String(modelId || this.model || '').trim();
    if (!mid) return null;

    let prof;
    try {
      prof = this.resolveProfile({ ...(pid ? { provider: pid } : {}), model: mid });
    } catch {
      return null;
    }
    if (!prof.baseUrl || (!prof.apiKey && !isKeylessProfile(prof))) return null;

    const key = strictTemplateKey(prof);
    if (!force) {
      const cached = this.#upstreamContextWindows.get(key);
      if (cached) {
        const ttl = cached.contextWindow ? (30 * 60 * 1000) : (10 * 60 * 1000);
        if (Date.now() - cached.fetchedAt <= ttl) return cached.contextWindow || null;
      }
      const inflight = this.#upstreamWindowInflight.get(key);
      if (inflight) return inflight;
    }

    const run = (async () => {
      const maxWait = Math.max(500, Math.min(12000, Number(timeoutMs) || 4000));
      const fetchJsonSafe = async (targetUrl, fetchInit) => {
        try {
          const r = await fetch(targetUrl, {
            ...fetchInit,
            redirect: 'error',
            signal: AbortSignal.timeout(maxWait),
          });
          if (!r.ok) return null;
          const txt = await r.text();
          if (!txt || Buffer.byteLength(txt, 'utf8') > 2 * 1024 * 1024) return null;
          return JSON.parse(txt);
        } catch {
          return null;
        }
      };

      const cleanBase = String(prof.baseUrl || '').replace(/\/+$/, '');
      const hdrs = { ...this.headers(prof), Accept: 'application/json' };
      let win = null;

      if (prof.protocol === 'gemini') {
        const dPayload = await fetchJsonSafe(`${cleanBase}/models/${encodeURIComponent(mid)}`, { method: 'GET', headers: hdrs });
        win = extractUpstreamContextWindowFromModelPayload(dPayload, mid);
        if (!win) {
          const lPayload = await fetchJsonSafe(`${cleanBase}/models`, { method: 'GET', headers: hdrs });
          win = extractUpstreamContextWindowFromModelPayload(lPayload, mid);
        }
      } else if (prof.protocol === 'anthropic') {
        const modelsRoot = cleanBase.endsWith('/v1') ? `${cleanBase}/models` : `${cleanBase}/v1/models`;
        const dPayload = await fetchJsonSafe(`${modelsRoot}/${encodeURIComponent(mid)}`, { method: 'GET', headers: hdrs });
        win = extractUpstreamContextWindowFromModelPayload(dPayload, mid);
        if (!win) {
          const lPayload = await fetchJsonSafe(modelsRoot, { method: 'GET', headers: hdrs });
          win = extractUpstreamContextWindowFromModelPayload(lPayload, mid);
        }
      } else {
        const looksOllama = prof.id === 'ollama' || /:11434(?:\/|$)/.test(cleanBase);
        if (looksOllama) {
          try {
            const origin = new URL(cleanBase).origin;
            const showPayload = await fetchJsonSafe(`${origin}/api/show`, {
              method: 'POST',
              headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
              body: JSON.stringify({ name: mid }),
            });
            win = extractUpstreamContextWindowFromModelPayload(showPayload, mid);
          } catch { /* ignore */ }
        }
        if (!win) {
          const lPayload = await fetchJsonSafe(`${cleanBase}/models`, { method: 'GET', headers: hdrs });
          win = extractUpstreamContextWindowFromModelPayload(lPayload, mid);
        }
        if (!win) {
          const dPayload = await fetchJsonSafe(`${cleanBase}/models/${encodeURIComponent(mid)}`, { method: 'GET', headers: hdrs });
          win = extractUpstreamContextWindowFromModelPayload(dPayload, mid);
        }
      }

      if (this.#upstreamContextWindows.size >= 128 && !this.#upstreamContextWindows.has(key)) {
        this.#upstreamContextWindows.clear();
      }
      this.#upstreamContextWindows.set(key, { contextWindow: win || null, fetchedAt: Date.now() });
      return win || null;
    })();

    this.#upstreamWindowInflight.set(key, run);
    try {
      return await run;
    } finally {
      this.#upstreamWindowInflight.delete(key);
    }
  }

  /** 解析单个模型的能力元数据（用户逐模型自定义 > 上游缓存 > 静态预设 > 保守默认）。 */
  resolveModelInfo(providerId, modelId) {
    const pid = String(providerId || this.provider || '').trim();
    const mid = String(modelId || this.model || '').trim();
    const base = resolveStaticModelInfo(pid, mid);

    const prof = pid && this.providers ? this.providers.get(pid) : null;
    const rawOv = (prof && prof.modelOverrides && mid && prof.modelOverrides[mid]) ? { ...prof.modelOverrides[mid] } : null;

    let userWin = rawOv ? validPositiveWindow(rawOv.contextWindow) : null;
    if (!userWin && prof && prof.modelContextWindows && mid) {
      userWin = validPositiveWindow(prof.modelContextWindows[mid]);
    }
    if (!userWin && this.modelWindows && mid) {
      userWin = validPositiveWindow(pid ? this.modelWindows[`${pid}/${mid}`] : null) || validPositiveWindow(this.modelWindows[mid]);
    }
    if (!userWin && prof) {
      userWin = validPositiveWindow(prof.contextWindow);
    }
    if (!userWin && (!pid || pid === this.provider)) {
      userWin = validPositiveWindow(this.contextWindow);
    }

    const effectiveOv = rawOv || userWin
      ? { ...(rawOv || { id: mid, hasCustomOverride: true }), ...(userWin ? { contextWindow: userWin } : {}) }
      : null;

    const upstreamWin = this.getCachedUpstreamContextWindow(pid, mid);
    const upstreamObj = upstreamWin ? { contextWindow: upstreamWin } : null;

    const merged = mergeModelProfile(base, effectiveOv, upstreamObj);
    if (!userWin && !upstreamWin && base.contextWindowSource !== 'preset') {
      merged.contextWindow = DEFAULT_FALLBACK_CONTEXT_WINDOW;
      merged.contextWindowSource = 'default';
    }
    return merged;
  }

  /** 只读运行统计（绝不含密钥）。 */
  stats() {
    const u = this.stat.usage;
    return {
      ready: this.ready(),
      provider: this.provider,
      providerName: this.providerName,
      protocol: this.protocol,
      model: this.model,
      configuredProviders: [...this.providers.values()].filter((p) => p.enabled && (p.apiKey || isKeylessProfile(p))).map((p) => p.id),
      calls: this.stat.calls,
      failures: this.stat.failures,
      lastCallAt: this.stat.lastCallAt,
      lastOkAt: this.stat.lastOkAt,
      lastLatencyMs: this.stat.lastLatencyMs,
      lastError: this.stat.lastError,
      lastErrorAt: this.stat.lastErrorAt,
      usage: u
        ? {
            status: 'ok',
            protocol: u.protocol,
            inputTokens: u.inputTokens,
            outputTokens: u.outputTokens,
            promptTokens: u.promptTokens,
            completionTokens: u.completionTokens,
            cacheReadTokens: u.cacheReadTokens,
            cacheWriteTokens: u.cacheWriteTokens,
            cacheMissTokens: u.cacheMissTokens,
            cacheHitRatio: u.cacheHitRatio,
            totalTokens: u.totalTokens,
            at: u.at,
          }
        : { status: 'unavailable', reason: '还没有拿到过 usage（协议没回这个字段）' },
      cacheBoundary: this.stat.cacheBoundary || null,
    };
  }

  /**
   * 记一次调用的用量。
   * ★ acc = 本次 chat() 自己的用量账本（{ seq, usage }）：同一个客户端上并发调用时，
   *   各调用的流式分片（Anthropic 的 message_start / message_delta 分两次到）只合并进自己的账本，
   *   不再按「全局最新 callSeq」记 —— 否则 A 的用量会记到后开始的 B 头上，chat() 返回值与遥测一起串号。
   *   this.stat.usage 仍是「最近一次记到的用量」（stats() 展示用），usageSeq 记的是它所属调用的序号。
   */
  #recordUsage(protocol, raw, acc = null) {
    if (!raw || typeof raw !== 'object') return;
    const pick = (...vals) => { for (const v of vals) if (Number.isFinite(v)) return v; return null; };
    const prompt = pick(raw.prompt_tokens, raw.input_tokens, raw.promptTokenCount);
    const completion = pick(raw.completion_tokens, raw.output_tokens, raw.candidatesTokenCount);
    // ★ 严格分离 cacheRead（仅读命中）与 cacheWrite（新建缓存写入），绝不再把 cache_creation 混进 cacheRead！
    const cacheRead = pick(
      raw.cache_read_input_tokens,
      raw.prompt_cache_hit_tokens,
      raw.prompt_tokens_details && raw.prompt_tokens_details.cached_tokens,
      raw.cachedContentTokenCount,
    );
    const cacheWrite = pick(
      raw.cache_creation_input_tokens,
      raw.prompt_tokens_details && raw.prompt_tokens_details.cache_creation_tokens,
    );
    const explicitMiss = pick(raw.prompt_cache_miss_tokens);
    const total = pick(raw.total_tokens, raw.totalTokenCount);
    if (prompt == null && completion == null && total == null && cacheRead == null && cacheWrite == null) return;

    const seq = acc ? acc.seq : this.stat.callSeq;
    const prev = acc
      ? acc.usage
      : ((this.stat.usage && this.stat.usageSeq === seq) ? this.stat.usage : null);
    const rawInput = prompt != null ? prompt : (prev ? prev._rawInputTokens : null);
    const outTok = completion != null ? completion : (prev ? prev.outputTokens : null);
    const readTok = cacheRead != null ? cacheRead : (prev ? prev.cacheReadTokens : 0);
    const writeTok = cacheWrite != null ? cacheWrite : (prev ? prev.cacheWriteTokens : 0);

    // Anthropic 的 input_tokens 不含 cache_read_input_tokens 与 cache_creation_input_tokens，需合并计算有效输入口径；
    // OpenAI / DeepSeek / Gemini 的 prompt_tokens 已包含缓存命中部分。
    let effectiveInput = rawInput;
    let missTok = explicitMiss;
    if (protocol === 'anthropic') {
      if (rawInput != null || readTok > 0 || writeTok > 0) {
        const uncached = rawInput != null ? rawInput : 0;
        effectiveInput = uncached + (readTok || 0) + (writeTok || 0);
        if (missTok == null) missTok = uncached + (writeTok || 0);
      }
    } else if (missTok == null && rawInput != null) {
      missTok = Math.max(0, rawInput - (readTok || 0));
    }

    const hitRatio = (effectiveInput != null && effectiveInput > 0)
      ? Math.max(0, Math.min(1, Number(((readTok || 0) / effectiveInput).toFixed(6))))
      : 0;

    const totalTok = total != null
      ? total
      : ((effectiveInput != null && outTok != null) ? effectiveInput + outTok : (prev ? prev.totalTokens : null));

    const rec = {
      protocol,
      _rawInputTokens: rawInput,
      inputTokens: effectiveInput,
      outputTokens: outTok,
      promptTokens: effectiveInput,
      completionTokens: outTok,
      cacheReadTokens: readTok || 0,
      cacheWriteTokens: writeTok || 0,
      cacheMissTokens: missTok != null ? missTok : (prev ? prev.cacheMissTokens : null),
      cacheHitRatio: hitRatio,
      totalTokens: totalTok,
      at: new Date().toISOString(),
    };
    if (acc) acc.usage = rec;
    this.stat.usage = rec;
    this.stat.usageSeq = seq;
  }

  /** 本次会用到的端点（排障/验收里要能直接看到） */
  endpoint(profOverride) {
    const prof = profOverride || { protocol: this.protocol, baseUrl: this.baseUrl, model: this.model };
    if (prof.protocol === 'anthropic') {
      return prof.baseUrl + (prof.baseUrl.endsWith('/v1') ? '/messages' : '/v1/messages');
    }
    if (prof.protocol === 'gemini') {
      const m = encodeURIComponent(prof.model || 'gemini-2.5-flash');
      return prof.baseUrl + '/models/' + m + (this.stream ? ':streamGenerateContent?alt=sse' : ':generateContent');
    }
    return prof.baseUrl + '/chat/completions';
  }

  headers(profOverride) {
    const prof = profOverride || { protocol: this.protocol, apiKey: this.apiKey, authStyle: this.authStyle };
    if (prof.protocol === 'anthropic') {
      const style = String(prof.authStyle || defaultAuthStyleFor('anthropic')).toLowerCase();
      const h = {
        'content-type': 'application/json',
        'anthropic-version': ANTHROPIC_VERSION,
      };
      if (style !== 'bearer') h['x-api-key'] = prof.apiKey;
      if (style === 'bearer' || style === 'both') h['authorization'] = 'Bearer ' + prof.apiKey;
      return h;
    }
    if (prof.protocol === 'gemini') {
      return {
        'Content-Type': 'application/json',
        'x-goog-api-key': prof.apiKey,
      };
    }
    return {
      'Content-Type': 'application/json',
      'Authorization': 'Bearer ' + prof.apiKey,
    };
  }

  /**
   * 一次调用。
   * @param messages  OpenAI 格式的消息数组
   * @param tools     工具 spec 数组（可为空）
   * @param onDelta   流式回调 (chunk) => void，chunk = { type:'text'|'reasoning', delta }
   * @param callOpts  可选覆盖：{ provider, model, protocol, baseUrl, apiKey, maxTokens, temperature, reasoningEffort }
   */
  async chat(messages, tools, onDelta, callOpts) {
    const t0 = Date.now();
    this.stat.callSeq++;
    this.stat.calls++;
    this.stat.lastCallAt = new Date(t0).toISOString();
    // ★ 本次调用自己的用量账本：并发调用各记各的（见 #recordUsage）
    const usageAcc = { seq: this.stat.callSeq, usage: null };
    // ★ Powertools 请求遥测：只观察时间 / 用量 / 结果，不碰提示词与回复；记账出错不影响调用
    const tap = tapLlmRequest(this, callOpts, onDelta);
    onDelta = tap.onDelta;
    try {
      const prof = this.resolveProfile(callOpts);
      if (!prof.baseUrl || !prof.apiKey) {
        // 本机免 key 端点（Ollama / LM Studio / vLLM / 任何回环地址服务）给占位 key
        if (isKeylessProfile(prof)) prof.apiKey = prof.apiKey || 'local';
        else throw new Error('LLM 未配置：缺 baseUrl 或 apiKey（provider=' + prof.id + '）');
      }
      let r;
      // Recheck immediately before each physical POST, including protocol
      // fallbacks that do not go through chatRetry. Never put the local
      // callback in a provider profile, tool definition or request body.
      const check = callOpts?.isContextCurrent;
      const sendRequest = typeof check !== 'function' ? fetch : (url, init) => {
        if (check() !== true) {
          throw Object.assign(new Error('context changed'), { name: 'AbortError', code: 'CONTEXT_CHANGED' });
        }
        return fetch(url, init);
      };
      if (prof.protocol === 'anthropic') r = await this.#chatAnthropic(messages, tools, onDelta, prof, usageAcc, sendRequest);
      else if (prof.protocol === 'gemini') r = await this.#chatGemini(messages, tools, onDelta, prof, usageAcc, sendRequest);
      else r = await this.#chatOpenAI(messages, tools, onDelta, prof, usageAcc, sendRequest);
      this.stat.lastLatencyMs = Date.now() - t0;
      this.stat.lastOkAt = new Date().toISOString();
      const u = usageAcc.usage;
      const usage = u
        ? {
            protocol: u.protocol,
            inputTokens: u.inputTokens,
            outputTokens: u.outputTokens,
            promptTokens: u.promptTokens,
            completionTokens: u.completionTokens,
            cacheReadTokens: u.cacheReadTokens,
            cacheWriteTokens: u.cacheWriteTokens,
            cacheMissTokens: u.cacheMissTokens,
            cacheHitRatio: u.cacheHitRatio,
            totalTokens: u.totalTokens,
          }
        : null;
      tap.ok(usage);
      if (usageAcc.requestBody) {
        this.#finalizeCacheBoundary(usageAcc.requestBody, prof, usage);
      }
      return { ...r, usage };
    } catch (e) {
      this.stat.failures++;
      this.stat.lastLatencyMs = Date.now() - t0;
      this.stat.lastError = safeErrorText(e);
      this.stat.lastErrorAt = new Date().toISOString();
      tap.fail(e);
      throw e;
    }
  }

  /** 构造 OpenAI / DeepSeek 请求体（含规范化 tools[]、stream_options、思考强度与可选 prompt_cache_key）。 */
  buildOpenAIBody(messages, tools, profOverride) {
    const prof = profOverride || this.resolveProfile();
    // ★ 包尾：请求 = 正文 + 包尾，按记下的包尾起点一次切开 —— 正文原样转换，包尾单独接在最后
    const req = attachRuntimeTail(messages, prof.runtimeTail);
    const stripReasoningContent = this.#noInputReasoningContent.has(strictTemplateKey(prof));
    const wireBodyMessages = toOpenAIMessages(cutRuntimeTail(req.messages, req.tailStart), { stripReasoningContent });
    const wireMessages = wireBodyMessages.slice();
    const tailPlacement = req.tail
      ? appendTailToOpenAIMessages(wireMessages, req.tail.text, {
          preserveStablePrefixBoundary: prof.preserveStablePrefixBoundary,
          tailBoundaryMode: prof.tailBoundaryMode,
        })
      : null;
    const body = {
      model: prof.model,
      messages: wireMessages,
      stream: this.stream,
      max_tokens: prof.maxTokens,
      temperature: prof.temperature,
    };
    if (tailPlacement) {
      markRuntimeTail(body, {
        protocol: 'openai',
        tailStart: req.tailStart,
        ...tailPlacement,
        chars: req.tail.chars,
        sections: req.tail.sections.map((s) => s.id),
      });
    }
    if (this.stream) {
      body.stream_options = { include_usage: true };
    }

    const eff = normalizeReasoningEffort(prof.reasoningEffort);
    if (eff) {
      if (isDeepSeekProfile(prof)) {
        const isFixedReasoner = /reasoner|(?:^|[^a-z0-9])r1(?:$|[^a-z0-9])/i.test(String(prof.model || ''));
        if (eff === 'off') {
          if (!isFixedReasoner) {
            if (prof.strictNoThinking) {
              const cachedOff = this.#offThinkingModes.get(strictTemplateKey(prof));
              if (cachedOff === 'omit') {
                // 该端点明确拒收所有关闭思考扩展字段：保持标准 OpenAI 报文
              } else if (cachedOff === 'thinking_disabled') {
                body.thinking = { type: 'disabled' };
              } else if (cachedOff === 'reasoning_effort_none') {
                body.reasoning_effort = 'none';
              } else if (isDeepSeekV4OrFlashModel(prof.model) && !isOfficialDeepSeekEndpoint(prof) && !this.#noReasoningEffortEndpoints.has(strictTemplateKey(prof))) {
                body.reasoning_effort = 'none';
              } else {
                body.thinking = { type: 'disabled' };
              }
            } else {
              body.thinking = { type: 'disabled' };
              if (!this.#noReasoningEffortEndpoints.has(strictTemplateKey(prof))) {
                body.reasoning_effort = 'none';
              }
            }
          }
        } else if (isDeepSeekV4OrFlashModel(prof.model)) {
          if (!this.#noReasoningEffortEndpoints.has(strictTemplateKey(prof))) {
            body.reasoning_effort = (eff === 'max' || eff === 'xhigh') ? 'high' : eff;
          }
          if (isOfficialDeepSeekEndpoint(prof) || this.#noReasoningEffortEndpoints.has(strictTemplateKey(prof))) {
            body.thinking = { type: 'enabled' };
          }
        } else {
          body.thinking = { type: 'enabled' };
        }
      } else {
        const isZhixin = isZhixinOrQwen4Profile(prof);
        if (eff === 'off') {
          if ((isZhixin || prof.strictNoThinking) && !this.#noReasoningEffortEndpoints.has(strictTemplateKey(prof))) {
            body.reasoning_effort = 'none';
          }
        } else if (!this.#noReasoningEffortEndpoints.has(strictTemplateKey(prof))) {
          if (isZhixin && (eff === 'max' || eff === 'xhigh')) {
            body.reasoning_effort = 'xhigh';
          } else {
            body.reasoning_effort = (eff === 'max' || eff === 'xhigh') ? 'high' : eff;
          }
        }
      }
    }

    if (prof.promptCache !== false && prof.promptCacheKey && (isNativeOpenAIProfile(prof) || prof.forcePromptCacheKey === true)) {
      body.prompt_cache_key = String(prof.promptCacheKey).slice(0, 128);
    }

    const canonTools = canonicalizeTools(tools);
    if (canonTools.length) {
      body.tools = canonTools;
      body.tool_choice = 'auto';
    }
    const boundaryDiag = computeCacheBoundaryDiagnostics(body, {
      protocol: 'openai',
      stableBodyMessages: wireBodyMessages,
      tools: body.tools,
      model: prof.model,
      provider: prof.id || this.provider,
    });
    markCacheBoundary(body, boundaryDiag);
    // ★ 这个端点之前明确拒收过「工具结果 → user」：包尾直接并进最后一条工具结果（见 #chatOpenAI 的严格模板兜底）
    if (tailPlacement && this.#strictTailTemplates.has(strictTemplateKey(prof))) {
      return mergeTailIntoToolResult(body) || body;
    }
    return body;
  }

  async #chatOpenAI(messages, tools, onDelta, prof, usageAcc, sendRequest) {
    let body = this.buildOpenAIBody(messages, tools, prof);
    if (usageAcc) usageAcc.requestBody = body;
    const url = this.endpoint(prof);
    const headers = this.headers(prof);
    const fetchOpts = (b) => ({
      method: 'POST',
      headers,
      body: JSON.stringify(b),
      ...(prof.signal ? { signal: prof.signal } : {}),
    });

    let resp = await sendRequest(url, fetchOpts(body));

    // ★ 严格聊天模板兜底（包尾改造的配套）：包尾在工具结果之后单独成一条 user，少数本地模型的模板会拒收。
    //   只在服务商明确报「角色顺序 / 模板渲染」错时，把包尾并进最后一条工具结果重发一次；成功了按「地址 + 模型」记住，
    //   之后的请求直接并（不再每步先吃一次 400）。不是这类错误就把报错原样交给下面的降级逻辑。
    if (!resp.ok && STRICT_TEMPLATE_STATUSES.has(resp.status)) {
      const merged = mergeTailIntoToolResult(body);
      if (merged) {
        const errText = await resp.text().catch(() => '');
        if (STRICT_TEMPLATE_REJECT_RE.test(errText)) {
          body = merged;
          if (usageAcc) usageAcc.requestBody = body;
          resp = await sendRequest(url, fetchOpts(body));
          if (resp.ok) {
            if (this.#strictTailTemplates.size >= 64) this.#strictTailTemplates.clear();
            this.#strictTailTemplates.add(strictTemplateKey(prof));
          }
        } else {
          resp = new Response(errText, { status: resp.status, statusText: resp.statusText, headers: resp.headers });
        }
      }
    }

    // ★ 兼容中转站与严格官方端点优雅降级：若上游不支持 stream_options / reasoning_effort / thinking / prompt_cache_key / 输入 reasoning_content 报 400/422，
    //   精确剥离不支持的扩展字段，并按「地址 + 模型」记住实测兼容的关闭思考方言与剥离偏好；上下文超长错绝不误吞重试。
    let fallbackToThinkingTried = false;
    let strippedReasoningEffort = false;
    const sentOffThinking = Boolean(
      prof.strictNoThinking
      && normalizeReasoningEffort(prof.reasoningEffort) === 'off'
      && (body.reasoning_effort === 'none' || (body.thinking && body.thinking.type === 'disabled'))
    );
    const initialOffMode = body.reasoning_effort === 'none'
      ? 'reasoning_effort_none'
      : ((body.thinking && body.thinking.type === 'disabled') ? 'thinking_disabled' : null);
    for (let attempt = 0; attempt < 2; attempt++) {
      if (resp.ok || (resp.status !== 400 && resp.status !== 422)) break;
      const hasInputReasoning = Array.isArray(body.messages)
        && body.messages.some((m) => m && typeof m.reasoning_content === 'string' && m.reasoning_content.length > 0);
      if (!(body.stream_options || body.thinking || body.prompt_cache_key || body.reasoning_effort || hasInputReasoning)) break;
      const errText = await resp.text().catch(() => '');
      if (isContextLengthOverflowError({ status: resp.status, message: errText }, 'openai')) {
        throw new Error('LLM HTTP ' + resp.status + ': ' + providerErrorExcerpt(errText));
      }
      const retryBody = { ...body };
      const hadThinking = Boolean(retryBody.thinking);
      let stripped = false;
      let strippedInputReasoning = false;
      const mentionsStreamOptions = /stream_options|include_usage/i.test(errText);
      const mentionsThinking = /thinking/i.test(errText);
      const mentionsReasoningEffort = /reasoning_effort|reasoning\s+effort/i.test(errText);
      const mentionsReasoningContent = /reasoning_content/i.test(errText);
      const mentionsPromptCacheKey = /prompt_cache_key/i.test(errText);
      const hasNamedExt = Boolean(
        (retryBody.stream_options && mentionsStreamOptions)
        || (hadThinking && mentionsThinking)
        || (retryBody.reasoning_effort && mentionsReasoningEffort)
        || (hasInputReasoning && mentionsReasoningContent)
        || (retryBody.prompt_cache_key && mentionsPromptCacheKey)
      );
      const genericUnknown = /unknown|unrecognized|extra_forbidden|not\s+supported|unsupported|invalid\s+param|unexpected|invalid\s+value|validation/i.test(errText);
      const wildcardStrip = !hasNamedExt && genericUnknown;

      const stripBodyInputReasoning = () => {
        retryBody.messages = (retryBody.messages || []).map((m) => {
          if (!m || m.reasoning_content === undefined) return m;
          const { reasoning_content: _rc, ...rest } = m;
          return rest;
        });
        stripped = true;
        strippedInputReasoning = true;
      };

      if (hasInputReasoning && (mentionsReasoningContent || wildcardStrip)) {
        stripBodyInputReasoning();
      }
      if (retryBody.stream_options && (mentionsStreamOptions || wildcardStrip)) {
        delete retryBody.stream_options;
        stripped = true;
      }
      if (hadThinking && (mentionsThinking || wildcardStrip)) {
        delete retryBody.thinking;
        stripped = true;
      }
      if (retryBody.reasoning_effort && (mentionsReasoningEffort || wildcardStrip)) {
        delete retryBody.reasoning_effort;
        stripped = true;
        strippedReasoningEffort = true;
        const wantEff = normalizeReasoningEffort(prof.reasoningEffort);
        if (
          isDeepSeekProfile(prof)
          && !hadThinking
          && !retryBody.thinking
          && !mentionsThinking
          && mentionsReasoningEffort
          && !fallbackToThinkingTried
          && wantEff
        ) {
          retryBody.thinking = { type: wantEff === 'off' ? 'disabled' : 'enabled' };
          fallbackToThinkingTried = true;
        }
      }
      if (retryBody.prompt_cache_key && (mentionsPromptCacheKey || wildcardStrip)) {
        delete retryBody.prompt_cache_key;
        stripped = true;
      }
      if (!stripped && (retryBody.stream_options || retryBody.thinking || retryBody.reasoning_effort || retryBody.prompt_cache_key || hasInputReasoning)) {
        if (retryBody.reasoning_effort) strippedReasoningEffort = true;
        delete retryBody.stream_options;
        delete retryBody.reasoning_effort;
        delete retryBody.thinking;
        delete retryBody.prompt_cache_key;
        if (hasInputReasoning) stripBodyInputReasoning();
        stripped = true;
      }
      if (stripped) {
        body = retryBody;
        if (usageAcc) usageAcc.requestBody = body;
        resp = await sendRequest(url, fetchOpts(body));
        if (resp.ok) {
          if (strippedInputReasoning) {
            if (this.#noInputReasoningContent.size >= 64) this.#noInputReasoningContent.clear();
            this.#noInputReasoningContent.add(strictTemplateKey(prof));
          }
          if (sentOffThinking) {
            const effectiveMode = body.reasoning_effort === 'none'
              ? 'reasoning_effort_none'
              : ((body.thinking && body.thinking.type === 'disabled') ? 'thinking_disabled' : 'omit');
            this.#rememberOffThinkingMode(prof, effectiveMode);
          }
        }
      } else {
        throw new Error('LLM HTTP ' + resp.status + ': ' + providerErrorExcerpt(errText));
      }
    }
    if (resp.ok && strippedReasoningEffort) {
      if (this.#noReasoningEffortEndpoints.size >= 64) this.#noReasoningEffortEndpoints.clear();
      this.#noReasoningEffortEndpoints.add(strictTemplateKey(prof));
    }

    if (!resp.ok) {
      const t = await resp.text().catch(() => '');
      throw new Error('LLM HTTP ' + resp.status + ': ' + providerErrorExcerpt(t));
    }

    const observeOffThinkingEffect = (reasoningText) => {
      if (!sentOffThinking || !initialOffMode || !isDeepSeekProfile(prof)) return;
      if (this.#offThinkingModes.has(strictTemplateKey(prof))) return;
      if (reasoningText && reasoningText.length > 0) {
        if (initialOffMode === 'reasoning_effort_none') {
          this.#rememberOffThinkingMode(prof, 'thinking_disabled');
        } else if (initialOffMode === 'thinking_disabled' && isDeepSeekV4OrFlashModel(prof.model) && !isOfficialDeepSeekEndpoint(prof)) {
          this.#rememberOffThinkingMode(prof, 'reasoning_effort_none');
        }
      } else {
        this.#rememberOffThinkingMode(prof, initialOffMode);
      }
    };

    if (!this.stream) {
      const j = await resp.json();
      if (j && j.usage) this.#recordUsage('openai', j.usage, usageAcc);
      const msg = j && j.choices && j.choices[0] && j.choices[0].message ? j.choices[0].message : {};
      const text = typeof msg.content === 'string' ? msg.content : '';
      const reasoning = typeof msg.reasoning_content === 'string' ? msg.reasoning_content : '';
      observeOffThinkingEffect(reasoning);
      if (reasoning && onDelta) onDelta({ type: 'reasoning', delta: reasoning });
      if (text && onDelta) onDelta({ type: 'text', delta: text });
      const toolCalls = (Array.isArray(msg.tool_calls) ? msg.tool_calls : []).map((tc) => {
        let args = {};
        const raw = tc && tc.function ? tc.function.arguments : '';
        try { args = raw ? JSON.parse(raw) : {}; } catch { args = { __raw: raw }; }
        return { id: tc.id || ('call_' + Math.random().toString(36).slice(2, 10)), name: tc.function ? tc.function.name : '', args };
      });
      return {
        text,
        reasoning,
        toolCalls,
        ...(reasoning ? { thinkingPayload: { protocol: 'openai', reasoningContent: reasoning } } : {}),
      };
    }

    let text = '';
    let reasoning = '';
    const calls = [];

    const reader = resp.body.getReader();
    const dec = new TextDecoder();
    let buf = '';

    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      buf += dec.decode(value, { stream: true });

      let idx;
      while ((idx = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, idx).trim();
        buf = buf.slice(idx + 1);
        if (!line || !line.startsWith('data:')) continue;
        const data = line.slice(5).trim();
        if (data === '[DONE]') continue;

        let json;
        try { json = JSON.parse(data); } catch { continue; }
        if (json.usage) this.#recordUsage('openai', json.usage, usageAcc);
        const ch = json.choices && json.choices[0];
        if (!ch) continue;
        const d = ch.delta || {};

        if (d.content) {
          text += d.content;
          if (onDelta) onDelta({ type: 'text', delta: d.content });
        }
        if (d.reasoning_content) {
          reasoning += d.reasoning_content;
          if (onDelta) onDelta({ type: 'reasoning', delta: d.reasoning_content });
        }
        if (Array.isArray(d.tool_calls)) {
          for (const tc of d.tool_calls) {
            const i = typeof tc.index === 'number' ? tc.index : calls.length;
            if (!calls[i]) calls[i] = { id: '', name: '', args: '' };
            if (tc.id) calls[i].id = tc.id;
            if (tc.function && tc.function.name) calls[i].name += tc.function.name;
            if (tc.function && tc.function.arguments) calls[i].args += tc.function.arguments;
          }
        }
      }
    }

    const toolCalls = calls.filter(Boolean).map((c) => {
      let args = {};
      try { args = c.args ? JSON.parse(c.args) : {}; } catch { args = { __raw: c.args }; }
      return { id: c.id || ('call_' + Math.random().toString(36).slice(2, 10)), name: c.name, args };
    });

    const streamRes = {
      text,
      reasoning,
      toolCalls,
      ...(reasoning ? { thinkingPayload: { protocol: 'openai', reasoningContent: reasoning } } : {}),
    };
    observeOffThinkingEffect(reasoning);
    return streamRes;
  }

  /**
   * 构造 Anthropic 请求体（含三处原生 cache_control: { type: 'ephemeral' } 断点 + 5 档思考强度预算）。
   *   断点 1：system block 数组尾部；
   *   断点 2：规范化 tools[] 最后一个工具定义；
   *   断点 3：有包尾时打在正文末尾（包尾块之前最后一个非 thinking block，绝不落在包尾里）；
   *          没有包尾时沿用旧口径：倒数第二条稳定历史消息（非最后一条）的最后一个非 thinking block。
   */
  body(messages, tools, profOverride) {
    const prof = profOverride || {
      model: this.model,
      maxTokens: this.maxTokens,
      temperature: this.temperature,
      reasoningEffort: this.reasoningEffort,
      promptCache: this.promptCache,
    };
    const enableCache = prof.promptCache !== false && this.promptCache !== false;
    const eff = normalizeReasoningEffort(prof.reasoningEffort);
    // ★ 包尾作为最后一条 user 接在正文后：toAnthropicMessages 会把它并进前一条 user（工具结果之后的文本块）
    //   或单独成一条 user，角色交替始终合法，且包尾永远是最后一条消息的最后一个块。
    const req = attachRuntimeTail(messages, prof.runtimeTail);
    const { system, messages: rawMsgs } = toAnthropicMessages(req.messages, { includeThinking: eff !== 'off' });

    // 拷贝消息并打 ephemeral 断点 3
    const msgs = rawMsgs.map((m) => ({
      role: m.role,
      content: Array.isArray(m.content) ? m.content.map((blk) => (blk && typeof blk === 'object' ? { ...blk } : blk)) : m.content,
    }));
    let bodyEndBreakpoint = null;
    if (enableCache && req.tail) {
      bodyEndBreakpoint = markAnthropicBodyEndBreakpoint(msgs);
    } else if (enableCache && msgs.length >= 2) {
      const targetMsg = msgs[msgs.length - 2];
      if (targetMsg && Array.isArray(targetMsg.content) && targetMsg.content.length > 0) {
        for (let i = targetMsg.content.length - 1; i >= 0; i--) {
          const blk = targetMsg.content[i];
          if (blk && typeof blk === 'object' && blk.type !== 'thinking' && blk.type !== 'redacted_thinking') {
            targetMsg.content[i] = { ...blk, cache_control: { type: 'ephemeral' } };
            break;
          }
        }
      }
    }

    const budgetTokens = (eff && eff !== 'off' && Object.prototype.hasOwnProperty.call(ANTHROPIC_THINKING_BUDGETS, eff))
      ? ANTHROPIC_THINKING_BUDGETS[eff]
      : 0;

    let maxTokens = Number(prof.maxTokens != null ? prof.maxTokens : this.maxTokens) || 4096;
    if (budgetTokens > 0 && maxTokens <= budgetTokens) {
      maxTokens = budgetTokens + Math.max(2048, Math.min(4096, maxTokens));
    }

    const b = {
      model: prof.model || this.model,
      max_tokens: maxTokens,
      temperature: budgetTokens > 0 ? 1 : (prof.temperature != null ? prof.temperature : this.temperature),
      messages: msgs,
      stream: this.stream,
    };
    if (budgetTokens > 0) {
      b.thinking = { type: 'enabled', budget_tokens: budgetTokens };
    }
    if (system) {
      b.system = enableCache
        ? [{ type: 'text', text: system, cache_control: { type: 'ephemeral' } }]
        : system;
    }
    const ts = toAnthropicTools(canonicalizeTools(tools));
    if (ts.length) {
      if (enableCache) {
        ts[ts.length - 1] = { ...ts[ts.length - 1], cache_control: { type: 'ephemeral' } };
      }
      b.tools = ts;
      b.tool_choice = { type: 'auto' };
    }
    if (req.tail && msgs.length) {
      const lastMsg = msgs[msgs.length - 1];
      const lastLen = Array.isArray(lastMsg.content) ? lastMsg.content.length : 1;
      markRuntimeTail(b, {
        protocol: 'anthropic',
        tailStart: req.tailStart,
        wireIndex: msgs.length - 1,
        blockIndex: lastLen - 1,
        mode: lastLen > 1 ? 'merged-block' : 'message',
        bodyEndBreakpoint,
        chars: req.tail.chars,
        sections: req.tail.sections.map((s) => s.id),
      });
    }
    const stableAnthropic = toAnthropicMessages(cutRuntimeTail(req.messages, req.tailStart), { includeThinking: eff !== 'off' });
    const stableAnthropicList = [
      ...(stableAnthropic.system ? [{ role: 'system', content: stableAnthropic.system }] : []),
      ...stableAnthropic.messages,
    ];
    markCacheBoundary(b, computeCacheBoundaryDiagnostics(b, {
      protocol: 'anthropic',
      stableBodyMessages: stableAnthropicList,
      tools: b.tools,
      model: b.model,
      provider: prof.id || this.provider,
    }));
    return b;
  }

  async #chatAnthropic(messages, tools, onDelta, prof, usageAcc, sendRequest) {
    let body = this.body(messages, tools, prof);
    if (usageAcc) usageAcc.requestBody = body;
    const url = this.endpoint(prof);
    const headers = this.headers(prof);
    const send = (b) => sendRequest(url, {
      method: 'POST',
      headers,
      body: JSON.stringify(b),
      ...(prof.signal ? { signal: prof.signal } : {}),
    });

    let resp = await send(body);
    if (!resp.ok && resp.status === 400 && prof.promptCache !== false) {
      const errText = await resp.text().catch(() => '');
      if (/cache_control/i.test(errText)) {
        body = this.body(messages, tools, { ...prof, promptCache: false });
        if (usageAcc) usageAcc.requestBody = body;
        resp = await send(body);
      } else {
        throw new Error('LLM HTTP 400: ' + providerErrorExcerpt(errText));
      }
    }

    if (!resp.ok) {
      const t = await resp.text().catch(() => '');
      throw new Error('LLM HTTP ' + resp.status + ': ' + providerErrorExcerpt(t));
    }

    if (!this.stream) {
      const j = await resp.json();
      this.#recordUsage('anthropic', j && j.usage, usageAcc);
      return fromAnthropicMessage(j, onDelta);
    }

    let text = '';
    let reasoning = '';
    const blocks = new Map();

    for await (const frame of sseEvents(resp)) {
      const data = frame.data;
      if (!data || data === '[DONE]') continue;
      let j;
      try { j = JSON.parse(data); } catch { continue; }
      const t = frame.event || j.type || '';

      if (t === 'error') {
        const msg = (j.error && j.error.message) || data;
        throw new Error('LLM 流错误：' + providerErrorExcerpt(msg).slice(0, 300));
      }
      if (t === 'message_start') {
        this.#recordUsage('anthropic', (j.message && j.message.usage) || j.usage, usageAcc);
        continue;
      }
      if (t === 'message_delta') {
        this.#recordUsage('anthropic', j.usage, usageAcc);
        continue;
      }
      if (t === 'content_block_start') {
        const b = j.content_block || {};
        const idx = j.index == null ? blocks.size : j.index;
        blocks.set(idx, {
          type: b.type || '',
          id: b.id || '',
          name: b.name || '',
          json: '',
          text: b.text || '',
          thinking: b.thinking || '',
          signature: b.signature || '',
          data: b.data || '',
        });
        if (b.type === 'text' && b.text) {
          text += b.text;
          if (onDelta) onDelta({ type: 'text', delta: b.text });
        } else if (b.type === 'thinking' && b.thinking) {
          reasoning += b.thinking;
          if (onDelta) onDelta({ type: 'reasoning', delta: b.thinking });
        }
        continue;
      }
      if (t === 'content_block_delta') {
        const idx = j.index == null ? 0 : j.index;
        const d = j.delta || {};
        let rec = blocks.get(idx);
        // ★ 2026-12-02 P0 修复：部分中转网关会省略 content_block_start 直接发 content_block_delta。
        //   懒初始化当前 block（支持 text_delta / thinking_delta / input_json_delta），绝不静默吞字！
        if (!rec) {
          const inferredType = (d.type === 'thinking_delta' || d.type === 'signature_delta')
            ? 'thinking'
            : (d.type === 'input_json_delta' ? 'tool_use' : 'text');
          rec = {
            type: inferredType,
            id: d.id || '',
            name: d.name || '',
            json: '',
            text: '',
            thinking: '',
            signature: '',
            data: '',
          };
          blocks.set(idx, rec);
        }
        if (d.type === 'text_delta' || (!d.type && typeof d.text === 'string')) {
          const s = d.text || '';
          text += s; rec.text += s;
          if (s && onDelta) onDelta({ type: 'text', delta: s });
        } else if (d.type === 'input_json_delta') {
          if (!rec.type) rec.type = 'tool_use';
          rec.json += d.partial_json || '';
        } else if (d.type === 'thinking_delta') {
          if (!rec.type) rec.type = 'thinking';
          const s = d.thinking || '';
          reasoning += s;
          rec.thinking = (rec.thinking || '') + s;
          if (s && onDelta) onDelta({ type: 'reasoning', delta: s });
        } else if (d.type === 'signature_delta') {
          if (!rec.type) rec.type = 'thinking';
          rec.signature = (rec.signature || '') + (d.signature || '');
        }
        continue;
      }
    }

    const toolCalls = [];
    const thinkingBlocks = [];
    const orderedBlocks = [...blocks.entries()].sort((a, b) => a[0] - b[0]).map((e) => e[1]);
    for (const rec of orderedBlocks) {
      if (rec.type === 'thinking' && rec.signature) {
        thinkingBlocks.push({ type: 'thinking', thinking: rec.thinking || '', signature: rec.signature });
      } else if (rec.type === 'redacted_thinking' && rec.data) {
        thinkingBlocks.push({ type: 'redacted_thinking', data: rec.data });
      } else if (rec.type === 'tool_use') {
        let args = {};
        try { args = rec.json ? JSON.parse(rec.json) : {}; }
        catch { args = { __raw: rec.json }; }
        toolCalls.push({ id: rec.id || ('toolu_' + Math.random().toString(36).slice(2, 10)), name: rec.name, args });
      }
    }
    return {
      text,
      reasoning,
      toolCalls,
      ...(thinkingBlocks.length ? { thinkingPayload: { protocol: 'anthropic', blocks: thinkingBlocks } } : {}),
    };
  }

  async #chatGemini(messages, tools, onDelta, prof, usageAcc, sendRequest) {
    const geminiKey = strictTemplateKey(prof);
    const eff = normalizeReasoningEffort(prof.reasoningEffort);
    const effectiveEffort = (eff === 'off' && this.#noGeminiThinkingOff.has(geminiKey)) ? '' : prof.reasoningEffort;
    const body = toGeminiRequest(messages, tools, {
      maxTokens: prof.maxTokens,
      temperature: prof.temperature,
      reasoningEffort: effectiveEffort,
      runtimeTail: prof.runtimeTail,
    });
    if (usageAcc) usageAcc.requestBody = body;
    const sendGemini = (b) => sendRequest(this.endpoint(prof), {
      method: 'POST',
      headers: this.headers(prof),
      body: JSON.stringify(b),
      ...(prof.signal ? { signal: prof.signal } : {}),
    });
    let resp = await sendGemini(body);

    if (!resp.ok && (resp.status === 400 || resp.status === 422) && body.generationConfig && body.generationConfig.thinkingConfig) {
      const errText = await resp.text().catch(() => '');
      const isOverflow = isContextLengthOverflowError({ status: resp.status, message: errText }, 'gemini');
      const mentionsThinking = /thinking|budget|unknown|unrecognized|unsupported|invalid/i.test(errText);
      if (!isOverflow && mentionsThinking) {
        const retryBody = {
          ...body,
          generationConfig: { ...body.generationConfig },
        };
        delete retryBody.generationConfig.thinkingConfig;
        resp = await sendGemini(retryBody);
        if (resp.ok && eff === 'off') {
          if (this.#noGeminiThinkingOff.size >= 64) this.#noGeminiThinkingOff.clear();
          this.#noGeminiThinkingOff.add(geminiKey);
        }
      } else {
        throw new Error('LLM HTTP ' + resp.status + ': ' + providerErrorExcerpt(errText));
      }
    }

    if (!resp.ok) {
      const t = await resp.text().catch(() => '');
      throw new Error('LLM HTTP ' + resp.status + ': ' + providerErrorExcerpt(t));
    }

    let text = '';
    let reasoning = '';
    const toolCalls = [];
    const geminiThoughtParts = [];
    const geminiCallSignatures = {};
    let hasGeminiSignature = false;

    const consumeCandidate = (cand) => {
      const parts = cand && cand.content && Array.isArray(cand.content.parts) ? cand.content.parts : [];
      for (const p of parts) {
        if (!p) continue;
        const sig = typeof p.thoughtSignature === 'string' && p.thoughtSignature ? p.thoughtSignature : '';
        if (p.thought) {
          const piece = typeof p.text === 'string' ? p.text : '';
          if (piece) {
            reasoning += piece;
            if (onDelta) onDelta({ type: 'reasoning', delta: piece });
          }
          const lastTp = geminiThoughtParts.length ? geminiThoughtParts[geminiThoughtParts.length - 1] : null;
          if (lastTp && !lastTp.thoughtSignature) {
            lastTp.text += piece;
            if (sig) {
              lastTp.thoughtSignature = sig;
              hasGeminiSignature = true;
            }
          } else if (piece || sig) {
            geminiThoughtParts.push({
              thought: true,
              text: piece,
              ...(sig ? { thoughtSignature: sig } : {}),
            });
            if (sig) hasGeminiSignature = true;
          }
          continue;
        }
        if (typeof p.text === 'string' && p.text) {
          text += p.text;
          if (onDelta) onDelta({ type: 'text', delta: p.text });
        }
        if (p.functionCall && p.functionCall.name) {
          const callId = 'gcall_' + Math.random().toString(36).slice(2, 10);
          toolCalls.push({
            id: callId,
            name: p.functionCall.name,
            args: p.functionCall.args && typeof p.functionCall.args === 'object' ? p.functionCall.args : {},
          });
          if (sig) {
            geminiCallSignatures[callId] = sig;
            hasGeminiSignature = true;
          }
        } else if (sig) {
          const lastTp = geminiThoughtParts.length ? geminiThoughtParts[geminiThoughtParts.length - 1] : null;
          if (lastTp && !lastTp.thoughtSignature) {
            lastTp.thoughtSignature = sig;
          } else {
            geminiThoughtParts.push({ thought: true, text: '', thoughtSignature: sig });
          }
          hasGeminiSignature = true;
        }
      }
    };

    const buildGeminiResult = () => ({
      text,
      reasoning,
      toolCalls,
      ...(hasGeminiSignature
        ? {
            thinkingPayload: {
              protocol: 'gemini',
              thoughtParts: geminiThoughtParts,
              callSignatures: geminiCallSignatures,
            },
          }
        : {}),
    });

    if (!this.stream) {
      const j = await resp.json();
      if (j && j.usageMetadata) this.#recordUsage('gemini', j.usageMetadata, usageAcc);
      consumeCandidate(j && j.candidates && j.candidates[0]);
      return buildGeminiResult();
    }

    for await (const frame of sseEvents(resp)) {
      const data = frame.data;
      if (!data || data === '[DONE]') continue;
      let j;
      try { j = JSON.parse(data); } catch { continue; }
      if (j.error) throw new Error('LLM 流错误：' + providerErrorExcerpt(j.error.message || JSON.stringify(j.error)).slice(0, 300));
      if (j.usageMetadata) this.#recordUsage('gemini', j.usageMetadata, usageAcc);
      if (Array.isArray(j.candidates) && j.candidates[0]) consumeCandidate(j.candidates[0]);
    }
    return buildGeminiResult();
  }

  /**
   * 带退避的重试包装。这几种直接停、不退避重试：
   *   · 换气掐断（HuanqiBreak）；
   *   · 信号已中止 —— 再试也是 fetch 立刻拒绝，只会多等几轮退避、多记几条遥测；
   *   · LLM 未配置 / 未知协议 —— 配置不会在几百毫秒的退避里自己变好；
   *   · 4xx（429 除外）。
   * ★ 最后一次失败后不再白等一轮退避；退避等待中被中止也立刻醒来。
   */
  async chatRetry(messages, tools, onDelta, tries = 3, callOpts) {
    const signal = callOpts && typeof callOpts === 'object' && callOpts.signal ? callOpts.signal : null;
    let lastErr;
    for (let i = 0; i < tries; i++) {
      try { return await this.chat(messages, tools, onDelta, callOpts); }
      catch (e) {
        lastErr = e;
        if (e && e.__huanqiBreak) break;
        if ((signal && signal.aborted) || (e && e.name === 'AbortError')) break;
        const msg = String(e && e.message);
        if (PREFLIGHT_CONFIG_ERROR_RE.test(msg)) break;
        if (/HTTP 4\d\d/.test(msg) && !/HTTP 429/.test(msg)) break;
        if (i + 1 >= tries) break;
        await sleepUnlessAborted(400 * Math.pow(2, i), signal);
        if (signal && signal.aborted) break;
      }
    }
    throw lastErr;
  }
}

/** 非流式 Anthropic 响应 → 与流式同一个返回形状（保留 thinking 签名块与 redacted_thinking 原序） */
export function fromAnthropicMessage(j, onDelta) {
  let text = '';
  let reasoning = '';
  const toolCalls = [];
  const thinkingBlocks = [];
  for (const b of ((j && j.content) || [])) {
    if (!b) continue;
    if (b.type === 'text') {
      text += b.text || '';
      if (b.text && onDelta) onDelta({ type: 'text', delta: b.text });
    } else if (b.type === 'thinking') {
      reasoning += b.thinking || '';
      if (b.thinking && onDelta) onDelta({ type: 'reasoning', delta: b.thinking });
      if (typeof b.signature === 'string' && b.signature) {
        thinkingBlocks.push({ type: 'thinking', thinking: b.thinking || '', signature: b.signature });
      }
    } else if (b.type === 'redacted_thinking') {
      if (typeof b.data === 'string' && b.data) {
        thinkingBlocks.push({ type: 'redacted_thinking', data: b.data });
      }
    } else if (b.type === 'tool_use') {
      toolCalls.push({ id: b.id, name: b.name, args: b.input || {} });
    }
  }
  return {
    text,
    reasoning,
    toolCalls,
    ...(thinkingBlocks.length ? { thinkingPayload: { protocol: 'anthropic', blocks: thinkingBlocks } } : {}),
  };
}
