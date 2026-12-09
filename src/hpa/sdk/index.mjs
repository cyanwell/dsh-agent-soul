/**
 * HPA SDK —— 插件作者的最小门面（HPA §3.2 Plugin SDK 层）
 *
 * 只做三件事：补默认值、冻结描述符、把常见错误提前到"写插件时"。
 * 不做校验（契约层做）、不做注册（host 做）。
 */

import {
  KNOWN_CAPABILITIES,
  ISOLATION_LEVELS,
  HPA_VERSION,
  PLUGIN_ID_RE,
} from '../contract.mjs';

/** 标准能力清单（照抄契约，避免作者去翻文档） */
export const CAPABILITIES = KNOWN_CAPABILITIES;

/**
 * 定义一个插件。写错 id / isolation 会**立刻抛**，不用等装载。
 *
 * @param {object} spec {id, activate, ...}
 * @returns {object} 冻结后的描述符
 */
export function definePlugin(spec = {}) {
  if (!spec || typeof spec !== 'object') throw new TypeError('definePlugin 需要一个对象');
  if (typeof spec.activate !== 'function') throw new TypeError('插件必须有 activate(ctx)');
  if (!PLUGIN_ID_RE.test(String(spec.id || ''))) {
    throw new TypeError(`插件 id 非法：${spec.id}（只能小写字母/数字/-/_，1~64 字符）`);
  }
  if (spec.isolation !== undefined && !ISOLATION_LEVELS.includes(spec.isolation)) {
    throw new TypeError(`isolation 只能是 ${ISOLATION_LEVELS.join(' / ')}`);
  }

  const descriptor = {
    // 先摊开作者给的字段（adapter / matches / 自定义 meta 之类要保留），再用规范值覆盖
    ...spec,

    id: spec.id,
    name: spec.name || spec.id,
    version: spec.version || '1.0.0',
    description: spec.description || '',
    category: spec.category || 'core',

    ns: spec.ns || 'standard',
    spc: spec.spc || HPA_VERSION,
    isolation: spec.isolation || 'inline',
    enabled: spec.enabled !== false,

    capabilities: [...(spec.capabilities || [])],
    requires: [...(spec.requires || [])],
    optional: [...(spec.optional || [])],
    config: spec.config || null,

    activate: spec.activate,
    deactivate: spec.deactivate,
    meta: spec.meta || {},
  };

  // 描述符本身冻结：运行期改它属于未定义行为
  return Object.freeze(descriptor);
}

/**
 * 定义一个适配器插件。
 * @param {{id, matches, toSpc, verify?, name?, version?}} spec
 */
export function defineAdapter(spec = {}) {
  if (typeof spec.matches !== 'function') throw new TypeError('适配器必须有 matches(source)');
  if (typeof spec.toSpc !== 'function') throw new TypeError('适配器必须有 toSpc(source, env)');

  return definePlugin({
    ...spec,
    id: spec.id,
    name: spec.name || spec.id,
    category: 'adapter',
    capabilities: ['adapter'],
    activate: spec.activate || (() => {}),
    adapter: { matches: spec.matches, toSpc: spec.toSpc, verify: spec.verify },
    matches: spec.matches,
    toSpc: spec.toSpc,
    verify: spec.verify,
  });
}

export { createMockCtx } from './test-kit.mjs';
