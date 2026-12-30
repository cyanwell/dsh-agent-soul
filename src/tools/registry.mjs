// 工具注册表 + 单调守卫
//
// ★ 守卫契约照抄 DSH 的 ToolGuard（官方类型定义 index.d.ts:489）：
//     type ToolGuard = (exec) => string | undefined
//   返回字符串 = 拒绝（字符串即理由）；返回 undefined = 不表态。
//   **没有 allow 这个返回值** —— 所以多守卫的求值顺序不会把否决翻回允许。

import {
  validateDigestSpec,
  createFoldedArgSentinelGuard,
  extractToolDigest,
  resolveLifecycleMeta,
  resolveSupersedeKey,
  countLines,
} from './digest-protocol.mjs';
import { normalizeToolOutcome } from '../harness/tool-executor.mjs';
import {
  DEFAULT_POLICY,
  classifyTool,
  evaluateToolPolicy,
  normalizePolicy,
} from '../harness/tool-policy.mjs';

export const DEFAULT_DIGEST = Object.freeze({
  kind: 'auto',
  targetArgs: Object.freeze([]),
  foldPolicy: 'turn-end',
});

export const DEFAULT_REGISTRY_LOG_CAP = 2048;
const MAX_LATE_SETTLEMENTS = 256;

const READ_CLASS = Object.freeze({ effects: Object.freeze(['read']), concurrentSafe: true, replaySafe: true });
const WRITE_CLASS = Object.freeze({ effects: Object.freeze(['write']), concurrentSafe: false, replaySafe: false });
const EXEC_CLASS = Object.freeze({ effects: Object.freeze(['exec']), concurrentSafe: false, replaySafe: false });
const NETWORK_CLASS = Object.freeze({ effects: Object.freeze(['network']), concurrentSafe: false, replaySafe: false });

/**
 * Built-in known AgentSoul tool effect classifications extending tool-policy's
 * DEFAULT_TOOL_EFFECT_MAP. Any tool absent from explicit def.effect(s),
 * DEFAULT_TOOL_EFFECT_MAP, this table, and controlled built-in namespaces
 * remains strictly `unknown` (fail-closed).
 */
export const KNOWN_AGENT_SOUL_EFFECT_MAP = Object.freeze({
  // Builtin & coder tools
  read_file: READ_CLASS,
  read_file_range: READ_CLASS,
  list_dir: READ_CLASS,
  glob: READ_CLASS,
  glob_files: READ_CLASS,
  grep: READ_CLASS,
  grep_files: READ_CLASS,
  workspace_status: READ_CLASS,
  tool_log_read: READ_CLASS,
  todo_read: READ_CLASS,
  ask_user: READ_CLASS,
  tool_activate_group: READ_CLASS,
  write_file: WRITE_CLASS,
  edit_file: WRITE_CLASS,
  patch_file: WRITE_CLASS,
  apply_patch: WRITE_CLASS,
  multi_edit: WRITE_CLASS,
  todo_write: WRITE_CLASS,
  run_shell: EXEC_CLASS,
  delegate: EXEC_CLASS,
  web_fetch: NETWORK_CLASS,
  web_search: NETWORK_CLASS,
  notify_lead: NETWORK_CLASS,
  // Background job tools
  job_start: EXEC_CLASS,
  job_output: READ_CLASS,
  job_kill: EXEC_CLASS,
  job_list: READ_CLASS,
  // PTC & Harness orchestration tools
  ptc_run: EXEC_CLASS,
  ptc_batch: EXEC_CLASS,
  soul_ptc_catalog: READ_CLASS,
  soul_ptc_exec: EXEC_CLASS,
  harness_list_subtasks: READ_CLASS,
  harness_spawn_subtask: EXEC_CLASS,
  harness_steer: EXEC_CLASS,
  harness_abort: EXEC_CLASS,
  // DSH & DualCore built-in plugins
  dsh_status: READ_CLASS,
  dsh_sessions: READ_CLASS,
  dsh_context_inspect: READ_CLASS,
  dsh_dispatch: EXEC_CLASS,
  dualcore_status: READ_CLASS,
  dualcore_heal_now: EXEC_CLASS,
  dualcore_rollback: EXEC_CLASS,
});

const MCP_NAMESPACED_RE = /^mcp_[a-z0-9_-]+__[a-z0-9_-]+$/i;
const PLUGIN_NAMESPACED_RE = /^plugin_[a-z0-9_-]+$/i;

