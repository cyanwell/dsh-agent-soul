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

import { DEFAULT_BASE as PRESET_DEFAULT_BASE, PROVIDER_PRESETS, resolveProviderPreset, resolveStaticModelInfo } from './providers.mjs';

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
function safeErrorText(e) {
  let s = String((e && e.message) || e || '未知错误');
  for (const [re, rep] of REDACT_RULES) s = s.replace(re, rep);
  return s.slice(0, 300);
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

/** 把通用内容块归一化为 OpenAI chat.completions 消息数组（兼容 string 与多模态块）。 */
export function toOpenAIMessages(messages) {
  const out = [];
  for (const m of (messages || [])) {
    if (!m) continue;
    if (!Array.isArray(m.content)) {
      out.push(m);
      continue;
    }
    const parts = [];
    for (const b of m.content) {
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
      ...m,
      content: parts.length === 1 && parts[0].type === 'text' ? parts[0].text : parts,
    });
  }
  return out;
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
 * ② 相邻同角色消息必须合并；支持 text + image base64 / url。
 */
export function toAnthropicMessages(messages) {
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
      const parts = [];
      const t = typeof m.content === 'string' ? m.content : '';
      if (t) parts.push({ text: t });
      for (const c of (Array.isArray(m.tool_calls) ? m.tool_calls : [])) {
        const fn = (c && c.function) || {};
        let args = {};
        try { args = fn.arguments ? JSON.parse(fn.arguments) : {}; } catch { args = { __raw: String(fn.arguments || '') }; }
        if (c.id && fn.name) callNames.set(c.id, fn.name);
        parts.push({ functionCall: { name: fn.name || '', args } });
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
  if (sysParts.length) req.systemInstruction = { parts: [{ text: sysParts.join('\n\n') }] };
  const decls = [];
  for (const t of (tools || [])) {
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
  return req;
}

function normalizeProviderProfile(id, raw, fallbackAuthStyle = '') {
  const r = raw || {};
  const protocol = normalizeProtocol(r.protocol);
  const pid = String(id || r.provider || (protocol === 'anthropic' ? 'anthropic' : protocol === 'gemini' ? 'gemini' : 'deepseek-official')).trim();
  const preset = resolveProviderPreset(pid);
  const models = Array.isArray(r.models) && r.models.length
    ? r.models.map((m) => (typeof m === 'string' ? m : m && m.id)).filter(Boolean)
    : (preset ? preset.models.map((m) => m.id) : (r.model ? [String(r.model)] : []));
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
    model: String(r.model || (models[0] || (protocol === 'gemini' ? 'gemini-2.5-flash' : protocol === 'anthropic' ? 'claude-sonnet-4-5' : 'deepseek-chat'))),
    models,
    maxTokens: r.maxTokens == null ? 4096 : Number(r.maxTokens),
    temperature: r.temperature == null ? 0.7 : Number(r.temperature),
    authStyle: explicitAuth || defaultAuthStyleFor(protocol),
    enabled: r.enabled !== false,
  };
}

export class LlmClient {
  /**
   * @param {object} opts
   *   兼容单模型写法 { protocol, baseUrl, apiKey, model, maxTokens, temperature, authStyle, stream }
   *   并支持多供应商表 opts.providers ({ [id]: { protocol, baseUrl, apiKey, model, models, ... } } 或数组)
   */
  constructor(opts) {
    const o = opts || {};
    this.protocol = normalizeProtocol(o.protocol);
    this.provider = String(o.provider || (this.protocol === 'anthropic' ? 'anthropic' : this.protocol === 'gemini' ? 'gemini' : 'deepseek-official')).trim();
    this.providerName = String(o.providerName || (resolveProviderPreset(this.provider)?.name) || this.provider);
    this.baseUrl = normalizeBaseUrl(o.baseUrl, this.protocol, o.provider ? this.provider : undefined);
    this.apiKey = o.apiKey || '';
    this.model = o.model || 'deepseek-chat';
    this.maxTokens = o.maxTokens == null ? 4096 : o.maxTokens;
    this.temperature = o.temperature == null ? 0.7 : o.temperature;
    // ★ 2026-12-02 P1 修复：仅显式传了 authStyle 时才跨协议透传；否则按协议选默认值（Anthropic → 'x-api-key'）
    this._explicitAuthStyle = o.authStyle != null && String(o.authStyle).trim()
      ? String(o.authStyle).trim().toLowerCase()
      : '';
    this.authStyle = this._explicitAuthStyle || defaultAuthStyleFor(this.protocol);
    this.stream = o.stream !== false;

    this.providers = new Map();
    const defaultProfile = normalizeProviderProfile(this.provider, {
      provider: this.provider,
      providerName: this.providerName,
      protocol: this.protocol,
      baseUrl: o.baseUrl,
      apiKey: this.apiKey,
      apiKeySource: o.apiKeySource || (this.apiKey ? 'config' : 'none'),
      apiKeyRef: o.apiKeyRef || '',
      model: this.model,
      models: o.models,
      maxTokens: this.maxTokens,
      temperature: this.temperature,
      authStyle: this.authStyle,
      enabled: true,
    }, this._explicitAuthStyle);
    defaultProfile.baseUrl = this.baseUrl;
    this.providers.set(defaultProfile.id, defaultProfile);

    if (o.providers && typeof o.providers === 'object') {
      const entries = Array.isArray(o.providers)
        ? o.providers.filter((x) => x && x.id).map((x) => [x.id, x])
        : Object.entries(o.providers);
      for (const [id, spec] of entries) {
        if (!spec || typeof spec !== 'object') continue;
        try {
          const prof = normalizeProviderProfile(id, spec, this._explicitAuthStyle);
          this.providers.set(prof.id, prof);
        } catch { /* 坏 provider 项跳过，不炸启动 */ }
      }
    }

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
    };
  }

  /** 解析单次调用最终生效的供应商档案（支持传 provider / model / protocol / baseUrl / apiKey 覆盖）。 */
  resolveProfile(callOpts) {
    const c = callOpts && typeof callOpts === 'object' ? callOpts : null;
    const defaultProf = {
      id: this.provider,
      name: this.providerName,
      protocol: this.protocol,
      baseUrl: this.baseUrl,
      apiKey: this.apiKey,
      model: this.model,
      maxTokens: this.maxTokens,
      temperature: this.temperature,
      authStyle: this.authStyle,
    };
    if (!c) return defaultProf;

    const reqProvider = c.provider ? String(c.provider).trim() : '';
    let baseProf = defaultProf;
    if (reqProvider && this.providers.has(reqProvider)) {
      baseProf = this.providers.get(reqProvider);
    } else if (reqProvider) {
      const preset = resolveProviderPreset(reqProvider);
      if (preset && this.providers.has(preset.id)) {
        baseProf = this.providers.get(preset.id);
      } else if (c.apiKey || c.baseUrl) {
        const protocol = c.protocol ? normalizeProtocol(c.protocol) : (preset ? normalizeProtocol(preset.protocol) : this.protocol);
        baseProf = {
          id: reqProvider,
          name: (preset && preset.name) || reqProvider,
          protocol,
          baseUrl: normalizeBaseUrl(c.baseUrl, protocol, reqProvider),
          apiKey: c.apiKey || '',
          model: c.model || (preset && preset.models[0] && preset.models[0].id) || this.model,
          maxTokens: this.maxTokens,
          temperature: this.temperature,
          authStyle: this.authStyle,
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
    return {
      id: baseProf.id,
      name: baseProf.name,
      protocol,
      baseUrl,
      apiKey: c.apiKey != null ? String(c.apiKey) : baseProf.apiKey,
      model: c.model ? String(c.model) : baseProf.model,
      maxTokens: c.maxTokens != null ? Number(c.maxTokens) : baseProf.maxTokens,
      temperature: c.temperature != null ? Number(c.temperature) : baseProf.temperature,
      reasoningEffort: c.reasoningEffort ? String(c.reasoningEffort) : '',
      authStyle: resolvedAuthStyle,
    };
  }

  /** 是否至少有一个可用供应商（或默认配置已配 key；本机免 key 端点也算 —— 见 isKeylessProfile）。 */
  ready(providerId) {
    if (providerId) {
      const p = this.providers.get(String(providerId));
      return Boolean(p && p.enabled && p.baseUrl && (p.apiKey || isKeylessProfile(p)));
    }
    if (this.baseUrl && (this.apiKey || isKeylessProfile({ id: this.provider, baseUrl: this.baseUrl, protocol: this.protocol }))) return true;
    for (const p of this.providers.values()) {
      if (p.enabled && p.baseUrl && (p.apiKey || isKeylessProfile(p))) return true;
    }
    return false;
  }

  /** 返回所有已配供应商与内置预设清单（绝不含密钥原文）。 */
  listProviders() {
    const seen = new Set();
    const out = [];
    for (const p of this.providers.values()) {
      seen.add(p.id);
      out.push({
        id: p.id,
        name: p.name,
        protocol: p.protocol,
        baseUrl: p.baseUrl,
        defaultModel: p.model,
        models: p.models.slice(),
        configured: Boolean(p.enabled && p.baseUrl && (p.apiKey || isKeylessProfile(p))),
        keyless: isKeylessProfile(p),
        active: p.id === this.provider,
        apiKeySource: p.apiKeySource || (p.apiKey ? 'config' : 'none'),
        preset: Boolean(resolveProviderPreset(p.id)),
      });
    }
    for (const pre of PROVIDER_PRESETS) {
      if (seen.has(pre.id)) continue;
      out.push({
        id: pre.id,
        name: pre.name,
        protocol: pre.protocol,
        baseUrl: pre.baseUrl,
        defaultModel: pre.models[0] ? pre.models[0].id : '',
        models: pre.models.map((m) => m.id),
        configured: false,
        keyless: isKeylessProfile(pre),
        active: false,
        apiKeySource: 'none',
        preset: true,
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
        const info = resolveStaticModelInfo(p.id, m);
        out.push({
          id: m,
          provider: p.id,
          providerName: p.name,
          protocol: p.protocol,
          model: m,
          name: info.name || m,
          configured: Boolean(p.baseUrl && (p.apiKey || isKeylessProfile(p))),
          inputModalities: info.inputModalities,
          reasoning: info.reasoning,
          contextWindow: info.contextWindow,
        });
      }
    }
    return out;
  }

  /** 解析单个模型的能力元数据（视觉模态 / 思考强度 / 上下文窗口）。 */
  resolveModelInfo(providerId, modelId) {
    return resolveStaticModelInfo(providerId || this.provider, modelId || this.model);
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
            promptTokens: u.promptTokens,
            completionTokens: u.completionTokens,
            cacheReadTokens: u.cacheReadTokens,
            totalTokens: u.totalTokens,
            at: u.at,
          }
        : { status: 'unavailable', reason: '还没有拿到过 usage（协议没回这个字段）' },
    };
  }

  #recordUsage(protocol, raw) {
    if (!raw || typeof raw !== 'object') return;
    const pick = (...vals) => { for (const v of vals) if (Number.isFinite(v)) return v; return null; };
    const prompt = pick(raw.prompt_tokens, raw.input_tokens, raw.promptTokenCount);
    const completion = pick(raw.completion_tokens, raw.output_tokens, raw.candidatesTokenCount);
    const cacheRead = pick(
      raw.cache_read_input_tokens,
      raw.prompt_cache_hit_tokens,
      raw.prompt_tokens_details && raw.prompt_tokens_details.cached_tokens,
      raw.cache_creation_input_tokens,
      raw.cachedContentTokenCount,
    );
    const total = pick(raw.total_tokens, raw.totalTokenCount);
    if (prompt == null && completion == null && total == null) return;

    const seq = this.stat.callSeq;
    const prev = (this.stat.usage && this.stat.usageSeq === seq) ? this.stat.usage : null;
    const p = prompt != null ? prompt : (prev ? prev.promptTokens : null);
    const c = completion != null ? completion : (prev ? prev.completionTokens : null);
    this.stat.usage = {
      protocol,
      promptTokens: p,
      completionTokens: c,
      cacheReadTokens: cacheRead != null ? cacheRead : (prev ? prev.cacheReadTokens : null),
      totalTokens: total != null ? total : ((p != null && c != null) ? p + c : (prev ? prev.totalTokens : null)),
      at: new Date().toISOString(),
    };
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
    try {
      const prof = this.resolveProfile(callOpts);
      if (!prof.baseUrl || !prof.apiKey) {
        // 本机免 key 端点（Ollama / LM Studio / vLLM / 任何回环地址服务）给占位 key
        if (isKeylessProfile(prof)) prof.apiKey = prof.apiKey || 'local';
        else throw new Error('LLM 未配置：缺 baseUrl 或 apiKey（provider=' + prof.id + '）');
      }
      let r;
      if (prof.protocol === 'anthropic') r = await this.#chatAnthropic(messages, tools, onDelta, prof);
      else if (prof.protocol === 'gemini') r = await this.#chatGemini(messages, tools, onDelta, prof);
      else r = await this.#chatOpenAI(messages, tools, onDelta, prof);
      this.stat.lastLatencyMs = Date.now() - t0;
      this.stat.lastOkAt = new Date().toISOString();
      return r;
    } catch (e) {
      this.stat.failures++;
      this.stat.lastLatencyMs = Date.now() - t0;
      this.stat.lastError = safeErrorText(e);
      this.stat.lastErrorAt = new Date().toISOString();
      throw e;
    }
  }

  async #chatOpenAI(messages, tools, onDelta, prof) {
    const body = {
      model: prof.model,
      messages: toOpenAIMessages(messages),
      stream: this.stream,
      max_tokens: prof.maxTokens,
      temperature: prof.temperature,
    };
    if (prof.reasoningEffort) body.reasoning_effort = prof.reasoningEffort;
    if (tools && tools.length) { body.tools = tools; body.tool_choice = 'auto'; }

    const resp = await fetch(this.endpoint(prof), {
      method: 'POST',
      headers: this.headers(prof),
      body: JSON.stringify(body),
    });

    if (!resp.ok) {
      const t = await resp.text().catch(() => '');
      throw new Error('LLM HTTP ' + resp.status + ': ' + t.slice(0, 500));
    }

    if (!this.stream) {
      const j = await resp.json();
      if (j && j.usage) this.#recordUsage('openai', j.usage);
      const msg = j && j.choices && j.choices[0] && j.choices[0].message ? j.choices[0].message : {};
      const text = typeof msg.content === 'string' ? msg.content : '';
      const reasoning = typeof msg.reasoning_content === 'string' ? msg.reasoning_content : '';
      if (reasoning && onDelta) onDelta({ type: 'reasoning', delta: reasoning });
      if (text && onDelta) onDelta({ type: 'text', delta: text });
      const toolCalls = (Array.isArray(msg.tool_calls) ? msg.tool_calls : []).map((tc) => {
        let args = {};
        const raw = tc && tc.function ? tc.function.arguments : '';
        try { args = raw ? JSON.parse(raw) : {}; } catch { args = { __raw: raw }; }
        return { id: tc.id || ('call_' + Math.random().toString(36).slice(2, 10)), name: tc.function ? tc.function.name : '', args };
      });
      return { text, reasoning, toolCalls };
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
        if (json.usage) this.#recordUsage('openai', json.usage);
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

    return { text, reasoning, toolCalls };
  }

  /** 构造 Anthropic 请求体（保留 body() 供测试/排障检查）。 */
  body(messages, tools, profOverride) {
    const prof = profOverride || { model: this.model, maxTokens: this.maxTokens, temperature: this.temperature };
    const { system, messages: msgs } = toAnthropicMessages(messages);
    const b = {
      model: prof.model,
      max_tokens: prof.maxTokens,
      temperature: prof.temperature,
      messages: msgs,
      stream: this.stream,
    };
    if (system) b.system = system;
    const ts = toAnthropicTools(tools);
    if (ts.length) { b.tools = ts; b.tool_choice = { type: 'auto' }; }
    return b;
  }

  async #chatAnthropic(messages, tools, onDelta, prof) {
    const body = this.body(messages, tools, prof);
    const resp = await fetch(this.endpoint(prof), {
      method: 'POST',
      headers: this.headers(prof),
      body: JSON.stringify(body),
    });

    if (!resp.ok) {
      const t = await resp.text().catch(() => '');
      throw new Error('LLM HTTP ' + resp.status + ': ' + t.slice(0, 500));
    }

    if (!this.stream) {
      const j = await resp.json();
      this.#recordUsage('anthropic', j && j.usage);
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
        throw new Error('LLM 流错误：' + String(msg).slice(0, 300));
      }
      if (t === 'message_start') {
        this.#recordUsage('anthropic', (j.message && j.message.usage) || j.usage);
        continue;
      }
      if (t === 'message_delta') {
        this.#recordUsage('anthropic', j.usage);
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
          const inferredType = d.type === 'thinking_delta'
            ? 'thinking'
            : (d.type === 'input_json_delta' ? 'tool_use' : 'text');
          rec = {
            type: inferredType,
            id: d.id || '',
            name: d.name || '',
            json: '',
            text: '',
            thinking: '',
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
        }
        continue;
      }
    }

    const toolCalls = [];
    for (const rec of blocks.values()) {
      if (rec.type !== 'tool_use') continue;
      let args = {};
      try { args = rec.json ? JSON.parse(rec.json) : {}; }
      catch { args = { __raw: rec.json }; }
      toolCalls.push({ id: rec.id || ('toolu_' + Math.random().toString(36).slice(2, 10)), name: rec.name, args });
    }
    return { text, reasoning, toolCalls };
  }

  async #chatGemini(messages, tools, onDelta, prof) {
    const body = toGeminiRequest(messages, tools, { maxTokens: prof.maxTokens, temperature: prof.temperature });
    const resp = await fetch(this.endpoint(prof), {
      method: 'POST',
      headers: this.headers(prof),
      body: JSON.stringify(body),
    });

    if (!resp.ok) {
      const t = await resp.text().catch(() => '');
      throw new Error('LLM HTTP ' + resp.status + ': ' + t.slice(0, 500));
    }

    let text = '';
    let reasoning = '';
    const toolCalls = [];

    const consumeCandidate = (cand) => {
      const parts = cand && cand.content && Array.isArray(cand.content.parts) ? cand.content.parts : [];
      for (const p of parts) {
        if (!p) continue;
        if (typeof p.text === 'string' && p.text) {
          if (p.thought) {
            reasoning += p.text;
            if (onDelta) onDelta({ type: 'reasoning', delta: p.text });
          } else {
            text += p.text;
            if (onDelta) onDelta({ type: 'text', delta: p.text });
          }
        }
        if (p.functionCall && p.functionCall.name) {
          toolCalls.push({
            id: 'gcall_' + Math.random().toString(36).slice(2, 10),
            name: p.functionCall.name,
            args: p.functionCall.args && typeof p.functionCall.args === 'object' ? p.functionCall.args : {},
          });
        }
      }
    };

    if (!this.stream) {
      const j = await resp.json();
      if (j && j.usageMetadata) this.#recordUsage('gemini', j.usageMetadata);
      consumeCandidate(j && j.candidates && j.candidates[0]);
      return { text, reasoning, toolCalls };
    }

    for await (const frame of sseEvents(resp)) {
      const data = frame.data;
      if (!data || data === '[DONE]') continue;
      let j;
      try { j = JSON.parse(data); } catch { continue; }
      if (j.error) throw new Error('LLM 流错误：' + String(j.error.message || JSON.stringify(j.error)).slice(0, 300));
      if (j.usageMetadata) this.#recordUsage('gemini', j.usageMetadata);
      if (Array.isArray(j.candidates) && j.candidates[0]) consumeCandidate(j.candidates[0]);
    }
    return { text, reasoning, toolCalls };
  }

  /** 带退避的重试包装（换气掐断不重试）。 */
  async chatRetry(messages, tools, onDelta, tries = 3, callOpts) {
    let lastErr;
    for (let i = 0; i < tries; i++) {
      try { return await this.chat(messages, tools, onDelta, callOpts); }
      catch (e) {
        lastErr = e;
        if (e && e.__huanqiBreak) break;
        const msg = String(e && e.message);
        if (/HTTP 4\d\d/.test(msg) && !/HTTP 429/.test(msg)) break;
        await sleep(400 * Math.pow(2, i));
      }
    }
    throw lastErr;
  }
}

/** 非流式 Anthropic 响应 → 与流式同一个返回形状 */
export function fromAnthropicMessage(j, onDelta) {
  let text = '';
  let reasoning = '';
  const toolCalls = [];
  for (const b of ((j && j.content) || [])) {
    if (!b) continue;
    if (b.type === 'text') {
      text += b.text || '';
      if (b.text && onDelta) onDelta({ type: 'text', delta: b.text });
    } else if (b.type === 'thinking') {
      reasoning += b.thinking || '';
      if (b.thinking && onDelta) onDelta({ type: 'reasoning', delta: b.thinking });
    } else if (b.type === 'tool_use') {
      toolCalls.push({ id: b.id, name: b.name, args: b.input || {} });
    }
  }
  return { text, reasoning, toolCalls };
}
