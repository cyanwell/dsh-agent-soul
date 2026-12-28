/**
 * HPA Gateway —— 对外只有一个门（HPA §3.2 / §9.1 的 gateway 模块）
 *
 * 职责：
 *   · 统一暴露：工具 / 路由 / MCP 三种消费面走同一套入口
 *   · 鉴权与限流：外部调用先过闸，再进 host
 *   · 错误 humanize：错误码 → 人话（标题 + 建议 + 是否可重试）
 *
 * ★ 不做的事：不实现生命周期（host）、不存真相（registry）、不做校验（contract）
 * ★ 为什么要有它：宿主侧 UI / HTTP / MCP 三个出口如果各自实现一遍，
 *   错误文案与限流策略必然漂移 —— 收成一个门是唯一的收敛办法。
 */

import { ERROR_CODES, GATEWAY_ERROR_CODES, makeError } from './contract.mjs';

/** 错误码 → 人话（HPA §9.3 的 21 条全在册） */
export const HUMAN = Object.freeze({
  [ERROR_CODES.PLUGIN_ID_INVALID]: { title: '插件标识非法', hint: '插件 id 只能由小写字母、数字、- 和 _ 组成', retryable: false },
  [ERROR_CODES.PLUGIN_ID_DUPLICATE]: { title: '插件重复', hint: '已有同名插件在运行，先卸载或改 id', retryable: false },
  [ERROR_CODES.PLUGIN_ACTIVATE_FAILED]: { title: '插件启动失败', hint: '插件自己的代码抛错了，看日志里的堆栈', retryable: true },
  [ERROR_CODES.PLUGIN_ACTIVATE_TIMEOUT]: { title: '插件启动超时', hint: '插件启动超过 5 秒，可能卡在网络或磁盘上', retryable: true },
  [ERROR_CODES.PLUGIN_DEP_MISSING]: { title: '缺少必需依赖', hint: '这个插件要求的服务或能力当前宿主没有', retryable: false },
  [ERROR_CODES.CAPABILITY_DENIED]: { title: '能力被拒绝', hint: '插件没有声明这个能力，调用会被直接拒绝', retryable: false },
  [ERROR_CODES.CAPABILITY_UNDECLARED]: { title: '用了没声明的能力', hint: '插件注册了东西但没在 capabilities 里声明', retryable: false },
  [ERROR_CODES.CAPABILITY_UNUSED]: { title: '声明了没用上', hint: '插件声明了某能力但一个都没注册，已标记降级', retryable: false },
  [ERROR_CODES.NAMESPACE_INVALID]: { title: '命名空间非法', hint: "ns 只能是 standard 或 org:<名称>", retryable: false },
  [ERROR_CODES.DTO_IMPURE]: { title: '返回值不是纯数据', hint: '插件返回了对象实例或函数，必须换成 plain DTO', retryable: false },
  [ERROR_CODES.QUOTA_EXCEEDED]: { title: '超出配额', hint: '注册的工具/路由太多，先卸载不用的插件', retryable: false },
  [ERROR_CODES.CIRCUIT_OPEN]: { title: '插件已熔断', hint: '该插件连续失败太多次，冷却后会自动恢复', retryable: true },
  [ERROR_CODES.CONFIG_INVALID]: { title: '配置不合法', hint: '到插件的设置页按提示改正', retryable: false },
  [ERROR_CODES.SERVICE_DUPLICATE]: { title: '名字被占用', hint: '服务名或工具名已被别的插件占了', retryable: false },
  [ERROR_CODES.SERVICE_UNAVAILABLE]: { title: '提供方不可用', hint: '提供这个能力的插件当前没在运行', retryable: true },
  [ERROR_CODES.ADAPTER_NO_MATCH]: { title: '不认识的插件格式', hint: '没有适配器能转换这个来源', retryable: false },
  [ERROR_CODES.ADAPTER_PARTIAL]: { title: '只适配了一部分', hint: '部分功能没法在宿主里实现，看警告明细', retryable: false },
  [ERROR_CODES.SPC_VERSION_UNSUPPORTED]: { title: '契约版本不支持', hint: '插件按更新的契约写的，升级宿主或让作者降版本', retryable: false },
  [ERROR_CODES.UI_LAYER4_UNSUPPORTED]: { title: '界面无法移植', hint: '该界面依赖 raw DOM / 原生控件，只能在后端提供能力', retryable: false },
  [ERROR_CODES.TOOL_NOT_FOUND]: { title: '工具不存在', hint: '工具名拼错了，或提供它的插件没加载', retryable: false },
  [ERROR_CODES.TOOL_EXEC_FAILED]: { title: '工具执行失败', hint: '工具内部抛错了；连续失败会触发熔断', retryable: true },

  // ── 注册表层 ──
  [ERROR_CODES.NOT_FOUND]: { title: '没找到', hint: '插件 id 或记录不存在，可能已被卸载', retryable: false },
  [ERROR_CODES.INVALID_TRANSITION]: { title: '状态迁移非法', hint: '宿主内部状态机拒绝了这次迁移，通常是并发操作', retryable: true },

  // ── 沙箱层 ──
  [ERROR_CODES.SANDBOX_START_FAILED]: { title: '沙箱启动失败', hint: '隔离环境没起来，检查运行环境或插件入口文件', retryable: true },
  [ERROR_CODES.SANDBOX_TIMEOUT]: { title: '沙箱调用超时', hint: '插件在隔离环境里跑太久', retryable: true },
  [ERROR_CODES.SANDBOX_CRASHED]: { title: '沙箱崩溃', hint: '插件把隔离环境弄崩了；宿主未受影响，可重启该插件', retryable: true },
  [ERROR_CODES.SANDBOX_OP_FAILED]: { title: '沙箱操作失败', hint: '跨隔离边界的调用失败了，看 message 里的原因', retryable: true },
  [ERROR_CODES.SANDBOX_TERMINATED]: { title: '沙箱已关闭', hint: '该插件的隔离环境已经退出（可能是被停用）', retryable: true },

  // ── 网关层 ──
  [GATEWAY_ERROR_CODES.RATE_LIMITED]: { title: '调用过于频繁', hint: '等提示的毫秒数过去再重试', retryable: true },
  [GATEWAY_ERROR_CODES.AUTH_DENIED]: { title: '无权调用', hint: '当前身份没有这个工具/路由的权限', retryable: false },
  [GATEWAY_ERROR_CODES.AUTH_FAILED]: { title: '鉴权出错', hint: '鉴权逻辑自己抛错了，看宿主日志', retryable: true },
  [GATEWAY_ERROR_CODES.ROUTE_NOT_FOUND]: { title: '路由不存在', hint: '路径拼错了，或提供它的插件没加载', retryable: false },
  [GATEWAY_ERROR_CODES.ROUTE_NO_HANDLER]: { title: '路由没有处理器', hint: '该路由只做了登记，宿主侧还没接实现', retryable: false },
});

