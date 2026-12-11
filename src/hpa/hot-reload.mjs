/**
 * HPA 热更新与插件商店接入钩子（保持 host.mjs < 400 行）
 *
 * 职责边界：
 * - HPA 不直接耦合远程商店、下载或文件系统解包；
 * - HPA 提供原子化的 reload（停用 → 替换 → 激活 → 失败回滚）与 StoreProvider 接入契约。
 */

import { validateDescriptor, ERROR_CODES, makeError } from './contract.mjs';

/**
 * 热更新指定插件；若传入新描述符且激活失败，自动回滚到旧版本。
 * @param {import('./host.mjs').Host} host
 * @param {string} id
 * @param {object} [nextRawDescriptor]
 * @param {object} [defaults]
 */
export async function reloadPlugin(host, id, nextRawDescriptor, defaults = {}) {
  const prevDescriptor = host._descriptors.get(id);
  const rec = host.registry.get(id);
  if (!rec || !prevDescriptor) {
    return makeError(ERROR_CODES.NOT_FOUND, `插件不存在：${id}`, id);
  }

  const hasNext = nextRawDescriptor !== undefined && nextRawDescriptor !== null;
  if (hasNext) {
    const v = validateDescriptor(nextRawDescriptor);
    if (!v.ok) {
      return {
        ok: false,
        code: v.errors[0] ? v.errors[0].code : ERROR_CODES.PLUGIN_ID_INVALID,
        errors: v.errors,
      };
    }
    if (nextRawDescriptor.id !== id) {
      return makeError(
        ERROR_CODES.PLUGIN_ID_INVALID,
        `热更新插件 id 不匹配：期望 ${id}，实际 ${nextRawDescriptor.id}`,
        id
      );
    }
  }

  host.bus.emit('plugin:reloading', { pluginId: id, hasNext });
  await host.deactivate(id);

  if (hasNext) {
    host.registry.unregister(id);
    const reg = host.register(nextRawDescriptor, defaults);
    if (!reg.ok) {
      host.registry.register(prevDescriptor);
      host._descriptors.set(id, prevDescriptor);
      await host.activate(id);
      host.bus.emit('plugin:reload_failed', { pluginId: id, rolledBack: true, reason: reg.code });
      return { ok: false, id, rolledBack: true, code: reg.code, error: reg };
    }
  }

  const act = await host.activate(id);
  if (!act.ok) {
    if (hasNext) {
      await host.deactivate(id);
      host.registry.unregister(id);
      host.registry.register(prevDescriptor);
      host._descriptors.set(id, prevDescriptor);
      await host.activate(id);
    }
    host.bus.emit('plugin:reload_failed', { pluginId: id, rolledBack: hasNext, reason: act.code });
    return { ok: false, id, rolledBack: hasNext, code: act.code, error: act };
  }

  const updated = host.registry.get(id);
  host.bus.emit('plugin:reloaded', { pluginId: id, version: updated ? updated.version : null });
  return { ok: true, id, state: act.state, version: updated ? updated.version : null };
}

/**
 * 通过已注册的 StoreProvider 安装并热激活插件。
 */
export async function installWithStore(host, spec) {
  const provider = host._storeProvider;
  if (!provider || typeof provider.install !== 'function') {
    return makeError(ERROR_CODES.SERVICE_UNAVAILABLE, '未注册可用的插件商店提供者（install）');
  }
  if (typeof provider.verify === 'function') {
    const verified = await provider.verify(spec);
    if (verified && verified.ok === false) return verified;
  }
  const res = await provider.install(spec);
  if (!res || res.ok === false || !res.descriptor) {
    // ★ 契约里没有 INTERNAL_ERROR（取到的是 undefined）；商店给不出可用结果，按商店服务不可用处理
    return res && res.ok === false
      ? res
      : makeError(ERROR_CODES.SERVICE_UNAVAILABLE, '商店 install 未返回有效的 descriptor');
  }

  const reg = host.register(res.descriptor, res.defaults || {});
  if (!reg.ok) return reg;

  const act = await host.activate(reg.id);
  if (!act.ok) return act;

  host.bus.emit('plugin:installed', { pluginId: reg.id, version: res.descriptor.version || null });
  return { ok: true, id: reg.id, state: act.state };
}

/**
 * 通过已注册的 StoreProvider 升级并热更新插件。
 */
export async function upgradeWithStore(host, id, spec) {
  const provider = host._storeProvider;
  if (!provider || typeof provider.upgrade !== 'function') {
    return makeError(ERROR_CODES.SERVICE_UNAVAILABLE, '未注册可用的插件商店提供者（upgrade）', id);
  }
  if (typeof provider.verify === 'function') {
    const verified = await provider.verify(spec);
    if (verified && verified.ok === false) return verified;
  }
  const res = await provider.upgrade(id, spec);
  if (!res || res.ok === false || !res.descriptor) {
    return res && res.ok === false
      ? res
      : makeError(ERROR_CODES.SERVICE_UNAVAILABLE, '商店 upgrade 未返回有效的 descriptor', id);
  }

  const rel = await reloadPlugin(host, id, res.descriptor, res.defaults || {});
  if (rel.ok) {
    host.bus.emit('plugin:upgraded', { pluginId: id, version: rel.version });
  }
  return rel;
}

/**
 * 卸载插件：先停用并从注册表移除，再通知 StoreProvider 清理磁盘/缓存。
 */
export async function uninstallWithStore(host, id, opts = {}) {
  const provider = host._storeProvider;
  if (!provider || typeof provider.uninstall !== 'function') {
    return makeError(ERROR_CODES.SERVICE_UNAVAILABLE, '未注册可用的插件商店提供者（uninstall）', id);
  }
  const unreg = await host.unregister(id);
  if (!unreg.ok) return unreg;

  const res = await provider.uninstall(id, opts);
  if (res && res.ok === false) return res;

  host.bus.emit('plugin:uninstalled', { pluginId: id });
  return { ok: true, id };
}
