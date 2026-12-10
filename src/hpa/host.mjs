/**
 * HPA Host —— 生命周期 + 熔断 + 沙箱编排（HPA §5 / §8.2）
 *
 * 职责：
 *   · 让插件活着：register → activate → active/degraded/failed/skipped
 *   · 熔断：连续失败 → CIRCUIT_OPEN，不让一次坏插件卡住调用方
 *   · 选隔离档位：inline 直跑 / worker / process 进沙箱
 *
 * ★ ctx 构造、资源托管、资源登记都在 context.mjs（守 §9.1 每文件 400 行）
 * ★ 不做的事：不存真相（registry）、不对外暴露（gateway）、不发现适配（loader）
 *
 * 来源：[F] activation scope / Broker 职责；[L] DTO 形状、令牌实现、熔断参数
 */

import { Registry, STATE } from './registry.mjs';
import { createContextFactory } from './context.mjs';
import { BREAKER, Breaker, withTimeout } from './breaker.mjs';
import { createEventBus } from './events.mjs';
import { activateInSandbox } from './sandbox-boot.mjs';
import {
  reloadPlugin,
  installWithStore,
  upgradeWithStore,
  uninstallWithStore,
} from './hot-reload.mjs';
import {
  ERROR_CODES,
  DEFAULT_QUOTA,
  makeError,
  normalizeDescriptor,
  validateDescriptor,
  verifyDeclarations,
  negotiate,
} from './contract.mjs';

/** activate 超时（HPA §9.3 PLUGIN_ACTIVATE_TIMEOUT） */
export const ACTIVATE_TIMEOUT_MS = 5000;

/** 宿主声明的能力与服务的默认值（HPA §5.3） */
export const DEFAULT_HOST_DESCRIPTOR = Object.freeze({
  id: 'agentsoul-desktop',
  version: '2.4.0',
  capabilities: Object.freeze([
    'tool', 'route', 'service', 'event', 'timer', 'mcp', 'storage',
    'ui.notification', 'ui.status', 'ui.settings-schema',
  ]),
  services: Object.freeze(['llm', 'memory', 'store', 'dsh-bridge']),
});

export { BREAKER };

export class Host {
  /**
   * @param {object} [options]
   * @param {Registry} [options.registry]
   * @param {object} [options.hostDescriptor] {id, version, capabilities, services}
   * @param {object} [options.quota] 覆盖 DEFAULT_QUOTA
   * @param {object} [options.breaker] 覆盖 BREAKER
   * @param {number} [options.activateTimeoutMs]
   * @param {Function} [options.sandboxFactory] (isolation, opts) => sandbox；不注入 = 一律同进程
   * @param {Function} [options.logger]
   * @param {Function} [options.now] 注入时钟（测试用）
   */
  constructor(options = {}) {
    this.registry = options.registry instanceof Registry ? options.registry : new Registry();
    this.quota = { ...DEFAULT_QUOTA, ...(options.quota || {}) };
    this.hostDescriptor = { ...DEFAULT_HOST_DESCRIPTOR, ...(options.hostDescriptor || {}) };
    this.breakerConfig = { ...BREAKER, ...(options.breaker || {}) };
    this.activateTimeoutMs = Number.isFinite(options.activateTimeoutMs)
      ? options.activateTimeoutMs
      : ACTIVATE_TIMEOUT_MS;
    this.logger = typeof options.logger === 'function' ? options.logger : () => {};
    this.now = typeof options.now === 'function' ? options.now : () => Date.now();
    this.sandboxFactory = typeof options.sandboxFactory === 'function' ? options.sandboxFactory : null;

    this._descriptors = new Map(); // id → 归一化描述符
    this._breakers = new Map();    // id → Breaker
    this._sandboxes = new Map();   // id → 沙箱对象（inline 档位没有）
    this._storeProvider = null;    // 可选插件商店提供者

    // 事件总线：插件之间、宿主与插件之间唯一的跨边界通知通道
    this.bus = options.bus || createEventBus({ logger: (m) => this.logger(null, m) });

    this.ctx = createContextFactory({
      registry: this.registry,
      quota: this.quota,
      logger: this.logger,
      hostDescriptor: this.hostDescriptor,
      getSandbox: (id) => this._sandboxes.get(id) || null,
      bus: this.bus,
    });
  }

