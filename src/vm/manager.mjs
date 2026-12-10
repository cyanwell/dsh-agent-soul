/**
 * Soul VM v1.1 —— AgentSoul 轻量内置虚拟机核心管理器（零外部依赖）
 *
 * v1.1 核心特性：
 * - 以 Linux 为主（virtio-scsi + discard=unmap + QGA），Windows 免驱兼容（SATA + e1000e）为辅；
 * - 静默后台常驻（Headless）：挂载本地回环 QMP 控制通道（screendump 读屏 / input-send-event 键鼠 / stop 暂停）；
 * - 可变动态存储（qcow2）+ discard=unmap 防空间泄漏 + 宿主机余量实时约束（防撑爆）；
 * - 全局多 VM 资源账本（总核数 <= 75%，总内存 <= 60%）。
 */

import fs from 'node:fs';
import os from 'node:os';
import net from 'node:net';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync, spawn } from 'node:child_process';

export const VM_NET_MODES = Object.freeze(['offline', 'nat']);
export const VM_OS_PRESETS = Object.freeze(['linux', 'windows']);

const VM_ID_RE = /^[a-z0-9][a-z0-9_-]{1,39}$/;
const MIN_HOST_FREE_BYTES = 2 * 1024 * 1024 * 1024; // 宿主机磁盘剩余红线 2GB

export class SoulVmManager {
  constructor(opts = {}) {
    if (!opts.dataDir) throw new Error('SoulVmManager requires dataDir');
    this.dataDir = path.resolve(opts.dataDir);
    this.configFile = path.join(this.dataDir, 'soul-vm.config.json');
    this.defaultStorageRoot = path.join(this.dataDir, 'vms');
    this.qemuDir = opts.qemuDir ? path.resolve(opts.qemuDir) : path.join(this.dataDir, 'runtime', 'qemu');
    this._running = new Map(); // id -> { proc, pid, vncPort, vncDisplay, qmpPort, startedAt, accel, cores, memoryMb }
    this._engineInstall = { state: 'idle', percent: 0, downloadedBytes: 0, totalBytes: 0, message: '', error: null };
  }

  /** 查询 QEMU 按需下载/安装进度 */
  getEngineInstallStatus() {
    return { ...this._engineInstall, qemu: this.resolveQemuBins() };
  }

