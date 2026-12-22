// src/security/granted-read-paths.mjs —— Phase 2 会话级外部文件只读白名单单一事实源
//
// ★ 安全红线（RFC §4 第 4 条）：
//   1. 严格仅限只读工具（read_file / list_dir / glob / grep / read_file_range / grep_files / glob_files），
//      绝不向任何写工具（write_file / edit_file / patch_file）开放工作区外路径；
//   2. 纯 Node.js 内置模块实现二进制 MS-SHLLINK (.lnk) 解析（零外部进程、零 shell 注入、fail-closed）；
//   3. 对原始路径、.lnk 目标、fs.realpathSync 物理路径实施多道敏感黑名单校验，
//      彻底阻断「外层合法路径 / .lnk / symlink / NTFS Junction → ~/.ssh / %APPDATA% / dataDir / token.txt」逃逸；
//   4. 会话级严格隔离 + 有界 LRU（maxSessions / maxPathsPerSession）+ TTL 自动过期。

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

export const MAX_TURN_GRANTED_READ_PATHS = 16;
export const DEFAULT_MAX_SESSIONS = 64;
export const DEFAULT_MAX_PATHS_PER_SESSION = 32;
export const DEFAULT_GRANT_TTL_MS = 6 * 3600 * 1000;

const IS_WIN = process.platform === 'win32';
const LNK_MAX_READ_BYTES = 64 * 1024;
const LNK_HEADER_SIZE = 0x4c;
// MS-SHLLINK CLSID {00021401-0000-0000-C000-000000000046} (mixed-endian binary layout)
const LNK_CLSID = Buffer.from([
  0x01, 0x14, 0x02, 0x00,
  0x00, 0x00,
  0x00, 0x00,
  0xc0, 0x00,
  0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
]);

const LNK_FLAG_HAS_IDLIST = 0x00000001;
const LNK_FLAG_HAS_LINKINFO = 0x00000002;
const LNK_FLAG_HAS_NAME = 0x00000004;
const LNK_FLAG_HAS_RELATIVE_PATH = 0x00000008;
const LNK_FLAG_IS_UNICODE = 0x00000080;
const LNK_FLAG_FORCE_NO_LINKINFO = 0x00000100;

const SENSITIVE_DIR_NAMES = new Set([
  '.ssh',
  '.gnupg',
  '.aws',
  '.kube',
  '.azure',
]);

const BLOCKED_PATH_FRAGMENTS = [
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
  '/appdata/local/google/chrome/user data/',
  '/appdata/local/microsoft/edge/user data/',
  '/appdata/local/bravesoftware/',
  '/appdata/local/mozilla/firefox/profiles/',
  '/windows/system32/config/',
  '/windows/system32/drivers/etc/',
];

const SENSITIVE_FILE_NAMES = new Set([
  'token.txt',
  'auth-token.txt',
  'credentials.json',
  'secrets.json',
  'id_rsa',
  'id_ed25519',
  'id_ecdsa',
  'id_dsa',
  'known_hosts',
  '.npmrc',
  '.pypirc',
  '.netrc',
  'sam',
  'security',
  'ntds.dit',
]);

const SENSITIVE_EXTS = new Set([
  '.pem',
  '.key',
  '.p12',
  '.pfx',
  '.jks',
  '.keystore',
  '.ppk',
  '.kdbx',
  '.secret',
]);

function normCmp(p) {
  const r = path.resolve(String(p || ''));
  return IS_WIN ? r.toLowerCase() : r;
}

function isWithinRoot(targetPath, rootPath) {
  const rel = path.relative(normCmp(rootPath), normCmp(targetPath));
  return rel === '' || (!rel.startsWith('..') && !path.isAbsolute(rel));
}

function tryRealpath(p) {
  try {
    return fs.realpathSync(p);
  } catch {
    return path.resolve(p);
  }
}

function isUncOrDeviceRaw(raw) {
  const s = String(raw || '');
  if (/^(?:\\\\|\/\/)/.test(s)) return true;
  if (/^(?:\\\?\?\\|\/\?\?\/)/.test(s)) return true;
  if (/^\\\\[.?]\\/.test(s) || /^\/\/[.?]\//.test(s)) return true;
  return false;
}

function hasControlChars(raw) {
  return /[\x00-\x1f\x7f]/.test(String(raw || ''));
}

function isAbsoluteLocalPath(raw) {
  const s = String(raw || '');
  if (!s || isUncOrDeviceRaw(s)) return false;
  if (IS_WIN) {
    return /^[A-Za-z]:[\\/]/.test(s);
  }
  return path.isAbsolute(s);
}

function hasWindowsAdsColon(raw) {
  if (!IS_WIN) return false;
  const s = String(raw || '');
  const rest = /^[A-Za-z]:/.test(s) ? s.slice(2) : s;
  return rest.includes(':');
}

function decodeAnsiBytes(subBuf) {
  if (!subBuf || subBuf.length === 0) return '';
  let allAscii = true;
  for (let i = 0; i < subBuf.length; i++) {
    if (subBuf[i] >= 0x80) {
      allAscii = false;
      break;
    }
  }
  if (allAscii) return subBuf.toString('ascii');
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(subBuf);
  } catch {
    try {
      return new TextDecoder('gb18030').decode(subBuf);
    } catch {
      return subBuf.toString('latin1');
    }
  }
}

function readNullTermAnsi(buf, start, limit) {
  if (start < 0 || start >= limit) return null;
  let end = start;
  while (end < limit && buf[end] !== 0) end++;
  if (end >= limit) return null; // 缺少 NUL 终止符，判损坏
  return decodeAnsiBytes(buf.subarray(start, end));
}

function readNullTermUtf16LE(buf, start, limit) {
  if (start < 0 || start + 2 > limit) return null;
  let end = start;
  while (end + 1 < limit) {
    if (buf[end] === 0 && buf[end + 1] === 0) {
      return buf.toString('utf16le', start, end);
    }
    end += 2;
  }
  return null; // 缺少 UTF-16LE NUL 终止符，判损坏
}

function joinLinkBaseAndSuffix(basePath, suffix) {
  const b = String(basePath || '');
  const s = String(suffix || '');
  if (!b) return '';
  if (!s) return b;
  if (b.endsWith('\\') || b.endsWith('/')) {
    return b + s.replace(/^[\\/]+/, '');
  }
  return b + '\\' + s.replace(/^[\\/]+/, '');
}