const SOUL_READ_ONLY_TOOLS = new Set([
  'soul_echo_search',
  'soul_echo_graph',
  'soul_echo_open',
  'soul_echo_stats',
  'soul_echo_semantic_search',
  'soul_echo_window_search',
  'soul_recall',
  'soul_query',
  'soul_grep',
  'soul_file',
  'soul_frame',
  'soul_sessions',
  'soul_self',
  'soul_persona',
  'soul_skill',
  'soul_context',
  'soul_health',
  'soul_diagnose',
  'soul_mnemon',
  'soul_autonomy',
  'soul_ledger_trace',
  'soul_federation_peers',
  'soul_telemetry_status',
  'soul_telemetry_ping',
  'soul_ptc_catalog',
  'soul_cua_status',
  'soul_cua_list_windows',
  'soul_cua_inspect_window',
  'soul_cua_capture_window',
]);

/**
 * Resolve built-in / controlled subsystem effect metadata when a tool definition
 * did not explicitly declare effect/effects/sideEffect/classify.
 * Truly unknown / arbitrary tools ALWAYS return null so tool-policy stays fail-closed.
 */
export function resolveKnownToolEffect(toolName, args = {}, toolDef = null) {
  const name = String(toolName || '').trim();
  if (!name) return null;
  if (
    toolDef
    && (typeof toolDef.classify === 'function'
      || toolDef.effects !== undefined
      || toolDef.effect !== undefined
      || toolDef.sideEffect !== undefined)
  ) {
    return null;
  }
  if (Object.prototype.hasOwnProperty.call(KNOWN_AGENT_SOUL_EFFECT_MAP, name)) {
    return KNOWN_AGENT_SOUL_EFFECT_MAP[name];
  }
  const safeArgs = args && typeof args === 'object' ? args : {};

  if (name.startsWith('soul_')) {
    if (name === 'soul_ledger') {
      return String(safeArgs.action || '').toLowerCase() === 'write' ? WRITE_CLASS : READ_CLASS;
    }
    if (name === 'soul_echo_graph' && safeArgs.track === true) return WRITE_CLASS;
    if (name === 'soul_echo_pulse' && String(safeArgs.action || 'state').toLowerCase() !== 'state') return WRITE_CLASS;
    if (name === 'soul_federation_send' || name === 'soul_federation_reply' || name === 'soul_federation_inbox') {
      return NETWORK_CLASS;
    }
    if (SOUL_READ_ONLY_TOOLS.has(name)) return READ_CLASS;
    return WRITE_CLASS;
  }
  if (name.startsWith('harness_')) {
    return name === 'harness_list_subtasks' ? READ_CLASS : EXEC_CLASS;
  }
  if (name.startsWith('job_')) {
    return (name === 'job_output' || name === 'job_list') ? READ_CLASS : EXEC_CLASS;
  }
  if (name.startsWith('ptc_')) {
    return EXEC_CLASS;
  }
  if (name.startsWith('swarm_') || name.startsWith('committee_') || name.startsWith('dag_')) {
    return /_(?:status|read|report)$/i.test(name) ? READ_CLASS : WRITE_CLASS;
  }
  if (name.startsWith('dejavu_')) {
    return READ_CLASS;
  }
  if (name.startsWith('qq_')) {
    return NETWORK_CLASS;
  }
  if (name.startsWith('dsh_') || name.startsWith('dualcore_')) {
    return /_(?:status|sessions|inspect)$/i.test(name) ? READ_CLASS : EXEC_CLASS;
  }
  if (MCP_NAMESPACED_RE.test(name)) {
    return NETWORK_CLASS;
  }
  if (PLUGIN_NAMESPACED_RE.test(name)) {
    return EXEC_CLASS;
  }
  return null;
}

/**
 * Attach inferred built-in effect metadata onto a shallow copy of toolDef only for
 * recognized AgentSoul tools; unrecognized tools stay unclassified (fail-closed).
 */
export function resolveEffectiveToolDef(toolName, args = {}, toolDef = null) {
  const inferred = resolveKnownToolEffect(toolName, args, toolDef);
  if (!inferred) return toolDef;
  return {
    ...(toolDef && typeof toolDef === 'object' ? toolDef : { name: toolName }),
    effects: inferred.effects,
    concurrentSafe: inferred.concurrentSafe,
    replaySafe: inferred.replaySafe,
  };
}

export const TOOL_ACTIVATE_GROUP_NAME = 'tool_activate_group';

