// src/notify/hooks.mjs —— 提示音的「挂钩口」：别的模块只认这几个函数，不认提示音的实现。
//
// ★ 为什么单独一个零依赖的小文件：
//   挂钩点在 Harness（harness/session-runtime.mjs）和 ask_user（tools/ask.mjs）里，
//   那两处只该多出一两行；而且它们的单测**不该因为这一两行就拉起提示音的整套实现**
//   （PowerShell、缓存目录、事件流）。所以这里只放一个引用：
//   内核启动时 installNotify() 把服务挂进来；没挂 = 什么都不做。
// ★ 这几个函数都不抛错、不等结果：提示音坏了不许把回合或工具调用带下去。

let active = null;

/** 挂上 / 摘下当前的提示音服务（installNotify 用；测试也用它换成假的）。 */
export function setNotifyService(svc) {
  active = svc || null;
}

export function getNotifyService() {
  return active;
}

function fire(method, info) {
  const svc = active;
  if (!svc || typeof svc[method] !== 'function') return;
  try {
    const r = svc[method](info);
    if (r && typeof r.catch === 'function') r.catch(() => {});
  } catch { /* 提示音出错不许影响调用方 */ }
}

/** 「需要用户操作」的时刻（例如 ask_user 把问题登记好了）。 */
export function notifyAttention(info) {
  fire('attention', info);
}

/** 一个 Harness 回合结束了（正常结束 / 停下待处理 / 出错都走这里，由服务自己分类）。 */
export function notifyTurnEnd(info) {
  fire('turnEnded', info);
}

/**
 * 给 HarnessRuntime.runTurn 套一层：回合结束后通知一次，结果原样返回。
 *
 * ★ 为什么套在对外导出的 runTurn 上，而不是写进 runTurn 里面：
 *   spawnSubtask 在运行态内部直接调用的是没套的那个 —— 子任务回合天然不响，
 *   只有 /api/turn、联邦投递这类「对外」回合才会触发提示。少一个判断，也少改别人的函数体。
 * ★ runTurn 抛错（参数不对 / 没绑 loop）时原样抛出，不通知：那不是一个回合。
 */
export function withTurnNotify(runTurn) {
  if (typeof runTurn !== 'function' || runTurn.__notifyWrapped) return runTurn;
  const wrapped = async function runTurnWithNotify(sessionId, input, opts) {
    const startedAt = Date.now();
    const result = await runTurn(sessionId, input, opts);
    notifyTurnEnd({ sessionId, startedAt, endedAt: Date.now(), opts: opts || null, result });
    return result;
  };
  Object.defineProperty(wrapped, '__notifyWrapped', { value: true });
  return wrapped;
}
