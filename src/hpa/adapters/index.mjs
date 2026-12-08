/**
 * 适配器管道编排（HPA §6）
 *
 * 只做一件事：按注册顺序问每个适配器"你认识这个来源吗"，
 * 认领的那个负责转换，转换结果交给 loader 去校验与注册。
 *
 * ★ 适配器 = 插件（§6.2）：加一个新格式只要 add() 一个适配器，不改核心。
 * ★ 顺序有意义：先注册的优先认领（专用适配器应排在通用适配器前面）。
 */

import { ERROR_CODES, makeError } from '../contract.mjs';
import { createCordisAdapter } from './cordis.mjs';
import { createLegacyAdapter } from './legacy.mjs';
import { createNpmAdapter } from './npm.mjs';
import { createEntryPathAdapter } from './entrypoint.mjs';

export function createAdapterPipeline(adapters = []) {
  const list = [];

  const api = {
    /** 注册一个适配器插件（必须是 HPA 描述符形状，带 adapter.{matches,toSpc}） */
    add(adapter) {
      if (!adapter || !adapter.id) {
        return makeError(ERROR_CODES.ADAPTER_NO_MATCH, '适配器缺少 id');
      }
      if (!adapter.adapter || typeof adapter.adapter.matches !== 'function') {
        return makeError(ERROR_CODES.ADAPTER_NO_MATCH, `适配器 ${adapter.id} 缺少 adapter.matches`);
      }
      if (typeof adapter.adapter.toSpc !== 'function') {
        return makeError(ERROR_CODES.ADAPTER_NO_MATCH, `适配器 ${adapter.id} 缺少 adapter.toSpc`);
      }
      if (list.some((a) => a.id === adapter.id)) {
        return makeError(ERROR_CODES.SERVICE_DUPLICATE, `适配器重复注册：${adapter.id}`);
      }
      list.push(adapter);
      return { ok: true, id: adapter.id };
    },

    /** 当前管道里的适配器（按认领优先级） */
    list() {
      return list.map((a) => a.id);
    },

    /** 谁认领这个来源；没人认领返回 null */
    resolve(source) {
      for (const a of list) {
        try {
          if (a.adapter.matches(source)) return a;
        } catch {
          // 适配器的 matches 抛错只影响它自己，继续问下一个
        }
      }
      return null;
    },

    /**
     * 转换一个来源。
     * @returns {{ok:true,spc:object,adapterId:string,warnings:Array}|{ok:false,code:string,message:string}}
     */
    apply(source, env = {}) {
      const adapter = api.resolve(source);
      if (!adapter) {
        return makeError(ERROR_CODES.ADAPTER_NO_MATCH, '没有适配器认识这个来源（缺 apply() / 未知格式）');
      }

      let spc;
      try {
        spc = adapter.adapter.toSpc(source, env);
      } catch (e) {
        return makeError(
          ERROR_CODES.ADAPTER_NO_MATCH,
          `适配器 ${adapter.id} 转换失败：${(e && e.message) || e}`
        );
      }
      if (!spc || typeof spc !== 'object') {
        return makeError(ERROR_CODES.ADAPTER_NO_MATCH, `适配器 ${adapter.id} 没有产出描述符`);
      }

      const verdict = typeof adapter.adapter.verify === 'function'
        ? adapter.adapter.verify(spc)
        : { ok: true, warnings: [] };

      return {
        ok: true,
        adapterId: adapter.id,
        spc,
        warnings: (verdict && verdict.warnings) || [],
        verified: !(verdict && verdict.ok === false),
      };
    },
  };

  for (const a of adapters) api.add(a);
  return api;
}

/**
 * 内置适配器集合（顺序 = 认领优先级）
 *   1. cordis：认 apply() 的上游模块
 *   2. legacy：认带 activate() + 旧 ctx 方言的 AgentSoul 插件
 *   3. npm   ：认 package.json / 包目录（第三方插件的主要来源）
 *
 * 顺序就是优先级：先把"长得最像二进制的"（apply）认走，
 * 再认"带 activate 的对象"（旧描述符），最后才按包目录兜底。
 */
export function createDefaultAdapters() {
  return [createCordisAdapter(), createEntryPathAdapter(), createLegacyAdapter(), createNpmAdapter()];
}