  /** 启动按需下载并静默安装 QEMU 引擎至 <dataDir>/runtime/qemu（独立分发，不随主程序打包） */
  startEngineInstall(opts = {}) {
    if (this._engineInstall.state === 'resolving' || this._engineInstall.state === 'downloading' || this._engineInstall.state === 'installing') {
      return { ok: true, alreadyInProgress: true, status: this.getEngineInstallStatus() };
    }
    const existing = this.resolveQemuBins();
    if (existing.installed && !opts.force) {
      this._engineInstall = { state: 'done', percent: 100, downloadedBytes: 0, totalBytes: 0, message: 'QEMU 引擎已就绪', error: null };
      return { ok: true, alreadyInstalled: true, status: this.getEngineInstallStatus() };
    }

    this._engineInstall = { state: 'resolving', percent: 0, downloadedBytes: 0, totalBytes: 0, message: '正在获取官方最新 QEMU 下载地址…', error: null };

    (async () => {
      const tmpSetup = path.join(this.dataDir, 'runtime', 'qemu-setup.tmp.exe');
      try {
        fs.mkdirSync(this.qemuDir, { recursive: true });
        let url = typeof opts.url === 'string' && opts.url.trim() ? opts.url.trim() : '';
        if (!url) {
          const idxRes = await fetch('https://qemu.weilnetz.de/w64/');
          if (!idxRes.ok) throw new Error(`拉取 QEMU 列表失败: HTTP ${idxRes.status}`);
          const html = await idxRes.text();
          const matches = [...html.matchAll(/qemu-w64-setup-[0-9]{8}\.exe/g)].map((m) => m[0]);
          const latest = matches.length ? matches[matches.length - 1] : null;
          if (!latest) throw new Error('未能从官方索引解析到最新 QEMU 安装包');
          url = `https://qemu.weilnetz.de/w64/${latest}`;
        }

        this._engineInstall = { ...this._engineInstall, state: 'downloading', message: `正在下载 ${path.basename(url)}…` };
        const res = await fetch(url);
        if (!res.ok || !res.body) throw new Error(`下载失败: HTTP ${res.status}`);
        const totalBytes = Number(res.headers.get('content-length')) || 0;
        let downloadedBytes = 0;

        const out = fs.createWriteStream(tmpSetup);
        const reader = res.body.getReader();
        while (true) {
          const { done, value } = await reader.read();
          if (done) break;
          out.write(Buffer.from(value));
          downloadedBytes += value.byteLength;
          const percent = totalBytes > 0 ? Math.min(95, Math.round((downloadedBytes / totalBytes) * 95)) : 0;
          this._engineInstall = {
            state: 'downloading',
            percent,
            downloadedBytes,
            totalBytes,
            message: `正在下载 QEMU 引擎 (${(downloadedBytes / 1048576).toFixed(1)} / ${(totalBytes / 1048576).toFixed(1)} MB)…`,
            error: null,
          };
        }
        await new Promise((resolve, reject) => { out.end(() => resolve()); out.on('error', reject); });

        this._engineInstall = { ...this._engineInstall, state: 'installing', percent: 96, message: '正在静默释放 QEMU 引擎到独立运行目录…' };
        await new Promise((resolve, reject) => {
          const p = spawn(tmpSetup, ['/S', `/D=${this.qemuDir}`], { windowsHide: true, stdio: 'ignore' });
          p.once('error', reject);
          p.once('exit', (code) => (code === 0 ? resolve() : reject(new Error(`安装器退出码: ${code}`))));
        });
        try { fs.unlinkSync(tmpSetup); } catch {}

        const check = this.resolveQemuBins();
        if (!check.installed) throw new Error('释放完成但未检测到 qemu-system-x86_64.exe');
        this._engineInstall = { state: 'done', percent: 100, downloadedBytes, totalBytes, message: 'QEMU 引擎安装完成，已就绪！', error: null };
      } catch (e) {
        try { if (fs.existsSync(tmpSetup)) fs.unlinkSync(tmpSetup); } catch {}
        this._engineInstall = {
          ...this._engineInstall,
          state: 'error',
          message: `下载/安装失败：${String((e && e.message) || e)}`,
          error: String((e && e.message) || e),
        };
      }
    })();

    return { ok: true, started: true, status: this.getEngineInstallStatus() };
  }

  getSettings() {
    let custom = {};
    try {
      if (fs.existsSync(this.configFile)) custom = JSON.parse(fs.readFileSync(this.configFile, 'utf8'));
    } catch { /* ignore */ }
    const storageRoot = typeof custom.storageRoot === 'string' && custom.storageRoot.trim()
      ? path.resolve(custom.storageRoot.trim())
      : this.defaultStorageRoot;
    return { storageRoot, defaultStorageRoot: this.defaultStorageRoot, qemuDir: this.qemuDir };
  }

  setStorageRoot(nextDir) {
    const clean = typeof nextDir === 'string' && nextDir.trim() ? path.resolve(nextDir.trim()) : this.defaultStorageRoot;
    fs.mkdirSync(path.dirname(this.configFile), { recursive: true });
    fs.mkdirSync(clean, { recursive: true });
    let cur = {};
    try { if (fs.existsSync(this.configFile)) cur = JSON.parse(fs.readFileSync(this.configFile, 'utf8')); } catch {}
    cur.storageRoot = clean;
    fs.writeFileSync(this.configFile, JSON.stringify(cur, null, 2), 'utf8');
    return this.getSettings();
  }

  /** 获取存储目录所在宿主机盘符的剩余可用字节数 */
  getHostFreeBytes(targetDir) {
    try {
      const p = targetDir || this.getSettings().storageRoot;
      fs.mkdirSync(p, { recursive: true });
      const st = fs.statfsSync(p);
      return Number(st.bavail) * Number(st.bsize);
    } catch {
      return null;
    }
  }

