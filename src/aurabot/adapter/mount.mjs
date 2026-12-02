// Aurabot 挂载 —— 从 src/core-entry.mjs 搬出来的那一段（2026-12-02 审阅）
// ============================================================================
// ★ 为什么搬：core-entry 顶部原来有 11 个静态 import 指向 src/aurabot/。
//   只要这个目录不在，**整个 core 在 import 阶段就起不来** —— QQ 机器人（1.5 MB、最大的模块）
//   因此成了核心的硬依赖，哪怕使用者只想要「跨会话记忆」。
//   现在 core 只在「config.aurabot.enabled !== false 且本文件存在」时 await import 这里；
//   核心包可以完全不带 src/aurabot/，Aurabot 作为可选扩展单独发。
//
// ★ 下面的装配逻辑与原 core-entry（2026-12-02 之前的 1104–1221 行）**逐行对应**，
//   只把闭包里的 config / control / llm / outbox / _egress.mode / store / loop / tools 换成参数。
//   语义契约（测试仍逐条核对，只是改看这个文件）：
//     · onebotConnect:false 必须在 host.js 求值之前传入（core 的 events ingress 才是 QQ 接收方）；
//     · 两种 runtime 的 services.llm 都是 createAurabotLlm(llm)，不交裸 LlmClient；
//     · 出站口只交 selectAurabotOutbox 的结果，不交裸 outbox。
// ============================================================================
import { createAurabotCtx } from './ctx.mjs';
import { createBridgeWorkspaceRegistry } from './bridge-workspaces.mjs';
import { createBridgeSessionController } from './bridge-session-controller.mjs';
import { createBridgeServices } from './bridge-services.mjs';
import { createAurabotLlm } from './llm-adapter.mjs';
import { createNativeWorkspaceRegistry, createNativeSessionController, createNativeAttachments } from './native-runtime.mjs';
import { selectAurabotOutbox } from './outbox-gateway.mjs';
import { importAurabotHostBeforeEvaluation } from '../../util/aurabot-host-import.mjs';

// 面板的接口与静态资源 —— core 在挂载成功（或至少模块可加载）后经由本模块调用
export { handleAurabotApi, AURABOT_API_PREFIX } from './http.mjs';
export { handleAurabotStatic } from './static.mjs';

/**
 * 挂到一半失败时的收尾：收掉 ctx 上登记的 effect 与定时器、会话控制器的句柄。
 * （已经在跑的异步 boot 与一次性 setTimeout 不归 ctx 管，收不掉 —— 它们跑完一次就结束。）
 */
export function disposeHalfMounted({ ab, sessionController } = {}) {
  const targets = [ab && ab.ctx, ab, sessionController];
  const done = new Set();
  for (const x of targets) {
    if (!x || done.has(x)) continue;
    done.add(x);
    try { if (typeof x.dispose === 'function') x.dispose(); } catch { /* 收尾失败不盖过原错误 */ }
  }
}

/**
 * @returns {Promise<{ aurabot: object, parts: object, ingressReceiver: Function|null }>}
 */