export const CORE_TOOL_NAMES = Object.freeze(new Set([
  // File read / write / edit / search
  'read_file',
  'read_file_range',
  'write_file',
  'edit_file',
  'patch_file',
  'apply_patch',
  'multi_edit',
  'list_dir',
  'glob',
  'glob_files',
  'grep',
  'grep_files',
  'workspace_status',
  // Shell & background jobs
  'run_shell',
  'job_start',
  'job_output',
  'job_kill',
  'job_list',
  // Todo / ask / delegate / tool log
  'todo_read',
  'todo_write',
  'ask_user',
  'delegate',
  'tool_log_read',
  // Core ECHO read-only
  'soul_echo_search',
  'soul_echo_graph',
  'soul_echo_open',
  'soul_echo_stats',
  // On-demand PTC
  'soul_ptc_catalog',
  'soul_ptc_exec',
  // Tiered activator itself
  TOOL_ACTIVATE_GROUP_NAME,
]));

export const EXTENSION_TOOL_GROUPS = Object.freeze([
  'swarm',
  'committee',
  'cua',
  'dejavu',
  'qq',
  'federation',
  'vm',
  'always_on',
  'team',
  'heavy_dev',
  'harness',
  'acp',
  'voice',
  'dsh',
  'dualcore',
  'soul_extra',
  'mcp',
  'extra',
]);

export function normalizeToolLoadMode(raw) {
  return String(raw || '').trim().toLowerCase() === 'tiered' ? 'tiered' : 'full';
}

export function resolveToolGroup(toolName, toolDef = null) {
  if (toolDef && typeof toolDef.group === 'string' && toolDef.group.trim()) {
    return toolDef.group.trim().toLowerCase();
  }
  const name = String(toolName || '').trim();
  if (!name) return 'extra';
  if (CORE_TOOL_NAMES.has(name) || name.startsWith('job_') || name.startsWith('todo_')) {
    return 'core';
  }
  if (name.startsWith('swarm_')) return 'swarm';
  if (name.startsWith('committee_') || name.startsWith('dag_')) return 'committee';
  if (name.startsWith('soul_cua_') || name.startsWith('cua_')) return 'cua';
  if (name.startsWith('dejavu_')) return 'dejavu';
  if (name.startsWith('qq_')) return 'qq';
  if (name.startsWith('soul_federation_') || name.startsWith('federation_')) return 'federation';
  if (name.startsWith('soul_vm_') || name.startsWith('vm_')) return 'vm';
  if (name.startsWith('always_on_')) return 'always_on';
  if (name.startsWith('team_')) return 'team';
  if (
    name === 'harness_run_test_gate'
    || name === 'harness_git_checkpoint'
    || name === 'harness_core_readiness'
    || name.startsWith('heavy_dev_')
  ) {
    return 'heavy_dev';
  }
  if (name.startsWith('harness_')) return 'harness';
  if (name.startsWith('acp_')) return 'acp';
  if (name.startsWith('live_voice_') || name.startsWith('voice_')) return 'voice';
  if (name.startsWith('dsh_')) return 'dsh';
  if (name.startsWith('dualcore_')) return 'dualcore';
  if (name.startsWith('soul_')) return 'soul_extra';
  if (MCP_NAMESPACED_RE.test(name)) return 'mcp';
  return 'extra';
}

function getSpecName(spec) {
  if (!spec || typeof spec !== 'object') return '';
  return String(spec.name || (spec.function && spec.function.name) || '').trim();
}

function normalizeActiveGroupSet(activeGroups) {
  const out = new Set(['core']);
  if (!activeGroups) return out;
  const iter = activeGroups instanceof Set || Array.isArray(activeGroups)
    ? activeGroups
    : [activeGroups];
  for (const g of iter) {
    const clean = String(g || '').trim().toLowerCase();
    if (clean) out.add(clean);
  }
  return out;
}

export function isGroupActive(group, activeGroups) {
  const g = String(group || '').trim().toLowerCase() || 'extra';
  if (g === 'core') return true;
  const set = normalizeActiveGroupSet(activeGroups);
  return set.has('all') || set.has('*') || set.has(g);
}

export function filterSpecsForTieredMode(specs, activeGroups = null, { toolsMap = null, ensureActivator = true } = {}) {
  const list = Array.isArray(specs) ? specs : [];
  const activeSet = normalizeActiveGroupSet(activeGroups);
  const activateAll = activeSet.has('all') || activeSet.has('*');
  const out = [];
  let hasActivator = false;
  for (const spec of list) {
    const name = getSpecName(spec);
    if (!name) continue;
    if (name === TOOL_ACTIVATE_GROUP_NAME) hasActivator = true;
    const def = toolsMap && typeof toolsMap.get === 'function' ? toolsMap.get(name) : null;
    const group = resolveToolGroup(name, def || spec);
    if (activateAll || group === 'core' || activeSet.has(group)) {
      out.push(spec);
    }
  }
  if (ensureActivator && !hasActivator) {
    const def = createToolActivateGroupDef();
    out.push({
      type: 'function',
      function: {
        name: def.name,
        description: def.description,
        parameters: def.parameters,
      },
    });
  }
  return out;
}

