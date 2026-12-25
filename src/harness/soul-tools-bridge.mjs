// AgentSoul v4 全能力工具桥接层 —— 将 42 个 MCP 灵魂工具、多会话编排工具与热重载插件工具统一接入内置 ToolRegistry
//
// ★ 设计纪律：
//   1. 单一真相源：直接引入 ../adapters/mcp-tools.mjs 的 TOOLS 与 callTool，绝不复制粘贴任何工具实现；
//   2. 硬安全守卫：100% 复用 write-manifest.mjs、readonlyEnabled()、soul_ledger 永久只读锁、
//      soul_ledger_append 的 promise 人签双闸门与脱敏逻辑，绝不绕过任何已有安全边界；
//   3. 原生多智能体编排：若存在 harnessRuntime，自动注册 harness_spawn_subtask / harness_list_subtasks /
//      harness_steer / harness_abort；
//   4. 热重载插件动态透传：同步监听 pluginHost 生命周期并在 specs()/execute() 前做微秒级增量对齐，
//      插件热加载、重载或停用后内置 Harness 零重启即时感知、卸载零残留。

import { TOOLS, callTool } from '../adapters/mcp-tools.mjs';
import { readonlyEnabled, classifyMcpCall, rejection } from '../security/write-manifest.mjs';
import { resolveBuiltinToolDigest } from '../tools/digest-protocol.mjs';
import { registerToolActivateGroup } from '../tools/registry.mjs';
import { registerPtcTools } from './ptc-tool.mjs';
import { registerHeavyDevTools, HEAVY_DEV_TOOL_NAMES } from './heavy-dev-tools.mjs';

export const HARNESS_ORCHESTRATION_TOOL_NAMES = Object.freeze([
  'harness_spawn_subtask',
  'harness_list_subtasks',
  'harness_steer',
  'harness_abort',
  'harness_output_subtask',
  'harness_followup_subtask',
]);

function normalizeObjectArgs(args) {
  return (args && typeof args === 'object' && !Array.isArray(args)) ? args : {};
}

function makeReadonlyBlocked(toolName, why) {
  return JSON.stringify(
    rejection('harness-bridge', { tool: toolName, write: true, verdict: 'write', why }, { tool: toolName }),
    null,
    2
  );
}

/**
 * 将 AgentSoul v4 全量灵魂能力桥接至内置 ToolRegistry。
 *
 * @param {object} toolRegistry  ToolRegistry 实例
 * @param {object} [opts]
 * @param {object} [opts.pluginHost]      PluginHost 实例（可选，支持热重载插件 MCP 工具动态透传）
 * @param {object} [opts.harnessRuntime]  HarnessRuntime 实例（可选，注册 4 个原生多会话编排工具）
 * @param {boolean|Function} [opts.readonly] 显式只读标记（可与 AGENT_SOUL_READONLY=1 叠加生效）
 * @param {Function} [opts.log]           日志回调
 */
