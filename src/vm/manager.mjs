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
import zlib from 'node:zlib';
import crypto from 'node:crypto';
import { execFileSync, spawn } from 'node:child_process';

export const VM_NET_MODES = Object.freeze(['offline', 'nat']);
export const VM_OS_PRESETS = Object.freeze(['linux', 'windows']);

const VM_ID_RE = /^[a-z0-9][a-z0-9_-]{1,39}$/;
const MIN_HOST_FREE_BYTES = 2 * 1024 * 1024 * 1024; // 宿主机磁盘剩余红线 2GB

export const DEFAULT_QEMU_INSTALLER_URL = 'https://qemu.weilnetz.de/w64/2025/qemu-w64-setup-20251224.exe';
export const ALLOWED_QEMU_DOWNLOAD_HOSTS = Object.freeze([
  'qemu.weilnetz.de',
  'download.qemu.org',
  'agentsoul.ink',
  'www.agentsoul.ink',
  'github.com',
  'objects.githubusercontent.com',
]);
const ALLOWED_QEMU_HOST_SET = new Set(ALLOWED_QEMU_DOWNLOAD_HOSTS);
const SHA256_HEX_RE = /^[0-9a-f]{64}$/i;
const QEMU_INSTALLER_NAME_RE = /^qemu[-_.a-z0-9]+\.exe$/i;
const BLOCKED_STORAGE_FRAGMENTS = [
  '/.ssh/',
  '/.gnupg/',
  '/.aws/',
  '/.kube/',
  '/.azure/',
  '/appdata/roaming/',
  '/appdata/locallow/',
  '/appdata/local/microsoft/credentials/',
  '/appdata/local/microsoft/vault/',
  '/appdata/local/microsoft/protect/',
  '/windows/system32/',
  '/windows/syswow64/',
  '/program files/',
  '/program files (x86)/',
  '/etc/',
  '/usr/',
  '/bin/',
  '/sbin/',
  '/var/run/',
];

function isUncOrDevicePath(raw) {
  const s = String(raw || '').trim();
  return /^(?:\\\\|\/\/|\\\?\?\\|\/\?\?\/)/.test(s);
}

function isBlockedStoragePath(raw) {
  if (!raw || typeof raw !== 'string') return false;
  if (isUncOrDevicePath(raw)) return true;
  const resolved = path.resolve(raw);
  const parsed = path.parse(resolved);
  // 禁止直接指向盘符根目录或文件系统根目录（如 C:\ 或 /）
  if (resolved === parsed.root) return true;
  const norm = '/' + resolved.replace(/\\/g, '/').replace(/^\/+/, '').toLowerCase() + '/';
  for (const frag of BLOCKED_STORAGE_FRAGMENTS) {
    if (norm.includes(frag)) return true;
  }
  return false;
}

export function validateEngineDownloadUrl(rawUrl) {
  const s = String(rawUrl || '').trim();
  if (!s) return { ok: true, url: DEFAULT_QEMU_INSTALLER_URL };
  let parsed;
  try {
    parsed = new URL(s);
  } catch {
    return { ok: false, code: 'UNTRUSTED_ENGINE_URL', error: 'QEMU 引擎下载地址格式无效' };
  }
  if (parsed.protocol !== 'https:') {
    return { ok: false, code: 'UNTRUSTED_ENGINE_URL', error: '仅允许通过 HTTPS 协议下载官方 QEMU 引擎' };
  }
  if (parsed.username || parsed.password) {
    return { ok: false, code: 'UNTRUSTED_ENGINE_URL', error: '下载地址禁止包含认证凭据' };
  }
  const host = parsed.hostname.toLowerCase();
  if (!ALLOWED_QEMU_HOST_SET.has(host)) {
    return {
      ok: false,
      code: 'UNTRUSTED_ENGINE_URL',
      error: `拒绝非官方白名单域名下载 QEMU 引擎：${host}（仅允许 ${ALLOWED_QEMU_DOWNLOAD_HOSTS.join(', ')}）`,
    };
  }
  if (!/\.exe$/i.test(parsed.pathname)) {
    return { ok: false, code: 'UNTRUSTED_ENGINE_URL', error: 'QEMU 引擎安装包地址必须以 .exe 结尾' };
  }
  return { ok: true, url: parsed.toString() };
}

function hasPeMagicHeader(filePath) {
  let fd;
  try {
    fd = fs.openSync(filePath, 'r');
    const buf = Buffer.alloc(2);
    const n = fs.readSync(fd, buf, 0, 2, 0);
    return n === 2 && buf[0] === 0x4d && buf[1] === 0x5a; // 'MZ'
  } catch {
    return false;
  } finally {
    if (fd !== undefined) {
      try { fs.closeSync(fd); } catch { /* ignore */ }
    }
  }
}

