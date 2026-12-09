/**
 * cordis / DSH 插件适配器（HPA §6.2 / §6.4）
 *
 * 把 cordis 风格的后端插件（`apply(ctx, config)` + `inject` + `Config`）
 * 转换成 HPA 描述符，交由 loader 走统一注册流程。
 *
 * ★ 本适配器是"插件"而不是核心组件（§6.2）：它能被禁用、被替换、被单测。
 * ★ 三个函数职责互斥（§6.3）：matches 只判断 / toSpc 只转换 / verify 只校验。
 * ⚠️ 映射规则是按现有插件形态推出来的**首版近似**（§7.3 要求先出规格再实现，
 *    这里的规则表即是该规格的 v0）：inject 名 → 能力的对照见 INJECT_CAPABILITY，
 *    对不上的 inject 一律降为 optional 并给 warning，绝不假装支持。
 */

import { ERROR_CODES } from '../contract.mjs';

export const CORDIS_ADAPTER_ID = 'adapter-cordis';

/** cordis inject 名 → 标准能力（对不上的不猜） */
const INJECT_CAPABILITY = Object.freeze({
  tools: 'tool',
  commands: 'tool',
  mcp: 'mcp',
  routes: 'route',
  server: 'route',
  timer: 'timer',
  timers: 'timer',
  store: 'storage',
  storage: 'storage',
  events: 'event',
  bus: 'event',
});

/** UI 分层关键字 → 层号（HPA §7.1 四层；未识别的一律保守按第 4 层） */
const UI_LAYER_RULES = Object.freeze([
  [4, /(^|\n)\s*(dom|rawDom|webview|react|browser-?window|native)\s*:/i],
  [3, /(^|\n)\s*(panel|kanban|editor|genui|workspace|rich-?view)\s*:/i],
  [2, /(^|\n)\s*(provider|toolRender|messageRender|fileViewer|sessionTree)\s*:/i],
  [1, /(^|\n)\s*(command|commands|settings|theme|notification|status)\s*:/i],
]);

/**
 * 把 `cordis.patch.yml` 文本判成 UI 层数组。
 * ⚠️ 规则是首版（关键字匹配），未知内容按第 4 层保守处理——宁可多报不支持，不猜支持。
 * @param {string} patchYml
 * @returns {number[]} 升序层号，例如 [1, 4]
 */
export function analyzeUiLayers(patchYml) {
  const text = String(patchYml || '');
  if (!text.trim()) return [];

  const layers = new Set();
  for (const [layer, re] of UI_LAYER_RULES) {
    if (re.test(text)) layers.add(layer);
  }
  // 有内容但一条规则都没命中 → 不认识 → 保守按第 4 层
  if (layers.size === 0) layers.add(4);
  return [...layers].sort((a, b) => a - b);
}

/** 从各种包装形态里取出带 apply 的模块 */
function pickModule(source) {
  if (!source || typeof source !== 'object') return null;
  const candidates = [source, source.module, source.export, source.default, source.plugin];
  for (const c of candidates) {
    if (c && typeof c === 'object' && typeof c.apply === 'function') return c;
  }
  return null;
}

/** 插件 id 兜底：文件名 → 合法 id */
function slugify(raw) {
  const base = String(raw || 'cordis-plugin')
    .split(/[\\/]/)
    .pop()
    .replace(/\.(mjs|cjs|js|ts)$/i, '');
  const s = base
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/^-+|-+$/g, '');
  return /^[a-z0-9][a-z0-9_-]{0,63}$/.test(s) ? s : 'cordis-plugin';
}

/** cordis 侧 ctx 的最小桥（HPA §6.4：包一层 bridge context） */
function createCordisBridge(ctx) {
  return {
    pluginId: ctx.pluginId,
    config: ctx.config,
    log: ctx.log,

    // 没授权的能力，对应入口直接不存在（§8.3 令牌在桥上也成立）
    tools: ctx.registerTool
      ? { register: (def) => ctx.registerTool(def), add: (def) => ctx.registerTool(def) }
      : undefined,
    routes: ctx.registerRoute
      ? { register: (def) => ctx.registerRoute(def), add: (def) => ctx.registerRoute(def) }
      : undefined,
    services: ctx.registerService
      ? { provide: (name) => ctx.registerService({ name }) }
      : undefined,

    // cordis 的 ctx.effect(fn) 返回 dispose → 收进 activation scope
    effect: (fn) => ctx.resource.any(typeof fn === 'function' ? fn : () => fn),
    on: (emitter, evt, fn) => ctx.resource.on(emitter, evt, fn),
    setTimeout: (fn, ms) => ctx.resource.setTimeout(fn, ms),
    setInterval: (fn, ms) => ctx.resource.interval(fn, ms),
  };
}

