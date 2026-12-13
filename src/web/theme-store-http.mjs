// src/web/theme-store-http.mjs
// AgentSoul v2.6.0 —— 在线社区主题商店后端（拉取仓库清单、白名单防 SSRF、一键安装/卸载回滚、外置 4K 资源安全下载与防 Zip Slip 解压）
//
// 路由清单：
//   GET  /api/themes/store                 拉取社区主题清单（TTL 10 分钟缓存 + 离线优雅回退 + 安装/官方/外置资源标注）
//   POST /api/themes/store/install         白名单拉取主题 manifest(<=256KB) 与轻资产(总<=2MB)，过 WCAG/隐私门禁后原子安装
//   POST /api/themes/store/uninstall       安全卸载用户已安装社区主题（拒删内置官方主题），活跃中自动回退 abyssal-biolume
//   POST /api/themes/store/external-asset  按需下载并校验 SHA-256 + 防 Zip Slip 安全解压外置 4K 壁纸包

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { redactHome } from '../util/redact-home.mjs';
import {
  validateThemeManifest,
  readThemeState,
  installThemeTransactionally,
  verifyThemeDirectoryIdentity,
  DEFAULT_THEME_ID,
  ID_RE,
  FILE_RE,
  MAX_COMMUNITY_PR_BYTES,
} from './themes.mjs';
import {
  THEME_SCHEMA_V11,
  isReservedThemeId,
  isAllowedAssetKeyForRole,
  detectExpectedFormatFromAssetKey,
  parseJsonRejectDuplicateKeys,
  isAllowedExternalAssetUrl,
  validateExternalAsset,
  buildThemeAssetGraph,
  validateBinaryAssetMagic,
  sanitizeThemeSvg,
  auditThemeManifest,
  isValidAssetKey,
} from './theme-audit.mjs';
import {
  scanAndSanitizeText,
  loadLocalPrivacyRules,
} from './privacy-sanitizer.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_REPO_ROOT = path.resolve(HERE, '..', '..');
const BUILTIN_LEGACY_THEMES_DIR = path.join(HERE, 'themes');

export const DEFAULT_STORE_REPO = 'cyanwell/dsh-agent-soul';
export const DEFAULT_STORE_BRANCH = 'v4main';
export const DEFAULT_STORE_REGISTRY_URL = `https://raw.githubusercontent.com/${DEFAULT_STORE_REPO}/${DEFAULT_STORE_BRANCH}/themes/registry.json`;
export const STORE_CACHE_TTL_MS = 10 * 60 * 1000;
export const MAX_MANIFEST_BYTES = 256 * 1024;
export const MAX_STORE_THEME_TOTAL_BYTES = MAX_COMMUNITY_PR_BYTES; // 2 MB
export const MAX_EXTERNAL_ASSET_BYTES = 300 * 1024 * 1024;
export const MAX_ZIP_ENTRIES = 512;
export const MAX_ZIP_UNCOMPRESSED_BYTES = 512 * 1024 * 1024;

export const ALLOWED_THEME_STORE_HOSTS = Object.freeze([
  'raw.githubusercontent.com',
  'github.com',
  'objects.githubusercontent.com',
  'release-assets.githubusercontent.com',
]);
const ALLOWED_HOST_SET = new Set(ALLOWED_THEME_STORE_HOSTS);

const LOOPBACK_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1']);
const FORBIDDEN_KEYS = new Set(['__proto__', 'constructor', 'prototype']);
const MAX_BODY_BYTES = 128 * 1024;
const ALLOWED_IMAGE_EXTS = new Set(['.png', '.jpg', '.jpeg', '.webp', '.svg']);

export const THEME_STORE_READ_ROUTES = Object.freeze([
  '/api/themes/store',
]);

export const THEME_STORE_WRITE_ROUTES = Object.freeze({
  'POST /api/themes/store/install': '从白名单源校验并原子安装社区主题到用户主题目录',
  'POST /api/themes/store/uninstall': '安全卸载用户已安装社区主题并回退默认主题',
  'POST /api/themes/store/external-asset': '按需下载、SHA-256 校验并防 Zip Slip 安全解压外置大资源包',
});

const THEME_STORE_PATH_SET = new Set([
  '/api/themes/store',
  '/api/themes/store/install',
  '/api/themes/store/uninstall',
  '/api/themes/store/external-asset',
]);

export function isThemeStorePath(p) {
  const s = String(p || '').split('?')[0];
  return THEME_STORE_PATH_SET.has(s);
}

// ── 通用基础辅助 ────────────────────────────────────────────────────────────

function isPlainObject(v) {
  return Boolean(v) && typeof v === 'object' && !Array.isArray(v);
}

function hasDangerousKey(obj, depth = 0) {
  if (!obj || typeof obj !== 'object' || depth > 8) return false;
  if (Array.isArray(obj)) return obj.some((x) => hasDangerousKey(x, depth + 1));
  for (const k of Object.keys(obj)) {
    if (FORBIDDEN_KEYS.has(k)) return true;
    if (hasDangerousKey(obj[k], depth + 1)) return true;
  }
  return false;
}

function defaultIsLoopbackReq(req) {
  const addr = String((req && req.socket && req.socket.remoteAddress) || '').trim();
  return LOOPBACK_ADDRS.has(addr);
}

function safeReadJson(file) {
  try {
    return parseJsonRejectDuplicateKeys(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
  } catch {
    return null;
  }
}

function atomicWriteJson(file, data) {
  const dir = path.dirname(file);
  fs.mkdirSync(dir, { recursive: true });
  const tmp = file + '.tmp-' + process.pid + '-' + crypto.randomBytes(4).toString('hex');
  try {
    fs.writeFileSync(tmp, JSON.stringify(data, null, 2) + '\n', 'utf8');
    fs.renameSync(tmp, file);
  } catch (err) {
    try { fs.unlinkSync(tmp); } catch {}
    throw err;
  }
}

function sendJson(res, code, obj, isHead = false) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(obj);
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  if (isHead || res.__isHead) res.end();
  else res.end(body);
}

function readJsonBody(req, maxBytes = MAX_BODY_BYTES) {
  return new Promise((resolve, reject) => {
    if (req && req._parsedBody && isPlainObject(req._parsedBody)) {
      return resolve(req._parsedBody);
    }
    const chunks = [];
    let total = 0;
    let settled = false;
    req.on('data', (c) => {
      if (settled) return;
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > maxBytes) {
        settled = true;
        const err = new Error('请求体超过上限（128KB）');
        err.statusCode = 413;
        reject(err);
        try { req.destroy(); } catch {}
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (settled) return;
      settled = true;
      if (!total) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        if (!isPlainObject(parsed)) {
          const err = new Error('请求体必须是 JSON 对象');
          err.statusCode = 400;
          return reject(err);
        }
        resolve(parsed);
      } catch {
        const err = new Error('JSON 解析失败');
        err.statusCode = 400;
        reject(err);
      }
    });
    req.on('error', (err) => {
      if (!settled) {
        settled = true;
        reject(err);
      }
    });
  });
}

function checkWriteAuth(req, url, deps) {
  if (deps && typeof deps.checkAuth === 'function') return Boolean(deps.checkAuth(req, url));
  if (deps && deps.auth && typeof deps.auth.ok === 'function') return Boolean(deps.auth.ok(req, url));
  // Fail-Closed：未提供鉴权器时默认拒绝写操作，杜绝无鉴权旁路（server.mjs 始终传入 auth）
  return false;
}

/**
 * Windows 保留设备名（CON、PRN、AUX、NUL、COM1–9、LPT1–9，带扩展名也算，如 nul.png、COM1.png），
 * 以及以点或空格结尾的名字。写这些名字在 Windows 上会被丢弃、报错，甚至同步打开串口卡住。
 */
const WIN_RESERVED_NAME_RE = /^(?:con|prn|aux|nul|com[0-9¹²³]|lpt[0-9¹²³])(?:\..*)?$/i;
function isWindowsUnsafeName(seg) {
  return WIN_RESERVED_NAME_RE.test(seg) || /[. ]$/.test(seg);
}

/** `?fresh=1` 强制回源的最小间隔：这个 GET 不要 token，任何网页都能反复触发它去打 GitHub、重写缓存文件。 */
const FORCE_FRESH_MIN_INTERVAL_MS = 60_000;
const lastForcedFreshAt = new Map();

function isReadonlyMode(deps) {
  if (deps && typeof deps.readonly === 'boolean') return deps.readonly;
  return readonlyEnabled();
}

