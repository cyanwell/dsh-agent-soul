// src/notify/index.mjs —— 提示音的总装：按数据目录建一个服务，并把它挂到挂钩口上。
//
// ★ installNotify() 幂等：同一个 dataDir 只建一次。内核启动时 core-entry 调一次（挂钩从这一刻起生效），
//   HTTP 路由第一次被访问时也会调（单独用 createServer 起服务的测试 / 工具同样能用）。
// ★ 建服务很轻：只读一下 settings.json，不起子进程、不碰网络、不扫缓存目录（都是用到时才做）。

import path from 'node:path';
import { appRoot } from '../config.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { createNotifyService } from './service.mjs';
import { setNotifyService, getNotifyService } from './hooks.mjs';

const services = new Map();   // 解析后的 dataDir → 服务

function dataDirOf(config) {
  const d = config && typeof config.dataDir === 'string' && config.dataDir.trim()
    ? config.dataDir
    : path.join(appRoot(), 'data');
  return path.resolve(d);
}

/**
 * @param {object} o
 * @param {object} o.config   内核配置（用 dataDir / quiet）
 * @param {...any} overrides  传给 createNotifyService 的注入项（测试用：keyStore / localTts / apiFetch / now …）
 */
export function installNotify({ config, ...overrides } = {}) {
  const dataDir = dataDirOf(config);
  let svc = services.get(dataDir);
  if (!svc) {
    const quiet = Boolean(config && config.quiet);
    svc = createNotifyService({
      dataDir,
      root: appRoot(),
      readonly: readonlyEnabled(),
      log: quiet ? () => {} : (m) => { try { console.log('  [提示音] ' + m); } catch { /* ignore */ } },
      ...overrides,
    });
    services.set(dataDir, svc);
    setNotifyService(svc);
  }
  return svc;
}

/** 拆掉某个数据目录上的服务（测试收尾用）。 */
export async function uninstallNotify(config) {
  const dataDir = dataDirOf(config);
  const svc = services.get(dataDir);
  if (!svc) return;
  services.delete(dataDir);
  if (getNotifyService() === svc) setNotifyService(null);
  await svc.dispose();
}

export { getNotifyService, setNotifyService } from './hooks.mjs';
