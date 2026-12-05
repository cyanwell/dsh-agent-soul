// llm-adapter.mjs —— 把 v4 的 LlmClient 包成 aurabot 期望的 llm 服务形状
// ============================================================================
// ★ 支持多供应商 / 多模型路由：
//   · 若 params.provider / params.model 已在 v4 的 LlmClient 档案中就位，直接透传路由；
//   · 若对应 provider 没独立配 key 且未指定单独协议，则退回 v4 当前激活的 provider，保证后台任务不断链；
//   · 若传入了独立 provider 但缺少 key，也由 LlmClient 如实报错或按配置降级。

// ★ 2026-12：Powertools 请求遥测按来源归类 —— Aurabot 的直连调用记为 source=chat
import { withRequestContext } from '../../powertools/telemetry.mjs';

export function createAurabotLlm(local) {
  if (!local || typeof local.chat !== 'function') return null;

  return {
    /** @param {{provider?:string, model?:string, system?:string, messages?:Array, maxTokens?:number, temperature?:number, reasoningEffort?:string}} params */
    async * stream(params) {
      const p = params || {};
      const messages = [];
      if (p.system) messages.push({ role: 'system', content: String(p.system) });
      for (const m of p.messages || []) {
        if (!m || !m.content) continue;
        messages.push({ role: m.role || 'user', content: m.content });
      }
      if (!messages.length) {
        yield { type: 'finish', reason: { kind: 'error', failure: { code: 'empty-messages', message: '没有可发的内容' } } };
        return;
      }
      const callOpts = {};
      if (p.provider && typeof local.ready === 'function' && local.ready(p.provider)) {
        callOpts.provider = p.provider;
        if (p.model) callOpts.model = p.model;
      } else if (p.model && (!p.provider || p.provider === local.provider)) {
        callOpts.model = p.model;
      }
      if (Number.isFinite(p.maxTokens) && p.maxTokens > 0) callOpts.maxTokens = p.maxTokens;
      if (Number.isFinite(p.temperature)) callOpts.temperature = p.temperature;
      if (p.reasoningEffort) callOpts.reasoningEffort = String(p.reasoningEffort);
      try {
        const r = await withRequestContext({ source: 'chat' }, () => local.chat(messages, undefined, undefined, Object.keys(callOpts).length ? callOpts : undefined));
        if (r && r.reasoning) yield { type: 'reasoning-delta', text: String(r.reasoning) };
        const text = String((r && (r.text || '')) || '');
        if (text) yield { type: 'text-delta', text };
        yield { type: 'finish', reason: { kind: 'stop' } };
      } catch (e) {
        yield {
          type: 'finish',
          reason: {
            kind: 'error',
            failure: { code: (e && e.code) || 'llm-error', message: String((e && e.message) || e) },
          },
        };
      }
    },

    /** 能力探测（输入模态 / 思考强度 / 上下文窗口）。 */
    async resolveModelInfo(provider, model) {
      if (typeof local.resolveModelInfo === 'function') return local.resolveModelInfo(provider, model);
      return null;
    },

    ready(provider) {
      try { return typeof local.ready === 'function' ? Boolean(local.ready(provider)) : null; } catch { return false; }
    },
    listProviders() { return typeof local.listProviders === 'function' ? local.listProviders() : []; },
    async listModels(p) { return typeof local.listModels === 'function' ? local.listModels(p) : []; },
  };
}