function sendReadonlyRejection(res, route) {
  sendJson(res, 403, {
    ok: false,
    status: 'rejected',
    reason: 'UNAVAILABLE',
    code: 'SOUL_READONLY',
    route,
    error: '只读模式（AGENT_SOUL_READONLY）已开启，禁止修改或安装主题',
  });
}

function isWithinDir(parentDir, targetPath) {
  const parent = path.resolve(parentDir);
  const child = path.resolve(targetPath);
  const rel = path.relative(parent, child);
  return Boolean(rel) && !rel.startsWith('..') && !path.isAbsolute(rel);
}

// ── SSRF 白名单 URL 校验与受控拉取 ──────────────────────────────────────────

export function isAllowedThemeStoreUrl(rawUrl, extraHosts = null) {
  return isAllowedExternalAssetUrl(rawUrl, extraHosts);
}

/**
 * 白名单受控 HTTPS 拉取：
 * - 强制 `redirect: 'manual'`，每一跳重定向都重新做白名单域名校验（防 302 SSRF 跳内网）；
 * - 强制字节数硬上限与超时中止。
 */
async function fetchAllowedBuffer(rawUrl, {
  fetchFn = globalThis.fetch,
  maxBytes = MAX_STORE_THEME_TOTAL_BYTES,
  timeoutMs = 15000,
  maxRedirects = 5,
  extraAllowedHosts = null,
} = {}) {
  if (typeof fetchFn !== 'function') {
    const err = new Error('当前运行环境缺少 fetch 实现');
    err.code = 'FETCH_UNAVAILABLE';
    throw err;
  }

  let currentUrl = String(rawUrl || '').trim();
  for (let hop = 0; hop <= maxRedirects; hop += 1) {
    if (!isAllowedThemeStoreUrl(currentUrl, extraAllowedHosts)) {
      const err = new Error('拒绝访问非白名单域名 URL（SSRF 防护）');
      err.code = 'DISALLOWED_URL';
      err.statusCode = 400;
      throw err;
    }

    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), timeoutMs);
    if (typeof timer.unref === 'function') timer.unref();

    let resp;
    try {
      resp = await fetchFn(currentUrl, {
        method: 'GET',
        redirect: 'manual',
        signal: controller.signal,
        headers: {
          'User-Agent': 'AgentSoul-ThemeStore/2.6.0',
          'Accept': '*/*',
        },
      });
    } finally {
      clearTimeout(timer);
    }

    const status = Number(resp && resp.status) || 0;
    if (status >= 300 && status < 400) {
      const loc = resp.headers && typeof resp.headers.get === 'function' ? resp.headers.get('location') : null;
      if (!loc) {
        const err = new Error(`重定向响应缺少 Location（HTTP ${status}）`);
        err.code = 'REDIRECT_INVALID';
        throw err;
      }
      currentUrl = new URL(loc, currentUrl).toString();
      continue;
    }

    if (status < 200 || status >= 300) {
      const err = new Error(`远端拉取失败（HTTP ${status}）`);
      err.code = 'UPSTREAM_HTTP_ERROR';
      err.httpStatus = status;
      throw err;
    }

    const clHeader = resp.headers && typeof resp.headers.get === 'function' ? resp.headers.get('content-length') : null;
    if (clHeader && Number.isFinite(Number(clHeader)) && Number(clHeader) > maxBytes) {
      const err = new Error(`远端文件体积 ${clHeader} 字节超过安全上限 ${maxBytes} 字节`);
      err.code = 'PAYLOAD_TOO_LARGE';
      err.statusCode = 413;
      throw err;
    }

    // 流式读取并严格截断字节上限
    if (resp.body && typeof resp.body.getReader === 'function') {
      const reader = resp.body.getReader();
      const chunks = [];
      let total = 0;
      try {
        while (true) {
          const { done, value } = await reader.read();
          if (done) break;
          const buf = Buffer.isBuffer(value) ? value : Buffer.from(value);
          total += buf.length;
          if (total > maxBytes) {
            try { await reader.cancel(); } catch {}
            const err = new Error(`下载内容超过安全上限 ${maxBytes} 字节`);
            err.code = 'PAYLOAD_TOO_LARGE';
            err.statusCode = 413;
            throw err;
          }
          chunks.push(buf);
        }
      } finally {
        try { reader.releaseLock(); } catch {}
      }
      return { buffer: Buffer.concat(chunks), finalUrl: currentUrl, status };
    }

    const ab = await resp.arrayBuffer();
    const buf = Buffer.from(ab);
    if (buf.length > maxBytes) {
      const err = new Error(`下载内容超过安全上限 ${maxBytes} 字节`);
      err.code = 'PAYLOAD_TOO_LARGE';
      err.statusCode = 413;
      throw err;
    }
    return { buffer: buf, finalUrl: currentUrl, status };
  }

  const err = new Error('重定向次数超过上限');
  err.code = 'TOO_MANY_REDIRECTS';
  throw err;
}

// ── 图片魔数校验 ────────────────────────────────────────────────────────────

function matchesImageMagic(buf, ext) {
  if (!Buffer.isBuffer(buf) || buf.length < 3) return false;
  if (ext === '.png') {
    return buf.length >= 8
      && buf[0] === 0x89 && buf[1] === 0x50 && buf[2] === 0x4e && buf[3] === 0x47
      && buf[4] === 0x0d && buf[5] === 0x0a && buf[6] === 0x1a && buf[7] === 0x0a;
  }
  if (ext === '.jpg' || ext === '.jpeg') {
    return buf[0] === 0xff && buf[1] === 0xd8 && buf[2] === 0xff;
  }
  if (ext === '.webp') {
    return buf.length >= 12
      && buf.subarray(0, 4).toString('ascii') === 'RIFF'
      && buf.subarray(8, 12).toString('ascii') === 'WEBP';
  }
  if (ext === '.svg') {
    const head = buf.subarray(0, Math.min(buf.length, 1024)).toString('utf8').replace(/^\uFEFF/, '').trim();
    return /^(?:<\?xml[\s\S]*?\?>\s*)?(?:<!--[\s\S]*?-->\s*)*<svg[\s>]/i.test(head);
  }
  return false;
}

function isSafeSingleAssetFilename(name) {
  if (typeof name !== 'string') return false;
  if (!FILE_RE.test(name) || name.includes('..') || name.includes('/') || name.includes('\\')) return false;
  if (isWindowsUnsafeName(name)) return false;
  return ALLOWED_IMAGE_EXTS.has(path.extname(name).toLowerCase());
}

function isSafeExternalAssetFilename(name) {
  if (typeof name !== 'string') return false;
  const s = name.trim();
  if (!s || s.length > 160 || s.includes('..') || s.includes('/') || s.includes('\\') || /[\0\s]/.test(s)) return false;
  if (!/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(s)) return false;
  if (isWindowsUnsafeName(s)) return false;
  const ext = path.extname(s).toLowerCase();
  return ext === '.zip' || ALLOWED_IMAGE_EXTS.has(ext);
}

function deriveReleaseDownloadUrl(assetSpec) {
  const rawFn = typeof assetSpec?.filename === 'string' ? assetSpec.filename.trim() : '';
  if (!rawFn || !isSafeExternalAssetFilename(rawFn)) return '';
  const releaseTag = (typeof assetSpec?.releaseTag === 'string' && /^[A-Za-z0-9._-]{1,64}$/.test(assetSpec.releaseTag.trim()))
    ? assetSpec.releaseTag.trim()
    : '';
  return releaseTag
    ? `https://github.com/${DEFAULT_STORE_REPO}/releases/download/${encodeURIComponent(releaseTag)}/${encodeURIComponent(rawFn)}`
    : `https://github.com/${DEFAULT_STORE_REPO}/releases/latest/download/${encodeURIComponent(rawFn)}`;
}

function findCachedStoreTheme(dataDir, themeId) {
  if (!dataDir || !themeId) return null;
  const cached = safeReadJson(storeCachePath(dataDir));
  if (!cached || !Array.isArray(cached.themes)) return null;
  const hit = cached.themes.find((t) => isPlainObject(t) && String(t.id || '').trim() === themeId);
  return hit || null;
}

// ── 防 Zip Slip 原生安全 ZIP 解压器 ─────────────────────────────────────────

function findZipEocd(buf) {
  // EOCD 最小 22 字节，最大 comment 65535 字节
  const minPos = Math.max(0, buf.length - 22 - 65535);
  for (let i = buf.length - 22; i >= minPos; i -= 1) {
    if (buf.readUInt32LE(i) === 0x06054b50) {
      const commentLen = buf.readUInt16LE(i + 20);
      if (i + 22 + commentLen === buf.length) return i;
    }
  }
  return -1;
}

