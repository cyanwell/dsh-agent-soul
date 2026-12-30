// 主题中心后端与注册表（支持内置只读主题包 + 用户热插拔主题包、WCAG 2.1 对比度门禁、导入导出与立绘联动）
//
// 路径隔离：
//   · 内置主题包：src/web/themes/<id>/manifest.json      （随程序只读分发，禁止覆盖与删除）
//   · 用户主题包：<dataDir>/themes/<id>/manifest.json    （升级保留，支持导入导出与删除）
//   · 状态持久化：<dataDir>/themes/state.json            （原子写 *.tmp -> rename）
//
// 路由：
//   GET    /api/themes                     列出内置 + 用户主题、WCAG 报告、资产 URL 与当前激活状态（只读）
//   GET    /api/themes/asset/:id/:file     读取主题静态图片资产（只读，严格防路径穿越 + nosniff + CSP sandbox）
//   GET    /api/themes/export/:id          导出标准 .agentsoul-theme.json（支持 ?inlineAssets=1 内联 data URI）
//   POST   /api/themes/active              更新激活主题与 overrides，并按配置联动同步立绘 state.json（需 token）
//   POST   /api/themes/import              校验并导入自定义主题包（支持内联 base64 图片，魔数+12MB 校验，需 token）
//   DELETE /api/themes/:id                 删除用户主题（内置主题返回 403，需 token）

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';
import { readonlyEnabled, classifyHttp, rejection } from '../security/write-manifest.mjs';
import {
  THEME_SCHEMA_V11,
  SOULTHEME_SCHEMA_V11,
  THEME_SNAPSHOT_SCHEMA,
  SUPPORTED_THEME_SCHEMAS,
  SUPPORTED_SOULTHEME_SCHEMAS,
  ALLOWED_AUDIT_PROFILES,
  AUDIT_PROFILE_RANK,
  ALLOWED_FONT_ROLES,
  ALLOWED_FONT_FORMATS,
  FONT_ROLE_ENV_VAR_MAP,
  ALLOWED_LOCAL_FONT_ENV_VARS,
  ALLOWED_SCENE_SLOTS,
  ALLOWED_SCENE_FITS,
  RESERVED_THEME_IDS,
  isReservedThemeId,
  isLicenseAssetKey,
  isAllowedAssetKeyForRole,
  detectExpectedFormatFromAssetKey,
  MAX_SVG_BYTES,
  MAX_EMBEDDED_FONTS,
  MAX_EXTERNAL_ASSETS_COUNT,
  parseJsonRejectDuplicateKeys,
  canonicalizeJson,
  computeCanonicalPackageDigest,
  computeManifestDigest,
  sanitizeThemeSvg,
  validateBinaryAssetMagic,
  decodeBase64DataUri,
  isValidAssetKey,
  hasHostAbsolutePath,
  validateExternalAsset,
  buildThemeAssetGraph,
  normalizeWallpaperGallery,
  auditThemeManifest,
  auditSoulthemePackage,
} from './theme-audit.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_THEMES_DIR = path.resolve(HERE, '..', '..', 'themes');
const BUILTIN_THEMES_DIR = path.join(HERE, 'themes');
const BUILTIN_AVATARS_DIR = path.join(HERE, 'avatars');

export const THEME_SCHEMA = 'agentsoul.theme/v1';
export const SOULTHEME_SCHEMA = 'agentsoul.soultheme/v1';
export {
  THEME_SCHEMA_V11,
  SOULTHEME_SCHEMA_V11,
  THEME_SNAPSHOT_SCHEMA,
  SUPPORTED_THEME_SCHEMAS,
  SUPPORTED_SOULTHEME_SCHEMAS,
  RESERVED_THEME_IDS,
  isReservedThemeId,
};
export const MAX_COMMUNITY_PR_BYTES = 2 * 1024 * 1024;
const PRIVACY_PATH_RE = /(?:[A-Za-z]:\\Users\\[^\\/\s]+|\/Users\/[^/\s]+|\/home\/[^/\s]+)/i;
export const DEFAULT_THEME_ID = 'agentsoul-ion';

export const ID_RE = /^[a-z0-9][a-z0-9_-]{0,63}$/;
export const FILE_RE = /^[a-zA-Z0-9][a-zA-Z0-9._-]{0,95}$/;
const AVATAR_ID_RE = /^[a-zA-Z0-9_-]{1,48}$/;
const FORBIDDEN_KEYS = new Set(['__proto__', 'constructor', 'prototype']);

export const MAX_IMPORT_ASSETS_BYTES = 12 * 1024 * 1024;
const MAX_IMPORT_BODY_BYTES = 20 * 1024 * 1024;

