/**
 * Soul Model Catalog & Per-Stage Model Policy Invoker (v2.4).
 *
 * - Pulls ALL configured providers & models directly from Soul's `llm` service (zero secret exposure).
 * - Defaults cleanly to DeepSeek Official (`deepseek-official` / `deepseek` -> `deepseek-chat`),
 *   gracefully falling back to Soul's active configured provider if DeepSeek official is not configured yet.
 * - Supports independent per-stage policy (`judging` / `expanding` / `audit`):
 *   `{ provider, model, thinking: 'off'|'low'|'medium'|'high'|'max', maxTokens: number|null }`.
 * - When `maxTokens == null` on OpenAI-compatible endpoints, omits `max_tokens` completely from the
 *   HTTP JSON payload so high-reasoning audits / expansions are never prematurely truncated.
 */

const VALID_THINKING = Object.freeze(['off', 'low', 'medium', 'high', 'max']);
const FALLBACK_DEEPSEEK_PROVIDER = 'deepseek-official';
const FALLBACK_DEEPSEEK_MODEL = 'deepseek-chat';

export function sanitizeErrorSummary(raw, maxLen = 200) {
  return (
    String(raw || 'unknown_error')
      .replace(/[\u0000-\u001f\u007f<>]/g, ' ')
      .replace(/\b(sk-[A-Za-z0-9_-]{10,})\b/g, 'sk-<REDACTED>')
      .replace(/\b(Bearer\s+)[A-Za-z0-9._~+/=-]{8,}/gi, '$1<REDACTED>')
      .replace(/\s+/g, ' ')
      .trim()
      .slice(0, maxLen) || 'unknown_error'
  );
}

export function classifyLlmErrorCode(err, prefix) {
  const msg = String(err?.message || err || '');
  if (/timeout|aborted|ETIMEDOUT/i.test(msg)) return `${prefix}_TIMEOUT`;
  if (/HTTP\s*429|rate.?limit/i.test(msg)) return `${prefix}_RATE_LIMIT`;
  if (/HTTP\s*401|HTTP\s*403|unauthorized|invalid.?key/i.test(msg)) return `${prefix}_AUTH_ERROR`;
  if (/HTTP\s*5\d\d/i.test(msg)) return `${prefix}_UPSTREAM_5XX`;
  if (/HTTP\s*4\d\d/i.test(msg)) return `${prefix}_HTTP_4XX`;
  if (/truncated|finish_reason=length/i.test(msg)) return `${prefix}_TRUNCATED`;
  if (/ECONNREFUSED|ENOTFOUND|fetch failed|network/i.test(msg)) return `${prefix}_NETWORK_ERROR`;
  return `${prefix}_CALL_ERROR`;
}

function isDeepSeekOfficialProvider(p) {
  const id = String(p?.id || p?.provider || '').toLowerCase();
  const base = String(p?.baseUrl || '').toLowerCase();
  return id === 'deepseek-official' || id === 'deepseek' || base.includes('api.deepseek.com');
}

/**
 * Enumerate ALL Soul-configured providers & models as a pure, secret-free DTO.
 */
