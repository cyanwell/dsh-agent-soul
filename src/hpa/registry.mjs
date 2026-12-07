/**
 * HPA 注册表 —— 唯一真相源（Single Source of Truth）
 *
 * 职责（且只做这些）：
 *   · 记住有哪些插件（按 id）
 *   · 记住每个插件状态（registered / activating / active / degraded / failed / skipped）
 *   · 提供按能力反查（给依赖解析用）
 *   · 提供按服务名反查
 *   · 记录每个插件注册的工具/路由数量（给配额与声明校验用）
 *
 * ★ 不做的事（服务高内聚）：
 *   · 不调用插件的 activate（那是 host 的事）
 *   · 不处理 HTTP 请求（那是 gateway 的事）
 *   · 不做格式转换（那是 adapter 的事）
 *   · 不做校验（那是 contract 的事）
 *
 * 来源：[F] 状态机与能力索引概念；[L] 数据结构与 API 形状
 */

import {
  ERROR_CODES,
  makeError,
  verifyDeclarations,
} from './contract.mjs';

/** 插件状态机（HPA §5） */
export const STATE = Object.freeze({
  REGISTERED: 'registered',   // 已登记，未激活
  ACTIVATING: 'activating',   // 激活中
  ACTIVE: 'active',           // 正常运行
  DEGRADED: 'degraded',       // 运行但声明失真 / 可选依赖缺失
  FAILED: 'failed',           // 激活失败 / 熔断
  SKIPPED: 'skipped',         // required 依赖不满足，不加载
});

/** 合法状态迁移（防止乱跳） */
const TRANSITIONS = Object.freeze({
  registered: ['activating', 'skipped', 'failed'],
  activating: ['active', 'degraded', 'failed'],
  active: ['degraded', 'failed', 'registered'],
  degraded: ['active', 'failed', 'registered'],
  failed: ['activating', 'registered'],
  skipped: ['registered', 'activating'],
});

export class Registry {
  constructor() {
    this._plugins = new Map();      // id → 插件记录
    this._byCapability = new Map(); // 能力 → Set<id>
    this._services = new Map();     // 服务名 → 提供者 id
    this._seq = 0;                  // 单调递增注册序号
  }

  // ───────────────────────────────────────────
  // 注册
  // ───────────────────────────────────────────

  /**
   * 登记一个已归一化的插件描述符。只登记，不激活。
   * @returns {{ok:true, record:object} | {ok:false, code:string, message:string}}
   */
  register(descriptor) {
    const d = descriptor;
    if (!d || !d.id) {
      return makeError(ERROR_CODES.PLUGIN_ID_INVALID, '描述符缺少 id');
    }
    if (this._plugins.has(d.id)) {
      return makeError(ERROR_CODES.PLUGIN_ID_DUPLICATE, `插件 id 重复：${d.id}`, d.id);
    }

    const record = {
      id: d.id,
      name: d.name,
      version: d.version,
      description: d.description,
      category: d.category,
      ns: d.ns,
      seq: ++this._seq,

      capabilities: [...(d.capabilities || [])],
      requires: [...(d.requires || [])],
      optional: [...(d.optional || [])],
      isolation: d.isolation,
      spc: d.spc,

      state: STATE.REGISTERED,
      stateChangedAt: 0,
      error: null,
      warnings: [],

      registered: { tools: [], routes: [], services: [], timers: 0 },

      activate: d.activate,
      deactivate: d.deactivate || null,
      meta: d.meta || {},
    };

    this._plugins.set(d.id, record);

    for (const cap of record.capabilities) {
      if (!this._byCapability.has(cap)) this._byCapability.set(cap, new Set());
      this._byCapability.get(cap).add(d.id);
    }

    return { ok: true, record };
  }

  /** 注销（卸载） */
  unregister(id) {
    const rec = this._plugins.get(id);
    if (!rec) return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);

