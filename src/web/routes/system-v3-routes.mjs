// src/web/routes/system-v3-routes.mjs —— AgentSoul v3.0 架构全景聚合状态路由
// ============================================================================
// GET /api/v3/architecture/status
// 为桌面端 Rust 与 Web 端提供一次性拉取 v3.0 核心神经架构全景的标准只读契约：
//   - ECHO v3.0 神经总线遥测（L0/L1/L2 命中、CRAG 分布、适应度生态位、Darwin 进化代数）
//   - HuanQi v3.0 虚拟内存配置（步级无损观察遮蔽 keepSteps=3、Cache-Aware 守门开关）
//   - P1 硬件感知精排状态（可选，非阻塞缓存读）
//   - 7 大正交主域 IA 清单与老配置 100% 兼容声明

import { DEFAULT_STEP_MASK_CONFIG } from '../../memory/huanqi/step-masker.mjs';
import { getDefaultRerankerManager } from '../../db/echo-reranker.mjs';

export const V3_PRIMARY_DOMAINS = Object.freeze([
  { id: 'chat', label: '对话', webPath: '/shell' },
  { id: 'lumen', label: '灵境', webPath: '/lumen' },
  { id: 'echo', label: '记忆', webPath: '/echo' },
  { id: 'team', label: '团队', webPath: '/team' },
  { id: 'aurabot', label: 'AuraBot', webPath: '/aurabot' },
  { id: 'plugins', label: '插件', webPath: '/plugins' },
  { id: 'settings', label: '设置', webPath: '/settings' },
]);

export function isSystemV3RoutePath(pathname) {
  return pathname === '/api/v3/architecture/status';
}

export async function handleSystemV3Routes(req, res, url, deps = {}) {
  const { config, loop, echoKernel, json } = deps;
  if (url.pathname !== '/api/v3/architecture/status') return false;
  if (req.method !== 'GET' && req.method !== 'HEAD') {
    json(res, 405, { ok: false, error: '只支持 GET' });
    return true;
  }

  const kernelRef = echoKernel || (loop && loop.__echoKernel) || globalThis.__echoKernel || null;
  const echoSnapshot = kernelRef && typeof kernelRef.getObservabilitySnapshot === 'function'
    ? kernelRef.getObservabilitySnapshot()
    : { available: false, version: 'echo-kernel/3.0' };

  let rerankerSummary = null;
  try {
    const rerankDir = (config && typeof config.dataDir === 'string' && config.dataDir.trim())
      ? config.dataDir
      : '.';
    const mgr = getDefaultRerankerManager(rerankDir);
    const st = await mgr.getStatus({ forceRefreshHardware: false });
    if (st && st.ok) {
      rerankerSummary = {
        activeTier: st.activeInstalledTier || 'off',
        recommendedTier: st.recommendation?.recommendedTier || st.recommendation?.tier || 'off',
        gpuName: st.hardware?.gpuName || null,
        ramGB: st.hardware?.totalRamGb ?? null,
        state: st.download?.state || 'idle',
      };
    }
  } catch { /* 非关键字段，降级为 null */ }

  const ctxCfg = (config && config.context) || {};
  json(res, 200, {
    ok: true,
    architectureVersion: '3.0.0',
    primaryDomains: V3_PRIMARY_DOMAINS,
    echoKernel: echoSnapshot,
    huanqiVm: {
      version: 'huanqi-vm/3.0',
      stepMaskEnabled: ctxCfg.stepMaskEnabled !== false,
      stepMaskKeepSteps: Number(ctxCfg.stepMaskKeepSteps) || DEFAULT_STEP_MASK_CONFIG.keepRecentSteps,
      stepMaskMinChars: Number(ctxCfg.stepMaskMinChars) || DEFAULT_STEP_MASK_CONFIG.minMaskChars,
      cacheAwareEpochGate: true,
      echoPagingContract: true,
    },
    reranker: rerankerSummary,
    configCompat: {
      preservesV2Config: true,
      preservesDataDir: true,
    },
  });
  return true;
}

export default { V3_PRIMARY_DOMAINS, isSystemV3RoutePath, handleSystemV3Routes };