export function buildSoulModelCatalog(llm, hostConfig = {}) {
  const providers = [];
  const models = [];
  const seenModelKeys = new Set();

  if (llm && typeof llm.listProviders === 'function') {
    try {
      for (const p of llm.listProviders() || []) {
        providers.push({
          id: String(p.id || ''),
          name: String(p.name || p.id || ''),
          protocol: String(p.protocol || 'openai'),
          defaultModel: String(p.defaultModel || ''),
          configured: Boolean(p.configured),
          keyless: Boolean(p.keyless),
          active: Boolean(p.active),
          isDeepSeekOfficial: isDeepSeekOfficialProvider(p),
        });
      }
    } catch {}
  }

  if (llm && typeof llm.listModels === 'function') {
    try {
      for (const m of llm.listModels() || []) {
        const prov = String(m.provider || '');
        const mid = String(m.model || m.id || '');
        if (!prov || !mid) continue;
        const key = `${prov}::${mid}`;
        if (seenModelKeys.has(key)) continue;
        seenModelKeys.add(key);
        models.push({
          key,
          provider: prov,
          providerName: String(m.providerName || prov),
          protocol: String(m.protocol || 'openai'),
          model: mid,
          label: String(m.label || m.name || mid),
          configured: Boolean(m.configured),
          supportsReasoning: Boolean(m.supportsReasoning),
          reasoningEfforts: Array.isArray(m.reasoningEfforts) ? m.reasoningEfforts.slice() : [],
          defaultReasoningEffort: String(m.defaultReasoningEffort || 'off'),
          contextWindow: Number(m.contextWindow || 0) || null,
          maxTokens: Number(m.maxTokens || 0) || null,
        });
      }
    } catch {}
  }

  // Fallback to sanitized hostConfig.llm.providers if llm service isn't mounted yet
  if (!models.length && hostConfig?.llm?.providers && typeof hostConfig.llm.providers === 'object') {
    for (const [pid, raw] of Object.entries(hostConfig.llm.providers)) {
      if (!raw || typeof raw !== 'object' || raw.enabled === false) continue;
      const list = Array.isArray(raw.models) && raw.models.length
        ? raw.models.map((x) => (typeof x === 'string' ? x : x?.id)).filter(Boolean)
        : (raw.model ? [String(raw.model)] : []);
      const configured = Boolean(raw.baseUrl && (raw.apiKey || raw.apiKeyRef || /localhost|127\.0\.0\.1/.test(String(raw.baseUrl))));
      providers.push({
        id: pid,
        name: String(raw.name || pid),
        protocol: String(raw.protocol || 'openai'),
        defaultModel: String(raw.model || list[0] || ''),
        configured,
        keyless: false,
        active: pid === hostConfig.llm.provider,
        isDeepSeekOfficial: isDeepSeekOfficialProvider({ id: pid, baseUrl: raw.baseUrl }),
      });
      for (const mid of list) {
        const key = `${pid}::${mid}`;
        if (seenModelKeys.has(key)) continue;
        seenModelKeys.add(key);
        models.push({
          key,
          provider: pid,
          providerName: String(raw.name || pid),
          protocol: String(raw.protocol || 'openai'),
          model: String(mid),
          label: String(mid),
          configured,
          supportsReasoning: /reasoner|r1|v4|flash|thinking|o1|o3|claude|gemini|minimax/i.test(String(mid)),
          reasoningEfforts: ['off', 'low', 'medium', 'high'],
          defaultReasoningEffort: 'off',
          contextWindow: null,
          maxTokens: Number(raw.maxTokens || 0) || null,
        });
      }
    }
  }

  const defaultSelection = resolveDefaultSelection(providers, models, llm);
  return {
    providers,
    models,
    configuredCount: models.filter((m) => m.configured).length,
    defaultSelection,
  };
}

/**
 * Default priority per product spec:
 * 1) Configured DeepSeek Official API key (`deepseek-official` / `deepseek` / `api.deepseek.com`)
 * 2) Soul's currently active configured provider/model
 * 3) First configured model in Soul
 * 4) Placeholder `deepseek-official/deepseek-chat` (explicitly marked unconfigured)
 */
export function resolveDefaultSelection(providers = [], models = [], llm = null) {
  const configuredModels = models.filter((m) => m.configured);

  // 1. DeepSeek official configured provider
  const dsProv = providers.find((p) => p.configured && p.isDeepSeekOfficial);
  if (dsProv) {
    const dsModels = configuredModels.filter((m) => m.provider === dsProv.id);
    const chatModel =
      dsModels.find((m) => /^deepseek-chat$/i.test(m.model)) ||
      dsModels.find((m) => m.model === dsProv.defaultModel) ||
      dsModels[0];
    if (chatModel) {
      return {
        provider: dsProv.id,
        model: chatModel.model,
        source: 'deepseek_official_configured',
        configured: true,
      };
    }
  }

  // 2. Soul active configured provider
  const activeProvId = llm?.provider || providers.find((p) => p.active)?.id || '';
  if (activeProvId) {
    const activeProv = providers.find((p) => p.id === activeProvId && p.configured);
    if (activeProv) {
      const m =
        configuredModels.find((x) => x.provider === activeProv.id && x.model === activeProv.defaultModel) ||
        configuredModels.find((x) => x.provider === activeProv.id);
      if (m) {
        return {
          provider: m.provider,
          model: m.model,
          source: 'soul_active_fallback',
          configured: true,
        };
      }
    }
  }

  // 3. First configured model
  if (configuredModels.length > 0) {
    return {
      provider: configuredModels[0].provider,
      model: configuredModels[0].model,
      source: 'soul_first_configured',
      configured: true,
    };
  }

  // 4. Explicit DeepSeek official default placeholder (clearly marked unconfigured)
  return {
    provider: FALLBACK_DEEPSEEK_PROVIDER,
    model: FALLBACK_DEEPSEEK_MODEL,
    source: 'deepseek_official_default_unconfigured',
    configured: false,
  };
}

