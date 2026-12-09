/**
 * HPA Loader —— 发现 → 适配 → 校验 → 注册（HPA §3.2 Host Integration 层）
 *
 * 职责：把"任意来源的插件"变成"注册表里的一条记录"，并（可选）激活它。
 * 它自己不做四件事：不做格式转换（adapter）、不做数据校验（contract）、
 * 不做生命周期（host）、不存真相（registry）。
 *
 * ★ 依赖方向（§3.3）：loader ← host、adapter；loader 只能被更外层调用。
 */

import { ERROR_CODES, makeError } from './contract.mjs';
import { createAdapterPipeline, createDefaultAdapters } from './adapters/index.mjs';

export class Loader {
  /**
   * @param {object} options
   * @param {import('./host.mjs').Host} options.host 必填
   * @param {Array} [options.adapters] 覆盖默认适配器
   * @param {object} [options.pipeline] 已有管道
   */
  constructor(options = {}) {
    if (!options.host) throw new Error('Loader 需要一个 host');
    this.host = options.host;
    this.pipeline = options.pipeline
      || createAdapterPipeline(options.adapters || createDefaultAdapters());
  }

  /** 加一个适配器（加格式不改核心，§1.1 E 指标） */
  addAdapter(adapter) {
    return this.pipeline.add(adapter);
  }

  /** 谁认领这个来源（便于 UI 显示"这个插件用什么适配器加载"） */
  resolve(source) {
    const a = this.pipeline.resolve(source);
    return a ? { id: a.id, name: a.name } : null;
  }

  /**
   * 加载一个来源。
   * @param {*} source 原始来源（cordis 模块、npm 包对象、旧描述符……）
   * @param {object} [opts]
   * @param {boolean} [opts.activate=true] 注册后是否立即激活
   * @param {object} [opts.env] 传给适配器的环境
   * @param {object} [opts.defaults] 描述符兜底字段
   * @returns {Promise<object>} {ok, id, adapterId, state, warnings, activation?}
   */
  async load(source, opts = {}) {
    const { activate = true, env = {}, defaults = {} } = opts;

    // ⓪ 预加载 entryPath 形式的插件
    //    ★ 为什么放在这里：适配器契约 toSpc 是同步的，而 import() 是异步的。
    //      只有 Loader（装配层）可以 await，所以在这里把模块加载好挂到 __preloaded，
    //      adapter-entrypoint 再从那里取 activate。适配器本身保持同步。
    let src = source;
    if (
      src && typeof src === 'object'
      && typeof src.entryPath === 'string' && src.entryPath.trim()
      && typeof src.activate !== 'function'
      && !src.__preloaded
    ) {
      try {
        const { pathToFileURL } = await import('node:url');
        const module = await import(pathToFileURL(src.entryPath).href);
        src = { ...src, __preloaded: { module, loadedAt: 0 } };
      } catch (e) {
        return {
          ok: false,
          code: ERROR_CODES.PLUGIN_ACTIVATE_FAILED,
          id: src.id || null,
          message: 'entryPath 预加载失败：' + String((e && e.message) || e).slice(0, 200),
        };
      }
    }

    // ① 适配
    const adapted = this.pipeline.apply(src, env);
    if (!adapted.ok) return adapted;

    // ② 校验 + ③ 注册（校验在 host.register 里走 contract）
    const reg = this.host.register(adapted.spc, defaults);
    if (!reg.ok) {
      return {
        ok: false,
        code: reg.code || ERROR_CODES.PLUGIN_ID_INVALID,
        id: adapted.spc.id || null,
        adapterId: adapted.adapterId,
        errors: reg.errors || [],
        warnings: adapted.warnings,
      };
    }

    const out = {
      ok: true,
      id: reg.id,
      adapterId: adapted.adapterId,
      state: reg.state,
      warnings: [...adapted.warnings],
      verified: adapted.verified,
    };

    // ④ 激活
    if (activate) {
      const act = await this.host.activate(reg.id);
      out.activation = act;
      if (act && act.ok === false) {
        out.ok = false;
        out.code = act.code;
        out.message = act.message;
      } else if (act) {
        out.state = act.state;
        if (act.isolation) out.isolation = act.isolation;
        out.warnings.push(...(act.warnings || []));
      }
    }

    return out;
  }

  /**
   * 批量加载。互相独立的来源互不影响：一个失败不拦其余。
   */
  async loadAll(sources, opts = {}) {
    const loaded = [];
    const failed = [];
    for (const source of sources || []) {
      const r = await this.load(source, opts);
      if (r.ok) loaded.push(r);
      else failed.push(r);
    }
    return { loaded, failed, ok: failed.length === 0 };
  }
}
