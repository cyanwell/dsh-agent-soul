// Aurabot 内置装配与稳健挂载入口（AgentSoul v4 完整内置能力）
// ============================================================================
// ★ 定位：Aurabot 是 AgentSoul v4 的完整内置社交能力。
//   本模块负责把装配、白一花会话作用域与宿主状态同步、以及半挂载失败收尾收敛到一处：
//     · 配置显式关闭（config.aurabot.enabled === false）或托管预检时可跳过挂载；
//     · 挂载中途抛错时由 disposeHalfMounted() 彻底回收定时器、effect 与会话句柄，
//       杜绝半挂载状态泄漏；
//     · 同步向 /aurabot 状态诊断提供真实状态（mounted / disabled / managed / failed / loading）；
//     · 装配契约保持不变：
//         1) onebotConnect: false 在 host.js 求值前传入（core events ingress 独占 QQ 入站）；
//         2) 两种 runtime 的 services.llm 均使用 createAurabotLlm(llm)，不交裸 LlmClient；
//         3) 出站口仅交 selectAurabotOutbox(egressMode, outbox) 的结果，不交裸 outbox；
//         4) bridge 模式下按 sessionId 隔离 promptContexts，并把 host/state 同步到 retainOnly。
// ============================================================================

import { createAurabotCtx } from './ctx.mjs';
import { createBridgeWorkspaceRegistry } from './bridge-workspaces.mjs';
import { createBridgeSessionController } from './bridge-session-controller.mjs';
import { createBridgeServices } from './bridge-services.mjs';
import { createAurabotLlm } from './llm-adapter.mjs';
import { createNativeWorkspaceRegistry, createNativeSessionController, createNativeAttachments, isFullPowerAurabotPreset, createGlobalAurabotToolsAdapter } from './native-runtime.mjs';
import { selectAurabotOutbox } from './outbox-gateway.mjs';
import { importAurabotHostBeforeEvaluation } from '../../util/aurabot-host-import.mjs';
import { readonlyEnabled } from '../../security/write-manifest.mjs';

export { handleAurabotApi, AURABOT_API_PREFIX } from './http.mjs';
export { handleAurabotStatic } from './static.mjs';

/**
 * /aurabot 面板与健康检查使用的内置状态诊断描述。
 */
export const AURABOT_STATUS_MESSAGES = Object.freeze({
  mounted: 'Aurabot 已挂载并运行中',
  loading: 'Aurabot 正在初始化挂载中',
  disabled: 'Aurabot 已在配置中显式关闭（config.aurabot.enabled = false），如需启用请重新打开配置',
  managed: '当前处于托管预检模式（managed preflight），已跳过 Aurabot 副作用挂载',
  readonly: '当前处于只读模式（AGENT_SOUL_READONLY=1），已跳过 Aurabot 副作用挂载',
  failed: 'Aurabot 挂载失败，核心服务与事件投递已自动优雅降级',
});

/**
 * 生成给 /aurabot 状态页与诊断 API 的结构化状态报告。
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
    mode: info && info.mode ? String(info.mode) : null,
    reason: AURABOT_STATUS_MESSAGES[state],
    error,
  };
}

/**
 * 挂载到一半失败时的完整收尾：
 *   回收 ab.ctx 上登记的 effect / disposer / 定时器 / 事件订阅，以及 sessionController 句柄。
 *   收尾异常绝不覆盖原始挂载错误。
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
 * 挂载内置 Aurabot（native 原生闭环模式为默认；bridge 模式可选）。
 *
 * @param {object} opts
 * @returns {Promise<{ aurabot: object, parts: object, ingressReceiver: Function|null, status: object }>}
 */
