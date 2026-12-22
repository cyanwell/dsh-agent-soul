/**
 * Soul VM 原生工具集（供 Soul AI 自主创建、启停、快照与回滚虚拟机）
 * 全部附带合规的 digest-protocol 声明。
 */

import { getSoulVmManager } from './http.mjs';

export function createSoulVmTools(dataDir) {
  const mgr = getSoulVmManager(dataDir);
  return [
    {
      name: 'vm_env',
      description: '查看 Soul VM 宿主机虚拟化环境、WHPX 加速状态、QEMU 引擎安装情况与存储目录',
      digest: { kind: 'json', foldPolicy: 'never', targetArgs: [] },
      handler: async () => ({ ok: true, env: mgr.probeEnvironment() }),
    },
    {
      name: 'vm_list',
      description: '列出所有 Soul VM 虚拟机实例及其运行状态、资源配置与磁盘占用',
      digest: { kind: 'json', foldPolicy: 'never', targetArgs: [] },
      handler: async () => ({ ok: true, vms: mgr.listVms(), settings: mgr.getSettings() }),
    },
    {
      name: 'vm_create',
      description: '新建一台 Soul VM 虚拟机（支持自定义 ISO、核心数、内存 MB、动态磁盘上限 GB 与网络模式）',
      digest: { kind: 'json', foldPolicy: 'turn-end', targetArgs: ['name', 'isoPath'] },
      handler: async (args = {}) => ({ ok: true, vm: mgr.createVm(args) }),
    },
    {
      name: 'vm_start',
      description: '启动指定 ID 的 Soul VM 虚拟机（不传 id 时自动选首台虚拟机；headless=true 可静默后台启动）',
      digest: { kind: 'json', foldPolicy: 'never', targetArgs: ['id'] },
      handler: async ({ id, headless = false } = {}) => {
        const vmId = mgr.resolveVmId(id);
        if (!vmId) return { ok: false, error: '当前没有任何已创建的虚拟机' };
        return mgr.startVm(vmId, { headless });
      },
    },
    {
      name: 'vm_stop',
      description: '关闭指定 ID 的 Soul VM 虚拟机（不传 id 时自动选当前运行中的虚拟机）',
      digest: { kind: 'json', foldPolicy: 'never', targetArgs: ['id'] },
      handler: async ({ id } = {}) => {
        const vmId = mgr.resolveVmId(id);
        if (!vmId) return { ok: false, error: '当前没有任何已创建的虚拟机' };
        return mgr.stopVm(vmId);
      },
    },
    {
      name: 'vm_snapshot',
      description: '为指定虚拟机创建 qcow2 保护快照（高危操作前调用；不传 id 自动选首台）',
      digest: { kind: 'json', foldPolicy: 'never', targetArgs: ['id', 'name'] },
      handler: async ({ id, name } = {}) => {
        const vmId = mgr.resolveVmId(id);
        if (!vmId) return { ok: false, error: '当前没有任何已创建的虚拟机' };
        return mgr.createSnapshot(vmId, name);
      },
    },
    {
      name: 'vm_restore',
      description: '将指定虚拟机瞬间回滚到已保存的快照状态（不传 id 自动选首台）',
      digest: { kind: 'json', foldPolicy: 'never', targetArgs: ['id', 'name'] },
      handler: async ({ id, name } = {}) => {
        const vmId = mgr.resolveVmId(id);
        if (!vmId) return { ok: false, error: '当前没有任何已创建的虚拟机' };
        return mgr.restoreSnapshot(vmId, name);
      },
    },
    {
      name: 'vm_screenshot',
      description: '【操作铁律：优先使用键鼠操作图形界面，非必要绝不开终端敲命令】通过 QMP 静默截取运行中虚拟机的当前屏幕并直接转为 PNG 注入视觉上下文（不依赖可视化窗口打开；不传 id 自动锁定运行中虚拟机；返回 png 路径与 width/height 像素分辨率）',
      digest: { kind: 'json', foldPolicy: 'never', targetArgs: ['id'] },
      handler: async ({ id, path: outPath } = {}) => mgr.screenshotVm(id, outPath || null),
    },
    {
      name: 'vm_send_key',
      description: '【键鼠优先】通过 QMP 向运行中虚拟机发送键盘按键或组合键（如 ["ret"]、["ctrl","l"]、["ctrl","w"]；不传 id 自动锁定运行中虚拟机；支持静默后台）',
      digest: { kind: 'json', foldPolicy: 'never', targetArgs: ['id', 'keys'] },
      handler: async ({ id, keys = ['ret'] } = {}) => {
        const keyList = (Array.isArray(keys) ? keys : [keys]).map((k) => ({ type: 'qcode', data: String(k) }));
        return mgr.qmpCommand(id, 'send-key', { keys: keyList });
      },
    },
    {
      name: 'vm_mouse',
      description: '【键鼠优先：操作电脑、打开浏览器/软件/网页必须优先用本工具点击界面，非必要不使用命令行】通过 QMP 控制虚拟机内绝对坐标鼠标（支持 0~1 屏幕比例，也支持直接传屏幕像素坐标如 x=640,y=400 自动按当前分辨率换算；action 支持 move / click / right_click / double_click；支持静默后台无窗口运行）',
      digest: { kind: 'json', foldPolicy: 'never', targetArgs: ['id', 'x', 'y', 'action'] },
      handler: async ({ id, x = 0.5, y = 0.5, action = 'click' } = {}) => {
        const nx = Number(x);
        const ny = Number(y);
        const { width, height } = mgr.getLastScreenSize(id);
        const isPixel = nx > 1 || ny > 1;
        const rx = isPixel ? (nx / Math.max(1, width)) : nx;
        const ry = isPixel ? (ny / Math.max(1, height)) : ny;
        const ax = Math.max(0, Math.min(32767, Math.round(rx * 32767)));
        const ay = Math.max(0, Math.min(32767, Math.round(ry * 32767)));
        const moveEvents = [
          { type: 'abs', data: { axis: 'x', value: ax } },
          { type: 'abs', data: { axis: 'y', value: ay } },
        ];
        const mRes = await mgr.qmpCommand(id, 'input-send-event', { events: moveEvents });
        if (!mRes.ok || action === 'move') return mRes;
        const btn = action === 'right_click' ? 'right' : 'left';
        const clickOnce = async () => {
          await mgr.qmpCommand(id, 'input-send-event', { events: [{ type: 'btn', data: { down: true, button: btn } }] });
          return mgr.qmpCommand(id, 'input-send-event', { events: [{ type: 'btn', data: { down: false, button: btn } }] });
        };
        const r1 = await clickOnce();
        if (action === 'double_click') return clickOnce();
        return r1;
      },
    },
    {
      name: 'vm_type_text',
      description: '向运行中虚拟机连续输入 ASCII 文本（如命令或网址），可选自动按回车',
      digest: { kind: 'json', foldPolicy: 'turn-end', targetArgs: ['id', 'text'] },
      handler: async ({ id, text = '', enter = false } = {}) => {
        const mapChar = (ch) => {
          if (ch === ' ') return ['spc'];
          if (ch === '\n') return ['ret'];
          if (ch === '.') return ['dot'];
          if (ch === ',') return ['comma'];
          if (ch === '/') return ['slash'];
          if (ch === '?') return ['shift', 'slash'];
          if (ch === '-') return ['minus'];
          if (ch === '_') return ['shift', 'minus'];
          if (ch === '=') return ['equal'];
          if (ch === '+') return ['shift', 'equal'];
          if (ch === ':') return ['shift', 'semicolon'];
          if (ch === ';') return ['semicolon'];
          if (ch === '&') return ['shift', '7'];
          if (ch === '%') return ['shift', '5'];
          if (ch === '#') return ['shift', '3'];
          if (ch === '@') return ['shift', '2'];
          if (ch === '|') return ['shift', 'backslash'];
          if (ch === '"') return ['shift', 'apostrophe'];
          if (ch === "'") return ['apostrophe'];
          if (/^[a-z0-9]$/.test(ch)) return [ch];
          if (/^[A-Z]$/.test(ch)) return ['shift', ch.toLowerCase()];
          return null;
        };
        for (const ch of String(text)) {
          const keys = mapChar(ch);
          if (!keys) continue;
          const r = await mgr.qmpCommand(id, 'send-key', { keys: keys.map((k) => ({ type: 'qcode', data: k })) });
          if (!r.ok) return r;
        }
        if (enter) {
          return mgr.qmpCommand(id, 'send-key', { keys: [{ type: 'qcode', data: 'ret' }] });
        }
        return { ok: true, id, typed: String(text).length };
      },
    },
  ];
}