function validateZipEntryPath(rawName, destRoot) {
  if (typeof rawName !== 'string' || !rawName) {
    const err = new Error('ZIP 包含空路径条目');
    err.code = 'ZIP_SLIP_BLOCKED';
    throw err;
  }
  if (rawName.includes('\0')) {
    const err = new Error('ZIP 条目包含非法 NUL 字节');
    err.code = 'ZIP_SLIP_BLOCKED';
    throw err;
  }
  const normalized = rawName.replace(/\\/g, '/');
  if (normalized.startsWith('/') || /^[A-Za-z]:/.test(normalized)) {
    const err = new Error(`ZIP 条目包含绝对路径或盘符（Zip Slip 已拦截）：${rawName}`);
    err.code = 'ZIP_SLIP_BLOCKED';
    throw err;
  }
  const segments = normalized.split('/').filter((s) => s.length > 0);
  if (segments.length === 0) {
    return { isDir: true, relPath: '' };
  }
  for (const seg of segments) {
    if (seg === '..' || seg === '.') {
      const err = new Error(`ZIP 条目包含非法路径穿越段（Zip Slip 已拦截）：${rawName}`);
      err.code = 'ZIP_SLIP_BLOCKED';
      throw err;
    }
    if (/^[A-Za-z]:/.test(seg) || /[<>:"|?*]/.test(seg)) {
      const err = new Error(`ZIP 条目包含非法文件名字符：${rawName}`);
      err.code = 'ZIP_SLIP_BLOCKED';
      throw err;
    }
    if (isWindowsUnsafeName(seg)) {
      const err = new Error(`ZIP 条目使用了 Windows 保留设备名或以点 / 空格结尾：${rawName}`);
      err.code = 'ZIP_SLIP_BLOCKED';
      throw err;
    }
  }
  const relPath = segments.join(path.sep);
  const resolved = path.resolve(destRoot, relPath);
  if (!isWithinDir(destRoot, resolved)) {
    const err = new Error(`ZIP 解压目标路径逃逸出沙箱目录（Zip Slip 已拦截）：${rawName}`);
    err.code = 'ZIP_SLIP_BLOCKED';
    throw err;
  }
  return { isDir: normalized.endsWith('/'), relPath, resolved };
}

/**
 * 纯 Node 安全 ZIP 解压器：
 * - 零外部命令调用；
 * - 严格防护 Zip Slip（`../`、反斜杠穿越、绝对路径、盘符）、Unix Symlink、Zip Bomb 与 CRC32 损坏；
 * - 先在隔离 staging 目录完成全部解压校验，再原子提交到目标目录。
 */
export function extractZipSafely(zipBuffer, destDir, {
  maxEntries = MAX_ZIP_ENTRIES,
  maxTotalBytes = MAX_ZIP_UNCOMPRESSED_BYTES,
} = {}) {
  if (!Buffer.isBuffer(zipBuffer) || zipBuffer.length < 22) {
    const err = new Error('无效 ZIP 文件：体积过小');
    err.code = 'INVALID_ZIP';
    throw err;
  }

  const eocdOffset = findZipEocd(zipBuffer);
  if (eocdOffset < 0) {
    const err = new Error('无效 ZIP 文件：找不到中央目录结尾（EOCD）');
    err.code = 'INVALID_ZIP';
    throw err;
  }

  const entryCount = zipBuffer.readUInt16LE(eocdOffset + 10);
  const cdSize = zipBuffer.readUInt32LE(eocdOffset + 12);
  const cdOffset = zipBuffer.readUInt32LE(eocdOffset + 16);

  if (entryCount > maxEntries) {
    const err = new Error(`ZIP 条目数 ${entryCount} 超过安全上限 ${maxEntries}`);
    err.code = 'ZIP_LIMIT_EXCEEDED';
    throw err;
  }
  if (cdOffset + cdSize > eocdOffset) {
    const err = new Error('无效 ZIP 文件：中央目录偏移越界');
    err.code = 'INVALID_ZIP';
    throw err;
  }

  const destAbs = path.resolve(destDir);
  const parentDir = path.dirname(destAbs);
  fs.mkdirSync(parentDir, { recursive: true });
  const stagingDir = path.join(parentDir, `.zip-stage-${process.pid}-${crypto.randomBytes(4).toString('hex')}`);
  fs.mkdirSync(stagingDir, { recursive: true });

  const extractedFiles = [];
  let totalWritten = 0;

  try {
    let cursor = cdOffset;
    for (let idx = 0; idx < entryCount; idx += 1) {
      if (cursor + 46 > cdOffset + cdSize || zipBuffer.readUInt32LE(cursor) !== 0x02014b50) {
        const err = new Error('无效 ZIP 文件：中央目录头损坏');
        err.code = 'INVALID_ZIP';
        throw err;
      }

      const flags = zipBuffer.readUInt16LE(cursor + 8);
      const method = zipBuffer.readUInt16LE(cursor + 10);
      const expectedCrc = zipBuffer.readUInt32LE(cursor + 16);
      const compSize = zipBuffer.readUInt32LE(cursor + 20);
      const uncompSize = zipBuffer.readUInt32LE(cursor + 24);
      const nameLen = zipBuffer.readUInt16LE(cursor + 28);
      const extraLen = zipBuffer.readUInt16LE(cursor + 30);
      const commentLen = zipBuffer.readUInt16LE(cursor + 32);
      const extAttr = zipBuffer.readUInt32LE(cursor + 38);
      const localOffset = zipBuffer.readUInt32LE(cursor + 42);

      const nameBuf = zipBuffer.subarray(cursor + 46, cursor + 46 + nameLen);
      const rawName = nameBuf.toString((flags & 0x0800) ? 'utf8' : 'utf8');
      cursor += 46 + nameLen + extraLen + commentLen;

      // 拦截 Unix 符号链接条目（S_IFLNK = 0o120000）
      const unixMode = (extAttr >>> 16) & 0o170000;
      if (unixMode === 0o120000) {
        const err = new Error(`ZIP 包含符号链接条目（已拦截）：${rawName}`);
        err.code = 'ZIP_SLIP_BLOCKED';
        throw err;
      }

      const pathInfo = validateZipEntryPath(rawName, stagingDir);
      // 同时对最终目标目录再验一遍路径边界
      if (pathInfo.relPath) {
        validateZipEntryPath(rawName, destAbs);
      }

      if (pathInfo.isDir) {
        if (pathInfo.resolved) fs.mkdirSync(pathInfo.resolved, { recursive: true });
        continue;
      }

      if (totalWritten + uncompSize > maxTotalBytes) {
        const err = new Error(`ZIP 解压总体积超过安全上限 ${maxTotalBytes} 字节（防 Zip Bomb）`);
        err.code = 'ZIP_BOMB_BLOCKED';
        throw err;
      }

      if (localOffset + 30 > zipBuffer.length || zipBuffer.readUInt32LE(localOffset) !== 0x04034b50) {
        const err = new Error(`ZIP 本地文件头损坏：${rawName}`);
        err.code = 'INVALID_ZIP';
        throw err;
      }
      const lhNameLen = zipBuffer.readUInt16LE(localOffset + 26);
      const lhExtraLen = zipBuffer.readUInt16LE(localOffset + 28);
      const dataStart = localOffset + 30 + lhNameLen + lhExtraLen;
      const dataEnd = dataStart + compSize;
      if (dataEnd > zipBuffer.length) {
        const err = new Error(`ZIP 压缩数据区越界：${rawName}`);
        err.code = 'INVALID_ZIP';
        throw err;
      }

      const compSlice = zipBuffer.subarray(dataStart, dataEnd);
      let outBuf;
      if (method === 0) {
        outBuf = Buffer.from(compSlice);
      } else if (method === 8) {
        outBuf = zlib.inflateRawSync(compSlice, { maxOutputLength: maxTotalBytes - totalWritten });
      } else {
        const err = new Error(`不支持的 ZIP 压缩算法（method=${method}）：${rawName}`);
        err.code = 'UNSUPPORTED_ZIP_METHOD';
        throw err;
      }

      if (outBuf.length !== uncompSize) {
        const err = new Error(`ZIP 文件长度与头声明不一致：${rawName}`);
        err.code = 'INVALID_ZIP';
        throw err;
      }
      totalWritten += outBuf.length;
      if (totalWritten > maxTotalBytes) {
        const err = new Error(`ZIP 解压总体积超过安全上限 ${maxTotalBytes} 字节`);
        err.code = 'ZIP_BOMB_BLOCKED';
        throw err;
      }

      if (typeof zlib.crc32 === 'function') {
        const actualCrc = zlib.crc32(outBuf) >>> 0;
        if (actualCrc !== expectedCrc) {
          const err = new Error(`ZIP CRC32 校验失败：${rawName}`);
          err.code = 'ZIP_CRC_MISMATCH';
          throw err;
        }
      }

      fs.mkdirSync(path.dirname(pathInfo.resolved), { recursive: true });
      fs.writeFileSync(pathInfo.resolved, outBuf);
      extractedFiles.push(pathInfo.relPath.replace(/\\/g, '/'));
    }

    // 全部校验通过：安全写入最终目录
    fs.mkdirSync(destAbs, { recursive: true });
    for (const rel of extractedFiles) {
      const src = path.join(stagingDir, rel);
      const dst = path.join(destAbs, rel);
      if (!isWithinDir(destAbs, dst)) {
        const err = new Error('最终写入目标路径越界');
        err.code = 'ZIP_SLIP_BLOCKED';
        throw err;
      }
      fs.mkdirSync(path.dirname(dst), { recursive: true });
      fs.copyFileSync(src, dst);
    }

    return {
      ok: true,
      extractedCount: extractedFiles.length,
      totalBytes: totalWritten,
      files: extractedFiles,
    };
  } finally {
    try { fs.rmSync(stagingDir, { recursive: true, force: true }); } catch {}
  }
}

// ── 商店状态与目录解析 ──────────────────────────────────────────────────────

function userThemesDir(dataDir) {
  return path.join(dataDir || '.', 'themes');
}

function storeCachePath(dataDir) {
  return path.join(dataDir || '.', 'themes-store-cache.json');
}

function repoThemesDir(deps) {
  return path.join((deps && deps.repoRoot) || DEFAULT_REPO_ROOT, 'themes');
}

function readLocalRepoRegistry(deps) {
  const regPath = path.join(repoThemesDir(deps), 'registry.json');
  return safeReadJson(regPath);
}

function getOfficialThemeIds(deps) {
  const ids = new Set();
  const localReg = readLocalRepoRegistry(deps);
  if (localReg && Array.isArray(localReg.themes)) {
    for (const t of localReg.themes) {
      if (t && t.id && t.official === true) ids.add(String(t.id));
    }
  }
  if (fs.existsSync(BUILTIN_LEGACY_THEMES_DIR)) {
    try {
      for (const ent of fs.readdirSync(BUILTIN_LEGACY_THEMES_DIR, { withFileTypes: true })) {
        if (ent.isDirectory() && ID_RE.test(ent.name)) ids.add(ent.name);
      }
    } catch {}
  }
  return ids;
}

function readThemeManifestForStore(themeId, { dataDir, deps }) {
  const candidates = [];
  if (dataDir) candidates.push(path.join(userThemesDir(dataDir), themeId, 'manifest.json'));
  candidates.push(path.join(repoThemesDir(deps), themeId, 'manifest.json'));
  candidates.push(path.join(BUILTIN_LEGACY_THEMES_DIR, themeId, 'manifest.json'));
  for (const fp of candidates) {
    if (!fs.existsSync(fp)) continue;
    let rawText;
    try {
      rawText = fs.readFileSync(fp, 'utf8').replace(/^\uFEFF/, '');
    } catch (err) {
      return { parseError: err, filePath: fp };
    }
    try {
      const mf = parseJsonRejectDuplicateKeys(rawText);
      if (mf && typeof mf === 'object' && !Array.isArray(mf)) {
        return { manifest: mf, filePath: fp };
      }
      return { parseError: new Error('manifest 必须是 JSON 对象'), filePath: fp };
    } catch (err) {
      return { parseError: err, filePath: fp };
    }
  }
  return null;
}

function summarizeExternalAssets(extObj) {
  if (!isPlainObject(extObj)) return {};
  const out = {};
  for (const [k, v] of Object.entries(extObj)) {
    if (!isPlainObject(v) || FORBIDDEN_KEYS.has(k)) continue;
    out[k] = {
      filename: typeof v.filename === 'string' ? v.filename : null,
      description: typeof v.description === 'string' ? v.description : null,
      sizeBytes: Number.isFinite(Number(v.sizeBytes)) ? Number(v.sizeBytes) : null,
      hasUrl: Boolean(typeof v.url === 'string' && isAllowedThemeStoreUrl(v.url)),
      hasSha256: Boolean(typeof v.sha256 === 'string' && /^[0-9a-fA-F]{64}$/.test(v.sha256)),
    };
  }
  return out;
}

function decorateStoreItems(rawThemes, { dataDir, deps, registryUrl }) {
  const officialIds = getOfficialThemeIds(deps);
  const baseRawDir = registryUrl.replace(/\/registry\.json(?:\?.*)?$/i, '');
  const list = Array.isArray(rawThemes) ? rawThemes : [];

  return list
    .filter((item) => isPlainObject(item) && typeof item.id === 'string' && ID_RE.test(item.id))
    .map((item) => {
      const id = item.id;
      const userInstalled = Boolean(dataDir && fs.existsSync(path.join(userThemesDir(dataDir), id, 'manifest.json')));
      const repoInstalled = fs.existsSync(path.join(repoThemesDir(deps), id, 'manifest.json'))
        || fs.existsSync(path.join(BUILTIN_LEGACY_THEMES_DIR, id, 'manifest.json'));
      const official = item.official === true || officialIds.has(id);

      const localMfInfo = readThemeManifestForStore(id, { dataDir, deps });
      const extMap = isPlainObject(item.externalAssets)
        ? item.externalAssets
        : (localMfInfo && isPlainObject(localMfInfo.manifest.externalAssets) ? localMfInfo.manifest.externalAssets : null);
      const externalAssetsSummary = summarizeExternalAssets(extMap);
      const hasExternalAssets = Boolean(item.hasExternalAssets) || Object.keys(externalAssetsSummary).length > 0;

      const manifestUrl = (typeof item.manifestUrl === 'string' && isAllowedThemeStoreUrl(item.manifestUrl))
        ? item.manifestUrl
        : `${baseRawDir}/${encodeURIComponent(id)}/manifest.json`;

      return {
        ...item,
        official,
        installed: userInstalled || repoInstalled,
        installedScope: userInstalled ? 'user' : (repoInstalled ? 'builtin' : null),
        uninstallable: userInstalled && !official,
        hasExternalAssets,
        externalAssets: externalAssetsSummary,
        manifestUrl,
      };
    });
}

let _cachedLocalPrivacyRules = null;
function getLocalPrivacyRulesSafe() {
  if (_cachedLocalPrivacyRules) return _cachedLocalPrivacyRules;
  try {
    _cachedLocalPrivacyRules = loadLocalPrivacyRules();
  } catch {
    _cachedLocalPrivacyRules = { literals: [] };
  }
  return _cachedLocalPrivacyRules;
}

// ── 主 HTTP 分派器 ──────────────────────────────────────────────────────────

export async function handleThemeStoreApi(req, res, url, deps = {}) {
  const pathname = (url && url.pathname) ? url.pathname : String((req && req.url) || '').split('?')[0];
  if (!isThemeStorePath(pathname)) return false;

  const isHead = req.method === 'HEAD';
  const config = (deps && deps.config) || {};
  const dataDir = (deps && deps.dataDir) || config.dataDir || null;
  const fetchFn = (deps && typeof deps.fetchFn === 'function') ? deps.fetchFn : globalThis.fetch;
  const registryUrl = (deps && typeof deps.registryUrl === 'string' && deps.registryUrl.trim())
    ? deps.registryUrl.trim()
    : DEFAULT_STORE_REGISTRY_URL;
  const extraAllowedHosts = (deps && Array.isArray(deps.extraAllowedHosts)) ? deps.extraAllowedHosts : null;
  const cacheTtlMs = (deps && Number.isFinite(Number(deps.cacheTtlMs))) ? Number(deps.cacheTtlMs) : STORE_CACHE_TTL_MS;
  const wallpapersRoot = (deps && typeof deps.wallpapersRoot === 'string' && deps.wallpapersRoot.trim())
    ? deps.wallpapersRoot.trim()
    : path.join(os.homedir(), 'AgentSoulData', 'wallpapers');

  // 1) GET /api/themes/store（只读拉取 + 10 分钟缓存 + 离线降级）
  if (pathname === '/api/themes/store') {
    if (req.method !== 'GET' && !isHead) {
      sendJson(res, 405, { ok: false, error: '只支持 GET / HEAD' });
      return true;
    }

    const parsedUrl = url || new URL(req.url || '/api/themes/store', 'http://127.0.0.1');
    const wantFresh = parsedUrl.searchParams.get('fresh') === '1' || parsedUrl.searchParams.get('fresh') === 'true';
    const cacheFile = dataDir ? storeCachePath(dataDir) : null;
    const cached = cacheFile ? safeReadJson(cacheFile) : null;
    const now = Date.now();
    // 强制回源限流：同一个数据目录 60 秒内只认一次（deps.forceFreshMinIntervalMs 可调，测试用）
    const freshKey = dataDir || '';
    const minInterval = deps && Number.isFinite(Number(deps.forceFreshMinIntervalMs))
      ? Number(deps.forceFreshMinIntervalMs)
      : FORCE_FRESH_MIN_INTERVAL_MS;
    const forceFresh = wantFresh && (now - (lastForcedFreshAt.get(freshKey) || 0)) >= minInterval;
    if (forceFresh) lastForcedFreshAt.set(freshKey, now);

    if (!forceFresh && cached && Array.isArray(cached.themes) && typeof cached.fetchedAt === 'number' && (now - cached.fetchedAt) < cacheTtlMs) {
      const themes = decorateStoreItems(cached.themes, { dataDir, deps, registryUrl });
      sendJson(res, 200, {
        ok: true,
        source: 'cache',
        stale: false,
        cachedAt: new Date(cached.fetchedAt).toISOString(),
        repo: DEFAULT_STORE_REPO,
        count: themes.length,
        themes,
      }, isHead);
      return true;
    }

    // 校验 registryUrl 白名单
    if (!isAllowedThemeStoreUrl(registryUrl, extraAllowedHosts)) {
      sendJson(res, 400, { ok: false, code: 'DISALLOWED_URL', error: '商店清单 URL 不在白名单域名内' }, isHead);
      return true;
    }

    let remoteError = null;
    try {
      const fetched = await fetchAllowedBuffer(registryUrl, {
        fetchFn,
        maxBytes: 512 * 1024,
        timeoutMs: (deps && Number(deps.fetchTimeoutMs)) || 8000,
        extraAllowedHosts,
      });
      const parsed = JSON.parse(fetched.buffer.toString('utf8').replace(/^\uFEFF/, ''));
      if (!isPlainObject(parsed) || hasDangerousKey(parsed) || !Array.isArray(parsed.themes)) {
        throw new Error('远端 registry.json 格式非法');
      }
      if (cacheFile && !isReadonlyMode(deps)) {
        try {
          atomicWriteJson(cacheFile, {
            schema: parsed.schema || 'agentsoul.theme-registry/v1',
            fetchedAt: now,
            registryUrl,
            themes: parsed.themes,
          });
        } catch {}
      }
      const themes = decorateStoreItems(parsed.themes, { dataDir, deps, registryUrl });
      sendJson(res, 200, {
        ok: true,
        source: 'remote',
        stale: false,
        cachedAt: new Date(now).toISOString(),
        repo: DEFAULT_STORE_REPO,
        count: themes.length,
        themes,
      }, isHead);
      return true;
    } catch (err) {
      remoteError = String((err && err.message) || err);
    }

    // 网络不可达：先优雅回退旧缓存，再回退本地内置 themes/registry.json
    if (cached && Array.isArray(cached.themes)) {
      const themes = decorateStoreItems(cached.themes, { dataDir, deps, registryUrl });
      sendJson(res, 200, {
        ok: true,
        source: 'cache-fallback',
        stale: true,
        cachedAt: typeof cached.fetchedAt === 'number' ? new Date(cached.fetchedAt).toISOString() : null,
        repo: DEFAULT_STORE_REPO,
        warning: '远端清单拉取失败，已优雅回退本地缓存：' + remoteError,
        count: themes.length,
        themes,
      }, isHead);
      return true;
    }

    const localReg = readLocalRepoRegistry(deps);
    if (localReg && Array.isArray(localReg.themes)) {
      const themes = decorateStoreItems(localReg.themes, { dataDir, deps, registryUrl });
      sendJson(res, 200, {
        ok: true,
        source: 'local-fallback',
        stale: true,
        cachedAt: null,
        repo: DEFAULT_STORE_REPO,
        warning: '远端清单不可达，已优雅回退内置仓库清单：' + remoteError,
        count: themes.length,
        themes,
      }, isHead);
      return true;
    }

    sendJson(res, 502, {
      ok: false,
      code: 'STORE_UNAVAILABLE',
      error: '社区主题商店清单不可用（网络失败且无本地缓存）：' + remoteError,
    }, isHead);
    return true;
  }

  // 所有写端点：仅接受 POST + 回环 + 鉴权 + 只读模式拦截
  if (req.method !== 'POST') {
    sendJson(res, 405, { ok: false, error: '该端点仅支持 POST 方法' });
    return true;
  }

  const isLoopback = (deps && typeof deps.isLoopbackReq === 'function')
    ? deps.isLoopbackReq(req)
    : defaultIsLoopbackReq(req);
  if (!isLoopback) {
    sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: '主题商店写操作仅允许本机回环访问' });
    return true;
  }
  if (!checkWriteAuth(req, url, deps)) {
    sendJson(res, 401, { ok: false, code: 'UNAUTHORIZED', error: '缺少有效鉴权 token（X-Soul-Token）' });
    return true;
  }
  if (isReadonlyMode(deps)) {
    sendReadonlyRejection(res, 'POST ' + pathname);
    return true;
  }

  let body = {};
  try {
    body = await readJsonBody(req);
  } catch (e) {
    sendJson(res, e.statusCode || 400, { ok: false, error: String((e && e.message) || e) });
    return true;
  }
  if (hasDangerousKey(body)) {
    sendJson(res, 400, { ok: false, error: '请求体包含非法原型键' });
    return true;
  }

  // 2) POST /api/themes/store/install
  if (pathname === '/api/themes/store/install') {
    if (!dataDir) {
      sendJson(res, 500, { ok: false, error: '缺少 dataDir 配置，无法安装社区主题' });
      return true;
    }
    const id = typeof body.id === 'string' ? body.id.trim() : '';
    if (!ID_RE.test(id) || FORBIDDEN_KEYS.has(id)) {
      sendJson(res, 400, { ok: false, error: '非法主题 id' });
      return true;
    }
    if (isReservedThemeId(id)) {
      sendJson(res, 400, { ok: false, code: 'RESERVED_THEME_ID', error: '禁止使用内部管理保留名称作为主题 ID：' + id });
      return true;
    }

    const officialIds = getOfficialThemeIds(deps);
    if (officialIds.has(id) && body.allowOfficialOverride !== true) {
      sendJson(res, 403, {
        ok: false,
        code: 'OFFICIAL_THEME_BUILTIN',
        error: `主题 "${id}" 为内置官方主题，已随程序自带，无需从社区商店覆盖安装`,
      });
      return true;
    }

    const hasExplicitManifestUrl = typeof body.manifestUrl === 'string' && body.manifestUrl.trim().length > 0;
    const hasExplicitAssetBase = typeof body.assetBaseUrl === 'string' && body.assetBaseUrl.trim().length > 0;

    if (hasExplicitManifestUrl && !isAllowedThemeStoreUrl(body.manifestUrl.trim(), extraAllowedHosts)) {
      sendJson(res, 400, {
        ok: false,
        code: 'DISALLOWED_URL',
        error: 'manifestUrl 域名不在白名单（仅允许 raw.githubusercontent.com / github.com / objects.githubusercontent.com）',
      });
      return true;
    }
    if (hasExplicitAssetBase && !isAllowedThemeStoreUrl(body.assetBaseUrl.trim(), extraAllowedHosts)) {
      sendJson(res, 400, {
        ok: false,
        code: 'DISALLOWED_URL',
        error: 'assetBaseUrl 域名不在白名单内',
      });
      return true;
    }

    const baseRawDir = registryUrl.replace(/\/registry\.json(?:\?.*)?$/i, '');
    const cachedStoreItem = findCachedStoreTheme(dataDir, id);
    const cachedManifestUrl = (cachedStoreItem && typeof cachedStoreItem.manifestUrl === 'string' && isAllowedThemeStoreUrl(cachedStoreItem.manifestUrl.trim(), extraAllowedHosts))
      ? cachedStoreItem.manifestUrl.trim()
      : '';
    const targetManifestUrl = hasExplicitManifestUrl
      ? body.manifestUrl.trim()
      : (cachedManifestUrl || `${baseRawDir}/${encodeURIComponent(id)}/manifest.json`);

    let manifestBuf = null;
    let sourceMode = 'remote';
    const localThemeDir = path.join(repoThemesDir(deps), id);
    const localManifestPath = path.join(localThemeDir, 'manifest.json');

    if (body.source === 'builtin' && fs.existsSync(localManifestPath)) {
      manifestBuf = fs.readFileSync(localManifestPath);
      sourceMode = 'local-builtin';
    } else {
      try {
        const fetched = await fetchAllowedBuffer(targetManifestUrl, {
          fetchFn,
          maxBytes: MAX_MANIFEST_BYTES,
          timeoutMs: 12000,
          extraAllowedHosts,
        });
        manifestBuf = fetched.buffer;
      } catch (err) {
        if (!hasExplicitManifestUrl && fs.existsSync(localManifestPath)) {
          manifestBuf = fs.readFileSync(localManifestPath);
          sourceMode = 'local-fallback';
        } else if (cachedStoreItem && isPlainObject(cachedStoreItem.manifest) && !hasDangerousKey(cachedStoreItem.manifest)) {
          // 目录缓存命中有效内联 manifest 时的安全兜底（后续仍完整执行全部 schema/CSS/WCAG/隐私/文件名门禁）
          manifestBuf = Buffer.from(JSON.stringify(cachedStoreItem.manifest), 'utf8');
          sourceMode = 'cache-fallback';
        } else {
          sendJson(res, err.statusCode || 502, {
            ok: false,
            code: err.code || 'MANIFEST_FETCH_FAILED',
            error: '拉取主题 manifest.json 失败：' + String((err && err.message) || err),
          });
          return true;
        }
      }
    }

    if (manifestBuf.length > MAX_MANIFEST_BYTES) {
      sendJson(res, 413, { ok: false, code: 'MANIFEST_TOO_LARGE', error: 'manifest.json 体积超过 256KB 上限' });
      return true;
    }

    const manifestText = manifestBuf.toString('utf8').replace(/^\uFEFF/, '');
    let rawManifest;
    try {
      rawManifest = parseJsonRejectDuplicateKeys(manifestText);
    } catch (parseErr) {
      const isDup = parseErr && parseErr.code === 'JSON_DUPLICATE_KEY';
      sendJson(res, 400, {
        ok: false,
        code: isDup ? 'JSON_DUPLICATE_KEY' : 'INVALID_MANIFEST_JSON',
        error: isDup ? ('manifest.json 包含重复键：' + parseErr.message) : 'manifest.json 解析失败',
      });
      return true;
    }

    // 强制门禁 1：Schema + 原型污染 + WCAG 2.1 AA+
    const checked = validateThemeManifest({ ...rawManifest, id });
    if (!checked.ok) {
      sendJson(res, 400, { ok: false, code: 'MANIFEST_VALIDATION_FAILED', error: '主题校验失败', details: checked.errors });
      return true;
    }
    if (!checked.wcag || !checked.wcag.pass) {
      sendJson(res, 400, {
        ok: false,
        code: 'WCAG_GATE_FAILED',
        error: '主题未通过 WCAG 2.1 AA+ 对比度门禁，已拒绝安装',
        wcag: checked.wcag,
      });
      return true;
    }

    // 强制门禁 2：隐私脱敏零违规
    const privacyScan = scanAndSanitizeText(`themes/${id}/manifest.json`, manifestText, getLocalPrivacyRulesSafe(), { autoFix: false });
    if (privacyScan.secretHits.length > 0 || privacyScan.privacyHits.length > 0 || privacyScan.unknownIdHits.length > 0) {
      sendJson(res, 400, {
        ok: false,
        code: 'PRIVACY_GATE_FAILED',
        error: '主题 manifest 检测到敏感凭据或本机隐私路径，已拒绝安装',
        findings: {
          secrets: privacyScan.secretHits.length,
          privacy: privacyScan.privacyHits.length,
          unknownIds: privacyScan.unknownIdHits.length,
        },
      });
      return true;
    }

    // P1-14: 按统一 ThemeAssetGraph 收集全部声明资产（backdrop / preview / icons / scenes / fonts / licenses，总计 <= 2MB）
    const mf = checked.manifest;
    const isV11Flow = mf.schema === THEME_SCHEMA_V11 || Boolean(mf.typography || mf.iconOverrides || mf.sceneSlots);
    const assetGraph = buildThemeAssetGraph(mf);
    const assetNodes = Array.from(assetGraph.nodes.values());

    const resolvedAssetBase = hasExplicitAssetBase
      ? body.assetBaseUrl.trim().replace(/\/+$/, '')
      : targetManifestUrl.replace(/\/[^/]+$/, '');

    let totalBytes = Buffer.byteLength(JSON.stringify(mf, null, 2) + '\n', 'utf8');
    const fetchedAssets = [];

    for (const node of assetNodes) {
      const relKey = node.key;
      if (!isAllowedAssetKeyForRole(relKey, node.role, { allowLegacySvgPreview: !isV11Flow })) {
        sendJson(res, 400, { ok: false, code: 'INVALID_ASSET_NAME', error: '非法主题资产路径或角色后缀不匹配：' + relKey });
        return true;
      }
      const expectedFmt = detectExpectedFormatFromAssetKey(relKey);
      let buf = null;
      const localCandidate = path.join(localThemeDir, ...relKey.split('/'));
      if (sourceMode !== 'remote' && isWithinDir(localThemeDir, localCandidate) && fs.existsSync(localCandidate)) {
        buf = fs.readFileSync(localCandidate);
      } else {
        const encodedRel = relKey.split('/').map((seg) => encodeURIComponent(seg)).join('/');
        const assetUrl = `${resolvedAssetBase}/${encodedRel}`;
        if (!isAllowedThemeStoreUrl(assetUrl, extraAllowedHosts)) {
          sendJson(res, 400, { ok: false, code: 'DISALLOWED_URL', error: '主题资产 URL 不在白名单内' });
          return true;
        }
        try {
          const remaining = MAX_STORE_THEME_TOTAL_BYTES - totalBytes;
          if (remaining <= 0) {
            sendJson(res, 413, { ok: false, code: 'THEME_TOO_LARGE', error: '主题总体积超过 2MB 上限' });
            return true;
          }
          const fetched = await fetchAllowedBuffer(assetUrl, {
            fetchFn,
            maxBytes: remaining,
            timeoutMs: 15000,
            extraAllowedHosts,
          });
          buf = fetched.buffer;
        } catch (err) {
          sendJson(res, err.statusCode || 502, {
            ok: false,
            code: err.code || 'ASSET_FETCH_FAILED',
            error: `拉取主题资产 ${relKey} 失败：` + String((err && err.message) || err),
          });
          return true;
        }
      }

      totalBytes += buf.length;
      if (totalBytes > MAX_STORE_THEME_TOTAL_BYTES) {
        sendJson(res, 413, { ok: false, code: 'THEME_TOO_LARGE', error: '主题总体积超过 2MB 上限（请使用 externalAssets 分发大图）' });
        return true;
      }
      const magicCheck = validateBinaryAssetMagic(buf, expectedFmt);
      if (!magicCheck.ok) {
        sendJson(res, 400, { ok: false, code: magicCheck.code || 'INVALID_ASSET_MAGIC', error: `资产 ${relKey} 结构/魔数校验失败：${magicCheck.error}` });
        return true;
      }
      if (magicCheck.detected === 'svg') {
        const san = sanitizeThemeSvg(buf, { role: node.role === 'icon' ? 'icon' : 'scene' });
        if (!san.ok) {
          sendJson(res, 400, { ok: false, code: 'SVG_UNSAFE', error: `资产 ${relKey} SVG 安全校验失败：${san.violations.map((v) => v.code).join(', ')}` });
          return true;
        }
        buf = Buffer.from(san.sanitizedSvg, 'utf8');
      }
      fetchedAssets.push({ filename: relKey, buf });
    }

    // P0-02 + P0-03: 复用统一完整目录事务安装（暂存审核 -> 身份校验 -> 切换 -> 写 state.json -> 删备份，绝不吞回滚错误）
    const themesRoot = userThemesDir(dataDir);
    let storeAudit = null;
    let txResult = null;
    try {
      const manifestToWrite = { ...mf, installedFromStoreAt: new Date().toISOString() };
      txResult = installThemeTransactionally({
        dataDir,
        id,
        manifestToSave: manifestToWrite,
        decodedFiles: fetchedAssets,
        hooks: (deps && deps.installHooks) || null,
        onStageReady: ({ stagingDir }) => {
          storeAudit = auditThemeManifest(mf, {
            profile: 'community',
            themeDir: stagingDir,
            allowBuiltinId: true,
            legacyV1BorderAdvisory: !isV11Flow,
            extraAllowedHosts,
          });
          if (!storeAudit.ok) {
            const auditErr = new Error('社区商店主题未通过三红线审核门禁，已拒绝安装');
            auditErr.code = 'STORE_AUDIT_GATE_FAILED';
            auditErr.statusCode = 400;
            auditErr.audit = storeAudit;
            throw auditErr;
          }
        },
        onBeforeFinalize: () => {
          // P1-17: 保留并单调递增 revision（纳入同一事务提交）
          const curState = readThemeState(dataDir);
          if (body.activate === true || curState.activeThemeId === id) {
            atomicWriteJson(path.join(themesRoot, 'state.json'), {
              activeThemeId: body.activate === true ? id : curState.activeThemeId,
              revision: (Number.isInteger(curState.revision) && curState.revision >= 1 ? curState.revision : 1) + 1,
              overrides: curState.overrides,
              updatedAt: new Date().toISOString(),
            });
          }
        },
      });
    } catch (err) {
      if (err && err.code === 'STORE_AUDIT_GATE_FAILED') {
        sendJson(res, 400, {
          ok: false,
          code: 'STORE_AUDIT_GATE_FAILED',
          error: err.message,
          audit: err.audit || storeAudit,
        });
        return true;
      }
      if (err && (err.code === 'RESERVED_THEME_ID' || err.code === 'TARGET_NOT_VALID_THEME_DIR')) {
        sendJson(res, 400, { ok: false, code: err.code, error: err.message });
        return true;
      }
      if (err && err.code === 'THEME_ROLLBACK_FAILED') {
        sendJson(res, 500, {
          ok: false,
          code: 'THEME_ROLLBACK_FAILED',
          rolledBack: false,
          rollbackFailed: true,
          backupPreserved: err.backupPreserved === true,
          error: err.message,
        });
        return true;
      }
      sendJson(res, 500, { ok: false, code: 'INSTALL_WRITE_FAILED', error: '主题原子落盘失败：' + String((err && err.message) || err) });
      return true;
    }

    sendJson(res, 200, {
      ok: true,
      id,
      ...(txResult && txResult.cleanupWarning ? { cleanupWarning: txResult.cleanupWarning } : {}),
      sourceMode,
      totalBytes,
      files: ['manifest.json', ...fetchedAssets.map((a) => a.filename)],
      wcag: checked.wcag,
      audit: storeAudit,
      theme: {
        ...mf,
        builtin: false,
        installed: true,
        wcag: checked.wcag,
      },
    });
    return true;
  }

  // 3) POST /api/themes/store/uninstall
  if (pathname === '/api/themes/store/uninstall') {
    if (!dataDir) {
      sendJson(res, 500, { ok: false, error: '缺少 dataDir 配置' });
      return true;
    }
    const id = typeof body.id === 'string' ? body.id.trim() : '';
    if (!ID_RE.test(id) || FORBIDDEN_KEYS.has(id)) {
      sendJson(res, 400, { ok: false, error: '非法主题 id' });
      return true;
    }
    if (isReservedThemeId(id)) {
      sendJson(res, 400, { ok: false, code: 'RESERVED_THEME_ID', error: '禁止卸载内部管理保留目录名称：' + id });
      return true;
    }

    const officialIds = getOfficialThemeIds(deps);
    if (officialIds.has(id)) {
      sendJson(res, 403, {
        ok: false,
        code: 'BUILTIN_THEME_IMMUTABLE',
        error: `内置官方主题不可卸载：${id}`,
      });
      return true;
    }

    const themesRoot = userThemesDir(dataDir);
    const targetDir = path.join(themesRoot, id);
    if (!isWithinDir(themesRoot, targetDir)) {
      sendJson(res, 400, { ok: false, error: '非法主题路径' });
      return true;
    }
    if (!fs.existsSync(targetDir)) {
      sendJson(res, 404, { ok: false, code: 'THEME_NOT_INSTALLED', error: `用户目录未安装社区主题：${id}` });
      return true;
    }

    // P0-03: 卸载删除目录前验证目录内存在合法 manifest.json 且 id 匹配
    const idCheck = verifyThemeDirectoryIdentity(targetDir, id);
    if (!idCheck.ok) {
      sendJson(res, 400, { ok: false, code: idCheck.code, error: idCheck.error });
      return true;
    }

    fs.rmSync(targetDir, { recursive: true, force: true });

    const cur = readThemeState(dataDir);
    let revertedToDefault = false;
    const nextState = {
      activeThemeId: cur.activeThemeId,
      overrides: { ...(cur.overrides || {}) },
    };
    if (nextState.activeThemeId === id) {
      nextState.activeThemeId = DEFAULT_THEME_ID;
      revertedToDefault = true;
    }
    if (nextState.overrides.paletteThemeId === id) {
      nextState.overrides.paletteThemeId = null;
      revertedToDefault = true;
    }
    if (revertedToDefault) {
      atomicWriteJson(path.join(themesRoot, 'state.json'), {
        ...nextState,
        revision: (Number.isInteger(cur.revision) && cur.revision >= 1 ? cur.revision : 1) + 1,
        updatedAt: new Date().toISOString(),
      });
    }

    sendJson(res, 200, {
      ok: true,
      uninstalledId: id,
      revertedToDefault,
      activeThemeId: nextState.activeThemeId,
    });
    return true;
  }

  // 4) POST /api/themes/store/external-asset
  if (pathname === '/api/themes/store/external-asset') {
    const themeId = typeof body.themeId === 'string' ? body.themeId.trim() : '';
    const assetKey = typeof body.assetKey === 'string' ? body.assetKey.trim() : '';
    if (!ID_RE.test(themeId) || FORBIDDEN_KEYS.has(themeId)) {
      sendJson(res, 400, { ok: false, error: '非法 themeId' });
      return true;
    }
    if (isReservedThemeId(themeId)) {
      sendJson(res, 400, { ok: false, code: 'RESERVED_THEME_ID', error: '禁止访问内部管理保留名称：' + themeId });
      return true;
    }
    if (!assetKey || assetKey.length > 64 || FORBIDDEN_KEYS.has(assetKey) || !/^[A-Za-z0-9_.-]+$/.test(assetKey)) {
      sendJson(res, 400, { ok: false, error: '非法 assetKey' });
      return true;
    }

    const found = readThemeManifestForStore(themeId, { dataDir, deps });
    if (!found) {
      sendJson(res, 404, { ok: false, code: 'THEME_NOT_FOUND', error: `找不到主题：${themeId}` });
      return true;
    }
    if (found.parseError || !found.manifest) {
      const pe = found.parseError;
      sendJson(res, 400, {
        ok: false,
        code: (pe && pe.code) || 'INVALID_THEME_MANIFEST',
        error: '主题 manifest 磁盘 JSON 严格解析失败：' + String((pe && pe.message) || 'invalid json'),
      });
      return true;
    }

    // P1-10 & P2-11: 先以原始字符串严格相等校验 manifest.id === themeId（不 trim，拒绝含首尾空白的磁盘 ID）
    if (typeof found.manifest.id !== 'string' || found.manifest.id !== themeId) {
      sendJson(res, 400, {
        ok: false,
        code: 'THEME_ID_MISMATCH',
        error: `磁盘 manifest.id（${typeof found.manifest.id === 'string' ? JSON.stringify(found.manifest.id) : 'missing'}）与请求 themeId（${JSON.stringify(themeId)}）不严格相等`,
      });
      return true;
    }

    const extAssets = isPlainObject(found.manifest.externalAssets) ? found.manifest.externalAssets : null;
    const rawAssetSpec = extAssets && isPlainObject(extAssets[assetKey]) ? extAssets[assetKey] : null;
    if (!rawAssetSpec) {
      sendJson(res, 404, { ok: false, code: 'EXTERNAL_ASSET_NOT_FOUND', error: `主题 ${themeId} 未声明外置资源：${assetKey}` });
      return true;
    }

    const declaredSha = typeof rawAssetSpec.sha256 === 'string' ? rawAssetSpec.sha256.trim().toLowerCase() : '';
    if (!/^[0-9a-f]{64}$/.test(declaredSha)) {
      sendJson(res, 400, {
        ok: false,
        code: 'SHA256_REQUIRED',
        error: '该外置资源没有在主题清单里声明合法的 sha256（64 位十六进制），拒绝下载',
      });
      return true;
    }

    // P1-10: 对未经篡改的原始磁盘 manifest 执行完整 Schema 复核，并基于已验证 manifest 执行外链校验与下载
    const mfChecked = validateThemeManifest(found.manifest);
    if (!mfChecked.ok) {
      sendJson(res, 400, {
        ok: false,
        code: 'INVALID_THEME_MANIFEST',
        error: '主题 manifest 磁盘复核失败：' + (mfChecked.errors || []).join('; '),
      });
      return true;
    }
    const verifiedManifest = mfChecked.manifest;
    const isV11Manifest = verifiedManifest.schema === THEME_SCHEMA_V11;
    const assetSpec = (isPlainObject(verifiedManifest.externalAssets) && isPlainObject(verifiedManifest.externalAssets[assetKey]))
      ? verifiedManifest.externalAssets[assetKey]
      : rawAssetSpec;

    // P1-10: 复用统一 validateExternalAsset，对 v1.1 主题强制启用 strictUrl + requireSizeBytes
    const extCheck = validateExternalAsset(assetKey, assetSpec, {
      isV11: isV11Manifest,
      strictUrl: isV11Manifest,
      requireSizeBytes: isV11Manifest,
      extraAllowedHosts,
    });
    if (!extCheck.ok) {
      sendJson(res, 400, {
        ok: false,
        code: extCheck.blockingIssues[0]?.code || 'INVALID_EXTERNAL_ASSET',
        error: '外置资源声明校验失败：' + extCheck.blockingIssues.map((i) => i.message).join('; '),
      });
      return true;
    }
    const specUrl = (typeof assetSpec.url === 'string' && assetSpec.url.trim()) ? assetSpec.url.trim() : '';
    const bodyUrl = (typeof body.downloadUrl === 'string' && body.downloadUrl.trim()) ? body.downloadUrl.trim() : '';
    let downloadUrl = specUrl;
    let urlSource = specUrl ? 'manifest' : '';
    if (!downloadUrl && bodyUrl && isAllowedThemeStoreUrl(bodyUrl, extraAllowedHosts)) {
      downloadUrl = bodyUrl;
      urlSource = 'request';
    }
    if (!downloadUrl) {
      const derived = deriveReleaseDownloadUrl(assetSpec);
      if (derived && isAllowedThemeStoreUrl(derived, extraAllowedHosts)) {
        downloadUrl = derived;
        urlSource = 'derived-release';
      } else if (bodyUrl) {
        downloadUrl = bodyUrl;
        urlSource = 'request';
      }
    }
    if (!downloadUrl) {
      sendJson(res, 400, {
        ok: false,
        code: 'EXTERNAL_ASSET_URL_MISSING',
        error: '该外置资源尚未配置下载 URL，请提供白名单 downloadUrl 或从社区 Release 手动获取',
        filename: assetSpec.filename || null,
        description: assetSpec.description || null,
      });
      return true;
    }

    if (!isAllowedThemeStoreUrl(downloadUrl, extraAllowedHosts)) {
      sendJson(res, 400, {
        ok: false,
        code: 'DISALLOWED_URL',
        error: '外置资源下载 URL 不在允许的白名单域名内（SSRF 防护已拦截）',
      });
      return true;
    }

    let downloaded;
    try {
      downloaded = await fetchAllowedBuffer(downloadUrl, {
        fetchFn,
        maxBytes: (deps && Number(deps.maxExternalAssetBytes)) || MAX_EXTERNAL_ASSET_BYTES,
        timeoutMs: (deps && Number(deps.externalTimeoutMs)) || 60000,
        extraAllowedHosts,
      });
    } catch (err) {
      sendJson(res, err.statusCode || 502, {
        ok: false,
        code: err.code || 'EXTERNAL_ASSET_DOWNLOAD_FAILED',
        error: '外置资源下载失败：' + String((err && err.message) || err),
      });
      return true;
    }

    // P1-10: 下载后校验实际字节长度等于声明的 sizeBytes
    if (assetSpec.sizeBytes != null) {
      const expectedSize = Number(assetSpec.sizeBytes);
      if (Number.isInteger(expectedSize) && expectedSize > 0 && downloaded.buffer.length !== expectedSize) {
        sendJson(res, 400, {
          ok: false,
          code: 'EXTERNAL_ASSET_SIZE_MISMATCH',
          error: `外置资源实际体积（${downloaded.buffer.length} 字节）与声明的 sizeBytes（${expectedSize} 字节）不一致，已丢弃`,
          expectedSizeBytes: expectedSize,
          actualSizeBytes: downloaded.buffer.length,
        });
        return true;
      }
    }

    const actualSha256 = crypto.createHash('sha256').update(downloaded.buffer).digest('hex');
    const expectedSha256 = (typeof assetSpec.sha256 === 'string' && /^[0-9a-fA-F]{64}$/.test(assetSpec.sha256.trim()))
      ? assetSpec.sha256.trim().toLowerCase()
      : null;

    if (expectedSha256 && actualSha256 !== expectedSha256) {
      sendJson(res, 400, {
        ok: false,
        code: 'SHA256_MISMATCH',
        error: '外置资源 SHA-256 校验不匹配，已丢弃文件（可能被篡改或下载损坏）',
        expectedSha256,
        actualSha256,
      });
      return true;
    }

    const targetDir = path.join(wallpapersRoot, themeId);
    if (!isWithinDir(wallpapersRoot, targetDir)) {
      sendJson(res, 400, { ok: false, error: '非法壁纸解压目标目录' });
      return true;
    }

    const filenameHint = String(assetSpec.filename || path.basename(new URL(downloadUrl).pathname) || `${assetKey}.bin`);
    const isZip = filenameHint.toLowerCase().endsWith('.zip')
      || (downloaded.buffer.length >= 4 && downloaded.buffer.readUInt32LE(0) === 0x04034b50);

    if (isZip) {
      try {
        const resZip = extractZipSafely(downloaded.buffer, targetDir, {
          maxEntries: (deps && Number(deps.maxZipEntries)) || MAX_ZIP_ENTRIES,
          maxTotalBytes: (deps && Number(deps.maxZipUncompressedBytes)) || MAX_ZIP_UNCOMPRESSED_BYTES,
        });
        sendJson(res, 200, {
          ok: true,
          themeId,
          assetKey,
          mode: 'zip-extracted',
          urlSource,
          downloadUrl,
          bytesDownloaded: downloaded.buffer.length,
          sha256: actualSha256,
          sha256Verified: Boolean(expectedSha256),
          extractedCount: resZip.extractedCount,
          extractedBytes: resZip.totalBytes,
          files: resZip.files,
          targetDir: redactHome(targetDir),
        });
        return true;
      } catch (err) {
        const statusCode = (err && (err.code === 'ZIP_SLIP_BLOCKED' || err.code === 'ZIP_BOMB_BLOCKED' || err.code === 'INVALID_ZIP' || err.code === 'ZIP_CRC_MISMATCH')) ? 400 : 500;
        sendJson(res, statusCode, {
          ok: false,
          code: (err && err.code) || 'ZIP_EXTRACT_FAILED',
          error: String((err && err.message) || err),
        });
        return true;
      }
    }

    // 非 ZIP：仅允许安全单张图片文件
    const safeName = path.basename(filenameHint);
    if (!isSafeSingleAssetFilename(safeName)) {
      sendJson(res, 400, {
        ok: false,
        code: 'UNSUPPORTED_EXTERNAL_ASSET',
        error: '仅支持 .zip 壁纸包或安全图片文件（png/jpg/webp/svg）',
      });
      return true;
    }
    if (!matchesImageMagic(downloaded.buffer, path.extname(safeName).toLowerCase())) {
      sendJson(res, 400, { ok: false, code: 'INVALID_IMAGE_MAGIC', error: '外置图片魔数校验失败' });
      return true;
    }

    fs.mkdirSync(targetDir, { recursive: true });
    const destFile = path.join(targetDir, safeName);
    const tmpFile = destFile + '.tmp-' + process.pid + '-' + crypto.randomBytes(4).toString('hex');
    try {
      fs.writeFileSync(tmpFile, downloaded.buffer);
      fs.renameSync(tmpFile, destFile);
    } catch (err) {
      try { fs.unlinkSync(tmpFile); } catch {}
      sendJson(res, 500, { ok: false, error: '外置图片落盘失败：' + String((err && err.message) || err) });
      return true;
    }

    sendJson(res, 200, {
      ok: true,
      themeId,
      assetKey,
      mode: 'single-image',
      urlSource,
      downloadUrl,
      bytesDownloaded: downloaded.buffer.length,
      sha256: actualSha256,
      sha256Verified: Boolean(expectedSha256),
      extractedCount: 1,
      files: [safeName],
      targetDir: redactHome(targetDir),
    });
    return true;
  }

  sendJson(res, 404, { ok: false, error: '未知主题商店路由：' + pathname });
  return true;
}