/**
 * 纯 Node 二进制解析 Windows Shell Link (.lnk) 目标路径（MS-SHLLINK 规范，零外部进程）。
 * 任何损坏、截断、UNC 网络路径或无法解析出本地绝对目标路径均 fail-closed 返回 { ok: false, reason, code }。
 *
 * @param {string} lnkFilePath
 * @returns {{ ok: true, targetPath: string, source: 'linkInfo' | 'relativePath', relativePath: string | null } | { ok: false, reason: string, code: string }}
 */
export function parseWindowsLnkTarget(lnkFilePath) {
  if (typeof lnkFilePath !== 'string' || !lnkFilePath.trim()) {
    return { ok: false, code: 'LNK_INVALID_PATH', reason: '快捷方式路径无效' };
  }
  if (hasControlChars(lnkFilePath) || isUncOrDeviceRaw(lnkFilePath)) {
    return { ok: false, code: 'LNK_INVALID_PATH', reason: '快捷方式路径含非法字符或网络路径' };
  }

  let fd;
  let buf;
  let bytesRead = 0;
  try {
    const absLnk = path.resolve(lnkFilePath);
    const st = fs.statSync(absLnk);
    if (!st.isFile()) {
      return { ok: false, code: 'LNK_NOT_FILE', reason: '快捷方式目标不是普通文件' };
    }
    const toRead = Math.min(Math.max(0, st.size), LNK_MAX_READ_BYTES);
    if (toRead < LNK_HEADER_SIZE) {
      return { ok: false, code: 'LNK_TRUNCATED_HEADER', reason: '快捷方式文件过短，缺少有效 ShellLinkHeader' };
    }
    fd = fs.openSync(absLnk, 'r');
    buf = Buffer.allocUnsafe(toRead);
    let total = 0;
    while (total < toRead) {
      const n = fs.readSync(fd, buf, total, toRead - total, total);
      if (n <= 0) break;
      total += n;
    }
    bytesRead = total;
  } catch (err) {
    return {
      ok: false,
      code: 'LNK_READ_FAILED',
      reason: '读取快捷方式失败: ' + String((err && err.message) || err).slice(0, 120),
    };
  } finally {
    if (fd !== undefined) {
      try { fs.closeSync(fd); } catch { /* ignore */ }
    }
  }

  if (bytesRead < LNK_HEADER_SIZE) {
    return { ok: false, code: 'LNK_TRUNCATED_HEADER', reason: '快捷方式头部不完整' };
  }

  const headerSize = buf.readUInt32LE(0);
  if (headerSize !== LNK_HEADER_SIZE) {
    return { ok: false, code: 'LNK_BAD_HEADER', reason: '快捷方式 HeaderSize 校验失败（必须为 0x4C）' };
  }
  if (!buf.subarray(4, 20).equals(LNK_CLSID)) {
    return { ok: false, code: 'LNK_BAD_CLSID', reason: '快捷方式 LinkCLSID 校验失败' };
  }

  const linkFlags = buf.readUInt32LE(20);
  const isUnicode = Boolean(linkFlags & LNK_FLAG_IS_UNICODE);
  const forceNoLinkInfo = Boolean(linkFlags & LNK_FLAG_FORCE_NO_LINKINFO);
  let offset = LNK_HEADER_SIZE;

  // 1. 跳过 LinkTargetIDList（bit 0）
  if (linkFlags & LNK_FLAG_HAS_IDLIST) {
    if (offset + 2 > bytesRead) {
      return { ok: false, code: 'LNK_TRUNCATED_IDLIST', reason: '快捷方式 LinkTargetIDList 截断' };
    }
    const idListSize = buf.readUInt16LE(offset);
    offset += 2 + idListSize;
    if (offset > bytesRead) {
      return { ok: false, code: 'LNK_TRUNCATED_IDLIST', reason: '快捷方式 LinkTargetIDList 越界' };
    }
  }

  // 2. 解析 LinkInfo（bit 1）
  let linkInfoTarget = '';
  if (linkFlags & LNK_FLAG_HAS_LINKINFO) {
    if (offset + 28 > bytesRead) {
      return { ok: false, code: 'LNK_TRUNCATED_LINKINFO', reason: '快捷方式 LinkInfo 头截断' };
    }
    const liStart = offset;
    const liSize = buf.readUInt32LE(liStart);
    const liHeaderSize = buf.readUInt32LE(liStart + 4);
    const liFlags = buf.readUInt32LE(liStart + 8);
    if (liSize < 28 || liHeaderSize < 28 || liHeaderSize > liSize || liStart + liSize > bytesRead) {
      return { ok: false, code: 'LNK_CORRUPT_LINKINFO', reason: '快捷方式 LinkInfo 长度字段损坏' };
    }
    const liEnd = liStart + liSize;

    if (!forceNoLinkInfo) {
      const hasLocalBase = Boolean(liFlags & 0x01);
      const hasCommonNetwork = Boolean(liFlags & 0x02);

      if (hasCommonNetwork && !hasLocalBase) {
        return { ok: false, code: 'LNK_UNC_BLOCKED', reason: '禁止解析指向网络 UNC 共享的快捷方式' };
      }

      if (hasLocalBase) {
        const localBaseOffset = buf.readUInt32LE(liStart + 16);
        const commonSuffixOffset = buf.readUInt32LE(liStart + 24);
        const hasUnicodeOffsets = liHeaderSize >= 0x24;
        const localBaseOffsetUnicode = hasUnicodeOffsets ? buf.readUInt32LE(liStart + 28) : 0;
        const commonSuffixOffsetUnicode = hasUnicodeOffsets ? buf.readUInt32LE(liStart + 32) : 0;

        let localBase = null;
        if (hasUnicodeOffsets && localBaseOffsetUnicode >= liHeaderSize && localBaseOffsetUnicode < liSize) {
          localBase = readNullTermUtf16LE(buf, liStart + localBaseOffsetUnicode, liEnd);
          if (localBase === null) {
            return { ok: false, code: 'LNK_CORRUPT_LINKINFO', reason: '快捷方式 LocalBasePathUnicode 损坏' };
          }
        } else if (localBaseOffset >= liHeaderSize && localBaseOffset < liSize) {
          localBase = readNullTermAnsi(buf, liStart + localBaseOffset, liEnd);
          if (localBase === null) {
            return { ok: false, code: 'LNK_CORRUPT_LINKINFO', reason: '快捷方式 LocalBasePath 损坏' };
          }
        } else if (localBaseOffset !== 0) {
          return { ok: false, code: 'LNK_CORRUPT_LINKINFO', reason: '快捷方式 LocalBasePath 偏移越界' };
        }

        let commonSuffix = '';
        if (hasUnicodeOffsets && commonSuffixOffsetUnicode >= liHeaderSize && commonSuffixOffsetUnicode < liSize) {
          const parsedSuffix = readNullTermUtf16LE(buf, liStart + commonSuffixOffsetUnicode, liEnd);
          if (parsedSuffix === null) {
            return { ok: false, code: 'LNK_CORRUPT_LINKINFO', reason: '快捷方式 CommonPathSuffixUnicode 损坏' };
          }
          commonSuffix = parsedSuffix;
        } else if (commonSuffixOffset >= liHeaderSize && commonSuffixOffset < liSize) {
          const parsedSuffix = readNullTermAnsi(buf, liStart + commonSuffixOffset, liEnd);
          if (parsedSuffix === null) {
            return { ok: false, code: 'LNK_CORRUPT_LINKINFO', reason: '快捷方式 CommonPathSuffix 损坏' };
          }
          commonSuffix = parsedSuffix;
        } else if (commonSuffixOffset !== 0) {
          return { ok: false, code: 'LNK_CORRUPT_LINKINFO', reason: '快捷方式 CommonPathSuffix 偏移越界' };
        }

        if (localBase) {
          if (isUncOrDeviceRaw(localBase) || isUncOrDeviceRaw(commonSuffix)) {
            return { ok: false, code: 'LNK_UNC_BLOCKED', reason: '禁止解析指向网络 UNC 或设备路径的快捷方式' };
          }
          linkInfoTarget = joinLinkBaseAndSuffix(localBase, commonSuffix);
        } else if (hasCommonNetwork) {
          return { ok: false, code: 'LNK_UNC_BLOCKED', reason: '快捷方式缺少本地路径且含网络共享标志，已拒绝' };
        }
      }
    }

    offset = liEnd;
  }

  // 3. 解析 StringData 中的 NAME_STRING（跳过）与 RELATIVE_PATH（辅助解析相对路径）
  const readCountedString = () => {
    if (offset + 2 > bytesRead) return { ok: false };
    const countChars = buf.readUInt16LE(offset);
    offset += 2;
    const byteLen = isUnicode ? countChars * 2 : countChars;
    if (offset + byteLen > bytesRead) return { ok: false };
    const val = isUnicode
      ? buf.toString('utf16le', offset, offset + byteLen)
      : decodeAnsiBytes(buf.subarray(offset, offset + byteLen));
    offset += byteLen;
    return { ok: true, value: val };
  };

  if (linkFlags & LNK_FLAG_HAS_NAME) {
    const r = readCountedString();
    if (!r.ok) {
      return { ok: false, code: 'LNK_TRUNCATED_STRINGDATA', reason: '快捷方式 StringData(NAME) 截断' };
    }
  }

  let relativePath = '';
  if (linkFlags & LNK_FLAG_HAS_RELATIVE_PATH) {
    const r = readCountedString();
    if (!r.ok) {
      return { ok: false, code: 'LNK_TRUNCATED_STRINGDATA', reason: '快捷方式 StringData(RELATIVE_PATH) 截断' };
    }
    relativePath = r.value || '';
  }

  // 4. 确定并严格校验最终本地目标路径（fail-closed）
  let candidate = '';
  let source = 'linkInfo';
  if (linkInfoTarget) {
    candidate = linkInfoTarget;
    source = 'linkInfo';
  } else if (relativePath) {
    if (hasControlChars(relativePath) || isUncOrDeviceRaw(relativePath)) {
      return { ok: false, code: 'LNK_UNC_BLOCKED', reason: '快捷方式相对路径包含非法字符或网络路径' };
    }
    candidate = path.resolve(path.dirname(path.resolve(lnkFilePath)), relativePath);
    source = 'relativePath';
  } else {
    return { ok: false, code: 'LNK_NO_LOCAL_TARGET', reason: '快捷方式不包含有效的本地目标路径' };
  }

  if (hasControlChars(candidate) || isUncOrDeviceRaw(candidate) || hasWindowsAdsColon(candidate)) {
    return { ok: false, code: 'LNK_UNC_BLOCKED', reason: '快捷方式目标指向非法/UNC/设备路径' };
  }
  if (!isAbsoluteLocalPath(candidate)) {
    return { ok: false, code: 'LNK_NON_LOCAL_TARGET', reason: '快捷方式目标不是本地绝对路径' };
  }

  return {
    ok: true,
    targetPath: path.resolve(candidate),
    source,
    relativePath: relativePath || null,
  };
}

