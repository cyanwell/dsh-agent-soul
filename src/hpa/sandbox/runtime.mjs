/**
 * 沙箱运行时 —— 跑在 worker 线程 / 子进程里面（HPA §8.2）
 *
 * 职责：
 *   · 加载插件模块
 *   · 造一个"跨线程 ctx"：register* 会请宿主登记；resource 留在本进程内自己管
 *   · 响应宿主的 op（activate / call / deactivate）
 *   · 守住 DTO 边界：返回值不是纯数据就拒绝过界（不变量 ②）
 *
 * ★ 工具 handler 留在沙箱里，宿主只拿得到一个 RPC 调用器 —— 这是隔离的意义所在。
 */

import { pathToFileURL } from 'node:url';
import { ERROR_CODES } from '../contract.mjs';
import { MSG, OPS, ackOk, ackErr, toErrorPayload } from './protocol.mjs';

/** 递归检查是否纯数据（函数 / 类实例 / Symbol 都不许过界） */
function assertPure(value, path = 'value', depth = 0) {
  if (depth > 8) return;
  if (value === null) return;
  const t = typeof value;
  if (t === 'string' || t === 'number' || t === 'boolean') return;
  if (t === 'undefined') return;
  if (t === 'function') {
    throw Object.assign(new Error(`${path} 是函数，不能跨沙箱边界`), { hpaCode: ERROR_CODES.DTO_IMPURE });
  }
  if (t === 'symbol' || t === 'bigint') {
    throw Object.assign(new Error(`${path} 是 ${t}，不能跨沙箱边界`), { hpaCode: ERROR_CODES.DTO_IMPURE });
  }
  if (Array.isArray(value)) {
    value.forEach((v, i) => assertPure(v, `${path}[${i}]`, depth + 1));
    return;
  }
  if (t === 'object') {
    const proto = Object.getPrototypeOf(value);
    if (proto !== Object.prototype && proto !== null) {
      throw Object.assign(new Error(`${path} 是类实例，不是 plain object`), { hpaCode: ERROR_CODES.DTO_IMPURE });
    }
    for (const [k, v] of Object.entries(value)) assertPure(v, `${path}.${k}`, depth + 1);
  }
}

