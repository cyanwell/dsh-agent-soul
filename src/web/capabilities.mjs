// 能力清单 —— 完整 Agent Soul v4 能力全景（2026-12-02）
// ============================================================================
// 只读接口 GET /api/capabilities 与首启向导 /setup 共用这一份清单：
// 覆盖 ECHO 检索、记忆图谱、换气、人格层、本地对话、Aurabot Native、Rust 内核与五平台宿主接入。
// 只回状态与原因，绝不回传任何秘密（key 只报「有 / 没有 / 本机免 key」）。
import fs from 'node:fs';
import path from 'node:path';
import { isKeylessProfile } from '../llm/client.mjs';
import { resolvePath } from '../config.mjs';
import { findKernelBinary } from '../native/kernel-client.mjs';

export const SUPPORTED_HOSTS = Object.freeze([
  { id: 'dsh', name: 'DSH', transport: 'bridge-ws + mcp', plugin: 'plugins/dsh-agent-soul-bridge' },
  { id: 'antigravity', name: 'Antigravity', transport: 'mcp + agy-sync', plugin: 'plugins/agy-agent-soul-bridge' },
  { id: 'claude-code', name: 'Claude Code', transport: 'mcp', plugin: null },
  { id: 'codex', name: 'Codex', transport: 'mcp', plugin: null },
  { id: 'openclaw', name: 'OpenClaw', transport: 'mcp + http', plugin: null },
]);

/** 本地向量模型在不在（与 tools/echo-embed.mjs 的查找顺序一致：<根>/models、上一层、再上一层）。 */
export function localEmbeddingModelDir(root, env = process.env) {
  const cands = [];
  if (env && env.ECHO_BGE_MODEL_DIR) cands.push(path.resolve(env.ECHO_BGE_MODEL_DIR));
  if (root) {
    cands.push(
      path.join(root, 'models', 'bge-small-zh'),
      path.join(root, '..', 'models', 'bge-small-zh'),
      path.join(root, '..', '..', 'models', 'bge-small-zh'),
    );
  }
  for (const d of cands) {
    try { if (fs.existsSync(path.join(d, 'onnx', 'model_quantized.onnx'))) return d; } catch {}
  }
  return null;
}

function resolveGraphDbExists({ config, dbPath, env = process.env }) {
  const cands = [];
  if (env && env.SOUL_ECHO_GRAPH) cands.push(resolvePath(String(env.SOUL_ECHO_GRAPH)));
  if (config && config.echoLive && config.echoLive.graphPath) cands.push(resolvePath(String(config.echoLive.graphPath)));
  if (dbPath) cands.push(path.join(path.dirname(dbPath), 'echo-graph.db'));
  if (config && config.dataDir) cands.push(path.join(resolvePath(String(config.dataDir)), 'echo-graph.db'));
  for (const p of cands) {
    try { if (p && fs.existsSync(p) && fs.statSync(p).isFile()) return true; } catch {}
  }
  return false;
}

/**
 * 完整灵魂能力清单视图（Lead 挂载到 GET /api/capabilities）。
 * @param {{ llm?: object|null, config?: object, root?: string, index?: object|null, kernel?: object|null, control?: object|null, aurabotLoaded?: boolean, aurabotState?: string|null, chatStarted?: boolean|null, dbPath?: string|null, env?: object }} o
 */
