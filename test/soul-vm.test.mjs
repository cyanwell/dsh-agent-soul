import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { SoulVmManager } from '../src/vm/manager.mjs';
import { handleVmHttp } from '../src/vm/http.mjs';
import { createSoulVmTools } from '../src/vm/tools.mjs';
import { validateDigestSpec } from '../src/tools/digest-protocol.mjs';

test('SoulVmManager: 默认目录落在 dataDir/vms，且支持自定义存储目录', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-vm-test-'));
  try {
    const mgr = new SoulVmManager({ dataDir: tmp });
    assert.equal(mgr.getSettings().storageRoot, path.join(tmp, 'vms'));

    const customRoot = path.join(tmp, 'custom-vms');
    const updated = mgr.setStorageRoot(customRoot);
    assert.equal(updated.storageRoot, customRoot);
    assert.equal(fs.existsSync(customRoot), true);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('SoulVmManager: 创建/更新/删除 VM 与可控网关 QEMU 参数生成', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-vm-test-'));
  try {
    const mgr = new SoulVmManager({ dataDir: tmp });
    const vm = mgr.createVm({
      id: 'alpine-box',
      name: 'Alpine 测试机',
      cores: 2,
      memoryMb: 1024,
      diskGb: 10,
      netMode: 'nat',
      isoPath: path.join(tmp, 'alpine.iso'),
      portForwards: [{ hostPort: 2222, guestPort: 22 }],
    });

    assert.equal(vm.id, 'alpine-box');
    assert.equal(vm.cores, 2);
    assert.equal(vm.memoryMb, 1024);
    assert.equal(vm.netMode, 'nat');
    assert.equal(mgr.listVms().length, 1);

    const argsNat = mgr.buildQemuArgs(vm, { accel: 'whpx', vncDisplay: 1 });
    assert.ok(argsNat.includes('q35,accel=whpx:tcg'));
    assert.ok(argsNat.includes('-cdrom'));
    assert.ok(argsNat.some((a) => a.includes('hostfwd=tcp:127.0.0.1:2222-:22')));

    const vmOffline = mgr.updateVm('alpine-box', { netMode: 'offline', isoPath: '' });
    assert.equal(vmOffline.netMode, 'offline');
    assert.equal(vmOffline.isoPath, null);
    const argsOff = mgr.buildQemuArgs(vmOffline, { accel: 'tcg', headless: true });
    assert.ok(argsOff.includes('none'));
    assert.ok(!argsOff.includes('-cdrom'));

    const del = mgr.deleteVm('alpine-box');
    assert.equal(del.ok, true);
    assert.equal(mgr.listVms().length, 0);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('Soul VM HTTP 路由与原生工具 digest 契约校验', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-vm-http-'));
  try {
    // 1. 全部 Soul 原生工具通过 digest-protocol 契约校验
    const tools = createSoulVmTools(tmp);
    assert.ok(tools.length >= 7);
    for (const t of tools) {
      validateDigestSpec(t.name, t.digest);
    }

    // 2. HTTP /api/vms/env 与 /api/vms 创建/列出
    let lastCode = 0;
    let lastBody = null;
    const json = (_res, code, body) => { lastCode = code; lastBody = body; };

    const handledEnv = await handleVmHttp(
      { method: 'GET' }, {},
      { pathname: '/api/vms/env', dataDir: tmp, readBody: async () => ({}), json }
    );
    assert.equal(handledEnv, true);
    assert.equal(lastCode, 200);
    assert.equal(lastBody.ok, true);

    const handledCreate = await handleVmHttp(
      { method: 'POST' }, {},
      { pathname: '/api/vms', dataDir: tmp, readBody: async () => ({ id: 'vm-api-1', name: 'API VM', cores: 2, memoryMb: 1024 }), json }
    );
    assert.equal(handledCreate, true);
    assert.equal(lastCode, 201);
    assert.equal(lastBody.vm.id, 'vm-api-1');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('Soul VM v1.1: Linux 默认预设与 Windows 免驱预设、QMP 后台通道及 discard=unmap 防泄漏', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-vm-v11-'));
  try {
    const mgr = new SoulVmManager({ dataDir: tmp });
    const env = mgr.probeEnvironment();
    assert.ok(env.hostFreeBytes === null || env.hostFreeBytes > 0);
    assert.equal(env.allocated.runningCount, 0);

    // Linux 预设（默认一等公民）
    const linuxVm = mgr.createVm({ id: 'linux-main', name: 'Linux Main', osPreset: 'linux' });
    const lArgs = mgr.buildQemuArgs(linuxVm, { accel: 'whpx', vncDisplay: 2, qmpPort: 4446, headless: true });
    assert.ok(lArgs.includes('virtio-scsi-pci,id=scsi0'));
    assert.ok(lArgs.some((a) => a.includes('discard=unmap,detect-zeroes=unmap')));
    assert.ok(lArgs.some((a) => a.includes('org.qemu.guest_agent.0')));
    assert.ok(lArgs.includes('tcp:127.0.0.1:4446,server,nowait'));
    assert.ok(lArgs.includes('none')); // headless -display none

    // Windows 预设（免驱 SATA + e1000e）
    const winVm = mgr.createVm({ id: 'win-aux', name: 'Win Aux', osPreset: 'windows' });
    const wArgs = mgr.buildQemuArgs(winVm, { accel: 'whpx', vncDisplay: 3, qmpPort: 4447, headless: false });
    assert.ok(wArgs.includes('ich9-ahci,id=ahci'));
    assert.ok(wArgs.includes('e1000e,netdev=net0'));
    assert.ok(wArgs.some((a) => a.includes('discard=unmap,detect-zeroes=unmap')));
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
