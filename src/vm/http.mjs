/**
 * Soul VM HTTP 路由处理器（/api/vms/*）
 * 独立模块，供 src/web/server.mjs 一行挂载，零侵入。
 */

import fs from 'node:fs';
import { SoulVmManager } from './manager.mjs';

const _managers = new Map();

export function getSoulVmManager(dataDir) {
  const key = String(dataDir || '');
  if (!_managers.has(key)) {
    _managers.set(key, new SoulVmManager({ dataDir: key }));
  }
  return _managers.get(key);
}

/** 清理全部已实例化的 SoulVmManager 及其运行中 QEMU 子进程（供 Core 优雅退出调用）。 */
export function disposeAllVmManagers() {
  let disposedManagers = 0;
  let stoppedVms = 0;
  for (const mgr of _managers.values()) {
    disposedManagers += 1;
    try {
      const r = typeof mgr.stopAll === 'function' ? mgr.stopAll() : null;
      if (r && typeof r.stoppedCount === 'number') stoppedVms += r.stoppedCount;
    } catch { /* ignore */ }
  }
  _managers.clear();
  return { ok: true, disposedManagers, stoppedVms };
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
      const r = mgr.startEngineInstall(body || {});
      return json(res, r.ok ? 200 : 400, r), true;
    }
    if (pathname === '/api/vms/engine/import' && req.method === 'POST') {
      const body = await readBody(req);
      const r = mgr.importLocalEngine(body && body.path, {
        overwrite: !!(body && body.overwrite),
        sha256: body && body.sha256,
      });
      return json(res, r.ok ? 200 : (r.code === 'ENGINE_NAME_CONFLICT' ? 409 : 400), r), true;
    }
    if (pathname === '/api/vms/engine/select' && req.method === 'POST') {
      const body = await readBody(req);
      const r = mgr.selectActiveEngine(body && body.name);
      return json(res, r.ok ? 200 : 400, r), true;
    }
    if (pathname === '/api/vms/engine/remove' && req.method === 'POST') {
      const body = await readBody(req);
      const r = mgr.removeEngine(body && body.name);
      return json(res, r.ok ? 200 : 400, r), true;
    }
    if (pathname === '/api/vms/iso/save' && req.method === 'POST') {
      const body = await readBody(req);
      const r = mgr.saveIsoEntry(body && body.path, { overwrite: !!(body && body.overwrite) });
      return json(res, r.ok ? 200 : (r.code === 'ISO_NAME_CONFLICT' ? 409 : 400), r), true;
    }
    if (pathname === '/api/vms/iso/remove' && req.method === 'POST') {
      const body = await readBody(req);
      const r = mgr.removeIsoEntry(body && body.path);
      return json(res, r.ok ? 200 : 400, r), true;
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

    if (id && action === 'focus' && req.method === 'POST') {
      const r = mgr.focusVmWindow(id);
      return json(res, r.ok ? 200 : 400, r), true;
    }

    if (id && action === 'screen.png' && req.method === 'GET') {
      const r = await mgr.screenshotVm(id);
      if (!r.ok || !r.path || !fs.existsSync(r.path)) {
        return json(res, 400, r), true;
      }
      const pngBuf = fs.readFileSync(r.path);
      res.writeHead(200, {
        'Content-Type': 'image/png',
        'Content-Length': pngBuf.length,
        'Cache-Control': 'no-store',
        'X-VM-Width': String(r.width || 0),
        'X-VM-Height': String(r.height || 0),
      });
      res.end(pngBuf);
      return true;
    }

    if (id && action === 'mouse' && req.method === 'POST') {
      const body = await readBody(req);
      const nx = Number((body && body.x) ?? 0.5);
      const ny = Number((body && body.y) ?? 0.5);
      const act = String((body && body.action) || 'click');
      const { width, height } = mgr.getLastScreenSize(id);
      const isPixel = nx > 1 || ny > 1;
      const rx = isPixel ? (nx / Math.max(1, width)) : nx;
      const ry = isPixel ? (ny / Math.max(1, height)) : ny;
      const ax = Math.max(0, Math.min(32767, Math.round(rx * 32767)));
      const ay = Math.max(0, Math.min(32767, Math.round(ry * 32767)));
      const mRes = await mgr.qmpCommand(id, 'input-send-event', {
        events: [
          { type: 'abs', data: { axis: 'x', value: ax } },
          { type: 'abs', data: { axis: 'y', value: ay } },
        ],
      });
      if (!mRes.ok || act === 'move') return json(res, mRes.ok ? 200 : 400, mRes), true;
      const btn = act === 'right_click' ? 'right' : 'left';
      const clickOnce = async () => {
        await mgr.qmpCommand(id, 'input-send-event', { events: [{ type: 'btn', data: { down: true, button: btn } }] });
        return mgr.qmpCommand(id, 'input-send-event', { events: [{ type: 'btn', data: { down: false, button: btn } }] });
      };
      const r1 = await clickOnce();
      const rFinal = act === 'double_click' ? await clickOnce() : r1;
      return json(res, rFinal.ok ? 200 : 400, rFinal), true;
    }

    if (id && action === 'key' && req.method === 'POST') {
      const body = await readBody(req);
      const keys = (Array.isArray(body && body.keys) ? body.keys : [body && body.keys]).filter(Boolean);
      const keyList = keys.map((k) => ({ type: 'qcode', data: String(k) }));
      const r = await mgr.qmpCommand(id, 'send-key', { keys: keyList });
      return json(res, r.ok ? 200 : 400, r), true;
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
