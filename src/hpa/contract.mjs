/**
 * HPA 契约层 —— 纯函数，零 I/O，零依赖
 *
 * ★ 为什么这层必须纯函数（HPA §4.2）：
 *   ① 可单测：不需要 mock 任何东西
 *   ② 改契约不牵动别处
 *   ③ 宿主、适配器、CLI 工具都能复用同一份校验
 *
 * ★ 禁止事项（硬约束）：
 *   · 不 import 任何模块
 *   · 不读文件、不发请求、不打日志、不用 Date.now()
 *   · 不做全局状态
 *
 * 来源标注：[F] 概念来自 anywhere-labs/dsh-desktop 的 Contract 层
 *           [L] 纯函数化实现来自本地设计
 */

// ─────────────────────────────────────────────
// 常量
// ─────────────────────────────────────────────




// 常量住在 contract-codes.mjs；这里转发一遍，保持"从 contract.mjs 一处取"的旧写法可用
export * from './contract-codes.mjs';
export * from './contract-spc.mjs';
import {
  PLUGIN_ID_RE,
  KNOWN_CAPABILITIES,
  ORG_NS_PREFIX,
  CAPABILITY_ALIASES,
  HPA_VERSION,
  SUPPORTED_SPC,
  CURRENT_SPC,
  ISOLATION_LEVELS,
  DEFAULT_QUOTA,
  ERROR_CODES,
} from './contract-codes.mjs';
// 本地作用域要用它（export * 只转发不绑定）
import { negotiateSpc } from './contract-spc.mjs';

// ─────────────────────────────────────────────
// 错误对象构造（typed error）
// ─────────────────────────────────────────────

/**
 * 构造结构化错误对象。所有面向插件的错误都走这里。
 * @returns {{ok:false, code:string, message:string, pluginId:string|null, detail?:any}}
 */
export function makeError(code, message, pluginId = null, detail) {
  const e = { ok: false, code, message, pluginId };
  if (detail !== undefined) e.detail = detail;
  return e;
}

// ─────────────────────────────────────────────
// 校验：描述符
// ─────────────────────────────────────────────

/**
 * 校验插件描述符。**永远不抛异常**，只返回结构化结果。
 *
 * @param {any} raw 待校验的描述符
 * @returns {{ok:boolean, errors:Array<{code:string,field:string,detail:string}>}}
 */