export function capabilityView({
  llm = null,
  config = {},
  root = process.cwd(),
  index = null,
  kernel = null,
  control = null,
  aurabotLoaded = false,
  aurabotState = null,
  chatStarted = null,
  dbPath = null,
  env = process.env,
} = {}) {
  let prof = null;
  try { prof = llm && typeof llm.resolveProfile === 'function' ? llm.resolveProfile() : null; } catch { prof = null; }
  if (!prof && config && config.llm) {
    prof = {
      id: config.llm.provider,
      baseUrl: config.llm.baseUrl,
      apiKey: config.llm.apiKey,
      protocol: config.llm.protocol,
      authStyle: config.llm.authStyle || null,
    };
  }
  const keyless = Boolean(prof && !prof.apiKey && isKeylessProfile(prof));
  const llmReady = prof && typeof llm?.resolveProfile === 'function'
    ? Boolean(prof.baseUrl && (prof.apiKey || keyless))
    : Boolean((llm && typeof llm.ready === 'function' && llm.ready()) || (prof && prof.baseUrl && (prof.apiKey || keyless)));

  const modelDir = localEmbeddingModelDir(root, env);
  const idx = index || {};
  const graphExists = resolveGraphDbExists({ config, dbPath, env });

  // Rust 原生内核状态
  const kStatus = (() => {
    try { return kernel && typeof kernel.status === 'function' ? kernel.status() : (kernel || null); } catch { return null; }
  })();
  const kernelBin = (kStatus && kStatus.binPath) || findKernelBinary({ root });
  const kernelAvailable = Boolean((kStatus && kStatus.available) || kernelBin);
  const kernelReady = Boolean(kStatus && kStatus.ready);

  // 五平台宿主接入状态
  let connectedHosts = [];
  try { connectedHosts = control && typeof control.snapshot === 'function' ? control.snapshot() : []; } catch { connectedHosts = []; }

  const noLlm = '需要模型：在首启向导或 设置 → 模型接入 填 API Key，或配置本机免 key 端点（Ollama / LM Studio / 回环地址 OpenAI 兼容服务）';
  const AURABOT_WHY = {
    'disabled': '已在配置中关闭（config.aurabot.enabled = false），改回 true 并重启即可启用',
    'managed': '托管预检模式下跳过加载',
    'readonly': '只读模式（AGENT_SOUL_READONLY=1）下跳过副作用挂载',
    'unavailable': 'Rust 微内核（agent-soul-kernel）暂未就绪，AuraBot 处于待命降级态',
    'failed': '内建 Pure-Rust AuraBot 挂载失败（请查看启动日志或 /aurabot 页面）',
    'loading': '内建 Pure-Rust AuraBot 正在启动',
  };

  const f = (id, name, needs, available, why, extra = null) => ({
    id,
    name,
    needs,
    available: Boolean(available),
    why: available ? null : why,
    ...(extra || {}),
  });

  const features = [
    f('echo', 'ECHO 记忆检索（词面 / 原文回取）', 'index', Boolean(idx.dbExists), idx.running ? '索引正在构建' : '索引库尚未建立（core 启动后会自动建，见 /api/index/status）'),
    f('memory-graph', 'ECHO 记忆图谱（echo-graph.db 联想检索）', 'graph', graphExists, '尚未生成 echo-graph.db（运行 tools/build-echo-graph.mjs 构建）'),
    f('semantic-search', '本地语义向量检索（内置 bge-small-zh，零费用）', 'local-model', Boolean(modelDir), '未检测到 models/bge-small-zh 模型文件'),
    f('huanqi', '换气系统（上下文污染诊断与自愈）', 'llm', llmReady, noLlm),
    f('persona', '人格层与自我层（SELF.md / 书房 / 账本《墨》）', 'none', true, null),
    f('local-chat', '本地对话与代理回合', 'llm', llmReady, noLlm),
    f('mobile-chat', '手机通道（局域网，6 位一次性配对码认证）', 'llm', chatStarted === true, chatStarted === null ? '手机通道启动中' : '未启用（可在 设置 → 手机通道 开启并配对）'),
    f('aurabot-native', 'Aurabot Native（内建原生 QQ 社交闭环）', 'builtin', Boolean(aurabotLoaded), (aurabotState && AURABOT_WHY[aurabotState]) || '未挂载（检查 config.aurabot.enabled 与启动日志）'),
    f('rust-kernel', 'Rust 原生内核（agent-soul-kernel 高速检索与扫描）', 'kernel', kernelReady || kernelAvailable, '未找到 bin/agent-soul-kernel.exe（核心将优雅退回纯 Node 引擎）', { ready: kernelReady, binaryPresent: Boolean(kernelBin) }),
    f('hosts', '五平台宿主接入（DSH / Antigravity / Claude Code / Codex / OpenClaw）', 'mcp', true, null, {
      supported: SUPPORTED_HOSTS.map((h) => h.id),
      connectedCount: connectedHosts.length,
    }),
    f('guard-fuzzy', '宪章审核 · 模糊判断层（规则层常驻，无需模型）', 'llm', llmReady, noLlm),
    f('autonomy', '自主唤醒（需启用开关并连接宿主）', 'host', Boolean(config && config.autonomy && config.autonomy.enabled), '默认关闭：在 设置 → 自主 中启用并接入宿主'),
  ];

  return {
    ok: true,
    llm: {
      ready: llmReady,
      keyless,
      keySource: (config && config.llm && config.llm.apiKeySource) || 'none',
      provider: (llm && llm.provider) || (config && config.llm && config.llm.provider) || null,
      model: (llm && llm.model) || (config && config.llm && config.llm.model) || null,
      authStyle: (prof && prof.authStyle) || (config && config.llm && config.llm.authStyle) || 'auto',
    },
    localEmbeddingModel: modelDir ? 'present' : 'missing',
    rustKernel: { available: kernelAvailable, ready: kernelReady },
    hosts: {
      supported: SUPPORTED_HOSTS,
      connected: connectedHosts.map((h) => ({ host: h.host, caps: h.caps || [] })),
    },
    features,
  };
}
