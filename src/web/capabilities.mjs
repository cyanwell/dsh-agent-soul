// 能力清单 —— 「没配模型 / 没装扩展 / 没建索引」时，哪些功能能用、哪些不能、为什么（2026-12-02）
// ============================================================================
// ★ 为什么要有：没有 API key 时，有的功能照常（记忆检索、索引、账本），有的不行（换气诊断、
//   宪章审核的模糊层、自己起回合）。以前这件事只散在各处的报错里 —— 使用者看不到全貌，
//   只能一个个撞。GET /api/capabilities（只读）与首启向导 /setup 都读这一份。
// ★ 只回布尔与原因，不回任何秘密（key 只报「有 / 没有 / 本机免 key」）。
import fs from 'node:fs';
import path from 'node:path';
import { isKeylessProfile } from '../llm/client.mjs';

/** 本地向量模型在不在（与 tools/echo-embed.mjs 的查找顺序一致：<根>/models、上一层、再上一层）。 */
export function localEmbeddingModelDir(root, env = process.env) {
  const cands = [];
  if (env && env.ECHO_BGE_MODEL_DIR) cands.push(path.resolve(env.ECHO_BGE_MODEL_DIR));
  cands.push(path.join(root, 'models', 'bge-small-zh'), path.join(root, '..', 'models', 'bge-small-zh'), path.join(root, '..', '..', 'models', 'bge-small-zh'));
  for (const d of cands) {
    try { if (fs.existsSync(path.join(d, 'onnx', 'model_quantized.onnx'))) return d; } catch {}
  }
  return null;
}

/**
 * @param {{ llm: object, config: object, root: string, index?: object|null, aurabotLoaded?: boolean, chatStarted?: boolean|null }} o
 */
export function capabilityView({ llm, config, root, index = null, aurabotLoaded = false, aurabotState = null, chatStarted = null }) {
  // ★ 复核修：看 chat() 真正会用的那份配置（多供应商时是当前选中的），不只看顶层 llm
  let prof = null;
  try { prof = llm && typeof llm.resolveProfile === 'function' ? llm.resolveProfile() : null; } catch { prof = null; }
  if (!prof && config && config.llm) prof = { id: config.llm.provider, baseUrl: config.llm.baseUrl, apiKey: config.llm.apiKey, protocol: config.llm.protocol };
  const keyless = Boolean(prof && !prof.apiKey && isKeylessProfile(prof));
  // ★ 第二轮复核修：「能不能用」也按这份配置判断 —— 以前用 ready()（任一供应商可用就算），
  //   当前选中的没 key、别的供应商有时，清单把换气诊断等标成可用，chat() 却抛「LLM 未配置」（实测）。
  const llmReady = prof && typeof llm?.resolveProfile === 'function'
    ? Boolean(prof.baseUrl && (prof.apiKey || keyless))
    : Boolean(llm && typeof llm.ready === 'function' && llm.ready());
  const modelDir = localEmbeddingModelDir(root);
  const idx = index || {};
  const mode = (config && config.mode) || 'full';
  const noLlm = '需要模型：在 设置 → 模型接入 填 API Key，或用本机免 key 端点（Ollama / LM Studio / 回环地址上的 OpenAI 兼容服务）';
  const AURABOT_WHY = {
    'memory-mode': '精简模式已关',
    'disabled': '已安装但没启用（config.aurabot.enabled = false）',
    'not-installed': '没安装 Aurabot 扩展包',
    'managed': '托管预检不加载',
    'failed': '挂载失败（见启动日志或 /aurabot 页）',
    'loading': '还在加载',
  };
  const f = (id, name, needs, available, why) => ({ id, name, needs, available, why: available ? null : why });
  const features = [
    f('memory-search', '记忆检索（词面 / 原文回取）', 'index', Boolean(idx.dbExists), idx.running ? '索引正在建' : '索引库还没建（core 启动后会自动建，见 /api/index/status）'),
    // ★ 复核补：模型在 ≠ 向量建好了 —— ECHO 向量默认不自动派生（config.echoLive.enabled=false），名字里说清楚
    f('semantic-search', '语义检索（本地向量模型，不花钱；向量要先建：echoLive 默认关，见 docs/ECHO.md）', 'local-model', Boolean(modelDir), '安装包里没带 models/bge-small-zh'),
    f('ledger', '账本《墨》（事实 / 承诺 / 交接）', 'none', true, null),
    f('persona', '自我层 / 人格注入（v4 自己起回合时）', 'none', true, null),
    f('huanqi', '换气诊断（找上下文污染点）', 'llm', llmReady, noLlm),
    f('guard-fuzzy', '宪章审核 · 模糊判断层（规则层不需要模型，一直在）', 'llm', llmReady, noLlm),
    f('agent-turn', '自己起回合（没有宿主时的对话）', 'llm', llmReady, noLlm),
    f('autonomy', '自主唤醒（人不在时叫醒主导会话）', 'host', Boolean(config && config.autonomy && config.autonomy.enabled), mode === 'memory' ? '精简模式已关' : '默认关着：设置 → 自主 → 总开关（还需要宿主连上）'),
    f('mobile-chat', '手机通道（局域网，需配对）', 'llm', chatStarted === true, mode === 'memory' ? '精简模式已关' : (chatStarted === null ? '还在启动' : '没在运行（设置 → 功能模块 → 手机通道）')),
    f('aurabot', 'QQ 机器人（Aurabot 扩展）', 'addon', aurabotLoaded, (aurabotState && AURABOT_WHY[aurabotState]) || (mode === 'memory' ? '精简模式已关' : '没安装 / 没启用 Aurabot 扩展包')),
  ];
  return {
    ok: true,
    mode,
    llm: {
      ready: llmReady,
      keyless,
      keySource: (config && config.llm && config.llm.apiKeySource) || 'none',
      provider: (llm && llm.provider) || (config && config.llm && config.llm.provider) || null,
      model: (llm && llm.model) || (config && config.llm && config.llm.model) || null,
    },
    localEmbeddingModel: modelDir ? 'present' : 'missing',
    features,
  };
}