export function validateDescriptor(raw) {
  const errors = [];
  const fail = (code, field, detail) => errors.push({ code, field, detail });

  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    fail(ERROR_CODES.PLUGIN_ID_INVALID, '(root)', '描述符必须是对象');
    return { ok: false, errors };
  }

  // ① id 必填且格式合法
  const id = raw.id;
  if (typeof id !== 'string' || !id.trim()) {
    fail(ERROR_CODES.PLUGIN_ID_INVALID, 'id', 'id 必填且必须是非空字符串');
  } else if (!PLUGIN_ID_RE.test(id)) {
    fail(
      ERROR_CODES.PLUGIN_ID_INVALID,
      'id',
      'id 必须以小写字母或数字开头，仅含小写字母/数字/_/-，1~64 位'
    );
  }

  // ② activate 必填且是函数
  if (typeof raw.activate !== 'function') {
    fail(ERROR_CODES.PLUGIN_ACTIVATE_FAILED, 'activate', 'activate 必须是函数');
  }

  // ③ deactivate 可选，但给了就必须是函数
  if (raw.deactivate !== undefined && typeof raw.deactivate !== 'function') {
    fail(ERROR_CODES.PLUGIN_ACTIVATE_FAILED, 'deactivate', 'deactivate 必须是函数');
  }

  // ④ capabilities 必须是数组且元素是已知能力
  if (raw.capabilities !== undefined) {
    if (!Array.isArray(raw.capabilities)) {
      fail(ERROR_CODES.CAPABILITY_DENIED, 'capabilities', 'capabilities 必须是数组');
    } else {
      const unknown = raw.capabilities.filter(
        (c) => typeof c !== 'string' || !isKnownCapability(c)
      );
      if (unknown.length) {
        fail(
          ERROR_CODES.CAPABILITY_DENIED,
          'capabilities',
          '未知能力: ' + unknown.join(', ')
        );
      }
    }
  }

  // ⑤ ns 必须是 'standard' 或 'org:<name>'
  if (raw.ns !== undefined) {
    const ns = String(raw.ns);
    if (ns !== 'standard' && !(ns.startsWith(ORG_NS_PREFIX) && ns.length > ORG_NS_PREFIX.length)) {
      fail(
        ERROR_CODES.NAMESPACE_INVALID,
        'ns',
        "ns 只能是 'standard' 或 'org:<名称>'"
      );
    }
  }

  // ⑥ requires / optional 必须是字符串数组
  for (const key of ['requires', 'optional']) {
    if (raw[key] !== undefined) {
      if (!Array.isArray(raw[key]) || raw[key].some((s) => typeof s !== 'string')) {
        fail(ERROR_CODES.PLUGIN_DEP_MISSING, key, key + ' 必须是字符串数组');
      }
    }
  }

  // ⑦ isolation 必须是已知级别
  if (raw.isolation !== undefined && !ISOLATION_LEVELS.includes(raw.isolation)) {
    fail(
      ERROR_CODES.PLUGIN_ACTIVATE_FAILED,
      'isolation',
      'isolation 只能是 ' + ISOLATION_LEVELS.join(' / ')
    );
  }

  // ⑦ 契约版本协商：白名单精确匹配（§4.4）
  if (raw.spc !== undefined) {
    const spcResult = negotiateSpc(raw.spc);
    if (!spcResult.ok) {
      fail(
        spcResult.code,
        'spc',
        '插件要求契约 ' + raw.spc + '，宿主支持 ' + SUPPORTED_SPC.join(' / ')
      );
    }
  }

  return { ok: errors.length === 0, errors };
}

/**
 * 判断能力名是否在标准命名空间或合法组织命名空间内。
 * @param {string} name
 */
export function isKnownCapability(name) {
  const n = String(name || '');
  if (n.startsWith(ORG_NS_PREFIX)) return n.length > ORG_NS_PREFIX.length;
  return KNOWN_CAPABILITIES.includes(normalizeCapabilityName(n));
}

/**
 * 把能力名归一化成标准单数形式。
 * 兼容存量插件写的复数（routes / services / events / tools）。
 * @param {string} name
 * @returns {string}
 */
export function normalizeCapabilityName(name) {
  const n = String(name || '').trim();
  if (!n) return '';
  if (n.startsWith(ORG_NS_PREFIX)) return n;
  return CAPABILITY_ALIASES[n] || n;
}

// ─────────────────────────────────────────────
// 归一化：补默认值，产出稳定 DTO
// ─────────────────────────────────────────────

/**
 * 把任意描述符归一化成完整 DTO（不改入参）。
 * 只在 validateDescriptor 通过后调用。
 *
 * @param {object} raw
 * @param {object} defaults 宿主给的兜底
 * @returns {object} 归一化后的描述符
 */