  // ───────────────────────────────────────────
  // 注册
  // ───────────────────────────────────────────

  /**
   * 校验 + 归一化 + 登记。不激活。
   * @returns {{ok:true,id:string,state:string}|{ok:false,code:string,errors?:Array}}
   */
  register(rawDescriptor, defaults = {}) {
    const v = validateDescriptor(rawDescriptor);
    if (!v.ok) {
      return {
        ok: false,
        code: v.errors[0] ? v.errors[0].code : ERROR_CODES.PLUGIN_ID_INVALID,
        errors: v.errors,
      };
    }
    const d = normalizeDescriptor(rawDescriptor, defaults);
    const r = this.registry.register(d);
    if (!r.ok) return r;

    this._descriptors.set(d.id, d);
    this._breakers.set(d.id, new Breaker(this.breakerConfig));
    return { ok: true, id: d.id, state: r.record.state };
  }

  // ───────────────────────────────────────────
  // 激活
  // ───────────────────────────────────────────

  /** 激活一个已注册插件：依赖协商 → 选档位 → 造 ctx → activate → 声明校验 → 定状态 */
  async activate(id) {
    const rec = this.registry.get(id);
    if (!rec) return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);

    const desc = this._descriptors.get(id);
    const warnings = [];

    if (desc && desc.enabled === false) {
      this.registry.markSkipped(id, this.now());
      this.bus.emit('plugin:skipped', { pluginId: id, reason: 'disabled' });
      return { ok: true, id, state: STATE.SKIPPED, warnings: [{ code: 'PLUGIN_DISABLED', message: '插件已被禁用' }] };
    }

    // ① 依赖协商（§5.3）：required 缺失 → 不加载
    // ★ 把「已激活/已注册的插件 id」也交给 negotiate —— 插件之间可以互相依赖
const neg = negotiate(
      { requires: rec.requires, optional: rec.optional },
      { ...this.hostDescriptor, plugins: this.registry.all().map((r) => r.id) },
    );
    if (!neg.loaded) {
      this.registry.markSkipped(id, this.now());
      this.bus.emit('plugin:skipped', { pluginId: id, reason: 'missing-required', missing: neg.missingRequired });
      return makeError(
        ERROR_CODES.PLUGIN_DEP_MISSING,
        `缺少必需依赖：${neg.missingRequired.join(', ')}`,
        id,
        { missing: neg.missingRequired }
      );
    }
    if (neg.degraded) {
      warnings.push({
        code: 'CAPABILITY_OPTIONAL_MISSING',
        message: `可选能力不可用：${neg.missingOptional.join(', ')}，相关功能已禁用`,
      });
    }

    // ② 隔离档位：有沙箱工厂 + 有入口文件 → 真隔离；否则同进程并显式告知
    const entry = desc && desc.meta ? (desc.meta.entry || desc.meta.file || null) : null;
    const wantsSandbox = Boolean(rec.isolation) && rec.isolation !== 'inline';
    if (wantsSandbox && this.sandboxFactory && entry) {
      return activateInSandbox(this, rec, desc, entry, warnings);
    }
    if (wantsSandbox) {
      warnings.push({
        code: 'ISOLATION_FALLBACK',
        message: this.sandboxFactory
          ? `声明 isolation=${rec.isolation}，但没有入口文件（meta.entry / meta.file），按 inline 执行`
          : `声明 isolation=${rec.isolation}，但宿主没注入 sandboxFactory，按 inline 执行`,
      });
    }

    // ③ 同进程激活
    this.registry.markActivating(id, this.now());
    const ctx = this.ctx.createContext(rec, desc);
    try {
      const result = rec.activate ? rec.activate(ctx) : undefined;
      await withTimeout(Promise.resolve(result), this.activateTimeoutMs, `插件 ${id} activate`);
      await this.ctx.drain(id); // 等在飞登记落定，避免声明校验撞竞态
    } catch (e) {
      this.ctx.dispose(id);
      this.ctx.dropResources(id);
      const code = e && e.hpaCode === 'TIMEOUT'
        ? ERROR_CODES.PLUGIN_ACTIVATE_TIMEOUT
        : ERROR_CODES.PLUGIN_ACTIVATE_FAILED;
      this.registry.markFailed(id, { code, message: String((e && e.message) || e) }, this.now());
      this.bus.emit('plugin:failed', { pluginId: id, code, message: String((e && e.message) || e) });
      return makeError(code, `插件 ${id} 激活失败：${(e && e.message) || e}`, id);
    }

