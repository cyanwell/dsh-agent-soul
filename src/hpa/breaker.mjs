/**
 * 熔断器与超时包装（HPA §5.2）
 *
 * 从 host.mjs 拆出来，一是守住 §9.1 每文件 400 行，二是熔断参数本来就该独立可配：
 * BREAKER 的三个数**都是初值，不是实测值**，上线后必须按真实数据调。
 */

/** 熔断参数（初值，非实测） */
export const BREAKER = Object.freeze({
  threshold: 5,        // 连续失败几次 → 熔断
  cooldownMs: 60000,   // 打开后冷却多久
  callTimeoutMs: 30000,// 单次调用超时
});

/** 单插件熔断器 */
export class Breaker {
  constructor(cfg) {
    this.cfg = cfg;
    this.failures = 0;
    this.openedAt = null;
  }

  recordSuccess() {
    this.failures = 0;
  }

  recordFailure(at) {
    this.failures += 1;
    if (this.failures >= this.cfg.threshold && !this.openedAt) this.openedAt = at;
  }

  isOpen(at) {
    if (!this.openedAt) return false;
    if (at - this.openedAt > this.cfg.cooldownMs) {
      this.openedAt = null;
      this.failures = 0;
      return false;
    }
    return true;
  }

  snapshot(at) {
    return { failures: this.failures, openedAt: this.openedAt, open: this.isOpen(at) };
  }
}

/** 超时包装：超时 = reject，不让宿主被挂死；promise 落定后立刻 clearTimeout，默认保持事件循环活跃以免 await 被提前取消 */
export function withTimeout(promise, ms, label, opts = {}) {
  return new Promise((resolve, reject) => {
    let settled = false;
    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      const e = new Error(`${label} 超时（${ms}ms）`);
      e.hpaCode = 'TIMEOUT';
      reject(e);
    }, ms);
    if (opts && opts.unref === true && timer.unref) timer.unref();

    promise.then(
      (v) => { if (settled) return; settled = true; clearTimeout(timer); resolve(v); },
      (e) => { if (settled) return; settled = true; clearTimeout(timer); reject(e); }
    );
  });
}