export function normalizeDescriptor(raw, defaults = {}) {
  const mod = raw && typeof raw === 'object' ? raw : {};
  const meta = mod.meta && typeof mod.meta === 'object' ? mod.meta : {};
  const id = String(mod.id || defaults.id || '').trim();

  return {
    // ── 标识 [F] ──
    id,
    name: String(mod.name || defaults.name || id),
    version: String(mod.version || defaults.version || '0.0.0'),
    description: String(mod.description || defaults.description || ''),
    category: String(mod.category || defaults.category || 'core'),
    ns: String(mod.ns || defaults.ns || 'standard'),

    // ── 能力 [F] ──
    enabled: mod.enabled !== undefined ? Boolean(mod.enabled) : defaults.enabled !== false,
    // ★ 别名归一化：routes → route，避免下游按单数判等时全部落空
    capabilities: [...new Set(
      toStrArray(mod.capabilities ?? defaults.capabilities).map(normalizeCapabilityName),
    )],
    requires: toStrArray(mod.requires ?? defaults.requires),
    optional: toStrArray(mod.optional ?? defaults.optional),

    // ── 隔离与版本 [L] ──
    isolation: ISOLATION_LEVELS.includes(mod.isolation)
      ? mod.isolation
      : ISOLATION_LEVELS.includes(defaults.isolation)
        ? defaults.isolation
        : 'worker',
    spc: String(mod.spc || defaults.spc || HPA_VERSION),

    // ── 配置 schema [L] ──
    config: mod.config && typeof mod.config === 'object' ? { ...mod.config } : null,

    // ── 生命周期 [F] ──
    activate: typeof mod.activate === 'function' ? mod.activate : defaults.activate,
    deactivate: typeof mod.deactivate === 'function' ? mod.deactivate : null,

    // ── 适配器专用 [L] ──
    adapter: mod.adapter && typeof mod.adapter === 'object' ? mod.adapter : null,

    // ── 自由字段 [F] ──
    meta: { ...meta, ...(defaults.meta || {}) },
  };
}

// ─────────────────────────────────────────────
// 校验：声明与实际是否一致（不变量 ⑥）[L]
// ─────────────────────────────────────────────

/**
 * 检查 capabilities 声明与注册事实是否一致。
 * 在 activate 之后调用。
 *
 * @param {string[]} declared  声明的能力
 * @param {{tools:number, routes:number, services:number, timers:number}} actual
 * @returns {{ok:boolean, warnings:Array<{code:string, message:string}>}}
 */
export function verifyDeclarations(declared, actual) {
  const warnings = [];
  const has = (c) => declared.includes(c);

  const checks = [
    ['tool', 'tools', '工具'],
    ['route', 'routes', '路由'],
    ['service', 'services', '服务'],
    ['timer', 'timers', '定时器'],
  ];

  for (const [cap, key, label] of checks) {
    const n = Number(actual[key] || 0);
    if (!has(cap) && n > 0) {
      warnings.push({
        code: 'CAPABILITY_UNDECLARED',
        message: `注册了 ${n} 个${label}，但没在 capabilities 里声明 '${cap}'`,
      });
    }
    if (has(cap) && n === 0) {
      warnings.push({
        code: 'CAPABILITY_UNUSED',
        message: `声明了 '${cap}' 能力，但没注册任何${label}（声明失真）`,
      });
    }
  }

  return { ok: warnings.length === 0, warnings };
}

// ─────────────────────────────────────────────
// 校验：配置
// ─────────────────────────────────────────────

/**
 * 按插件自带的 config schema 做最小校验（不引入 JSON Schema 库）。
 * 支持：type / required / properties / enum / default / minimum / maximum
 *
 * @param {object|null} schema
 * @param {object} userConfig
 * @returns {{ok:boolean, errors:Array, value:object}} value 是填好默认值的副本
 */
