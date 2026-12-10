/**
 * ctx 构造 + 资源托管 + 资源登记（从 host.mjs 拆出来，守 §9.1 每文件 400 行）
 *
 * ★ 契约语义（HPA §9.2 / v1.2 增补）：
 *   `ctx.registerTool / registerRoute / registerService` **一律返回 Promise**，
 *   不管插件跑在 inline 还是 worker / process 档位。
 *   理由：沙箱档位必须跨边界问宿主（配额、名字冲突只有宿主知道），
 *   若 inline 返回对象、沙箱返回 Promise，同一行插件代码在两种档位下行为不同 ——
 *   这是隐性破坏性变更。统一成 async 是唯一的收敛办法。
 *
 *   宿主侧保证：activate() 返回前会 drain 掉所有在飞登记请求，
 *   所以插件即使忘了 await，也不会出现"声明校验时工具还没登记"的竞态。
 */

import { ERROR_CODES, makeError, validateConfig } from './contract.mjs';

export function createContextFactory({ registry, quota, logger, hostDescriptor, getSandbox, bus = null }) {
  const tools = new Map();       // 工具名 → { pluginId, name, handler, description, inputSchema }
  const blocks = new Map();      // UI 块类型 → { pluginId, kind, handler }
  const routes = new Map();      // 路由 key → { pluginId, handler }
  const scopes = new Map();      // pluginId → 清理函数数组
  const pendingRegs = new Map(); // pluginId → Set<Promise>
  const serviceImpls = new Map();// 服务名 → { pluginId, impl }（旧方言里 serve 的实现对象不能丢）

  // ───────────────────────────────────────────
  // 在飞登记跟踪
  // ───────────────────────────────────────────

  function track(id, promise) {
    let set = pendingRegs.get(id);
    if (!set) {
      set = new Set();
      pendingRegs.set(id, set);
    }
    set.add(promise);
    // 无论成功失败都要从集合里摘掉，避免长期堆着
    Promise.resolve(promise).then(
      () => set.delete(promise),
      () => set.delete(promise)
    );
    return promise;
  }

  /** activate 之后调用：等在飞登记全部落定 */
  async function drain(id) {
    const set = pendingRegs.get(id);
    if (!set || set.size === 0) return;
    await Promise.allSettled([...set]);
    pendingRegs.delete(id);
  }

  // ───────────────────────────────────────────
  // 资源登记（全部 async）
  // ───────────────────────────────────────────

  async function registerTool(id, def) {
    const name = String((def && def.name) || '').trim();
    const handler = def && def.handler;
    if (!name) return makeError(ERROR_CODES.PLUGIN_ACTIVATE_FAILED, 'registerTool 缺少 name', id);
    if (typeof handler !== 'function') {
      return makeError(ERROR_CODES.PLUGIN_ACTIVATE_FAILED, `工具 ${name} 缺少 handler`, id);
    }
    if (tools.has(name)) {
      return makeError(ERROR_CODES.SERVICE_DUPLICATE, `工具名已被占用：${name}`, id);
    }
    const q = registry.addTool(id, name, quota);
    if (!q.ok) return q;

    tools.set(name, {
      pluginId: id,
      name,
      handler,
      description: String((def && def.description) || ''),
      inputSchema: def && def.inputSchema && typeof def.inputSchema === 'object'
        ? def.inputSchema
        : { type: 'object', properties: {} },
    });
    return { ok: true };
  }

  async function registerRoute(id, def) {
    const key = String((def && def.path) || (def && def.key) || '').trim();
    const handler = def && def.handler;
    if (!key) return makeError(ERROR_CODES.PLUGIN_ACTIVATE_FAILED, 'registerRoute 缺少 path', id);
    if (routes.has(key)) {
      return makeError(ERROR_CODES.SERVICE_DUPLICATE, `路由已被占用：${key}`, id);
    }
    const q = registry.addRoute(id, key, quota);
    if (!q.ok) return q;

    routes.set(key, { pluginId: id, handler: handler || null });
    return { ok: true };
  }

  async function registerService(id, def) {
    const name = String((def && def.name) || '').trim();
    if (!name) return makeError(ERROR_CODES.PLUGIN_ACTIVATE_FAILED, 'registerService 缺少 name', id);
    const r = registry.addService(id, name);
    if (!r.ok) return r;
    // 实现对象留在宿主内存里，供 getService 取用（旧方言 registerService(name, impl) 要用）
    serviceImpls.set(name, { pluginId: id, impl: (def && def.impl) || null });
    return { ok: true, name };
  }

  /** 取某个服务提供者给出的实现对象（没有就返回 null） */
  function getService(name) {
    const entry = serviceImpls.get(String(name));
    if (!entry) return null;
    return { pluginId: entry.pluginId, impl: entry.impl };
  }

  /** 摘掉单个工具（legacy 方言的 dispose 与热重载都要用） */
  function unregisterTool(id, name) {
    const key = String(name || '');
    const entry = tools.get(key);
    if (!entry || entry.pluginId !== id) return { ok: false, code: ERROR_CODES.TOOL_NOT_FOUND, message: `工具不存在：${key}` };
    tools.delete(key);
    registry.removeTool(id, key);
    return { ok: true };
  }

  /** 摘掉单条路由 */
  function unregisterRoute(id, path) {
    const key = String(path || '');
    const entry = routes.get(key);
    if (!entry || entry.pluginId !== id) return { ok: false, code: ERROR_CODES.ROUTE_NOT_FOUND, message: `路由不存在：${key}` };
    routes.delete(key);
    registry.removeRoute(id, key);
    return { ok: true };
  }

  /** 沙箱发来的登记请求 → 落到注册表与宿主索引上 */
  function registerFromSandbox(id, kind, def) {
    const sandbox = getSandbox ? getSandbox(id) : null;
    const closed = () => Promise.reject(new Error('沙箱已关闭'));

    if (kind === 'tool') {
      return registerTool(id, {
        name: def.name,
        description: def.description,
        inputSchema: def.inputSchema,
        handler: (args) => (sandbox ? sandbox.callTool(def.name, args) : closed()),
      });
    }
    if (kind === 'route') {
      const handler = def.hasHandler
        ? (payload) => (sandbox ? sandbox.callRoute(def.path, payload) : closed())
        : null;
      return registerRoute(id, { path: def.path, handler });
    }
    if (kind === 'service') {
      return registerService(id, { name: def.name });
    }
    return Promise.resolve(makeError(ERROR_CODES.CAPABILITY_DENIED, `沙箱请求了未知资源类型：${kind}`, id));
  }

  // ───────────────────────────────────────────
  // 资源托管（不变量 ③：activation scope）
  // ───────────────────────────────────────────

  function createResourceScope(id) {
    const disposers = [];
    scopes.set(id, disposers);

    const scope = {
      disposers,
      add(fn) {
        if (typeof fn === 'function') disposers.push(fn);
        return fn;
      },
    };

    scope.interval = (fn, ms) => {
      const gap = Number(ms);
      if (!Number.isFinite(gap) || gap < quota.maxIntervalMs) {
        throw new Error(`interval ${ms}ms 低于最小间隔 ${quota.maxIntervalMs}ms`);
      }
      registry.addTimer(id);
      const t = setInterval(fn, gap);
      if (t.unref) t.unref();
      scope.add(() => clearInterval(t));
      return t;
    };

    scope.setTimeout = (fn, ms) => {
      const t = setTimeout(fn, Number(ms));
      if (t.unref) t.unref();
      scope.add(() => clearTimeout(t));
      return t;
    };

    scope.on = (emitter, evt, fn) => {
      emitter.on(evt, fn);
      scope.add(() => {
        try { emitter.removeListener(evt, fn); } catch { /* 已移除 */ }
      });
      return fn;
    };

    scope.any = (disposeFn) => scope.add(disposeFn);

    scope.stream = (readable) => {
      scope.add(() => {
        try { if (readable && typeof readable.destroy === 'function') readable.destroy(); } catch { /* 忽略 */ }
      });
      return readable;
    };

    scope.fileWatcher = (watcher) => {
      scope.add(() => {
        try { if (watcher && typeof watcher.close === 'function') watcher.close(); } catch { /* 忽略 */ }
      });
      return watcher;
    };

    return scope;
  }

  // ───────────────────────────────────────────
  // ctx 构造（能力令牌 = 方法不存在，§8.3）
  // ───────────────────────────────────────────

  function createContext(rec, desc) {
    const id = rec.id;
    const caps = new Set(rec.capabilities);
    const cfg = validateConfig(
      desc ? desc.config : null,
      (desc && desc.meta && desc.meta.userConfig) || {}
    );

    const ctx = {
      pluginId: id,
      host: {
        id: hostDescriptor.id,
        version: hostDescriptor.version,
        capabilities: [...(hostDescriptor.capabilities || [])],
      },
      config: cfg.value,
      configErrors: cfg.errors,
      log: (...args) => logger(id, ...args),
    };

    // 没声明 → 方法根本不存在；声明了 → 一律返回 Promise
    if (caps.has('tool')) {
      ctx.registerTool = (def) => track(id, registerTool(id, def));
      ctx.unregisterTool = (name) => unregisterTool(id, name);
    }
    if (caps.has('route')) {
      ctx.registerRoute = (def) => track(id, registerRoute(id, def));
      ctx.unregisterRoute = (path) => unregisterRoute(id, path);
    }
    if (caps.has('service')) ctx.registerService = (def) => track(id, registerService(id, def));
    if (caps.has('ui_block')) {
      ctx.registerBlock = (kindOrDef, handler) => track(id, Promise.resolve().then(() => {
        const def = typeof kindOrDef === 'string' ? { kind: kindOrDef, handler } : (kindOrDef || {});
        const kind = typeof def.kind === 'string' ? def.kind.trim() : '';
        if (!kind || typeof def.handler !== 'function') {
          return makeError(ERROR_CODES.PLUGIN_ACTIVATE_FAILED, 'registerBlock 缺少 kind 或 handler', id);
        }
        blocks.set(kind, { pluginId: id, kind, handler: def.handler });
        const disposers = scopes.get(id);
        if (disposers) disposers.push(() => { if (blocks.get(kind)?.pluginId === id) blocks.delete(kind); });
        return { ok: true, kind };
      }));
    }

    // 事件：订阅属于 activation scope，deactivate 时自动摘掉（不变量 ③）
    if (caps.has('event') && bus) {
      ctx.on = (pattern, fn) => {
        const off = bus.on(pattern, fn, id);
        const disposers = scopes.get(id);
        if (disposers) disposers.push(off);
        return off;
      };
      ctx.emit = (eventName, payload) => bus.emit(eventName, payload);
    }

    ctx.resource = createResourceScope(id);
    return ctx;
  }

  // ───────────────────────────────────────────
  // 查询与清理
  // ───────────────────────────────────────────

  function dispose(id) {
    const disposers = scopes.get(id) || [];
    for (const fn of disposers.reverse()) {
      try { fn(); } catch (e) { logger(id, '清理失败：' + ((e && e.message) || e)); }
    }
    scopes.delete(id);
  }

  function dropResources(id) {
    for (const [name, entry] of [...tools]) {
      if (entry.pluginId === id) tools.delete(name);
    }
    for (const [key, entry] of [...routes]) {
      if (entry.pluginId === id) routes.delete(key);
    }
    for (const [name, entry] of [...serviceImpls]) {
      if (entry.pluginId === id) serviceImpls.delete(name);
    }
    pendingRegs.delete(id);
    registry.releaseResources(id);
  }

  function getTool(name) {
    return tools.get(String(name)) || null;
  }

  function getBlock(kind) {
    return blocks.get(String(kind)) || null;
  }

  function listBlocks() {
    return [...blocks.values()].map((b) => ({ kind: b.kind, pluginId: b.pluginId }));
  }

  function getRoute(key) {
    const entry = routes.get(String(key));
    if (!entry) return null;
    return { pluginId: entry.pluginId, handler: entry.handler };
  }

  function listTools() {
    return [...tools.values()].map((t) => {
      const rec = registry.get(t.pluginId);
      return {
        name: t.name,
        pluginId: t.pluginId,
        description: t.description,
        inputSchema: t.inputSchema,
        state: rec ? rec.state : 'missing',
      };
    });
  }

  function listRoutes() {
    return [...routes.entries()].map(([key, entry]) => ({
      key,
      pluginId: entry.pluginId,
      hasHandler: typeof entry.handler === 'function',
    }));
  }

  return {
    createContext,
    unregisterTool,
    unregisterRoute,
    registerTool,
    registerRoute,
    registerService,
    registerFromSandbox,
    getService,
    drain,
    dispose,
    dropResources,
    getTool,
    getBlock,
    listBlocks,
    getRoute,
    listTools,
    listRoutes,
  };
}
