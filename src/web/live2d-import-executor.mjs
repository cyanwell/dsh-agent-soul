// src/web/live2d-import-executor.mjs
// AgentSoul 4.6.5-preview.3 — Live2D / SoulRig / MicroRig 安全导入执行器
// 对齐契约：src/web/live2d-pet-http.mjs:L1083-1086 (importExecutor + rollbackStagedImport)
//
// 安全与诚实边界：
//   - 仅允许受控逻辑资产句柄（assetHandle），拒绝任何本地路径、盘符、UNC、URL 与目录遍历。
//   - 源资产仅从 <dataDir>/live2d-import-inbox/ 读取；全程 lstat + realpath 包含校验，拒绝符号链接逃逸。
//   - 安全 ZIP/目录解包（支持 Stored 0 与 Deflate 8）：严格限制压缩包体积、文件数量、单文件大小、总解压体积与膨胀比（防 Zip Bomb）。
//   - 白名单扩展名与魔数校验，拒绝可执行/脚本/HTML/SVG 等危险文件。
//   - 原子暂存至隔离目录 <dataDir>/live2d-staging/<jobId>/，失败/取消时完整回滚清理。
//   - 基于真实提取内容计算 SHA-256 摘要、字节数、显存估算与 8 项 QA Gate，绝不伪造通过证据。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const SAFE_ID_RE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,79}$/;
const SAFE_HANDLE_RE = /^[A-Za-z0-9][A-Za-z0-9._:-]{0,79}$/;

export const DEFAULT_IMPORT_LIMITS = Object.freeze({
  maxArchiveBytes: 64 * 1024 * 1024,
  maxExtractedBytes: 128 * 1024 * 1024,
  maxSingleFileBytes: 48 * 1024 * 1024,
  maxFiles: 256,
  maxCompressionRatio: 32,
  maxWalkDepth: 8,
  maxVramBudgetMb: 512,
});

const ALLOWED_EXTENSIONS = new Set([
  '.soulrig',
  '.microrig',
  '.moc3',
  '.json',
  '.png',
  '.webp',
  '.jpg',
  '.jpeg',
  '.bin',
  '.psd',
]);

// Allow LICENSE.md solely for provenance verification in user-supplied character packs.
const ALLOWED_SPECIAL_BASENAMES = new Set(['license.md', 'license.txt']);

const NON_REDISTRIBUTABLE_LICENSE_RE = /\b(?:CC\s*BY[\s-]*(?:NC|ND)|AGPL|GPL|NON[\s-]*COMMERCIAL|NO[\s-]*DERIV)/i;

const FORBIDDEN_EXTENSIONS = new Set([
  '.exe', '.dll', '.so', '.dylib', '.bat', '.cmd', '.ps1', '.sh',
  '.js', '.mjs', '.cjs', '.ts', '.html', '.htm', '.svg', '.vbs', '.msi',
]);

const REQUIRED_QA_GATES = Object.freeze([
  'zOrder',
  'alphaSeam',
  'whiteHalo',
  'faceAnchors',
  'uvMesh',
  'headRotation',
  'vramBudget',
  'semanticCompleteness',
]);

const SOURCE_CANDIDATE_EXTS = Object.freeze([
  '',
  '.soulrig',
  '.microrig',
  '.zip',
  '.psd',
]);

const ZIP_LOCAL_HEADER_SIG = 0x04034b50;
const ZIP_CENTRAL_HEADER_SIG = 0x02014b50;
const ZIP_EOCD_SIG = 0x06054b50;
const S_IFMT = 0o170000;
const S_IFLNK = 0o120000;