/** 未在册的错误码（如注册表内部的 NOT_FOUND）走这条兜底 */
const FALLBACK_HUMAN = Object.freeze({
  title: '插件系统错误',
  hint: '把错误码和时间一起反馈，可从日志定位',
  retryable: false,
});

/**
 * 把 typed error 翻成人话。永不抛异常。
 * @param {{code?:string,message?:string,pluginId?:string,detail?:object}} err
 */
export function humanizeError(err) {
  if (!err || typeof err !== 'object') {
    return { code: 'UNKNOWN', ...FALLBACK_HUMAN, message: String(err || ''), pluginId: null, detail: null };
  }
  const code = String(err.code || 'UNKNOWN');
  const base = HUMAN[code] || FALLBACK_HUMAN;
  return {
    code,
    title: base.title,
    message: String(err.message || ''),
    hint: base.hint,
    retryable: base.retryable,
    pluginId: err.pluginId || null,
    detail: err.detail || null,
  };
}

/** 滑动窗口限流器 */
class RateLimiter {
  constructor({ maxCalls, windowMs }, now) {
    this.maxCalls = Number(maxCalls) > 0 ? Number(maxCalls) : 1000;
    this.windowMs = Number(windowMs) > 0 ? Number(windowMs) : 1000;
    this.now = now;
    this.hits = [];
    this.head = 0;
  }

  /** @returns {{ok:true}|{ok:false,code:string,retryAfterMs:number}} */
  take() {
    const t = this.now();
    const from = t - this.windowMs;
    // A burst can expire in one tick. Advance the head in place instead
    // of repeatedly moving every survivor. Keep the same half-open window.
    while (this.head < this.hits.length && this.hits[this.head] <= from) this.head++;
    if (this.head === this.hits.length) {
      this.reset();
    } else if (this.head >= 64 && this.head * 2 >= this.hits.length) {
      this.hits = this.hits.slice(this.head);
      this.head = 0;
    }
    if (this.hits.length - this.head >= this.maxCalls) {
      return {
        ok: false,
        code: ERROR_CODES.RATE_LIMITED,
        retryAfterMs: Math.max(1, this.hits[this.head] + this.windowMs - t),
      };
    }
    this.hits.push(t);
    return { ok: true };
  }

  reset() {
    this.hits.length = 0;
    this.head = 0;
  }

  snapshot() {
    return { used: this.hits.length - this.head, maxCalls: this.maxCalls, windowMs: this.windowMs };
  }
}

export class Gateway {
  /**
   * @param {object} options
   * @param {import('./host.mjs').Host} options.host
   * @param {{maxCalls:number,windowMs:number}} [options.rateLimit]
   * @param {(action:{kind:string,target:string,args:any}) => {ok:boolean,code?:string,message?:string}} [options.authorize]
   * @param {() => number} [options.now]
   */
  constructor(options = {}) {
    if (!options.host) throw new Error('Gateway 需要一个 host');
    this.host = options.host;
    this.now = typeof options.now === 'function' ? options.now : () => Date.now();
    this.limiter = new RateLimiter(
      options.rateLimit || { maxCalls: 1000, windowMs: 1000 },
      this.now
    );
    this.authorize = typeof options.authorize === 'function' ? options.authorize : null;
  }

