/**
 * 旧版 AgentSoul 插件适配器（HPA §6.2 —— 让存量插件能上 HPA）
 *
 * 旧 host 的 ctx 方言与 HPA 不一样，实测出来的差异：
 *
 *   | 旧方言                                | HPA                              |
 *   |---------------------------------------|----------------------------------|
 *   | ctx.registerRoute(method, path, fn)   | ctx.registerRoute({path, handler})|
 *   | ctx.registerService(name, impl)       | ctx.registerService({name, impl}) |
 *   | ctx.registerTool(def) → dispose 函数  | ctx.registerTool(def) → Promise   |
 *   | ctx.tools.register(def)               | 同 registerTool                   |
 *   | ctx.onDispose(fn)                     | ctx.resource.any(fn)              |
 *   | ctx.setInterval(fn, ms)               | ctx.resource.interval(fn, ms)     |
 *   | ctx.on(evt, fn)                       | 事件总线尚未接线                  |
 *   | ctx.registerMcpTool(def)              | 按工具登记（gateway 再包 MCP 形状）|
 *   | ctx.id / ctx.meta / ctx.services      | 由桥补齐                          |
 *
 * ⚠️ 桥是**兼容层**，不是长期形态：新插件应当直接写 HPA 的 ctx API。
 *    每次转换都会把差异记进 meta.legacyApi，便于以后清理。
 */

import { ERROR_CODES } from '../contract.mjs';

export const LEGACY_ADAPTER_ID = 'adapter-legacy';

/** 旧 id 不合法时归一成合法 id */
function slugify(raw) {
  const s = String(raw || 'legacy-plugin')
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/^-+|-+$/g, '');
  return /^[a-z0-9][a-z0-9_-]{0,63}$/.test(s) ? s : 'legacy-plugin';
}

/**
 * 造一个"看起来像旧 host"的 ctx，实际转发到 HPA ctx。
 * @param {object} ctx HPA ctx
 * @param {{listServices?: () => string[]}} [options]
 */
export function createLegacyBridge(ctx, options = {}) {
  const log = (...args) => {
    try { ctx.log(...args); } catch { /* 日志不许影响插件 */ }
  };
  const listServices = typeof options.listServices === 'function'
    ? options.listServices
    : () => [];

  const servicesView = {};
  for (const name of listServices()) servicesView[name] = true;

  const bridge = {
    id: ctx.pluginId,
    meta: { legacy: true },
    config: ctx.config,
    log,
    services: servicesView,
    resource: ctx.resource,

    // ── 工具 ──
    registerTool(def) {
      const name = String((def && def.name) || '');
      const p = ctx.registerTool(def);
      Promise.resolve(p).then((r) => {
        if (r && r.ok === false) log(`[legacy] 工具 ${name} 登记失败：${r.code}`);
      }).catch((e) => log(`[legacy] 工具 ${name} 登记异常：${(e && e.message) || e}`));

      let disposed = false;
      return function dispose() {
        if (disposed) return;
        disposed = true;
        ctx.unregisterTool(name);
      };
    },

    // 旧方言里 MCP 工具是单独一类；HPA 里它就是带 schema 的工具
    registerMcpTool(def) {
      return bridge.registerTool(def);
    },

    // ── 路由：位置参数 → 对象参数 ──
    registerRoute(method, path, handler) {
      // 兼容两参写法 registerRoute(path, handler)
      if (typeof path === 'function' && handler === undefined) {
        handler = path;
        path = method;
        method = 'GET';
      }
      const key = String(path || '');
      const p = ctx.registerRoute({ path: key, handler });
      Promise.resolve(p).then((r) => {
        if (r && r.ok === false) log(`[legacy] 路由 ${key} 登记失败：${r.code}`);
      }).catch((e) => log(`[legacy] 路由 ${key} 登记异常：${(e && e.message) || e}`));

      let disposed = false;
      return function dispose() {
        if (disposed) return;
        disposed = true;
        ctx.unregisterRoute(key);
      };
    },

    // ── 服务：name + impl → 对象参数（impl 留在宿主内存里） ──
    registerService(name, impl) {
      const key = String(name || '');
      const p = ctx.registerService({ name: key, impl: impl || null });
      Promise.resolve(p).then((r) => {
        if (r && r.ok === false) log(`[legacy] 服务 ${key} 登记失败：${r.code}`);
      }).catch((e) => log(`[legacy] 服务 ${key} 登记异常：${(e && e.message) || e}`));
      return { ok: true, name: key };
    },

    // ── 生命周期 / 定时器 ──
    onDispose(fn) {
      ctx.resource.any(fn);
      return fn;
    },
    setInterval(fn, ms) {
      return ctx.resource.interval(fn, ms);
    },
    setTimeout(fn, ms) {
      return ctx.resource.setTimeout(fn, ms);
    },
    on(evt, fn) {
      if (typeof ctx.on === 'function') return ctx.on(evt, fn);
      log(`[legacy] 插件没声明 'event' 能力，事件订阅 ${evt} 被忽略`);
      return () => {};
    },
    emit(evt, payload) {
      if (typeof ctx.emit === 'function') return ctx.emit(evt, payload);
      return { matched: 0, delivered: 0, errors: [] };
    },
  };

  // ctx.tools.register(def) 这类写法也要能用
  bridge.tools = {
    register: (def) => bridge.registerTool(def),
    add: (def) => bridge.registerTool(def),
  };

  return bridge;
}