function sha256Hex(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function makeAbortError() {
  const err = new Error('IMPORT_ABORTED');
  err.code = 'ABORT_ERR';
  return err;
}

function checkAborted(signal) {
  if (signal && signal.aborted) {
    throw makeAbortError();
  }
}

export function isSafeRelativeEntryPath(rawName) {
  if (typeof rawName !== 'string' || !rawName) return false;
  if (rawName.includes('\0') || /[\x01-\x1f\x7f]/.test(rawName)) return false;
  if (rawName.includes('\\')) return false;
  if (rawName.startsWith('/') || /^[A-Za-z]:/.test(rawName)) return false;
  const parts = rawName.split('/');
  for (const seg of parts) {
    if (seg === '' || seg === '.' || seg === '..') return false;
    if (/[<>:"|?*]/.test(seg)) return false;
  }
  return true;
}

function isInsideRoot(rootAbs, targetAbs) {
  const rel = path.relative(rootAbs, targetAbs);
  return Boolean(rel) && !rel.startsWith('..') && !path.isAbsolute(rel);
}

function isSameOrInsideRoot(rootAbs, targetAbs) {
  const rel = path.relative(rootAbs, targetAbs);
  return rel === '' || (!rel.startsWith('..') && !path.isAbsolute(rel));
}

function ensureSafeSubdir(rootAbs, childName) {
  if (!SAFE_ID_RE.test(String(childName || ''))) return null;
  const candidate = path.resolve(rootAbs, childName);
  if (!isInsideRoot(rootAbs, candidate)) return null;
  return candidate;
}

function safeRmDir(rootDir, targetDir) {
  if (!rootDir || !targetDir) return false;
  const rootAbs = path.resolve(rootDir);
  const targetAbs = path.resolve(targetDir);
  if (!isInsideRoot(rootAbs, targetAbs)) return false;
  try {
    fs.rmSync(targetAbs, { recursive: true, force: true });
    return true;
  } catch {
    return false;
  }
}

function atomicWriteFile(filePath, buf) {
  const dir = path.dirname(filePath);
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  const tmp = `${filePath}.tmp.${process.pid}.${crypto.randomBytes(4).toString('hex')}`;
  try {
    fs.writeFileSync(tmp, buf, { mode: 0o600 });
    fs.renameSync(tmp, filePath);
  } catch (err) {
    try { fs.unlinkSync(tmp); } catch {}
    throw err;
  }
}

function validateFileExtension(relPath) {
  const lower = relPath.toLowerCase();
  const base = path.posix.basename(lower);
  if (ALLOWED_SPECIAL_BASENAMES.has(base)) {
    return path.extname(lower);
  }
  const ext = path.extname(lower);
  if (FORBIDDEN_EXTENSIONS.has(ext)) {
    const err = new Error('FORBIDDEN_ASSET_EXTENSION');
    err.code = 'FORBIDDEN_ASSET_EXTENSION';
    throw err;
  }
  if (!ALLOWED_EXTENSIONS.has(ext)) {
    const err = new Error('UNSUPPORTED_ASSET_EXTENSION');
    err.code = 'UNSUPPORTED_ASSET_EXTENSION';
    throw err;
  }
  return ext;
}

function validateAssetHandle(rawHandle) {
  if (typeof rawHandle !== 'string') return false;
  const trimmed = rawHandle.trim();
  if (!SAFE_HANDLE_RE.test(trimmed)) return false;
  if (trimmed.includes('..') || trimmed.includes('/') || trimmed.includes('\\')) return false;
  if (/^[A-Za-z]:/.test(trimmed)) return false;
  return true;
}

function isZipBuffer(buf) {
  return buf.byteLength >= 4 && buf.readUInt32LE(0) === ZIP_LOCAL_HEADER_SIG;
}

function isMicroRigBuffer(buf) {
  return buf.byteLength >= 20 && buf.subarray(0, 8).toString('ascii') === 'MICRORIG';
}

function isPngBuffer(buf) {
  return buf.byteLength >= 8
    && buf[0] === 0x89 && buf[1] === 0x50 && buf[2] === 0x4e && buf[3] === 0x47
    && buf[4] === 0x0d && buf[5] === 0x0a && buf[6] === 0x1a && buf[7] === 0x0a;
}

function isWebpBuffer(buf) {
  return buf.byteLength >= 12
    && buf.subarray(0, 4).toString('ascii') === 'RIFF'
    && buf.subarray(8, 12).toString('ascii') === 'WEBP';
}

function isJpegBuffer(buf) {
  return buf.byteLength >= 3 && buf[0] === 0xff && buf[1] === 0xd8 && buf[2] === 0xff;
}

function isPsdBuffer(buf) {
  return buf.byteLength >= 4 && buf.subarray(0, 4).toString('ascii') === '8BPS';
}

function validateImageMagicIfNeeded(ext, buf) {
  if (ext === '.png' && !isPngBuffer(buf)) throw Object.assign(new Error('INVALID_PNG_MAGIC'), { code: 'INVALID_ASSET_MAGIC' });
  if (ext === '.webp' && !isWebpBuffer(buf)) throw Object.assign(new Error('INVALID_WEBP_MAGIC'), { code: 'INVALID_ASSET_MAGIC' });
  if ((ext === '.jpg' || ext === '.jpeg') && !isJpegBuffer(buf)) throw Object.assign(new Error('INVALID_JPEG_MAGIC'), { code: 'INVALID_ASSET_MAGIC' });
  if (ext === '.psd' && !isPsdBuffer(buf)) throw Object.assign(new Error('INVALID_PSD_MAGIC'), { code: 'INVALID_ASSET_MAGIC' });
}

function findEocdOffset(zipBuf) {
  const minOffset = Math.max(0, zipBuf.byteLength - 65557);
  for (let i = zipBuf.byteLength - 22; i >= minOffset; i -= 1) {
    if (zipBuf.readUInt32LE(i) === ZIP_EOCD_SIG) return i;
  }
  return -1;
}

/**
 * 纯 Node 安全 ZIP 解包器（零外部依赖，防 Zip Slip / Symlink / Zip Bomb）。
 * 返回 [{ relPath, bytes, ext }]。
 */
export function extractZipEntriesSafe(zipBuf, limits = DEFAULT_IMPORT_LIMITS, signal = null) {
  const cfg = { ...DEFAULT_IMPORT_LIMITS, ...(limits || {}) };
  if (!Buffer.isBuffer(zipBuf) || zipBuf.byteLength < 22) {
    throw Object.assign(new Error('INVALID_ZIP_ARCHIVE'), { code: 'INVALID_ARCHIVE' });
  }
  if (zipBuf.byteLength > cfg.maxArchiveBytes) {
    throw Object.assign(new Error('ARCHIVE_TOO_LARGE'), { code: 'ARCHIVE_TOO_LARGE' });
  }
  const eocdOffset = findEocdOffset(zipBuf);
  if (eocdOffset < 0) {
    throw Object.assign(new Error('MISSING_ZIP_EOCD'), { code: 'INVALID_ARCHIVE' });
  }
  const totalEntries = zipBuf.readUInt16LE(eocdOffset + 10);
  const cdSize = zipBuf.readUInt32LE(eocdOffset + 12);
  const cdOffset = zipBuf.readUInt32LE(eocdOffset + 16);
  if (totalEntries === 0) {
    throw Object.assign(new Error('EMPTY_ZIP_ARCHIVE'), { code: 'EMPTY_ARCHIVE' });
  }
  if (totalEntries > cfg.maxFiles) {
    throw Object.assign(new Error('ZIP_ENTRY_LIMIT_EXCEEDED'), { code: 'TOO_MANY_FILES' });
  }
  if (cdOffset + cdSize > eocdOffset) {
    throw Object.assign(new Error('CORRUPT_ZIP_CENTRAL_DIR'), { code: 'INVALID_ARCHIVE' });
  }

  const results = [];
  let cursor = cdOffset;
  let totalExtracted = 0;

  for (let idx = 0; idx < totalEntries; idx += 1) {
    checkAborted(signal);
    if (cursor + 46 > zipBuf.byteLength || zipBuf.readUInt32LE(cursor) !== ZIP_CENTRAL_HEADER_SIG) {
      throw Object.assign(new Error('CORRUPT_ZIP_ENTRY'), { code: 'INVALID_ARCHIVE' });
    }
    const method = zipBuf.readUInt16LE(cursor + 10);
    const compressedSize = zipBuf.readUInt32LE(cursor + 20);
    const uncompressedSize = zipBuf.readUInt32LE(cursor + 24);
    const fileNameLen = zipBuf.readUInt16LE(cursor + 28);
    const extraLen = zipBuf.readUInt16LE(cursor + 30);
    const commentLen = zipBuf.readUInt16LE(cursor + 32);
    const externalAttrs = zipBuf.readUInt32LE(cursor + 38);
    const localHeaderOffset = zipBuf.readUInt32LE(cursor + 42);

    const nameEnd = cursor + 46 + fileNameLen;
    if (nameEnd > zipBuf.byteLength) {
      throw Object.assign(new Error('CORRUPT_ZIP_FILENAME'), { code: 'INVALID_ARCHIVE' });
    }
    const rawName = zipBuf.subarray(cursor + 46, nameEnd).toString('utf8');
    cursor = nameEnd + extraLen + commentLen;

    // 拒绝符号链接（Unix mode S_IFLNK）
    const unixMode = (externalAttrs >>> 16) & 0xffff;
    if ((unixMode & S_IFMT) === S_IFLNK) {
      throw Object.assign(new Error('ZIP_SYMLINK_FORBIDDEN'), { code: 'SYMLINK_FORBIDDEN' });
    }

    // 跳过显式目录项（仍检查路径遍历）
    if (rawName.endsWith('/')) {
      const dirClean = rawName.slice(0, -1);
      if (dirClean && !isSafeRelativeEntryPath(dirClean)) {
        throw Object.assign(new Error('ZIP_PATH_TRAVERSAL'), { code: 'PATH_TRAVERSAL' });
      }
      continue;
    }

    if (!isSafeRelativeEntryPath(rawName)) {
      throw Object.assign(new Error('ZIP_PATH_TRAVERSAL'), { code: 'PATH_TRAVERSAL' });
    }
    const ext = validateFileExtension(rawName);

    if (uncompressedSize > cfg.maxSingleFileBytes) {
      throw Object.assign(new Error('ZIP_FILE_TOO_LARGE'), { code: 'FILE_TOO_LARGE' });
    }
    if (compressedSize > 0 && uncompressedSize / compressedSize > cfg.maxCompressionRatio) {
      throw Object.assign(new Error('ZIP_BOMB_DETECTED'), { code: 'ZIP_BOMB_DETECTED' });
    }
    if (totalExtracted + uncompressedSize > cfg.maxExtractedBytes) {
      throw Object.assign(new Error('ZIP_TOTAL_SIZE_EXCEEDED'), { code: 'TOTAL_SIZE_EXCEEDED' });
    }

    if (localHeaderOffset + 30 > zipBuf.byteLength || zipBuf.readUInt32LE(localHeaderOffset) !== ZIP_LOCAL_HEADER_SIG) {
      throw Object.assign(new Error('CORRUPT_ZIP_LOCAL_HEADER'), { code: 'INVALID_ARCHIVE' });
    }
    const lNameLen = zipBuf.readUInt16LE(localHeaderOffset + 26);
    const lExtraLen = zipBuf.readUInt16LE(localHeaderOffset + 28);
    const dataStart = localHeaderOffset + 30 + lNameLen + lExtraLen;
    const dataEnd = dataStart + compressedSize;
    if (dataEnd > zipBuf.byteLength) {
      throw Object.assign(new Error('CORRUPT_ZIP_DATA_BOUNDS'), { code: 'INVALID_ARCHIVE' });
    }

    const compressedSlice = zipBuf.subarray(dataStart, dataEnd);
    let data;
    if (method === 0) {
      data = Buffer.from(compressedSlice);
    } else if (method === 8) {
      data = zlib.inflateRawSync(compressedSlice, { maxOutputLength: cfg.maxSingleFileBytes });
    } else {
      throw Object.assign(new Error('UNSUPPORTED_ZIP_METHOD'), { code: 'UNSUPPORTED_ARCHIVE_METHOD' });
    }

    if (data.byteLength > cfg.maxSingleFileBytes || totalExtracted + data.byteLength > cfg.maxExtractedBytes) {
      throw Object.assign(new Error('ZIP_DECOMPRESSED_SIZE_EXCEEDED'), { code: 'TOTAL_SIZE_EXCEEDED' });
    }
    if (compressedSize > 0 && data.byteLength / compressedSize > cfg.maxCompressionRatio) {
      throw Object.assign(new Error('ZIP_BOMB_DETECTED'), { code: 'ZIP_BOMB_DETECTED' });
    }
    validateImageMagicIfNeeded(ext, data);
    totalExtracted += data.byteLength;
    results.push({ relPath: rawName, bytes: data, ext });
  }

  if (results.length === 0) {
    throw Object.assign(new Error('EMPTY_ZIP_FILES'), { code: 'EMPTY_ARCHIVE' });
  }
  return results;
}

function collectDirectoryEntriesSafe(rootDirAbs, limits, signal) {
  const results = [];
  let totalBytes = 0;

  function walk(curDir, relPrefix, depth) {
    checkAborted(signal);
    if (depth > limits.maxWalkDepth) {
      throw Object.assign(new Error('DIR_DEPTH_EXCEEDED'), { code: 'DIR_DEPTH_EXCEEDED' });
    }
    const items = fs.readdirSync(curDir, { withFileTypes: true });
    for (const ent of items) {
      checkAborted(signal);
      const absPath = path.join(curDir, ent.name);
      const lst = fs.lstatSync(absPath);
      if (lst.isSymbolicLink()) {
        throw Object.assign(new Error('DIR_SYMLINK_FORBIDDEN'), { code: 'SYMLINK_FORBIDDEN' });
      }
      const realPath = fs.realpathSync(absPath);
      if (!isInsideRoot(rootDirAbs, realPath)) {
        throw Object.assign(new Error('DIR_PATH_ESCAPE'), { code: 'PATH_TRAVERSAL' });
      }
      const relPath = relPrefix ? `${relPrefix}/${ent.name}` : ent.name;
      if (!isSafeRelativeEntryPath(relPath)) {
        throw Object.assign(new Error('DIR_INVALID_ENTRY_NAME'), { code: 'PATH_TRAVERSAL' });
      }
      if (lst.isDirectory()) {
        walk(absPath, relPath, depth + 1);
      } else if (lst.isFile()) {
        if (results.length >= limits.maxFiles) {
          throw Object.assign(new Error('DIR_FILE_COUNT_EXCEEDED'), { code: 'TOO_MANY_FILES' });
        }
        const ext = validateFileExtension(relPath);
        if (lst.size > limits.maxSingleFileBytes) {
          throw Object.assign(new Error('DIR_FILE_TOO_LARGE'), { code: 'FILE_TOO_LARGE' });
        }
        if (totalBytes + lst.size > limits.maxExtractedBytes) {
          throw Object.assign(new Error('DIR_TOTAL_SIZE_EXCEEDED'), { code: 'TOTAL_SIZE_EXCEEDED' });
        }
        const bytes = fs.readFileSync(realPath);
        validateImageMagicIfNeeded(ext, bytes);
        totalBytes += bytes.byteLength;
        results.push({ relPath, bytes, ext });
      }
    }
  }

  walk(rootDirAbs, '', 0);
  if (results.length === 0) {
    throw Object.assign(new Error('EMPTY_IMPORT_DIR'), { code: 'EMPTY_ARCHIVE' });
  }
  return results;
}

function parseMicroRigManifest(buf) {
  if (!isMicroRigBuffer(buf)) return { ok: false, reason: 'BAD_MAGIC' };
  const manifestLen = buf.readUInt32LE(12);
  const manifestCrc = buf.readUInt32LE(16);
  if (manifestLen === 0 || manifestLen > 4 * 1024 * 1024 || 20 + manifestLen > buf.byteLength) {
    return { ok: false, reason: 'BAD_MANIFEST_LEN' };
  }
  const mBuf = buf.subarray(20, 20 + manifestLen);
  if (typeof zlib.crc32 === 'function') {
    const actualCrc = zlib.crc32(mBuf) >>> 0;
    if (actualCrc !== manifestCrc) return { ok: false, reason: 'CRC_MISMATCH' };
  }
  try {
    return { ok: true, manifest: JSON.parse(mBuf.toString('utf8')) };
  } catch {
    return { ok: false, reason: 'INVALID_JSON' };
  }
}

function parseJsonSafe(buf) {
  try {
    const parsed = JSON.parse(buf.toString('utf8'));
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

function extractFieldFromLicenseText(text, keys) {
  for (const key of keys) {
    const re = new RegExp(`^\\s*(?:[-*]\\s*)?${key}\\s*[:：]\\s*(.+)$`, 'im');
    const m = re.exec(text);
    if (m && m[1] && m[1].trim()) return m[1].trim().slice(0, 240);
  }
  return '';
}

/**
 * 识别并校验用户本地提供的 langcore-live2d-studio 角色包（零捆绑、零再分发）。
 * P2-08：支持单层包裹目录归一化（如 `ai-deepseek/rig.json`），并拒绝歧义重复清单。
 * 判定结构：rig.json + pack.json + parts/*.{png,webp,jpg,jpeg} + 必备 LICENSE.md。
 * 严格遵循 docs/ui-constitution-v1.md Rule 5 Hard Gate C：强制要求 { license, sourceUrl, author } 溯源元数据。
 */
export function detectLangcorePack(entries) {
  const list = Array.isArray(entries) ? entries : [];
  const rigEntries = list.filter((e) => {
    const norm = String(e.relPath || '').replace(/\\/g, '/').toLowerCase();
    return norm === 'rig.json' || norm.endsWith('/rig.json');
  });
  const packEntries = list.filter((e) => {
    const norm = String(e.relPath || '').replace(/\\/g, '/').toLowerCase();
    return norm === 'pack.json' || norm.endsWith('/pack.json');
  });
  if (rigEntries.length === 0 && packEntries.length === 0) {
    return { isLangcore: false, ok: true, provenance: null, packRootPrefix: '' };
  }
  if (rigEntries.length > 1 || packEntries.length > 1) {
    return {
      isLangcore: true,
      ok: false,
      errorCode: 'AMBIGUOUS_LANGCORE_MANIFEST',
      error: '检测到多个 rig.json 或 pack.json 清单，拒绝歧义导入',
    };
  }
  if (rigEntries.length !== 1 || packEntries.length !== 1) {
    return {
      isLangcore: true,
      ok: false,
      errorCode: 'INVALID_LANGCORE_MANIFEST',
      error: 'langcore 角色包必须同时包含 rig.json 与 pack.json',
    };
  }

  const rigPath = String(rigEntries[0].relPath || '').replace(/\\/g, '/');
  const packPath = String(packEntries[0].relPath || '').replace(/\\/g, '/');
  const rigDir = path.posix.dirname(rigPath) === '.' ? '' : `${path.posix.dirname(rigPath)}/`;
  const packDir = path.posix.dirname(packPath) === '.' ? '' : `${path.posix.dirname(packPath)}/`;
  if (rigDir !== packDir) {
    return {
      isLangcore: true,
      ok: false,
      errorCode: 'AMBIGUOUS_LANGCORE_MANIFEST',
      error: 'rig.json 与 pack.json 必须位于同一包裹根目录',
    };
  }
  const packRootPrefix = rigDir;
  const relativeToPack = (relPath) => {
    const norm = String(relPath || '').replace(/\\/g, '/');
    if (!packRootPrefix) return norm;
    return norm.startsWith(packRootPrefix) ? norm.slice(packRootPrefix.length) : null;
  };

  const rigJson = parseJsonSafe(rigEntries[0].bytes);
  const packJson = parseJsonSafe(packEntries[0].bytes);
  if (!rigJson || !packJson) {
    return { isLangcore: true, ok: false, errorCode: 'INVALID_LANGCORE_MANIFEST', error: 'rig.json 或 pack.json 不是合法 JSON 对象' };
  }

  const byLower = new Map();
  const partImages = [];
  for (const e of list) {
    const rel = relativeToPack(e.relPath);
    if (rel === null) continue;
    byLower.set(rel.toLowerCase(), { ...e, packRelPath: rel });
    if (/^parts\/[^/]+\.(?:png|webp|jpg|jpeg)$/i.test(rel)) {
      partImages.push(e);
    }
  }
  if (partImages.length === 0) {
    return { isLangcore: true, ok: false, errorCode: 'LANGCORE_PARTS_MISSING', error: 'langcore 角色包缺少 parts/ 图层纹理文件' };
  }

  const licenseEntry = byLower.get('license.md') || byLower.get('license.txt');
  if (!licenseEntry) {
    return {
      isLangcore: true,
      ok: false,
      errorCode: 'PROVENANCE_REQUIRED',
      error: '缺少 LICENSE.md：依 UI 宪法 Rule 5 Hard Gate C，拒绝导入无许可溯源文件的 langcore 角色包',
    };
  }

  const licenseText = licenseEntry.bytes.toString('utf8');
  const provRaw = packJson.provenance && typeof packJson.provenance === 'object' ? packJson.provenance : {};
  const license = String(provRaw.license || packJson.license || extractFieldFromLicenseText(licenseText, ['license', '许可', '协议'])).trim();
  const sourceUrl = String(provRaw.sourceUrl || packJson.sourceUrl || extractFieldFromLicenseText(licenseText, ['sourceUrl', 'source', '来源', 'url'])).trim();
  const author = String(provRaw.author || packJson.author || extractFieldFromLicenseText(licenseText, ['author', 'creator', '作者', '画师'])).trim();

  if (!license || !sourceUrl || !author) {
    return {
      isLangcore: true,
      ok: false,
      errorCode: 'PROVENANCE_REQUIRED',
      error: 'langcore 角色包必须完整声明 license、sourceUrl 与 author 三项溯源字段',
    };
  }

  let parsedSourceUrl;
  try {
    parsedSourceUrl = new URL(sourceUrl);
  } catch {
    return {
      isLangcore: true,
      ok: false,
      errorCode: 'PROVENANCE_REQUIRED',
      error: 'sourceUrl 必须是合法 URL（如 https://github.com/...）',
    };
  }
  if (parsedSourceUrl.protocol !== 'https:' && parsedSourceUrl.protocol !== 'http:') {
    return {
      isLangcore: true,
      ok: false,
      errorCode: 'PROVENANCE_REQUIRED',
      error: 'sourceUrl 仅允许 http/https 协议',
    };
  }

  // Cross-check both declared license and LICENSE.md text so a permissive pack.json cannot override restrictive terms.
  const licenseRestricted = NON_REDISTRIBUTABLE_LICENSE_RE.test(license)
    || NON_REDISTRIBUTABLE_LICENSE_RE.test(licenseText);
  const redistributionAllowed = !licenseRestricted;
  return {
    isLangcore: true,
    ok: true,
    format: 'langcore_webgl2_layers',
    packRootPrefix,
    partCount: partImages.length,
    desktopBridgeRequired: true,
    provenance: {
      license,
      sourceUrl: parsedSourceUrl.toString(),
      author,
      licenseFile: licenseEntry.packRelPath || licenseEntry.relPath,
      redistributionAllowed,
      localOnly: true,
    },
  };
}

function isSoulRigBinaryValid(buf) {
  // Require recognizable SoulRig magic header ("SOULRIG") or structured JSON container with layers/deformers.
  if (!Buffer.isBuffer(buf) || buf.byteLength < 16) return false;
  if (buf.subarray(0, 7).toString('ascii') === 'SOULRIG') return true;
  const parsed = parseJsonSafe(buf);
  return Boolean(parsed && (Array.isArray(parsed.layers) || Array.isArray(parsed.parts) || parsed.schema === 'soulrig.ir.v1'));
}

function isMoc3BinaryValid(buf) {
  return Buffer.isBuffer(buf) && buf.byteLength >= 8 && buf.subarray(0, 4).toString('ascii') === 'MOC3';
}

function evaluateExtractedQa(entries, primaryPayload, targetCarrier, limits, nowMs, langcoreInfo = null) {
  const totalBytes = entries.reduce((sum, e) => sum + e.bytes.byteLength, 0);
  const estimatedVramMb = Math.max(8, Math.min(2048, Math.round((totalBytes / (1024 * 1024)) * 2.5) + 32));
  const mrEntry = entries.find((e) => e.ext === '.microrig');
  const srEntry = entries.find((e) => e.ext === '.soulrig');
  const moc3Entry = entries.find((e) => e.ext === '.moc3');

  let carrierParsed = false;
  let parsedManifest = null;
  if (langcoreInfo && langcoreInfo.isLangcore) {
    // Unsupported native desktop carrier: keep explicitly staged & non-activatable.
    carrierParsed = false;
  } else if (targetCarrier === 'microrig_v4' && mrEntry) {
    const parsedMr = parseMicroRigManifest(mrEntry.bytes);
    if (parsedMr.ok) {
      carrierParsed = true;
      parsedManifest = parsedMr.manifest;
    }
  } else if (targetCarrier === 'soulrig_v5' && srEntry && isSoulRigBinaryValid(srEntry.bytes)) {
    carrierParsed = true;
    parsedManifest = parseJsonSafe(srEntry.bytes)
      || (entries.find((e) => e.ext === '.json') ? parseJsonSafe(entries.find((e) => e.ext === '.json').bytes) : null);
  } else if (targetCarrier === 'legacy_live2d' && moc3Entry && isMoc3BinaryValid(moc3Entry.bytes)) {
    const modelJson = entries.find((e) => e.ext === '.json' && parseJsonSafe(e.bytes) !== null);
    if (modelJson) {
      carrierParsed = true;
      parsedManifest = parseJsonSafe(modelJson.bytes);
    }
  } else if (targetCarrier === 'webgl2_open_rig') {
    const modelJson = entries.find((e) => e.ext === '.json' && parseJsonSafe(e.bytes) !== null);
    if (modelJson) {
      const parsed = parseJsonSafe(modelJson.bytes);
      if (parsed && (parsed.schema || parsed.qa)) {
        carrierParsed = true;
        parsedManifest = parsed;
      }
    }
  }

  // Require explicit per-gate QA evidence (never silently auto-pass missing visual/rig QA checks!).
  const qaObj = parsedManifest && parsedManifest.qa && typeof parsedManifest.qa === 'object' ? parsedManifest.qa : null;
  const qaGatesObj = qaObj && qaObj.gates && typeof qaObj.gates === 'object' ? qaObj.gates : qaObj;
  const explicitGatePass = (name) => {
    if (!carrierParsed || !qaGatesObj) return false;
    const raw = qaGatesObj[name];
    if (raw === true) return true;
    if (raw && typeof raw === 'object' && raw.passed === true) return true;
    return false;
  };

  const gates = {
    zOrder: { passed: explicitGatePass('zOrder') },
    alphaSeam: { passed: explicitGatePass('alphaSeam') },
    whiteHalo: { passed: explicitGatePass('whiteHalo') },
    faceAnchors: { passed: explicitGatePass('faceAnchors') },
    uvMesh: { passed: explicitGatePass('uvMesh') },
    headRotation: { passed: explicitGatePass('headRotation') },
    vramBudget: { passed: estimatedVramMb <= limits.maxVramBudgetMb, estimatedMb: estimatedVramMb },
    semanticCompleteness: { passed: explicitGatePass('semanticCompleteness') },
  };

  const failedGates = REQUIRED_QA_GATES.filter((g) => !gates[g] || gates[g].passed !== true);
  const assetDigest = sha256Hex(primaryPayload);
  const isBridgeRequired = Boolean(langcoreInfo && langcoreInfo.isLangcore);
  const publishable = !isBridgeRequired && carrierParsed && failedGates.length === 0;

  return {
    assetDigest,
    verifiedBytes: primaryPayload.byteLength,
    estimatedVramMb,
    qaSummary: {
      passed: publishable,
      publishable,
      hardFailures: failedGates.length,
      warnings: (targetCarrier === 'legacy_live2d' || isBridgeRequired) ? 1 : 0,
      failedGates,
      assetDigest,
      gates,
      checkedAt: new Date(nowMs).toISOString(),
    },
  };
}

function selectPrimaryPayload(entries, targetCarrier, langcoreInfo = null) {
  if (!langcoreInfo || !langcoreInfo.isLangcore) {
    const preferredExt = targetCarrier === 'soulrig_v5'
      ? '.soulrig'
      : (targetCarrier === 'microrig_v4' ? '.microrig' : null);
    if (preferredExt) {
      const exact = entries.find((e) => e.ext === preferredExt);
      if (exact) return exact.bytes;
    }
    const rigFile = entries.find((e) => e.ext === '.soulrig' || e.ext === '.microrig' || e.ext === '.moc3' || e.ext === '.psd');
    if (rigFile && entries.length === 1) return rigFile.bytes;
  }

  // 多文件资产包：打包为确定性 JSON 索引容器（含每文件摘要与溯源记录），供完整验证与原子落盘
  const sorted = [...entries].sort((a, b) => a.relPath.localeCompare(b.relPath));
  const envelope = {
    schema: 'agentsoul.avatar.staged-bundle/v1',
    targetCarrier,
    ...(langcoreInfo && langcoreInfo.isLangcore ? {
      format: langcoreInfo.format,
      desktopBridgeRequired: true,
      partCount: langcoreInfo.partCount,
      provenance: langcoreInfo.provenance,
    } : {}),
    files: sorted.map((e) => ({
      path: e.relPath,
      bytes: e.bytes.byteLength,
      sha256: sha256Hex(e.bytes),
    })),
  };
  return Buffer.from(JSON.stringify(envelope, null, 2) + '\n', 'utf8');
}

function resolveInboxSource(inboxRoot, assetHandle) {
  if (!fs.existsSync(inboxRoot)) return null;
  const realInbox = fs.realpathSync(inboxRoot);
  for (const suffix of SOURCE_CANDIDATE_EXTS) {
    const candidate = path.resolve(realInbox, `${assetHandle}${suffix}`);
    if (!isInsideRoot(realInbox, candidate)) continue;
    if (!fs.existsSync(candidate)) continue;
    const lst = fs.lstatSync(candidate);
    if (lst.isSymbolicLink()) {
      throw Object.assign(new Error('INBOX_SYMLINK_FORBIDDEN'), { code: 'SYMLINK_FORBIDDEN' });
    }
    const realCandidate = fs.realpathSync(candidate);
    if (!isInsideRoot(realInbox, realCandidate)) {
      throw Object.assign(new Error('INBOX_PATH_ESCAPE'), { code: 'PATH_TRAVERSAL' });
    }
    return { realPath: realCandidate, stat: lst, ext: path.extname(realCandidate).toLowerCase() };
  }
  return null;
}

/**
 * 创建 Live2D / SoulRig / MicroRig 安全导入执行器工厂。
 * 供 src/web/server.mjs:L2298 / src/core-entry.mjs 薄挂载：
 *   const live2dImporter = createLive2dImportExecutor({ dataDir: config.dataDir });
 *   createLive2dPetController({ configPath, ...live2dImporter });
 */
export function createLive2dImportExecutor(options = {}) {
  const dataDir = typeof options.dataDir === 'string' && options.dataDir.trim()
    ? path.resolve(options.dataDir.trim())
    : null;
  const inboxRoot = options.inboxDir
    ? path.resolve(String(options.inboxDir))
    : (dataDir ? path.join(dataDir, 'live2d-import-inbox') : null);
  const stagingRoot = options.stagingDir
    ? path.resolve(String(options.stagingDir))
    : (dataDir ? path.join(dataDir, 'live2d-staging') : null);
  const limits = { ...DEFAULT_IMPORT_LIMITS, ...(options.limits || {}) };
  const nowFn = typeof options.now === 'function' ? options.now : () => Date.now();
  const resolveSource = typeof options.resolveSource === 'function' ? options.resolveSource : null;

  async function rollbackStagedImport({ jobId, stagedResult } = {}) {
    if (stagedResult && typeof stagedResult.stagedDir === 'string' && stagingRoot) {
      safeRmDir(stagingRoot, stagedResult.stagedDir);
    }
    if (stagingRoot && SAFE_ID_RE.test(String(jobId || ''))) {
      const target = ensureSafeSubdir(path.resolve(stagingRoot), String(jobId));
      if (target) safeRmDir(stagingRoot, target);
    }
    return { ok: true };
  }

  async function importExecutor(request = {}, context = {}) {
    const {
      jobId,
      assetHandle,
      modelName,
      targetCarrier = 'soulrig_v5',
    } = request || {};
    const signal = context && context.signal ? context.signal : null;
    const onProgress = context && typeof context.onProgress === 'function' ? context.onProgress : () => {};

    if (!SAFE_ID_RE.test(String(jobId || ''))) {
      throw Object.assign(new Error('INVALID_JOB_ID'), { code: 'INVALID_JOB_ID' });
    }
    if (!validateAssetHandle(assetHandle)) {
      throw Object.assign(new Error('INVALID_ASSET_HANDLE'), { code: 'INVALID_ASSET_HANDLE' });
    }

    checkAborted(signal);
    onProgress('decomposing', 25);

    const extForCarrier = targetCarrier === 'soulrig_v5'
      ? 'soulrig'
      : (targetCarrier === 'microrig_v4' ? 'microrig' : 'bin');

    let entries = null;
    if (resolveSource) {
      const custom = await resolveSource(request, context);
      if (Array.isArray(custom)) {
        entries = custom.map((item) => {
          const relPath = String(item.relPath || item.path || '').replace(/\\/g, '/');
          if (!isSafeRelativeEntryPath(relPath)) {
            throw Object.assign(new Error('SOURCE_PATH_TRAVERSAL'), { code: 'PATH_TRAVERSAL' });
          }
          const ext = validateFileExtension(relPath);
          const bytes = Buffer.isBuffer(item.bytes) ? item.bytes : Buffer.from(item.bytes || '');
          validateImageMagicIfNeeded(ext, bytes);
          return { relPath, bytes, ext };
        });
      } else if (Buffer.isBuffer(custom)) {
        entries = isZipBuffer(custom)
          ? extractZipEntriesSafe(custom, limits, signal)
          : [{ relPath: `avatar.${extForCarrier}`, bytes: custom, ext: `.${extForCarrier}` }];
      }
    } else {
      if (!inboxRoot) {
        throw Object.assign(new Error('IMPORT_INBOX_NOT_CONFIGURED'), { code: 'IMPORT_INBOX_NOT_CONFIGURED' });
      }
      const found = resolveInboxSource(inboxRoot, assetHandle);
      if (!found) {
        throw Object.assign(new Error('ASSET_NOT_FOUND_IN_INBOX'), { code: 'ASSET_NOT_FOUND' });
      }
      if (found.stat.isDirectory()) {
        entries = collectDirectoryEntriesSafe(found.realPath, limits, signal);
      } else {
        if (found.stat.size > limits.maxArchiveBytes) {
          throw Object.assign(new Error('ARCHIVE_TOO_LARGE'), { code: 'ARCHIVE_TOO_LARGE' });
        }
        const raw = fs.readFileSync(found.realPath);
        if (isZipBuffer(raw) || found.ext === '.zip') {
          entries = extractZipEntriesSafe(raw, limits, signal);
        } else {
          const relPath = path.basename(found.realPath);
          const ext = validateFileExtension(relPath);
          validateImageMagicIfNeeded(ext, raw);
          entries = [{ relPath, bytes: raw, ext }];
        }
      }
    }

    if (!entries || entries.length === 0) {
      throw Object.assign(new Error('EMPTY_IMPORT_SOURCE'), { code: 'EMPTY_ARCHIVE' });
    }

    // 校验是否为 langcore-live2d-studio 角色包并强制执行 Hard Gate C 溯源检查
    const langcoreInfo = detectLangcorePack(entries);
    if (langcoreInfo.isLangcore && !langcoreInfo.ok) {
      throw Object.assign(new Error(langcoreInfo.errorCode || 'PROVENANCE_REQUIRED'), {
        code: langcoreInfo.errorCode || 'PROVENANCE_REQUIRED',
      });
    }

    checkAborted(signal);
    onProgress('rigging', 55);

    const stagedDir = stagingRoot ? ensureSafeSubdir(path.resolve(stagingRoot), String(jobId)) : null;
    if (stagedDir) {
      fs.mkdirSync(stagedDir, { recursive: true, mode: 0o700 });
      try {
        for (const item of entries) {
          checkAborted(signal);
          const dest = path.resolve(stagedDir, item.relPath);
          if (!isInsideRoot(stagedDir, dest)) {
            throw Object.assign(new Error('STAGING_PATH_ESCAPE'), { code: 'PATH_TRAVERSAL' });
          }
          atomicWriteFile(dest, item.bytes);
        }
      } catch (err) {
        safeRmDir(stagingRoot, stagedDir);
        throw err;
      }
    }

    checkAborted(signal);
    onProgress('qa_checking', 78);

    const primaryPayload = selectPrimaryPayload(entries, targetCarrier, langcoreInfo);
    const modelId = `studio-${String(jobId).replace(/^imp-/, '').slice(0, 12).toLowerCase()}`;
    const qa = evaluateExtractedQa(entries, primaryPayload, targetCarrier, limits, nowFn(), langcoreInfo);

    let stagedFilePath = null;
    if (stagedDir) {
      stagedFilePath = path.resolve(stagedDir, `avatar.${extForCarrier}`);
      if (!isInsideRoot(stagedDir, stagedFilePath)) {
        safeRmDir(stagingRoot, stagedDir);
        throw Object.assign(new Error('STAGING_PATH_ESCAPE'), { code: 'PATH_TRAVERSAL' });
      }
      atomicWriteFile(stagedFilePath, primaryPayload);
    }

    checkAborted(signal);
    onProgress('staging', 92);

    let lastBackupDir = null;
    let lastCommittedDir = null;
    let commitFinalized = false;

    const restoreBackup = async () => {
      if (commitFinalized || !lastBackupDir || !lastCommittedDir) return false;
      try {
        if (!fs.existsSync(lastBackupDir)) return false;
        if (fs.existsSync(lastCommittedDir)) {
          fs.rmSync(lastCommittedDir, { recursive: true, force: true });
        }
        fs.renameSync(lastBackupDir, lastCommittedDir);
        lastBackupDir = null;
        return true;
      } catch {
        return false;
      }
    };

    const finalizeCommit = async () => {
      commitFinalized = true;
      if (lastBackupDir && fs.existsSync(lastBackupDir)) {
        try { fs.rmSync(lastBackupDir, { recursive: true, force: true }); } catch {}
      }
      lastBackupDir = null;
      return true;
    };

    const cleanup = async () => {
      await restoreBackup();
      if (stagedDir && stagingRoot) {
        safeRmDir(stagingRoot, stagedDir);
      }
    };

    const commitStagedAsset = async (destDir) => {
      if (!destDir) {
        return { bytes: primaryPayload };
      }
      const absDestDir = path.resolve(destDir);
      const targetModelId = path.basename(absDestDir);
      const modelsParent = path.dirname(absDestDir);
      if (!isInsideRoot(modelsParent, absDestDir)) {
        throw Object.assign(new Error('COMMIT_PATH_ESCAPE'), { code: 'PATH_TRAVERSAL' });
      }
      // P2-08: Stage full verified bundle in a sibling temp dir, verify digests & absence of symlinks, then atomically rename into place.
      const tmpCommitDir = path.join(modelsParent, `.tmp-${targetModelId}-${process.pid}-${crypto.randomBytes(4).toString('hex')}`);
      const backupDir = `${absDestDir}.bak-${process.pid}-${crypto.randomBytes(4).toString('hex')}`;
      fs.mkdirSync(tmpCommitDir, { recursive: true, mode: 0o700 });
      try {
        if (entries.length > 1) {
          for (const item of entries) {
            const outAsset = path.resolve(tmpCommitDir, 'assets', item.relPath);
            if (!isInsideRoot(tmpCommitDir, outAsset)) {
              throw Object.assign(new Error('COMMIT_PATH_ESCAPE'), { code: 'PATH_TRAVERSAL' });
            }
            atomicWriteFile(outAsset, item.bytes);
            const st = fs.lstatSync(outAsset);
            if (st.isSymbolicLink()) {
              throw Object.assign(new Error('COMMIT_SYMLINK_FORBIDDEN'), { code: 'SYMLINK_FORBIDDEN' });
            }
            const writtenDigest = sha256Hex(fs.readFileSync(outAsset));
            if (writtenDigest !== sha256Hex(item.bytes)) {
              throw Object.assign(new Error('COMMIT_DIGEST_MISMATCH'), { code: 'DIGEST_MISMATCH' });
            }
          }
        }
        const tmpAvatarFile = path.resolve(tmpCommitDir, `avatar.${extForCarrier}`);
        if (!isInsideRoot(tmpCommitDir, tmpAvatarFile)) {
          throw Object.assign(new Error('COMMIT_PATH_ESCAPE'), { code: 'PATH_TRAVERSAL' });
        }
        atomicWriteFile(tmpAvatarFile, primaryPayload);
        const avatarDigest = sha256Hex(fs.readFileSync(tmpAvatarFile));
        if (avatarDigest !== qa.assetDigest) {
          throw Object.assign(new Error('COMMIT_DIGEST_MISMATCH'), { code: 'DIGEST_MISMATCH' });
        }

        let hadExisting = false;
        if (fs.existsSync(absDestDir)) {
          const existingStat = fs.lstatSync(absDestDir);
          if (existingStat.isSymbolicLink()) {
            throw Object.assign(new Error('COMMIT_SYMLINK_FORBIDDEN'), { code: 'SYMLINK_FORBIDDEN' });
          }
          // Only swap if existing dir is non-empty; empty dir created by controller can be replaced directly.
          const existingEntries = fs.readdirSync(absDestDir);
          if (existingEntries.length > 0) {
            fs.renameSync(absDestDir, backupDir);
            hadExisting = true;
          } else {
            fs.rmSync(absDestDir, { recursive: true, force: true });
          }
        }
        try {
          fs.renameSync(tmpCommitDir, absDestDir);
        } catch (renameErr) {
          if (hadExisting && fs.existsSync(backupDir) && !fs.existsSync(absDestDir)) {
            try { fs.renameSync(backupDir, absDestDir); } catch {}
          }
          throw renameErr;
        }
        // NEW-03: Retain backupDir until catalog commit succeeds (caller invokes finalizeCommit)
        // or rollback/restoreBackup restores the previous bundle cleanly.
        if (hadExisting && fs.existsSync(backupDir)) {
          lastBackupDir = backupDir;
          lastCommittedDir = absDestDir;
          commitFinalized = false;
        }
        return {
          relativePath: `live2d-models/${targetModelId}/avatar.${extForCarrier}`,
          bytes: primaryPayload,
          backupDir: hadExisting ? backupDir : null,
        };
      } catch (err) {
        try { fs.rmSync(tmpCommitDir, { recursive: true, force: true }); } catch {}
        throw err;
      }
    };

    return {
      modelId,
      modelName: modelName || modelId,
      stagedDir,
      stagedFilePath,
      stagedBytes: primaryPayload,
      assetDigest: qa.assetDigest,
      verifiedBytes: qa.verifiedBytes,
      estimatedVramMb: qa.estimatedVramMb,
      qaSummary: qa.qaSummary,
      ...(langcoreInfo.isLangcore ? {
        format: langcoreInfo.format,
        activationState: 'staged_bridge_required',
        desktopBridgeRequired: true,
        provenance: langcoreInfo.provenance,
      } : {}),
      commitStagedAsset,
      restoreBackup,
      finalizeCommit,
      cleanup,
      rollback: cleanup,
    };
  }

  return {
    importExecutor,
    rollbackStagedImport,
    inboxRoot,
    stagingRoot,
    limits,
  };
}

/**
 * P1-07: Default runtime activation validator for `createLive2dPetController`.
 * Fail-closed against unsupported carriers or bridge-required packs (e.g. `langcore` WebGL2 4x4 FFD).
 */
export function createLive2dRuntimeValidator({ supportedCarriers = ['soulrig_v5', 'microrig_v4'], allowBridgeRequired = false } = {}) {
  const allowed = new Set(supportedCarriers);
  return async function validateActivator(target) {
    if (!target || typeof target !== 'object') {
      return { ok: false, code: 'INVALID_MODEL' };
    }
    if (!allowBridgeRequired && target.desktopBridgeRequired === true) {
      return { ok: false, code: 'DESKTOP_BRIDGE_REQUIRED' };
    }
    if (target.activationState === 'staged_bridge_required' && !allowBridgeRequired) {
      return { ok: false, code: 'DESKTOP_BRIDGE_REQUIRED' };
    }
    if (!allowed.has(String(target.carrier || ''))) {
      return { ok: false, code: 'UNSUPPORTED_RUNTIME_CARRIER' };
    }
    return { ok: true };
  };
}

export const LIVE2D_IMPORT_MOUNT_SNIPPET = `
// In src/web/server.mjs around L2298 (or src/core-entry.mjs):
import { createLive2dImportExecutor, createLive2dRuntimeValidator } from './live2d-import-executor.mjs';
const live2dImporter = createLive2dImportExecutor({ dataDir: (config && config.dataDir) || null });
const ownedLive2dPetController = !live2dPetController
  ? createLive2dPetController({
      configPath: (config && config.dataDir) ? path.join(config.dataDir, 'live2d-pet-config.json') : null,
      validateActivator: createLive2dRuntimeValidator(),
      ...live2dImporter,
    })
  : null;
`.trim();

/**
 * Follow-up ADR note for Phase C / V5:
 * `langcore-live2d-studio` packs use Schema v2 `rig.json` + `pack.json` + 39-47 RGBA PNG layers
 * targeting a custom WebGL2 4x4 cubic Bezier FFD + stencil clipBy + Physics3 runtime (AGPL-3.0-only).
 * AgentSoul Desktop (`native/agent-soul-desktop/src/live2d.rs` & `soulrig_stage.rs`) renders
 * `.soulrig` / `.microrig` / portrait slices and does NOT ship a WebGL2 FFD renderer or AGPL code.
 * Options for Phase C / V5 ADR:
 *   A) Isolated local WebGL2 viewer bridge (user-provided local pack only, zero bundling/redistribution);
 *   B) Clean-room native SoulRig adapter translating Schema v2 layer/deformer metadata into SoulRig IR.
 */
export const LANGCORE_DESKTOP_BRIDGE_NOTE = Object.freeze({
  upstreamCodeLicense: 'AGPL-3.0-only',
  upstreamAssetLicense: 'CC BY-NC-ND 4.0 (or creator-specific terms)',
  bundledInRepo: false,
  redistributionAllowed: false,
  format: 'langcore_webgl2_layers',
  desktopRendererStatus: 'bridge_required',
  affectedDesktopFiles: [
    'native/agent-soul-desktop/src/live2d.rs',
    'native/agent-soul-desktop/src/soulrig_stage.rs',
  ],
});