export async function mountAurabot({ config, control, llm, outbox, getOutbox = null, egressMode, getEgressMode = null, store, loop, tools, importHost } = {}) {
  const cfg = config || {};
  const abLog = (m) => { if (!cfg.quiet) console.log(m); };
  const evLog = (m) => console.log(m);
  const abMode = String((cfg.aurabot && cfg.aurabot.runtime) || process.env.AGENT_SOUL_AURABOT_RUNTIME || 'native').toLowerCase();
  const resolveEgressMode = () => (typeof getEgressMode === 'function' ? getEgressMode() : egressMode);
  const resolveOutbox = () => selectAurabotOutbox(resolveEgressMode(), typeof getOutbox === 'function' ? getOutbox() : outbox);
  const initialAurabotOutbox = resolveOutbox();
  if (!initialAurabotOutbox) {
    console.log('  aurabot 不接出站口（events.egress.mode=' + String(resolveEgressMode() || 'off')
      + '）：send_group_msg / send_private_msg / send_poke 会直接拒绝，不回落直连');
  }
  const extraPrivatePresets = [];
  if (cfg.aurabot && cfg.aurabot.presets && cfg.aurabot.presets.private) {
    extraPrivatePresets.push(cfg.aurabot.presets.private);
  }

  let ab = null;
  let bridgeServices = null;
  let sessionController = null;
  let workspaceRegistry = null;
  let globalTools = null;

  try {
    return await mountInner();
  } catch (e) {
    disposeHalfMounted({ ab, sessionController, globalTools });
    throw e;
  }

  async function mountInner() {
    // 即使 onebotConnect: false（入站归 Core eventsIngress），正常启动下允许受控自动拉起已安装的 SnowLuma 网关；
    // 在只读 / managedTemp / 外部显式 AURABOT_NO_CONNECT=1 模式下严格禁止自动拉起任何外部子进程。
    const allowSnowlumaAutoStart = !cfg.__managedTemp && !readonlyEnabled() && process.env.AURABOT_NO_CONNECT !== '1';
    if (abMode === 'bridge') {
      bridgeServices = createBridgeServices(control, { log: abLog });
      let abApi = null;
      sessionController = createBridgeSessionController(control, {
        log: abLog,
        revalidateMs: 30000,
        registerPromptContext: (spec) => (abApi ? abApi.registerPromptContext(spec) : () => {}),
        renderContext: (sessionId) => (abApi ? abApi.renderPromptContexts(sessionId) : ''),
      });
      await bridgeServices.ready();
      workspaceRegistry = createBridgeWorkspaceRegistry(control, {
        log: abLog,
        fetchArchived: () => bridgeServices.refreshArchived(),
      });
      ab = createAurabotCtx({
        onebotConnect: false,
        snowlumaAutoStart: allowSnowlumaAutoStart,
        managedTemp: Boolean(cfg.__managedTemp),
        log: abLog,
        logLevel: cfg.quiet ? 'warn' : 'info',
        services: {
          llm: createAurabotLlm(llm) || bridgeServices.llm,
          agentDefaultModel: { currentSelection: () => ({ provider: llm && llm.provider, model: llm && llm.model }) },
          config: cfg,
          workspaceRegistry,
          sessionController,
          agents: sessionController.agents,
          sessions: bridgeServices.sessions,
          attachments: bridgeServices.attachments,
          get outbox() { return resolveOutbox(); },
        },
        control,
        eventLog: evLog,
        onRevoked: (info) => sessionController.revoke(info),
        onHostState: (data) => {
          try {
            if (!data || !Array.isArray(data.agents)) return;
            const live = data.agents
              .map((a) => String((a && (a.sessionId || a.id)) || ''))
              .filter(Boolean);
            sessionController.retainOnly(live);
          } catch { /* 清理失败不影响主链路，revalidateMs 超时兜底仍在 */ }
        },
      });
      abApi = ab;
    } else {
      // ★ 原生全权接管模式（默认）：工作区/会话/工具/回合/附件全部由 v4 内部闭环
      let abApi = null;
      workspaceRegistry = createNativeWorkspaceRegistry({ dataDir: cfg.dataDir, log: abLog });
      sessionController = createNativeSessionController({
        store,
        loop,
        baseTools: tools,
        workspaceRegistry,
        privatePresets: extraPrivatePresets,
        emitSessionEvent: (session, event) => { if (abApi) abApi.emit('session/event', session, event); },
        renderContext: (sessionId) => (abApi ? abApi.renderPromptContexts(sessionId) : ''),
        renderSystemVariables: (sessionPreset) => {
          if (!abApi || !abApi.variables) return '';
          if (/(?:^|[-_])chat$/i.test(String(sessionPreset || ''))) return '';
          const isPriv = isFullPowerAurabotPreset(sessionPreset, extraPrivatePresets);
          const keys = ['aurabot_persona', isPriv ? 'aurabot_rules_private' : 'aurabot_rules_social'];
          const parts = [];
          for (const k of keys) {
            const fn = abApi.variables.get(k);
            if (typeof fn !== 'function') continue;
            try {
              const val = String(fn() || '').trim();
              if (val) parts.push(val);
            } catch {}
          }
          return parts.join('\n\n');
        },
        log: abLog,
      });
      const nativeAttachments = createNativeAttachments();
      globalTools = createGlobalAurabotToolsAdapter(tools, { log: abLog });
      ab = createAurabotCtx({
        onebotConnect: false,
        snowlumaAutoStart: allowSnowlumaAutoStart,
        managedTemp: Boolean(cfg.__managedTemp),
        bridgeEvents: false,
        log: abLog,
        logLevel: cfg.quiet ? 'warn' : 'info',
        services: {
          llm: createAurabotLlm(llm),
          agentDefaultModel: { currentSelection: () => ({ provider: llm && llm.provider, model: llm && llm.model }) },
          config: cfg,
          workspaceRegistry,
          sessionController,
          agents: sessionController.agents,
          ...(globalTools ? { tools: globalTools } : {}),
          sessions: { flush: () => { try { store && store.saveIndexCache && store.saveIndexCache(); } catch {} } },
          attachments: nativeAttachments,
          get outbox() { return resolveOutbox(); },
        },
        eventLog: evLog,
      });
      if (globalTools) {
        ab.ctx.effect(() => () => { globalTools.dispose(); }, 'aurabot: 回收全局联动工具');
      }
      abApi = ab;
    }

    // 注意：不再无条件写 process.env.AURABOT_NO_CONNECT = '1'，以免误杀受控 SnowLuma 自动拉起；
    // Core 独占 QQ 入站已由 createAurabotCtx({ onebotConnect: false }) → ctx.aurabotOneBotConnect === false 严格保障。
    const { host: mod, applyOptions } = await importAurabotHostBeforeEvaluation({
      options: undefined,
      importHost: typeof importHost === 'function' ? importHost : () => import('../src/host.js'),
    });
    const aurabotHostApi = await mod.apply(ab.ctx, applyOptions);
    if (aurabotHostApi && ab) {
      ab.snowluma = aurabotHostApi.snowluma || null;
      ab.getConfig = typeof aurabotHostApi.getConfig === 'function' ? aurabotHostApi.getConfig : null;
      ab.watchdog = typeof aurabotHostApi.watchdog === 'function' ? aurabotHostApi.watchdog : null;
    }
    const ingressReceiver = aurabotHostApi && typeof aurabotHostApi.receiveCoreIngressEvent === 'function'
      ? (event, meta) => aurabotHostApi.receiveCoreIngressEvent(event, meta)
      : null;
    if (!ingressReceiver) console.log('  Aurabot未提供Core ingress receiver；QQ消息不会扇出到Aurabot模块');

    if (abMode === 'bridge') {
      if (ab.events) {
        ab.events.start()
          .then((s) => {
            console.log('  事件层已接上：sub=' + String(s.subscriptionId || '?')
              + ' · resumeFrom=' + s.resumeFrom + ' · backlog=' + s.stats.fromBacklog + ' 帧');
          })
          .catch((e) => {
            console.log('  事件层**没**接上（她的回复回不到 QQ）：' + String((e && e.message) || e).slice(0, 240));
          });
      } else {
        console.log('  事件层没建起来（ctx 里没有 bridge-events 实例）—— 她的回复回不到 QQ');
      }
    }

    const reloadConfigFromDisk = aurabotHostApi && typeof aurabotHostApi.reloadConfigFromDisk === 'function'
      ? () => aurabotHostApi.reloadConfigFromDisk()
      : null;

    const parts = { mode: abMode, services: bridgeServices, sessionController, workspaceRegistry, events: ab.events, globalTools, reloadConfigFromDisk };
    const v = ab.view();
    console.log('  aurabot 已挂载(' + abMode + ')：' + v.routes + ' 个接口 · 变量 ' + v.variables.length + ' 个 · 定时器 ' + v.intervals
      + (abMode === 'native' ? ' · v4原生闭环就绪' : (' · 事件层 ' + (v.events && v.events.ready ? '已就绪' : (v.events ? '未就绪' : '未建')))));
    return {
      aurabot: ab,
      parts,
      globalTools,
      reloadConfigFromDisk,
      getService: () => (ab && typeof ab.getService === 'function' ? ab.getService('aurabot') : null),
      ingressReceiver,
      status: formatAurabotStatus({ state: 'mounted', mode: abMode }),
    };
  }
}
