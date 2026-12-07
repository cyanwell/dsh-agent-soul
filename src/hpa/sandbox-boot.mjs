/**
 * 沙箱激活流程（从 host.mjs 拆出，守 §9.1 每文件 400 行）
 *
 * 从 host 的视角看，这里只做一件事：把"某个插件按 worker/process 档位启动"这段
 * 流程搬出去，host 仍然负责状态机与事件，这里负责隔离环境的具体开合。
 */

import { ERROR_CODES, makeError, validateConfig } from './contract.mjs';
import { withTimeout } from './breaker.mjs';

/**
 * 在 worker / 子进程里激活插件。
 * 插件代码与 handler 都留在沙箱内，宿主这边只拿到 RPC 调用器。
 *
 * @param {object} host Host 实例（需要 sandboxFactory / registry / ctx / _sandboxes / now / logger / bus / activateTimeoutMs / _settle）
 * @param {object} rec 注册表记录
 * @param {object} desc 归一化描述符
 * @param {string} entry 插件入口文件（绝对路径）
 * @param {Array} warnings 收集警告的数组（就地追加）
 */
export async function activateInSandbox(host, rec, desc, entry, warnings) {
  const id = rec.id;
  host.registry.markActivating(id, host.now());

  const cfg = validateConfig(
    desc ? desc.config : null,
    (desc && desc.meta && desc.meta.userConfig) || {}
  );

  try {
    const sandbox = host.sandboxFactory(rec.isolation, {
      pluginId: id,
      entry,
      timeoutMs: host.activateTimeoutMs,
      onRegister: (kind, def) => host.ctx.registerFromSandbox(id, kind, def),
      onLog: (args) => host.logger(id, ...args),
    });
    if (!sandbox) throw new Error('sandboxFactory 没有返回沙箱对象');

    host._sandboxes.set(id, sandbox);
    await sandbox.start();
    await sandbox.load();
    await withTimeout(
      Promise.resolve(sandbox.activate(cfg.value)),
      host.activateTimeoutMs,
      `插件 ${id} 沙箱 activate`
    );
  } catch (e) {
    const sb = host._sandboxes.get(id);
    if (sb) {
      try { await sb.terminate(); } catch { /* 忽略 */ }
      host._sandboxes.delete(id);
    }
    host.ctx.dropResources(id);

    const code = e && e.hpaCode && e.hpaCode !== 'TIMEOUT'
      ? e.hpaCode
      : e && e.hpaCode === 'TIMEOUT'
        ? ERROR_CODES.PLUGIN_ACTIVATE_TIMEOUT
        : ERROR_CODES.PLUGIN_ACTIVATE_FAILED;
    host.registry.markFailed(id, { code, message: String((e && e.message) || e) }, host.now());
    host.bus.emit('plugin:failed', { pluginId: id, code, message: String((e && e.message) || e) });
    return makeError(code, `插件 ${id} 在沙箱里激活失败：${(e && e.message) || e}`, id);
  }

  const result = host._settle(id, rec, false, warnings);
  return { ...result, isolation: rec.isolation };
}
