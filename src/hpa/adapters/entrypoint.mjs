/**
 * entryPath 适配器 —— 把「只有 entryPath 的目录式插件」转成 HPA 描述符
 *
 * ★ 为什么需要这一层：
 *   AgentSoul 的一等原生插件（soul-swarm / agent-committee / dejavu）描述符里
 *   只有 `entryPath`（指向 index.mjs），`activate` 在模块内部导出，描述符上没有。
 *   legacy 适配器只认描述符上的 activate，于是全部 ADAPTER_NO_MATCH。
 *
 * ★ 为什么 toSpc 必须同步、而这里能行：
 *   HPA 的适配器契约是同步的（pipeline.apply 不 await），import() 是异步的。
 *   所以在 Loader 里做一步「预加载」：见到 entryPath 且无 activate 的描述符，
 *   先 await import 模块，把导出的 activate 挂到 source.__preloaded 上，
 *   本适配器再从 __preloaded 里取。适配器本身保持同步。
 *
 * 来源：[L] 本地新增（存量格式适配，不在 Fabric 原文中）
 */

import { ERROR_CODES, makeError } from '../contract.mjs';
import { createLegacyBridge } from './legacy.mjs';

const ENTRY_ADAPTER_ID = 'adapter-entrypoint';

/**
 * 判断这个 source 是不是 entryPath 形式。
 * @param {any} source
 */
export function matchesEntryPath(source) {
  if (!source || typeof source !== 'object') return false;
  if (typeof source.entryPath !== 'string' || !source.entryPath.trim()) return false;
  // 已经自带 activate 的走 legacy，这里不抢
  if (typeof source.activate === 'function') return false;
  // 必须已被 Loader 预加载过（携带 __preloaded）
  return Boolean(source.__preloaded);
}

/**
 * 转换：把 entryPath 形式的描述符 + 预加载模块 → HPA 描述符。
 *
 * @param {object} source
 * @param {object} env
 * @returns {object} HPA 描述符
 */
export function toSpcFromEntryPath(source, env = {}) {
  if (!matchesEntryPath(source)) {
    throw new Error('entrypoint 适配器：source 不是 entryPath 形式或尚未预加载');
  }

  const pre = source.__preloaded;
  const mod = pre.module || {};
  const activate = mod.activate || (mod.default && mod.default.activate);

  if (typeof activate !== 'function') {
    throw new Error(
      'entrypoint 适配器：' + source.entryPath + ' 没有导出 activate()'
    );
  }

  // ★ 能力补齐：这些插件实际会调 ctx.registerTool，但 capabilities 里往往只写了
  //   mcp / routes / services / events（老命名习惯）。HPA 的能力令牌会把
  //   registerTool 裁掉，导致 "ctx.registerTool is not a function"。
  //   这里按"实际要注册工具"的事实补 tool（声明与实现对齐）。
  const caps = Array.isArray(source.capabilities) ? [...source.capabilities] : [];
  const hasTool = caps.some((c) => c === 'tool' || c === 'tools');
  if (!hasTool) caps.push('tool');

  return {
    id: String(source.id || '').trim(),
    name: String(source.name || source.id || '').trim(),
    version: String(source.version || '0.0.0'),
    description: String(source.description || ''),
    category: String(source.category || 'plugin'),
    ns: String(source.ns || 'standard'),
    enabled: source.enabled !== false,
    capabilities: caps,
    requires: Array.isArray(source.requires) ? [...source.requires] : [],
    optional: Array.isArray(source.optional) ? [...source.optional] : [],
    isolation: source.isolation || 'inline',
    spc: String(source.spc || '1.0'),
    config: source.config || null,
    // ★ 这些插件的 activate 用的是旧 host 的 ctx 方言语（位置参数 / registerMcpTool /
    //   registerService(name, impl) …），HPA 的 core ctx 是按能力令牌裁剪的严格形态。
    //   直接传 core ctx 会报 "ctx.registerTool is not a function"。
    //   所以借用 legacy 的桥接层：coreCtx → legacy 方言 ctx → 原插件 activate。
    activate(coreCtx) {
      const bridge = createLegacyBridge(coreCtx, { log: env && env.log });
      const r = activate(bridge);
      // 旧插件可能返回 dispose，交给资源托管
      if (typeof r === 'function' && coreCtx && coreCtx.resource && typeof coreCtx.resource.any === 'function') {
        coreCtx.resource.any(r);
      }
      return r;
    },
    // ★ 没有 deactivate 时必须是 undefined，不能是 null ——
    //   contract 的校验是「给了就必须是函数」，null 会被判成「给了个非函数」。
    //   soul-swarm / agent-committee 就没有导出 deactivate。
    ...(() => {
      const deact = mod.deactivate || (mod.default && mod.default.deactivate);
      return typeof deact === 'function' ? { deactivate: deact } : {};
    })(),
    adapter: null,
    meta: { ...(source.meta || {}), entryPath: source.entryPath },
  };
}

/**
 * 校验转换结果。
 * @param {object} spc
 */
export function verifyEntryPath(spc) {
  const warnings = [];
  if (!spc.description) {
    warnings.push({ code: 'MISSING_DESCRIPTION', message: '插件没有 description，界面上会显示为空' });
  }
  if (!spc.meta || !spc.meta.entryPath) {
    warnings.push({ code: 'MISSING_ENTRY', message: 'meta.entryPath 丢了，热重载时找不到源文件' });
  }
  return { ok: true, warnings };
}

/**
 * 创建适配器对象（HPA 插件描述符形态）。
 */
export function createEntryPathAdapter() {
  return {
    id: ENTRY_ADAPTER_ID,
    name: 'entryPath 目录式插件适配器',
    version: '1.0.0',
    description: '把只有 entryPath 的目录式插件（activate 在模块内导出）转成 HPA 描述符',
    category: 'adapter',
    ns: 'standard',
    spc: '1.0',
    isolation: 'inline',
    enabled: true,
    capabilities: ['adapter'],
    requires: [],
    optional: [],
    config: null,
    meta: { upstream: 'agentsoul-entrypoint' },
    activate() {},
    adapter: {
      matches: matchesEntryPath,
      toSpc: toSpcFromEntryPath,
      verify: verifyEntryPath,
    },
    matches: matchesEntryPath,
    toSpc: toSpcFromEntryPath,
    verify: verifyEntryPath,
  };
}

export { ENTRY_ADAPTER_ID };