/**
 * 细粒度检查外部路径是否命中敏感/危险黑名单。
 *
 * @param {string} targetPath
 * @param {string[]} [extraSensitiveDirs]
 * @returns {{ blocked: boolean, code?: string, reason?: string }}
 */
export function inspectBlockedExternalPath(targetPath, extraSensitiveDirs = []) {
  if (typeof targetPath !== 'string' || !targetPath.trim()) {
    return { blocked: true, code: 'INVALID_PATH', reason: '路径不能为空' };
  }
  if (hasControlChars(targetPath)) {
    return { blocked: true, code: 'CONTROL_CHAR_BLOCKED', reason: '路径包含空字节或控制字符' };
  }
  const trimmed = targetPath.trim();
  if (isUncOrDeviceRaw(trimmed)) {
    return { blocked: true, code: 'UNC_OR_DEVICE_BLOCKED', reason: '禁止访问网络 UNC 路径或系统设备路径' };
  }
  if (hasWindowsAdsColon(trimmed)) {
    return { blocked: true, code: 'ADS_BLOCKED', reason: '禁止访问含 NTFS 备用数据流（ADS）的路径' };
  }
  if (/^%(?:appdata|localappdata)%(?:[\\/]|$)/i.test(trimmed)) {
    return { blocked: true, code: 'APPDATA_BLOCKED', reason: '禁止访问 %APPDATA% / %LOCALAPPDATA% 敏感目录' };
  }

  const rawSlashLower = trimmed.replace(/\\/g, '/').toLowerCase();
  const rawSlashTrail = rawSlashLower.endsWith('/') ? rawSlashLower : (rawSlashLower + '/');
  if (/^\/(?:etc|root|proc|sys)\//.test(rawSlashTrail)) {
    return { blocked: true, code: 'SYSTEM_DIR_BLOCKED', reason: '禁止访问系统高危目录（/etc / /root / /proc / /sys）' };
  }

  const resolved = path.resolve(trimmed);
  if (isUncOrDeviceRaw(resolved)) {
    return { blocked: true, code: 'UNC_OR_DEVICE_BLOCKED', reason: '解析后路径为网络 UNC 或设备路径' };
  }

  const slashLower = resolved.replace(/\\/g, '/').toLowerCase();
  const slashTrail = slashLower.endsWith('/') ? slashLower : (slashLower + '/');

  // 1. 严禁授予盘符根目录（如 C:\、D:\、/）
  const parsed = path.parse(resolved);
  if (parsed.root && normCmp(resolved) === normCmp(parsed.root)) {
    return { blocked: true, code: 'DRIVE_ROOT_BLOCKED', reason: '严禁整盘根目录授权' };
  }

  // 2. 严禁授予用户主目录根本身及其任意祖先目录（如 C:\Users、/Users、/home）
  const homeDir = os.homedir();
  if (homeDir) {
    const homeAbs = path.resolve(homeDir);
    const homeReal = tryRealpath(homeAbs);
    if (isWithinRoot(homeAbs, resolved) || isWithinRoot(homeReal, resolved)) {
      return { blocked: true, code: 'HOMEDIR_ROOT_BLOCKED', reason: '严禁授予用户主目录根或其祖先目录' };
    }
  }
  if (slashLower === '/users' || slashLower === '/home' || /^[a-z]:\/users$/i.test(slashLower)) {
    return { blocked: true, code: 'HOMEDIR_ROOT_BLOCKED', reason: '严禁授予系统用户总目录' };
  }

  // 3. 严禁授予系统高危目录及其全部子路径（C:\Windows / %WINDIR% / %SystemRoot% / /etc / /root / /proc / /sys）
  for (const envKey of ['WINDIR', 'SystemRoot']) {
    const envVal = typeof process.env[envKey] === 'string' ? process.env[envKey].trim() : '';
    if (!envVal) continue;
    const winAbs = path.resolve(envVal);
    const winReal = tryRealpath(winAbs);
    if (
      isWithinRoot(resolved, winAbs) || isWithinRoot(resolved, winReal)
      || isWithinRoot(winAbs, resolved) || isWithinRoot(winReal, resolved)
    ) {
      return { blocked: true, code: 'SYSTEM_DIR_BLOCKED', reason: '禁止访问 Windows 系统目录' };
    }
  }
  if (/^[a-z]:\/windows\//.test(slashTrail) || /^(?:[a-z]:)?\/(?:etc|root|proc|sys)\//.test(slashTrail)) {
    return { blocked: true, code: 'SYSTEM_DIR_BLOCKED', reason: '禁止访问系统高危目录' };
  }

  // 4. os.tmpdir() 根本身及其祖先目录（含 AppData / AppData\Local）严禁整目录授予；
  //    仅 os.tmpdir() 内部的子目录/普通临时文件可豁免 AppData 拦截并继续走后续敏感校验
  const tmpDir = os.tmpdir();
  let isStrictlyInsideOsTmp = false;
  if (tmpDir) {
    const tmpAbs = path.resolve(tmpDir);
    const tmpReal = tryRealpath(tmpAbs);
    if (isWithinRoot(tmpAbs, resolved) || isWithinRoot(tmpReal, resolved)) {
      return { blocked: true, code: 'TEMP_ROOT_BLOCKED', reason: '严禁整目录授予系统临时目录根或其祖先目录' };
    }
    isStrictlyInsideOsTmp = (
      (isWithinRoot(resolved, tmpAbs) && normCmp(resolved) !== normCmp(tmpAbs))
      || (isWithinRoot(resolved, tmpReal) && normCmp(resolved) !== normCmp(tmpReal))
    );
  }

  // 5. AppData / %APPDATA% / %LOCALAPPDATA% 全面拦截（含 Roaming / LocalLow / Credentials / Vault / Protect / 浏览器目录等），
  //    仅放行位于当前进程 os.tmpdir() 内部的非敏感临时子路径
  const envAppData = typeof process.env.APPDATA === 'string' ? process.env.APPDATA.trim() : '';
  if (envAppData) {
    const appDataAbs = path.resolve(envAppData);
    const appDataReal = tryRealpath(appDataAbs);
    if (
      isWithinRoot(resolved, appDataAbs) || isWithinRoot(resolved, appDataReal)
      || isWithinRoot(appDataAbs, resolved) || isWithinRoot(appDataReal, resolved)
    ) {
      return { blocked: true, code: 'APPDATA_BLOCKED', reason: '禁止访问 %APPDATA% 敏感目录或其祖先目录' };
    }
  }
  const envLocalAppData = typeof process.env.LOCALAPPDATA === 'string' ? process.env.LOCALAPPDATA.trim() : '';
  if (envLocalAppData) {
    const localAbs = path.resolve(envLocalAppData);
    const localReal = tryRealpath(localAbs);
    if (isWithinRoot(localAbs, resolved) || isWithinRoot(localReal, resolved)) {
      return { blocked: true, code: 'APPDATA_BLOCKED', reason: '禁止授予 %LOCALAPPDATA% 根或其祖先目录' };
    }
    if ((isWithinRoot(resolved, localAbs) || isWithinRoot(resolved, localReal)) && !isStrictlyInsideOsTmp) {
      return { blocked: true, code: 'APPDATA_BLOCKED', reason: '禁止访问 %LOCALAPPDATA% 敏感目录' };
    }
  }
  if (slashTrail.includes('/appdata/') && !isStrictlyInsideOsTmp) {
    return { blocked: true, code: 'APPDATA_BLOCKED', reason: '禁止访问 AppData 敏感目录（含 Local / LocalLow / Roaming / Credentials / Vault）' };
  }

  // 6. extraSensitiveDirs（如 Core dataDir）：同时禁止访问其自身/子路径，及包含它的任意祖先目录（防借父目录读走 token.txt / config.json）
  if (Array.isArray(extraSensitiveDirs)) {
    for (const dir of extraSensitiveDirs) {
      if (typeof dir !== 'string' || !dir.trim()) continue;
      const dAbs = path.resolve(dir.trim());
      const dReal = tryRealpath(dAbs);
      if (isWithinRoot(resolved, dAbs) || isWithinRoot(resolved, dReal)) {
        return { blocked: true, code: 'SENSITIVE_DIR_BLOCKED', reason: '禁止访问受保护的核心数据目录' };
      }
      if (isWithinRoot(dAbs, resolved) || isWithinRoot(dReal, resolved)) {
        return { blocked: true, code: 'SENSITIVE_ANCESTOR_BLOCKED', reason: '严禁授予包含受保护核心数据目录的祖先目录' };
      }
    }
  }

  // 7. 敏感目录片段硬拒（Windows 大小写不敏感）
  for (const frag of BLOCKED_PATH_FRAGMENTS) {
    if (slashTrail.includes(frag)) {
      return { blocked: true, code: 'SENSITIVE_DIR_BLOCKED', reason: '路径命中敏感系统或凭证目录黑名单: ' + frag };
    }
  }
  if (
    slashLower === '/etc/shadow' || slashLower.endsWith('/etc/shadow') || slashTrail.includes('/etc/shadow/')
    || slashLower === '/etc/passwd' || slashLower.endsWith('/etc/passwd') || slashTrail.includes('/etc/passwd/')
  ) {
    return { blocked: true, code: 'SENSITIVE_FILE_BLOCKED', reason: '禁止访问系统账户敏感文件' };
  }

  // 6. 敏感目录段与敏感文件名/扩展名硬拒（对齐并强化 coder-tools.mjs isSensitivePath）
  const segments = slashLower.split('/').filter(Boolean);
  if (!segments.length) {
    return { blocked: true, code: 'INVALID_PATH', reason: '无效路径' };
  }
  for (let i = 0; i < segments.length - 1; i++) {
    if (SENSITIVE_DIR_NAMES.has(segments[i])) {
      return { blocked: true, code: 'SENSITIVE_DIR_BLOCKED', reason: '路径包含敏感凭证目录: ' + segments[i] };
    }
  }

  const rawBase = segments[segments.length - 1];
  const baseCandidates = IS_WIN
    ? [rawBase, rawBase.replace(/[. ]+$/, '')]
    : [rawBase];
  for (const base of baseCandidates) {
    if (!base) continue;
    if (base === '.env' || base.startsWith('.env.')) {
      return { blocked: true, code: 'SENSITIVE_FILE_BLOCKED', reason: '禁止访问环境密钥文件: ' + rawBase };
    }
    if (SENSITIVE_FILE_NAMES.has(base)) {
      return { blocked: true, code: 'SENSITIVE_FILE_BLOCKED', reason: '禁止访问敏感凭证或密钥文件: ' + rawBase };
    }
    if (SENSITIVE_DIR_NAMES.has(base)) {
      return { blocked: true, code: 'SENSITIVE_DIR_BLOCKED', reason: '禁止访问敏感凭证目录: ' + rawBase };
    }
    if (/^id_(rsa|ed25519|ecdsa|dsa)(\..+)?$/.test(base) && !base.endsWith('.pub')) {
      return { blocked: true, code: 'SENSITIVE_FILE_BLOCKED', reason: '禁止访问 SSH 私钥文件: ' + rawBase };
    }
    if (/^auth[-_]?token(\..+)?$/.test(base)) {
      return { blocked: true, code: 'SENSITIVE_FILE_BLOCKED', reason: '禁止访问鉴权令牌文件: ' + rawBase };
    }
    if (/private[-_]?key/i.test(base)) {
      return { blocked: true, code: 'SENSITIVE_FILE_BLOCKED', reason: '禁止访问私钥文件: ' + rawBase };
    }
    const ext = path.extname(base);
    if (ext && SENSITIVE_EXTS.has(ext)) {
      return { blocked: true, code: 'SENSITIVE_FILE_BLOCKED', reason: '禁止访问密钥证书后缀文件: ' + ext };
    }
  }

  return { blocked: false };
}