export function createCordisAdapter() {
  /** 只判断：源里有没有 apply() */
  const matches = (source) => pickModule(source) !== null;

  /** 只转换：产出 HPA 描述符，不做校验也不注册 */
  const toSpc = (source, env = {}) => {
    const mod = pickModule(source);
    if (!mod) throw new Error('cordis 适配器：源里没有 apply()');

    const upstreamMeta = mod.meta && typeof mod.meta === 'object' ? mod.meta : {};
    const inject = Array.isArray(mod.inject) ? mod.inject.map(String) : [];

    const capabilities = [...new Set(
      inject.map((name) => INJECT_CAPABILITY[name]).filter(Boolean)
    )];

    // 对不上的 inject → optional（不假装是 required，否则插件会被整包跳过）
    const unmappedInject = inject.filter((name) => !INJECT_CAPABILITY[name]);
    const optional = unmappedInject.map((name) => (name.startsWith('service:') ? name : 'service:' + name));

    const id = slugify(source.id || upstreamMeta.id || source.file);

    return {
      id,
      name: String(upstreamMeta.name || mod.name || id),
      version: String(upstreamMeta.version || '0.0.0'),
      description: String(upstreamMeta.description || '由 cordis 适配器转换的上游插件'),
      category: String(upstreamMeta.category || 'adapted'),

      ns: 'standard',
      spc: '1.0',
      isolation: 'worker',           // 上游代码不受控，默认隔离（Stage D 前按 inline 执行）
      enabled: true,

      capabilities,
      requires: [],
      optional,

      config: mod.Config && typeof mod.Config === 'object' ? mod.Config : null,

      meta: {
        upstream: 'cordis',
        file: source.file || null,
        inject,
        unmappedInject,
        patchYmlText: String(source.cordisPatchYml || ''),
        adapterEnv: env && env.id ? env.id : null,
      },

      activate: async (ctx) => {
        const bridge = createCordisBridge(ctx);
        return mod.apply(bridge, ctx.config);
      },
      // 上游没有 deactivate 时不要写 deactivate: null —— 契约层只接受函数或缺省
    };
  };

  /** 只校验：按层给提示，永远不抛（§7.3 "失败要说清楚"） */
  const verify = (spc) => {
    const warnings = [];
    const meta = (spc && spc.meta) || {};
    const layers = analyzeUiLayers(meta.patchYmlText);

    if (layers.includes(4)) {
      warnings.push({
        code: ERROR_CODES.UI_LAYER4_UNSUPPORTED,
        level: 'warn',
        message: '该插件的界面属于第 4 层（raw DOM / React 组件 / 原生控件），不可移植',
      });
    }
    if (layers.includes(3)) {
      warnings.push({
        code: 'UI_LAYER3_NEEDS_WEBVIEW',
        level: 'warn',
        message: '该插件的界面属于第 3 层（隔离富视图），需要 WebView2 承载',
      });
    }
    if (layers.includes(2)) {
      warnings.push({
        code: 'UI_LAYER2_NEEDS_PROVIDER',
        level: 'info',
        message: '该插件依赖第 2 层强类型 Provider，需宿主逐个实现对应渲染器',
      });
    }
    if (layers.includes(1)) {
      warnings.push({
        code: 'UI_LAYER1_CONVERTED',
        level: 'info',
        message: '该插件的命令/设置项已转换，可在设置的「插件」页找到',
      });
    }
    if ((meta.unmappedInject || []).length) {
      warnings.push({
        code: 'ADAPTER_INJECT_UNMAPPED',
        level: 'info',
        message: `以下 inject 无法映射到标准能力，已降级为可选依赖：${meta.unmappedInject.join(', ')}`,
      });
    }

    return { ok: true, warnings };
  };

  return {
    // 适配器自身也是一个标准插件（§6.2）
    id: CORDIS_ADAPTER_ID,
    name: 'DSH / cordis 适配器',
    version: '1.0.0',
    description: '把 cordis 风格后端插件（apply / inject / Config）转换成 HPA 描述符',
    category: 'adapter',
    ns: 'standard',
    spc: '1.0',
    isolation: 'inline',
    enabled: true,
    capabilities: ['adapter'],
    requires: [],
    optional: [],
    config: null,
    meta: { upstream: 'cordis', provisional: true },
    // 适配器自身也是一张描述符，activate 可为空（它没有运行期资源）
    activate() {},
    adapter: { matches, toSpc, verify },
    matches,
    toSpc,
    verify,
  };
}