export function createDefaultModelPolicy(defaultSelection = {}) {
  const provider = String(defaultSelection.provider || FALLBACK_DEEPSEEK_PROVIDER);
  const model = String(defaultSelection.model || FALLBACK_DEEPSEEK_MODEL);
  return {
    judging: {
      provider,
      model,
      thinking: 'off',
      maxTokens: 512,
    },
    expanding: {
      provider,
      model,
      thinking: 'high',
      maxTokens: null,
    },
    audit: {
      provider,
      model,
      thinking: 'high',
      maxTokens: null, // Uncapped by default: audit size scales with sensors/triggers
    },
  };
}

function normalizeStageEntry(raw, fallback) {
  const src = raw && typeof raw === 'object' ? raw : {};
  const provider = String(src.provider || fallback.provider || FALLBACK_DEEPSEEK_PROVIDER).trim();
  const model = String(src.model || fallback.model || FALLBACK_DEEPSEEK_MODEL).trim();
  const rawThinking = String(src.thinking ?? fallback.thinking ?? 'off').trim().toLowerCase();
  const thinking = VALID_THINKING.includes(rawThinking) ? rawThinking : fallback.thinking;
  let maxTokens = fallback.maxTokens;
  if (src.maxTokens === null || src.maxTokens === '' || src.maxTokens === 0 || src.maxTokens === '0') {
    maxTokens = null;
  } else if (src.maxTokens !== undefined) {
    const n = Math.floor(Number(src.maxTokens));
    maxTokens = Number.isFinite(n) && n >= 64 ? Math.min(262144, n) : null;
  }
  return { provider, model, thinking, maxTokens };
}

export function normalizeModelPolicy(rawPolicy, defaultSelection) {
  const defaults = createDefaultModelPolicy(defaultSelection);
  const src = rawPolicy && typeof rawPolicy === 'object' ? rawPolicy : {};
  return {
    judging: normalizeStageEntry(src.judging, defaults.judging),
    expanding: normalizeStageEntry(src.expanding, defaults.expanding),
    audit: normalizeStageEntry(src.audit, defaults.audit),
  };
}

/**
 * Invoke LLM for a specific stage (`judging` / `expanding` / `audit`) honoring its
 * exact `provider`, `model`, `thinking`, and `maxTokens` (`null` = true uncapped on OpenAI wire!).
 * Always fails loud on HTTP/timeout/truncation/empty errors.
 */