/**
 * 判断外部路径是否命中敏感/危险黑名单（布尔接口）。
 *
 * @param {string} targetPath
 * @param {string[]} [extraSensitiveDirs]
 * @returns {boolean}
 */
export function isBlockedExternalPath(targetPath, extraSensitiveDirs = []) {
  return inspectBlockedExternalPath(targetPath, extraSensitiveDirs).blocked;
}

const SHELL_SENSITIVE_PATTERNS = [
  {
    re: /(?:^|[\s"'=;`&|<>\\/])\.(?:ssh|gnupg|aws|kube|azure)(?:[\\/]|[\s"'`;|&<>]|$)/i,
    reason: '禁止在 shell 命令中访问敏感凭证目录（.ssh / .gnupg / .aws / .kube / .azure）',
  },
  {
    re: /(?:%APPDATA%|%LOCALAPPDATA%[\\/](?:Microsoft[\\/](?:Credentials|Vault|Protect)|Google[\\/]Chrome|Microsoft[\\/]Edge|BraveSoftware|Mozilla[\\/]Firefox)|[\\/]AppData[\\/](?:Roaming|LocalLow|Local[\\/](?:Microsoft[\\/](?:Credentials|Vault|Protect)|Google[\\/]Chrome|Microsoft[\\/]Edge|BraveSoftware|Mozilla[\\/]Firefox)))/i,
    reason: '禁止在 shell 命令中读取 AppData / 凭证库 / 浏览器敏感数据',
  },
  {
    re: /(?:[\\/]Windows[\\/]System32[\\/]config[\\/](?:SAM|SECURITY|SYSTEM)|[\\/]ntds\.dit\b|\/etc\/shadow\b)/i,
    reason: '禁止在 shell 命令中访问系统安全注册表或账户凭证文件',
  },
  {
    re: /(?:^|[\s"'=;`&|<>\\/])(?:token\.txt|auth-token\.txt|id_rsa|id_ed25519|id_ecdsa|id_dsa|\.netrc|\.pypirc)(?:[\s"'`;|&<>]|$)/i,
    reason: '禁止在 shell 命令中读取令牌或私钥敏感文件',
  },
];

/**
 * 检查 shell 命令是否显式尝试读取敏感凭证路径或受保护的核心数据目录。
 *
 * @param {string} command
 * @param {string[]} [extraSensitiveDirs]
 * @returns {{ blocked: boolean, code?: string, reason?: string }}
 */
export function checkShellCommandSensitiveLeak(command, extraSensitiveDirs = []) {
  const cmd = String(command == null ? '' : command);
  if (!cmd.trim()) return { blocked: false };

  for (const rule of SHELL_SENSITIVE_PATTERNS) {
    if (rule.re.test(cmd)) {
      return { blocked: true, code: 'SHELL_SENSITIVE_PATH_BLOCKED', reason: rule.reason };
    }
  }

  if (Array.isArray(extraSensitiveDirs) && extraSensitiveDirs.length) {
    const cmdNorm = cmd.replace(/\\/g, '/').toLowerCase();
    for (const dir of extraSensitiveDirs) {
      if (typeof dir !== 'string' || !dir.trim()) continue;
      const dAbs = path.resolve(dir.trim()).replace(/\\/g, '/').toLowerCase().replace(/\/+$/, '');
      const dReal = tryRealpath(dir.trim()).replace(/\\/g, '/').toLowerCase().replace(/\/+$/, '');
      for (const candidate of (dReal !== dAbs ? [dAbs, dReal] : [dAbs])) {
        if (candidate.length < 4) continue;
        const idx = cmdNorm.indexOf(candidate);
        if (idx >= 0) {
          const nextCh = cmdNorm[idx + candidate.length] || '';
          if (!nextCh || nextCh === '/' || /[\s"'`;|&<>]/.test(nextCh)) {
            return {
              blocked: true,
              code: 'SHELL_SENSITIVE_PATH_BLOCKED',
              reason: '禁止在 shell 命令中访问受保护的核心数据目录',
            };
          }
        }
      }
    }
  }

  return { blocked: false };
}

/**
 * 断言 shell 命令未触及敏感凭证/核心数据目录；命中则抛带 code='SHELL_SENSITIVE_PATH_BLOCKED' 的异常。
 */
export function assertShellCommandNoSensitiveReadLeak(command, extraSensitiveDirs = []) {
  const chk = checkShellCommandSensitiveLeak(command, extraSensitiveDirs);
  if (chk.blocked) {
    const err = new Error(chk.reason || '禁止在 shell 命令中读取敏感凭证路径');
    err.code = chk.code || 'SHELL_SENSITIVE_PATH_BLOCKED';
    throw err;
  }
  return true;
}

function normalizeSensitiveDirsList(dirs) {
  if (!Array.isArray(dirs)) return [];
  const out = [];
  const seen = new Set();
  for (const d of dirs) {
    if (typeof d !== 'string' || !d.trim()) continue;
    const abs = path.resolve(d.trim());
    const key = normCmp(abs);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(abs);
  }
  return out;
}

function toPublicEntry(entry) {
  return {
    path: entry.path,
    kind: entry.kind,
    displayName: entry.displayName,
    grantedAt: entry.grantedAt,
  };
}

/**
 * 创建会话级有界 TTL 外部只读路径注册表。
 */
export function createGrantedReadPathRegistry({
  sensitiveDirs = [],
  maxSessions = DEFAULT_MAX_SESSIONS,
  maxPathsPerSession = DEFAULT_MAX_PATHS_PER_SESSION,
  ttlMs = DEFAULT_GRANT_TTL_MS,
  now = Date.now,
} = {}) {
  let sensitiveDirsList = normalizeSensitiveDirsList(sensitiveDirs);
  let maxSessionsCap = Math.max(1, Math.floor(Number(maxSessions) || DEFAULT_MAX_SESSIONS));
  let maxPathsCap = Math.max(1, Math.floor(Number(maxPathsPerSession) || DEFAULT_MAX_PATHS_PER_SESSION));
  let ttlMsCap = Math.max(1000, Math.floor(Number(ttlMs) || DEFAULT_GRANT_TTL_MS));
  let nowFn = typeof now === 'function' ? now : Date.now;

  /** @type {Map<string, Map<string, { path: string, kind: 'file' | 'dir', displayName: string, grantedAt: number, expiresAt: number }>>} */
  const sessions = new Map();

  function pruneSession(sid, nowTs) {
    const sessMap = sessions.get(sid);
    if (!sessMap) return null;
    for (const [k, entry] of sessMap.entries()) {
      if (!entry || entry.expiresAt <= nowTs) {
        sessMap.delete(k);
      }
    }
    if (sessMap.size === 0) {
      sessions.delete(sid);
      return null;
    }
    return sessMap;
  }

  function touchSessionMap(sid, nowTs) {
    let sessMap = pruneSession(sid, nowTs);
    if (sessMap) {
      // 刷新会话 LRU 顺序
      sessions.delete(sid);
      sessions.set(sid, sessMap);
      return sessMap;
    }
    sessMap = new Map();
    sessions.set(sid, sessMap);
    while (sessions.size > maxSessionsCap) {
      const oldestSid = sessions.keys().next().value;
      if (oldestSid === sid) break;
      sessions.delete(oldestSid);
    }
    return sessMap;
  }

  function putEntry(sid, realPath, kind, nowTs, expiresAtOverride = null) {
    const sessMap = touchSessionMap(sid, nowTs);
    const key = normCmp(realPath);
    if (sessMap.has(key)) {
      sessMap.delete(key);
    }
    while (sessMap.size >= maxPathsCap) {
      const oldestKey = sessMap.keys().next().value;
      if (oldestKey === undefined) break;
      sessMap.delete(oldestKey);
    }
    const entry = {
      path: realPath,
      kind,
      displayName: path.basename(realPath) || realPath,
      grantedAt: nowTs,
      expiresAt: Number.isFinite(expiresAtOverride) ? expiresAtOverride : (nowTs + ttlMsCap),
    };
    sessMap.set(key, entry);
    return entry;
  }

  function grant(sessionId, rawPaths) {
    const sid = String(sessionId || '').trim();
    if (!sid) {
      return {
        ok: false,
        sessionId: '',
        granted: [],
        rejected: [],
        code: 'INVALID_SESSION_ID',
        error: 'sessionId 不能为空',
      };
    }
    if (!Array.isArray(rawPaths)) {
      return {
        ok: false,
        sessionId: sid,
        granted: [],
        rejected: [],
        code: 'INVALID_PATHS',
        error: 'paths 必须是数组',
      };
    }

    const nowTs = nowFn();
    const granted = [];
    const rejected = [];

    for (const raw of rawPaths) {
      if (typeof raw !== 'string' || !raw.trim()) {
        rejected.push({ path: String(raw ?? ''), reason: '路径不能为空', code: 'INVALID_PATH' });
        continue;
      }
      if (hasControlChars(raw)) {
        rejected.push({ path: raw, reason: '路径包含空字节或控制字符', code: 'CONTROL_CHAR_BLOCKED' });
        continue;
      }

      const rawTrimmed = raw.trim();
      if (isUncOrDeviceRaw(rawTrimmed)) {
        rejected.push({ path: rawTrimmed, reason: '禁止授予网络 UNC 或设备路径', code: 'UNC_OR_DEVICE_BLOCKED' });
        continue;
      }
      if (!isAbsoluteLocalPath(rawTrimmed)) {
        rejected.push({ path: rawTrimmed, reason: '外部只读授权路径必须是本地绝对路径', code: 'NOT_ABSOLUTE' });
        continue;
      }

      // 1. 原始路径敏感黑名单检查
      const rawCheck = inspectBlockedExternalPath(rawTrimmed, sensitiveDirsList);
      if (rawCheck.blocked) {
        rejected.push({ path: rawTrimmed, reason: rawCheck.reason, code: rawCheck.code });
        continue;
      }

      // 2. .lnk 快捷方式解析（fail-closed）
      const isLnk = /\.lnk$/i.test(rawTrimmed);
      let candidateTarget = path.resolve(rawTrimmed);
      if (isLnk) {
        // 先校验 .lnk 文件本身真实物理路径未指向敏感目录
        let lnkReal;
        try {
          lnkReal = fs.realpathSync(candidateTarget);
        } catch {
          rejected.push({ path: rawTrimmed, reason: '快捷方式文件不存在或无法解析', code: 'LNK_BLOCKED' });
          continue;
        }
        const lnkSelfCheck = inspectBlockedExternalPath(lnkReal, sensitiveDirsList);
        if (lnkSelfCheck.blocked) {
          rejected.push({ path: rawTrimmed, reason: '快捷方式文件位于受限目录: ' + lnkSelfCheck.reason, code: 'LNK_BLOCKED' });
          continue;
        }
        const parsed = parseWindowsLnkTarget(lnkReal);
        if (!parsed.ok) {
          rejected.push({ path: rawTrimmed, reason: parsed.reason || '快捷方式解析失败', code: 'LNK_BLOCKED' });
          continue;
        }
        if (/\.lnk$/i.test(parsed.targetPath)) {
          rejected.push({ path: rawTrimmed, reason: '禁止链式快捷方式嵌套授权', code: 'LNK_BLOCKED' });
          continue;
        }
        const lnkTargetCheck = inspectBlockedExternalPath(parsed.targetPath, sensitiveDirsList);
        if (lnkTargetCheck.blocked) {
          rejected.push({
            path: rawTrimmed,
            reason: '快捷方式目标命中敏感黑名单: ' + lnkTargetCheck.reason,
            code: 'LNK_BLOCKED',
          });
          continue;
        }
        candidateTarget = parsed.targetPath;
      }

      // 3. 目标存在性检查（stat）+ 物理真实路径展开（realpath：展开 symlink / NTFS Junction）
      let st;
      try {
        st = fs.statSync(candidateTarget);
      } catch {
        rejected.push({
          path: rawTrimmed,
          reason: '目标路径不存在或无法访问',
          code: isLnk ? 'LNK_BLOCKED' : 'NOT_FOUND',
        });
        continue;
      }
      if (!st.isFile() && !st.isDirectory()) {
        rejected.push({
          path: rawTrimmed,
          reason: '仅允许对普通文件或目录授予只读权限',
          code: 'UNSUPPORTED_FILE_TYPE',
        });
        continue;
      }

      let realPath;
      try {
        realPath = fs.realpathSync(candidateTarget);
      } catch {
        rejected.push({
          path: rawTrimmed,
          reason: '无法解析目标物理真实路径',
          code: isLnk ? 'LNK_BLOCKED' : 'REALPATH_FAILED',
        });
        continue;
      }

      if (/\.lnk$/i.test(realPath)) {
        rejected.push({ path: rawTrimmed, reason: '真实目标不允许为 .lnk 文件', code: 'LNK_BLOCKED' });
        continue;
      }

      // 4. 真实物理路径二次敏感黑名单检查（阻断外层 symlink/junction/.lnk 逃逸至敏感目标）
      const realCheck = inspectBlockedExternalPath(realPath, sensitiveDirsList);
      if (realCheck.blocked) {
        rejected.push({
          path: rawTrimmed,
          reason: '真实目标路径命中敏感黑名单: ' + realCheck.reason,
          code: isLnk ? 'LNK_BLOCKED' : realCheck.code,
        });
        continue;
      }

      const kind = st.isDirectory() ? 'dir' : 'file';
      const entry = putEntry(sid, realPath, kind, nowTs);
      granted.push(toPublicEntry(entry));
    }

    return {
      ok: true,
      sessionId: sid,
      granted,
      rejected,
    };
  }

  function isAllowedForRead(sessionId, candidatePath) {
    const sid = String(sessionId || '').trim();
    if (!sid) {
      return { allowed: false, reason: '缺少 sessionId' };
    }
    const nowTs = nowFn();
    const sessMap = pruneSession(sid, nowTs);
    if (!sessMap || sessMap.size === 0) {
      return { allowed: false, reason: '当前会话无有效的外部只读授权' };
    }

    if (typeof candidatePath !== 'string' || !candidatePath.trim()) {
      return { allowed: false, reason: '候选路径为空' };
    }
    if (hasControlChars(candidatePath)) {
      return { allowed: false, reason: '路径包含空字节或控制字符' };
    }

    const rawTrimmed = candidatePath.trim();
    if (isUncOrDeviceRaw(rawTrimmed)) {
      return { allowed: false, reason: '禁止读取网络 UNC 或设备路径' };
    }
    if (/\.lnk$/i.test(rawTrimmed)) {
      return { allowed: false, reason: '工具读盘禁止绕经 .lnk 快捷方式' };
    }

    const rawCheck = inspectBlockedExternalPath(rawTrimmed, sensitiveDirsList);
    if (rawCheck.blocked) {
      return { allowed: false, reason: rawCheck.reason, code: rawCheck.code };
    }

    const absCandidate = path.resolve(rawTrimmed);
    let realCandidate;
    try {
      realCandidate = fs.realpathSync(absCandidate);
    } catch {
      return { allowed: false, reason: '目标路径不存在或无法解析真实路径' };
    }

    if (/\.lnk$/i.test(realCandidate)) {
      return { allowed: false, reason: '工具读盘禁止绕经 .lnk 快捷方式' };
    }

    // 关键安全线：即使外层普通目录已授权，目录内部指向敏感路径的 symlink 必须硬拒
    const realCheck = inspectBlockedExternalPath(realCandidate, sensitiveDirsList);
    if (realCheck.blocked) {
      return { allowed: false, reason: realCheck.reason, code: realCheck.code };
    }

    const realKey = normCmp(realCandidate);
    for (const entry of sessMap.values()) {
      if (!entry || entry.expiresAt <= nowTs) continue;
      if (entry.kind === 'file') {
        if (realKey === normCmp(entry.path)) {
          return {
            allowed: true,
            realPath: realCandidate,
            entry: toPublicEntry(entry),
          };
        }
      } else if (entry.kind === 'dir') {
        if (isWithinRoot(realCandidate, entry.path)) {
          return {
            allowed: true,
            realPath: realCandidate,
            entry: toPublicEntry(entry),
          };
        }
      }
    }

    return { allowed: false, reason: '路径不在当前会话只读授权白名单中' };
  }

  function list(sessionId) {
    const sid = String(sessionId || '').trim();
    if (!sid) return [];
    const sessMap = pruneSession(sid, nowFn());
    if (!sessMap) return [];
    return [...sessMap.values()].map(toPublicEntry);
  }

  function revoke(sessionId, targetPath = undefined) {
    const sid = String(sessionId || '').trim();
    if (!sid) return { ok: true, sessionId: '', revokedCount: 0 };
    const sessMap = sessions.get(sid);
    if (!sessMap) return { ok: true, sessionId: sid, revokedCount: 0 };

    if (targetPath === undefined || targetPath === null || String(targetPath).trim() === '') {
      const count = sessMap.size;
      sessions.delete(sid);
      return { ok: true, sessionId: sid, revokedCount: count };
    }

    const raw = String(targetPath).trim();
    const kAbs = normCmp(path.resolve(raw));
    const kReal = normCmp(tryRealpath(raw));
    let revokedCount = 0;
    if (sessMap.delete(kAbs)) revokedCount++;
    if (kReal !== kAbs && sessMap.delete(kReal)) revokedCount++;
    if (sessMap.size === 0) sessions.delete(sid);
    return { ok: true, sessionId: sid, revokedCount };
  }

  function copyGrants(fromSessionId, toSessionId) {
    const fromSid = String(fromSessionId || '').trim();
    const toSid = String(toSessionId || '').trim();
    if (!fromSid || !toSid || fromSid === toSid) {
      return {
        ok: true,
        fromSessionId: fromSid,
        toSessionId: toSid,
        copied: 0,
        granted: toSid ? list(toSid) : [],
      };
    }

    const nowTs = nowFn();
    const srcMap = pruneSession(fromSid, nowTs);
    if (!srcMap || srcMap.size === 0) {
      return {
        ok: true,
        fromSessionId: fromSid,
        toSessionId: toSid,
        copied: 0,
        granted: list(toSid),
      };
    }

    let copied = 0;
    const copiedEntries = [];
    for (const entry of srcMap.values()) {
      if (!entry || entry.expiresAt <= nowTs) continue;
      if (inspectBlockedExternalPath(entry.path, sensitiveDirsList).blocked) continue;
      const inserted = putEntry(toSid, entry.path, entry.kind, nowTs, Math.max(entry.expiresAt, nowTs + ttlMsCap));
      copied++;
      copiedEntries.push(toPublicEntry(inserted));
    }

    return {
      ok: true,
      fromSessionId: fromSid,
      toSessionId: toSid,
      copied,
      copiedEntries,
      granted: list(toSid),
    };
  }

  function clear() {
    sessions.clear();
  }

  function configure(opts = {}) {
    if (opts && opts.sensitiveDirs !== undefined) {
      sensitiveDirsList = normalizeSensitiveDirsList(opts.sensitiveDirs);
    }
    if (opts && Number.isFinite(Number(opts.maxSessions)) && Number(opts.maxSessions) >= 1) {
      maxSessionsCap = Math.floor(Number(opts.maxSessions));
    }
    if (opts && Number.isFinite(Number(opts.maxPathsPerSession)) && Number(opts.maxPathsPerSession) >= 1) {
      maxPathsCap = Math.floor(Number(opts.maxPathsPerSession));
    }
    if (opts && Number.isFinite(Number(opts.ttlMs)) && Number(opts.ttlMs) >= 1000) {
      ttlMsCap = Math.floor(Number(opts.ttlMs));
    }
    if (opts && typeof opts.now === 'function') {
      nowFn = opts.now;
    }
  }

  function getSensitiveDirs() {
    return sensitiveDirsList.slice();
  }

  return {
    grant,
    isAllowedForRead,
    list,
    revoke,
    copyGrants,
    clear,
    configure,
    getSensitiveDirs,
    isBlocked: (p) => isBlockedExternalPath(p, sensitiveDirsList),
  };
}

// —— 模块级全局单例辅助（供 core-entry / server / http / delegation-worker 共用）——
let globalGrantedReadPathRegistry = null;

export function getGlobalGrantedReadPathRegistry(opts = undefined) {
  if (!globalGrantedReadPathRegistry) {
    globalGrantedReadPathRegistry = createGrantedReadPathRegistry(opts || {});
  } else if (opts && typeof opts === 'object') {
    globalGrantedReadPathRegistry.configure(opts);
  }
  return globalGrantedReadPathRegistry;
}

export function configureGlobalGrantedReadPathRegistry(opts = {}) {
  if (!globalGrantedReadPathRegistry) {
    globalGrantedReadPathRegistry = createGrantedReadPathRegistry(opts);
  } else {
    globalGrantedReadPathRegistry.configure(opts);
  }
  return globalGrantedReadPathRegistry;
}

export default {
  MAX_TURN_GRANTED_READ_PATHS,
  DEFAULT_MAX_SESSIONS,
  DEFAULT_MAX_PATHS_PER_SESSION,
  DEFAULT_GRANT_TTL_MS,
  parseWindowsLnkTarget,
  inspectBlockedExternalPath,
  isBlockedExternalPath,
  checkShellCommandSensitiveLeak,
  assertShellCommandNoSensitiveReadLeak,
  createGrantedReadPathRegistry,
  getGlobalGrantedReadPathRegistry,
  configureGlobalGrantedReadPathRegistry,
};