  /** 全局多 VM 资源账本 */
  getAllocatedResources() {
    let usedCores = 0;
    let usedMemMb = 0;
    for (const r of this._running.values()) {
      usedCores += r.cores || 0;
      usedMemMb += r.memoryMb || 0;
    }
    return { runningCount: this._running.size, usedCores, usedMemMb };
  }

  resolveQemuBins() {
    const isWin = process.platform === 'win32';
    const exe = isWin ? '.exe' : '';
    const candidates = [this.qemuDir, path.join(this.qemuDir, 'qemu'), 'C:\\Program Files\\qemu'];
    for (const dir of candidates) {
      const sys = path.join(dir, `qemu-system-x86_64${exe}`);
      const img = path.join(dir, `qemu-img${exe}`);
      if (fs.existsSync(sys)) {
        return { installed: true, systemBin: sys, imgBin: fs.existsSync(img) ? img : null, dir };
      }
    }
    try {
      const cmd = isWin ? 'where' : 'which';
      const out = execFileSync(cmd, [`qemu-system-x86_64${exe}`], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
      const sys = out.split(/\r?\n/)[0]?.trim();
      if (sys && fs.existsSync(sys)) {
        const dir = path.dirname(sys);
        const img = path.join(dir, `qemu-img${exe}`);
        return { installed: true, systemBin: sys, imgBin: fs.existsSync(img) ? img : null, dir };
      }
    } catch { /* not in PATH */ }
    return { installed: false, systemBin: null, imgBin: null, dir: this.qemuDir };
  }

  probeEnvironment() {
    const cpus = os.cpus() || [];
    const totalMemMb = Math.floor(os.totalmem() / (1024 * 1024));
    const qemu = this.resolveQemuBins();
    const settings = this.getSettings();
    let whpxHint = false;
    if (process.platform === 'win32' && qemu.installed && qemu.systemBin) {
      try {
        const out = execFileSync(qemu.systemBin, ['-accel', 'help'], { encoding: 'utf8', timeout: 3000 });
        whpxHint = /\bwhpx\b/i.test(out);
      } catch { /* ignore */ }
    }
    const hostFreeBytes = this.getHostFreeBytes(settings.storageRoot);
    return {
      platform: process.platform,
      arch: process.arch,
      hostThreads: cpus.length,
      maxSafeCores: Math.max(1, Math.floor(cpus.length * 0.75)),
      totalMemMb,
      maxSafeMemMb: Math.max(512, Math.floor(totalMemMb * 0.6)),
      allocated: this.getAllocatedResources(),
      hostFreeBytes,
      minHostFreeBytes: MIN_HOST_FREE_BYTES,
      qemu,
      whpxSupported: whpxHint,
      recommendedAccel: whpxHint ? 'whpx' : 'tcg',
      storageRoot: settings.storageRoot,
      defaultStorageRoot: settings.defaultStorageRoot,
    };
  }

  listVms() {
    const { storageRoot } = this.getSettings();
    if (!fs.existsSync(storageRoot)) return [];
    const out = [];
    for (const ent of fs.readdirSync(storageRoot, { withFileTypes: true })) {
      if (!ent.isDirectory()) continue;
      const cfgPath = path.join(storageRoot, ent.name, 'vm.json');
      if (!fs.existsSync(cfgPath)) continue;
      try {
        out.push(this._attachRuntime(JSON.parse(fs.readFileSync(cfgPath, 'utf8'))));
      } catch { /* skip broken */ }
    }
    out.sort((a, b) => (b.createdAt || 0) - (a.createdAt || 0));
    return out;
  }

  getVm(id) {
    const { storageRoot } = this.getSettings();
    const cfgPath = path.join(storageRoot, id, 'vm.json');
    if (!fs.existsSync(cfgPath)) return null;
    try {
      return this._attachRuntime(JSON.parse(fs.readFileSync(cfgPath, 'utf8')));
    } catch {
      return null;
    }
  }

  createVm(spec = {}) {
    const name = String(spec.name || '').trim() || 'Soul VM';
    const rawId = String(spec.id || '').trim().toLowerCase() || `vm-${crypto.randomBytes(4).toString('hex')}`;
    if (!VM_ID_RE.test(rawId)) throw new Error(`非法虚拟机 ID：${rawId}`);

    const { storageRoot } = this.getSettings();
    const vmDir = path.join(storageRoot, rawId);
    if (fs.existsSync(path.join(vmDir, 'vm.json'))) throw new Error(`虚拟机已存在：${rawId}`);

    const env = this.probeEnvironment();
    const osPreset = VM_OS_PRESETS.includes(spec.osPreset) ? spec.osPreset : 'linux';
    const cores = Math.max(1, Math.min(env.maxSafeCores, Number(spec.cores) || 2));
    const memoryMb = Math.max(256, Math.min(env.maxSafeMemMb, Number(spec.memoryMb) || 2048));
    const diskGb = Math.max(2, Math.min(512, Number(spec.diskGb) || 20));
    const netMode = VM_NET_MODES.includes(spec.netMode) ? spec.netMode : 'nat';
    const isoPath = typeof spec.isoPath === 'string' && spec.isoPath.trim() ? path.resolve(spec.isoPath.trim()) : null;
    const portForwards = Array.isArray(spec.portForwards) ? spec.portForwards.slice(0, 16) : [];

    fs.mkdirSync(vmDir, { recursive: true });
    const diskPath = path.join(vmDir, 'disk.qcow2');

    let diskCreated = false;
    if (env.qemu.imgBin) {
      execFileSync(env.qemu.imgBin, ['create', '-f', 'qcow2', diskPath, `${diskGb}G`], { stdio: 'ignore' });
      diskCreated = true;
    }

    const cfg = {
      id: rawId,
      name,
      osPreset,
      cores,
      memoryMb,
      diskGb,
      diskPath,
      diskCreated,
      isoPath,
      netMode,
      portForwards,
      display: spec.display === 'window' ? 'window' : 'headless',
      createdAt: Date.now(),
      updatedAt: Date.now(),
    };
    fs.writeFileSync(path.join(vmDir, 'vm.json'), JSON.stringify(cfg, null, 2), 'utf8');
    return this._attachRuntime(cfg);
  }

  updateVm(id, patch = {}) {
    const cur = this.getVm(id);
    if (!cur) throw new Error(`虚拟机不存在：${id}`);
    if (this._running.has(id)) throw new Error('请先关闭虚拟机再修改硬件配置');

    const env = this.probeEnvironment();
    const next = {
      ...cur,
      name: typeof patch.name === 'string' && patch.name.trim() ? patch.name.trim() : cur.name,
      osPreset: VM_OS_PRESETS.includes(patch.osPreset) ? patch.osPreset : (cur.osPreset || 'linux'),
      cores: patch.cores !== undefined ? Math.max(1, Math.min(env.maxSafeCores, Number(patch.cores) || cur.cores)) : cur.cores,
      memoryMb: patch.memoryMb !== undefined ? Math.max(256, Math.min(env.maxSafeMemMb, Number(patch.memoryMb) || cur.memoryMb)) : cur.memoryMb,
      netMode: VM_NET_MODES.includes(patch.netMode) ? patch.netMode : cur.netMode,
      isoPath: patch.isoPath !== undefined
        ? (patch.isoPath && String(patch.isoPath).trim() ? path.resolve(String(patch.isoPath).trim()) : null)
        : cur.isoPath,
      portForwards: Array.isArray(patch.portForwards) ? patch.portForwards.slice(0, 16) : cur.portForwards,
      updatedAt: Date.now(),
    };
    delete next.running;
    delete next.pid;
    delete next.vncPort;
    delete next.qmpPort;
    delete next.diskUsedBytes;

    const { storageRoot } = this.getSettings();
    fs.writeFileSync(path.join(storageRoot, id, 'vm.json'), JSON.stringify(next, null, 2), 'utf8');
    return this._attachRuntime(next);
  }

  deleteVm(id) {
    if (this._running.has(id)) this.stopVm(id);
    const { storageRoot } = this.getSettings();
    const vmDir = path.join(storageRoot, id);
    if (!fs.existsSync(vmDir)) return { ok: false, error: `虚拟机不存在：${id}` };
    fs.rmSync(vmDir, { recursive: true, force: true });
    return { ok: true, id };
  }

  /**
   * 构造 v1.1 QEMU 启动参数：
   * - Linux（默认）：virtio-scsi + discard=unmap,detect-zeroes=unmap + virtio-net-pci + QGA virtio-serial
   * - Windows（辅）：AHCI/SATA 磁盘（discard=unmap）+ e1000e 免驱网卡
   * - 始终挂载本地回环 QMP（支持无头后台读屏 screendump & 键鼠 input-send-event）与 VNC
   */
  buildQemuArgs(cfg, opts = {}) {
    const accel = opts.accel || 'tcg';
    const vncDisplay = Number.isInteger(opts.vncDisplay) ? opts.vncDisplay : 0;
    const qmpPort = Number.isInteger(opts.qmpPort) ? opts.qmpPort : (4444 + vncDisplay);
    const isWinGuest = cfg.osPreset === 'windows';
    const headless = opts.headless !== undefined ? Boolean(opts.headless) : cfg.display !== 'window';

    const args = [
      '-name', cfg.name,
      '-machine', accel === 'whpx' ? 'q35,accel=whpx' : 'q35,accel=tcg',
      '-smp', String(cfg.cores),
      '-m', `${cfg.memoryMb}M`,
      '-qmp', `tcp:127.0.0.1:${qmpPort},server,nowait`,
    ];

    // 动态稀疏磁盘 + discard=unmap,detect-zeroes=unmap 防空间泄漏
    if (isWinGuest) {
      args.push(
        '-drive', `id=disk0,file=${cfg.diskPath},format=qcow2,if=none,discard=unmap,detect-zeroes=unmap`,
        '-device', 'ich9-ahci,id=ahci',
        '-device', 'ide-hd,drive=disk0,bus=ahci.0'
      );
    } else {
      args.push(
        '-device', 'virtio-scsi-pci,id=scsi0',
        '-drive', `id=disk0,file=${cfg.diskPath},format=qcow2,if=none,discard=unmap,detect-zeroes=unmap`,
        '-device', 'scsi-hd,drive=disk0,bus=scsi0.0',
        '-device', 'virtio-serial-pci',
        '-chardev', `socket,id=qga0,host=127.0.0.1,port=${qmpPort + 1000},server=on,wait=off`,
        '-device', 'virtserialport,chardev=qga0,name=org.qemu.guest_agent.0'
      );
    }

    if (cfg.isoPath) {
      args.push('-cdrom', cfg.isoPath, '-boot', 'order=dc');
    }

    if (cfg.netMode === 'offline') {
      args.push('-nic', 'none');
    } else {
      let netdev = 'user,id=net0';
      for (const pf of (cfg.portForwards || [])) {
        if (pf && Number.isInteger(pf.hostPort) && Number.isInteger(pf.guestPort)) {
          netdev += `,hostfwd=tcp:127.0.0.1:${pf.hostPort}-:${pf.guestPort}`;
        }
      }
      const nicDev = isWinGuest ? 'e1000e,netdev=net0' : 'virtio-net-pci,netdev=net0';
      args.push('-netdev', netdev, '-device', nicDev);
    }

    if (headless) {
      args.push('-vnc', `127.0.0.1:${vncDisplay}`, '-display', 'none');
    } else {
      args.push('-vnc', `127.0.0.1:${vncDisplay}`, '-display', 'sdl');
    }

    return args;
  }

  startVm(id, opts = {}) {
    const cfg = this.getVm(id);
    if (!cfg) throw new Error(`虚拟机不存在：${id}`);
    if (this._running.has(id)) return { ok: true, alreadyRunning: true, vm: cfg };

    const env = this.probeEnvironment();
    if (!env.qemu.installed || !env.qemu.systemBin) {
      return { ok: false, code: 'QEMU_NOT_INSTALLED', message: '尚未安装 QEMU 引擎，请先按需下载' };
    }

    // 双重空间约束：检查宿主机磁盘剩余红线
    if (env.hostFreeBytes !== null && env.hostFreeBytes < MIN_HOST_FREE_BYTES) {
      return { ok: false, code: 'HOST_DISK_LOW', message: '宿主机目标磁盘剩余空间不足 2GB，已拦截启动以防撑爆' };
    }

    // 全局多 VM 资源账本护栏
    const alloc = this.getAllocatedResources();
    if (alloc.usedCores + cfg.cores > env.maxSafeCores) {
      return { ok: false, code: 'HOST_CPU_QUOTA', message: `多开总核心数超出安全上限（${alloc.usedCores + cfg.cores}/${env.maxSafeCores}）` };
    }
    if (alloc.usedMemMb + cfg.memoryMb > env.maxSafeMemMb) {
      return { ok: false, code: 'HOST_MEM_QUOTA', message: `多开总内存超出安全上限（${alloc.usedMemMb + cfg.memoryMb}/${env.maxSafeMemMb} MB）` };
    }

    if (!fs.existsSync(cfg.diskPath) && env.qemu.imgBin) {
      execFileSync(env.qemu.imgBin, ['create', '-f', 'qcow2', cfg.diskPath, `${cfg.diskGb}G`], { stdio: 'ignore' });
    }

    const vncDisplay = this._allocVncDisplay();
    const qmpPort = 4444 + vncDisplay;
    const accel = opts.accel || env.recommendedAccel;
    const headless = opts.headless !== undefined ? Boolean(opts.headless) : cfg.display !== 'window';
    const args = this.buildQemuArgs(cfg, { accel, vncDisplay, qmpPort, headless });

    const proc = spawn(env.qemu.systemBin, args, { detached: false, stdio: 'ignore', windowsHide: headless });
    const entry = { proc, pid: proc.pid, vncPort: 5900 + vncDisplay, vncDisplay, qmpPort, startedAt: Date.now(), accel, cores: cfg.cores, memoryMb: cfg.memoryMb };
    this._running.set(id, entry);
    proc.once('exit', () => {
      if (this._running.get(id)?.proc === proc) this._running.delete(id);
    });

    return { ok: true, vm: this._attachRuntime(cfg), accel, vncPort: entry.vncPort, qmpPort };
  }

  stopVm(id) {
    const entry = this._running.get(id);
    if (!entry) return { ok: true, alreadyStopped: true };
    try { entry.proc.kill('SIGTERM'); } catch {}
    this._running.delete(id);
    return { ok: true, id };
  }

  /** 向运行中的 VM 发送 QMP 指令（供 Soul 静默后台 screendump 截屏 / input-send-event 键鼠控制） */
  async qmpCommand(id, execute, args = undefined, timeoutMs = 4000) {
    const entry = this._running.get(id);
    if (!entry) return { ok: false, code: 'VM_NOT_RUNNING', message: '虚拟机未运行' };
    return new Promise((resolve) => {
      const sock = net.createConnection({ host: '127.0.0.1', port: entry.qmpPort });
      let buf = '';
      let phase = 0; // 0: greeting -> 1: qmp_capabilities -> 2: command
      const timer = setTimeout(() => {
        sock.destroy();
        resolve({ ok: false, code: 'QMP_TIMEOUT', message: 'QMP 响应超时' });
      }, timeoutMs);
      const done = (res) => { clearTimeout(timer); sock.destroy(); resolve(res); };

      sock.on('error', (e) => done({ ok: false, code: 'QMP_ERROR', message: String(e.message || e) }));
      sock.on('data', (chunk) => {
        buf += chunk.toString('utf8');
        let nl;
        while ((nl = buf.indexOf('\n')) >= 0) {
          const line = buf.slice(0, nl).trim();
          buf = buf.slice(nl + 1);
          if (!line) continue;
          let msg;
          try { msg = JSON.parse(line); } catch { continue; }
          if (phase === 0 && msg.QMP) {
            phase = 1;
            sock.write(JSON.stringify({ execute: 'qmp_capabilities' }) + '\n');
          } else if (phase === 1 && msg.return !== undefined) {
            phase = 2;
            const cmd = args !== undefined ? { execute, arguments: args } : { execute };
            sock.write(JSON.stringify(cmd) + '\n');
          } else if (phase === 2 && (msg.return !== undefined || msg.error)) {
            if (msg.error) done({ ok: false, code: 'QMP_CMD_FAILED', error: msg.error });
            else done({ ok: true, result: msg.return });
          }
        }
      });
    });
  }

  /** 关机态磁盘压缩整理（彻底回收 qcow2 碎片空间） */
  compactDisk(id) {
    const cfg = this.getVm(id);
    if (!cfg) throw new Error(`虚拟机不存在：${id}`);
    if (this._running.has(id)) throw new Error('磁盘压缩整理请先关闭虚拟机');
    const env = this.probeEnvironment();
    if (!env.qemu.imgBin) return { ok: false, code: 'QEMU_NOT_INSTALLED', message: '缺少 qemu-img' };
    if (!fs.existsSync(cfg.diskPath)) return { ok: false, message: '磁盘文件不存在' };
    const before = fs.statSync(cfg.diskPath).size;
    const tmp = cfg.diskPath + '.compact.tmp';
    execFileSync(env.qemu.imgBin, ['convert', '-O', 'qcow2', cfg.diskPath, tmp], { stdio: 'ignore' });
    fs.renameSync(tmp, cfg.diskPath);
    const after = fs.statSync(cfg.diskPath).size;
    return { ok: true, id, beforeBytes: before, afterBytes: after, savedBytes: Math.max(0, before - after) };
  }

  createSnapshot(id, snapName) {
    const cfg = this.getVm(id);
    if (!cfg) throw new Error(`虚拟机不存在：${id}`);
    if (this._running.has(id)) throw new Error('离线快照请先停止虚拟机');
    const env = this.probeEnvironment();
    if (!env.qemu.imgBin) return { ok: false, code: 'QEMU_NOT_INSTALLED', message: '缺少 qemu-img' };
    const clean = String(snapName || `snap-${Date.now()}`).replace(/[^a-zA-Z0-9_-]/g, '_');
    execFileSync(env.qemu.imgBin, ['snapshot', '-c', clean, cfg.diskPath], { stdio: 'ignore' });
    return { ok: true, id, snapshot: clean };
  }

  restoreSnapshot(id, snapName) {
    const cfg = this.getVm(id);
    if (!cfg) throw new Error(`虚拟机不存在：${id}`);
    if (this._running.has(id)) throw new Error('回滚快照请先停止虚拟机');
    const env = this.probeEnvironment();
    if (!env.qemu.imgBin) return { ok: false, code: 'QEMU_NOT_INSTALLED', message: '缺少 qemu-img' };
    const clean = String(snapName || '').replace(/[^a-zA-Z0-9_-]/g, '_');
    if (!clean) throw new Error('快照名称不能为空');
    execFileSync(env.qemu.imgBin, ['snapshot', '-a', clean, cfg.diskPath], { stdio: 'ignore' });
    return { ok: true, id, restored: clean };
  }

  _allocVncDisplay() {
    const used = new Set([...this._running.values()].map((e) => e.vncDisplay));
    for (let d = 0; d < 64; d += 1) {
      if (!used.has(d)) return d;
    }
    return 0;
  }

  _attachRuntime(cfg) {
    const run = this._running.get(cfg.id) || null;
    let diskUsedBytes = 0;
    try {
      if (cfg.diskPath && fs.existsSync(cfg.diskPath)) diskUsedBytes = fs.statSync(cfg.diskPath).size;
    } catch { /* ignore */ }
    return {
      ...cfg,
      running: Boolean(run),
      pid: run ? run.pid : null,
      vncPort: run ? run.vncPort : null,
      qmpPort: run ? run.qmpPort : null,
      diskUsedBytes,
    };
  }
}