export async function invokeStageLlm(llm, stage, stageCfg, messages, {
  temperature = 0.2,
  timeoutMs = 180_000,
  allowEmpty = false,
} = {}) {
  if (!llm) {
    throw Object.assign(new Error('Soul LLM 服务不可用（llm service unavailable）'), { code: 'LLM_UNAVAILABLE' });
  }
  const provider = String(stageCfg?.provider || FALLBACK_DEEPSEEK_PROVIDER);
  const model = String(stageCfg?.model || FALLBACK_DEEPSEEK_MODEL);
  const thinking = VALID_THINKING.includes(stageCfg?.thinking) ? stageCfg.thinking : (stage === 'judging' ? 'off' : 'high');
  const maxTokens = stageCfg?.maxTokens != null && Number(stageCfg.maxTokens) >= 64 ? Math.floor(Number(stageCfg.maxTokens)) : null;

  // Direct OpenAI-compatible path when `maxTokens === null` (true uncapped: omit `max_tokens` completely!)
  if (maxTokens === null && typeof llm.resolveProfile === 'function') {
    const prof = llm.resolveProfile({ provider, model });
    if (prof && prof.protocol === 'openai' && prof.baseUrl) {
      const url = `${String(prof.baseUrl).replace(/\/+$/, '')}/chat/completions`;
      const headers = {
        'content-type': 'application/json',
        ...(prof.headers && typeof prof.headers === 'object' ? prof.headers : {}),
      };
      if (prof.apiKey) {
        if (prof.authStyle === 'x-api-key') headers['x-api-key'] = prof.apiKey;
        else headers.authorization = `Bearer ${prof.apiKey}`;
      }
      const isOfficialDs = String(prof.baseUrl).toLowerCase().includes('api.deepseek.com');
      const targetModel = prof.model || model;

      const buildBody = (thinkingMode) => {
        const body = {
          model: targetModel,
          messages,
          temperature,
          stream: false,
          // `max_tokens` intentionally omitted (uncapped!)
        };
        if (thinkingMode === 'apply') {
          if (thinking === 'off') {
            if (isOfficialDs) body.thinking = { type: 'disabled' };
            else body.reasoning_effort = 'none';
          } else if (isOfficialDs) {
            body.thinking = { type: 'enabled' };
          } else {
            body.reasoning_effort = thinking === 'max' ? 'high' : thinking;
          }
        }
        return body;
      };

      const sendOnce = async (mode) => {
        const resp = await fetch(url, {
          method: 'POST',
          headers,
          body: JSON.stringify(buildBody(mode)),
          signal: AbortSignal.timeout(timeoutMs),
        });
        const rawText = await resp.text();
        return { resp, rawText };
      };

      let { resp, rawText } = await sendOnce('apply');
      if (!resp.ok && resp.status === 400 && /reasoning_effort|thinking/i.test(rawText)) {
        ({ resp, rawText } = await sendOnce('omit'));
      }
      if (!resp.ok) {
        throw new Error(`HTTP ${resp.status} ${sanitizeErrorSummary(rawText, 160)}`);
      }
      let data;
      try {
        data = JSON.parse(rawText);
      } catch {
        throw new Error(`上游返回非 JSON 响应：${sanitizeErrorSummary(rawText, 120)}`);
      }
      const choice = data?.choices?.[0];
      const finishReason = choice?.finish_reason || '';
      const content = typeof choice?.message?.content === 'string' ? choice.message.content : '';
      if (finishReason === 'length' && (!content.trim() || (stage === 'audit' && !content.includes('}')))) {
        throw new Error(`上游输出达到模型硬上限被截断 (finish_reason=length, completion_tokens=${data?.usage?.completion_tokens ?? '?'})`);
      }
      if (!allowEmpty && !content.trim()) {
        throw new Error(`模型返回空正文 (stage=${stage}, finish_reason=${finishReason || 'unknown'})`);
      }
      const u = data?.usage || {};
      return {
        text: content,
        finishReason,
        usage: {
          inputTokens: Number(u.prompt_tokens || u.input_tokens || 0),
          outputTokens: Number(u.completion_tokens || u.output_tokens || 0),
          cacheReadTokens: Number(u.prompt_tokens_details?.cached_read_tokens || u.prompt_tokens_details?.cached_tokens || 0),
        },
      };
    }
  }

  if (typeof llm.chat !== 'function') {
    throw Object.assign(new Error('Soul LLM 服务缺少 chat 接口'), { code: 'LLM_UNAVAILABLE' });
  }
  const opts = {
    provider,
    model,
    reasoningEffort: thinking,
    temperature,
    signal: AbortSignal.timeout(timeoutMs),
  };
  if (maxTokens !== null) opts.maxTokens = maxTokens;

  const r = await llm.chat(messages, [], null, opts);
  const text = String(r?.text || '');
  if (!allowEmpty && !text.trim()) {
    throw new Error(`模型返回空正文 (stage=${stage}, provider=${provider}, model=${model})`);
  }
  return {
    text,
    finishReason: r?.finishReason || 'stop',
    usage: {
      inputTokens: Number(r?.usage?.inputTokens || 0),
      outputTokens: Number(r?.usage?.outputTokens || 0),
      cacheReadTokens: Number(r?.usage?.cacheReadTokens || 0),
    },
  };
}
