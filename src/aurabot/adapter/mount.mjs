// Aurabot 纯 Rust 微内核薄协调器（AgentSoul v4 Pure-Rust AuraBot Coordinator）
// ============================================================================
// ★ 定位：旧版 JS AuraBot 宿主（src/aurabot/src/host.js）已彻底退役；
//   所有 QQ / OneBot / SnowLuma / 人格 / 群聊策略均由原生 Rust `agent-soul-aurabot`
//   （集成于 `agent-soul-kernel`）执行，AI 回合经由 `POST /api/internal/aurabot/turn`
//   回调 AgentSoul Core 的 SocialToolGuard + AgentLoop / LlmClient。
//   本模块只做轻量的只读状态归类与 Rust Kernel 协调，绝不引入任何旧 JS 宿主代码。
// ============================================================================

import { selectAurabotOutbox } from './outbox-gateway.mjs';
import { readonlyEnabled } from '../../security/write-manifest.mjs';

export const AURABOT_API_PREFIX = '/api/aurabot/rust/api';

/**
 * /aurabot 面板与健康检查使用的内置状态诊断描述。
 */
export const AURABOT_STATUS_MESSAGES = Object.freeze({
  mounted: 'Pure-Rust AuraBot 引擎已就绪并运行中',
  loading: 'Pure-Rust AuraBot 引擎正在初始化中',
  disabled: 'Aurabot 已在配置中显式关闭（config.aurabot.enabled = false），如需启用请重新打开配置',
  managed: '当前处于托管预检模式（managed preflight），已跳过 Aurabot 副作用挂载',
  readonly: '当前处于只读模式（AGENT_SOUL_READONLY=1），已跳过 Aurabot 副作用挂载',
  unavailable: 'Rust 微内核（agent-soul-kernel）暂未就绪，AuraBot 处于待命降级态',
  failed: 'Aurabot 初始化失败，核心服务与事件投递已自动优雅降级',
});

/**
 * 生成给 /api/aurabot/status 与 /api/health.aurabot 的结构化状态报告。
 * @param {{ state?: string, error?: string, mode?: string }} [info]
 */
export function formatAurabotStatus(info = {}) {
  const rawState = String((info && info.state) || 'loading');
  const state = Object.prototype.hasOwnProperty.call(AURABOT_STATUS_MESSAGES, rawState) ? rawState : 'loading';
  const error = state === 'failed' ? String((info && info.error) || '').slice(0, 240) : '';
  return {
    builtin: true,
    state,
    ready: state === 'mounted',
    mode: info && info.mode ? String(info.mode) : 'rust',
    managedBy: 'agentsoul',
    reason: AURABOT_STATUS_MESSAGES[state],
    error,
  };
}

/**
 * 回收协调器相关资源（异常不覆盖原始错误）。
 */
export function disposeHalfMounted({ ab, sessionController, globalTools } = {}) {
  const targets = [ab && ab.ctx, ab, sessionController, globalTools];
  const done = new Set();
  for (const x of targets) {
    if (!x || done.has(x)) continue;
    done.add(x);
    try {
      if (typeof x.dispose === 'function') x.dispose();
    } catch { /* 收尾失败不掩盖原始错误 */ }
  }
}

/**
 * 创建 Pure-Rust AuraBot 协调器：
 *   - 动态感知 Rust Kernel 就绪态，对外输出 `{ mode: 'rust', state: 'mounted', ready: true }`；
 *   - 通过受控 `selectAurabotOutbox` 或 Rust Kernel `/kernel/aurabot/api/test-send` 提供统一出站发送适配器；
 *   - 零旧版 JS 宿主依赖，零副作用。
 */