    for (const cap of rec.capabilities) {
      const set = this._byCapability.get(cap);
      if (set) {
        set.delete(id);
        if (set.size === 0) this._byCapability.delete(cap);
      }
    }
    for (const svc of rec.registered.services) {
      if (this._services.get(svc) === id) this._services.delete(svc);
    }
    this._plugins.delete(id);
    return { ok: true };
  }

  // ───────────────────────────────────────────
  // 状态迁移
  // ───────────────────────────────────────────

  transition(id, to, opts = {}) {
    const rec = this._plugins.get(id);
    if (!rec) return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);

    const allowed = TRANSITIONS[rec.state] || [];
    if (!allowed.includes(to)) {
      return makeError(ERROR_CODES.INVALID_TRANSITION, `插件 ${id} 不能从 ${rec.state} 迁移到 ${to}`, id);
    }

    rec.state = to;
    rec.stateChangedAt = opts.at || 0;
    if (opts.error !== undefined) rec.error = opts.error;
    return { ok: true };
  }

  markActivating(id, at = 0) {
    return this.transition(id, STATE.ACTIVATING, { at });
  }
  markActive(id, at = 0) {
    return this.transition(id, STATE.ACTIVE, { at });
  }
  markDegraded(id, at = 0) {
    return this.transition(id, STATE.DEGRADED, { at });
  }
  markFailed(id, error, at = 0) {
    const rec = this._plugins.get(id);
    if (!rec) return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);
    // 任何状态都允许直接置 failed（故障优先）
    rec.state = STATE.FAILED;
    rec.stateChangedAt = at;
    rec.error = error || null;
    return { ok: true };
  }
  markSkipped(id, at = 0) {
    const rec = this._plugins.get(id);
    if (!rec) return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);
    rec.state = STATE.SKIPPED;
    rec.stateChangedAt = at;
    return { ok: true };
  }

  // ───────────────────────────────────────────
  // 资源登记（由 host 在 activate 期间调用）
  // ───────────────────────────────────────────

  addTool(id, toolName, quota) {
    const rec = this._plugins.get(id);
    if (!rec) return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);
    if (quota && rec.registered.tools.length >= quota.maxTools) {
      return makeError(ERROR_CODES.QUOTA_EXCEEDED, `工具数超过上限 ${quota.maxTools}（插件 ${id}）`, id);
    }
    rec.registered.tools.push(String(toolName));
    return { ok: true };
  }

  addRoute(id, routeKey, quota) {
    const rec = this._plugins.get(id);
    if (!rec) return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);
    if (quota && rec.registered.routes.length >= quota.maxRoutes) {
      return makeError(ERROR_CODES.QUOTA_EXCEEDED, `路由数超过上限 ${quota.maxRoutes}（插件 ${id}）`, id);
    }
    rec.registered.routes.push(String(routeKey));
    return { ok: true };
  }

  addService(id, serviceName) {
    const rec = this._plugins.get(id);
    if (!rec) return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);
    if (this._services.has(serviceName)) {
      return makeError(
        ERROR_CODES.SERVICE_DUPLICATE,
        `服务名已被占用：${serviceName}（提供者 ${this._services.get(serviceName)}）`,
        id
      );
    }
    this._services.set(serviceName, id);
    rec.registered.services.push(String(serviceName));
    return { ok: true };
  }

  /**
   * 释放某插件注册的一切资源（deactivate 时调用）。
   * 服务名会从全局表里摘掉，可被别的插件重新占用。
   * @returns {{ok:true, tools:number, routes:number, services:number, timers:number}}
   */
  releaseResources(id) {
    const rec = this._plugins.get(id);
    if (!rec) return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);

    const freed = {
      tools: rec.registered.tools.length,
      routes: rec.registered.routes.length,
      services: rec.registered.services.length,
      timers: rec.registered.timers,
    };
    for (const svc of rec.registered.services) {
      if (this._services.get(svc) === id) this._services.delete(svc);
    }
    rec.registered.tools = [];
    rec.registered.routes = [];
    rec.registered.services = [];
    rec.registered.timers = 0;
    return { ok: true, ...freed };
  }

  /** 摘掉插件注册的某一个工具（旧方言的 dispose 通道） */
  removeTool(id, toolName) {
    const rec = this._plugins.get(id);
    if (!rec) return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);
    const i = rec.registered.tools.indexOf(String(toolName));
    if (i >= 0) rec.registered.tools.splice(i, 1);
    return { ok: true };
  }

  /** 摘掉插件注册的某一条路由 */
  removeRoute(id, routeKey) {
    const rec = this._plugins.get(id);
    if (!rec) return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);
    const i = rec.registered.routes.indexOf(String(routeKey));
    if (i >= 0) rec.registered.routes.splice(i, 1);
    return { ok: true };
  }

  addTimer(id) {
    const rec = this._plugins.get(id);
    if (rec) rec.registered.timers += 1;
    return { ok: true };
  }

  // ───────────────────────────────────────────
  // 查询
  // ───────────────────────────────────────────

  get(id) {
    return this._plugins.get(id) || null;
  }

  has(id) {
    return this._plugins.has(id);
  }

  all() {
    return [...this._plugins.values()].sort((a, b) => a.seq - b.seq);
  }

  byState(state) {
    return this.all().filter((r) => r.state === state);
  }

  byCapability(cap) {
    const set = this._byCapability.get(cap);
    return set ? [...set] : [];
  }

  serviceProvider(serviceName) {
    return this._services.get(serviceName) || null;
  }

  allServices() {
    return [...this._services.keys()];
  }

  stats() {
    const s = {
      total: 0, registered: 0, activating: 0, active: 0,
      degraded: 0, failed: 0, skipped: 0,
      tools: 0, routes: 0, services: 0,
    };
    for (const rec of this._plugins.values()) {
      s.total += 1;
      s[rec.state] = (s[rec.state] || 0) + 1;
      s.tools += rec.registered.tools.length;
      s.routes += rec.registered.routes.length;
      s.services += rec.registered.services.length;
    }
    return s;
  }

  /**
   * 对全部 active/degraded 插件做声明一致性校验，把不一致的标 degraded。
   * 对应不变量 ⑥。
   */
  auditDeclarations() {
    const degraded = [];
    const warnings = [];
    for (const rec of this._plugins.values()) {
      if (rec.state !== STATE.ACTIVE && rec.state !== STATE.DEGRADED) continue;
      const r = verifyDeclarations(rec.capabilities, {
        tools: rec.registered.tools.length,
        routes: rec.registered.routes.length,
        services: rec.registered.services.length,
        timers: rec.registered.timers,
      });
      if (!r.ok) {
        rec.warnings = r.warnings;
        if (rec.state === STATE.ACTIVE) {
          rec.state = STATE.DEGRADED;
          degraded.push(rec.id);
        }
        warnings.push({ pluginId: rec.id, warnings: r.warnings });
      }
    }
    return { degraded, warnings };
  }

  /** 清空（测试用） */
  clear() {
    this._plugins.clear();
    this._byCapability.clear();
    this._services.clear();
    this._seq = 0;
  }
}