export function createRuntime({ post }) {
  let plugin = null;
  let pluginId = null;
  let ctx = null;
  let disposers = [];
  const tools = new Map();   // name → handler（handler 永不离开本进程）
  const routes = new Map();  // path → handler
  const pendingReq = new Map();
  let reqSeq = 0;

  function requestRegister(kind, def) {
    const id = 'r' + (++reqSeq);
    return new Promise((resolve) => {
      pendingReq.set(id, resolve);
      post({ t: MSG.REQ, id, kind, def });
    });
  }

  function makeResourceScope() {
    const scope = {
      add(fn) {
        if (typeof fn === 'function') disposers.push(fn);
        return fn;
      },
    };
    scope.interval = (fn, ms) => {
      const t = setInterval(fn, Number(ms));
      t.unref?.();
      scope.add(() => clearInterval(t));
      return t;
    };
    scope.setTimeout = (fn, ms) => {
      const t = setTimeout(fn, Number(ms));
      scope.add(() => clearTimeout(t));
      return t;
    };
    scope.on = (emitter, evt, fn) => {
      emitter.on(evt, fn);
      scope.add(() => { try { emitter.removeListener(evt, fn); } catch { /* 忽略 */ } });
      return fn;
    };
    scope.any = (fn) => scope.add(fn);
    scope.stream = (s) => {
      scope.add(() => { try { if (s && typeof s.destroy === 'function') s.destroy(); } catch { /* 忽略 */ } });
      return s;
    };
    scope.fileWatcher = (w) => {
      scope.add(() => { try { if (w && typeof w.close === 'function') w.close(); } catch { /* 忽略 */ } });
      return w;
    };
    return scope;
  }

  function buildCtx(config) {
    const caps = new Set((plugin && plugin.capabilities) || []);
    const c = {
      pluginId,
      config,
      host: { id: 'agentsoul-desktop', version: '', capabilities: [] },
      log: (...args) => post({ t: MSG.LOG, args: args.map((a) => (typeof a === 'string' ? a : String(a))) }),
    };

    // 注意：沙箱里 register* 是 async（要等宿主答复配额/冲突），inline 下是同步返回
    if (caps.has('tool')) {
      c.registerTool = async (def) => {
        const name = String((def && def.name) || '');
        const ack = await requestRegister('tool', {
          name,
          description: String((def && def.description) || ''),
          inputSchema: (def && def.inputSchema) || null,
        });
        if (!ack.ok) return ack.error;
        tools.set(name, def && def.handler);
        return { ok: true };
      };
    }
    if (caps.has('route')) {
      c.registerRoute = async (def) => {
        const path = String((def && def.path) || '');
        const ack = await requestRegister('route', {
          path,
          hasHandler: typeof (def && def.handler) === 'function',
        });
        if (!ack.ok) return ack.error;
        routes.set(path, def && def.handler);
        return { ok: true };
      };
    }
    if (caps.has('service')) {
      c.registerService = async (def) => {
        const ack = await requestRegister('service', { name: String((def && def.name) || '') });
        return ack.ok ? { ok: true } : ack.error;
      };
    }

    c.resource = makeResourceScope();
    return c;
  }

  async function runOp(op, payload = {}) {
    if (op === OPS.PING) return { pong: true, tools: [...tools.keys()] };

    if (op === OPS.LOAD) {
      pluginId = String(payload.pluginId || '');
      // Windows 绝对路径不能直接喂给 import()，要先转成 file:// URL
      const spec = String(payload.entry || '');
      const url = spec.startsWith('file:') ? spec : pathToFileURL(spec).href;
      const mod = await import(url);
      plugin = mod.default || mod.plugin || mod;
      if (!plugin || typeof plugin.activate !== 'function') {
        throw Object.assign(new Error('沙箱插件缺少 activate'), { hpaCode: ERROR_CODES.PLUGIN_ACTIVATE_FAILED });
      }
      return { id: plugin.id || pluginId, capabilities: plugin.capabilities || [] };
    }

    if (op === OPS.ACTIVATE) {
      if (!plugin) throw Object.assign(new Error('还没 load 就 activate'), { hpaCode: ERROR_CODES.PLUGIN_ACTIVATE_FAILED });
      ctx = buildCtx(payload.config || {});
      const r = await plugin.activate(ctx);
      return r === undefined ? null : r;
    }

    if (op === OPS.CALL) {
      const name = String(payload.name || '');
      const isRoute = payload.kind === 'route';
      const table = isRoute ? routes : tools;
      const handler = table.get(name);
      if (typeof handler !== 'function') {
        throw Object.assign(
          new Error(`${isRoute ? '路由' : '工具'}不存在：${name}`),
          { hpaCode: isRoute ? ERROR_CODES.ROUTE_NOT_FOUND : ERROR_CODES.TOOL_NOT_FOUND }
        );
      }
      const out = await handler(payload.args || {}, ctx);
      if (out === undefined) return null;
      assertPure(out, `${isRoute ? '路由' : '工具'} ${name} 的返回值`);
      return out;
    }

    if (op === OPS.DEACTIVATE) {
      let result = undefined;
      if (plugin && typeof plugin.deactivate === 'function') {
        try { result = await plugin.deactivate(); } catch (e) {
          for (const fn of disposers.reverse()) { try { fn(); } catch { /* 忽略 */ } }
          disposers = [];
          throw e;
        }
      }
      for (const fn of disposers.reverse()) { try { fn(); } catch { /* 忽略 */ } }
      disposers = [];
      tools.clear();
      routes.clear();
      return result === undefined ? { ok: true } : result;
    }

    throw new Error('未知操作：' + op);
  }

  async function handle(msg) {
    if (!msg || typeof msg !== 'object') return;

    if (msg.t === MSG.REQACK) {
      const resolve = pendingReq.get(msg.id);
      if (resolve) {
        pendingReq.delete(msg.id);
        resolve(msg);
      }
      return;
    }

    if (msg.t !== MSG.OP) return;

    try {
      const value = await runOp(msg.op, msg.payload || {});
      post(ackOk(msg.id, value));
    } catch (e) {
      post(ackErr(msg.id, toErrorPayload(e)));
    }
  }

  return {
    handle,
    ready: () => post({ t: MSG.READY }),
    /** 崩溃前把现场报出去（进程/线程的 uncaught 用） */
    reportFatal: (e) => post({ t: MSG.LOG, args: ['未捕获异常：' + ((e && e.message) || e)] }),
  };
}
