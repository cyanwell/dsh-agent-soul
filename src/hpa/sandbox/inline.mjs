/**
 * inline 档位（HPA §8.2 档位 1）
 *
 * 这个文件**故意不提供沙箱对象**：inline 就是同进程直跑，由 host 直接调用插件的
 * activate。之所以留这个文件，是为了让 §9.1 的目录结构与实现一一对应，
 * 并且把"为什么这里没有隔离"写在代码里而不是靠记忆。
 *
 * 什么时候用：内置可信插件（soul-echo-telemetry 等）。
 * 什么时候不能用：任何第三方来源。inline 档位下插件崩溃会带走宿主进程。
 */

export const INLINE_PROFILE = Object.freeze({
  level: 'inline',
  isolated: false,
  serialization: false,
  crashesHost: true,
  suitableFor: '内置可信插件',
});

/** 判断某个隔离级别是否根本不需要沙箱对象 */
export function isInlineIsolation(isolation) {
  return !isolation || isolation === 'inline';
}

/** 保持接口一致：调用方拿到 null 表示"直接同进程调用" */
export function createInlineSandbox() {
  return null;
}