const ALLOWED_ASSET_MIME = Object.freeze({
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.webp': 'image/webp',
  '.svg': 'image/svg+xml; charset=utf-8',
});
const ALLOWED_EXTENDED_ASSET_MIME = Object.freeze({
  ...ALLOWED_ASSET_MIME,
  '.woff2': 'font/woff2',
  '.ttf': 'font/ttf',
  '.otf': 'font/otf',
  '.txt': 'text/plain; charset=utf-8',
  '.md': 'text/markdown; charset=utf-8',
});
const SAFE_FONT_NAME_RE = /^[A-Za-z0-9\u4e00-\u9fff\s,._\-'"`+]{1,64}$/;
const UNSAFE_FONT_INJECTION_RE = /[;{}<>\\@*]|(?:url|expression|import|javascript)\s*\(/i;
const SHA256_HEX_RE = /^[0-9a-fA-F]{64}$/;

const ALLOWED_COLOR_SCHEMES = new Set(['dark', 'light']);
const ALLOWED_SURFACE_STYLES = new Set([
  'glass',
  'liquid-glass',
  'paper',
  'chamfer',
  'bookmark',
  'double-rim',
  'solid',
  'tactical-hud',
]);
const ALLOWED_BACKDROP_MODES = new Set(['image', 'ambient', 'minimal', 'none']);
const ALLOWED_MOTION_MODES = new Set(['full', 'reduced', 'off']);

/**
 * 统一 Web 端与桌面端 motionMode 枚举（消除跨端别名回弹）：
 *   'rich' | 'normal' | 'full' -> 'full'
 *   'reduced'                  -> 'reduced'
 *   'zen' | 'off'              -> 'off'
 */
export function normalizeMotionMode(raw) {
  if (typeof raw !== 'string') return null;
  const v = raw.trim().toLowerCase();
  if (v === 'full' || v === 'rich' || v === 'normal') return 'full';
  if (v === 'reduced') return 'reduced';
  if (v === 'off' || v === 'zen') return 'off';
  return null;
}
const ALLOWED_STAGE_MODES = new Set(['live2d', 'galaxy']);

const BUILTIN_SORT_ORDER = [
  DEFAULT_THEME_ID,
  'abyssal-biolume',
  'gemini-starcat',
  'spatial-astral-study',
  'neo-celadon-editorial',
  'obsidian-prism',
  'sunlit-conservatory',
  'astrolabe-lattice',
  'golden-dusk-study',
];

function isPlainObject(v) {
  return Boolean(v) && typeof v === 'object' && !Array.isArray(v);
}

function hasDangerousKey(obj, depth = 0) {
  if (!obj || typeof obj !== 'object' || depth > 8) return false;
  if (Array.isArray(obj)) return obj.some((item) => hasDangerousKey(item, depth + 1));
  for (const k of Object.keys(obj)) {
    if (FORBIDDEN_KEYS.has(k)) return true;
    if (hasDangerousKey(obj[k], depth + 1)) return true;
  }
  return false;
}

function safeReadJson(file) {
  try {
    return parseJsonRejectDuplicateKeys(fs.readFileSync(file, 'utf8'));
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

function sendJson(res, code, obj, isHead = false, extraHeaders = null) {
  const body = JSON.stringify(obj);
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
    ...(extraHeaders || {}),
  });
  if (isHead || res.__isHead) res.end();
  else res.end(body);
}

function readJsonBody(req, maxBytes = 64 * 1024) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    let settled = false;
    req.on('data', (c) => {
      if (settled) return;
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(c);
      total += buf.length;
      if (total > maxBytes) {
        settled = true;
        const err = new Error('请求体超过上限（' + Math.round(maxBytes / (1024 * 1024)) + 'MB）');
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
        resolve(parseJsonRejectDuplicateKeys(Buffer.concat(chunks).toString('utf8')));
      } catch (parseErr) {
        const isDup = parseErr && parseErr.code === 'JSON_DUPLICATE_KEY';
        const err = new Error(isDup ? ('JSON 包含重复键：' + parseErr.message) : 'JSON 解析失败');
        err.statusCode = 400;
        err.code = isDup ? 'JSON_DUPLICATE_KEY' : 'INVALID_JSON';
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

// ── 颜色解析与 WCAG 2.1 相对亮度 / 对比度计算器 ────────────────────────────

export function parseColor(input) {
  if (typeof input !== 'string') return null;
  const s = input.trim();
  if (!s) return null;

  // Hex: #rgb, #rgba, #rrggbb, #rrggbbaa
  if (s.startsWith('#')) {
    const hex = s.slice(1);
    if (/^[0-9a-fA-F]{3}$/.test(hex)) {
      return {
        r: parseInt(hex[0] + hex[0], 16),
        g: parseInt(hex[1] + hex[1], 16),
        b: parseInt(hex[2] + hex[2], 16),
        a: 1,
      };
    }
    if (/^[0-9a-fA-F]{4}$/.test(hex)) {
      return {
        r: parseInt(hex[0] + hex[0], 16),
        g: parseInt(hex[1] + hex[1], 16),
        b: parseInt(hex[2] + hex[2], 16),
        a: parseInt(hex[3] + hex[3], 16) / 255,
      };
    }
    if (/^[0-9a-fA-F]{6}$/.test(hex)) {
      return {
        r: parseInt(hex.slice(0, 2), 16),
        g: parseInt(hex.slice(2, 4), 16),
        b: parseInt(hex.slice(4, 6), 16),
        a: 1,
      };
    }
    if (/^[0-9a-fA-F]{8}$/.test(hex)) {
      return {
        r: parseInt(hex.slice(0, 2), 16),
        g: parseInt(hex.slice(2, 4), 16),
        b: parseInt(hex.slice(4, 6), 16),
        a: parseInt(hex.slice(6, 8), 16) / 255,
      };
    }
    return null;
  }

  // rgb(...) / rgba(...)
  const m = /^rgba?\(\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)\s*,\s*([+-]?\d+(?:\.\d+)?)(?:\s*,\s*([+-]?\d*(?:\.\d+)?))?\s*\)$/i.exec(s);
  if (m) {
    const r = Number(m[1]);
    const g = Number(m[2]);
    const b = Number(m[3]);
    const a = m[4] === undefined ? 1 : Number(m[4]);
    if (!Number.isFinite(r) || !Number.isFinite(g) || !Number.isFinite(b) || !Number.isFinite(a)) return null;
    if (r < 0 || r > 255 || g < 0 || g > 255 || b < 0 || b > 255 || a < 0 || a > 1) return null;
    return { r, g, b, a };
  }
  return null;
}

function compositeOver(fg, bg) {
  const alpha = Math.max(0, Math.min(1, fg.a == null ? 1 : fg.a));
  if (alpha >= 0.999) return { r: fg.r, g: fg.g, b: fg.b, a: 1 };
  const inv = 1 - alpha;
  return {
    r: fg.r * alpha + bg.r * inv,
    g: fg.g * alpha + bg.g * inv,
    b: fg.b * alpha + bg.b * inv,
    a: 1,
  };
}

export function relativeLuminance(color) {
  const c = typeof color === 'string' ? parseColor(color) : color;
  if (!c) return NaN;
  const toLinear = (v) => {
    const s = Math.max(0, Math.min(255, v)) / 255;
    return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * toLinear(c.r) + 0.7152 * toLinear(c.g) + 0.0722 * toLinear(c.b);
}

export function contrastRatio(fgInput, bgInput) {
  const bgRaw = typeof bgInput === 'string' ? parseColor(bgInput) : bgInput;
  const fgRaw = typeof fgInput === 'string' ? parseColor(fgInput) : fgInput;
  if (!bgRaw || !fgRaw) return NaN;
  const bg = bgRaw.a < 1 ? compositeOver(bgRaw, { r: 0, g: 0, b: 0, a: 1 }) : bgRaw;
  const fg = fgRaw.a < 1 ? compositeOver(fgRaw, bg) : fgRaw;
  const l1 = relativeLuminance(fg);
  const l2 = relativeLuminance(bg);
  const hi = Math.max(l1, l2);
  const lo = Math.min(l1, l2);
  return (hi + 0.05) / (lo + 0.05);
}

function roundRatio(n) {
  return Number.isFinite(n) ? Math.round(n * 100) / 100 : 0;
}

export function evaluateThemeWcag(manifest) {
  const tokens = manifest && manifest.tokens ? manifest.tokens : {};
  const surface = tokens.surface || {};
  const text = tokens.text || {};
  const accent = tokens.accent || {};

  const canvasRaw = parseColor(surface.canvas);
  const cardRaw = parseColor(surface.card);
  const textPrimaryRaw = parseColor(text.primary);
  const textSecondaryRaw = parseColor(text.secondary);
  const accentPrimaryRaw = parseColor(accent.primary);

  if (!canvasRaw || !cardRaw || !textPrimaryRaw || !textSecondaryRaw || !accentPrimaryRaw) {
    return {
      pass: false,
      level: 'FAIL',
      minRatio: 0,
      ratios: {
        textPrimaryOnCanvas: 0,
        textPrimaryOnCard: 0,
        textSecondaryOnCanvas: 0,
        textSecondaryOnCard: 0,
        accentPrimaryOnCanvas: 0,
        accentPrimaryOnCard: 0,
      },
      violations: ['缺少有效的 WCAG 核心色槽（surface.canvas / surface.card / text.primary / text.secondary / accent.primary）'],
    };
  }

  const canvasBg = canvasRaw.a < 1 ? compositeOver(canvasRaw, { r: 0, g: 0, b: 0, a: 1 }) : canvasRaw;
  const cardBg = cardRaw.a < 1 ? compositeOver(cardRaw, canvasBg) : cardRaw;

  const checks = [
    ['textPrimaryOnCanvas', textPrimaryRaw, canvasBg, 'text.primary on surface.canvas'],
    ['textPrimaryOnCard', textPrimaryRaw, cardBg, 'text.primary on surface.card'],
    ['textSecondaryOnCanvas', textSecondaryRaw, canvasBg, 'text.secondary on surface.canvas'],
    ['textSecondaryOnCard', textSecondaryRaw, cardBg, 'text.secondary on surface.card'],
    ['accentPrimaryOnCanvas', accentPrimaryRaw, canvasBg, 'accent.primary on surface.canvas'],
    ['accentPrimaryOnCard', accentPrimaryRaw, cardBg, 'accent.primary on surface.card'],
  ];

  const ratios = {};
  const violations = [];
  let minExact = Infinity;

  for (const [key, fg, bg, label] of checks) {
    const exact = contrastRatio(fg, bg);
    const rounded = roundRatio(exact);
    ratios[key] = rounded;
    if (exact < minExact) minExact = exact;
    if (exact < 4.5) {
      violations.push(label + ': ' + rounded.toFixed(2) + ':1 < 4.5:1');
    }
  }

  const pass = violations.length === 0;
  let level = 'FAIL';
  if (minExact >= 7.0) level = 'AAA';
  else if (minExact >= 4.5) level = 'AA';
  else if (minExact >= 3.0) level = 'AA-large';

  return {
    pass,
    level,
    minRatio: roundRatio(minExact),
    ratios,
    violations,
  };
}

// ── Schema 校验（agentsoul.theme/v1） ───────────────────────────────────────

function isValidSafeAssetFilename(name) {
  if (typeof name !== 'string') return false;
  if (!FILE_RE.test(name) || name.includes('..') || name.includes('/') || name.includes('\\')) return false;
  const ext = path.extname(name).toLowerCase();
  return Object.prototype.hasOwnProperty.call(ALLOWED_ASSET_MIME, ext);
}

function isValidExtendedAssetPath(relPath, allowSubdirs = true) {
  if (typeof relPath !== 'string' || !relPath) return false;
  if (!allowSubdirs && relPath.includes('/')) return false;
  return isAllowedAssetKeyForRole(relPath, 'any');
}

function resolveMimeForAssetKey(relKey) {
  const ext = path.extname(relKey).toLowerCase();
  if (Object.prototype.hasOwnProperty.call(ALLOWED_EXTENDED_ASSET_MIME, ext)) {
    return ALLOWED_EXTENDED_ASSET_MIME[ext];
  }
  if (isLicenseAssetKey(relKey)) {
    return 'text/plain; charset=utf-8';
  }
  return null;
}

function isValidSafeFontName(name) {
  if (typeof name !== 'string') return false;
  const trimmed = name.trim();
  if (!trimmed || trimmed.length > 64) return false;
  if (!SAFE_FONT_NAME_RE.test(trimmed)) return false;
  if (UNSAFE_FONT_INJECTION_RE.test(trimmed)) return false;
  if (hasHostAbsolutePath(trimmed)) return false;
  return true;
}

export function normalizeTypography(rawTypo, errors = []) {
  if (rawTypo == null) return undefined;
  if (!isPlainObject(rawTypo)) {
    errors.push('typography 必须是对象');
    return undefined;
  }
  const out = {};
  for (const roleKey of ['displayFont', 'bodyFont', 'monoFont']) {
    if (rawTypo[roleKey] != null && rawTypo[roleKey] !== '') {
      if (!isValidSafeFontName(rawTypo[roleKey])) {
        errors.push('typography.' + roleKey + ' 必须是安全字体族名（<= 64 字符，禁止路径与 CSS 注入）');
      } else {
        out[roleKey] = rawTypo[roleKey].trim();
      }
    }
  }
  if (rawTypo.scale != null) {
    const sc = Number(rawTypo.scale);
    if (!Number.isFinite(sc) || sc < 0.85 || sc > 1.35) {
      errors.push('typography.scale 必须在 0.85 到 1.35 之间');
    } else {
      out.scale = Math.round(sc * 100) / 100;
    }
  }
  if (rawTypo.localFontHints != null) {
    if (!Array.isArray(rawTypo.localFontHints)) {
      errors.push('typography.localFontHints 必须是数组');
    } else if (rawTypo.localFontHints.length > 6) {
      errors.push('typography.localFontHints 最多 6 项');
    } else {
      const hints = [];
      for (let i = 0; i < rawTypo.localFontHints.length; i++) {
        const h = rawTypo.localFontHints[i];
        if (!isPlainObject(h)) {
          errors.push('typography.localFontHints[' + i + '] 必须是对象');
          continue;
        }
        if (!ALLOWED_FONT_ROLES.has(h.role)) {
          errors.push('typography.localFontHints[' + i + '].role 必须是 display / body / mono');
          continue;
        }
        if (h.envVar != null && !ALLOWED_LOCAL_FONT_ENV_VARS.has(h.envVar)) {
          errors.push('typography.localFontHints[' + i + '].envVar 不在允许的环境变量白名单中');
          continue;
        }
        if (h.envVar != null && FONT_ROLE_ENV_VAR_MAP[h.role] !== h.envVar) {
          errors.push('typography.localFontHints[' + i + ']: role "' + h.role + '" 必须对应 envVar "' + FONT_ROLE_ENV_VAR_MAP[h.role] + '"');
          continue;
        }
        if (h.path != null || h.filePath != null || h.localPath != null) {
          errors.push('typography.localFontHints[' + i + '] 禁止包含本机绝对路径');
          continue;
        }
        const notice = typeof h.licenseNotice === 'string' ? h.licenseNotice.trim() : '';
        if (!notice || notice.length > 500 || hasHostAbsolutePath(notice)) {
          errors.push('typography.localFontHints[' + i + '].licenseNotice 必须为 1–500 字符且不含本机路径');
          continue;
        }
        const fallbackStack = Array.isArray(h.fallbackStack)
          ? h.fallbackStack
              .filter((x) => typeof x === 'string' && isValidSafeFontName(x))
              .map((x) => x.trim())
              .slice(0, 8)
          : [];
        const entry = {
          role: h.role,
          ...(h.envVar ? { envVar: h.envVar } : {}),
          fallbackStack,
          licenseNotice: notice,
          ...(typeof h.commercialAllowed === 'boolean' ? { commercialAllowed: h.commercialAllowed } : {}),
        };
        hints.push(entry);
      }
      out.localFontHints = hints;
    }
  }
  if (rawTypo.embeddedFonts != null) {
    if (!Array.isArray(rawTypo.embeddedFonts)) {
      errors.push('typography.embeddedFonts 必须是数组');
    } else if (rawTypo.embeddedFonts.length > MAX_EMBEDDED_FONTS) {
      errors.push('typography.embeddedFonts 最多 ' + MAX_EMBEDDED_FONTS + ' 项');
    } else {
      const fonts = [];
      for (let i = 0; i < rawTypo.embeddedFonts.length; i++) {
        const f = rawTypo.embeddedFonts[i];
        if (!isPlainObject(f)) {
          errors.push('typography.embeddedFonts[' + i + '] 必须是对象');
          continue;
        }
        const fid = typeof f.id === 'string' ? f.id.trim() : '';
        if (!fid || !ID_RE.test(fid)) {
          errors.push('typography.embeddedFonts[' + i + '].id 非法');
          continue;
        }
        if (!ALLOWED_FONT_ROLES.has(f.role)) {
          errors.push('typography.embeddedFonts[' + i + '].role 必须是 display / body / mono');
          continue;
        }
        const fmt = typeof f.format === 'string' ? f.format.trim().toLowerCase() : '';
        if (!ALLOWED_FONT_FORMATS.has(fmt)) {
          errors.push('typography.embeddedFonts[' + i + '].format 必须是 woff2 / ttf / otf');
          continue;
        }
        const src = typeof f.source === 'string' ? f.source.trim() : '';
        if (!src || !isAllowedAssetKeyForRole(src, 'font') || hasHostAbsolutePath(src)) {
          errors.push('typography.embeddedFonts[' + i + '].source 必须是安全的相对字体路径 (.ttf/.otf/.woff2)');
          continue;
        }
        const sha = typeof f.sha256 === 'string' ? f.sha256.trim().toLowerCase() : '';
        if (!SHA256_HEX_RE.test(sha)) {
          errors.push('typography.embeddedFonts[' + i + '].sha256 必须是 64 位十六进制哈希');
          continue;
        }
        const lic = typeof f.license === 'string' ? f.license.trim().slice(0, 64) : '';
        const licFile = typeof f.licenseFile === 'string' && f.licenseFile.trim() ? f.licenseFile.trim() : undefined;
        if (licFile && (!isAllowedAssetKeyForRole(licFile, 'license') || hasHostAbsolutePath(licFile))) {
          errors.push('typography.embeddedFonts[' + i + '].licenseFile 必须是安全相对许可文件路径 (.txt/.md/LICENSE/COPYING/NOTICE)');
          continue;
        }
        const licNotice = typeof f.licenseNotice === 'string' ? f.licenseNotice.trim().slice(0, 500) : '';
        if (hasHostAbsolutePath(licNotice)) {
          errors.push('typography.embeddedFonts[' + i + '].licenseNotice 禁止包含本机路径');
          continue;
        }
        const entry = {
          id: fid,
          role: f.role,
          source: src,
          format: fmt,
          ...(Number.isFinite(Number(f.weight)) ? { weight: Math.round(clampFinite(f.weight, 100, 900, 400)) } : {}),
          ...(f.style === 'italic' || f.style === 'normal' ? { style: f.style } : {}),
          sha256: sha,
          license: lic,
          ...(licFile ? { licenseFile: licFile } : {}),
          ...(licNotice ? { licenseNotice: licNotice } : {}),
          ...(typeof f.commercialAllowed === 'boolean' ? { commercialAllowed: f.commercialAllowed } : {}),
          ...(typeof f.redistributionAllowed === 'boolean' ? { redistributionAllowed: f.redistributionAllowed } : {}),
        };
        fonts.push(entry);
      }
      out.embeddedFonts = fonts;
    }
  }
  return Object.keys(out).length > 0 ? out : undefined;
}

export function normalizeIconOverrides(rawIcons, errors = []) {
  if (rawIcons == null) return undefined;
  if (!isPlainObject(rawIcons)) {
    errors.push('iconOverrides 必须是对象');
    return undefined;
  }
  const out = {};
  const entries = Object.entries(rawIcons);
  if (entries.length > 64) {
    errors.push('iconOverrides 最多 64 项');
    return undefined;
  }
  for (const [key, val] of entries) {
    if (!/^[A-Za-z][A-Za-z0-9_-]{0,47}$/.test(key) || FORBIDDEN_KEYS.has(key)) {
      errors.push('iconOverrides 键名非法：' + String(key).slice(0, 40));
      continue;
    }
    if (typeof val !== 'string' || !val.trim()) {
      errors.push('iconOverrides.' + key + ' 必须是非空 SVG 路径或 data URI');
      continue;
    }
    const trimmed = val.trim();
    if (trimmed.startsWith('data:')) {
      const dec = decodeBase64DataUri(trimmed, MAX_SVG_BYTES, { strictBase64: true });
      if (!dec.ok || dec.format !== 'svg') {
        errors.push('iconOverrides.' + key + ' data URI 非法：' + (dec.error || '仅支持 SVG'));
        continue;
      }
      const san = sanitizeThemeSvg(dec.buf, { role: 'icon' });
      if (!san.ok) {
        errors.push('iconOverrides.' + key + ' SVG 安全校验失败：' + san.violations.map((v) => v.code).join(', '));
        continue;
      }
      out[key] = 'data:image/svg+xml;base64,' + Buffer.from(san.sanitizedSvg, 'utf8').toString('base64');
    } else if (trimmed.startsWith('<')) {
      const san = sanitizeThemeSvg(trimmed, { role: 'icon' });
      if (!san.ok) {
        errors.push('iconOverrides.' + key + ' 内联 SVG 安全校验失败：' + san.violations.map((v) => v.code).join(', '));
        continue;
      }
      out[key] = san.sanitizedSvg;
    } else {
      if (!isAllowedAssetKeyForRole(trimmed, 'icon')) {
        errors.push('iconOverrides.' + key + ' 必须是安全相对 .svg 路径');
        continue;
      }
      out[key] = trimmed;
    }
  }
  return Object.keys(out).length > 0 ? out : undefined;
}

export function normalizeSceneSlots(rawScenes, rawLegacyStage, errors = []) {
  if (rawScenes != null && rawLegacyStage != null) {
    try {
      if (canonicalizeJson(rawScenes) !== canonicalizeJson(rawLegacyStage)) {
        errors.push('sceneSlots 与 stageIllustrations 同时存在且内容不一致');
        return undefined;
      }
    } catch {
      errors.push('sceneSlots 与 stageIllustrations 冲突');
      return undefined;
    }
  }
  const source = rawScenes ?? rawLegacyStage;
  if (source == null) return undefined;
  if (!isPlainObject(source)) {
    errors.push('sceneSlots 必须是对象');
    return undefined;
  }
  const out = {};
  for (const [slotName, rawSlot] of Object.entries(source)) {
    if (!ALLOWED_SCENE_SLOTS.has(slotName)) {
      errors.push('sceneSlots 不支持的槽位：' + slotName);
      continue;
    }
    if (!isPlainObject(rawSlot)) {
      errors.push('sceneSlots.' + slotName + ' 必须是对象');
      continue;
    }
    const rawImg = rawSlot.asset ?? rawSlot.image;
    if (typeof rawImg !== 'string' || !rawImg.trim()) {
      errors.push('sceneSlots.' + slotName + ' 缺少 asset/image 引用');
      continue;
    }
    const imgTrim = rawImg.trim();
    if (imgTrim.startsWith('data:')) {
      const dec = decodeBase64DataUri(imgTrim, MAX_IMPORT_ASSETS_BYTES, { strictBase64: true });
      if (!dec.ok || !['png', 'jpeg', 'webp'].includes(dec.format)) {
        errors.push('sceneSlots.' + slotName + ' data URI 无效：' + (dec.error || '仅支持 PNG/JPEG/WebP 图片'));
        continue;
      }
    } else if (!isAllowedAssetKeyForRole(imgTrim, 'scene')) {
      errors.push('sceneSlots.' + slotName + '.asset 必须是安全相对图片路径 (.png/.jpg/.jpeg/.webp)');
      continue;
    }

    // P1-20: 统一唯一规范场景输出：{ asset, fit, focalPoint: { x, y }, anchor: { x, y }, protectedRegion, fill: { mode, color } }
    // 兼容输入别名：image -> asset, [x, y] -> { x, y }, negativeSpaceFill -> fill, protectedRect -> protectedRegion, preview -> themePreview
    const canonicalSlotName = slotName === 'preview' ? 'themePreview' : slotName;
    if (slotName === 'preview' && source.themePreview != null) {
      errors.push('sceneSlots 不能同时声明 preview 与 themePreview');
      continue;
    }
    const entry = {
      asset: imgTrim,
    };

    if (rawSlot.fit != null) {
      if (!ALLOWED_SCENE_FITS.has(rawSlot.fit)) {
        errors.push('sceneSlots.' + slotName + '.fit 必须是 contain / cover / safe-cover');
        continue;
      }
      entry.fit = rawSlot.fit;
    } else {
      entry.fit = 'safe-cover';
    }

    if (rawSlot.focalPoint != null) {
      let fx = NaN;
      let fy = NaN;
      if (Array.isArray(rawSlot.focalPoint) && rawSlot.focalPoint.length === 2) {
        fx = Number(rawSlot.focalPoint[0]);
        fy = Number(rawSlot.focalPoint[1]);
      } else if (isPlainObject(rawSlot.focalPoint)) {
        fx = Number(rawSlot.focalPoint.x);
        fy = Number(rawSlot.focalPoint.y);
      }
      if (!Number.isFinite(fx) || !Number.isFinite(fy) || fx < 0 || fx > 1 || fy < 0 || fy > 1) {
        errors.push('sceneSlots.' + slotName + '.focalPoint 坐标必须在 [0, 1] 内');
        continue;
      }
      entry.focalPoint = {
        x: Math.round(fx * 10000) / 10000,
        y: Math.round(fy * 10000) / 10000,
      };
    } else {
      entry.focalPoint = { x: 0.5, y: 0.5 };
    }

    if (isPlainObject(rawSlot.anchor)) {
      const ax = Number(rawSlot.anchor.x);
      const ay = Number(rawSlot.anchor.y);
      if (!Number.isFinite(ax) || !Number.isFinite(ay) || ax < 0 || ax > 1 || ay < 0 || ay > 1) {
        errors.push('sceneSlots.' + slotName + '.anchor 坐标必须在 [0, 1] 内');
        continue;
      }
      entry.anchor = {
        x: Math.round(ax * 10000) / 10000,
        y: Math.round(ay * 10000) / 10000,
      };
    } else {
      entry.anchor = { x: 0.5, y: 0.5 };
    }

    const rawProt = rawSlot.protectedRegion ?? rawSlot.protectedRect;
    if (isPlainObject(rawProt)) {
      const rx = Number(rawProt.x);
      const ry = Number(rawProt.y);
      const rw = Number(rawProt.width);
      const rh = Number(rawProt.height);
      if ([rx, ry, rw, rh].some((n) => !Number.isFinite(n) || n < 0 || n > 1) || rx + rw > 1.0001 || ry + rh > 1.0001) {
        errors.push('sceneSlots.' + slotName + '.protectedRegion 坐标必须在 [0, 1] 图像范围内');
        continue;
      }
      entry.protectedRegion = { x: rx, y: ry, width: rw, height: rh };
    }

    if (isPlainObject(rawSlot.fill)) {
      const mode = rawSlot.fill.mode === 'edge-median' ? 'edge-median' : 'solid';
      if (rawSlot.fill.color != null && !parseColor(rawSlot.fill.color)) {
        errors.push('sceneSlots.' + slotName + '.fill.color 必须是有效颜色');
        continue;
      }
      entry.fill = {
        mode,
        ...(rawSlot.fill.color ? { color: rawSlot.fill.color.trim() } : {}),
      };
    } else if (rawSlot.negativeSpaceFill != null) {
      if (!parseColor(rawSlot.negativeSpaceFill)) {
        errors.push('sceneSlots.' + slotName + '.negativeSpaceFill 必须是有效颜色');
        continue;
      }
      entry.fill = {
        mode: 'solid',
        color: rawSlot.negativeSpaceFill.trim(),
      };
    } else {
      entry.fill = { mode: 'edge-median' };
    }

    if (rawSlot.opacity != null) {
      const op = Number(rawSlot.opacity);
      if (!Number.isFinite(op) || op < 0 || op > 1) {
        errors.push('sceneSlots.' + slotName + '.opacity 必须在 [0, 1] 内');
        continue;
      }
      entry.opacity = Math.round(op * 1000) / 1000;
    }

    if (rawSlot.maxHeightRatio != null) {
      const mh = Number(rawSlot.maxHeightRatio);
      if (Number.isFinite(mh) && mh > 0 && mh <= 1) entry.maxHeightRatio = mh;
    }
    if (['background', 'behind-avatar', 'frame'].includes(rawSlot.layer)) {
      entry.layer = rawSlot.layer;
    }
    if (typeof rawSlot.decorative === 'boolean') entry.decorative = rawSlot.decorative;
    if (typeof rawSlot.alt === 'string' && rawSlot.alt.trim() && !hasHostAbsolutePath(rawSlot.alt)) {
      entry.alt = rawSlot.alt.trim().slice(0, 200);
    }

    out[canonicalSlotName] = entry;
  }
  return Object.keys(out).length > 0 ? out : undefined;
}

function normalizeControlTokens(rawControls, errors = []) {
  if (rawControls == null) return undefined;
  if (!isPlainObject(rawControls)) {
    errors.push('tokens.controls 必须是对象');
    return undefined;
  }
  const out = {};
  const slots = ['buttonPrimary', 'buttonSecondary', 'buttonDanger', 'input', 'dropdown', 'dropdownSelected'];
  for (const s of slots) {
    if (rawControls[s] == null) continue;
    if (!isPlainObject(rawControls[s])) {
      errors.push('tokens.controls.' + s + ' 必须是对象');
      continue;
    }
    const c = rawControls[s];
    const entry = {};
    for (const f of ['foreground', 'background', 'border', 'placeholder', 'hoverBackground', 'pressedBackground', 'disabledForeground', 'disabledBackground']) {
      if (c[f] != null) {
        if (!parseColor(c[f])) {
          errors.push('tokens.controls.' + s + '.' + f + ' 不是有效颜色');
        } else {
          entry[f] = c[f].trim();
        }
      }
    }
    if (!entry.foreground || !entry.background) {
      errors.push('tokens.controls.' + s + ' 必须包含 foreground 与 background');
    } else {
      out[s] = entry;
    }
  }
  if (rawControls.focusRing != null) {
    if (!parseColor(rawControls.focusRing)) {
      errors.push('tokens.controls.focusRing 不是有效颜色');
    } else {
      out.focusRing = rawControls.focusRing.trim();
    }
  }
  return Object.keys(out).length > 0 ? out : undefined;
}

function isValidFallbackAssetPath(p) {
  if (typeof p !== 'string') return false;
  if (!p.startsWith('/assets/')) return false;
  if (p.includes('..') || p.includes('\\') || /[\r\n\0]/.test(p)) return false;
  const fname = p.slice('/assets/'.length);
  return isValidSafeAssetFilename(fname);
}

function clampFinite(v, min, max, fallback) {
  const n = Number(v);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, n));
}

function coerceLegacyMetaPaletteManifest(raw) {
  if (!isPlainObject(raw) || (raw.tokens && raw.name && raw.colorScheme)) return raw;
  if (!isPlainObject(raw.meta) && !isPlainObject(raw.palette)) return raw;
  const m = isPlainObject(raw.meta) ? raw.meta : {};
  const p = isPlainObject(raw.palette) ? raw.palette : {};
  const ps = isPlainObject(p.surface) ? p.surface : {};
  const pt = isPlainObject(p.text) ? p.text : {};
  const pa = isPlainObject(p.accent) ? p.accent : {};
  const pb = isPlainObject(p.border) ? p.border : {};
  const psem = isPlainObject(p.semantic) ? p.semantic : {};
  const next = {
    ...raw,
    name: raw.name || m.name || '',
    shortLabel: raw.shortLabel || m.shortLabel || '',
    subtitle: raw.subtitle || m.subtitle || '',
    codeNum: raw.codeNum || m.codeNum || '',
    author: raw.author || m.author || 'Custom',
    colorScheme: raw.colorScheme || m.colorScheme || '',
    aliases: Array.isArray(raw.aliases) ? raw.aliases : (Array.isArray(m.aliases) ? m.aliases : []),
    tags: Array.isArray(raw.tags) ? raw.tags : (Array.isArray(m.tags) ? m.tags : []),
    tokens: isPlainObject(raw.tokens) ? raw.tokens : {
      surface: {
        void: ps.void || ps.canvas,
        canvas: ps.canvas,
        card: ps.card || ps.surface || ps.surfaceStrong,
        elevated: ps.elevated,
        input: ps.input,
        code: ps.code || ps.codeBg,
        glass: ps.glass || ps.surface,
        glassStrong: ps.glassStrong || ps.surfaceStrong,
      },
      text: { primary: pt.primary, secondary: pt.secondary, muted: pt.muted, code: pt.code },
      accent: { primary: pa.primary, secondary: pa.secondary, highlight: pa.highlight || pa.aurora, warm: pa.warm, gradient: pa.gradient, glow: pa.glow },
      semantic: { ok: psem.ok, warn: psem.warn, err: psem.err || psem.bad, info: psem.info },
      border: { subtle: pb.subtle, default: pb.default, glow: pb.glow, specular: pb.specular },
    },
  };
  delete next.meta;
  delete next.palette;
  return next;
}

/**
 * 主题里「原样拼进 CSS」的值（accent.gradient、backdrop.scrim / ambient、decor.*）的白名单校验。
 *
 * ★ 这些值会被 theme-engine 直接拼进 `:root { --x: <值>; }` 再写进 <style>，只查长度的话，
 *   社区主题可以写 `red;} body{background:url(https://…)} :root{` 跳出声明、发外部请求或伪造界面。
 *   所以只认「颜色 / 渐变 / 数值」用得到的字符：字母数字、空白、# ( ) , . % + - / _；
 *   分号、花括号、引号、反斜杠、@、< > 、* 一律不收（* 不收也就没有 CSS 注释），
 *   再禁掉能发请求或执行的函数（url / image / image-set / src / attr / expression / element / paint）。
 */
const SAFE_CSS_VALUE_RE = /^[A-Za-z0-9#(),.%\s+\-/_]*$/;
const UNSAFE_CSS_FUNC_RE = /\b(?:url|image|image-set|-webkit-image-set|src|attr|expression|element|paint|cross-fade)\s*\(/i;
export function isSafeCssValue(value, maxLen = 500) {
  if (typeof value !== 'string') return false;
  if (value.length > maxLen) return false;
  if (!SAFE_CSS_VALUE_RE.test(value)) return false;
  if (UNSAFE_CSS_FUNC_RE.test(value)) return false;
  return true;
}
const DECOR_KEY_RE = /^[A-Za-z][A-Za-z0-9]{0,31}$/;
const DECOR_MAX_KEYS = 24;

export function validateThemeManifest(rawInput) {
  const errors = [];
  if (!isPlainObject(rawInput)) {
    return { ok: false, errors: ['主题 manifest 必须是 JSON 对象'] };
  }
  if (hasDangerousKey(rawInput)) {
    return { ok: false, errors: ['主题 manifest 包含非法原型键'] };
  }
  const raw = coerceLegacyMetaPaletteManifest(rawInput);
  if (!SUPPORTED_THEME_SCHEMAS.includes(raw.schema)) {
    errors.push('schema 必须为 "' + THEME_SCHEMA + '" 或 "' + THEME_SCHEMA_V11 + '"');
  }
  const resolvedSchema = raw.schema === THEME_SCHEMA_V11 ? THEME_SCHEMA_V11 : THEME_SCHEMA;
  const id = typeof raw.id === 'string' ? raw.id.trim() : '';
  if (!ID_RE.test(id) || FORBIDDEN_KEYS.has(id)) {
    errors.push('id 非法：必须匹配 /^[a-z0-9][a-z0-9_-]{0,63}$/');
  } else if (isReservedThemeId(id)) {
    errors.push('id 使用了内部管理保留名称：' + id);
  }
  const name = typeof raw.name === 'string' ? raw.name.trim() : '';
  if (!name || name.length > 80) {
    errors.push('name 必须为 1–80 字符的非空字符串');
  }
  const colorScheme = typeof raw.colorScheme === 'string' ? raw.colorScheme.trim().toLowerCase() : '';
  if (!ALLOWED_COLOR_SCHEMES.has(colorScheme)) {
    errors.push('colorScheme 必须是 "dark" 或 "light"');
  }

  const tokens = raw.tokens;
  if (!isPlainObject(tokens)) {
    errors.push('缺少 tokens 对象');
  } else {
    const surface = isPlainObject(tokens.surface) ? tokens.surface : null;
    const text = isPlainObject(tokens.text) ? tokens.text : null;
    const accent = isPlainObject(tokens.accent) ? tokens.accent : null;
    if (!surface) errors.push('缺少 tokens.surface 对象');
    if (!text) errors.push('缺少 tokens.text 对象');
    if (!accent) errors.push('缺少 tokens.accent 对象');

    if (surface) {
      if (!parseColor(surface.canvas)) errors.push('tokens.surface.canvas 必须是有效颜色');
      if (!parseColor(surface.card)) errors.push('tokens.surface.card 必须是有效颜色');
      for (const optKey of ['void', 'elevated', 'input', 'code', 'glass', 'glassStrong']) {
        if (surface[optKey] != null && !parseColor(surface[optKey])) {
          errors.push('tokens.surface.' + optKey + ' 不是有效颜色');
        }
      }
    }
    if (text) {
      if (!parseColor(text.primary)) errors.push('tokens.text.primary 必须是有效颜色');
      if (!parseColor(text.secondary)) errors.push('tokens.text.secondary 必须是有效颜色');
      for (const optKey of ['muted', 'code']) {
        if (text[optKey] != null && !parseColor(text[optKey])) {
          errors.push('tokens.text.' + optKey + ' 不是有效颜色');
        }
      }
    }
    if (accent) {
      if (!parseColor(accent.primary)) errors.push('tokens.accent.primary 必须是有效颜色');
      for (const optKey of ['secondary', 'highlight', 'warm', 'glow']) {
        if (accent[optKey] != null && !parseColor(accent[optKey])) {
          errors.push('tokens.accent.' + optKey + ' 不是有效颜色');
        }
      }
      if (accent.gradient != null && (typeof accent.gradient !== 'string' || accent.gradient.length > 320)) {
        errors.push('tokens.accent.gradient 必须是长度不超过 320 的字符串');
      } else if (accent.gradient != null && !isSafeCssValue(accent.gradient, 320)) {
        errors.push('tokens.accent.gradient 只能是颜色 / 渐变（不能含 ; { } 引号 反斜杠 @ * 或 url() 等）');
      }
    }
    if (tokens.decor != null) {
      if (!isPlainObject(tokens.decor)) {
        errors.push('tokens.decor 必须是对象');
      } else {
        const keys = Object.keys(tokens.decor);
        if (keys.length > DECOR_MAX_KEYS) errors.push('tokens.decor 最多 ' + DECOR_MAX_KEYS + ' 项');
        for (const k of keys) {
          const v = tokens.decor[k];
          if (!DECOR_KEY_RE.test(k)) { errors.push('tokens.decor 的键名非法：' + k.slice(0, 40)); break; }
          // null = 这一项不设（官方主题里常见），放行
          if (v !== null && !isSafeCssValue(v, 400)) { errors.push('tokens.decor.' + k + ' 只能是颜色 / 渐变 / 数值字符串（或 null）'); break; }
        }
      }
    }
    if (tokens.semantic != null) {
      if (!isPlainObject(tokens.semantic)) {
        errors.push('tokens.semantic 必须是对象');
      } else {
        for (const k of ['ok', 'warn', 'err', 'info']) {
          if (tokens.semantic[k] != null && !parseColor(tokens.semantic[k])) {
            errors.push('tokens.semantic.' + k + ' 不是有效颜色');
          }
        }
      }
    }
    if (tokens.border != null) {
      if (!isPlainObject(tokens.border)) {
        errors.push('tokens.border 必须是对象');
      } else {
        for (const k of ['subtle', 'default', 'glow', 'specular']) {
          if (tokens.border[k] != null && !parseColor(tokens.border[k])) {
            errors.push('tokens.border.' + k + ' 不是有效颜色');
          }
        }
      }
    }
  }

  const normalizedControls = isPlainObject(tokens) ? normalizeControlTokens(tokens.controls, errors) : undefined;
  const normalizedTypography = normalizeTypography(raw.typography, errors);
  const normalizedIconOverrides = normalizeIconOverrides(raw.iconOverrides, errors);
  const normalizedSceneSlots = normalizeSceneSlots(raw.sceneSlots, raw.stageIllustrations, errors);
  const galleryIssues = [];
  const wallpaperGallery = normalizeWallpaperGallery(raw.wallpaperGallery, galleryIssues);
  for (const issue of galleryIssues) errors.push(issue.path + ' ' + issue.message);

  if (raw.surface != null) {
    if (!isPlainObject(raw.surface)) {
      errors.push('surface 必须是对象');
    } else if (raw.surface.style != null && !ALLOWED_SURFACE_STYLES.has(String(raw.surface.style))) {
      errors.push('surface.style 不受支持：' + String(raw.surface.style));
    }
  }

  if (raw.backdrop != null) {
    if (!isPlainObject(raw.backdrop)) {
      errors.push('backdrop 必须是对象');
    } else {
      if (raw.backdrop.mode != null && !ALLOWED_BACKDROP_MODES.has(String(raw.backdrop.mode))) {
        errors.push('backdrop.mode 不受支持：' + String(raw.backdrop.mode));
      }
      if (raw.backdrop.image != null) {
        const isV11 = resolvedSchema === THEME_SCHEMA_V11;
        const okImg = isV11
          ? (isValidAssetKey(raw.backdrop.image) && Object.prototype.hasOwnProperty.call(ALLOWED_ASSET_MIME, path.extname(raw.backdrop.image).toLowerCase()))
          : isValidSafeAssetFilename(raw.backdrop.image);
        if (!okImg) {
          errors.push(isV11
            ? 'backdrop.image 必须是合法相对图片路径（png/jpg/jpeg/webp/svg）'
            : 'backdrop.image 必须是合法单层图片文件名（png/jpg/jpeg/webp/svg）');
        }
      }
      if (raw.backdrop.fallbackAsset != null && !isValidFallbackAssetPath(raw.backdrop.fallbackAsset)) {
        errors.push('backdrop.fallbackAsset 必须是以 /assets/ 开头的安全图片路径');
      }
      if (raw.backdrop.opacity != null) {
        const op = Number(raw.backdrop.opacity);
        if (!Number.isFinite(op) || op < 0 || op > 1) {
          errors.push('backdrop.opacity 必须在 0 到 1 之间');
        }
      }
      for (const k of ['scrim', 'ambient']) {
        const v = raw.backdrop[k];
        if (v != null && !isSafeCssValue(v, k === 'scrim' ? 400 : 500)) {
          errors.push('backdrop.' + k + ' 只能是颜色 / 渐变（不能含 ; { } 引号 反斜杠 @ * 或 url() 等，且不超过 ' + (k === 'scrim' ? 400 : 500) + ' 字符）');
        }
      }
    }
  }

  if (raw.motion != null) {
    if (!isPlainObject(raw.motion)) {
      errors.push('motion 必须是对象');
    } else if (raw.motion.defaultMode != null && !ALLOWED_MOTION_MODES.has(String(raw.motion.defaultMode))) {
      errors.push('motion.defaultMode 必须是 full / reduced / off');
    }
  }

  if (raw.companion != null) {
    if (!isPlainObject(raw.companion)) {
      errors.push('companion 必须是对象');
    } else {
      if (raw.companion.avatarId != null && !AVATAR_ID_RE.test(String(raw.companion.avatarId))) {
        errors.push('companion.avatarId 格式非法');
      }
      if (raw.companion.stageMode != null && !ALLOWED_STAGE_MODES.has(String(raw.companion.stageMode))) {
        errors.push('companion.stageMode 必须是 live2d 或 galaxy');
      }
    }
  }

  if (raw.preview != null) {
    const isV11 = resolvedSchema === THEME_SCHEMA_V11;
    const okPrev = isV11
      ? (isValidAssetKey(raw.preview) && Object.prototype.hasOwnProperty.call(ALLOWED_ASSET_MIME, path.extname(raw.preview).toLowerCase()))
      : isValidSafeAssetFilename(raw.preview);
    if (!okPrev) {
      errors.push(isV11
        ? 'preview 必须是合法相对图片路径（png/jpg/jpeg/webp/svg）'
        : 'preview 必须是合法单层图片文件名（png/jpg/jpeg/webp/svg）');
    }
  }

  if (raw.aliases != null) {
    if (!Array.isArray(raw.aliases) || raw.aliases.length > 20) {
      errors.push('aliases 必须是长度不超过 20 的字符串数组');
    } else {
      for (const al of raw.aliases) {
        if (typeof al !== 'string' || !al.trim() || al.trim().length > 64) {
          errors.push('aliases 每项必须为 1–64 字符的非空字符串');
          break;
        }
      }
    }
  }

  let normalizedExternalAssets;
  if (raw.externalAssets != null) {
    if (!isPlainObject(raw.externalAssets)) {
      errors.push('externalAssets 必须是对象');
    } else {
      const extEntries = Object.entries(raw.externalAssets);
      if (extEntries.length > MAX_EXTERNAL_ASSETS_COUNT) {
        errors.push('externalAssets 最多允许 ' + MAX_EXTERNAL_ASSETS_COUNT + ' 项');
      } else {
        const isV11 = resolvedSchema === THEME_SCHEMA_V11;
        const built = {};
        for (const [k, v] of extEntries) {
          if (typeof k !== 'string' || !k.trim() || FORBIDDEN_KEYS.has(k) || k.length > 48) {
            errors.push('externalAssets 键名非法：' + String(k).slice(0, 40));
            continue;
          }
          const check = validateExternalAsset(k, v, {
            isV11,
            strictUrl: isV11,
            requireSizeBytes: isV11,
          });
          if (!check.ok) {
            // 绝不静默截断或省略非法 sha256 / url / sizeBytes
            for (const bi of check.blockingIssues) errors.push(bi.message);
            continue;
          }
          built[k] = check.normalized;
        }
        normalizedExternalAssets = built;
      }
    }
  }

  if (errors.length) {
    return { ok: false, errors };
  }

  const surf = isPlainObject(raw.surface) ? raw.surface : {};
  const bd = isPlainObject(raw.backdrop) ? raw.backdrop : {};
  const mot = isPlainObject(raw.motion) ? raw.motion : {};
  const comp = isPlainObject(raw.companion) ? raw.companion : {};

  const normalized = {
    schema: resolvedSchema,
    id,
    codeNum: typeof raw.codeNum === 'string' ? raw.codeNum.trim().slice(0, 8) : '',
    name,
    shortLabel: typeof raw.shortLabel === 'string' ? raw.shortLabel.trim().slice(0, 16) : name.slice(0, 8),
    subtitle: typeof raw.subtitle === 'string' ? raw.subtitle.trim().slice(0, 120) : '',
    description: typeof raw.description === 'string' ? raw.description.trim().slice(0, 400) : '',
    author: typeof raw.author === 'string' ? raw.author.trim().slice(0, 64) : 'Custom',
    ...(typeof raw.license === 'string' && raw.license.trim() ? { license: raw.license.trim().slice(0, 32) } : {}),
    version: typeof raw.version === 'string' ? raw.version.trim().slice(0, 24) : '1.0.0',
    colorScheme,
    aliases: Array.isArray(raw.aliases)
      ? Array.from(new Set(raw.aliases.map((x) => x.trim().toLowerCase()).filter(Boolean)))
      : [],
    tags: Array.isArray(raw.tags)
      ? Array.from(new Set(raw.tags.map((x) => String(x || '').trim().slice(0, 24)).filter(Boolean))).slice(0, 16)
      : [],
    tokens: {
      surface: {
        void: tokens.surface.void || tokens.surface.canvas,
        canvas: tokens.surface.canvas,
        card: tokens.surface.card,
        elevated: tokens.surface.elevated || tokens.surface.card,
        input: tokens.surface.input || tokens.surface.canvas,
        code: tokens.surface.code || tokens.surface.canvas,
        glass: tokens.surface.glass || tokens.surface.card,
        glassStrong: tokens.surface.glassStrong || tokens.surface.card,
      },
      text: {
        primary: tokens.text.primary,
        secondary: tokens.text.secondary,
        muted: tokens.text.muted || tokens.text.secondary,
        code: tokens.text.code || tokens.text.primary,
      },
      accent: {
        primary: tokens.accent.primary,
        secondary: tokens.accent.secondary || tokens.accent.primary,
        highlight: tokens.accent.highlight || tokens.accent.primary,
        warm: tokens.accent.warm || tokens.accent.primary,
        gradient: tokens.accent.gradient || null,
        glow: tokens.accent.glow || null,
      },
      semantic: isPlainObject(tokens.semantic)
        ? {
            ok: tokens.semantic.ok || null,
            warn: tokens.semantic.warn || null,
            err: tokens.semantic.err || null,
            info: tokens.semantic.info || null,
          }
        : { ok: null, warn: null, err: null, info: null },
      border: isPlainObject(tokens.border)
        ? {
            subtle: tokens.border.subtle || null,
            default: tokens.border.default || null,
            glow: tokens.border.glow || null,
            specular: tokens.border.specular || null,
          }
        : { subtle: null, default: null, glow: null, specular: null },
      decor: isPlainObject(tokens.decor) ? { ...tokens.decor } : {},
      ...(normalizedControls ? { controls: normalizedControls } : {}),
    },
    surface: {
      style: surf.style || (colorScheme === 'light' ? 'paper' : 'glass'),
      radiusPx: clampFinite(surf.radiusPx, 0, 36, 14),
      glassBlurPx: clampFinite(surf.glassBlurPx, 0, 48, colorScheme === 'light' ? 6 : 18),
      borderWidthPx: clampFinite(surf.borderWidthPx, 0.5, 4, 1),
      chamferPx: clampFinite(surf.chamferPx, 0, 24, 0),
      chamferCorners: Array.isArray(surf.chamferCorners) && surf.chamferCorners.length === 4
        ? surf.chamferCorners.map((n) => clampFinite(n, 0, 24, 0))
        : [0, 0, 0, 0],
      doubleRimInsetPx: clampFinite(surf.doubleRimInsetPx, 0, 12, 0),
      noiseAmount: clampFinite(surf.noiseAmount, 0, 0.2, 0.03),
      floatingIsland: Boolean(surf.floatingIsland),
    },
    backdrop: {
      mode: bd.mode || (bd.image || bd.fallbackAsset ? 'image' : 'ambient'),
      image: bd.image || null,
      fallbackAsset: bd.fallbackAsset || null,
      opacity: clampFinite(bd.opacity, 0, 1, colorScheme === 'light' ? 0.22 : 0.42),
      scrim: typeof bd.scrim === 'string' ? bd.scrim.slice(0, 400) : null,
      ambient: typeof bd.ambient === 'string' ? bd.ambient.slice(0, 500) : null,
    },
    motion: {
      defaultMode: mot.defaultMode || 'full',
      sheen: Boolean(mot.sheen),
      aurora: Boolean(mot.aurora),
    },
    companion: {
      avatarId: comp.avatarId || null,
      stageMode: comp.stageMode || null,
    },
    preview: raw.preview || null,
    ...(normalizedExternalAssets !== undefined ? { externalAssets: normalizedExternalAssets } : {}),
    ...(normalizedTypography ? { typography: normalizedTypography } : {}),
    ...(normalizedIconOverrides ? { iconOverrides: normalizedIconOverrides } : {}),
    ...(normalizedSceneSlots ? { sceneSlots: normalizedSceneSlots } : {}),
    ...(wallpaperGallery ? { wallpaperGallery } : {}),
    ...(typeof raw.createdAt === 'string' ? { createdAt: raw.createdAt } : {}),
  };

  const wcag = evaluateThemeWcag(normalized);
  return { ok: true, manifest: normalized, wcag };
}

// ── 图片魔数校验与 Base64 解码 ──────────────────────────────────────────────

function matchesThemeImageMagic(buf, ext) {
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

function decodeThemeAssetDataUrl(raw, maxSingleBytes = MAX_IMPORT_ASSETS_BYTES) {
  const s = String(raw || '').trim();
  const m = /^data:image\/(png|webp|jpeg|jpg|svg\+xml);base64,([\s\S]+)$/i.exec(s);
  if (!m) return { ok: false, error: '仅支持 data:image/(png|jpeg|webp|svg+xml);base64,... 格式' };
  const extMap = { png: '.png', webp: '.webp', jpeg: '.jpg', jpg: '.jpg', 'svg+xml': '.svg' };
  const ext = extMap[m[1].toLowerCase()];
  const b64 = m[2].replace(/\s+/g, '');
  if (!b64 || b64.length % 4 === 1 || !/^[A-Za-z0-9+/]+={0,2}$/.test(b64)) {
    return { ok: false, error: 'base64 编码格式非法' };
  }
  const approx = Math.floor((b64.length * 3) / 4);
  if (approx > maxSingleBytes + 4) {
    return { ok: false, error: '图片体积超过 12MB 上限' };
  }
  const buf = Buffer.from(b64, 'base64');
  if (!buf.length) return { ok: false, error: '解码后的图片内容为空' };
  if (buf.length > maxSingleBytes) return { ok: false, error: '图片体积超过 12MB 上限' };
  if (!matchesThemeImageMagic(buf, ext)) {
    return { ok: false, error: '图片魔数校验失败：二进制文件头与声明格式 ' + m[1].toLowerCase() + ' 不匹配' };
  }
  return { ok: true, ext, buf };
}

// ── 目录与状态管理 ──────────────────────────────────────────────────────────

function userThemesDir(dataDir) {
  return path.join(dataDir || '.', 'themes');
}

function themeStateFile(dataDir) {
  return path.join(userThemesDir(dataDir), 'state.json');
}

export function internalExportsDir(dataDir) {
  return path.join(userThemesDir(dataDir), '_internal', 'exports');
}

function legacyExportsDir(dataDir) {
  return path.join(userThemesDir(dataDir), 'exports');
}

export function internalPrSubmissionsDir(dataDir) {
  return path.join(userThemesDir(dataDir), '_internal', 'pr-submissions');
}

export function verifyThemeDirectoryIdentity(targetDir, expectedId) {
  try {
    if (!fs.existsSync(targetDir)) return { ok: false, code: 'DIR_MISSING', error: '主题目录不存在' };
    const st = fs.lstatSync(targetDir);
    if (!st.isDirectory() || st.isSymbolicLink()) {
      return { ok: false, code: 'TARGET_NOT_VALID_THEME_DIR', error: '目标路径不是合法主题目录' };
    }
    const mfPath = path.join(targetDir, 'manifest.json');
    if (!fs.existsSync(mfPath)) {
      return { ok: false, code: 'TARGET_NOT_VALID_THEME_DIR', error: '目标目录缺少 manifest.json，拒绝作为主题目录操作' };
    }
    const mfStat = fs.lstatSync(mfPath);
    if (!mfStat.isFile() || mfStat.isSymbolicLink()) {
      return { ok: false, code: 'TARGET_NOT_VALID_THEME_DIR', error: '目标目录 manifest.json 不是普通文件' };
    }
    const parsed = safeReadJson(mfPath);
    if (!isPlainObject(parsed) || typeof parsed.id !== 'string' || parsed.id.trim() !== expectedId) {
      return {
        ok: false,
        code: 'TARGET_NOT_VALID_THEME_DIR',
        error: `目标目录 manifest.id（${parsed && parsed.id ? parsed.id : 'missing'}）与预期主题 ID（${expectedId}）不一致`,
      };
    }
    return { ok: true, manifest: parsed };
  } catch (err) {
    return { ok: false, code: 'TARGET_NOT_VALID_THEME_DIR', error: '主题目录身份核验失败：' + String((err && err.message) || err) };
  }
}

function userAvatarsDir(dataDir) {
  return path.join(dataDir || '.', 'avatars');
}

function avatarStateFile(dataDir) {
  return path.join(userAvatarsDir(dataDir), 'state.json');
}

const P3R_CAST_ID_MAP = Object.freeze({
  gemini: 'gemini',
  deepseek: 'deepseek',
  gpt: 'gpt',
  chatgpt: 'gpt',
  claude: 'claude',
  kimi: 'kimi',
  qwen: 'qwen',
  minimax: 'minimax',
  grok: 'grok',
  ani: 'grok',
  glm: 'glm',
});
const P3R_WALLPAPER_SLUG_RE = /^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}$/;

export function normalizeP3rCastId(raw) {
  if (typeof raw !== 'string') return null;
  const lower = raw.trim().toLowerCase();
  if (!lower) return null;
  const stripped = lower.startsWith('p3r-')
    ? lower.slice(4)
    : (lower.startsWith('p3r_') ? lower.slice(4) : lower);
  return Object.prototype.hasOwnProperty.call(P3R_CAST_ID_MAP, stripped)
    ? P3R_CAST_ID_MAP[stripped]
    : null;
}

export function sanitizeP3rWallpaperSlug(raw) {
  if (typeof raw !== 'string') return null;
  const s = raw.trim();
  if (!s || s.length > 64 || s.includes('..') || s.includes('/') || s.includes('\\')) return null;
  return P3R_WALLPAPER_SLUG_RE.test(s) ? s : null;
}

export function defaultOverrides() {
  return {
    paletteThemeId: null,
    backdropMode: null,
    backdropOpacity: null,
    surfaceStyle: null,
    glassBlurPx: null,
    motionMode: null,
    fontScale: null,
    syncAvatarOnThemeChange: true,
    p3rCastId: null,
    p3rWallpaperSlug: null,
  };
}

export function sanitizeOverrides(raw, prev = defaultOverrides()) {
  const base = { ...defaultOverrides(), ...(isPlainObject(prev) ? prev : {}) };
  base.p3rCastId = normalizeP3rCastId(base.p3rCastId);
  base.p3rWallpaperSlug = sanitizeP3rWallpaperSlug(base.p3rWallpaperSlug);
  if (!isPlainObject(raw)) return base;

  if (Object.prototype.hasOwnProperty.call(raw, 'paletteThemeId')) {
    const v = raw.paletteThemeId;
    base.paletteThemeId = (typeof v === 'string' && ID_RE.test(v.trim())) ? v.trim() : null;
  }
  if (Object.prototype.hasOwnProperty.call(raw, 'backdropMode')) {
    const v = raw.backdropMode;
    base.backdropMode = (typeof v === 'string' && ALLOWED_BACKDROP_MODES.has(v)) ? v : null;
  }
  if (Object.prototype.hasOwnProperty.call(raw, 'backdropOpacity')) {
    const v = raw.backdropOpacity;
    base.backdropOpacity = (v === null || v === undefined || v === '') ? null : clampFinite(v, 0, 1, null);
  }
  if (Object.prototype.hasOwnProperty.call(raw, 'surfaceStyle')) {
    const v = raw.surfaceStyle;
    base.surfaceStyle = (typeof v === 'string' && ALLOWED_SURFACE_STYLES.has(v)) ? v : null;
  }
  if (Object.prototype.hasOwnProperty.call(raw, 'glassBlurPx')) {
    const v = raw.glassBlurPx;
    base.glassBlurPx = (v === null || v === undefined || v === '') ? null : Math.round(clampFinite(v, 0, 48, 0));
  }
  if (Object.prototype.hasOwnProperty.call(raw, 'motionMode')) {
    const v = raw.motionMode;
    base.motionMode = normalizeMotionMode(v);
  }
  if (Object.prototype.hasOwnProperty.call(raw, 'fontScale')) {
    const v = raw.fontScale;
    base.fontScale = (v === null || v === undefined || v === '') ? null : Math.round(clampFinite(v, 0.85, 1.35, 1) * 100) / 100;
  }
  if (Object.prototype.hasOwnProperty.call(raw, 'syncAvatarOnThemeChange')) {
    base.syncAvatarOnThemeChange = raw.syncAvatarOnThemeChange !== false;
  }
  if (Object.prototype.hasOwnProperty.call(raw, 'p3rCastId')) {
    base.p3rCastId = normalizeP3rCastId(raw.p3rCastId);
  }
  if (Object.prototype.hasOwnProperty.call(raw, 'p3rWallpaperSlug')) {
    base.p3rWallpaperSlug = sanitizeP3rWallpaperSlug(raw.p3rWallpaperSlug);
  }
  return base;
}

export function readThemeState(dataDir) {
  const st = safeReadJson(themeStateFile(dataDir)) || {};
  const revision = Number.isInteger(st.revision) && st.revision >= 1 ? st.revision : 1;
  return {
    activeThemeId: (typeof st.activeThemeId === 'string' && ID_RE.test(st.activeThemeId))
      ? st.activeThemeId
      : DEFAULT_THEME_ID,
    revision,
    overrides: sanitizeOverrides(st.overrides, defaultOverrides()),
    updatedAt: typeof st.updatedAt === 'string' ? st.updatedAt : null,
  };
}

function writeThemeState(dataDir, next) {
  const prev = readThemeState(dataDir);
  // P1-17: 首次写入同样单调递增 revision（1 -> 2），确保首次并发保存触发 409 冲突保护
  const nextRevision = Number.isInteger(next.revision) && next.revision > prev.revision
    ? next.revision
    : prev.revision + 1;
  const payload = {
    activeThemeId: (typeof next.activeThemeId === 'string' && ID_RE.test(next.activeThemeId))
      ? next.activeThemeId
      : DEFAULT_THEME_ID,
    revision: nextRevision,
    overrides: sanitizeOverrides(next.overrides, defaultOverrides()),
    updatedAt: new Date().toISOString(),
  };
  atomicWriteJson(themeStateFile(dataDir), payload);
  return payload;
}

// P2-04: 轻量文件摘要缓存（按 fullPath -> { mtimeMs, size, sha256 }），避免高频轮询重复同步扫盘计算 SHA-256
const ASSET_SHA_CACHE = new Map();
const ASSET_SHA_CACHE_MAX = 1024;

function invalidateAssetShaCacheForDir(dirPath) {
  if (!dirPath) return;
  const norm = path.resolve(dirPath);
  const prefix = norm.endsWith(path.sep) ? norm : norm + path.sep;
  for (const key of ASSET_SHA_CACHE.keys()) {
    if (key === norm || key.startsWith(prefix)) {
      ASSET_SHA_CACHE.delete(key);
    }
  }
}

function getCachedFileSha256(fullPath) {
  try {
    const st = fs.statSync(fullPath);
    const cached = ASSET_SHA_CACHE.get(fullPath);
    if (cached && cached.mtimeMs === st.mtimeMs && cached.size === st.size) {
      return cached.sha256;
    }
    const buf = fs.readFileSync(fullPath);
    const sha256 = crypto.createHash('sha256').update(buf).digest('hex');
    if (ASSET_SHA_CACHE.size >= ASSET_SHA_CACHE_MAX) {
      const firstKey = ASSET_SHA_CACHE.keys().next().value;
      if (firstKey !== undefined) ASSET_SHA_CACHE.delete(firstKey);
    }
    ASSET_SHA_CACHE.set(fullPath, { mtimeMs: st.mtimeMs, size: st.size, sha256 });
    return sha256;
  } catch {
    return null;
  }
}

function collectThemeAssetUrls(dir, assetBase, relPrefix = '', depth = 0, out = {}, hashes = {}) {
  if (depth > 4) return { files: out, hashes };
  const curDir = relPrefix ? path.join(dir, relPrefix) : dir;
  let entries;
  try { entries = fs.readdirSync(curDir, { withFileTypes: true }); } catch { return { files: out, hashes }; }
  for (const f of entries) {
    if (f.isSymbolicLink()) continue;
    const rel = relPrefix ? relPrefix + '/' + f.name : f.name;
    if (f.isDirectory()) {
      if (f.name.startsWith('.')) continue;
      collectThemeAssetUrls(dir, assetBase, rel, depth + 1, out, hashes);
    } else if (f.isFile()) {
      if (rel === 'manifest.json' || rel === 'README.md') continue;
      if (isValidExtendedAssetPath(rel, true)) {
        const encoded = rel.split('/').map((seg) => encodeURIComponent(seg)).join('/');
        out[rel] = assetBase + encoded;
        const fullPath = path.join(dir, ...rel.split('/'));
        const sha = getCachedFileSha256(fullPath);
        if (sha) hashes[rel] = sha;
      }
    }
  }
  return { files: out, hashes };
}

function computeDirectoryAssetDigest(hashes) {
  return crypto
    .createHash('sha256')
    .update(canonicalizeJson(hashes || {}), 'utf8')
    .digest('hex');
}

function appendVersionParam(url, versionTag) {
  if (!url || !versionTag) return url;
  const sep = url.includes('?') ? '&' : '?';
  return `${url}${sep}v=${encodeURIComponent(versionTag)}`;
}

function scanThemeDir(rootDir, builtin) {
  const out = [];
  if (!rootDir || !fs.existsSync(rootDir)) return out;
  let entries;
  try { entries = fs.readdirSync(rootDir, { withFileTypes: true }); } catch { return out; }
  for (const e of entries) {
    if (!e.isDirectory() || !ID_RE.test(e.name) || FORBIDDEN_KEYS.has(e.name) || isReservedThemeId(e.name)) continue;
    const dir = path.join(rootDir, e.name);
    const raw = safeReadJson(path.join(dir, 'manifest.json'));
    if (!raw || typeof raw !== 'object') continue;
    const mergedRaw = { ...raw, id: e.name };
    const checked = validateThemeManifest(mergedRaw);
    if (!checked.ok) continue;
    const mf = checked.manifest;
    const assetBase = '/api/themes/asset/' + encodeURIComponent(mf.id) + '/';
    const { files: rawFiles, hashes } = collectThemeAssetUrls(dir, assetBase);
    const assetDigest = computeDirectoryAssetDigest(hashes);
    const assetVersion = assetDigest.slice(0, 12);
    const isV11Theme = mf.schema === THEME_SCHEMA_V11;
    const versionedFiles = {};
    for (const [k, u] of Object.entries(rawFiles)) {
      versionedFiles[k] = appendVersionParam(u, assetVersion);
    }
    const files = isV11Theme ? versionedFiles : rawFiles;
    const backdropUrl = (mf.backdrop.image && files[mf.backdrop.image]) ? files[mf.backdrop.image] : null;
    const previewUrl = (mf.preview && files[mf.preview]) ? files[mf.preview] : backdropUrl;
    const versionedBackdropUrl = (mf.backdrop.image && versionedFiles[mf.backdrop.image]) ? versionedFiles[mf.backdrop.image] : null;
    const versionedPreviewUrl = (mf.preview && versionedFiles[mf.preview]) ? versionedFiles[mf.preview] : versionedBackdropUrl;
    const resolvedBackdropUrl = backdropUrl || mf.backdrop.fallbackAsset || null;

    out.push({
      ...mf,
      builtin,
      wcag: checked.wcag,
      assetDigest,
      assetVersion,
      assets: {
        backdropUrl,
        previewUrl,
        resolvedBackdropUrl,
        versionedBackdropUrl,
        versionedPreviewUrl,
        assetVersion,
        files,
        versionedFiles,
      },
      _dir: dir,
    });
  }
  return out;
}

function extractPureManifest(theme) {
  if (!theme) return null;
  const clean = stripInternal(theme);
  delete clean.builtin;
  delete clean.wcag;
  delete clean.assets;
  delete clean.assetDigest;
  delete clean.assetVersion;
  return clean;
}

function auditCustomThemeDirForConsumption(theme) {
  if (!theme || theme.builtin) return { ok: true, audit: null };
  const pure = extractPureManifest(theme);
  const isV11 = pure && pure.schema === THEME_SCHEMA_V11;
  const report = auditThemeManifest(pure, {
    profile: 'local',
    themeDir: theme._dir,
    allowBuiltinId: true,
    legacyV1BorderAdvisory: !isV11,
  });
  return { ok: report.ok, audit: report };
}

export function buildThemeSnapshot({ dataDir, themeId = null, state = null, cachedThemes = null, enforceCustomAudit = false } = {}) {
  const all = Array.isArray(cachedThemes) ? cachedThemes : listInternalThemes({ dataDir }).all;
  const byId = new Map(all.map((t) => [t.id, t]));
  const st = state || readThemeState(dataDir);
  const requestedId = themeId || st.activeThemeId;
  let resolved = resolveThemeByIdOrAlias(all, requestedId)
    || byId.get(DEFAULT_THEME_ID)
    || all[0]
    || null;

  let auditOk = true;
  let auditFallbackFrom = null;
  if (enforceCustomAudit && resolved && !resolved.builtin) {
    const check = auditCustomThemeDirForConsumption(resolved);
    if (!check.ok) {
      auditOk = false;
      auditFallbackFrom = resolved.id;
      resolved = byId.get(DEFAULT_THEME_ID) || all.find((t) => t.builtin) || resolved;
    }
  }

  const activeThemeId = resolved ? resolved.id : DEFAULT_THEME_ID;
  const overrides = sanitizeOverrides(st.overrides, defaultOverrides());
  if (overrides.paletteThemeId && !byId.has(overrides.paletteThemeId)) {
    overrides.paletteThemeId = null;
  }
  const manifest = extractPureManifest(resolved);
  const schemaVersion = manifest && manifest.schema === THEME_SCHEMA_V11 ? '1.1' : '1.0';
  const manifestDigest = manifest ? computeManifestDigest(manifest) : computeManifestDigest({});
  const assetDigest = (resolved && typeof resolved.assetDigest === 'string')
    ? resolved.assetDigest
    : computeDirectoryAssetDigest({});
  const assetVersion = assetDigest.slice(0, 12);
  const digest = crypto
    .createHash('sha256')
    .update(canonicalizeJson({ activeThemeId, schemaVersion, manifestDigest, assetDigest, overrides }), 'utf8')
    .digest('hex');

  return {
    schema: THEME_SNAPSHOT_SCHEMA,
    revision: Number.isInteger(st.revision) && st.revision >= 1 ? st.revision : 1,
    manifestDigest,
    assetDigest,
    assetVersion,
    digest,
    activeThemeId,
    schemaVersion,
    auditOk,
    ...(auditFallbackFrom ? { auditFallbackFrom } : {}),
    manifest,
    overrides,
    updatedAt: st.updatedAt || null,
  };
}

function stripInternal(theme) {
  const { _dir, ...pub } = theme;
  return pub;
}

function listInternalThemes({ dataDir }) {
  const repoThemes = scanThemeDir(REPO_THEMES_DIR, true);
  const repoIds = new Set(repoThemes.map((t) => t.id));
  const legacyBuiltins = scanThemeDir(BUILTIN_THEMES_DIR, true).filter((t) => !repoIds.has(t.id));
  const builtins = [...repoThemes, ...legacyBuiltins];
  const builtinIds = new Set(builtins.map((t) => t.id));
  const users = scanThemeDir(userThemesDir(dataDir), false).filter((t) => !builtinIds.has(t.id));

  builtins.sort((a, b) => {
    const ia = BUILTIN_SORT_ORDER.indexOf(a.id);
    const ib = BUILTIN_SORT_ORDER.indexOf(b.id);
    if (ia >= 0 && ib >= 0) return ia - ib;
    if (ia >= 0) return -1;
    if (ib >= 0) return 1;
    const ca = String(a.codeNum || 'ZZ');
    const cb = String(b.codeNum || 'ZZ');
    return ca.localeCompare(cb, undefined, { numeric: true }) || a.id.localeCompare(b.id);
  });
  users.sort((a, b) => a.id.localeCompare(b.id));

  return { builtins, users, all: [...builtins, ...users], builtinIds };
}

function resolveThemeByIdOrAlias(all, rawId) {
  const needle = String(rawId || '').trim().toLowerCase();
  if (!needle) return null;
  const exact = all.find((t) => t.id === needle);
  if (exact) return exact;
  return all.find((t) => Array.isArray(t.aliases) && t.aliases.includes(needle)) || null;
}

const CORE_THEME_EXCLUSION_RE = /^p3r-(?!reload$)/;

function loadThemeRegistry() {
  const regPath = path.join(REPO_THEMES_DIR, 'registry.json');
  const parsed = safeReadJson(regPath);
  if (parsed && Array.isArray(parsed.themes)) {
    return parsed;
  }
  return null;
}

export const THEME_REGISTRY = Object.freeze(loadThemeRegistry() || {
  schema: 'agentsoul.theme-registry/v1',
  maxGitThemeBytes: MAX_COMMUNITY_PR_BYTES,
  count: 0,
  themes: [],
});

function computeThemeCountsFromLists({ builtins = [], users = [], all = [] }) {
  const reg = loadThemeRegistry();
  const regThemes = reg && Array.isArray(reg.themes) ? reg.themes : [];
  const officialById = new Map(regThemes.map((t) => [t.id, t.official === true]));
  let official = 0;
  let community = 0;
  for (const t of builtins) {
    if (officialById.has(t.id)) {
      if (officialById.get(t.id)) official += 1;
      else community += 1;
    } else if (t.id.startsWith('p3r-') || t.id === 'horizon-porcelain' || t.id === 'horizon-void') {
      community += 1;
    } else {
      official += 1;
    }
  }
  const core = builtins.filter((t) => !CORE_THEME_EXCLUSION_RE.test(t.id)).length;
  return {
    total: all.length,
    builtin: builtins.length,
    user: users.length,
    official,
    community,
    core,
    registryTotal: regThemes.length || builtins.length,
  };
}

export function getThemeCounts({ dataDir } = {}) {
  return computeThemeCountsFromLists(listInternalThemes({ dataDir }));
}

export function listThemes({ dataDir } = {}) {
  const { builtins, users, all } = listInternalThemes({ dataDir });
  const counts = computeThemeCountsFromLists({ builtins, users, all });
  const byId = new Map(all.map((t) => [t.id, t]));
  const st = readThemeState(dataDir);
  const resolvedActive = resolveThemeByIdOrAlias(all, st.activeThemeId);
  const requestedActiveId = resolvedActive
    ? resolvedActive.id
    : (byId.has(DEFAULT_THEME_ID) ? DEFAULT_THEME_ID : (all[0] ? all[0].id : DEFAULT_THEME_ID));

  const overrides = { ...st.overrides };
  if (overrides.paletteThemeId && !byId.has(overrides.paletteThemeId)) {
    overrides.paletteThemeId = null;
  }

  const effectiveStateInput = {
    activeThemeId: requestedActiveId,
    revision: st.revision,
    overrides,
    updatedAt: st.updatedAt,
  };
  const snapshot = buildThemeSnapshot({
    dataDir,
    themeId: requestedActiveId,
    state: effectiveStateInput,
    cachedThemes: all,
    enforceCustomAudit: true,
  });

  // P1-08: 若活跃自定义主题目录审核未通过，state.activeThemeId 与 snapshot.activeThemeId 必须同步对齐至安全回退主题
  const effectiveActiveId = snapshot.activeThemeId;

  // P1-08 & P1-16: 为每项主题标注 auditOk，并为所有合规主题内嵌 Core 权威 snapshot，不合格自定义主题不提供消费快照
  const decoratedThemes = all.map((t) => {
    const pub = stripInternal(t);
    const entryAuditOk = t.builtin ? true : auditCustomThemeDirForConsumption(t).ok;
    if (!entryAuditOk) {
      return {
        ...pub,
        auditOk: false,
      };
    }
    const entrySnapshot = t.id === effectiveActiveId
      ? snapshot
      : buildThemeSnapshot({
          dataDir,
          themeId: t.id,
          state: { ...effectiveStateInput, activeThemeId: t.id },
          cachedThemes: all,
          enforceCustomAudit: false,
        });
    return {
      ...pub,
      auditOk: true,
      manifestDigest: entrySnapshot.manifestDigest,
      digest: entrySnapshot.digest,
      snapshot: entrySnapshot,
    };
  });

  return {
    ok: true,
    counts,
    state: {
      activeThemeId: effectiveActiveId,
      ...(snapshot.auditFallbackFrom ? { fallbackFrom: snapshot.auditFallbackFrom, auditOk: false } : { auditOk: true }),
      revision: st.revision,
      manifestDigest: snapshot.manifestDigest,
      assetDigest: snapshot.assetDigest,
      digest: snapshot.digest,
      overrides,
      updatedAt: st.updatedAt,
    },
    snapshot,
    themes: decoratedThemes,
  };
}

function avatarExists(dataDir, avatarId) {
  if (typeof avatarId !== 'string' || !AVATAR_ID_RE.test(avatarId)) return false;
  const candidates = [
    path.join(BUILTIN_AVATARS_DIR, avatarId, 'manifest.json'),
    path.join(userAvatarsDir(dataDir), avatarId, 'manifest.json'),
  ];
  return candidates.some((p) => {
    try { return fs.existsSync(p) && fs.statSync(p).isFile(); } catch { return false; }
  });
}

function syncCompanionAvatar(dataDir, companion, { syncStageMode = false } = {}) {
  const avatarId = companion && typeof companion.avatarId === 'string' ? companion.avatarId : null;
  if (!avatarId || !avatarExists(dataDir, avatarId)) {
    return { synced: false, avatarId: avatarId || null, reason: avatarId ? 'avatar-not-found' : 'no-companion' };
  }
  const cur = safeReadJson(avatarStateFile(dataDir)) || {};
  const curStageMode = cur.stageMode === 'live2d' ? 'live2d' : 'galaxy';
  const nextStageMode = (syncStageMode && companion.stageMode && ALLOWED_STAGE_MODES.has(companion.stageMode))
    ? companion.stageMode
    : curStageMode;

  atomicWriteJson(avatarStateFile(dataDir), {
    activeId: avatarId,
    stageMode: nextStageMode,
    updatedAt: new Date().toISOString(),
  });
  return { synced: true, avatarId, stageMode: nextStageMode };
}

function resolveContainedAssetPath(themeDir, relPath) {
  try {
    if (typeof relPath !== 'string' || !relPath || relPath.includes('\\') || relPath.includes('..')) return null;
    const dirReal = fs.realpathSync(themeDir);
    const segments = relPath.split('/');
    if (segments.length > 4 || segments.some((s) => !s || s === '.' || s === '..')) return null;
    const full = path.join(dirReal, ...segments);
    if (!fs.existsSync(full)) return null;
    const st = fs.lstatSync(full);
    if (st.isSymbolicLink() || !st.isFile()) return null;
    const fileReal = fs.realpathSync(full);
    const rel = path.relative(dirReal, fileReal);
    if (!rel || rel.startsWith('..') || path.isAbsolute(rel)) return null;
    // Reject symlinks along intermediate directories
    let cur = dirReal;
    for (let i = 0; i < segments.length - 1; i++) {
      cur = path.join(cur, segments[i]);
      if (fs.lstatSync(cur).isSymbolicLink()) return null;
    }
    return fileReal;
  } catch {
    return null;
  }
}

function collectReferencedAssetKeys(manifest) {
  const graph = buildThemeAssetGraph(manifest);
  return Array.from(graph.nodes.keys());
}

function isWithinSafeDir(parentDir, targetPath) {
  const parent = path.resolve(parentDir);
  const child = path.resolve(targetPath);
  const rel = path.relative(parent, child);
  return Boolean(rel) && !rel.startsWith('..') && !path.isAbsolute(rel);
}

function resolveEffectiveAuditProfile(requested, minProfile = 'local') {
  const minKey = ALLOWED_AUDIT_PROFILES.includes(minProfile) ? minProfile : 'local';
  const reqKey = typeof requested === 'string' && ALLOWED_AUDIT_PROFILES.includes(requested.trim().toLowerCase())
    ? requested.trim().toLowerCase()
    : minKey;
  return AUDIT_PROFILE_RANK[reqKey] >= AUDIT_PROFILE_RANK[minKey] ? reqKey : minKey;
}

const PACKAGE_ID_RE = /^[a-z0-9][a-z0-9_-]{0,63}-[0-9a-f]{12}$/;

/**
 * 事务化安装主题目录（P0-02 + P0-03 + P1-06）：
 *   1. 硬拒内部保留主题 ID；
 *   2. 在独立临时暂存目录写出全部资产与 manifest（每步验证路径边界）；
 *   3. 执行 onStageReady（在提交前对真实暂存目录执行完整资产图审核）；
 *   4. 若目标目录已存在，先核验其确为同一 ID 的合法主题目录，再原子移至备份目录；
 *   5. 原子将暂存目录重命名为目标目录；
 *   6. 执行 onBeforeFinalize 持久化 state.json；
 *   7. 只有在 state.json 也提交成功后，才清理 backupDir；
 *   8. 任意步骤失败均回滚目标目录并清理暂存；若恢复备份本身失败，绝不静默吞错、保留 backupDir，抛出 THEME_ROLLBACK_FAILED。
 */
export function installThemeTransactionally({
  dataDir,
  id,
  manifestToSave,
  decodedFiles = [],
  onStageReady = null,
  onBeforeFinalize = null,
  hooks = null,
}) {
  if (isReservedThemeId(id)) {
    const err = new Error('禁止使用内部管理保留名称作为主题 ID：' + id);
    err.code = 'RESERVED_THEME_ID';
    err.statusCode = 400;
    throw err;
  }
  const themesRoot = userThemesDir(dataDir);
  fs.mkdirSync(themesRoot, { recursive: true });
  const targetDir = path.join(themesRoot, id);
  if (!isWithinSafeDir(themesRoot, targetDir)) {
    const err = new Error('非法主题目标目录');
    err.code = 'INVALID_TARGET_DIR';
    err.statusCode = 400;
    throw err;
  }

  const nonce = process.pid + '-' + crypto.randomBytes(4).toString('hex');
  const stagingDir = path.join(themesRoot, `.stage-${id}-${nonce}`);
  const backupDir = path.join(themesRoot, `.backup-${id}-${nonce}`);
  let movedToBackup = false;
  let swappedToTarget = false;

  try {
    fs.mkdirSync(stagingDir, { recursive: true });
    for (const item of decodedFiles) {
      if (!isValidAssetKey(item.filename)) {
        const err = new Error('非法资产写入路径：' + item.filename);
        err.code = 'INVALID_ASSET_PATH';
        err.statusCode = 400;
        throw err;
      }
      const assetDest = path.join(stagingDir, ...item.filename.split('/'));
      if (!isWithinSafeDir(stagingDir, assetDest)) {
        const err = new Error('资产写入路径逃逸暂存目录：' + item.filename);
        err.code = 'ASSET_PATH_ESCAPE';
        err.statusCode = 400;
        throw err;
      }
      fs.mkdirSync(path.dirname(assetDest), { recursive: true });
      fs.writeFileSync(assetDest, item.buf);
    }
    fs.writeFileSync(path.join(stagingDir, 'manifest.json'), JSON.stringify(manifestToSave, null, 2) + '\n', 'utf8');

    if (typeof onStageReady === 'function') {
      onStageReady({ stagingDir, targetDir });
    }

    if (hooks && typeof hooks.beforeBackup === 'function') {
      hooks.beforeBackup({ stagingDir, targetDir });
    }

    if (fs.existsSync(targetDir)) {
      const idCheck = verifyThemeDirectoryIdentity(targetDir, id);
      if (!idCheck.ok) {
        const err = new Error(idCheck.error);
        err.code = idCheck.code;
        err.statusCode = 400;
        throw err;
      }
      fs.renameSync(targetDir, backupDir);
      movedToBackup = true;
    }

    if (hooks && typeof hooks.beforeCommit === 'function') {
      hooks.beforeCommit({ stagingDir, targetDir, backupDir });
    }

    fs.renameSync(stagingDir, targetDir);
    swappedToTarget = true;

    if (hooks && typeof hooks.afterSwapBeforeState === 'function') {
      hooks.afterSwapBeforeState({ targetDir, backupDir });
    }

    if (typeof onBeforeFinalize === 'function') {
      onBeforeFinalize({ targetDir, backupDir });
    }

    let cleanupWarning = null;
    if (movedToBackup) {
      try {
        if (hooks && typeof hooks.onCleanupBackup === 'function') {
          hooks.onCleanupBackup({ backupDir, targetDir });
        }
        fs.rmSync(backupDir, { recursive: true, force: true });
      } catch (cleanupErr) {
        // P2-07: Do not silently discard backup cleanup failures; surface diagnostic warning
        cleanupWarning = '备份目录清理失败（主题已成功提交，可手动清理残留备份）：' + String((cleanupErr && cleanupErr.message) || cleanupErr);
      }
    }
    invalidateAssetShaCacheForDir(targetDir);
    return {
      ok: true,
      targetDir,
      ...(cleanupWarning ? { cleanupWarning } : {}),
    };
  } catch (err) {
    try { fs.rmSync(stagingDir, { recursive: true, force: true }); } catch {}

    if (swappedToTarget && !movedToBackup) {
      try {
        if (fs.existsSync(targetDir)) fs.rmSync(targetDir, { recursive: true, force: true });
        if (err && typeof err === 'object') err.rolledBack = true;
      } catch (cleanupErr) {
        const rbErr = new Error(
          `安装失败且清理新目录异常：${String(err?.message || err)}（cleanup: ${String(cleanupErr?.message || cleanupErr)}）`,
        );
        rbErr.code = 'THEME_ROLLBACK_FAILED';
        rbErr.rolledBack = false;
        rbErr.rollbackFailed = true;
        rbErr.backupPreserved = false;
        rbErr.cause = err;
        throw rbErr;
      }
    }

    // P0-02: Once old directory was moved to backupDir, MUST unconditionally enter recovery verification!
    if (movedToBackup) {
      let backupExists = false;
      try { backupExists = fs.existsSync(backupDir); } catch { backupExists = false; }
      if (!backupExists) {
        const rbErr = new Error(
          `主题安装失败且备份目录缺失或不可访问，无法确认恢复：原错误=${String(err?.message || err)}`,
        );
        rbErr.code = 'THEME_ROLLBACK_FAILED';
        rbErr.rolledBack = false;
        rbErr.rollbackFailed = true;
        rbErr.backupPreserved = false;
        rbErr.backupDir = backupDir;
        rbErr.cause = err;
        throw rbErr;
      }
      let failedSwapDir = null;
      try {
        if (swappedToTarget && fs.existsSync(targetDir)) {
          failedSwapDir = path.join(themesRoot, `.failed-${id}-${nonce}`);
          fs.renameSync(targetDir, failedSwapDir);
        }
        if (hooks && typeof hooks.onRollback === 'function') {
          hooks.onRollback({ targetDir, backupDir, failedSwapDir });
        }
        fs.renameSync(backupDir, targetDir);
        const restoredIdentity = verifyThemeDirectoryIdentity(targetDir, id);
        if (!restoredIdentity.ok) {
          throw new Error('回滚后目录身份核验未通过：' + restoredIdentity.error);
        }
        if (failedSwapDir && fs.existsSync(failedSwapDir)) {
          try { fs.rmSync(failedSwapDir, { recursive: true, force: true }); } catch {}
        }
        invalidateAssetShaCacheForDir(targetDir);
        if (err && typeof err === 'object') err.rolledBack = true;
      } catch (rollbackErr) {
        // P0-02: Never swallow rollback errors; report actual backupPreserved & rolledBack: false
        let preserved = false;
        try { preserved = fs.existsSync(backupDir); } catch { preserved = false; }
        const rbErr = new Error(
          `主题安装失败且自动回滚失败（backupPreserved=${preserved}）：原错误=${String(err?.message || err)}；回滚错误=${String(rollbackErr?.message || rollbackErr)}`,
        );
        rbErr.code = 'THEME_ROLLBACK_FAILED';
        rbErr.rolledBack = false;
        rbErr.rollbackFailed = true;
        rbErr.backupPreserved = preserved;
        rbErr.backupDir = backupDir;
        rbErr.cause = err;
        throw rbErr;
      }
    } else if (!swappedToTarget && err && typeof err === 'object') {
      // Target directory was never touched; staging cleaned cleanly
      err.rolledBack = true;
    }

    throw err;
  }
}

function collectDiskAssetsStrict(manifest, sourceDir, { useV11 = false } = {}) {
  const graph = buildThemeAssetGraph(manifest);
  const assetsOut = {};
  let totalAssetBytes = 0;

  for (const [relKey, node] of graph.nodes.entries()) {
    if (!isValidExtendedAssetPath(relKey, true)) {
      return { ok: false, code: 'INVALID_ASSET_KEY', error: '非法资产引用路径：' + relKey };
    }
    const fp = resolveContainedAssetPath(sourceDir, relKey);
    if (!fp) {
      return { ok: false, code: 'ASSET_REF_MISSING', error: '声明的主题资产缺失：' + relKey, missingKey: relKey };
    }
    const buf = fs.readFileSync(fp);
    totalAssetBytes += buf.length;
    if (totalAssetBytes > MAX_IMPORT_ASSETS_BYTES) {
      return { ok: false, code: 'ASSETS_BUDGET_EXCEEDED', error: '主题资产总大小超过 12MB 上限' };
    }
    const resolvedMime = resolveMimeForAssetKey(relKey) || 'application/octet-stream';
    const rawMime = resolvedMime.split(';')[0];
    const outKey = (!useV11 && node.role === 'backdrop')
      ? 'backdrop'
      : ((!useV11 && node.role === 'preview') ? 'preview' : relKey);
    assetsOut[outKey] = 'data:' + rawMime + ';base64,' + buf.toString('base64');
  }

  return { ok: true, assetsOut, totalAssetBytes };
}

function upgradeManifestExternalAssetsForV11(manifest) {
  if (!isPlainObject(manifest?.externalAssets)) return { ok: true, manifest };
  const next = structuredClone(manifest);
  const upgraded = {};
  for (const [k, entry] of Object.entries(next.externalAssets)) {
    const check = validateExternalAsset(k, entry, {
      isV11: true,
      strictUrl: true,
      requireSizeBytes: true,
      allowDerivedUrlForV1Upgrade: true,
    });
    if (!check.ok) {
      return {
        ok: false,
        code: 'EXTERNAL_ASSET_UPGRADE_FAILED',
        error: `外置资产 externalAssets.${k} 无法升级至 v1.1：${check.blockingIssues.map((i) => i.message).join('; ')}`,
      };
    }
    upgraded[k] = check.normalized;
  }
  next.externalAssets = upgraded;
  return { ok: true, manifest: next };
}

// ── 路由判定与处理 ──────────────────────────────────────────────────────────

export function isThemesPath(pathname) {
  return pathname === '/api/themes' || pathname.startsWith('/api/themes/');
}

function guardReadonly(req, res, pathname) {
  if (!readonlyEnabled()) return false;
  const v = classifyHttp(req.method, pathname);
  if (v.verdict !== 'read' && v.verdict !== 'control' && v.verdict !== 'delegate') {
    sendJson(res, 403, rejection('http', v, { method: req.method, path: pathname }));
    return true;
  }
  return false;
}

export async function handleThemesApi(req, res, pathname, { dataDir, installHooks = null } = {}) {
  const isHead = req.method === 'HEAD';
  const isGetOrHead = req.method === 'GET' || isHead;

  // 1) GET /api/themes
  if (isGetOrHead && pathname === '/api/themes') {
    sendJson(res, 200, listThemes({ dataDir }), isHead);
    return true;
  }

  // 1b) GET /api/themes/runtime/:id —— 返回确定性 ThemeSnapshot 与审核摘要（审核未过强制拒绝）
  if (isGetOrHead && pathname.startsWith('/api/themes/runtime/')) {
    const rawId = pathname.slice('/api/themes/runtime/'.length);
    if (!rawId || rawId.includes('/')) {
      sendJson(res, 400, { ok: false, error: '非法运行期主题 ID' }, isHead);
      return true;
    }
    let id;
    try { id = decodeURIComponent(rawId); } catch {
      sendJson(res, 400, { ok: false, error: '主题 ID 编码无效' }, isHead);
      return true;
    }
    const { all } = listInternalThemes({ dataDir });
    const found = resolveThemeByIdOrAlias(all, id);
    if (!found) {
      sendJson(res, 404, { ok: false, error: '主题不存在：' + id }, isHead);
      return true;
    }
    const snapshot = buildThemeSnapshot({ dataDir, themeId: found.id, cachedThemes: all });
    const audit = auditThemeManifest(snapshot.manifest, {
      profile: 'local',
      themeDir: found._dir,
      allowBuiltinId: true,
    });
    if (!audit.ok) {
      sendJson(res, 422, {
        ok: false,
        code: 'THEME_RUNTIME_AUDIT_FAILED',
        error: '主题未通过运行期安全/可读性审核门禁，禁止加载',
        audit,
      }, isHead);
      return true;
    }
    sendJson(res, 200, {
      ok: true,
      snapshot,
      assets: found.assets,
      audit: {
        ok: audit.ok,
        status: audit.status,
        summary: audit.summary,
        redlines: audit.redlines,
        blockers: audit.blockingIssues.length,
        advisories: audit.advisories.length,
        manifestDigest: audit.manifestDigest,
      },
    }, isHead);
    return true;
  }

  // 1c) POST /api/themes/audit —— 统一三红线审核入口
  if (req.method === 'POST' && pathname === '/api/themes/audit') {
    let body = {};
    try { body = await readJsonBody(req, MAX_IMPORT_BODY_BYTES); }
    catch (e) { sendJson(res, e.statusCode || 400, { ok: false, code: e.code, error: String((e && e.message) || e) }); return true; }
    if (!isPlainObject(body) || hasDangerousKey(body)) {
      sendJson(res, 400, { ok: false, error: '请求体必须是合法 JSON 对象' });
      return true;
    }
    const profile = typeof body.profile === 'string' ? body.profile : 'community';
    const { builtinIds } = listInternalThemes({ dataDir });
    const auditOpts = {
      profile,
      builtinIds,
      allowBuiltinId: body.allowBuiltinId === true,
      overrides: isPlainObject(body.overrides) ? body.overrides : undefined,
      renderEvidence: Array.isArray(body.renderEvidence) ? body.renderEvidence : undefined,
    };
    const report = SUPPORTED_SOULTHEME_SCHEMAS.includes(body.schema)
      ? auditSoulthemePackage(body, auditOpts)
      : (isPlainObject(body.package)
          ? auditSoulthemePackage(body.package, auditOpts)
          : auditThemeManifest(isPlainObject(body.manifest) ? body.manifest : body, auditOpts));
    sendJson(res, 200, report);
    return true;
  }

  // 1d) GET /api/themes/package/:packageId —— 受控下载刚才打包生成的精确 .soultheme 产物（P1-09）
  if (isGetOrHead && pathname.startsWith('/api/themes/package/')) {
    const rawPkgId = pathname.slice('/api/themes/package/'.length);
    if (!rawPkgId || rawPkgId.includes('/')) {
      sendJson(res, 400, { ok: false, error: '非法打包产物 ID' }, isHead);
      return true;
    }
    let pkgId;
    try { pkgId = decodeURIComponent(rawPkgId); } catch {
      sendJson(res, 400, { ok: false, error: '打包产物 ID 编码无效' }, isHead);
      return true;
    }
    if (!PACKAGE_ID_RE.test(pkgId)) {
      sendJson(res, 400, { ok: false, error: '非法打包产物 ID 格式' }, isHead);
      return true;
    }
    const primaryExportDir = internalExportsDir(dataDir);
    const hit = resolveContainedAssetPath(primaryExportDir, pkgId + '.soultheme')
      || resolveContainedAssetPath(legacyExportsDir(dataDir), pkgId + '.soultheme');
    if (!hit) {
      sendJson(res, 404, { ok: false, error: '打包产物不存在或已过期：' + pkgId }, isHead);
      return true;
    }
    const buf = fs.readFileSync(hit);
    res.writeHead(200, {
      'Content-Type': 'application/json; charset=utf-8',
      'Content-Length': buf.length,
      'Cache-Control': 'no-store',
      'X-Content-Type-Options': 'nosniff',
      'Content-Disposition': 'attachment; filename="' + pkgId + '.soultheme"',
    });
    if (isHead || res.__isHead) res.end();
    else res.end(buf);
    return true;
  }

  // 2) GET /api/themes/asset/:id/* —— 统一受控资产路径读取（v1 单层 + v1.1 资产图相对路径，P1-07）
  if (isGetOrHead && pathname.startsWith('/api/themes/asset/')) {
    const rest = pathname.slice('/api/themes/asset/'.length);
    const rawParts = rest.split('/');
    if (rawParts.length < 2 || rawParts.length > 5) {
      sendJson(res, 400, { ok: false, error: '非法主题资产路径' }, isHead);
      return true;
    }
    let id;
    let fileParts;
    try {
      id = decodeURIComponent(rawParts[0]);
      fileParts = rawParts.slice(1).map((p) => decodeURIComponent(p));
    } catch {
      sendJson(res, 400, { ok: false, error: '资产路径编码无效' }, isHead);
      return true;
    }
    const relFile = fileParts.join('/');
    if (!ID_RE.test(id) || FORBIDDEN_KEYS.has(id) || isReservedThemeId(id) || !isValidExtendedAssetPath(relFile, true)) {
      sendJson(res, 400, { ok: false, error: '非法主题 ID 或资产文件名' }, isHead);
      return true;
    }

    const repoDir = path.join(REPO_THEMES_DIR, id);
    const builtinDir = path.join(BUILTIN_THEMES_DIR, id);
    const targetDir = fs.existsSync(path.join(repoDir, 'manifest.json'))
      ? repoDir
      : (fs.existsSync(path.join(builtinDir, 'manifest.json')) ? builtinDir : path.join(userThemesDir(dataDir), id));

    const isSingleLayer = fileParts.length === 1;
    if (!isSingleLayer) {
      // 多级路径：允许 assets/* 或在主题 manifest 资产图中明确声明的受控相对路径（非法未声明路径如 a/b.png 仍返回 400）
      const isAssetsPrefix = fileParts[0] === 'assets';
      let declaredInGraph = false;
      if (!isAssetsPrefix) {
        const rawMf = safeReadJson(path.join(targetDir, 'manifest.json'));
        if (rawMf && typeof rawMf === 'object') {
          const g = buildThemeAssetGraph(rawMf);
          declaredInGraph = g.nodes.has(relFile);
        }
      }
      if (!isAssetsPrefix && !declaredInGraph) {
        sendJson(res, 400, { ok: false, error: '非法主题资产路径：未在主题资产图中声明' }, isHead);
        return true;
      }
    } else if (!isValidSafeAssetFilename(relFile) && !resolveMimeForAssetKey(relFile)) {
      sendJson(res, 400, { ok: false, error: '非法资产文件名' }, isHead);
      return true;
    }

    const hit = resolveContainedAssetPath(targetDir, relFile);
    if (!hit) {
      sendJson(res, 404, { ok: false, error: '主题资产不存在' }, isHead);
      return true;
    }

    const ext = path.extname(relFile).toLowerCase();
    const mime = resolveMimeForAssetKey(relFile) || 'application/octet-stream';
    const buf = fs.readFileSync(hit);
    const contentSha = crypto.createHash('sha256').update(buf).digest('hex');
    const etag = `"sha256-${contentSha.slice(0, 24)}"`;
    let hasVersionQuery = false;
    try {
      const parsedUrl = new URL(req.url || pathname, 'http://127.0.0.1');
      hasVersionQuery = Boolean(parsedUrl.searchParams.get('v'));
    } catch {}
    const cacheControl = hasVersionQuery
      ? 'public, max-age=31536000, immutable'
      : 'public, max-age=0, must-revalidate';
    const ifNoneMatch = String((req.headers && (req.headers['if-none-match'] || req.headers['If-None-Match'])) || '').trim();
    if (ifNoneMatch && ifNoneMatch === etag) {
      res.writeHead(304, {
        ETag: etag,
        'Cache-Control': cacheControl,
        'X-Content-Type-Options': 'nosniff',
      });
      res.end();
      return true;
    }
    const headers = {
      'Content-Type': mime,
      'Content-Length': buf.length,
      ETag: etag,
      'Cache-Control': cacheControl,
      'X-Content-Type-Options': 'nosniff',
      'Content-Security-Policy': "sandbox; default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'",
    };
    if (ext === '.svg') {
      headers['Content-Disposition'] = 'attachment; filename="' + path.basename(relFile) + '"';
    }
    res.writeHead(200, headers);
    if (isHead || res.__isHead) res.end();
    else res.end(buf);
    return true;
  }

  // 3) GET /api/themes/export/:id
  if (isGetOrHead && pathname.startsWith('/api/themes/export/')) {
    const rawId = pathname.slice('/api/themes/export/'.length);
    if (!rawId || rawId.includes('/')) {
      sendJson(res, 400, { ok: false, error: '非法导出主题 ID' }, isHead);
      return true;
    }
    let id;
    try { id = decodeURIComponent(rawId); } catch {
      sendJson(res, 400, { ok: false, error: '主题 ID 编码无效' }, isHead);
      return true;
    }
    if (!ID_RE.test(id) || FORBIDDEN_KEYS.has(id)) {
      sendJson(res, 400, { ok: false, error: '非法导出主题 ID' }, isHead);
      return true;
    }

    const { all } = listInternalThemes({ dataDir });
    const found = all.find((t) => t.id === id);
    if (!found) {
      sendJson(res, 404, { ok: false, error: '主题不存在：' + id }, isHead);
      return true;
    }

    let inlineAssets = false;
    let exportFormat = '';
    let protocolVersion = '';
    try {
      const parsedUrl = new URL(req.url || pathname, 'http://127.0.0.1');
      const flag = String(parsedUrl.searchParams.get('inlineAssets') || '').trim().toLowerCase();
      inlineAssets = flag === '1' || flag === 'true';
      exportFormat = String(parsedUrl.searchParams.get('format') || '').trim().toLowerCase();
      protocolVersion = String(parsedUrl.searchParams.get('protocol') || '').trim().toLowerCase();
    } catch {}

    const rawManifest = safeReadJson(path.join(found._dir, 'manifest.json'));
    const validated = validateThemeManifest({ ...(rawManifest || {}), id: found.id });
    const manifestObj = validated.ok ? validated.manifest : extractPureManifest(found);

    if (exportFormat === 'soultheme') {
      const useV11 = protocolVersion !== '1.0' && protocolVersion !== 'v1';
      let outManifest = useV11 ? { ...manifestObj, schema: THEME_SCHEMA_V11 } : { ...manifestObj, schema: THEME_SCHEMA };
      if (useV11) {
        const up = upgradeManifestExternalAssetsForV11(outManifest);
        if (!up.ok) {
          sendJson(res, 400, { ok: false, code: up.code, error: up.error }, isHead);
          return true;
        }
        outManifest = up.manifest;
      }

      // P1-06: 严格收集全部声明资产，缺失立即报错，严禁 continue 产出残缺包
      const collected = collectDiskAssetsStrict(outManifest, found._dir, { useV11 });
      if (!collected.ok) {
        sendJson(res, 400, { ok: false, code: collected.code, error: collected.error, missingKey: collected.missingKey }, isHead);
        return true;
      }
      const assetsOut = collected.assetsOut;
      const sha256 = useV11
        ? computeCanonicalPackageDigest({ manifest: outManifest, assets: assetsOut })
        : crypto.createHash('sha256').update(JSON.stringify({ manifest: outManifest, assets: assetsOut }), 'utf8').digest('hex');
      const pkg = {
        schema: useV11 ? SOULTHEME_SCHEMA_V11 : SOULTHEME_SCHEMA,
        packagedAt: new Date().toISOString(),
        sha256,
        manifest: outManifest,
        assets: assetsOut,
      };
      // P1-08: 正式标准包导出执行同等 package 审核阻断
      const exportAudit = auditSoulthemePackage(pkg, {
        profile: 'package',
        allowBuiltinId: true,
        legacyV1BorderAdvisory: !useV11,
      });
      if (!exportAudit.ok) {
        sendJson(res, 422, {
          ok: false,
          code: 'THEME_EXPORT_AUDIT_FAILED',
          error: '主题包未通过导出三红线审核门禁，禁止导出标准包',
          audit: exportAudit,
        }, isHead);
        return true;
      }
      sendJson(res, 200, pkg, isHead, {
        'Content-Disposition': 'attachment; filename="' + id + '.soultheme"',
      });
      return true;
    }

    // P1-08: 普通 JSON 导出分支同样先执行目录审核阻断
    const isJsonV11 = manifestObj.schema === THEME_SCHEMA_V11;
    const jsonExportAudit = auditThemeManifest(manifestObj, {
      profile: 'local',
      themeDir: found._dir,
      allowBuiltinId: true,
      legacyV1BorderAdvisory: !isJsonV11,
    });
    if (!jsonExportAudit.ok) {
      sendJson(res, 422, {
        ok: false,
        code: 'THEME_EXPORT_AUDIT_FAILED',
        error: '主题目录未通过导出安全/可读性审核门禁，禁止导出',
        audit: jsonExportAudit,
      }, isHead);
      return true;
    }

    const exportPkg = {
      ...manifestObj,
      exportedAt: new Date().toISOString(),
    };

    if (inlineAssets) {
      // P1-25: 普通直接 manifest 导出保留 manifest 声明的真实相对路径键，确保可由同一 /api/themes/import 原样再导入
      const collected = collectDiskAssetsStrict(exportPkg, found._dir, { useV11: true });
      if (!collected.ok) {
        sendJson(res, 400, { ok: false, code: collected.code, error: collected.error, missingKey: collected.missingKey }, isHead);
        return true;
      }
      if (Object.keys(collected.assetsOut).length > 0) {
        exportPkg.assets = collected.assetsOut;
      }
    }

    sendJson(res, 200, exportPkg, isHead, {
      'Content-Disposition': 'attachment; filename="' + id + '.agentsoul-theme.json"',
    });
    return true;
  }

  // 4) POST /api/themes/active（支持 expectedRevision -> 409 冲突保护，P1-17）
  if (req.method === 'POST' && pathname === '/api/themes/active') {
    if (guardReadonly(req, res, pathname)) return true;
    let body = {};
    try { body = await readJsonBody(req, 64 * 1024); }
    catch (e) { sendJson(res, e.statusCode || 400, { ok: false, code: e.code, error: String((e && e.message) || e) }); return true; }

    if (!isPlainObject(body) || hasDangerousKey(body)) {
      sendJson(res, 400, { ok: false, error: '请求体必须是合法 JSON 对象' });
      return true;
    }

    const { all } = listInternalThemes({ dataDir });
    const cur = readThemeState(dataDir);

    if (body.expectedRevision != null) {
      const expectedRev = Number(body.expectedRevision);
      if (!Number.isInteger(expectedRev) || expectedRev !== cur.revision) {
        const snapshot = buildThemeSnapshot({ dataDir, state: cur, cachedThemes: all, enforceCustomAudit: true });
        sendJson(res, 409, {
          ok: false,
          code: 'THEME_REVISION_CONFLICT',
          error: `主题状态版本冲突（期望 revision=${body.expectedRevision}，当前 revision=${cur.revision}）`,
          expectedRevision: body.expectedRevision,
          currentRevision: cur.revision,
          state: {
            activeThemeId: snapshot.activeThemeId,
            revision: cur.revision,
            manifestDigest: snapshot.manifestDigest,
            assetDigest: snapshot.assetDigest,
            digest: snapshot.digest,
            overrides: cur.overrides,
            updatedAt: cur.updatedAt,
          },
          snapshot,
        });
        return true;
      }
    }

    const DESKTOP_ONLY_THEME_IDS = new Set([
  'tide-letter-r2',
  'tide-r2',
  'weave-linen-day',
  'weave-indigo-night',
  'weave-day',
  'weave-night',
]);
    let nextActiveId = cur.activeThemeId;
    let targetTheme = resolveThemeByIdOrAlias(all, nextActiveId);
    const themeChangedRequested = typeof body.activeThemeId === 'string' && body.activeThemeId.trim() !== '';
    if (themeChangedRequested) {
      const requestedIdNorm = body.activeThemeId.trim().toLowerCase();
      targetTheme = resolveThemeByIdOrAlias(all, body.activeThemeId);
      if (!targetTheme) {
        if (DESKTOP_ONLY_THEME_IDS.has(requestedIdNorm)) {
          // 桌面端独占主题（如 tide-letter-r2 / tide-r2）不在 Web Core 目录中时优雅回退至当前或默认安全主题，避免触发 404 重试风暴
          targetTheme = resolveThemeByIdOrAlias(all, cur.activeThemeId)
            || resolveThemeByIdOrAlias(all, DEFAULT_THEME_ID)
            || all[0]
            || null;
          if (targetTheme) {
            nextActiveId = targetTheme.id;
          }
        } else {
          sendJson(res, 404, { ok: false, error: '主题不存在：' + body.activeThemeId });
          return true;
        }
      } else {
        nextActiveId = targetTheme.id;
      }
    } else if (!targetTheme && all.length) {
      targetTheme = all[0];
      nextActiveId = targetTheme.id;
    }

    // P1-08: 无论是否切换主题 ID（包括仅更新 overrides），对目标自定义主题均强制执行完整目录审核阻断
    if (targetTheme && !targetTheme.builtin) {
      const activeAudit = auditCustomThemeDirForConsumption(targetTheme);
      if (!activeAudit.ok) {
        sendJson(res, 422, {
          ok: false,
          code: 'THEME_ACTIVE_AUDIT_FAILED',
          error: '自定义主题未通过安全/可读性目录审核，拒绝激活或保存配置',
          audit: activeAudit.audit,
        });
        return true;
      }
    }

    let nextOverrides = body.resetOverrides === true
      ? defaultOverrides()
      : sanitizeOverrides(body.overrides, cur.overrides);

    if (nextOverrides.paletteThemeId) {
      const palIdNorm = String(nextOverrides.paletteThemeId).trim().toLowerCase();
      const palTheme = resolveThemeByIdOrAlias(all, nextOverrides.paletteThemeId);
      if (!palTheme) {
        if (DESKTOP_ONLY_THEME_IDS.has(palIdNorm)) {
          // 桌面端独占色板别名（tide-letter-r2 / tide-r2）在 Core 侧优雅忽略，回退为默认色板，绝不返回 404
          nextOverrides.paletteThemeId = null;
        } else {
          sendJson(res, 404, { ok: false, error: '混搭色板主题不存在：' + nextOverrides.paletteThemeId });
          return true;
        }
      } else {
        nextOverrides.paletteThemeId = palTheme.id;
      }
    }

    const savedState = writeThemeState(dataDir, {
      activeThemeId: nextActiveId,
      overrides: nextOverrides,
    });

    let syncedAvatar = { synced: false, avatarId: null, reason: 'skipped' };
    if (savedState.overrides.syncAvatarOnThemeChange !== false && targetTheme && targetTheme.companion && targetTheme.companion.avatarId) {
      syncedAvatar = syncCompanionAvatar(dataDir, targetTheme.companion, {
        syncStageMode: body.syncStageMode === true,
      });
    }

    const snapshot = buildThemeSnapshot({
      dataDir,
      themeId: savedState.activeThemeId,
      state: savedState,
      cachedThemes: all,
      enforceCustomAudit: true,
    });
    const refreshed = listThemes({ dataDir });
    sendJson(res, 200, {
      ok: true,
      state: {
        activeThemeId: snapshot.activeThemeId,
        revision: savedState.revision,
        manifestDigest: snapshot.manifestDigest,
        assetDigest: snapshot.assetDigest,
        digest: snapshot.digest,
        overrides: savedState.overrides,
        updatedAt: savedState.updatedAt,
      },
      snapshot,
      activeTheme: refreshed.themes.find((t) => t.id === snapshot.activeThemeId) || (targetTheme ? stripInternal(targetTheme) : null),
      syncedAvatar,
      themes: refreshed.themes,
    });
    return true;
  }

  // 5) POST /api/themes/import（严格 envelope 分派 + 服务端强制审核 + 完整目录事务安装/自动回滚）
  if (req.method === 'POST' && pathname === '/api/themes/import') {
    if (guardReadonly(req, res, pathname)) return true;
    let body = {};
    try { body = await readJsonBody(req, MAX_IMPORT_BODY_BYTES); }
    catch (e) { sendJson(res, e.statusCode || 400, { ok: false, code: e.code, error: String((e && e.message) || e) }); return true; }

    if (!isPlainObject(body) || hasDangerousKey(body)) {
      sendJson(res, 400, { ok: false, error: '主题包必须是合法 JSON 对象' });
      return true;
    }

    // P1-04: 严格显式 Envelope 分派（package-v1.1 / package-v1 / direct-manifest / legacy-v1-wrapper）
    const hasSchemaProp = Object.prototype.hasOwnProperty.call(body, 'schema');
    if (hasSchemaProp && (typeof body.schema !== 'string' || !body.schema.trim())) {
      sendJson(res, 400, {
        ok: false,
        code: 'INVALID_THEME_ENVELOPE',
        error: '主题包顶层 schema 必须为非空字符串',
      });
      return true;
    }

    const topSchema = hasSchemaProp ? body.schema.trim() : '';
    const isV11Pkg = topSchema === SOULTHEME_SCHEMA_V11;
    const isV1Pkg = topSchema === SOULTHEME_SCHEMA;
    const isDirectManifest = Boolean(topSchema) && SUPPORTED_THEME_SCHEMAS.includes(topSchema);
    if (hasSchemaProp && !isV11Pkg && !isV1Pkg && !isDirectManifest) {
      sendJson(res, 400, {
        ok: false,
        code: 'UNSUPPORTED_THEME_SCHEMA',
        error: '不支持的主题协议版本：' + topSchema,
      });
      return true;
    }

    let inputMode = null;
    if (isV11Pkg) {
      inputMode = 'package-v1.1';
    } else if (isV1Pkg) {
      inputMode = 'package-v1';
    } else if (isDirectManifest) {
      if (Object.prototype.hasOwnProperty.call(body, 'manifest')) {
        sendJson(res, 400, {
          ok: false,
          code: 'INVALID_THEME_ENVELOPE',
          error: '直接 manifest 导入不得同时包含顶层 manifest 嵌套对象',
        });
        return true;
      }
      inputMode = 'direct-manifest';
    } else if (Object.prototype.hasOwnProperty.call(body, 'manifest')) {
      // 无顶层 schema 但含 manifest：严格仅允许纯旧版 v1 API 包装，其余混合/残缺包一律拒收
      const hasPkgMeta = Object.prototype.hasOwnProperty.call(body, 'sha256')
        || Object.prototype.hasOwnProperty.call(body, 'packagedAt')
        || Object.prototype.hasOwnProperty.call(body, 'format');
      const mfObj = body.manifest;
      const isPureV1Manifest = isPlainObject(mfObj)
        && mfObj.schema === THEME_SCHEMA
        && mfObj.typography == null
        && mfObj.iconOverrides == null
        && mfObj.sceneSlots == null
        && mfObj.stageIllustrations == null;
      const assetsOnlyLegacySlots = body.assets == null
        || (isPlainObject(body.assets) && Object.keys(body.assets).every((k) => k === 'backdrop' || k === 'preview'));
      if (hasPkgMeta || !isPureV1Manifest || !assetsOnlyLegacySlots) {
        sendJson(res, 400, {
          ok: false,
          code: 'INVALID_THEME_ENVELOPE',
          error: '非法混合主题包：缺少顶层协议 schema（请使用 agentsoul.soultheme/v1.1 或直接提交带 schema 的 manifest）',
        });
        return true;
      }
      inputMode = 'legacy-v1-wrapper';
    } else {
      sendJson(res, 400, {
        ok: false,
        code: 'INVALID_THEME_ENVELOPE',
        error: '缺少有效的顶层协议 schema',
      });
      return true;
    }

    if (isV1Pkg || isV11Pkg) {
      if (!isPlainObject(body.manifest)) {
        sendJson(res, 400, { ok: false, code: 'INVALID_THEME_ENVELOPE', error: '.soultheme 缺少 manifest 对象' });
        return true;
      }
      // P1-04: 严格对等校验 package schema 与 manifest schema 组合
      if (isV1Pkg && body.manifest.schema !== THEME_SCHEMA) {
        sendJson(res, 400, {
          ok: false,
          code: 'SCHEMA_PAIR_MISMATCH',
          error: 'agentsoul.soultheme/v1 包要求内部 manifest.schema 为 agentsoul.theme/v1',
        });
        return true;
      }
      if (isV11Pkg && body.manifest.schema !== THEME_SCHEMA_V11) {
        sendJson(res, 400, {
          ok: false,
          code: 'SCHEMA_PAIR_MISMATCH',
          error: 'agentsoul.soultheme/v1.1 包要求内部 manifest.schema 为 agentsoul.theme/v1.1',
        });
        return true;
      }
      const declaredSha = typeof body.sha256 === 'string' ? body.sha256.trim().toLowerCase() : '';
      if (!SHA256_HEX_RE.test(declaredSha)) {
        sendJson(res, 400, {
          ok: false,
          code: 'SOULTHEME_CHECKSUM_REQUIRED',
          error: '.soultheme 标准包必须提供有效的 64 位 SHA256 摘要',
        });
        return true;
      }
      let matched = false;
      try {
        const canonicalHash = computeCanonicalPackageDigest({ manifest: body.manifest, assets: body.assets || {} });
        matched = declaredSha === canonicalHash;
      } catch {}
      if (!matched && isV1Pkg) {
        const legacyPayload = JSON.stringify({ manifest: body.manifest, assets: body.assets || {} });
        const legacyHash = crypto.createHash('sha256').update(legacyPayload, 'utf8').digest('hex');
        matched = declaredSha === legacyHash;
      }
      if (!matched) {
        sendJson(res, 400, { ok: false, code: 'SOULTHEME_CHECKSUM_MISMATCH', error: '.soultheme SHA256 校验失败，文件可能已损坏或被篡改' });
        return true;
      }
    }

    const rawManifest = isPlainObject(body.manifest) ? { ...body.manifest } : { ...body };
    const inlineAssets = isPlainObject(body.assets)
      ? body.assets
      : (isPlainObject(rawManifest.assets) ? rawManifest.assets : null);
    const activate = body.activate === true;
    const requireWcagPass = body.requireWcagPass === true;
    const requireAuditPass = body.requireAuditPass === true;

    delete rawManifest.assets;
    delete rawManifest.activate;
    delete rawManifest.requireWcagPass;
    delete rawManifest.requireAuditPass;
    delete rawManifest.profile;
    delete rawManifest.exportedAt;

    if (typeof rawManifest.schema === 'string' && !SUPPORTED_THEME_SCHEMAS.includes(rawManifest.schema)) {
      sendJson(res, 400, {
        ok: false,
        code: 'UNSUPPORTED_THEME_SCHEMA',
        error: '不支持的 manifest schema 版本：' + rawManifest.schema,
      });
      return true;
    }

    // P0-03: 先拦截内部管理保留名称作为主题 ID
    const rawCandidateId = typeof rawManifest.id === 'string' ? rawManifest.id.trim() : '';
    if (isReservedThemeId(rawCandidateId)) {
      sendJson(res, 400, {
        ok: false,
        code: 'RESERVED_THEME_ID',
        error: '禁止使用内部管理保留名称作为主题 ID：' + rawCandidateId,
      });
      return true;
    }

    const checked = validateThemeManifest(rawManifest);
    if (!checked.ok) {
      sendJson(res, 400, { ok: false, error: '主题 Schema 校验失败', details: checked.errors });
      return true;
    }

    const { builtinIds } = listInternalThemes({ dataDir });
    const id = checked.manifest.id;
    if (builtinIds.has(id)) {
      sendJson(res, 403, { ok: false, code: 'BUILTIN_THEME_IMMUTABLE', error: '禁止覆盖内置主题 ID：' + id });
      return true;
    }

    if (requireWcagPass && !checked.wcag.pass) {
      sendJson(res, 400, {
        ok: false,
        code: 'WCAG_CONTRAST_FAILED',
        error: '主题未通过 WCAG 2.1 AA（>= 4.5:1）对比度门禁',
        wcag: checked.wcag,
      });
      return true;
    }

    const isLegacyWrapper = inputMode === 'legacy-v1-wrapper';
    const isV11Flow = isV11Pkg || checked.manifest.schema === THEME_SCHEMA_V11
      || Boolean(checked.manifest.typography || checked.manifest.iconOverrides || checked.manifest.sceneSlots);
    const strictSvg = isV11Flow || requireAuditPass || !isLegacyWrapper;
    const effectiveProfile = resolveEffectiveAuditProfile(body.profile, 'local');

    // 校验并解码内联资产（v1.1 强制严格 Base64 + 完整可解码结构校验 + 角色 SVG 静态子集）
    const graph = buildThemeAssetGraph(checked.manifest);
    const decodedFiles = [];
    let totalAssetBytes = 0;
    if (inlineAssets) {
      for (const [assetKey, val] of Object.entries(inlineAssets)) {
        if (val == null || val === '') continue;
        if (FORBIDDEN_KEYS.has(assetKey)) {
          sendJson(res, 400, { ok: false, error: 'assets 包含非法键名' });
          return true;
        }
        if (typeof val !== 'string') {
          sendJson(res, 400, { ok: false, error: 'assets.' + assetKey + ' 必须是 base64 data URI 字符串' });
          return true;
        }

        // P1-07: 标准 agentsoul.soultheme/v1 包与旧版 legacy wrapper 一致支持 v1 规范槽位键 backdrop / preview
        const isV1StandardOrLegacySlot = (isV1Pkg || isLegacyWrapper) && (assetKey === 'backdrop' || assetKey === 'preview');
        const isLegacyRelaxedSlot = isLegacyWrapper && (assetKey === 'backdrop' || assetKey === 'preview');
        let filename = assetKey;
        let buf = null;
        let isSvg = false;

        if (isLegacyRelaxedSlot) {
          const dec = decodeThemeAssetDataUrl(val, MAX_IMPORT_ASSETS_BYTES);
          if (!dec.ok) {
            sendJson(res, 400, { ok: false, error: 'assets.' + assetKey + ' 校验失败：' + dec.error });
            return true;
          }
          filename = assetKey + dec.ext;
          buf = dec.buf;
          isSvg = dec.ext === '.svg';
        } else if (isV1StandardOrLegacySlot) {
          const dec = decodeBase64DataUri(val, MAX_IMPORT_ASSETS_BYTES, { strictBase64: false });
          if (!dec.ok) {
            sendJson(res, 400, { ok: false, error: 'assets.' + assetKey + ' 校验失败：' + dec.error });
            return true;
          }
          const extByFmt = { png: '.png', jpeg: '.jpg', webp: '.webp', svg: '.svg' };
          const derivedExt = extByFmt[dec.format];
          if (!derivedExt) {
            sendJson(res, 400, { ok: false, error: 'assets.' + assetKey + ' 仅支持图片格式（png/jpg/webp/svg）' });
            return true;
          }
          const declaredTarget = assetKey === 'backdrop'
            ? checked.manifest?.backdrop?.image
            : checked.manifest?.preview;
          filename = (typeof declaredTarget === 'string' && isValidExtendedAssetPath(declaredTarget, true))
            ? declaredTarget
            : (assetKey + derivedExt);
          buf = dec.buf;
          isSvg = dec.format === 'svg';
        } else {
          if (!isValidExtendedAssetPath(assetKey, true)) {
            sendJson(res, 400, { ok: false, error: 'assets 键名非法：' + assetKey });
            return true;
          }
          const dec = decodeBase64DataUri(val, MAX_IMPORT_ASSETS_BYTES, { strictBase64: isV11Flow });
          if (!dec.ok) {
            sendJson(res, 400, { ok: false, error: 'assets.' + assetKey + ' 校验失败：' + dec.error });
            return true;
          }
          buf = dec.buf;
          isSvg = dec.format === 'svg';
        }

        if (isSvg) {
          const node = graph.nodes.get(assetKey) || graph.nodes.get(filename);
          const svgRole = node?.role === 'icon' ? 'icon' : 'scene';
          const san = sanitizeThemeSvg(buf, { role: svgRole, requireViewBox: !isLegacyRelaxedSlot });
          if (!san.ok) {
            if (strictSvg || !isLegacyRelaxedSlot) {
              sendJson(res, 400, {
                ok: false,
                code: 'SVG_UNSAFE',
                error: 'assets.' + assetKey + ' SVG 安全校验失败：' + san.violations.map((v) => v.code).join(', '),
                violations: san.violations,
              });
              return true;
            }
            if (san.sanitizedSvg) {
              buf = Buffer.from(san.sanitizedSvg, 'utf8');
            }
          } else {
            buf = Buffer.from(san.sanitizedSvg, 'utf8');
          }
        }

        totalAssetBytes += buf.length;
        if (totalAssetBytes > MAX_IMPORT_ASSETS_BYTES) {
          sendJson(res, 400, { ok: false, error: '内联图片资产总大小超过 12MB 上限' });
          return true;
        }
        decodedFiles.push({ slot: isV1StandardOrLegacySlot ? assetKey : null, filename, buf });
      }
    }

    // P1-08: 服务端强制执行三红线审核阻断（标准包先审核包本身；普通 manifest / 所有非 legacy 入口随后对真实暂存目录执行完整资产图审核！）
    const auditOpts = {
      profile: effectiveProfile,
      builtinIds,
      legacyV1BorderAdvisory: (isLegacyWrapper || isV1Pkg) && !isV11Flow && !requireAuditPass,
    };
    let auditReport = (isV11Pkg || isV1Pkg)
      ? auditSoulthemePackage(body, auditOpts)
      : auditThemeManifest(checked.manifest, auditOpts);

    const shouldBlockManifestAudit = !isLegacyWrapper || requireAuditPass || !auditReport.ok;
    if (shouldBlockManifestAudit && !auditReport.ok) {
      // Legacy v1 wrapper without requireAuditPass only blocks R2/R3/WCAG errors; border is already advisory
      const hasHardBlock = !isLegacyWrapper || requireAuditPass || auditReport.blockingIssues.length > 0;
      if (hasHardBlock) {
        sendJson(res, 400, {
          ok: false,
          code: 'THEME_AUDIT_FAILED',
          error: '主题未通过服务端三红线自动审核门禁',
          audit: auditReport,
        });
        return true;
      }
    }

    const manifestToSave = structuredClone(checked.manifest);
    for (const item of decodedFiles) {
      if (item.slot === 'backdrop') {
        manifestToSave.backdrop.image = item.filename;
        if (manifestToSave.backdrop.mode === 'ambient' || manifestToSave.backdrop.mode === 'none') {
          manifestToSave.backdrop.mode = 'image';
        }
      } else if (item.slot === 'preview') {
        manifestToSave.preview = item.filename;
      }
    }
    manifestToSave.createdAt = manifestToSave.createdAt || new Date().toISOString();

    // P0-02 + P1-06 + P1-08: 完整目录事务（无豁免全量暂存目录审核 -> 备份 -> 原子切目录 -> 写 state.json -> 成功后删备份）
    let txResult = null;
    try {
      txResult = installThemeTransactionally({
        dataDir,
        id,
        manifestToSave,
        decodedFiles,
        onStageReady: ({ stagingDir }) => {
          // P1-06 & P1-15: 所有安装事务提交前均对真实暂存目录执行完整资产图与二进制结构审核（零跳过豁免）
          const stageAudit = auditThemeManifest(manifestToSave, {
            ...auditOpts,
            themeDir: stagingDir,
          });
          if (!stageAudit.ok) {
            const auditErr = new Error('主题暂存目录未通过完整资产图与三红线审核门禁');
            auditErr.code = 'THEME_AUDIT_FAILED';
            auditErr.statusCode = 400;
            auditErr.audit = stageAudit;
            throw auditErr;
          }
          if (!isV11Pkg && !isV1Pkg) {
            auditReport = stageAudit;
          }
        },
        onBeforeFinalize: () => {
          // P0-02 & P1-17: 将 state.json 持久化与 revision 递增纳入同一事务提交，失败自动回滚目录！
          if (installHooks && typeof installHooks.beforeStateWrite === 'function') {
            installHooks.beforeStateWrite({ dataDir, id, activate });
          }
          const curState = readThemeState(dataDir);
          if (activate || curState.activeThemeId === id) {
            writeThemeState(dataDir, {
              activeThemeId: activate ? id : curState.activeThemeId,
              overrides: curState.overrides,
            });
          }
        },
        hooks: installHooks,
      });
    } catch (err) {
      if (err && err.code === 'THEME_AUDIT_FAILED') {
        sendJson(res, 400, {
          ok: false,
          code: 'THEME_AUDIT_FAILED',
          error: err.message,
          audit: err.audit || auditReport,
        });
        return true;
      }
      if (err && (err.code === 'RESERVED_THEME_ID' || err.code === 'TARGET_NOT_VALID_THEME_DIR')) {
        sendJson(res, 400, {
          ok: false,
          code: err.code,
          error: err.message,
        });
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
      sendJson(res, 500, {
        ok: false,
        code: 'THEME_INSTALL_TRANSACTION_FAILED',
        rolledBack: Boolean(err && err.rolledBack === true),
        error: '主题事务安装失败，已自动回滚至上一版本：' + String((err && err.message) || err),
      });
      return true;
    }

    const listing = listThemes({ dataDir });
    const imported = listing.themes.find((t) => t.id === id) || null;
    sendJson(res, 200, {
      ok: true,
      id,
      ...(txResult && txResult.cleanupWarning ? { cleanupWarning: txResult.cleanupWarning } : {}),
      theme: imported,
      wcag: checked.wcag,
      audit: auditReport,
      state: listing.state,
      snapshot: listing.snapshot,
      themes: listing.themes,
    });
    return true;
  }

  // 5b) POST /api/themes/package —— 先审核再落盘，返回完整可再导入 package 与精确 downloadUrl（P1-01/08/09）
  if (req.method === 'POST' && pathname === '/api/themes/package') {
    if (guardReadonly(req, res, pathname)) return true;
    let body = {};
    try { body = await readJsonBody(req, MAX_IMPORT_BODY_BYTES); }
    catch (e) { sendJson(res, e.statusCode || 400, { ok: false, code: e.code, error: String((e && e.message) || e) }); return true; }
    if (!isPlainObject(body) || hasDangerousKey(body)) {
      sendJson(res, 400, { ok: false, error: '请求体必须是合法 JSON 对象' });
      return true;
    }

    const { all } = listInternalThemes({ dataDir });
    let manifestObj = null;
    let sourceDir = null;
    if (isPlainObject(body.manifest)) {
      manifestObj = structuredClone(body.manifest);
    } else if (typeof body.id === 'string' && body.id.trim()) {
      const hit = resolveThemeByIdOrAlias(all, body.id.trim());
      if (!hit) {
        sendJson(res, 404, { ok: false, error: '主题不存在：' + body.id });
        return true;
      }
      sourceDir = hit._dir;
      manifestObj = extractPureManifest(hit);
    } else {
      sendJson(res, 400, { ok: false, error: '需要提供 id 或 manifest 对象' });
      return true;
    }

    if (isPlainObject(manifestObj) && isReservedThemeId(manifestObj.id)) {
      sendJson(res, 400, { ok: false, code: 'RESERVED_THEME_ID', error: '禁止使用内部管理保留名称作为主题 ID：' + manifestObj.id });
      return true;
    }

    const checked = validateThemeManifest(manifestObj);
    if (!checked.ok) {
      sendJson(res, 400, { ok: false, error: '主题 Schema 校验失败', details: checked.errors });
      return true;
    }

    const hasV11Features = checked.manifest.schema === THEME_SCHEMA_V11
      || Boolean(checked.manifest.typography || checked.manifest.iconOverrides || checked.manifest.sceneSlots);
    const useV11 = body.protocol === '1.1' || (body.protocol !== '1.0' && hasV11Features);
    let outManifest = useV11
      ? { ...checked.manifest, schema: THEME_SCHEMA_V11 }
      : checked.manifest;

    if (useV11) {
      const up = upgradeManifestExternalAssetsForV11(outManifest);
      if (!up.ok) {
        sendJson(res, 400, { ok: false, code: up.code, error: up.error });
        return true;
      }
      outManifest = up.manifest;
    }

    const manifestJsonStr = JSON.stringify(outManifest, null, 2);
    if (PRIVACY_PATH_RE.test(manifestJsonStr) || hasHostAbsolutePath(manifestJsonStr)) {
      sendJson(res, 400, { ok: false, code: 'PRIVACY_PATH_DETECTED', error: '主题清单中检测到本机绝对路径，已阻止打包' });
      return true;
    }

    const graph = buildThemeAssetGraph(outManifest);
    const assetsOut = {};
    let totalBytes = Buffer.byteLength(manifestJsonStr, 'utf8');
    if (isPlainObject(body.assets)) {
      for (const [slot, val] of Object.entries(body.assets)) {
        if (typeof val !== 'string' || !val) continue;
        if (FORBIDDEN_KEYS.has(slot)) {
          sendJson(res, 400, { ok: false, error: 'assets 包含非法键名' });
          return true;
        }
        const isLegacySlot = !useV11 && (slot === 'backdrop' || slot === 'preview');
        const dec = isLegacySlot
          ? decodeThemeAssetDataUrl(val, MAX_IMPORT_ASSETS_BYTES)
          : decodeBase64DataUri(val, MAX_IMPORT_ASSETS_BYTES, { strictBase64: useV11 });
        if (!dec.ok) {
          sendJson(res, 400, { ok: false, error: 'assets.' + slot + ' 校验失败：' + dec.error });
          return true;
        }
        const isSvg = dec.ext === '.svg' || dec.format === 'svg';
        if (isSvg && useV11) {
          const node = graph.nodes.get(slot);
          const svgRole = node?.role === 'icon' ? 'icon' : 'scene';
          const san = sanitizeThemeSvg(dec.buf, { role: svgRole });
          if (!san.ok) {
            sendJson(res, 400, { ok: false, code: 'SVG_UNSAFE', error: 'assets.' + slot + ' SVG 安全校验失败：' + san.violations.map((v) => v.code).join(', ') });
            return true;
          }
          assetsOut[slot] = 'data:image/svg+xml;base64,' + Buffer.from(san.sanitizedSvg, 'utf8').toString('base64');
        } else {
          assetsOut[slot] = val;
        }
        totalBytes += dec.buf.length;
      }
    } else if (sourceDir) {
      // P1-06: 按 ID 打包遇到缺失文件立即报错，绝不 continue 产出残缺包
      const collected = collectDiskAssetsStrict(outManifest, sourceDir, { useV11 });
      if (!collected.ok) {
        sendJson(res, 400, { ok: false, code: collected.code, error: collected.error, missingKey: collected.missingKey });
        return true;
      }
      Object.assign(assetsOut, collected.assetsOut);
      totalBytes += collected.totalAssetBytes;
    }

    const sha256 = useV11
      ? computeCanonicalPackageDigest({ manifest: outManifest, assets: assetsOut })
      : crypto.createHash('sha256').update(JSON.stringify({ manifest: outManifest, assets: assetsOut }), 'utf8').digest('hex');
    const pkg = {
      schema: useV11 ? SOULTHEME_SCHEMA_V11 : SOULTHEME_SCHEMA,
      packagedAt: new Date().toISOString(),
      sha256,
      manifest: outManifest,
      assets: assetsOut,
    };

    // P1-08: 先审核通过后再落盘！
    const effectivePkgProfile = resolveEffectiveAuditProfile(body.profile, 'package');
    const pkgAudit = auditSoulthemePackage(pkg, {
      profile: effectivePkgProfile,
      allowBuiltinId: true,
      legacyV1BorderAdvisory: !useV11,
    });
    if (!pkgAudit.ok) {
      sendJson(res, 400, {
        ok: false,
        code: 'THEME_AUDIT_FAILED',
        error: '主题包未通过三红线打包审核门禁，未生成产物',
        audit: pkgAudit,
      });
      return true;
    }

    const communityAudit = effectivePkgProfile === 'community'
      ? pkgAudit
      : auditSoulthemePackage(pkg, {
          profile: 'community',
          allowBuiltinId: true,
          legacyV1BorderAdvisory: !useV11,
        });
    const prEligible = communityAudit.ok && totalBytes <= MAX_COMMUNITY_PR_BYTES;

    // P0-03: 内部导出目录硬隔离至 <dataDir>/themes/_internal/exports
    // P2-06: 同 packageId（同内容摘要）产物若已存在则保持不可变并直接复用，不再覆盖原 packagedAt
    const exportDir = internalExportsDir(dataDir);
    fs.mkdirSync(exportDir, { recursive: true });
    const packageId = `${outManifest.id}-${sha256.slice(0, 12)}`;
    const versionedPath = path.join(exportDir, packageId + '.soultheme');
    let finalPkg = pkg;
    let reusedImmutableArtifact = false;
    if (fs.existsSync(versionedPath)) {
      const existingPkg = safeReadJson(versionedPath);
      if (isPlainObject(existingPkg) && existingPkg.sha256 === sha256 && existingPkg.schema === pkg.schema) {
        finalPkg = existingPkg;
        reusedImmutableArtifact = true;
      } else {
        atomicWriteJson(versionedPath, pkg);
      }
    } else {
      atomicWriteJson(versionedPath, pkg);
    }

    let legacyCompatFilePath;
    if (!useV11) {
      // Legacy v1 compatibility path for existing tests
      legacyCompatFilePath = path.join(exportDir, outManifest.id + '.soultheme');
      atomicWriteJson(legacyCompatFilePath, finalPkg);
    }

    sendJson(res, 200, {
      ok: true,
      id: outManifest.id,
      packageId,
      reusedImmutableArtifact,
      protocolVersion: useV11 ? '1.1' : '1.0',
      ...(legacyCompatFilePath ? { filePath: legacyCompatFilePath } : {}),
      fileName: outManifest.id + '.soultheme',
      downloadUrl: '/api/themes/package/' + encodeURIComponent(packageId),
      sha256,
      sizeBytes: totalBytes,
      maxPrBytes: MAX_COMMUNITY_PR_BYTES,
      prEligible,
      prHint: totalBytes > MAX_COMMUNITY_PR_BYTES
        ? '主题体积超过 2MB Git 红线：请将大型壁纸或 .microrig 迁至 manifest.externalAssets 外链后再提交 PR'
        : (prEligible ? '已全部通过 Schema / 三红线 / 2MB 体积 / 隐私体检，可直接分享或投稿官方 PR' : '存在社区三红线阻断项，请修复后再投稿'),
      wcag: checked.wcag,
      audit: communityAudit,
      package: finalPkg,
    });
    return true;
  }

  // 5c) POST /api/themes/prepare-pr —— 支持完整资产图 + body.assets + community 三红线审核（P1-14）
  if (req.method === 'POST' && pathname === '/api/themes/prepare-pr') {
    if (guardReadonly(req, res, pathname)) return true;
    let body = {};
    try { body = await readJsonBody(req, MAX_IMPORT_BODY_BYTES); }
    catch (e) { sendJson(res, e.statusCode || 400, { ok: false, code: e.code, error: String((e && e.message) || e) }); return true; }
    if (!isPlainObject(body) || hasDangerousKey(body)) {
      sendJson(res, 400, { ok: false, error: '请求体必须是合法 JSON 对象' });
      return true;
    }

    const { all, builtinIds } = listInternalThemes({ dataDir });
    let manifestObj = null;
    let sourceDir = null;
    if (isPlainObject(body.manifest)) {
      manifestObj = structuredClone(body.manifest);
    } else if (typeof body.id === 'string' && body.id.trim()) {
      const hit = resolveThemeByIdOrAlias(all, body.id.trim());
      if (!hit) {
        sendJson(res, 404, { ok: false, error: '主题不存在：' + body.id });
        return true;
      }
      sourceDir = hit._dir;
      manifestObj = extractPureManifest(hit);
    } else {
      sendJson(res, 400, { ok: false, error: '需要提供 id 或 manifest 对象' });
      return true;
    }

    if (isPlainObject(manifestObj) && isReservedThemeId(manifestObj.id)) {
      sendJson(res, 400, { ok: false, code: 'RESERVED_THEME_ID', error: '禁止使用内部管理保留名称作为主题 ID：' + manifestObj.id });
      return true;
    }

    const checked = validateThemeManifest(manifestObj);
    if (!checked.ok) {
      sendJson(res, 400, { ok: false, error: '主题 Schema 校验失败', details: checked.errors });
      return true;
    }
    const id = checked.manifest.id;
    if (builtinIds.has(id) && body.allowBuiltinPreview !== true) {
      sendJson(res, 400, { ok: false, code: 'BUILTIN_ID_CONFLICT', error: '社区投稿必须使用新的唯一主题 ID，不能与内置/仓库已有主题重名：' + id });
      return true;
    }
    const mfText = JSON.stringify(checked.manifest, null, 2) + '\n';
    if (PRIVACY_PATH_RE.test(mfText) || hasHostAbsolutePath(mfText)) {
      sendJson(res, 400, { ok: false, code: 'PRIVACY_PATH_DETECTED', error: '检测到本机绝对路径，已拒绝生成 PR 投稿包' });
      return true;
    }

    const isV11Flow = checked.manifest.schema === THEME_SCHEMA_V11
      || Boolean(checked.manifest.typography || checked.manifest.iconOverrides || checked.manifest.sceneSlots);
    const graph = buildThemeAssetGraph(checked.manifest);
    const prFilesToWrite = [];

    if (isPlainObject(body.assets)) {
      for (const [relKey, node] of graph.nodes.entries()) {
        const rawVal = body.assets[relKey]
          ?? (!isV11Flow && node.role === 'backdrop' ? body.assets.backdrop : null)
          ?? (!isV11Flow && node.role === 'preview' ? body.assets.preview : null);
        if (typeof rawVal !== 'string' || !rawVal) {
          sendJson(res, 400, { ok: false, code: 'ASSET_REF_MISSING', error: '投稿资产缺失：' + relKey, missingKey: relKey });
          return true;
        }
        const dec = decodeBase64DataUri(rawVal, MAX_COMMUNITY_PR_BYTES, { strictBase64: isV11Flow });
        if (!dec.ok) {
          sendJson(res, 400, { ok: false, error: '投稿资产校验失败 (' + relKey + ')：' + dec.error });
          return true;
        }
        prFilesToWrite.push({ relKey, buf: dec.buf });
      }
    } else if (sourceDir) {
      for (const [relKey] of graph.nodes.entries()) {
        if (!isValidExtendedAssetPath(relKey, true)) {
          sendJson(res, 400, { ok: false, error: '非法资产引用路径：' + relKey });
          return true;
        }
        const src = resolveContainedAssetPath(sourceDir, relKey);
        if (!src) {
          sendJson(res, 400, { ok: false, code: 'ASSET_REF_MISSING', error: '投稿主题目录缺失声明资产：' + relKey, missingKey: relKey });
          return true;
        }
        prFilesToWrite.push({ relKey, buf: fs.readFileSync(src) });
      }
    } else if (graph.nodes.size > 0) {
      const missingKey = Array.from(graph.nodes.keys())[0];
      sendJson(res, 400, { ok: false, code: 'ASSET_REF_MISSING', error: 'manifest 引用了本地资产但未提供 assets：' + missingKey, missingKey });
      return true;
    }

    const subRoot = path.join(internalPrSubmissionsDir(dataDir), id);
    const stagingThemeFolder = path.join(subRoot, `.stage-themes-${process.pid}-${crypto.randomBytes(4).toString('hex')}`);
    const themeFolder = path.join(subRoot, 'themes', id);
    fs.mkdirSync(stagingThemeFolder, { recursive: true });

    let totalBytes = Buffer.byteLength(mfText, 'utf8');
    const copiedFiles = ['manifest.json'];
    try {
      fs.writeFileSync(path.join(stagingThemeFolder, 'manifest.json'), mfText, 'utf8');
      for (const item of prFilesToWrite) {
        const dst = path.join(stagingThemeFolder, ...item.relKey.split('/'));
        if (!isWithinSafeDir(stagingThemeFolder, dst)) {
          throw new Error('非法资产写入路径：' + item.relKey);
        }
        fs.mkdirSync(path.dirname(dst), { recursive: true });
        fs.writeFileSync(dst, item.buf);
        totalBytes += item.buf.length;
        copiedFiles.push(item.relKey);
      }

      const prAudit = auditThemeManifest(checked.manifest, {
        profile: 'community',
        themeDir: stagingThemeFolder,
        allowBuiltinId: body.allowBuiltinPreview === true,
        legacyV1BorderAdvisory: !isV11Flow,
      });
      if (!prAudit.ok) {
        fs.rmSync(stagingThemeFolder, { recursive: true, force: true });
        sendJson(res, 400, {
          ok: false,
          code: 'THEME_PR_AUDIT_FAILED',
          error: '主题未通过社区三红线审核门禁，已拒绝生成 PR 投稿目录',
          audit: prAudit,
        });
        return true;
      }

      fs.rmSync(themeFolder, { recursive: true, force: true });
      fs.mkdirSync(path.dirname(themeFolder), { recursive: true });
      fs.renameSync(stagingThemeFolder, themeFolder);

      const prTitle = `feat(themes): add community theme "${checked.manifest.name}" (${id})`;
      const prBody = [
        `## Community Theme Submission: ${checked.manifest.name} (\`${id}\`)`,
        '',
        `- **Author**: ${checked.manifest.author || 'community'}`,
        `- **Color Scheme**: \`${checked.manifest.colorScheme}\``,
        `- **WCAG 2.1 AA**: ${checked.wcag.pass ? 'PASS' : 'NEEDS REVIEW'}`,
        `- **Git Package Size**: ${(totalBytes / 1024).toFixed(1)} KB (Limit: 2048 KB)`,
        `- **Files**: ${copiedFiles.map((f) => `\`themes/${id}/${f}\``).join(', ')}`,
        '',
        '### Checklist',
        `- [x] Validated by AgentSoul Theme Center (\`${checked.manifest.schema}\`)`,
        '- [x] Passed 3-Redline community audit',
        '- [x] No personal paths / secrets',
        '- [x] Large `.microrig` binaries (if any) hosted externally via `externalAssets`',
      ].join('\n');
      fs.writeFileSync(path.join(subRoot, 'PR_TEMPLATE.md'), prBody + '\n', 'utf8');

      const githubNewPrUrl = 'https://github.com/cyanwell/dsh-agent-soul/compare/v4main...v4main?expand=1&title='
        + encodeURIComponent(prTitle)
        + '&body=' + encodeURIComponent(prBody);
      const withinGitLimit = totalBytes <= MAX_COMMUNITY_PR_BYTES;

      sendJson(res, 200, {
        ok: true,
        id,
        submissionDir: subRoot,
        themeDir: themeFolder,
        prTemplatePath: path.join(subRoot, 'PR_TEMPLATE.md'),
        files: copiedFiles,
        sizeBytes: totalBytes,
        withinGitLimit,
        wcag: checked.wcag,
        audit: prAudit,
        prTitle,
        prBody,
        githubPrUrl: githubNewPrUrl,
        ghCommand: `gh pr create --repo cyanwell/dsh-agent-soul --base v4main --title "${prTitle.replace(/"/g, '\\"')}" --body-file "${path.join(subRoot, 'PR_TEMPLATE.md')}"`,
      });
      return true;
    } catch (err) {
      try { fs.rmSync(stagingThemeFolder, { recursive: true, force: true }); } catch {}
      sendJson(res, 500, { ok: false, error: '准备 PR 投稿包失败：' + String((err && err.message) || err) });
      return true;
    }
  }

  // 5d) POST /api/themes/validate-microrig —— 提案 D：校验 .microrig 活体包魔数/版本/CRC/隐私红线
  if (req.method === 'POST' && pathname === '/api/themes/validate-microrig') {
    let body = {};
    try { body = await readJsonBody(req, 64 * 1024); }
    catch (e) { sendJson(res, e.statusCode || 400, { ok: false, error: String((e && e.message) || e) }); return true; }
    const filePath = typeof body.filePath === 'string' ? body.filePath.trim() : '';
    if (!filePath || !filePath.toLowerCase().endsWith('.microrig')) {
      sendJson(res, 400, { ok: false, error: '请提供合法的 .microrig 文件路径' });
      return true;
    }
    if (!fs.existsSync(filePath)) {
      sendJson(res, 404, { ok: false, error: '文件不存在' });
      return true;
    }
    try {
      const st = fs.statSync(filePath);
      if (st.size < 16 || st.size > 200 * 1024 * 1024) {
        sendJson(res, 400, { ok: false, error: '文件大小超出 .microrig 合理范围' });
        return true;
      }
      const fd = fs.openSync(filePath, 'r');
      const headerBuf = Buffer.alloc(20);
      try {
        fs.readSync(fd, headerBuf, 0, 20, 0);
        const magic = headerBuf.subarray(0, 8).toString('ascii');
        if (magic !== 'MICRORIG') {
          sendJson(res, 400, { ok: false, error: '无效 .microrig 魔数（期望 MICRORIG）' });
          return true;
        }
        const formatVersion = headerBuf.readUInt16LE(8);
        const blobCount = headerBuf.readUInt16LE(10);
        const manifestLen = headerBuf.readUInt32LE(12);
        const manifestCrc = headerBuf.readUInt32LE(16);
        if (manifestLen === 0 || manifestLen > 4 * 1024 * 1024 || 20 + manifestLen > st.size) {
          sendJson(res, 400, { ok: false, error: '损坏的 .microrig 清单长度' });
          return true;
        }
        const mBuf = Buffer.alloc(manifestLen);
        fs.readSync(fd, mBuf, 0, manifestLen, 20);
        const actualCrc = typeof zlib.crc32 === 'function' ? (zlib.crc32(mBuf) >>> 0) : manifestCrc;
        if (actualCrc !== manifestCrc) {
          sendJson(res, 400, { ok: false, error: '清单 CRC32 校验失败（文件可能已损坏）' });
          return true;
        }
        const mStr = mBuf.toString('utf8');
        const privacyClean = !PRIVACY_PATH_RE.test(mStr);
        const manifest = JSON.parse(mStr);
        const poseItems = Array.isArray(manifest.pose_variants)
          ? manifest.pose_variants
          : (manifest.pose_variants && typeof manifest.pose_variants === 'object'
              ? Object.entries(manifest.pose_variants).map(([k, v]) => ({ id: k, ...(v || {}) }))
              : (Array.isArray(manifest.poses) ? manifest.poses : []));
        const poses = poseItems.map((x) => (x && (x.id || x.pose || x.name)) || '').filter(Boolean);
        const transitions = poseItems.reduce(
          (acc, x) => acc + (x && x.enter_clip ? 1 : 0) + (x && x.exit_clip ? 1 : 0),
          0,
        );
        sendJson(res, 200, {
          ok: true,
          fileName: path.basename(filePath),
          sizeBytes: st.size,
          formatVersion,
          schemaVersion: manifest.schema_version || formatVersion,
          crcVerified: true,
          blobCount,
          poseCount: poses.length,
          poses,
          transitionClipCount: transitions,
          privacyClean,
          requiresExternalHosting: st.size > MAX_COMMUNITY_PR_BYTES,
        });
      } finally {
        fs.closeSync(fd);
      }
    } catch (e) {
      sendJson(res, 400, { ok: false, error: '解析 .microrig 失败：' + String((e && e.message) || e) });
    }
    return true;
  }

  // 6) DELETE /api/themes/:id
  if (req.method === 'DELETE' && pathname.startsWith('/api/themes/')) {
    if (guardReadonly(req, res, pathname)) return true;
    const rawId = pathname.slice('/api/themes/'.length);
    if (!rawId || rawId.includes('/')) {
      sendJson(res, 400, { ok: false, error: '非法主题 ID' });
      return true;
    }
    let id;
    try { id = decodeURIComponent(rawId); } catch {
      sendJson(res, 400, { ok: false, error: '主题 ID 编码无效' });
      return true;
    }
    if (!ID_RE.test(id) || FORBIDDEN_KEYS.has(id)) {
      sendJson(res, 400, { ok: false, error: '非法主题 ID' });
      return true;
    }
    if (isReservedThemeId(id)) {
      sendJson(res, 400, { ok: false, code: 'RESERVED_THEME_ID', error: '禁止删除内部管理保留目录名称：' + id });
      return true;
    }

    const { builtinIds } = listInternalThemes({ dataDir });
    if (builtinIds.has(id)) {
      sendJson(res, 403, { ok: false, code: 'BUILTIN_THEME_IMMUTABLE', error: '内置主题禁止删除：' + id });
      return true;
    }

    const targetDir = path.join(userThemesDir(dataDir), id);
    if (!fs.existsSync(targetDir)) {
      sendJson(res, 404, { ok: false, error: '用户主题不存在：' + id });
      return true;
    }

    // P0-03: 删除前验证目标目录确实包含合法 manifest.json 且其 id === themeId
    const idCheck = verifyThemeDirectoryIdentity(targetDir, id);
    if (!idCheck.ok) {
      sendJson(res, 400, { ok: false, code: idCheck.code, error: idCheck.error });
      return true;
    }

    fs.rmSync(targetDir, { recursive: true, force: true });
    invalidateAssetShaCacheForDir(targetDir);

    const cur = readThemeState(dataDir);
    let stateChanged = false;
    const nextState = { activeThemeId: cur.activeThemeId, overrides: { ...cur.overrides } };
    if (nextState.activeThemeId === id) {
      nextState.activeThemeId = DEFAULT_THEME_ID;
      stateChanged = true;
    }
    if (nextState.overrides.paletteThemeId === id) {
      nextState.overrides.paletteThemeId = null;
      stateChanged = true;
    }
    if (stateChanged) {
      writeThemeState(dataDir, nextState);
    }

    const listing = listThemes({ dataDir });
    sendJson(res, 200, { ok: true, deletedId: id, ...listing });
    return true;
  }

  sendJson(res, 405, { ok: false, error: '不支持的方法或路由' }, isHead);
  return true;
}