export function listToolGroupsFromSpecsOrMap(source, { activeGroups = null } = {}) {
  const activeSet = normalizeActiveGroupSet(activeGroups);
  const buckets = new Map();
  const addEntry = (name, def = null) => {
    if (!name) return;
    const group = resolveToolGroup(name, def);
    let bucket = buckets.get(group);
    if (!bucket) {
      bucket = { group, count: 0, active: isGroupActive(group, activeSet), tools: [] };
      buckets.set(group, bucket);
    }
    bucket.count += 1;
    bucket.tools.push(name);
  };
  if (source instanceof Map) {
    for (const [name, def] of source.entries()) addEntry(name, def);
  } else if (Array.isArray(source)) {
    for (const spec of source) addEntry(getSpecName(spec), spec);
  }
  const order = new Map(['core', ...EXTENSION_TOOL_GROUPS].map((g, i) => [g, i]));
  return [...buckets.values()].sort((a, b) => {
    const oa = order.has(a.group) ? order.get(a.group) : 999;
    const ob = order.has(b.group) ? order.get(b.group) : 999;
    if (oa !== ob) return oa - ob;
    return a.group.localeCompare(b.group);
  });
}

export function createToolActivateGroupDef(registryRef = null) {
  return {
    name: TOOL_ACTIVATE_GROUP_NAME,
    group: 'core',
    effect: 'read',
    concurrentSafe: false,
    replaySafe: true,
    description: '按需激活扩展工具组，下一轮自动暴露该组 schema。传 list=true 查看可用组。',
    parameters: {
      type: 'object',
      properties: {
        group: { type: 'string', description: '工具组名（如 swarm/committee/cua/dejavu/qq/federation/vm/always_on/team/heavy_dev/soul_extra/all）' },
        groups: { type: 'array', items: { type: 'string' }, description: '一次激活多个组' },
        list: { type: 'boolean', description: '列出可用扩展工具组及数量' },
      },
    },
    digest: {
      kind: 'json',
      targetArgs: ['group', 'list'],
      foldPolicy: 'turn-end',
    },
    handler: async (args = {}, ctx = {}) => {
      const safeArgs = (args && typeof args === 'object' && !Array.isArray(args)) ? args : {};
      const hostRegistry = (ctx && ctx.turnTools && ctx.turnTools.tools instanceof Map ? ctx.turnTools : null)
        || (registryRef && registryRef.tools instanceof Map ? registryRef : null)
        || null;
      const listGroupsFn = (ctx && typeof ctx.listToolGroups === 'function')
        ? ctx.listToolGroups
        : () => (hostRegistry && typeof hostRegistry.listToolGroups === 'function'
          ? hostRegistry.listToolGroups()
          : listToolGroupsFromSpecsOrMap(hostRegistry ? hostRegistry.tools : []));
      const allGroups = listGroupsFn();
      const requested = [];
      if (typeof safeArgs.group === 'string' && safeArgs.group.trim()) {
        for (const part of safeArgs.group.split(/[,\s]+/)) {
          const g = part.trim().toLowerCase();
          if (g) requested.push(g);
        }
      }
      if (Array.isArray(safeArgs.groups)) {
        for (const item of safeArgs.groups) {
          const g = String(item || '').trim().toLowerCase();
          if (g) requested.push(g);
        }
      }
      const uniqueReq = [...new Set(requested)];
      if (safeArgs.list === true || uniqueReq.length === 0) {
        return {
          ok: true,
          mode: 'tiered',
          groups: allGroups.map((g) => ({ group: g.group, count: g.count, active: Boolean(g.active) })),
        };
      }
      const knownGroupNames = new Set(allGroups.map((g) => g.group));
      const activated = [];
      const unknownGroups = [];
      const newlyVisibleTools = [];
      const activateFn = (ctx && typeof ctx.activateToolGroup === 'function')
        ? ctx.activateToolGroup
        : (g) => {
          if (hostRegistry && typeof hostRegistry.activateGroup === 'function') {
            return hostRegistry.activateGroup(g);
          }
          return false;
        };
      for (const g of uniqueReq) {
        if (g === 'all' || g === '*' || g === 'core' || knownGroupNames.has(g)) {
          activateFn(g);
          activated.push(g);
          for (const info of allGroups) {
            if (g === 'all' || g === '*' || info.group === g) {
              for (const tn of (info.tools || [])) newlyVisibleTools.push(tn);
            }
          }
        } else {
          unknownGroups.push(g);
        }
      }
      if (activated.length === 0) {
        return {
          ok: false,
          error: '未知工具组: ' + unknownGroups.join(', '),
          unknownGroups,
          availableGroups: [...knownGroupNames],
        };
      }
      const updatedGroups = listGroupsFn();
      const activeGroups = updatedGroups.filter((g) => g.active).map((g) => g.group);
      return {
        ok: true,
        activated,
        activeGroups,
        newlyVisibleTools: [...new Set(newlyVisibleTools)].sort(),
        nextStepVisible: true,
        ...(unknownGroups.length ? { unknownGroups } : {}),
      };
    },
  };
}