export function createLegacyAdapter() {
  /** 只判断：有 activate() 且不是 cordis 的 apply() → 旧方言 */
  const matches = (source) => {
    if (!source || typeof source !== 'object') return false;
    if (typeof source.apply === 'function') return false; // 那是 cordis 的生意
    return typeof source.activate === 'function';
  };

  /** 只转换 */
  const toSpc = (source, env = {}) => {
    if (!matches(source)) throw new Error('legacy 适配器：源里没有 activate()');

    const rawId = String(source.id || '');
    const id = slugify(rawId);
    const srcMeta = source.meta && typeof source.meta === 'object' ? source.meta : {};

    return {
      id,
      name: String(source.name || id),
      version: String(source.version || '0.0.0'),
      description: String(source.description || '由 legacy 适配器转换的旧版插件'),
      category: String(source.category || 'legacy'),

      ns: 'standard',
      spc: '1.0',
      // 旧插件是内置可信代码，默认同进程；显式声明了 worker 的照它的来
      isolation: source.isolation || 'inline',
      enabled: source.enabled !== false,

      capabilities: Array.isArray(source.capabilities) ? [...source.capabilities] : [],
      requires: Array.isArray(source.requires) ? [...source.requires] : [],
      optional: Array.isArray(source.optional) ? [...source.optional] : [],
      config: null,

      meta: {
        ...srcMeta,
        legacy: true,
        legacyApi: [
          'registerRoute(method, path, handler)',
          'registerService(name, impl)',
          'registerTool(def) → dispose',
          'onDispose(fn)',
          'setInterval(fn, ms)',
          'on(evt, fn) → 事件总线（通配）',
        ],
        sourceId: rawId,
        listServices: typeof env.listServices === 'function' ? env.listServices : null,
      },

      activate: async (ctx) => source.activate(createLegacyBridge(ctx, {
        listServices: typeof env.listServices === 'function' ? env.listServices : undefined,
      })),
      deactivate: typeof source.deactivate === 'function' ? () => source.deactivate() : undefined,
    };
  };

  /** 只校验：旧方言能转，但功能面是有损的，要说清楚 */
  const verify = (spc) => {
    const warnings = [];
    const meta = (spc && spc.meta) || {};

    warnings.push({
      code: 'ADAPTER_PARTIAL',
      level: 'info',
      message: '这是旧版 ctx 方言，经兼容层转换：事件订阅不生效、路由只按路径区分（method 被丢弃）',
    });

    if (meta.sourceId && meta.sourceId !== spc.id) {
      warnings.push({
        code: 'ADAPTER_PARTIAL',
        level: 'info',
        message: `原 id "${meta.sourceId}" 不合法，已归一为 "${spc.id}"`,
      });
    }

    if (meta.isolation === 'worker' && !meta.entry && !meta.file) {
      warnings.push({
        code: ERROR_CODES.ADAPTER_PARTIAL,
        level: 'warn',
        message: '声明了 worker 隔离，但旧插件是同进程代码、没有入口文件，实际会按 inline 执行',
      });
    }

    return { ok: true, warnings };
  };

  return {
    id: LEGACY_ADAPTER_ID,
    name: '旧版 AgentSoul 适配器',
    version: '1.0.0',
    description: '把旧 host 的 ctx 方言（位置参数 / dispose / onDispose）转换成 HPA 描述符',
    category: 'adapter',
    ns: 'standard',
    spc: '1.0',
    isolation: 'inline',
    enabled: true,
    capabilities: ['adapter'],
    requires: [],
    optional: [],
    config: null,
    meta: { upstream: 'agentsoul-legacy' },
    activate() {},
    adapter: { matches, toSpc, verify },
    matches,
    toSpc,
    verify,
  };
}
