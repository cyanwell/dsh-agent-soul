/**
 * HPA 契约常量 —— 零 I/O、零 import、无全局状态（HPA §4.2）
 *
 * 从 contract.mjs 拆出来，一是守 §9.1 每文件 400 行，
 * 二是让"改常量"和"改校验逻辑"变成两件互不牵动的事。
 * 常量文件与函数文件都满足契约层硬约束：纯数据 / 纯函数，可单独单测。
 */

/** 插件 id 规范：小写字母/数字开头，可含 - 和 _，1~64 字符 */
export const PLUGIN_ID_RE = /^[a-z0-9][a-z0-9_-]{0,63}$/;

/** 已知能力集合（标准命名空间） */
export const KNOWN_CAPABILITIES = Object.freeze([
  'tool',        // 注册 AI 可调工具
  'route',       // 注册 HTTP 路由
  'mcp',         // 注册 MCP 工具
  'service',     // 提供可被注入的服务
  'event',       // 订阅/发布事件
  'timer',       // 使用托管定时器
  'storage',     // 使用插件专属存储
  'adapter',     // 适配器插件（特殊）
  'ui.notification',
  'ui.status',
  'ui.settings-schema',
  'ui_block',    // 注册声明式原生 UI 原语块
]);

/** 组织命名空间前缀（宿主扩展能力，不保证跨宿主） */
export const ORG_NS_PREFIX = 'org:';

/**
 * 能力名别名 —— 兼容历史写法
 *
 * ★ 为什么需要：存量插件（soul-swarm / agent-committee / dejavu）声明的是复数
 *   `routes` / `services` / `events`，而标准能力是单数。直接判未知会让它们全部
 *   CAPABILITY_DENIED —— 但插件本身没问题，只是命名习惯不同。
 *   这里做一次归一化，不改插件代码。
 */
export const CAPABILITY_ALIASES = Object.freeze({
  tools: 'tool',
  routes: 'route',
  services: 'service',
  events: 'event',
  timers: 'timer',
  storages: 'storage',
  adapters: 'adapter',
});

/** 契约版本 */
export const HPA_VERSION = '1.0';

/**
 * 宿主支持的契约代次白名单（HPA §4.4）。
 * 精确匹配，不做 semver 区间——形状变化即破坏性变更，不存在"向后兼容的 1.0.1"。
 */
export const SUPPORTED_SPC = Object.freeze(['1.0']);
export const CURRENT_SPC = HPA_VERSION;

/** 已知隔离级别 */
export const ISOLATION_LEVELS = Object.freeze(['inline', 'worker', 'process']);

/** 默认配额 */
export const DEFAULT_QUOTA = Object.freeze({
  maxTools: 50,
  maxRoutes: 20,
  maxStorageBytes: 10 * 1024 * 1024,
  maxIntervalMs: 100,
  maxCallTimeoutMs: 120000,
});

/**
 * 错误码分层（HPA §9.3）
 *
 * 四层各管一段，最后合并成一个 ERROR_CODES 对外只暴露**一处真相**：
 *   ① PLUGIN_*   契约层：装载 / 声明 / 配额 / 契约版本
 *   ② REGISTRY  注册表层：查不到、状态迁移非法
 *   ③ SANDBOX_* 沙箱层：跨隔离边界的失败
 *   ④ GATEWAY   网关层：外部调用闸门（限流 / 鉴权 / 路由）
 *
 * ★ 值全部保持大写+下划线且**只增不改**——改名等于破坏调用方契约。
 */
export const PLUGIN_ERROR_CODES = Object.freeze({
  PLUGIN_ID_INVALID: 'PLUGIN_ID_INVALID',
  PLUGIN_ID_DUPLICATE: 'PLUGIN_ID_DUPLICATE',
  PLUGIN_ACTIVATE_FAILED: 'PLUGIN_ACTIVATE_FAILED',
  PLUGIN_ACTIVATE_TIMEOUT: 'PLUGIN_ACTIVATE_TIMEOUT',
  PLUGIN_DEP_MISSING: 'PLUGIN_DEP_MISSING',
  CAPABILITY_DENIED: 'CAPABILITY_DENIED',
  CAPABILITY_UNDECLARED: 'CAPABILITY_UNDECLARED',
  CAPABILITY_UNUSED: 'CAPABILITY_UNUSED',
  NAMESPACE_INVALID: 'NAMESPACE_INVALID',
  DTO_IMPURE: 'DTO_IMPURE',
  QUOTA_EXCEEDED: 'QUOTA_EXCEEDED',
  CIRCUIT_OPEN: 'CIRCUIT_OPEN',
  CONFIG_INVALID: 'CONFIG_INVALID',
  SERVICE_DUPLICATE: 'SERVICE_DUPLICATE',
  SERVICE_UNAVAILABLE: 'SERVICE_UNAVAILABLE',
  ADAPTER_NO_MATCH: 'ADAPTER_NO_MATCH',
  ADAPTER_PARTIAL: 'ADAPTER_PARTIAL',
  SPC_VERSION_UNSUPPORTED: 'SPC_VERSION_UNSUPPORTED',
  UI_LAYER4_UNSUPPORTED: 'UI_LAYER4_UNSUPPORTED',
  TOOL_NOT_FOUND: 'TOOL_NOT_FOUND',
  TOOL_EXEC_FAILED: 'TOOL_EXEC_FAILED',
});

/** 注册表层：注册表自己抛的码（不是插件写错，是查询/迁移不成立） */
export const REGISTRY_ERROR_CODES = Object.freeze({
  NOT_FOUND: 'NOT_FOUND',
  INVALID_TRANSITION: 'INVALID_TRANSITION',
});

/** 沙箱层：跨隔离边界的失败（worker / 子进程） */
export const SANDBOX_ERROR_CODES = Object.freeze({
  SANDBOX_START_FAILED: 'SANDBOX_START_FAILED',
  SANDBOX_TIMEOUT: 'SANDBOX_TIMEOUT',
  SANDBOX_CRASHED: 'SANDBOX_CRASHED',
  SANDBOX_OP_FAILED: 'SANDBOX_OP_FAILED',
  SANDBOX_TERMINATED: 'SANDBOX_TERMINATED',
});

/** 网关层：外部调用的闸门（限流 / 鉴权 / 路由） */
export const GATEWAY_ERROR_CODES = Object.freeze({
  RATE_LIMITED: 'RATE_LIMITED',
  AUTH_DENIED: 'AUTH_DENIED',
  AUTH_FAILED: 'AUTH_FAILED',
  ROUTE_NOT_FOUND: 'ROUTE_NOT_FOUND',
  ROUTE_NO_HANDLER: 'ROUTE_NO_HANDLER',
});

/** 合并视图：所有层的码都从这里取，禁止别处再写字面量 */
export const ERROR_CODES = Object.freeze({
  ...PLUGIN_ERROR_CODES,
  ...REGISTRY_ERROR_CODES,
  ...SANDBOX_ERROR_CODES,
  ...GATEWAY_ERROR_CODES,
});