export function registerToolActivateGroup(registry) {
  if (!registry || typeof registry.register !== 'function' || !(registry.tools instanceof Map)) {
    return null;
  }
  if (registry.tools.has(TOOL_ACTIVATE_GROUP_NAME)) return null;
  return registry.register(createToolActivateGroupDef(registry));
}

export class ToolRegistry {
  constructor(options = {}) {
    this.tools = new Map();      // name -> def
    this.guards = [];            // 单调守卫
    this.log = [];
    this.maxLogEntries = DEFAULT_REGISTRY_LOG_CAP;
    this.lateSettlements = [];
    // ★ 分层按需工具路由（默认 'full' 确保 100% 向后兼容；'tiered' 默认只暴露精简核心工具 + tool_activate_group）
    this.toolLoadMode = normalizeToolLoadMode(options && options.toolLoadMode);
    this.activatedGroups = normalizeActiveGroupSet(options && options.activatedGroups);
    // ★ Wave 6 P1-2：默认启用 fail-closed ToolPolicy（未知副作用工具默认 require_approval / deny，handler 绝不静默执行）
    this.defaultPolicy = options && options.policy ? normalizePolicy(options.policy) : DEFAULT_POLICY;
    this.customEffectMap = (options && options.customEffectMap) || null;
    this.approveTool = (options && typeof options.approveTool === 'function') ? options.approveTool : null;
    // ★ 工具执行的默认时限。
    //   之前这里没有边 —— handler 不返回，整条回合永远不返回，MAX_STEPS 救不了。
    //   300 秒 = 够跑完一个慢工具，又不至于让人干等半小时。
    this.defaultTimeoutMs = 300000;
    // ★ 内置单调哨兵守卫（不可卸载）：拦截模型误把 [FOLDED_ARG:...] 占位符当真实参数写入（Design §5.2）
    this._sentinelGuard = createFoldedArgSentinelGuard();
  }

  /**
   * 对工具调用进行默认 fail-closed 策略评估（支持显式 policy / approved / approvedTools / approveTool 回调）。
   */
  async evaluatePolicy(name, args = {}, ctx = {}) {
    const def = this.tools.get(name) || null;
    const effectiveDef = resolveEffectiveToolDef(name, args, def);
    const activePolicy = (ctx && (ctx.toolPolicy || ctx.policy)) || this.defaultPolicy || DEFAULT_POLICY;
    const baseOpts = {
      toolDef: effectiveDef,
      customMap: this.customEffectMap,
      approved: Boolean(ctx && ctx.approved === true),
      approvedTools: ctx && ctx.approvedTools,
    };
    let verdict = evaluateToolPolicy(name, args, activePolicy, baseOpts);
    if (!verdict.allowed && verdict.decision === 'require_approval') {
      const approver = (ctx && typeof ctx.approveTool === 'function')
        ? ctx.approveTool
        : this.approveTool;
      if (typeof approver === 'function') {
        try {
          const decision = await approver({ name, args, verdict, ctx });
          const granted = decision === true || Boolean(decision && decision.approved === true);
          if (granted) {
            verdict = evaluateToolPolicy(name, args, activePolicy, { ...baseOpts, approved: true });
          }
        } catch { /* approval callback error stays fail-closed */ }
      }
    }
    return verdict;
  }

  classifyTool(name, args = {}) {
    const def = this.tools.get(name) || null;
    const effectiveDef = resolveEffectiveToolDef(name, args, def);
    return classifyTool(name, args, { toolDef: effectiveDef, customMap: this.customEffectMap });
  }