export function createRustAurabotCoordinator({
  config = {},
  kernel = null,
  harnessRuntime = null,
  outbox = null,
  getOutbox = null,
  egressMode = 'off',
  getEgressMode = null,
  managedPreflight = false,
  readonly = null,
} = {}) {
  const cfg = config || {};
  const enabled = !(cfg.aurabot && cfg.aurabot.enabled === false);
  const isReadonly = () => (typeof readonly === 'function' ? Boolean(readonly()) : (readonly !== null ? Boolean(readonly) : readonlyEnabled()));
  const isKernelReady = () => Boolean(kernel && typeof kernel.isReady === 'function' && kernel.isReady());
  const isHarnessManaged = () => Boolean(harnessRuntime && typeof harnessRuntime.runTurn === 'function');
  const resolveEgressMode = () => (typeof getEgressMode === 'function' ? getEgressMode() : egressMode);
  const resolveOutbox = () => selectAurabotOutbox(resolveEgressMode(), typeof getOutbox === 'function' ? getOutbox() : outbox);

  function getStatus() {
    if (managedPreflight) return formatAurabotStatus({ state: 'managed', mode: 'rust' });
    if (isReadonly()) return formatAurabotStatus({ state: 'readonly', mode: 'rust' });
    if (!enabled) return formatAurabotStatus({ state: 'disabled', mode: 'rust' });
    if (isKernelReady()) return formatAurabotStatus({ state: 'mounted', mode: 'rust' });
    return formatAurabotStatus({ state: 'unavailable', mode: 'rust' });
  }

  /**
   * 给 Federation SessionRouter 等内部组件使用的轻量发送服务：
   * 优先走 Rust Kernel `/kernel/aurabot/api/test-send`，降级走受控 Core Outbox。
   */
  function getService() {
    const st = getStatus();
    if (!st.ready && !resolveOutbox()) return null;
    return {
      mode: 'rust',
      managedBy: 'agentsoul',
      async send({ target = '', text = '' } = {}) {
        const cleanText = String(text || '').trim();
        if (!cleanText) return { ok: false, error: '发送内容不能为空' };
        if (isKernelReady() && typeof kernel.aurabotApiWithStatus === 'function') {
          const payload = target ? { target, text: cleanText } : { text: cleanText };
          const res = await kernel.aurabotApiWithStatus('POST', 'test-send', payload, 8000).catch(() => null);
          if (res && res.ok && res.body && res.body.ok !== false) {
            return { ok: true, via: 'rust-kernel', ...(res.body || {}) };
          }
          if (res && res.body && res.body.ok === false) {
            return { ok: false, via: 'rust-kernel', error: res.body.error || res.body.message || res.error || 'Rust AuraBot 拒绝发送' };
          }
        }
        const ob = resolveOutbox();
        if (ob && typeof ob.send === 'function' && target) {
          const obRes = await ob.send(target, cleanText);
          if (obRes && obRes.ok === true) {
            return { ok: true, via: 'core-outbox', messageId: obRes.messageId ?? null };
          }
          return { ok: false, via: 'core-outbox', error: (obRes && (obRes.error || obRes.message)) || 'Outbox 发送失败' };
        }
        return { ok: false, error: 'Rust AuraBot 引擎与受控 Outbox 均未就绪' };
      },
    };
  }

  return {
    mode: 'rust',
    managedBy: 'agentsoul',
    get harnessManaged() { return isHarnessManaged(); },
    getHarnessRuntime: () => harnessRuntime,
    getStatus,
    isReady: () => getStatus().ready,
    getOutbox: resolveOutbox,
    getService,
    dispose() {},
  };
}

/**
 * 兼容入口：装配 Pure-Rust AuraBot 协调器（不再加载旧版 JS host.js）。
 */
export async function mountAurabot(opts = {}) {
  const coordinator = createRustAurabotCoordinator(opts);
  const status = coordinator.getStatus();
  return {
    aurabot: coordinator,
    parts: { mode: 'rust' },
    globalTools: null,
    reloadConfigFromDisk: null,
    getService: () => coordinator.getService(),
    ingressReceiver: null,
    status,
  };
}