  // ───────────────────────────────────────────
  // 工具面
  // ───────────────────────────────────────────

  /** 可用工具清单（可按插件过滤） */
  listTools(filter = {}) {
    const tools = this.host.listTools();
    return filter.pluginId ? tools.filter((t) => t.pluginId === filter.pluginId) : tools;
  }

  /**
   * 调工具。返回 {ok:true,value} 或 {ok:false,code,message,human}。
   */
  async callTool(name, args = {}, opts = {}) {
    const denied = this._guard('tool', String(name), args);
    if (denied) return denied;

    const r = await this.host.invokeTool(name, args, opts);
    return r.ok ? r : { ...r, human: humanizeError(r) };
  }

  // ───────────────────────────────────────────
  // 路由面
  // ───────────────────────────────────────────

  listRoutes(filter = {}) {
    const routes = this.host.listRoutes();
    return filter.pluginId ? routes.filter((r) => r.pluginId === filter.pluginId) : routes;
  }

  /**
   * 派发一条路由。没有 handler 的路由返回 ROUTE_NO_HANDLER。
   */
  async dispatchRoute(key, payload = {}) {
    const denied = this._guard('route', String(key), payload);
    if (denied) return denied;

    const route = this.host.findRoute(key);
    if (!route) {
      return this._fail(ERROR_CODES.ROUTE_NOT_FOUND, `路由不存在：${key}`);
    }
    if (typeof route.handler !== 'function') {
      return this._fail(ERROR_CODES.ROUTE_NO_HANDLER, `路由 ${key} 只做了登记，没有可调用的 handler`, route.pluginId);
    }

    const rec = this.host.registry.get(route.pluginId);
    if (!rec || (rec.state !== 'active' && rec.state !== 'degraded')) {
      return this._fail(ERROR_CODES.SERVICE_UNAVAILABLE, `路由 ${key} 的提供方当前不可用`, route.pluginId);
    }

    try {
      const value = await Promise.resolve(route.handler(payload));
      return { ok: true, value };
    } catch (e) {
      return this._fail(ERROR_CODES.TOOL_EXEC_FAILED, `路由 ${key} 执行失败：${(e && e.message) || e}`, route.pluginId);
    }
  }

  // ───────────────────────────────────────────
  // MCP 面（同一批工具，换成 MCP 的 descriptor 形状）
  // ───────────────────────────────────────────

  listMcpTools(filter = {}) {
    return this.listTools(filter).map((t) => ({
      name: t.name,
      description: t.description || `${t.name}（来自插件 ${t.pluginId}）`,
      inputSchema: t.inputSchema || { type: 'object', properties: {} },
    }));
  }

  /** MCP 风格调用：结果包成 content 数组 */
  async callMcpTool(name, args = {}, opts = {}) {
    const r = await this.callTool(name, args, opts);
    if (!r.ok) {
      return {
        ok: false,
        isError: true,
        code: r.code,
        human: r.human,
        content: [{ type: 'text', text: `[${r.code}] ${r.human ? r.human.title : ''}：${r.message}` }],
      };
    }
    return {
      ok: true,
      content: [{ type: 'text', text: typeof r.value === 'string' ? r.value : JSON.stringify(r.value) }],
    };
  }

  // ───────────────────────────────────────────
  // 观测
  // ───────────────────────────────────────────

  snapshot() {
    return {
      ...this.host.snapshot(),
      rateLimit: this.limiter.snapshot(),
    };
  }

  resetRateLimit() {
    this.limiter.reset();
  }

  // ───────────────────────────────────────────
  // 内部
  // ───────────────────────────────────────────

  /** 限流 + 可选鉴权，任一不过就返回错误对象 */
  _guard(kind, target, args) {
    const rate = this.limiter.take();
    if (!rate.ok) {
      return {
        ...makeError(ERROR_CODES.RATE_LIMITED, `调用过于频繁，请 ${rate.retryAfterMs}ms 后重试`),
        retryAfterMs: rate.retryAfterMs,
        human: humanizeError({ code: ERROR_CODES.RATE_LIMITED, message: '调用过于频繁' }),
      };
    }
    if (this.authorize) {
      let verdict;
      try {
        verdict = this.authorize({ kind, target, args });
      } catch (e) {
        verdict = { ok: false, code: ERROR_CODES.AUTH_FAILED, message: String((e && e.message) || e) };
      }
      if (!verdict || verdict.ok !== true) {
        const code = (verdict && verdict.code) || ERROR_CODES.AUTH_DENIED;
        const message = (verdict && verdict.message) || `无权调用 ${target}`;
        return { ...makeError(code, message), human: humanizeError({ code, message }) };
      }
    }
    return null;
  }

  _fail(code, message, pluginId) {
    const err = makeError(code, message, pluginId);
    return { ...err, human: humanizeError(err) };
  }
}

export default Gateway;