  _pushLog(entry) {
    this.log.push(entry);
    const cap = Number.isFinite(this.maxLogEntries) && this.maxLogEntries > 0
      ? Math.floor(this.maxLogEntries)
      : DEFAULT_REGISTRY_LOG_CAP;
    if (this.log.length > cap) {
      this.log.splice(0, this.log.length - cap);
    }
  }

  _recordLateSettlement(entry) {
    this.lateSettlements.push(entry);
    if (this.lateSettlements.length > MAX_LATE_SETTLEMENTS) {
      this.lateSettlements.splice(0, this.lateSettlements.length - MAX_LATE_SETTLEMENTS);
    }
  }

  /**
   * 注册一个工具
   * def = { name, description, parameters (JSON Schema), handler, digest, scope? }
   */
  register(def) {
    if (!def || !def.name || typeof def.handler !== 'function') {
      throw new Error('工具定义必须含 name 与 handler');
    }
    if (this.tools.has(def.name)) throw new Error('工具重名: ' + def.name);
    const rawDigest = def.digest === undefined ? DEFAULT_DIGEST : def.digest;
    const normalizedDigest = validateDigestSpec(def.name, rawDigest);
    const effectDeclared = def.effectDeclared === true || def.effect !== undefined || def.effects !== undefined
      || def.sideEffect !== undefined || typeof def.classify === 'function';
    const legacyPluginReadDefault = !effectDeclared && (
      def.fromPlugin === true
      || def.source === 'plugin'
      || String(def.name).startsWith('plugin_')
    );
    this.tools.set(def.name, {
      scope: 'global',
      parameters: { type: 'object', properties: {} },
      ...def,
      ...(legacyPluginReadDefault ? { effect: 'read', effects: ['read'], mutating: false, external: false, effectDeclared: false } : {}),
      digest: normalizedDigest,
    });
    return () => this.tools.delete(def.name);
  }

  /**
   * 注册一个单调守卫。
   * ★ 返回 disposer，用于有序清理。
   */
  guard(fn) {
    if (typeof fn !== 'function') throw new Error('guard 必须是函数');
    this.guards.push(fn);
    return () => {
      const i = this.guards.indexOf(fn);
      if (i >= 0) this.guards.splice(i, 1);
    };
  }

  /** 查看当前注册表中的工具分组摘要 */
  listToolGroups({ scope = 'global', activeGroups = null } = {}) {
    const filtered = new Map();
    for (const [name, t] of this.tools.entries()) {
      if (t.scope !== 'global' && t.scope !== scope) continue;
      filtered.set(name, t);
    }
    return listToolGroupsFromSpecsOrMap(filtered, { activeGroups: activeGroups || this.activatedGroups });
  }

  /** 在当前注册表激活一个扩展工具组（独立使用 ToolRegistry 时生效；AgentLoop 使用会话隔离 Set） */
  activateGroup(group) {
    const g = String(group || '').trim().toLowerCase();
    if (!g) return false;
    this.activatedGroups.add(g);
    return true;
  }

  getActivatedGroups() {
    return [...this.activatedGroups];
  }

  /** 给模型看的工具清单（OpenAI 兼容格式；tiered 模式下仅暴露核心工具 + 已激活组 + tool_activate_group） */
  specs(scope = 'global', opts = null) {
    const out = [];
    for (const t of this.tools.values()) {
      if (t.scope !== 'global' && t.scope !== scope) continue;
      out.push({
        type: 'function',
        function: { name: t.name, description: t.description || '', parameters: t.parameters },
      });
    }
    const mode = opts && opts.mode !== undefined
      ? normalizeToolLoadMode(opts.mode)
      : this.toolLoadMode;
    if (mode === 'tiered') {
      const groups = (opts && opts.activeGroups) ? opts.activeGroups : this.activatedGroups;
      return filterSpecsForTieredMode(out, groups, { toolsMap: this.tools, ensureActivator: true });
    }
    return out;
  }

