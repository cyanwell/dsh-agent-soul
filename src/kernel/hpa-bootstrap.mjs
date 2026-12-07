/**
 * HPA 运行时装配（A/B 档接入的公共部分）
 *
 * 把"建 Host → 建 Gateway → 建 HTTP 桥 → 用 legacy 适配器装三个内置插件"收成一个函数，
 * 谁调用它（core-entry 或冒烟脚本）都行。**默认不接管任何请求**，只把东西装起来。
 *
 * 调用方负责决定接不接管流量：
 *   · A 档（影子）：只调 createHpaRuntime + loadBuiltins，拿 snapshot 做观测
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
 * @returns {Promise<{loaded:Array, failed:Array}>}
 */
export async function loadBuiltins(rt, pluginDescriptors) {
  const loaded = [];
  const failed = [];

  for (const desc of pluginDescriptors) {
    const r = await rt.loader.load(desc, {
      env: { listServices: () => rt.host.registry.allServices() },
    });
    if (r.ok) loaded.push({ id: r.id, state: r.state, isolation: r.isolation || 'inline' });
    else failed.push({ id: desc && desc.id, code: r.code, message: r.message });
  }

  return { loaded, failed };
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