    return this._settle(id, rec, neg.degraded, warnings);
  }

  /** 激活全部：无依赖插件并行激活，有依赖插件按注册顺序激活 */
  async activateAll() {
    const pending = this.registry.all().filter((rec) => rec.state === STATE.REGISTERED);
    const independent = [];
    const dependent = [];
    for (const rec of pending) {
      const hasDeps = (rec.requires && rec.requires.length > 0) || (rec.optional && rec.optional.length > 0);
      if (hasDeps) dependent.push(rec);
      else independent.push(rec);
    }

    const results = independent.length > 0
      ? await Promise.all(independent.map((rec) => this.activate(rec.id)))
      : [];
    for (const rec of dependent) {
      results.push(await this.activate(rec.id));
    }
    const audit = this.registry.auditDeclarations();
    return { results, audit };
  }

  /** 声明一致性校验（不变量 ⑥）+ 定状态 */
  _settle(id, rec, optionalMissing, warnings) {
    const actual = {
      tools: rec.registered.tools.length,
      routes: rec.registered.routes.length,
      services: rec.registered.services.length,
      timers: rec.registered.timers,
    };
    const declared = verifyDeclarations(rec.capabilities, actual);
    if (!declared.ok) {
      rec.warnings = declared.warnings;
      for (const w of declared.warnings) warnings.push({ code: w.code, message: w.message });
    }

    const degraded = Boolean(optionalMissing) || !declared.ok;
    if (degraded) this.registry.markDegraded(id, this.now());
    else this.registry.markActive(id, this.now());

    this.bus.emit(degraded ? 'plugin:degraded' : 'plugin:activated', {
      pluginId: id,
      state: degraded ? STATE.DEGRADED : STATE.ACTIVE,
      warnings: warnings.map((w) => w.code),
    });
    this.logger(id, `已激活（${degraded ? 'degraded' : 'active'}）`);
    return {
      ok: true,
      id,
      state: degraded ? STATE.DEGRADED : STATE.ACTIVE,
      warnings,
      registered: actual,
    };
  }

  // ───────────────────────────────────────────
  // 停用
  // ───────────────────────────────────────────

  /** 停用：沙箱收尾 → 插件自己收尾 → 托管释放 → 回到 registered */
  async deactivate(id) {
    const rec = this.registry.get(id);
    if (!rec) return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);

    const errors = [];

    const sandbox = this._sandboxes.get(id);
    if (sandbox) {
      try {
        await withTimeout(
          Promise.resolve(sandbox.deactivate()),
          this.activateTimeoutMs,
          `插件 ${id} 沙箱 deactivate`
        );
      } catch (e) {
        errors.push(String((e && e.message) || e));
      }
      try { await sandbox.terminate(); } catch { /* 忽略 */ }
      this._sandboxes.delete(id);
    }

    if (typeof rec.deactivate === 'function') {
      try {
        await withTimeout(Promise.resolve(rec.deactivate()), this.activateTimeoutMs, `插件 ${id} deactivate`);
      } catch (e) {
        errors.push(String((e && e.message) || e));
      }
    }

    this.ctx.dispose(id);
    this.ctx.dropResources(id);
    this._breakers.set(id, new Breaker(this.breakerConfig));

    if (rec.state === STATE.ACTIVE || rec.state === STATE.DEGRADED) {
      this.registry.transition(id, STATE.REGISTERED, { at: this.now() });
    }
    this.bus.emit('plugin:deactivated', { pluginId: id, errors: errors.length });
    this.logger(id, '已停用');
    return { ok: errors.length === 0, id, errors };
  }

  // ───────────────────────────────────────────
  // 调用（熔断在这里）
  // ───────────────────────────────────────────

  /** 调用一个已注册工具 */
  async invokeTool(name, args = {}, opts = {}) {
    const entry = this.ctx.getTool(name);
    if (!entry) {
      return makeError(ERROR_CODES.TOOL_NOT_FOUND, `工具不存在：${name}`);
    }

    const rec = this.registry.get(entry.pluginId);
    if (!rec || (rec.state !== STATE.ACTIVE && rec.state !== STATE.DEGRADED)) {
      return makeError(
        ERROR_CODES.SERVICE_UNAVAILABLE,
        `工具 ${name} 的提供方 ${entry.pluginId} 当前不可用（${rec ? rec.state : 'missing'}）`,
        entry.pluginId
      );
    }

    const breaker = this._breakers.get(entry.pluginId);
    if (breaker && breaker.isOpen(this.now())) {
      return makeError(
        ERROR_CODES.CIRCUIT_OPEN,
        `插件 ${entry.pluginId} 已熔断，请稍后再试`,
        entry.pluginId,
        { failures: breaker.failures, openedAt: breaker.openedAt }
      );
    }

    const timeoutMs = Number.isFinite(opts.timeoutMs) ? opts.timeoutMs : this.breakerConfig.callTimeoutMs;

    try {
      const out = entry.handler(args);
      // 热路径：同步工具直接返回，不构造 Promise / 定时器（P 指标）
      if (!(out && typeof out.then === 'function')) {
        if (breaker) breaker.recordSuccess();
        return { ok: true, value: out };
      }
      const value = await withTimeout(out, timeoutMs, `工具 ${name}`);
      if (breaker) breaker.recordSuccess();
      return { ok: true, value };
    } catch (e) {
      if (breaker) breaker.recordFailure(this.now());
      return makeError(
        ERROR_CODES.TOOL_EXEC_FAILED,
        `工具 ${name} 执行失败：${(e && e.message) || e}`,
        entry.pluginId
      );
    }
  }

  // ───────────────────────────────────────────
  // 事件
  // ───────────────────────────────────────────

  /** 宿主向外发事件（插件用 ctx.emit 走同一条总线） */
  emit(eventName, payload = {}) {
    return this.bus.emit(eventName, payload);
  }

  // ───────────────────────────────────────────
  // 查询
  // ───────────────────────────────────────────

  findRoute(key) {
    return this.ctx.getRoute(key);
  }

  listTools() {
    return this.ctx.listTools();
  }

  listBlocks() {
    return this.ctx.listBlocks();
  }

  /** 渲染声明式原生 UI 原语块 */
  async renderBlock(kind, payload = {}) {
    const entry = this.ctx.getBlock(kind);
    if (!entry) return makeError(ERROR_CODES.NOT_FOUND, `UI 块类型未注册：${kind}`);
    try {
      const tree = await entry.handler(payload);
      return { ok: true, kind, pluginId: entry.pluginId, tree };
    } catch (e) {
      return makeError(ERROR_CODES.TOOL_EXEC_FAILED, `UI 块 ${kind} 渲染失败：${(e && e.message) || e}`, entry.pluginId);
    }
  }

  listRoutes() {
    return this.ctx.listRoutes();
  }

  /** 注销插件：若正在运行则先停用，再从注册表与本地映射移除 */
  async unregister(id) {
    const rec = this.registry.get(id);
    if (!rec) return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);
    if (rec.state === STATE.ACTIVE || rec.state === STATE.DEGRADED) {
      await this.deactivate(id);
    }
    const res = this.registry.unregister(id);
    if (!res.ok) return res;
    this._descriptors.delete(id);
    this._breakers.delete(id);
    this.bus.emit('plugin:unregistered', { pluginId: id });
    return { ok: true, id };
  }

  /** 热更新插件：停用旧实例 → 可选替换描述符 → 重新激活（失败自动回滚） */
  async reload(id, nextRawDescriptor, defaults = {}) {
    return reloadPlugin(this, id, nextRawDescriptor, defaults);
  }

  /** 注册外部插件商店提供者（install / upgrade / uninstall / verify?） */
  registerStoreProvider(provider) {
    this._storeProvider = provider || null;
  }

  installPlugin(spec) { return installWithStore(this, spec); }
  upgradePlugin(id, spec) { return upgradeWithStore(this, id, spec); }
  uninstallPlugin(id, opts) { return uninstallWithStore(this, id, opts); }

  /** 观测快照 */
  snapshot() {
    const at = this.now();
    const breakers = {};
    for (const [id, b] of this._breakers) breakers[id] = b.snapshot(at);
    return {
      stats: this.registry.stats(),
      events: this.bus.stats(),
      tools: this.ctx.listTools().map((t) => t.name),
      routes: this.ctx.listRoutes().map((r) => r.key),
      breakers,
    };
  }
}