export async function mountAurabot({ config, control, llm, outbox, egressMode, store, loop, tools }) {
  const abLog = (m) => { if (!config.quiet) console.log(m) };
  const evLog = (m) => console.log(m);
  const abMode = String((config.aurabot && config.aurabot.runtime) || process.env.AGENT_SOUL_AURABOT_RUNTIME || 'native').toLowerCase();
  const aurabotOutbox = selectAurabotOutbox(egressMode, outbox);
  if (!aurabotOutbox) {
    console.log('  aurabot 不接出站口（events.egress.mode=' + String(egressMode || 'off')
      + '）：send_group_msg / send_private_msg / send_poke 会直接拒绝，不回落直连');
  }

  let ab;
  let bridgeServices = null;
  let sessionController = null;
  let workspaceRegistry = null;

  // ★ 2026-12-02 复核补：挂到一半失败时（host.js 的 apply 抛错之类），把已经起来的 effect / 定时器收掉 ——
  //   以前 core 只打一行「挂载失败（不影响 v4）」，而失败的 Aurabot 的定时器还在后台跑。
  try {
    return await mountInner();
  } catch (e) {
    // ★ 第二轮复核修：createAurabotCtx 返回的对象自己没有 dispose，effect / 定时器登记在 ab.ctx 上（ctx.mjs 的 dispose）。
    //   上一版写的是 ab.dispose —— 永远不存在，失败的 Aurabot 的看门狗照样每 30 秒跑（实测）。
    disposeHalfMounted({ ab, sessionController });
    throw e;
  }

  async function mountInner() {
  if (abMode === 'bridge') {
    bridgeServices = createBridgeServices(control, { log: abLog });
    let abApi = null;
    sessionController = createBridgeSessionController(control, {
      log: abLog,
      revalidateMs: 30000,
      registerPromptContext: (spec) => (abApi ? abApi.registerPromptContext(spec) : () => {}),
      renderContext: () => (abApi ? abApi.renderPromptContexts() : ''),
    });
    await bridgeServices.ready();
    workspaceRegistry = createBridgeWorkspaceRegistry(control, {
      log: abLog,
      fetchArchived: () => bridgeServices.refreshArchived(),
    });
    ab = createAurabotCtx({
      onebotConnect: false,
      log: abLog,
      logLevel: config.quiet ? 'warn' : 'info',
      services: {
        llm: createAurabotLlm(llm) || bridgeServices.llm,
        agentDefaultModel: { currentSelection: () => ({ provider: llm.provider, model: llm.model }) },
        config,
        workspaceRegistry,
        sessionController,
        agents: sessionController.agents,
        sessions: bridgeServices.sessions,
        attachments: bridgeServices.attachments,
        outbox: aurabotOutbox,
      },
      control,
      eventLog: evLog,
      onRevoked: (info) => sessionController.revoke(info),
    });
    abApi = ab;
  } else {
    // ★★★ 原生全权接管模式（默认）：工作区/会话/工具/回合/附件全部由 v4 内部闭环，彻底脱离 DSH
    let abApi = null;
    workspaceRegistry = createNativeWorkspaceRegistry({ dataDir: config.dataDir, log: abLog });
    sessionController = createNativeSessionController({
      store,
      loop,
      baseTools: tools,
      workspaceRegistry,
      emitSessionEvent: (session, event) => { if (abApi) abApi.emit('session/event', session, event); },
      log: abLog,
    });
    const nativeAttachments = createNativeAttachments();
    ab = createAurabotCtx({
      onebotConnect: false,
      bridgeEvents: false,
      log: abLog,
      logLevel: config.quiet ? 'warn' : 'info',
      services: {
        llm: createAurabotLlm(llm),
        agentDefaultModel: { currentSelection: () => ({ provider: llm.provider, model: llm.model }) },
        config,
        workspaceRegistry,
        sessionController,
        agents: sessionController.agents,
        sessions: { flush: () => { try { store.saveIndexCache?.(); } catch {} } },
        attachments: nativeAttachments,
        outbox: aurabotOutbox,
      },
      eventLog: evLog,
    });
    abApi = ab;
  }

  process.env.AURABOT_NO_CONNECT = '1';
  const { host: mod, applyOptions } = await importAurabotHostBeforeEvaluation({
    options: undefined,
    importHost: () => import('../src/host.js'),
  });
  const aurabotHostApi = await mod.apply(ab.ctx, applyOptions);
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

  const parts = { mode: abMode, services: bridgeServices, sessionController, workspaceRegistry, events: ab.events };
  const v = ab.view();
  console.log('  aurabot 已挂载(' + abMode + ')：' + v.routes + ' 个接口 · 变量 ' + v.variables.length + ' 个 · 定时器 ' + v.intervals
    + (abMode === 'native' ? ' · v4原生闭环就绪' : (' · 事件层 ' + (v.events && v.events.ready ? '已就绪' : (v.events ? '未就绪' : '未建')))));
  return { aurabot: ab, parts, ingressReceiver };
  }
}
