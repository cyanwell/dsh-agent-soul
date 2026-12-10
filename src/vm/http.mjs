/**
 * Soul VM HTTP 路由处理器（/api/vms/*）
 * 独立模块，供 src/web/server.mjs 一行挂载，零侵入。
 */

import { SoulVmManager } from './manager.mjs';

const _managers = new Map();

export function getSoulVmManager(dataDir) {
  const key = String(dataDir || '');
  if (!_managers.has(key)) {
    _managers.set(key, new SoulVmManager({ dataDir: key }));
  }
  return _managers.get(key);
}

/**
 * 尝试处理 /api/vms/* 路由；若不匹配返回 false，已处理返回 true。
 */
export async function handleVmHttp(req, res, { pathname, dataDir, readBody, json }) {
  if (!pathname || (pathname !== '/api/vms' && !pathname.startsWith('/api/vms/'))) {
    return false;
  }
  const mgr = getSoulVmManager(dataDir);

  try {
    // 1. 环境与引擎状态探测
    if (pathname === '/api/vms/env' && req.method === 'GET') {
      return json(res, 200, { ok: true, env: mgr.probeEnvironment(), engineInstall: mgr.getEngineInstallStatus() }), true;
    }

    // 1.5 QEMU 引擎按需下载与进度查询（独立分发，不随主程序打包）
    if (pathname === '/api/vms/engine/progress' && req.method === 'GET') {
      return json(res, 200, { ok: true, status: mgr.getEngineInstallStatus() }), true;
    }
    if (pathname === '/api/vms/engine/install' && req.method === 'POST') {
      const body = await readBody(req);
      return json(res, 200, mgr.startEngineInstall(body || {})), true;
    }

    // 2. 自定义默认存储目录
    if (pathname === '/api/vms/settings' && req.method === 'POST') {
      const body = await readBody(req);
      const settings = mgr.setStorageRoot(body && body.storageRoot);
      return json(res, 200, { ok: true, settings }), true;
    }

    // 3. 虚拟机列表
    if (pathname === '/api/vms' && req.method === 'GET') {
      return json(res, 200, { ok: true, vms: mgr.listVms(), settings: mgr.getSettings() }), true;
    }

    // 4. 新建虚拟机
    if (pathname === '/api/vms' && req.method === 'POST') {
      const body = await readBody(req);
      const vm = mgr.createVm(body || {});
      return json(res, 201, { ok: true, vm }), true;
    }

    // 5. 单台 VM 操作：/api/vms/:id[/:action]
    const segs = pathname.slice('/api/vms/'.length).split('/').filter(Boolean);
    const id = decodeURIComponent(segs[0] || '');
    const action = segs[1] || '';

    if (id && !action) {
      if (req.method === 'GET') {
        const vm = mgr.getVm(id);
        return json(res, vm ? 200 : 404, vm ? { ok: true, vm } : { ok: false, error: '虚拟机不存在' }), true;
      }
      if (req.method === 'PATCH' || req.method === 'PUT') {
        const body = await readBody(req);
        const vm = mgr.updateVm(id, body || {});
        return json(res, 200, { ok: true, vm }), true;
      }
      if (req.method === 'DELETE') {
        const r = mgr.deleteVm(id);
        return json(res, r.ok ? 200 : 404, r), true;
      }
    }

    if (id && action === 'start' && req.method === 'POST') {
      const body = await readBody(req);
      const r = mgr.startVm(id, body || {});
      return json(res, r.ok ? 200 : 400, r), true;
    }

    if (id && action === 'stop' && req.method === 'POST') {
      const r = mgr.stopVm(id);
      return json(res, 200, r), true;
    }

    if (id && action === 'snapshots' && req.method === 'POST') {
      const body = await readBody(req);
      const r = mgr.createSnapshot(id, body && body.name);
      return json(res, r.ok ? 200 : 400, r), true;
    }

    if (id && action === 'restore' && req.method === 'POST') {
      const body = await readBody(req);
      const r = mgr.restoreSnapshot(id, body && body.name);
      return json(res, r.ok ? 200 : 400, r), true;
    }

    return json(res, 404, { ok: false, error: '未知 Soul VM 接口' }), true;
  } catch (err) {
    return json(res, 400, { ok: false, error: String((err && err.message) || err) }), true;
  }
}
