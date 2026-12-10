/**
 * HPA 运行时装配（A/B 档接入的公共部分）
 *
 * 把"建 Host → 建 Gateway → 建 HTTP 桥 → 用 legacy 适配器装三个内置插件"收成一个函数，
 * 谁调用它（core-entry 或冒烟脚本）都行。**默认不接管任何请求**，只把东西装起来。
 *
 * 调用方负责决定接不接管流量：
 *   · A 档（影子）：调 bootShadowRuntime —— 守旧 host 的开关，已由旧 host 托管的插件只登记不激活，拿 snapshot 做观测
 *   · B 档（主路）：再把 httpBridge.handle(req,res) 插到请求链最前面
 */

import { Host } from '../hpa/host.mjs';
import { Loader } from '../hpa/loader.mjs';
import { Gateway } from '../hpa/gateway.mjs';
import { createHttpBridge } from '../hpa/http.mjs';
import { WorkerSandbox } from '../hpa/sandbox/worker.mjs';

/**
 * @param {object} [options]
 * @param {(pluginId:string, ...args:any[])=>void} [options.logger]
 * @param {boolean} [options.sandbox=true] 第三方插件是否进 worker 沙箱
 * @param {object} [options.rateLimit]
 */
export function createHpaRuntime(options = {}) {
  const logger = typeof options.logger === 'function' ? options.logger : () => {};
  const useSandbox = options.sandbox !== false;

  const host = new Host({
    logger,
    ...(useSandbox ? { sandboxFactory: (isolation, opts) => new WorkerSandbox(opts) } : {}),
  });
  const loader = new Loader({ host });
  const gateway = new Gateway({ host, rateLimit: options.rateLimit });
  const httpBridge = createHttpBridge({ gateway, ...(options.http || {}) });

  return { host, loader, gateway, httpBridge, useSandbox };
}

/**
 * 用 legacy 适配器装载内置插件（它们说的是旧 ctx 方言）。
 * @param {object} rt createHpaRuntime 的返回值
 * @param {Iterable<object>} pluginDescriptors 工厂产出的描述符
 * @param {object} [options]
 * @param {(desc:object)=>boolean} [options.isEnabled] 返回 false → 整个跳过（不 import、不登记、不激活）
 * @param {(desc:object)=>boolean} [options.shouldActivate] 返回 false → 只登记（契约校验/观测），不激活
 * @returns {Promise<{loaded:Array, failed:Array, skipped:Array}>}
 */
export async function loadBuiltins(rt, pluginDescriptors, options = {}) {
  const isEnabled = typeof options.isEnabled === 'function' ? options.isEnabled : () => true;
  const shouldActivate = typeof options.shouldActivate === 'function' ? options.shouldActivate : () => true;
  const loaded = [];
  const failed = [];
  const skipped = [];

  for (const desc of pluginDescriptors) {
    if (!isEnabled(desc)) {
      skipped.push({ id: desc && desc.id, reason: 'disabled' });
      continue;
    }
    const r = await rt.loader.load(desc, {
      activate: shouldActivate(desc) !== false,
      env: { listServices: () => rt.host.registry.allServices() },
    });
    if (r.ok) loaded.push({ id: r.id, state: r.state, isolation: r.isolation || 'inline' });
    else failed.push({ id: desc && desc.id, code: r.code, message: r.message });
  }

  return { loaded, failed, skipped };
}

/**
 * A 档影子运行时：和旧 PluginHost 用同一套开关，且只观测、不重复激活。
 *
 * ★ 为什么不能再把内置插件在 HPA 里激活一遍：
 *   旧 host 已经激活过它们，HPA 再激活一次 = 同一插件两份定时器/句柄（peer-watchdog 双定时器、
 *   always-on-intent 借用主实例并多占一个引用计数）。用户在插件页停用时只有旧 host 那份被释放，
 *   HPA 那份继续跑（桌面感知、模型判定、主动搭话直到重启）。
 *
 * 规则：
 *   · config.plugins.enabled === false 或 AGENTSOUL_HPA=off → 不建运行时（返回 null）
 *   · 旧 host 里被停用的插件（state.json enabled=false）→ 整个跳过，连模块都不 import
 *   · 旧 host 已托管的插件 → 只登记（契约校验 + 快照观测），不激活
 *   · 旧 host 不认识的描述符 → 照常激活（以后 B 档接管时走这条）
 *
 * @param {object} opts
 * @param {object} [opts.config] Core 配置（看 plugins.enabled 总开关）
 * @param {object} [opts.pluginHost] 旧 PluginHost（需要 getPluginView(id)）
 * @param {Iterable<object>} opts.builtinPlugins 内置插件描述符
 * @param {Function} [opts.logger]
 * @param {object} [opts.env=process.env]
 * @returns {Promise<null|{rt:object, load:{loaded:Array, failed:Array, skipped:Array}}>}
 */
export async function bootShadowRuntime(opts = {}) {
  const config = opts.config || {};
  const env = opts.env || process.env;
  if (config.plugins && config.plugins.enabled === false) return null;
  if (String((env && env.AGENTSOUL_HPA) || '').toLowerCase() === 'off') return null;

  const pluginHost = opts.pluginHost || null;
  const viewOf = (desc) => {
    if (!pluginHost || typeof pluginHost.getPluginView !== 'function' || !desc || !desc.id) return null;
    try { return pluginHost.getPluginView(desc.id) || null; } catch { return null; }
  };

  const rt = createHpaRuntime({ logger: opts.logger });
  const load = await loadBuiltins(rt, opts.builtinPlugins || [], {
    isEnabled: (desc) => {
      const view = viewOf(desc);
      if (view) return view.enabled !== false;
      return !(desc && desc.enabled === false);
    },
    shouldActivate: (desc) => !viewOf(desc),
  });
  return { rt, load };
}

/** 观测快照（给自省端点 / 日志用） */
export function runtimeSnapshot(rt) {
  const snap = rt.host.snapshot();
  return {
    plugins: rt.host.registry.all().map((r) => ({ id: r.id, state: r.state, isolation: r.isolation })),
    tools: snap.tools,
    routes: snap.routes,
    services: rt.host.registry.allServices(),
    events: snap.events,
    stats: snap.stats,
    http: rt.httpBridge.stats(),
  };
}