function sha256FileHex(filePath) {
  const hash = crypto.createHash('sha256');
  const fd = fs.openSync(filePath, 'r');
  try {
    const buf = Buffer.alloc(64 * 1024);
    let n = 0;
    while ((n = fs.readSync(fd, buf, 0, buf.length, null)) > 0) {
      hash.update(buf.subarray(0, n));
    }
    return hash.digest('hex');
  } finally {
    try { fs.closeSync(fd); } catch { /* ignore */ }
  }
}

function sanitizeEngineName(raw) {
  const clean = String(raw || '').trim().replace(/[^a-zA-Z0-9._-]/g, '_').replace(/^\.+/, '');
  if (!clean || clean.includes('..') || clean.length > 80) return '';
  return clean;
}

export class SoulVmManager {
  constructor(opts = {}) {
    if (!opts.dataDir) throw new Error('SoulVmManager requires dataDir');
    this.dataDir = path.resolve(opts.dataDir);
    this.configFile = path.join(this.dataDir, 'soul-vm.config.json');
    this.defaultStorageRoot = path.join(this.dataDir, 'vms');
    this.qemuDir = opts.qemuDir ? path.resolve(opts.qemuDir) : path.join(this.dataDir, 'runtime', 'qemu');
    this._running = new Map(); // id -> { proc, pid, vncPort, vncDisplay, qmpPort, startedAt, accel, cores, memoryMb }
    this._lastScreenSize = new Map(); // id -> { width, height }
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

    const urlCheck = validateEngineDownloadUrl(opts.url);
    if (!urlCheck.ok) {
      return { ok: false, code: urlCheck.code, error: urlCheck.error, status: this.getEngineInstallStatus() };
    }
    const expectedSha256 = typeof opts.sha256 === 'string' && opts.sha256.trim() ? opts.sha256.trim().toLowerCase() : '';
    if (expectedSha256 && !SHA256_HEX_RE.test(expectedSha256)) {
      return { ok: false, code: 'INVALID_SHA256', error: 'SHA-256 校验值格式无效（需 64 位十六进制）', status: this.getEngineInstallStatus() };
    }

    const url = urlCheck.url;
    this._engineInstall = { state: 'resolving', percent: 0, downloadedBytes: 0, totalBytes: 0, message: '正在获取官方最新 QEMU 下载地址…', error: null };

    (async () => {
      const tmpSetup = path.join(this.dataDir, 'runtime', 'qemu-setup.tmp.exe');
      try {
        fs.mkdirSync(this.qemuDir, { recursive: true });

        this._engineInstall = { ...this._engineInstall, state: 'downloading', message: `正在连接 ${path.basename(url)}…` };
        let totalBytes = 0;
        try {
          const headRes = await fetch(url, { method: 'HEAD' });
          if (headRes.ok) totalBytes = Number(headRes.headers.get('content-length')) || 0;
        } catch { /* ignore */ }

        // 使用系统原生 curl.exe 单线程稳定下载 + 自动断点续传（彻底避免 Node fetch 长连接 terminated）
        await new Promise((resolve, reject) => {
          const curlBin = process.platform === 'win32' ? 'curl.exe' : 'curl';
          const p = spawn(curlBin, ['-fL', '-C', '-', '--proto', '=https', '--retry', '5', '--retry-delay', '2', '-sS', '-o', tmpSetup, url], {
            windowsHide: true,
            stdio: ['ignore', 'ignore', 'pipe'],
          });
          let stderr = '';
          if (p.stderr) p.stderr.on('data', (c) => { stderr += c.toString('utf8'); });
          const timer = setInterval(() => {
            try {
              if (fs.existsSync(tmpSetup)) {
                const downloadedBytes = fs.statSync(tmpSetup).size;
                const percent = totalBytes > 0 ? Math.min(95, Math.round((downloadedBytes / totalBytes) * 95)) : 10;
                this._engineInstall = {
                  state: 'downloading',
                  percent,
                  downloadedBytes,
                  totalBytes,
                  message: totalBytes > 0
                    ? `正在下载 QEMU 引擎 (${(downloadedBytes / 1048576).toFixed(1)} / ${(totalBytes / 1048576).toFixed(1)} MB)…`
                    : `正在下载 QEMU 引擎 (${(downloadedBytes / 1048576).toFixed(1)} MB)…`,
                  error: null,
                };
              }
            } catch { /* ignore */ }
          }, 500);
          timer.unref?.();
          p.once('error', (err) => { clearInterval(timer); reject(err); });
          p.once('exit', (code) => {
            clearInterval(timer);
            if (code === 0) resolve();
            else reject(new Error(stderr.trim() || `curl 退出码: ${code}`));
          });
        });
        const downloadedBytes = fs.existsSync(tmpSetup) ? fs.statSync(tmpSetup).size : 0;
        if (downloadedBytes < 1024 || !hasPeMagicHeader(tmpSetup)) {
          throw new Error('下载的 QEMU 安装包不是有效的 Windows PE 可执行文件');
        }
        if (expectedSha256) {
          const actualSha256 = sha256FileHex(tmpSetup);
          if (actualSha256 !== expectedSha256) {
            throw new Error(`QEMU 安装包 SHA-256 校验失败（期望 ${expectedSha256.slice(0, 12)}…，实际 ${actualSha256.slice(0, 12)}…）`);
          }
        }

        // 安全执行：目标目录为用户可写的 <dataDir>/runtime/qemu，直接非提权静默释放（严禁 UAC 提权执行）
        this._engineInstall = { ...this._engineInstall, state: 'installing', percent: 96, message: '正在非提权静默释放 QEMU 引擎到独立运行目录…' };
        await new Promise((resolve, reject) => {
          const p = spawn(tmpSetup, ['/S', `/D=${this.qemuDir}`], {
            windowsHide: true,
            stdio: 'ignore',
            shell: false,
          });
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

  _readRawSettings() {
    try {
      if (fs.existsSync(this.configFile)) return JSON.parse(fs.readFileSync(this.configFile, 'utf8'));
    } catch { /* ignore */ }
    return {};
  }

  _writeRawSettings(obj) {
    fs.mkdirSync(path.dirname(this.configFile), { recursive: true });
    fs.writeFileSync(this.configFile, JSON.stringify(obj, null, 2), 'utf8');
  }

  getSettings() {
    const custom = this._readRawSettings();
    const storageRoot = typeof custom.storageRoot === 'string' && custom.storageRoot.trim()
      ? path.resolve(custom.storageRoot.trim())
      : this.defaultStorageRoot;
    const exe = process.platform === 'win32' ? '.exe' : '';
    let qemuEngines = Array.isArray(custom.qemuEngines)
      ? custom.qemuEngines.filter((e) => e && typeof e.name === 'string' && typeof e.path === 'string')
      : [];
    const fallbackDir = typeof custom.qemuDir === 'string' && custom.qemuDir.trim()
      ? path.resolve(custom.qemuDir.trim())
      : this.qemuDir;
    if (qemuEngines.length === 0 && fs.existsSync(path.join(fallbackDir, `qemu-system-x86_64${exe}`))) {
      qemuEngines = [{ name: path.basename(fallbackDir) || 'qemu', path: fallbackDir }];
    }
    let activeEngineName = typeof custom.activeEngineName === 'string' ? custom.activeEngineName : '';
    const activeEng = qemuEngines.find((e) => e.name === activeEngineName) || qemuEngines[0] || null;
    if (activeEng) activeEngineName = activeEng.name;
    const customQemuDir = activeEng ? path.resolve(activeEng.path) : fallbackDir;

    let savedIsos = Array.isArray(custom.savedIsos)
      ? custom.savedIsos.filter((e) => e && typeof e.name === 'string' && typeof e.path === 'string')
      : [];
    let lastIsoPath = typeof custom.lastIsoPath === 'string' ? custom.lastIsoPath.trim() : '';
    if (savedIsos.length === 0 && fs.existsSync(storageRoot)) {
      try {
        for (const ent of fs.readdirSync(storageRoot, { withFileTypes: true })) {
          if (!ent.isDirectory()) continue;
          const cfgPath = path.join(storageRoot, ent.name, 'vm.json');
          if (!fs.existsSync(cfgPath)) continue;
          const cfg = JSON.parse(fs.readFileSync(cfgPath, 'utf8'));
          if (cfg && typeof cfg.isoPath === 'string' && cfg.isoPath.trim()) {
            const p = path.resolve(cfg.isoPath.trim());
            const n = path.basename(p);
            if (!savedIsos.some((x) => x.path.toLowerCase() === p.toLowerCase())) {
              savedIsos.push({ name: n, path: p });
            }
            if (!lastIsoPath) lastIsoPath = p;
          }
        }
      } catch { /* ignore */ }
    }
    return {
      storageRoot,
      defaultStorageRoot: this.defaultStorageRoot,
      qemuDir: customQemuDir,
      qemuEngines,
      activeEngineName,
      savedIsos,
      lastIsoPath,
    };
  }

  selectActiveEngine(name) {
    const clean = typeof name === 'string' ? name.trim() : '';
    const cur = this.getSettings();
    const hit = cur.qemuEngines.find((e) => e.name === clean);
    if (!hit) return { ok: false, error: `未找到名为「${clean}」的 QEMU 引擎` };
    const raw = this._readRawSettings();
    raw.qemuEngines = cur.qemuEngines;
    raw.activeEngineName = hit.name;
    raw.qemuDir = hit.path;
    this._writeRawSettings(raw);
    this.qemuDir = hit.path;
    return { ok: true, engine: hit, settings: this.getSettings() };
  }

  removeEngine(name) {
    const clean = typeof name === 'string' ? name.trim() : '';
    const cur = this.getSettings();
    const next = cur.qemuEngines.filter((e) => e.name !== clean);
    if (next.length === cur.qemuEngines.length) {
      return { ok: false, error: `未找到名为「${clean}」的 QEMU 引擎` };
    }
    const raw = this._readRawSettings();
    raw.qemuEngines = next;
    if (cur.activeEngineName === clean) {
      raw.activeEngineName = next[0] ? next[0].name : '';
      raw.qemuDir = next[0] ? next[0].path : this.qemuDir;
    }
    this._writeRawSettings(raw);
    return { ok: true, removed: clean, settings: this.getSettings() };
  }

  removeIsoEntry(rawPath) {
    const clean = typeof rawPath === 'string' ? rawPath.trim() : '';
    const cur = this.getSettings();
    const next = cur.savedIsos.filter((e) => e.path.toLowerCase() !== clean.toLowerCase());
    const raw = this._readRawSettings();
    raw.savedIsos = next;
    if (cur.lastIsoPath && cur.lastIsoPath.toLowerCase() === clean.toLowerCase()) {
      raw.lastIsoPath = next[0] ? next[0].path : '';
    }
    this._writeRawSettings(raw);
    return { ok: true, removed: clean, settings: this.getSettings() };
  }

  saveIsoEntry(rawPath, { overwrite = false } = {}) {
    const clean = typeof rawPath === 'string' ? rawPath.trim().replace(/^["']|["']$/g, '') : '';
    if (!clean) return { ok: false, error: 'ISO 路径不能为空' };
    const abs = path.resolve(clean);
    const name = path.basename(abs);
    const cur = this.getSettings();
    const list = [...cur.savedIsos];
    const samePathIdx = list.findIndex((e) => e.path.toLowerCase() === abs.toLowerCase());
    if (samePathIdx >= 0) {
      const [existing] = list.splice(samePathIdx, 1);
      list.unshift(existing);
    } else {
      const sameNameIdx = list.findIndex((e) => e.name.toLowerCase() === name.toLowerCase());
      if (sameNameIdx >= 0) {
        if (!overwrite) {
          return {
            ok: false,
            code: 'ISO_NAME_CONFLICT',
            name,
            existingPath: list[sameNameIdx].path,
            newPath: abs,
            message: `已存在同名 ISO「${name}」，是否替换为新路径？`,
          };
        }
        list.splice(sameNameIdx, 1);
      }
      list.unshift({ name, path: abs });
    }
    const raw = this._readRawSettings();
    raw.savedIsos = list;
    raw.lastIsoPath = abs;
    this._writeRawSettings(raw);
    return { ok: true, entry: { name, path: abs }, settings: this.getSettings() };
  }

  /** 从用户手动下载的本地 .exe 安装包或已解压 QEMU 目录直接导入引擎（支持多引擎共存，同名询问是否替换） */
  importLocalEngine(rawPath, { overwrite = false, sha256 = '' } = {}) {
    const clean = typeof rawPath === 'string' ? rawPath.trim().replace(/^["']|["']$/g, '') : '';
    if (!clean) return { ok: false, error: '请输入本地 QEMU 安装包 (.exe) 或目录路径' };
    if (isUncOrDevicePath(clean)) {
      return { ok: false, code: 'UNSAFE_ENGINE_PATH', error: '禁止从 UNC 网络共享或设备路径导入 QEMU 引擎' };
    }
    const abs = path.resolve(clean);
    if (!fs.existsSync(abs)) return { ok: false, error: `路径不存在：${abs}` };
    const realAbs = (() => { try { return fs.realpathSync(abs); } catch { return abs; } })();
    if (isBlockedStoragePath(realAbs)) {
      return { ok: false, code: 'UNSAFE_ENGINE_PATH', error: '禁止从系统或敏感目录导入 QEMU 引擎' };
    }

    const expectedSha256 = typeof sha256 === 'string' && sha256.trim() ? sha256.trim().toLowerCase() : '';
    if (expectedSha256 && !SHA256_HEX_RE.test(expectedSha256)) {
      return { ok: false, code: 'INVALID_SHA256', error: 'SHA-256 校验值格式无效（需 64 位十六进制）' };
    }

    const st = fs.statSync(realAbs);
    const rawEngineName = st.isDirectory()
      ? (path.basename(realAbs) || 'qemu-local')
      : path.basename(realAbs, path.extname(realAbs));
    const engineName = sanitizeEngineName(rawEngineName);
    if (!engineName) {
      return { ok: false, code: 'INVALID_ENGINE_NAME', error: '无效的 QEMU 引擎名称' };
    }
    const cur = this.getSettings();
    const conflictIdx = cur.qemuEngines.findIndex((e) => e.name.toLowerCase() === engineName.toLowerCase());
    if (conflictIdx >= 0 && !overwrite) {
      return {
        ok: false,
        code: 'ENGINE_NAME_CONFLICT',
        name: engineName,
        existingPath: cur.qemuEngines[conflictIdx].path,
        newPath: realAbs,
        message: `已存在同名 QEMU 引擎「${engineName}」，是否替换？`,
      };
    }

    const upsertEngine = (name, targetDir) => {
      const latest = this.getSettings();
      const engines = latest.qemuEngines.filter((e) => e.name.toLowerCase() !== name.toLowerCase());
      engines.unshift({ name, path: targetDir });
      const raw = this._readRawSettings();
      raw.qemuEngines = engines;
      raw.activeEngineName = name;
      raw.qemuDir = targetDir;
      this._writeRawSettings(raw);
      this.qemuDir = targetDir;
    };

    if (st.isDirectory()) {
      const exe = process.platform === 'win32' ? '.exe' : '';
      const sys = path.join(realAbs, `qemu-system-x86_64${exe}`);
      if (!fs.existsSync(sys) || !fs.statSync(sys).isFile()) {
        return { ok: false, error: `该目录下未找到 qemu-system-x86_64${exe}` };
      }
      upsertEngine(engineName, realAbs);
      this._engineInstall = { state: 'done', percent: 100, downloadedBytes: 0, totalBytes: 0, message: `已添加并切换 QEMU 引擎「${engineName}」`, error: null };
      return { ok: true, mode: 'directory', engineName, status: this.getEngineInstallStatus() };
    }

    const fileBase = path.basename(realAbs);
    if (!QEMU_INSTALLER_NAME_RE.test(fileBase)) {
      return {
        ok: false,
        code: 'UNTRUSTED_ENGINE_INSTALLER',
        error: '仅支持导入官方 QEMU 安装包（文件名须匹配 qemu-*.exe）或已解压的 QEMU 文件夹',
      };
    }
    if (!hasPeMagicHeader(realAbs)) {
      return { ok: false, code: 'INVALID_PE_BINARY', error: '所选文件不是有效的 Windows PE 安装包' };
    }
    if (expectedSha256) {
      const actualSha256 = sha256FileHex(realAbs);
      if (actualSha256 !== expectedSha256) {
        return {
          ok: false,
          code: 'SHA256_MISMATCH',
          error: `本地 QEMU 安装包 SHA-256 校验失败（期望 ${expectedSha256.slice(0, 12)}…，实际 ${actualSha256.slice(0, 12)}…）`,
        };
      }
    }

    // 多引擎共存：每个 .exe 安装包直接非提权释放到独立子目录 runtime/qemu-engines/<engineName>（严禁 UAC 提权执行）
    const enginesRoot = path.resolve(this.dataDir, 'runtime', 'qemu-engines');
    const targetDir = path.resolve(enginesRoot, engineName);
    if (!targetDir.startsWith(enginesRoot + path.sep)) {
      return { ok: false, code: 'INVALID_ENGINE_NAME', error: '引擎目标路径越界' };
    }
    this._engineInstall = { state: 'installing', percent: 50, downloadedBytes: 0, totalBytes: 0, message: `正在非提权静默导入本地安装包 ${fileBase}…`, error: null };
    (async () => {
      try {
        fs.mkdirSync(targetDir, { recursive: true });
        await new Promise((resolve, reject) => {
          const p = spawn(realAbs, ['/S', `/D=${targetDir}`], {
            windowsHide: true,
            stdio: 'ignore',
            shell: false,
          });
          p.once('error', reject);
          p.once('exit', (code) => (code === 0 ? resolve() : reject(new Error(`安装器退出码: ${code}`))));
        });
        const exe = process.platform === 'win32' ? '.exe' : '';
        if (!fs.existsSync(path.join(targetDir, `qemu-system-x86_64${exe}`))) {
          throw new Error('释放完成但未检测到 qemu-system-x86_64.exe');
        }
        upsertEngine(engineName, targetDir);
        this._engineInstall = { state: 'done', percent: 100, downloadedBytes: 0, totalBytes: 0, message: `QEMU 引擎「${engineName}」导入完成并已切换！`, error: null };
      } catch (e) {
        this._engineInstall = { state: 'error', percent: 0, downloadedBytes: 0, totalBytes: 0, message: `导入失败：${String((e && e.message) || e)}`, error: String((e && e.message) || e) };
      }
    })();
    return { ok: true, mode: 'installer', started: true, engineName, status: this.getEngineInstallStatus() };
  }

  setStorageRoot(nextDir) {
    const hasCustom = typeof nextDir === 'string' && nextDir.trim();
    if (hasCustom && isBlockedStoragePath(nextDir.trim())) {
      throw new Error('禁止将虚拟机存储目录设置为系统、根目录、网络共享或敏感目录');
    }
    const clean = hasCustom ? path.resolve(nextDir.trim()) : this.defaultStorageRoot;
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
    const { qemuDir } = this.getSettings();
    const candidates = [qemuDir, this.qemuDir, path.join(this.qemuDir, 'qemu'), 'C:\\Program Files\\qemu'];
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
      qemuEngines: settings.qemuEngines,
      activeEngineName: settings.activeEngineName,
      savedIsos: settings.savedIsos,
      lastIsoPath: settings.lastIsoPath,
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
    const firmware = spec.firmware === 'uefi' ? 'uefi' : 'bios';
    const diskBus = ['virtio-scsi', 'sata', 'nvme'].includes(spec.diskBus)
      ? spec.diskBus
      : (osPreset === 'windows' ? 'sata' : 'virtio-scsi');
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
      firmware,
      diskBus,
      cores,
      memoryMb,
      diskGb,
      diskPath,
      diskCreated,
      isoPath,
      netMode,
      portForwards,
      display: spec.display === 'window' ? 'window' : 'headless',
      screenRefreshMs: Math.max(16, Math.min(500, Math.round(Number(spec.screenRefreshMs) || 33))),
      mouseSyncMs: Math.max(8, Math.min(200, Math.round(Number(spec.mouseSyncMs) || 16))),
      createdAt: Date.now(),
      updatedAt: Date.now(),
    };
    fs.writeFileSync(path.join(vmDir, 'vm.json'), JSON.stringify(cfg, null, 2), 'utf8');
    return this._attachRuntime(cfg);
  }

  updateVm(id, patch = {}) {
    const cur = this.getVm(id);
    if (!cur) throw new Error(`虚拟机不存在：${id}`);
    const hwChanged =
      (patch.cores !== undefined && Number(patch.cores) !== cur.cores) ||
      (patch.memoryMb !== undefined && Number(patch.memoryMb) !== cur.memoryMb) ||
      (patch.netMode !== undefined && patch.netMode !== cur.netMode) ||
      (patch.isoPath !== undefined && (patch.isoPath ? path.resolve(String(patch.isoPath).trim()) : null) !== cur.isoPath);
    if (this._running.has(id) && hwChanged) throw new Error('修改 CPU/内存/网络/ISO 等硬件配置前请先关闭虚拟机（刷新率与鼠标同步间隔支持开机热调整）');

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
      screenRefreshMs: patch.screenRefreshMs !== undefined
        ? Math.max(16, Math.min(500, Math.round(Number(patch.screenRefreshMs) || 33)))
        : (cur.screenRefreshMs || 33),
      mouseSyncMs: patch.mouseSyncMs !== undefined
        ? Math.max(8, Math.min(200, Math.round(Number(patch.mouseSyncMs) || 16)))
        : (cur.mouseSyncMs || 16),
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
      '-machine', accel === 'whpx' ? 'q35,accel=whpx:tcg' : 'q35,accel=tcg',
      '-cpu', 'Nehalem',
      '-smp', String(cfg.cores),
      '-m', `${cfg.memoryMb}M`,
      '-device', 'qemu-xhci,id=usb0',
      '-device', 'usb-tablet,bus=usb0.0',
      '-qmp', `tcp:127.0.0.1:${qmpPort},server,nowait`,
    ];

    // 动态稀疏磁盘 + discard=unmap,detect-zeroes=unmap 防空间泄漏（支持 VirtIO-SCSI / SATA / NVMe）
    const bus = cfg.diskBus || (isWinGuest ? 'sata' : 'virtio-scsi');
    if (bus === 'sata') {
      args.push(
        '-drive', `id=disk0,file=${cfg.diskPath},format=qcow2,if=none,discard=unmap,detect-zeroes=unmap`,
        '-device', 'ich9-ahci,id=ahci',
        '-device', 'ide-hd,drive=disk0,bus=ahci.0'
      );
    } else if (bus === 'nvme') {
      args.push(
        '-drive', `id=disk0,file=${cfg.diskPath},format=qcow2,if=none,discard=unmap,detect-zeroes=unmap`,
        '-device', 'nvme,drive=disk0,serial=soulvm0'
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
      args.push('-vga', 'std', '-vnc', `127.0.0.1:${vncDisplay}`, '-display', 'none');
    } else {
      // Windows 上 -vga std + -display gtk,zoom-to-fit=on 窗口事件循环最稳、不卡未响应
      args.push('-vga', 'std', '-vnc', `127.0.0.1:${vncDisplay}`, '-display', 'gtk,zoom-to-fit=on');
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

    const proc = spawn(env.qemu.systemBin, args, {
      cwd: env.qemu.dir,
      env: { ...process.env, PATH: `${env.qemu.dir}${path.delimiter}${process.env.PATH || ''}` },
      detached: false,
      stdio: 'ignore',
      windowsHide: headless,
    });
    const entry = { proc, pid: proc.pid, vncPort: 5900 + vncDisplay, vncDisplay, qmpPort, startedAt: Date.now(), accel, cores: cfg.cores, memoryMb: cfg.memoryMb };
    this._running.set(id, entry);
    proc.once('exit', () => {
      if (this._running.get(id)?.proc === proc) this._running.delete(id);
    });

    return { ok: true, vm: this._attachRuntime(cfg), accel, vncPort: entry.vncPort, qmpPort };
  }

  /** 唤起运行中 VM 的可视化窗口到前台（若为静默后台模式则返回 VNC 接入地址） */
  focusVmWindow(id) {
    const entry = this._running.get(id);
    if (!entry) return { ok: false, error: '虚拟机未运行，请先开机' };
    if (process.platform === 'win32' && entry.pid) {
      const ps = `Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public class Win { [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n); }'; $p = Get-Process -Id ${entry.pid} -ErrorAction SilentlyContinue; if ($p -and $p.MainWindowHandle -ne 0) { [Win]::ShowWindow($p.MainWindowHandle, 9) | Out-Null; [Win]::SetForegroundWindow($p.MainWindowHandle) | Out-Null; Write-Output 'FOCUSED' } else { Write-Output 'HEADLESS' }`;
      try {
        const out = execFileSync('powershell.exe', ['-NoProfile', '-WindowStyle', 'Hidden', '-Command', ps], { encoding: 'utf8', timeout: 3000 }).trim();
        if (out === 'FOCUSED') return { ok: true, focused: true, vncPort: entry.vncPort, message: '已将虚拟机可视化窗口唤至前台' };
      } catch { /* ignore */ }
    }
    return {
      ok: true,
      focused: false,
      vncPort: entry.vncPort,
      message: `当前为后台静默运行，可通过 VNC 连接 127.0.0.1:${entry.vncPort} 进入画面`,
    };
  }

  stopVm(id) {
    const entry = this._running.get(id);
    if (!entry) return { ok: true, alreadyStopped: true };
    try { entry.proc.kill('SIGTERM'); } catch {}
    if (process.platform === 'win32' && Number.isInteger(entry.pid) && entry.pid > 0) {
      try {
        if (entry.proc && entry.proc.exitCode === null) {
          execFileSync('taskkill', ['/F', '/T', '/PID', String(entry.pid)], {
            stdio: 'ignore',
            windowsHide: true,
            timeout: 3000,
          });
        }
      } catch { /* 进程可能已正常退出 */ }
    }
    this._running.delete(id);
    return { ok: true, id };
  }

  /** 优雅清理本管理器名下全部运行中的 QEMU 子进程（供 Core shutdown 调用，防止孤儿进程残留） */
  stopAll() {
    const ids = [...this._running.keys()];
    let stoppedCount = 0;
    for (const id of ids) {
      const r = this.stopVm(id);
      if (r && r.ok && !r.alreadyStopped) stoppedCount += 1;
    }
    return { ok: true, stoppedCount };
  }

  /** 缺省 id 时自动解析为当前运行中的 VM（或唯一/首台 VM），避免空值报错 */
  resolveVmId(id) {
    const clean = typeof id === 'string' ? id.trim() : '';
    if (clean) return clean;
    for (const runId of this._running.keys()) return runId;
    const all = this.listVms();
    return all[0] ? all[0].id : '';
  }

  getLastScreenSize(id) {
    const key = this.resolveVmId(id) || '__default__';
    return this._lastScreenSize.get(key) || { width: 1280, height: 800 };
  }

  /** 向运行中的 VM 发送 QMP 指令（支持自动兜底重连 4444 端口，适配 Core 重启后已运行的孤儿 QEMU） */
  async qmpCommand(id, execute, args = undefined, timeoutMs = 4000) {
    const resolvedId = this.resolveVmId(id);
    const entry = resolvedId ? this._running.get(resolvedId) : null;
    const qmpPort = entry ? entry.qmpPort : 4444;
    return new Promise((resolve) => {
      const sock = net.createConnection({ host: '127.0.0.1', port: qmpPort });
      let buf = '';
      let phase = 0; // 0: greeting -> 1: qmp_capabilities -> 2: command
      const timer = setTimeout(() => {
        sock.destroy();
        resolve({ ok: false, code: 'QMP_TIMEOUT', message: 'QMP 响应超时' });
      }, timeoutMs);
      const done = (res) => { clearTimeout(timer); sock.destroy(); resolve(res); };

      sock.on('error', (e) => {
        if (!entry) {
          done({ ok: false, code: 'VM_NOT_RUNNING', message: `虚拟机未运行且 QMP 端口 ${qmpPort} 不可连：${String(e.message || e)}` });
        } else {
          done({ ok: false, code: 'QMP_ERROR', message: String(e.message || e) });
        }
      });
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

  /** 通过 QMP 静默截屏并直接转为 PNG（不依赖可视化窗口打开，纯 Node 零外部依赖） */
  async screenshotVm(id, customOutPath = null) {
    const resolvedId = this.resolveVmId(id);
    const vm = resolvedId ? this.getVm(resolvedId) : null;
    const baseDir = vm && vm.diskPath
      ? path.dirname(vm.diskPath)
      : path.join(this.getSettings().storageRoot, '_shots');
    fs.mkdirSync(baseDir, { recursive: true });
    const pngPath = customOutPath
      ? path.resolve(String(customOutPath))
      : path.join(baseDir, 'screen.png');
    fs.mkdirSync(path.dirname(pngPath), { recursive: true });
    const ppmPath = pngPath.replace(/\.png$/i, '') + '.tmp.ppm';

    const r = await this.qmpCommand(resolvedId, 'screendump', { filename: ppmPath }, 6000);
    if (!r.ok) return r;
    if (!fs.existsSync(ppmPath)) {
      return { ok: false, code: 'SCREENSHOT_MISSING', message: 'QMP screendump 未生成文件' };
    }
    try {
      const { width, height } = convertPpmToPng(ppmPath, pngPath);
      this._lastScreenSize.set(resolvedId || '__default__', { width, height });
      try { fs.unlinkSync(ppmPath); } catch {}
      return { ok: true, id: resolvedId || 'qmp-4444', path: pngPath, _visionImagePath: pngPath, width, height, format: 'png' };
    } catch (e) {
      return { ok: false, code: 'PNG_CONVERT_FAILED', message: `PPM 转 PNG 失败：${String(e.message || e)}`, ppmPath };
    }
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

// ── 零依赖纯 Node PPM (P6 二进制 RGB) → PNG 转换器 ──
const CRC32_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) c = CRC32_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const typeBuf = Buffer.from(type, 'ascii');
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(Buffer.concat([typeBuf, data])), 0);
  return Buffer.concat([len, typeBuf, data, crcBuf]);
}

export function convertPpmToPng(ppmPath, pngPath) {
  const raw = fs.readFileSync(ppmPath);
  let i = 0;
  const tokens = [];
  while (tokens.length < 4 && i < raw.length) {
    while (i < raw.length && (raw[i] === 0x20 || raw[i] === 0x09 || raw[i] === 0x0a || raw[i] === 0x0d)) i++;
    if (raw[i] === 0x23) { // '#' comment
      while (i < raw.length && raw[i] !== 0x0a) i++;
      continue;
    }
    const start = i;
    while (i < raw.length && raw[i] !== 0x20 && raw[i] !== 0x09 && raw[i] !== 0x0a && raw[i] !== 0x0d) i++;
    tokens.push(raw.slice(start, i).toString('ascii'));
  }
  if (tokens[0] !== 'P6') throw new Error(`不支持的 PPM 格式: ${tokens[0]}`);
  const width = Number(tokens[1]);
  const height = Number(tokens[2]);
  if (!Number.isInteger(width) || !Number.isInteger(height) || width <= 0 || height <= 0) {
    throw new Error(`非法 PPM 尺寸: ${tokens[1]}x${tokens[2]}`);
  }
  // 跳过 maxval 后的单个空白字节
  i += 1;
  const rowBytes = width * 3;
  const scanlines = Buffer.alloc((rowBytes + 1) * height);
  for (let y = 0; y < height; y++) {
    const dstOff = y * (rowBytes + 1);
    scanlines[dstOff] = 0; // filter type 0 (None)
    raw.copy(scanlines, dstOff + 1, i + y * rowBytes, i + (y + 1) * rowBytes);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // color type RGB
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;
  const idat = zlib.deflateSync(scanlines, { level: 1 });
  const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  const png = Buffer.concat([sig, pngChunk('IHDR', ihdr), pngChunk('IDAT', idat), pngChunk('IEND', Buffer.alloc(0))]);
  fs.writeFileSync(pngPath, png);
  return { width, height };
}