export function validateConfig(schema, userConfig = {}) {
  const errors = [];
  const value = { ...(userConfig || {}) };

  if (!schema || typeof schema !== 'object') {
    return { ok: true, errors, value };
  }

  const props = schema.properties && typeof schema.properties === 'object' ? schema.properties : {};

  // ① 先填默认值
  for (const [k, def] of Object.entries(props)) {
    if (value[k] === undefined && def && def.default !== undefined) {
      value[k] = def.default;
    }
  }

  // ② required 检查
  if (Array.isArray(schema.required)) {
    for (const k of schema.required) {
      if (value[k] === undefined || value[k] === null || value[k] === '') {
        errors.push({
          code: ERROR_CODES.CONFIG_INVALID,
          field: k,
          detail: `配置项 ${k} 必填`,
        });
      }
    }
  }

  // ③ 逐项类型与约束
  for (const [k, def] of Object.entries(props)) {
    const v = value[k];
    if (v === undefined || !def || typeof def !== 'object') continue;

    if (def.type === 'number') {
      if (typeof v !== 'number' || Number.isNaN(v)) {
        errors.push({ code: ERROR_CODES.CONFIG_INVALID, field: k, detail: `${k} 必须是数字` });
        continue;
      }
      if (typeof def.minimum === 'number' && v < def.minimum) {
        errors.push({ code: ERROR_CODES.CONFIG_INVALID, field: k, detail: `${k} 不能小于 ${def.minimum}` });
      }
      if (typeof def.maximum === 'number' && v > def.maximum) {
        errors.push({ code: ERROR_CODES.CONFIG_INVALID, field: k, detail: `${k} 不能大于 ${def.maximum}` });
      }
    } else if (def.type === 'string') {
      if (typeof v !== 'string') {
        errors.push({ code: ERROR_CODES.CONFIG_INVALID, field: k, detail: `${k} 必须是字符串` });
        continue;
      }
      if (Array.isArray(def.enum) && !def.enum.includes(v)) {
        errors.push({
          code: ERROR_CODES.CONFIG_INVALID,
          field: k,
          detail: `${k} 只能是 ${def.enum.join(' / ')}`,
        });
      }
    } else if (def.type === 'boolean') {
      if (typeof v !== 'boolean') {
        errors.push({ code: ERROR_CODES.CONFIG_INVALID, field: k, detail: `${k} 必须是布尔值` });
      }
    }
  }

  return { ok: errors.length === 0, errors, value };
}

// ─────────────────────────────────────────────
// 依赖协商（Host Descriptor）[F+L]
// ─────────────────────────────────────────────

/**
 * 对照宿主能力协商插件的 required / optional 依赖。
 *
 * @param {{requires:string[], optional:string[]}} wants
 * @param {{capabilities:Set<string>|string[], services:Set<string>|string[]}} host
 * @returns {{loaded:boolean, degraded:boolean, missingRequired:string[], missingOptional:string[]}}
 */
export function negotiate(wants, host) {
  const hostCaps = toSet(host.capabilities);
  const hostSvc = toSet(host.services);
  const hostPlugins = toSet(host.plugins);

  /**
   * 依赖是否满足。三种语义要分清：
   *   service:<name>  → 查服务表
   *   plugin:<id>     → 查已加载的插件 id
   *   <裸名>          → 先当能力查，再当插件 id 查（兼容存量插件裸写 "soul-swarm"）
   *
   * ★ 为什么加 plugin: 和裸名兜底：agent-committee 的 requires 就是 ["soul-swarm"]，
   *   不带前缀。原实现把它当能力名查能力表，永远查不到，导致明明 soul-swarm 已激活
   *   却报 PLUGIN_DEP_MISSING。HPA 契约缺少「依赖某个插件」这个语义，这里补上。
   */
  const satisfied = (dep) => {
    const s = String(dep);
    if (s.startsWith('service:')) return hostSvc.has(s.slice(8));
    if (s.startsWith('plugin:')) return hostPlugins.has(s.slice(7));
    if (s.startsWith('tool:')) return hostCaps.has('tool');
    if (s.startsWith('route:')) return hostCaps.has('route');
    return hostCaps.has(s) || hostPlugins.has(s);
  };

  const req = toStrArray(wants.requires);
  const opt = toStrArray(wants.optional);

  const missingRequired = req.filter((d) => !satisfied(d));
  const missingOptional = opt.filter((d) => !satisfied(d));

  return {
    loaded: missingRequired.length === 0,
    degraded: missingRequired.length === 0 && missingOptional.length > 0,
    missingRequired,
    missingOptional,
  };
}

// ─────────────────────────────────────────────
// 内部工具
// ─────────────────────────────────────────────

function toStrArray(v) {
  if (!Array.isArray(v)) return [];
  return v.filter((x) => typeof x === 'string' && x.trim()).map((x) => x.trim());
}

function toSet(v) {
  if (v instanceof Set) return v;
  if (Array.isArray(v)) return new Set(v);
  return new Set();
}

