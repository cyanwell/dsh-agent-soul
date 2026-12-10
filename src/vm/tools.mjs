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
      description: '启动指定 ID 的 Soul VM 虚拟机',
      digest: { kind: 'json', foldPolicy: 'never', targetArgs: ['id'] },
      handler: async ({ id, headless = false } = {}) => mgr.startVm(id, { headless }),
    },
    {
      name: 'vm_stop',
      description: '关闭指定 ID 的 Soul VM 虚拟机',
      digest: { kind: 'json', foldPolicy: 'never', targetArgs: ['id'] },
      handler: async ({ id } = {}) => mgr.stopVm(id),
    },
    {
      name: 'vm_snapshot',
      description: '为指定虚拟机创建 qcow2 保护快照（高危操作前调用）',
      digest: { kind: 'json', foldPolicy: 'never', targetArgs: ['id', 'name'] },
      handler: async ({ id, name } = {}) => mgr.createSnapshot(id, name),
    },
    {
      name: 'vm_restore',
      description: '将指定虚拟机瞬间回滚到已保存的快照状态',
      digest: { kind: 'json', foldPolicy: 'never', targetArgs: ['id', 'name'] },
      handler: async ({ id, name } = {}) => mgr.restoreSnapshot(id, name),
    },
  ];
}
