/**
 * HPA SDK 测试套件 —— createMockCtx（HPA §9.4）
 *
 * 为什么宿主必须提供它：每个插件自己写 mock，签名会各漂各的，
 * 最后测过的插件到了真宿主上照样炸。这份 mock 与 host 的语义保持一致：
 *
 *   · register* 一律返回 Promise（§9.2.1）
 *   · 能力令牌 = 方法不存在（§8.3）
 *   · resource.* 的清理会被记录，deactivate 后应当为空
 */

import { KNOWN_CAPABILITIES, ISOLATION_LEVELS } from '../contract.mjs';

export function createMockCtx(options = {}) {
  const pluginId = options.pluginId || 'test-plugin';
  const capabilities = new Set(options.capabilities || []);
  const config = { ...(options.config || {}) };
  const hostCaps = options.hostCapabilities || KNOWN_CAPABILITIES;

  const registered = { tools: [], routes: [], services: [], timers: 0 };
  const cleanups = [];
  const logs = [];
  const handlers = new Map(); // 工具名 → handler

  const ctx = {
    pluginId,
    config,
    host: {
      id: options.hostId || 'mock-host',
      version: options.hostVersion || '0.0.0',
      capabilities: [...hostCaps],
    },
    log: (...args) => logs.push(args.map(String).join(' ')),
  };

  if (capabilities.has('tool')) {
    ctx.registerTool = async (def) => {
      const name = String((def && def.name) || '');
      if (!name) return { ok: false, code: 'PLUGIN_ACTIVATE_FAILED', message: '缺少 name' };
      if (typeof (def && def.handler) !== 'function') {
        return { ok: false, code: 'PLUGIN_ACTIVATE_FAILED', message: '缺少 handler' };
      }
      if (handlers.has(name)) return { ok: false, code: 'SERVICE_DUPLICATE', message: `工具名重复：${name}` };
      handlers.set(name, def.handler);
      registered.tools.push(name);
      return { ok: true };
    };
    ctx.unregisterTool = (name) => {
      handlers.delete(String(name));
      const i = registered.tools.indexOf(String(name));
      if (i >= 0) registered.tools.splice(i, 1);
      return { ok: true };
    };
  }

  if (capabilities.has('route')) {
    ctx.registerRoute = async (def) => {
      const path = String((def && (def.path || def.key)) || '');
      if (!path) return { ok: false, code: 'PLUGIN_ACTIVATE_FAILED', message: '缺少 path' };
      registered.routes.push(path);
      return { ok: true };
    };
    ctx.unregisterRoute = (path) => {
      const i = registered.routes.indexOf(String(path));
      if (i >= 0) registered.routes.splice(i, 1);
      return { ok: true };
    };
  }

  if (capabilities.has('service')) {
    ctx.registerService = async (def) => {
      const name = String((def && def.name) || '');
      if (!name) return { ok: false, code: 'PLUGIN_ACTIVATE_FAILED', message: '缺少 name' };
      registered.services.push(name);
      return { ok: true, name };
    };
  }

  if (capabilities.has('timer')) {
    registered.timers = 0;
  }

  ctx.resource = {
    add(fn) { if (typeof fn === 'function') cleanups.push(fn); return fn; },
    any(fn) { return ctx.resource.add(fn); },
    interval(fn, ms) {
      registered.timers += 1;
      const t = setInterval(fn, Number(ms));
      if (t.unref) t.unref();
      cleanups.push(() => clearInterval(t));
      return t;
    },
    setTimeout(fn, ms) {
      const t = setTimeout(fn, Number(ms));
      if (t.unref) t.unref();
      cleanups.push(() => clearTimeout(t));
      return t;
    },
    on(emitter, evt, fn) {
      emitter.on(evt, fn);
      cleanups.push(() => { try { emitter.removeListener(evt, fn); } catch { /* 忽略 */ } });
      return fn;
    },
    stream(s) { cleanups.push(() => { try { if (s && s.destroy) s.destroy(); } catch { /* 忽略 */ } }); return s; },
    fileWatcher(w) { cleanups.push(() => { try { if (w && w.close) w.close(); } catch { /* 忽略 */ } }); return w; },
  };

  // ── 给测试用的额外把手 ──
  ctx.registered = registered;
  ctx.cleanups = cleanups;
  ctx.logs = logs;
  ctx.capabilities = [...capabilities];

  /** 直接调插件注册的工具（模拟 gateway → host） */
  ctx.invokeTool = async (name, args = {}) => {
    const handler = handlers.get(String(name));
    if (!handler) throw new Error(`工具不存在：${name}`);
    return handler(args, ctx);
  };

  /** 模拟宿主 deactivate：执行全部清理，返回执行条数 */
  ctx.disposeAll = () => {
    const n = cleanups.length;
    for (const fn of cleanups.reverse()) {
      try { fn(); } catch { /* 忽略 */ }
    }
    cleanups.length = 0;
    return n;
  };

  return ctx;
}

/** 断言能力令牌在不在（写测试时方便） */
export function hasCapabilityMethod(ctx, method, capability) {
  if (!KNOWN_CAPABILITIES.includes(capability)) {
    throw new TypeError(`未知能力：${capability}（可用：${KNOWN_CAPABILITIES.join(', ')}）`);
  }
  if (!ISOLATION_LEVELS.length) throw new Error('契约常量缺失');
  return typeof ctx[method] === 'function';
}
