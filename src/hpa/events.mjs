/**
 * HPA 事件总线（HPA §5.4，v1.2 增补）
 *
 * 解决的问题：旧 host 的 `ctx.on('plugin:*', fn)` 在 HPA 里此前是**空壳**
 * （legacy 桥只打一行"暂未接线"日志）。而 `soul-echo-telemetry` 这类插件
 * 正是靠订阅插件生命周期事件来做遥测的 —— 不接线等于功能缺一块。
 *
 * 设计取舍：
 *   · 订阅也属于 activation scope：插件 deactivate 时自动摘掉（不变量 ③）
 *   · 事件名支持简单通配：`plugin:*`、`*`、`cache:hit*`
 *   · payload 必须是纯数据（不变量 ②）——跨插件传对象引用等于开后门
 */

/** 事件 → 是否匹配模式（`*` 通配任意串） */
export function matchesPattern(pattern, eventName) {
  const p = String(pattern);
  const e = String(eventName);
  if (p === '*') return true;
  if (!p.includes('*')) return p === e;

  const re = new RegExp('^' + p.split('*').map((seg) => seg.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('.*') + '$');
  return re.test(e);
}

/** 只允许纯数据过边界 */
function assertPure(value, path = 'payload', depth = 0) {
  if (depth > 6 || value === null) return;
  const t = typeof value;
  if (t === 'string' || t === 'number' || t === 'boolean' || t === 'undefined') return;
  if (t === 'function' || t === 'symbol' || t === 'bigint') {
    throw Object.assign(new Error(`${path} 是 ${t}，事件必须传纯数据`), { hpaCode: 'DTO_IMPURE' });
  }
  if (Array.isArray(value)) {
    value.forEach((v, i) => assertPure(v, `${path}[${i}]`, depth + 1));
    return;
  }
  if (t === 'object') {
    const proto = Object.getPrototypeOf(value);
    if (proto !== Object.prototype && proto !== null) {
      throw Object.assign(new Error(`${path} 是类实例，事件必须传纯数据`), { hpaCode: 'DTO_IMPURE' });
    }
    for (const [k, v] of Object.entries(value)) assertPure(v, `${path}.${k}`, depth + 1);
  }
}

export function createEventBus({ logger = () => {} } = {}) {
  /** @type {Array<{pattern:string, fn:Function, pluginId:string|null}>} */
  let subs = [];

  /** 订阅。返回 dispose 函数（幂等） */
  function on(pattern, fn, pluginId = null) {
    if (typeof fn !== 'function') throw new TypeError('on(pattern, fn) 需要回调函数');
    const entry = { pattern: String(pattern), fn, pluginId };
    subs.push(entry);

    let off = false;
    return function dispose() {
      if (off) return;
      off = true;
      subs = subs.filter((s) => s !== entry);
    };
  }

  /** 按插件清空订阅（deactivate 时调用） */
  function clearPlugin(pluginId) {
    const before = subs.length;
    subs = subs.filter((s) => s.pluginId !== pluginId);
    return before - subs.length;
  }

  /**
   * 发事件。永不抛：单个订阅者抛错只影响它自己。
   * @returns {{matched:number, delivered:number, errors:Array<{pluginId:string|null,message:string}>}}
   */
  function emit(eventName, payload = {}) {
    const name = String(eventName);
    let matched = 0;
    let delivered = 0;
    const errors = [];

    try {
      assertPure(payload);
    } catch (e) {
      return { matched: 0, delivered: 0, errors: [{ pluginId: null, message: String((e && e.message) || e) }] };
    }

    // 拷贝一份，避免回调里退订导致遍历错乱
    for (const sub of [...subs]) {
      if (!matchesPattern(sub.pattern, name)) continue;
      matched += 1;
      try {
        // 每个订阅者拿到独立副本，防止互相改
        sub.fn(JSON.parse(JSON.stringify(payload)), name);
        delivered += 1;
      } catch (e) {
        const message = String((e && e.message) || e);
        errors.push({ pluginId: sub.pluginId || null, message });
        logger(`[events] 订阅者处理 ${name} 失败：${message}`);
      }
    }

    return { matched, delivered, errors };
  }

  function stats() {
    const byPlugin = {};
    for (const s of subs) {
      const key = s.pluginId || '(host)';
      byPlugin[key] = (byPlugin[key] || 0) + 1;
    }
    return { subscriptions: subs.length, byPlugin };
  }

  function clear() {
    subs = [];
  }

  return { on, emit, clearPlugin, stats, clear };
}