export function registerSoulToolsBridge(toolRegistry, {
  pluginHost = null,
  harnessRuntime = null,
  workspace = null,
  readonly = null,
  log = () => {},
} = {}) {
  if (!toolRegistry || typeof toolRegistry.register !== 'function' || !toolRegistry.tools) {
    throw new Error('registerSoulToolsBridge 需要有效的 ToolRegistry 实例');
  }

  const logger = typeof log === 'function' ? log : () => {};
  const isReadonly = () => {
    if (typeof readonly === 'function') return Boolean(readonly()) || readonlyEnabled();
    return readonly === true || readonlyEnabled();
  };

  const staticUnregisters = [];
  const registeredSoulTools = [];
  const registeredHarnessTools = [];
  const skipped = [];

  // ── 1. 桥接全部 42 个 AgentSoul v4 MCP 工具（单一真相源：mcp-tools.mjs） ──
  for (const spec of TOOLS) {
    if (!spec || !spec.name) continue;
    if (toolRegistry.tools.has(spec.name)) {
      skipped.push(spec.name);
      continue;
    }
    const toolName = spec.name;
    const unreg = toolRegistry.register({
      name: toolName,
      description: spec.description || '',
      parameters: spec.inputSchema || { type: 'object', properties: {} },
      digest: spec.digest || resolveBuiltinToolDigest(toolName),
      handler: async (args, ctx = {}) => {
        const safeArgs = normalizeObjectArgs(args);
        if (isReadonly()) {
          const verdict = classifyMcpCall(toolName, safeArgs);
          if (verdict.write) {
            return JSON.stringify(rejection('harness-bridge', verdict, { tool: toolName }), null, 2);
          }
        }
        return await callTool(toolName, safeArgs, {
          sessionId: ctx && ctx.sessionId ? String(ctx.sessionId) : undefined,
          turnId: ctx && ctx.turnId ? String(ctx.turnId) : undefined,
          signal: ctx && ctx.signal ? ctx.signal : undefined,
          // ★ 包尾：内嵌 Harness 的工具结果会落盘进历史，一次性回执（_hmmChain）改交给本回合包尾
          runtimeTailSink: ctx && typeof ctx.runtimeTailSink === 'function' ? ctx.runtimeTailSink : undefined,
        });
      },
    });
    staticUnregisters.push(unreg);
    registeredSoulTools.push(toolName);
  }

  // ── 2. 注册原生多会话编排工具（当 harnessRuntime 存在时） ──
  if (harnessRuntime && typeof harnessRuntime.spawnSubtask === 'function') {
    const registerOrchestration = (def) => {
      if (toolRegistry.tools.has(def.name)) {
        skipped.push(def.name);
        return;
      }
      const unreg = toolRegistry.register(def);
      staticUnregisters.push(unreg);
      registeredHarnessTools.push(def.name);
    };

    registerOrchestration({
      name: 'harness_spawn_subtask',
      description: '派发一个独立子会话执行子任务（支持后台并行 background=true 或同步等待完成），自动纳入父子委派树追踪与递归深度保护。',
      parameters: {
        type: 'object',
        properties: {
          task: { type: 'string', description: '子任务明确目标与交付要求（必填）' },
          brief: { type: 'string', description: '可选背景信息、约束与上下游上下文' },
          background: { type: 'boolean', description: '是否后台并行执行（默认 false 等待完成；true 时立即返回 subtaskId 与 sessionId）' },
          maxSteps: { type: 'integer', description: '可选子任务步数上限（0 表示无限续航，不传走默认配置）' },
          timeoutMs: { type: 'integer', description: '可选子任务超时毫秒数（0 表示不限超时）' },
          systemContext: { type: 'string', description: '可选附加到子任务的系统上下文说明' },
        },
        required: ['task'],
      },
      digest: {
        kind: 'json',
        targetArgs: ['task', 'background'],
        foldPolicy: 'turn-end',
      },
      timeoutMs: 300000,
      handler: async (args, ctx = {}) => {
        const ctxReadonly = Boolean(ctx && (ctx.readonly === true || (ctx.preset && ctx.preset.readonly === true)));
        if (isReadonly() || ctxReadonly) {
          return makeReadonlyBlocked('harness_spawn_subtask', '只读模式禁止派生子会话任务');
        }
        const a = normalizeObjectArgs(args);
        const task = String(a.task || '').trim();
        if (!task) throw new Error('harness_spawn_subtask 需要非空 task');
        const parentSessionId = String((ctx && ctx.sessionId) || a.parentSessionId || 'root');
        const background = a.background === true;
        const spawnOpts = {
          parentSessionId,
          task,
          brief: a.brief ? String(a.brief) : '',
          background,
          ...(a.maxSteps !== undefined && a.maxSteps !== null ? { maxSteps: Number(a.maxSteps) } : {}),
          ...(Number.isFinite(Number(a.timeoutMs)) && Number(a.timeoutMs) > 0 ? { timeoutMs: Number(a.timeoutMs) } : {}),
          ...(a.systemContext ? { systemContext: String(a.systemContext) } : {}),
          ...(ctx && ctx.channel !== undefined ? { channel: ctx.channel } : {}),
          ...(ctx && ctx.sourceChannel !== undefined ? { sourceChannel: ctx.sourceChannel } : {}),
          ...(ctx && ctx.origin !== undefined ? { origin: ctx.origin } : {}),
          ...(ctx && ctx.identityDomain !== undefined ? { identityDomain: ctx.identityDomain } : {}),
          ...(ctx && ctx.domain !== undefined ? { domain: ctx.domain } : {}),
          ...(ctx && ctx.sourceTrust !== undefined ? { sourceTrust: ctx.sourceTrust } : {}),
          ...(ctx && ctx.isExternal !== undefined ? { isExternal: ctx.isExternal } : {}),
          ...(ctxReadonly ? { readonly: true } : {}),
          ...(ctx && ctx.preset && typeof ctx.preset === 'object' ? { preset: ctx.preset } : {}),
          ...(ctx && ctx.turnTools && typeof ctx.turnTools.execute === 'function' ? { tools: ctx.turnTools } : {}),
        };
        const res = await harnessRuntime.spawnSubtask(spawnOpts);
        if (background && res && typeof res === 'object') {
          // 剥离不可序列化的 promise 句柄，保留干净结构化回执
          const { promise: _ignored, ...clean } = res;
          return clean;
        }
        return res;
      },
    });

    registerOrchestration({
      name: 'harness_list_subtasks',
      description: '查看当前原生 Harness 编排器中的子任务列表、委派树与活跃会话状态（只读）。',
      parameters: {
        type: 'object',
        properties: {
          id: { type: 'string', description: '可选：指定 subtaskId 或子 sessionId 查询单条详情' },
          parentSessionId: { type: 'string', description: '可选：按父会话 ID 过滤' },
          status: { type: 'string', enum: ['running', 'done', 'aborted', 'failed'], description: '可选：按状态过滤' },
          includeTree: { type: 'boolean', description: '可选：是否返回层级委派树（默认 false）' },
        },
      },
      digest: {
        kind: 'json',
        targetArgs: ['id', 'status'],
        foldPolicy: 'turn-end',
        supersedeKey: 'harness_subtasks',
      },
      handler: async (args) => {
        const a = normalizeObjectArgs(args);
        if (a.id && typeof harnessRuntime.getSubtask === 'function') {
          const one = harnessRuntime.getSubtask(String(a.id));
          return { ok: Boolean(one), subtask: one };
        }
        const listed = harnessRuntime.listSubtasks({
          parentSessionId: a.parentSessionId ? String(a.parentSessionId) : null,
          status: a.status ? String(a.status) : null,
          includeTree: a.includeTree === true,
        });
        const view = typeof harnessRuntime.view === 'function' ? harnessRuntime.view() : null;
        return {
          ok: true,
          activeCount: view ? view.activeCount : 0,
          activeTurns: view ? view.activeTurns : [],
          ...(a.includeTree === true
            ? { items: listed.items, tree: listed.tree }
            : { subtasks: listed }),
        };
      },
    });

    registerOrchestration({
      name: 'harness_steer',
      description: '向正在运行（或空闲待办）的子会话实时注入 Steer 纠偏指令，下一步自动生效。',
      parameters: {
        type: 'object',
        properties: {
          sessionId: { type: 'string', description: '目标子会话 sessionId（必填）' },
          text: { type: 'string', description: '要注入的纠偏指令文本（必填）' },
        },
        required: ['sessionId', 'text'],
      },
      digest: {
        kind: 'json',
        targetArgs: ['sessionId'],
        foldPolicy: 'turn-end',
      },
      handler: async (args, ctx = {}) => {
        if (isReadonly()) {
          return makeReadonlyBlocked('harness_steer', '只读模式禁止向会话注入纠偏指令');
        }
        const a = normalizeObjectArgs(args);
        const sid = String(a.sessionId || '').trim();
        const text = String(a.text || '').trim();
        if (!sid || !text) throw new Error('harness_steer 需要非空 sessionId 与 text');
        return harnessRuntime.steer(sid, text, {
          source: 'harness-tool',
          fromSessionId: (ctx && ctx.sessionId) || null,
        });
      },
    });

    registerOrchestration({
      name: 'harness_abort',
      description: '通过 AbortSignal 优雅中止正在运行的子会话回合（可选级联中止其后代子任务）。',
      parameters: {
        type: 'object',
        properties: {
          sessionId: { type: 'string', description: '要中止的子会话 sessionId（必填）' },
          reason: { type: 'string', description: '可选中止原因说明' },
          cascade: { type: 'boolean', description: '是否级联中止子任务的后代会话（默认 true）' },
        },
        required: ['sessionId'],
      },
      digest: {
        kind: 'json',
        targetArgs: ['sessionId', 'reason'],
        foldPolicy: 'turn-end',
      },
      handler: async (args) => {
        if (isReadonly()) {
          return makeReadonlyBlocked('harness_abort', '只读模式禁止中止会话');
        }
        const a = normalizeObjectArgs(args);
        const sid = String(a.sessionId || '').trim();
        if (!sid) throw new Error('harness_abort 需要非空 sessionId');
        return harnessRuntime.abort(sid, String(a.reason || 'harness_tool_abort'), {
          cascade: a.cascade !== false,
        });
      },
    });

    registerOrchestration({
      name: 'harness_output_subtask',
      description: '实时读取某个子任务/子会话已产出的文本成果与状态（支持仍在 running 的子任务中途读取，不必等回合结束）。',
      parameters: {
        type: 'object',
        properties: {
          id: { type: 'string', description: '子任务 subtaskId 或子会话 sessionId（必填）' },
          maxChars: { type: 'number', description: '返回文本最大字符数，默认 12000' },
        },
        required: ['id'],
      },
      digest: { kind: 'json', targetArgs: ['id'], foldPolicy: 'turn-end' },
      handler: async (args) => {
        const a = normalizeObjectArgs(args);
        const key = String(a.id || '').trim();
        if (!key) throw new Error('harness_output_subtask 需要非空 id');
        if (typeof harnessRuntime.getSubtaskOutput !== 'function') return { ok: false, error: '当前运行时尚未加载 getSubtaskOutput（需重启 core 生效）' };
        return harnessRuntime.getSubtaskOutput(key, { maxChars: a.maxChars });
      },
    });

    registerOrchestration({
      name: 'harness_followup_subtask',
      description: '向已有子任务/子会话追问或派发后续任务：运行中则 steer 纠偏，空闲或已结束则立即拉起新回合续跑（不会只挂在队列里）。',
      parameters: {
        type: 'object',
        properties: {
          id: { type: 'string', description: '子任务 subtaskId 或子会话 sessionId（必填）' },
          text: { type: 'string', description: '要继续交代的任务或追问内容（必填）' },
        },
        required: ['id', 'text'],
      },
      digest: { kind: 'json', targetArgs: ['id'], foldPolicy: 'turn-end' },
      handler: async (args) => {
        if (isReadonly()) return makeReadonlyBlocked('harness_followup_subtask', '只读模式禁止派发续跑任务');
        const a = normalizeObjectArgs(args);
        const key = String(a.id || '').trim();
        const text = String(a.text || '').trim();
        if (!key || !text) throw new Error('harness_followup_subtask 需要非空 id 与 text');
        let targetSid = key;
        if (typeof harnessRuntime.getSubtaskOutput === 'function') {
          const info = harnessRuntime.getSubtaskOutput(key, { maxChars: 1 });
          if (info && info.ok && info.sessionId) targetSid = info.sessionId;
        }
        if (typeof harnessRuntime.followupSession === 'function') {
          return harnessRuntime.followupSession(targetSid, text, { source: 'harness-followup-tool' });
        }
        return harnessRuntime.steer(targetSid, text, { source: 'harness-followup-tool' });
      },
    });
  }

  // ── 3. 热重载插件 MCP 工具动态透传（事件联动 + specs/execute 实时同步） ──
  /** @type {Map<string, { unregister: Function, metaKey: string }>} */
  const bridgedPluginMcpTools = new Map();
  const busOffs = [];
  let disposed = false;

  function syncPluginTools() {
    if (disposed) return { added: [], updated: [], removed: [], total: 0 };
    if (!pluginHost || typeof pluginHost.listMcpTools !== 'function') {
      return { added: [], updated: [], removed: [], total: bridgedPluginMcpTools.size };
    }

    const added = [];
    const updated = [];
    const removed = [];

    // 只读模式下按安全红线不暴露动态插件工具
    if (isReadonly()) {
      for (const [name, entry] of bridgedPluginMcpTools.entries()) {
        try { entry.unregister(); } catch { /* ignore */ }
        bridgedPluginMcpTools.delete(name);
        removed.push(name);
      }
      return { added, updated, removed, total: 0 };
    }

    let dynList = [];
    try { dynList = pluginHost.listMcpTools() || []; } catch { dynList = []; }
    const activeMap = new Map();
    for (const item of dynList) {
      if (!item || !item.name) continue;
      activeMap.set(String(item.name), item);
    }

    // 移除已停用或卸载的插件工具
    for (const [name, entry] of bridgedPluginMcpTools.entries()) {
      if (!activeMap.has(name)) {
        try { entry.unregister(); } catch { /* ignore */ }
        bridgedPluginMcpTools.delete(name);
        removed.push(name);
      }
    }

    // 注册新增或元数据变更的插件工具（handler 动态路由到 pluginHost.callMcpTool，热重载后立刻命中新实现）
    for (const [name, item] of activeMap.entries()) {
      const schema = item.inputSchema || { type: 'object', properties: {} };
      const desc = String(item.description || '');
      const metaKey = JSON.stringify([item.pluginId || '', desc, schema]);
      const existing = bridgedPluginMcpTools.get(name);
      if (existing) {
        if (existing.metaKey === metaKey && toolRegistry.tools.has(name)) continue;
        try { existing.unregister(); } catch { /* ignore */ }
        bridgedPluginMcpTools.delete(name);
        updated.push(name);
      } else if (toolRegistry.tools.has(name)) {
        // 已被静态工具或插件 ctx.registerTool 同名注册，不覆盖
        continue;
      } else {
        added.push(name);
      }

      const unreg = toolRegistry.register({
        name,
        description: desc,
        parameters: schema,
        digest: item.digest || resolveBuiltinToolDigest(name, item.pluginId),
        handler: async (args, ctx = {}) => {
          if (isReadonly() || Boolean(ctx && ctx.readonly)) {
            return makeReadonlyBlocked(name, '只读模式或只读 Preset 禁止调用热加载插件动态工具');
          }
          const res = await pluginHost.callMcpTool(name, normalizeObjectArgs(args), ctx || {});
          return typeof res === 'string' ? res : JSON.stringify(res ?? null, null, 2);
        },
      });
      bridgedPluginMcpTools.set(name, { unregister: unreg, metaKey });
    }

    return { added, updated, removed, total: bridgedPluginMcpTools.size };
  }

  // 启动时立即执行一次同步
  const initialPluginSync = syncPluginTools();

  // 订阅 pluginHost.bus 生命周期事件，热加载 / 热重载 / 停用 / 时光机回滚即时刷新
  if (pluginHost && pluginHost.bus && typeof pluginHost.bus.on === 'function') {
    const lifecycleEvents = [
      'plugin:activated',
      'plugin:deactivated',
      'plugin:reloaded',
      'plugin:rollback',
      'plugin:faulted',
      'plugin:snapshot-restored',
    ];
    for (const ev of lifecycleEvents) {
      try {
        const off = pluginHost.bus.on(ev, () => {
          try { syncPluginTools(); } catch { /* ignore */ }
        });
        if (typeof off === 'function') busOffs.push(off);
      } catch { /* ignore */ }
    }
  }

  // 在当前 toolRegistry 实例上包一层极轻的 specs/execute 前置同步，保证即使无事件延迟也能 100% 实时感知热重载插件工具
  let restoreRegistryMethods = null;
  if (pluginHost && typeof pluginHost.listMcpTools === 'function') {
    const hasOwnSpecs = Object.prototype.hasOwnProperty.call(toolRegistry, 'specs');
    const hasOwnExecute = Object.prototype.hasOwnProperty.call(toolRegistry, 'execute');
    const prevSpecs = toolRegistry.specs;
    const prevExecute = toolRegistry.execute;

    toolRegistry.specs = function bridgedSpecs(scope = 'global', opts = null) {
      syncPluginTools();
      return prevSpecs.call(this, scope, opts);
    };
    toolRegistry.execute = function bridgedExecute(name, args, ctx = {}) {
      syncPluginTools();
      return prevExecute.call(this, name, args, ctx);
    };

    restoreRegistryMethods = () => {
      if (hasOwnSpecs) toolRegistry.specs = prevSpecs;
      else delete toolRegistry.specs;
      if (hasOwnExecute) toolRegistry.execute = prevExecute;
      else delete toolRegistry.execute;
    };
  }

  // ── 4. 注册按需增强版 PTC 工具（soul_ptc_exec / soul_ptc_catalog，幂等跳过已存在） ──
  const ptcReg = registerPtcTools(toolRegistry, { readonly: isReadonly, log: logger });
  if (ptcReg && typeof ptcReg.dispose === 'function') {
    staticUnregisters.push(() => ptcReg.dispose());
  }
  const registeredPtcTools = Array.isArray(ptcReg?.registered) ? ptcReg.registered : [];
  if (Array.isArray(ptcReg?.skipped)) {
    for (const s of ptcReg.skipped) skipped.push(s);
  }

  // ── 4.5. 注册 tiered 分层工具组按需激活工具（幂等跳过已存在） ──
  const activatorUnreg = registerToolActivateGroup(toolRegistry);
  if (typeof activatorUnreg === 'function') {
    staticUnregisters.push(activatorUnreg);
  }

  // ── 5. 注册重型开发工程工具（harness_run_test_gate / harness_git_checkpoint / harness_core_readiness） ──
  const heavyDevReg = registerHeavyDevTools(toolRegistry, {
    workspace,
    harnessRuntime,
    pluginHost,
    readonly: isReadonly,
    log: logger,
  });
  if (heavyDevReg && typeof heavyDevReg.dispose === 'function') {
    staticUnregisters.push(() => heavyDevReg.dispose());
  }
  const registeredHeavyDevTools = Array.isArray(heavyDevReg?.registered) ? heavyDevReg.registered : [];
  if (Array.isArray(heavyDevReg?.skipped)) {
    for (const s of heavyDevReg.skipped) skipped.push(s);
  }

  logger(
    '已桥接 ' + registeredSoulTools.length + ' 个灵魂 MCP 工具'
    + (registeredHarnessTools.length ? (' + ' + registeredHarnessTools.length + ' 个多会话编排工具') : '')
    + (registeredPtcTools.length ? (' + ' + registeredPtcTools.length + ' 个按需 PTC 工具') : '')
    + (registeredHeavyDevTools.length ? (' + ' + registeredHeavyDevTools.length + ' 个重型开发工程工具') : '')
    + (initialPluginSync.total ? (' + ' + initialPluginSync.total + ' 个动态插件 MCP 工具') : '')
    + (skipped.length ? ('（跳过已存在 ' + skipped.length + ' 个）') : '')
  );

  function dispose() {
    if (disposed) return;
    disposed = true;
    for (const off of busOffs.splice(0)) {
      try { off(); } catch { /* ignore */ }
    }
    if (restoreRegistryMethods) {
      try { restoreRegistryMethods(); } catch { /* ignore */ }
      restoreRegistryMethods = null;
    }
    for (const [, entry] of bridgedPluginMcpTools.entries()) {
      try { entry.unregister(); } catch { /* ignore */ }
    }
    bridgedPluginMcpTools.clear();
    for (let i = staticUnregisters.length - 1; i >= 0; i--) {
      try { staticUnregisters[i](); } catch { /* ignore */ }
    }
    staticUnregisters.length = 0;
  }

  return {
    registeredSoulTools,
    registeredHarnessTools,
    registeredPtcTools,
    registeredHeavyDevTools,
    skipped,
    syncPluginTools,
    dispose,
  };
}

export default {
  registerSoulToolsBridge,
  HARNESS_ORCHESTRATION_TOOL_NAMES,
  HEAVY_DEV_TOOL_NAMES,
};