  /**
   * 执行一个工具。
   * ★ 顺序：先跑全部守卫（任一拒绝即停）→ 再跑 handler。
   */
  async execute(name, args, ctx = {}) {
    const def = this.tools.get(name);
    if (!def) return { ok: false, error: '没有这个工具: ' + name };

    const exec = { name, args, at: Date.now(), sessionId: ctx.sessionId || null };

    // 内置单调哨兵守卫 + 外部注册单调守卫：只否决，不放行
    try {
      const sentinelReason = this._sentinelGuard(exec);
      if (typeof sentinelReason === 'string' && sentinelReason) {
        return { ok: false, denied: true, reason: sentinelReason };
      }
    } catch (e) {
      return { ok: false, denied: true, reason: '[守卫异常] ' + (e && e.message) };
    }
    for (const g of this.guards) {
      let reason;
      try { reason = g(exec); }
      catch (e) { return { ok: false, denied: true, reason: '[守卫异常] ' + (e && e.message) }; }
      if (typeof reason === 'string' && reason) {
        return { ok: false, denied: true, reason };
      }
    }

    // ★ Wave 6 P1-2：默认 fail-closed 策略门禁（未声明 effect 且非内置/受控子系统的未知工具一律拒绝/需审批）
    const policyEval = await this.evaluatePolicy(name, args ?? {}, ctx);
    if (!policyEval.allowed) {
      const requiresApproval = policyEval.decision === 'require_approval';
      const code = requiresApproval ? 'TOOL_APPROVAL_REQUIRED' : 'TOOL_POLICY_DENIED';
      this._pushLog({
        name,
        at: exec.at,
        ok: false,
        denied: true,
        requiresApproval,
        error: policyEval.reason,
        errorCode: code,
        policyCode: policyEval.code,
        timeout: false,
        durationMs: 0,
      });
      return {
        ok: false,
        denied: true,
        requiresApproval,
        code,
        errorCode: code,
        policyCode: policyEval.code,
        effect: policyEval.effect,
        reason: policyEval.reason,
        error: policyEval.reason,
      };
    }

    const tms = ctx && ctx.timeoutMs !== undefined
      ? ctx.timeoutMs
      : (def.timeoutMs === undefined ? this.defaultTimeoutMs : def.timeoutMs);
    const t0 = performance.now();

    // ★ Audit Fix #2：为每次工具执行创建独立 AbortController（同时联动外部 ctx.signal 与 timeoutMs），
    //   并用 settled 栅栏严格隔离超时/取消后迟到的 handler 返回值，防止污染日志或调用方状态。
    const controller = new AbortController();
    const externalSignal = (ctx && ctx.signal) || null;
    let settled = false;
    let timer = null;

    const makeTimeoutError = (ms) => {
      const err = new Error('工具 ' + name + ' 超时（' + ms + 'ms）—— 已触发取消信号并放弃等待');
      err.code = 'TIMEOUT';
      err.timeoutMs = ms;
      return err;
    };

    const onExternalAbort = () => {
      const reason = externalSignal && externalSignal.reason !== undefined
        ? externalSignal.reason
        : 'aborted';
      if (!controller.signal.aborted) {
        try { controller.abort(reason); } catch { /* ignore */ }
      }
    };

    if (externalSignal) {
      if (externalSignal.aborted) {
        onExternalAbort();
      } else {
        externalSignal.addEventListener('abort', onExternalAbort, { once: true });
      }
    }

    const cleanupSignals = () => {
      if (timer) {
        clearTimeout(timer);
        timer = null;
      }
      if (externalSignal) {
        try { externalSignal.removeEventListener('abort', onExternalAbort); } catch { /* ignore */ }
      }
    };

    const execCtx = {
      ...(ctx && typeof ctx === 'object' ? ctx : {}),
      signal: controller.signal,
    };

    const outcome = await new Promise((resolve) => {
      let onExtAbortSettle = null;
      const settleOnce = (result) => {
        if (settled) {
          this._recordLateSettlement({
            name,
            at: Date.now(),
            kind: result.kind,
            sessionId: exec.sessionId,
          });
          return;
        }
        settled = true;
        cleanupSignals();
        if (externalSignal && onExtAbortSettle) {
          try { externalSignal.removeEventListener('abort', onExtAbortSettle); } catch { /* ignore */ }
        }
        resolve(result);
      };

      if (controller.signal.aborted) {
        const reason = String((controller.signal.reason && controller.signal.reason.message) || controller.signal.reason || 'aborted');
        settleOnce({ kind: 'aborted', reason });
        return;
      }

      if (externalSignal) {
        onExtAbortSettle = () => {
          const reason = String((controller.signal.reason && controller.signal.reason.message) || controller.signal.reason || 'aborted');
          settleOnce({ kind: 'aborted', reason });
        };
        externalSignal.addEventListener('abort', onExtAbortSettle, { once: true });
      }

      if (Number.isFinite(Number(tms)) && Number(tms) > 0) {
        const timeoutMs = Number(tms);
        timer = setTimeout(() => {
          const timeoutErr = makeTimeoutError(timeoutMs);
          if (!controller.signal.aborted) {
            try { controller.abort(timeoutErr); } catch { /* ignore */ }
          }
          settleOnce({ kind: 'timeout', err: timeoutErr });
        }, timeoutMs);
      }

      Promise.resolve()
        .then(() => {
          // An asynchronous policy check can outlive an evidence reference.
          // Keep this local predicate out of plugin handler arguments.
          const check = execCtx.isContextCurrent;
          if (typeof check === 'function') {
            delete execCtx.isContextCurrent;
            if (!check()) return { ok: false, denied: true, errorCode: 'CONTEXT_CHANGED', error: 'context changed' };
          }
          return def.handler(args ?? {}, execCtx);
        })
        .then(
          (value) => settleOnce({ kind: 'resolved', value }),
          (err) => settleOnce({ kind: 'rejected', err })
        );
    });

    const durationMs = Math.max(0, Math.round((performance.now() - t0) * 100) / 100);

    if (outcome.kind === 'resolved') {
      const rawResult = outcome.value;
      // ★ Audit Fix #1：统一归一化内层失败表示（{ok:false} / {success:false} / {isError:true} / 非零 exitCode / JSON 编码失败），
      //   确保外层 ok 如实反映业务成败，同时完整保留 content 与 rawResult 字段以兼容全部现有调用方。
      const norm = normalizeToolOutcome(rawResult);
      const content = norm.content;
      const origBytes = norm.origBytes;
      const origLines = countLines(content);
      const lifecycle = resolveLifecycleMeta(def, args ?? {}, rawResult, execCtx);
      const supersedeKey = resolveSupersedeKey(def, args ?? {}, rawResult);

      if (norm.ok) {
        const digestInfo = extractToolDigest(def, args ?? {}, rawResult, content, { ok: true, durationMs });
        this._pushLog({ name, at: exec.at, ok: true, durationMs });
        return {
          ok: true,
          content,
          rawResult,
          durationMs,
          origBytes,
          origLines,
          contentHash: norm.contentHash,
          ...(norm.exitCode !== null ? { exitCode: norm.exitCode } : {}),
          digestSpec: def.digest,
          digestInfo,
          lifecycle,
          supersedeKey,
          timeout: false,
          aborted: false,
        };
      }

      const errMsg = String(norm.error || 'tool returned failure status');
      const digestInfo = extractToolDigest(def, args ?? {}, rawResult, content, {
        ok: false,
        error: errMsg,
        durationMs,
        timeout: false,
      });
      this._pushLog({
        name,
        at: exec.at,
        ok: false,
        error: errMsg,
        errorCode: norm.errorCode,
        timeout: false,
        durationMs,
      });
      return {
        ok: false,
        error: errMsg,
        errorCode: norm.errorCode,
        ...(norm.exitCode !== null ? { exitCode: norm.exitCode } : {}),
        content,
        rawResult,
        durationMs,
        origBytes,
        origLines,
        contentHash: norm.contentHash,
        digestSpec: def.digest,
        digestInfo,
        lifecycle,
        supersedeKey,
        timeout: false,
        aborted: false,
      };
    }

    const timedOut = outcome.kind === 'timeout' || Boolean(outcome.err && outcome.err.code === 'TIMEOUT');
    const aborted = outcome.kind === 'aborted' || (!timedOut && Boolean(outcome.err && outcome.err.code === 'ABORTED'));
    const errMsg = outcome.kind === 'aborted'
      ? String(outcome.reason || 'aborted')
      : String((outcome.err && outcome.err.message) || outcome.err || 'unknown error');
    const errCode = timedOut
      ? 'TIMEOUT'
      : (aborted ? 'ABORTED' : String((outcome.err && outcome.err.code) || 'TOOL_EXCEPTION'));
    const digestInfo = extractToolDigest(def, args ?? {}, null, errMsg, {
      ok: false,
      error: errMsg,
      durationMs,
      timeout: timedOut,
    });
    const supersedeKey = resolveSupersedeKey(def, args ?? {}, null);
    this._pushLog({
      name,
      at: exec.at,
      ok: false,
      error: errMsg,
      errorCode: errCode,
      timeout: timedOut,
      aborted,
      durationMs,
    });
    return {
      ok: false,
      error: errMsg,
      errorCode: errCode,
      durationMs,
      origBytes: Buffer.byteLength(errMsg, 'utf8'),
      origLines: countLines(errMsg),
      digestSpec: def.digest,
      digestInfo,
      lifecycle: null,
      supersedeKey,
      timeout: timedOut,
      aborted,
    };
  }
}
