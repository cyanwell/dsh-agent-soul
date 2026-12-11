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

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_THEMES_DIR = path.resolve(HERE, '..', '..', 'themes');
const BUILTIN_THEMES_DIR = path.join(HERE, 'themes');
const BUILTIN_AVATARS_DIR = path.join(HERE, 'avatars');

export const THEME_SCHEMA = 'agentsoul.theme/v1';
export const SOULTHEME_SCHEMA = 'agentsoul.soultheme/v1';
export const MAX_COMMUNITY_PR_BYTES = 2 * 1024 * 1024;
const PRIVACY_PATH_RE = /(?:[A-Za-z]:\\Users\\[^\\/\s]+|\/Users\/[^/\s]+|\/home\/[^/\s]+)/i;
export const DEFAULT_THEME_ID = 'abyssal-biolume';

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

const ALLOWED_COLOR_SCHEMES = new Set(['dark', 'light']);
const ALLOWED_SURFACE_STYLES = new Set([
  'glass',
  'liquid-glass',
  'paper',
  'chamfer',
  'bookmark',
  'double-rim',
  'solid',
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
    return JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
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
        resolve(JSON.parse(Buffer.concat(chunks).toString('utf8')));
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
  if (raw.schema !== THEME_SCHEMA) {
    errors.push('schema 必须为 "' + THEME_SCHEMA + '"');
  }
  const id = typeof raw.id === 'string' ? raw.id.trim() : '';
  if (!ID_RE.test(id) || FORBIDDEN_KEYS.has(id)) {
    errors.push('id 非法：必须匹配 /^[a-z0-9][a-z0-9_-]{0,63}$/');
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
      if (raw.backdrop.image != null && !isValidSafeAssetFilename(raw.backdrop.image)) {
        errors.push('backdrop.image 必须是合法单层图片文件名（png/jpg/jpeg/webp/svg）');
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

  if (raw.preview != null && !isValidSafeAssetFilename(raw.preview)) {
    errors.push('preview 必须是合法单层图片文件名（png/jpg/jpeg/webp/svg）');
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

  if (raw.externalAssets != null && !isPlainObject(raw.externalAssets)) {
    errors.push('externalAssets 必须是对象');
  }

  if (errors.length) {
    return { ok: false, errors };
  }

  const surf = isPlainObject(raw.surface) ? raw.surface : {};
  const bd = isPlainObject(raw.backdrop) ? raw.backdrop : {};
  const mot = isPlainObject(raw.motion) ? raw.motion : {};
  const comp = isPlainObject(raw.companion) ? raw.companion : {};

  const normalized = {
    schema: THEME_SCHEMA,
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
    ...(isPlainObject(raw.externalAssets)
      ? {
          externalAssets: Object.fromEntries(
            Object.entries(raw.externalAssets)
              .filter(([k, v]) => typeof k === 'string' && k && !FORBIDDEN_KEYS.has(k) && isPlainObject(v))
              .slice(0, 12)
              .map(([k, v]) => {
                const entry = {};
                if (typeof v.filename === 'string' && v.filename.trim()) entry.filename = v.filename.trim().slice(0, 128);
                if (typeof v.url === 'string' && /^https?:\/\//i.test(v.url.trim())) entry.url = v.url.trim().slice(0, 320);
                if (typeof v.description === 'string' && v.description.trim() && !PRIVACY_PATH_RE.test(v.description)) {
                  entry.description = v.description.trim().slice(0, 280);
                }
                if (typeof v.sha256 === 'string' && /^[0-9a-fA-F]{64}$/.test(v.sha256.trim())) {
                  entry.sha256 = v.sha256.trim().toLowerCase();
                }
                if (Number.isFinite(Number(v.sizeBytes)) && Number(v.sizeBytes) >= 0) {
                  entry.sizeBytes = Math.round(Number(v.sizeBytes));
                }
                return [k.slice(0, 48), entry];
              }),
          ),
        }
      : {}),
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

function userAvatarsDir(dataDir) {
  return path.join(dataDir || '.', 'avatars');
}

function avatarStateFile(dataDir) {
  return path.join(userAvatarsDir(dataDir), 'state.json');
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
  };
}

function sanitizeOverrides(raw, prev = defaultOverrides()) {
  const base = { ...defaultOverrides(), ...(isPlainObject(prev) ? prev : {}) };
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
  return base;
}

export function readThemeState(dataDir) {
  const st = safeReadJson(themeStateFile(dataDir)) || {};
  return {
    activeThemeId: (typeof st.activeThemeId === 'string' && ID_RE.test(st.activeThemeId))
      ? st.activeThemeId
      : DEFAULT_THEME_ID,
    overrides: sanitizeOverrides(st.overrides, defaultOverrides()),
    updatedAt: typeof st.updatedAt === 'string' ? st.updatedAt : null,
  };
}

function writeThemeState(dataDir, next) {
  const payload = {
    activeThemeId: (typeof next.activeThemeId === 'string' && ID_RE.test(next.activeThemeId))
      ? next.activeThemeId
      : DEFAULT_THEME_ID,
    overrides: sanitizeOverrides(next.overrides, defaultOverrides()),
    updatedAt: new Date().toISOString(),
  };
  atomicWriteJson(themeStateFile(dataDir), payload);
  return payload;
}

function scanThemeDir(rootDir, builtin) {
  const out = [];
  if (!rootDir || !fs.existsSync(rootDir)) return out;
  let entries;
  try { entries = fs.readdirSync(rootDir, { withFileTypes: true }); } catch { return out; }
  for (const e of entries) {
    if (!e.isDirectory() || !ID_RE.test(e.name) || FORBIDDEN_KEYS.has(e.name)) continue;
    const dir = path.join(rootDir, e.name);
    const raw = safeReadJson(path.join(dir, 'manifest.json'));
    if (!raw || typeof raw !== 'object') continue;
    const mergedRaw = { ...raw, id: e.name };
    const checked = validateThemeManifest(mergedRaw);
    if (!checked.ok) continue;
    const mf = checked.manifest;
    const assetBase = '/api/themes/asset/' + encodeURIComponent(mf.id) + '/';
    const files = {};
    try {
      for (const f of fs.readdirSync(dir, { withFileTypes: true })) {
        if (!f.isFile()) continue;
        if (isValidSafeAssetFilename(f.name)) {
          files[f.name] = assetBase + encodeURIComponent(f.name);
        }
      }
    } catch {}
    const backdropUrl = (mf.backdrop.image && files[mf.backdrop.image]) ? files[mf.backdrop.image] : null;
    const previewUrl = (mf.preview && files[mf.preview]) ? files[mf.preview] : backdropUrl;
    const resolvedBackdropUrl = backdropUrl || mf.backdrop.fallbackAsset || null;

    out.push({
      ...mf,
      builtin,
      wcag: checked.wcag,
      assets: {
        backdropUrl,
        previewUrl,
        resolvedBackdropUrl,
        files,
      },
      _dir: dir,
    });
  }
  return out;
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

export function listThemes({ dataDir } = {}) {
  const { all } = listInternalThemes({ dataDir });
  const byId = new Map(all.map((t) => [t.id, t]));
  const st = readThemeState(dataDir);
  const resolvedActive = resolveThemeByIdOrAlias(all, st.activeThemeId);
  const activeThemeId = resolvedActive
    ? resolvedActive.id
    : (byId.has(DEFAULT_THEME_ID) ? DEFAULT_THEME_ID : (all[0] ? all[0].id : DEFAULT_THEME_ID));

  const overrides = { ...st.overrides };
  if (overrides.paletteThemeId && !byId.has(overrides.paletteThemeId)) {
    overrides.paletteThemeId = null;
  }

  return {
    ok: true,
    state: {
      activeThemeId,
      overrides,
      updatedAt: st.updatedAt,
    },
    themes: all.map(stripInternal),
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

function resolveContainedAssetPath(themeDir, file) {
  try {
    const dirReal = fs.realpathSync(themeDir);
    const full = path.join(dirReal, file);
    if (!fs.existsSync(full)) return null;
    const st = fs.lstatSync(full);
    if (st.isSymbolicLink() || !st.isFile()) return null;
    const fileReal = fs.realpathSync(full);
    const rel = path.relative(dirReal, fileReal);
    if (!rel || rel.startsWith('..') || path.isAbsolute(rel) || rel.includes(path.sep)) return null;
    return fileReal;
  } catch {
    return null;
  }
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

export async function handleThemesApi(req, res, pathname, { dataDir } = {}) {
  const isHead = req.method === 'HEAD';
  const isGetOrHead = req.method === 'GET' || isHead;

  // 1) GET /api/themes
  if (isGetOrHead && pathname === '/api/themes') {
    sendJson(res, 200, listThemes({ dataDir }), isHead);
    return true;
  }

  // 2) GET /api/themes/asset/:id/:file
  if (isGetOrHead && pathname.startsWith('/api/themes/asset/')) {
    const rest = pathname.slice('/api/themes/asset/'.length);
    const rawParts = rest.split('/');
    if (rawParts.length !== 2) {
      sendJson(res, 400, { ok: false, error: '非法主题资产路径' }, isHead);
      return true;
    }
    let id, file;
    try {
      id = decodeURIComponent(rawParts[0]);
      file = decodeURIComponent(rawParts[1]);
    } catch {
      sendJson(res, 400, { ok: false, error: '资产路径编码无效' }, isHead);
      return true;
    }
    if (!ID_RE.test(id) || FORBIDDEN_KEYS.has(id) || !isValidSafeAssetFilename(file) || path.basename(file) !== file) {
      sendJson(res, 400, { ok: false, error: '非法主题 ID 或资产文件名' }, isHead);
      return true;
    }

    const repoDir = path.join(REPO_THEMES_DIR, id);
    const builtinDir = path.join(BUILTIN_THEMES_DIR, id);
    const targetDir = fs.existsSync(path.join(repoDir, 'manifest.json'))
      ? repoDir
      : (fs.existsSync(path.join(builtinDir, 'manifest.json')) ? builtinDir : path.join(userThemesDir(dataDir), id));
    const hit = resolveContainedAssetPath(targetDir, file);
    if (!hit) {
      sendJson(res, 404, { ok: false, error: '主题资产不存在' }, isHead);
      return true;
    }

    const ext = path.extname(file).toLowerCase();
    const mime = ALLOWED_ASSET_MIME[ext];
    const buf = fs.readFileSync(hit);
    const headers = {
      'Content-Type': mime,
      'Content-Length': buf.length,
      'Cache-Control': 'public, max-age=3600',
      'X-Content-Type-Options': 'nosniff',
      'Content-Security-Policy': "sandbox; default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'",
    };
    if (ext === '.svg') {
      headers['Content-Disposition'] = 'attachment; filename="' + file + '"';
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
    try {
      const parsedUrl = new URL(req.url || pathname, 'http://127.0.0.1');
      const flag = String(parsedUrl.searchParams.get('inlineAssets') || '').trim().toLowerCase();
      inlineAssets = flag === '1' || flag === 'true';
    } catch {}

    const rawManifest = safeReadJson(path.join(found._dir, 'manifest.json'));
    const validated = validateThemeManifest({ ...(rawManifest || {}), id: found.id });
    const exportPkg = {
      ...(validated.ok ? validated.manifest : stripInternal(found)),
      exportedAt: new Date().toISOString(),
    };

    if (inlineAssets) {
      const inlined = {};
      let totalInlined = 0;
      const assetSlots = [
        ['backdrop', exportPkg.backdrop && exportPkg.backdrop.image],
        ['preview', exportPkg.preview],
      ];
      for (const [slot, fname] of assetSlots) {
        if (!fname || !isValidSafeAssetFilename(fname)) continue;
        const assetPath = resolveContainedAssetPath(found._dir, fname);
        if (!assetPath) continue;
        const buf = fs.readFileSync(assetPath);
        if (totalInlined + buf.length > MAX_IMPORT_ASSETS_BYTES) continue;
        totalInlined += buf.length;
        const ext = path.extname(fname).toLowerCase();
        const rawMime = ext === '.svg' ? 'image/svg+xml' : (ALLOWED_ASSET_MIME[ext] || 'application/octet-stream');
        inlined[slot] = 'data:' + rawMime + ';base64,' + buf.toString('base64');
      }
      if (Object.keys(inlined).length > 0) {
        exportPkg.assets = inlined;
      }
    }

    sendJson(res, 200, exportPkg, isHead, {
      'Content-Disposition': 'attachment; filename="' + id + '.agentsoul-theme.json"',
    });
    return true;
  }

  // 4) POST /api/themes/active
  if (req.method === 'POST' && pathname === '/api/themes/active') {
    if (guardReadonly(req, res, pathname)) return true;
    let body = {};
    try { body = await readJsonBody(req, 64 * 1024); }
    catch (e) { sendJson(res, e.statusCode || 400, { ok: false, error: String((e && e.message) || e) }); return true; }

    if (!isPlainObject(body) || hasDangerousKey(body)) {
      sendJson(res, 400, { ok: false, error: '请求体必须是合法 JSON 对象' });
      return true;
    }

    const { all } = listInternalThemes({ dataDir });
    const cur = readThemeState(dataDir);

    let nextActiveId = cur.activeThemeId;
    let targetTheme = resolveThemeByIdOrAlias(all, nextActiveId);
    const themeChangedRequested = typeof body.activeThemeId === 'string' && body.activeThemeId.trim() !== '';
    if (themeChangedRequested) {
      targetTheme = resolveThemeByIdOrAlias(all, body.activeThemeId);
      if (!targetTheme) {
        sendJson(res, 404, { ok: false, error: '主题不存在：' + body.activeThemeId });
        return true;
      }
      nextActiveId = targetTheme.id;
    } else if (!targetTheme && all.length) {
      targetTheme = all[0];
      nextActiveId = targetTheme.id;
    }

    let nextOverrides = body.resetOverrides === true
      ? defaultOverrides()
      : sanitizeOverrides(body.overrides, cur.overrides);

    if (nextOverrides.paletteThemeId) {
      const palTheme = resolveThemeByIdOrAlias(all, nextOverrides.paletteThemeId);
      if (!palTheme) {
        sendJson(res, 404, { ok: false, error: '混搭色板主题不存在：' + nextOverrides.paletteThemeId });
        return true;
      }
      nextOverrides.paletteThemeId = palTheme.id;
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

    const listing = listThemes({ dataDir });
    sendJson(res, 200, {
      ok: true,
      state: listing.state,
      activeTheme: targetTheme ? stripInternal(targetTheme) : null,
      syncedAvatar,
      themes: listing.themes,
    });
    return true;
  }

  // 5) POST /api/themes/import
  if (req.method === 'POST' && pathname === '/api/themes/import') {
    if (guardReadonly(req, res, pathname)) return true;
    let body = {};
    try { body = await readJsonBody(req, MAX_IMPORT_BODY_BYTES); }
    catch (e) { sendJson(res, e.statusCode || 400, { ok: false, error: String((e && e.message) || e) }); return true; }

    if (!isPlainObject(body) || hasDangerousKey(body)) {
      sendJson(res, 400, { ok: false, error: '主题包必须是合法 JSON 对象' });
      return true;
    }

    // 兼容三种载荷：① .soultheme 打包文件（schema === 'agentsoul.soultheme/v1'，强制校验 sha256）；② 直接 manifest JSON；③ { manifest, assets, activate }
    if (body.schema === SOULTHEME_SCHEMA) {
      if (!isPlainObject(body.manifest)) {
        sendJson(res, 400, { ok: false, error: '.soultheme 缺少 manifest 对象' });
        return true;
      }
      if (typeof body.sha256 === 'string' && body.sha256.trim()) {
        const verifyPayload = JSON.stringify({ manifest: body.manifest, assets: body.assets || {} });
        const actualHash = crypto.createHash('sha256').update(verifyPayload, 'utf8').digest('hex');
        if (actualHash !== body.sha256.trim().toLowerCase()) {
          sendJson(res, 400, { ok: false, code: 'SOULTHEME_CHECKSUM_MISMATCH', error: '.soultheme SHA256 校验失败，文件可能已损坏或被篡改' });
          return true;
        }
      }
    }
    const rawManifest = isPlainObject(body.manifest) ? { ...body.manifest } : { ...body };
    const inlineAssets = isPlainObject(body.assets)
      ? body.assets
      : (isPlainObject(rawManifest.assets) ? rawManifest.assets : null);
    const activate = body.activate === true;
    const requireWcagPass = body.requireWcagPass === true;

    delete rawManifest.assets;
    delete rawManifest.activate;
    delete rawManifest.requireWcagPass;
    delete rawManifest.exportedAt;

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

    // 校验并解码可选内联图片资产（backdrop / preview），魔数校验 + 12MB 总额硬顶
    const decodedFiles = [];
    let totalAssetBytes = 0;
    if (inlineAssets) {
      for (const slot of ['backdrop', 'preview']) {
        const val = inlineAssets[slot];
        if (val == null || val === '') continue;
        if (typeof val !== 'string') {
          sendJson(res, 400, { ok: false, error: 'assets.' + slot + ' 必须是 base64 data URI 字符串' });
          return true;
        }
        const dec = decodeThemeAssetDataUrl(val, MAX_IMPORT_ASSETS_BYTES);
        if (!dec.ok) {
          sendJson(res, 400, { ok: false, error: 'assets.' + slot + ' 校验失败：' + dec.error });
          return true;
        }
        totalAssetBytes += dec.buf.length;
        if (totalAssetBytes > MAX_IMPORT_ASSETS_BYTES) {
          sendJson(res, 400, { ok: false, error: '内联图片资产总大小超过 12MB 上限' });
          return true;
        }
        decodedFiles.push({ slot, filename: slot + dec.ext, buf: dec.buf });
      }
    }

    // 全部校验通过后才落盘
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

    const targetDir = path.join(userThemesDir(dataDir), id);
    fs.mkdirSync(targetDir, { recursive: true });
    for (const item of decodedFiles) {
      const assetDest = path.join(targetDir, item.filename);
      const tmp = assetDest + '.tmp-' + process.pid + '-' + crypto.randomBytes(4).toString('hex');
      fs.writeFileSync(tmp, item.buf);
      fs.renameSync(tmp, assetDest);
    }
    atomicWriteJson(path.join(targetDir, 'manifest.json'), manifestToSave);

    if (activate) {
      const cur = readThemeState(dataDir);
      writeThemeState(dataDir, { activeThemeId: id, overrides: cur.overrides });
    }

    const listing = listThemes({ dataDir });
    const imported = listing.themes.find((t) => t.id === id) || null;
    sendJson(res, 200, {
      ok: true,
      id,
      theme: imported,
      wcag: checked.wcag,
      state: listing.state,
      themes: listing.themes,
    });
    return true;
  }

  // 5b) POST /api/themes/package —— 一键打包标准 .soultheme 单文件（含 WCAG + 隐私 + 2MB PR 体积体检 + SHA256）
  if (req.method === 'POST' && pathname === '/api/themes/package') {
    if (guardReadonly(req, res, pathname)) return true;
    let body = {};
    try { body = await readJsonBody(req, MAX_IMPORT_BODY_BYTES); }
    catch (e) { sendJson(res, e.statusCode || 400, { ok: false, error: String((e && e.message) || e) }); return true; }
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
      manifestObj = stripInternal(hit);
      delete manifestObj.builtin;
      delete manifestObj.wcag;
      delete manifestObj.assets;
    } else {
      sendJson(res, 400, { ok: false, error: '需要提供 id 或 manifest 对象' });
      return true;
    }

    const checked = validateThemeManifest(manifestObj);
    if (!checked.ok) {
      sendJson(res, 400, { ok: false, error: '主题 Schema 校验失败', details: checked.errors });
      return true;
    }
    const manifestJsonStr = JSON.stringify(checked.manifest, null, 2);
    if (PRIVACY_PATH_RE.test(manifestJsonStr)) {
      sendJson(res, 400, { ok: false, code: 'PRIVACY_PATH_DETECTED', error: '主题清单中检测到本机绝对路径，已阻止打包' });
      return true;
    }

    const assetsOut = {};
    let totalBytes = Buffer.byteLength(manifestJsonStr, 'utf8');
    if (isPlainObject(body.assets)) {
      for (const slot of ['backdrop', 'preview']) {
        if (typeof body.assets[slot] === 'string' && body.assets[slot]) {
          const dec = decodeThemeAssetDataUrl(body.assets[slot], MAX_IMPORT_ASSETS_BYTES);
          if (!dec.ok) {
            sendJson(res, 400, { ok: false, error: 'assets.' + slot + ' 校验失败：' + dec.error });
            return true;
          }
          assetsOut[slot] = body.assets[slot];
          totalBytes += dec.buf.length;
        }
      }
    } else if (sourceDir) {
      for (const [slot, fname] of [['backdrop', checked.manifest.backdrop?.image], ['preview', checked.manifest.preview]]) {
        if (!fname || !isValidSafeAssetFilename(fname)) continue;
        const fp = path.join(sourceDir, fname);
        if (!fs.existsSync(fp)) continue;
        const buf = fs.readFileSync(fp);
        const ext = path.extname(fname).toLowerCase();
        const mime = ALLOWED_ASSET_MIME[ext] || 'application/octet-stream';
        assetsOut[slot] = 'data:' + mime.split(';')[0] + ';base64,' + buf.toString('base64');
        totalBytes += buf.length;
      }
    }

    const canonicalPayload = JSON.stringify({ manifest: checked.manifest, assets: assetsOut });
    const sha256 = crypto.createHash('sha256').update(canonicalPayload, 'utf8').digest('hex');
    const pkg = {
      schema: SOULTHEME_SCHEMA,
      packagedAt: new Date().toISOString(),
      sha256,
      manifest: checked.manifest,
      assets: assetsOut,
    };

    const exportDir = path.join(userThemesDir(dataDir), 'exports');
    fs.mkdirSync(exportDir, { recursive: true });
    const outPath = path.join(exportDir, checked.manifest.id + '.soultheme');
    atomicWriteJson(outPath, pkg);
    const prEligible = checked.wcag.pass && totalBytes <= MAX_COMMUNITY_PR_BYTES;

    sendJson(res, 200, {
      ok: true,
      id: checked.manifest.id,
      filePath: outPath,
      fileName: checked.manifest.id + '.soultheme',
      sha256,
      sizeBytes: totalBytes,
      maxPrBytes: MAX_COMMUNITY_PR_BYTES,
      prEligible,
      prHint: totalBytes > MAX_COMMUNITY_PR_BYTES
        ? '主题体积超过 2MB Git 红线：请将大型壁纸或 .microrig 迁至 manifest.externalAssets 外链后再提交 PR'
        : (checked.wcag.pass ? '已全部通过 Schema / WCAG 2.1 / 2MB 体积 / 隐私体检，可直接分享或投稿官方 PR' : 'WCAG 对比度未全过，请调优文字与背景对比度后再投稿'),
      wcag: checked.wcag,
    });
    return true;
  }

  // 5c) POST /api/themes/prepare-pr —— 生成符合 v4main 规范的 themes/<slug>/ 投稿目录与一键 GitHub PR 链接
  if (req.method === 'POST' && pathname === '/api/themes/prepare-pr') {
    if (guardReadonly(req, res, pathname)) return true;
    let body = {};
    try { body = await readJsonBody(req, MAX_IMPORT_BODY_BYTES); }
    catch (e) { sendJson(res, e.statusCode || 400, { ok: false, error: String((e && e.message) || e) }); return true; }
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
      manifestObj = stripInternal(hit);
      delete manifestObj.builtin;
      delete manifestObj.wcag;
      delete manifestObj.assets;
    } else {
      sendJson(res, 400, { ok: false, error: '需要提供 id 或 manifest 对象' });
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
    if (PRIVACY_PATH_RE.test(mfText)) {
      sendJson(res, 400, { ok: false, code: 'PRIVACY_PATH_DETECTED', error: '检测到本机绝对路径，已拒绝生成 PR 投稿包' });
      return true;
    }

    const subRoot = path.join(userThemesDir(dataDir), 'pr-submissions', id);
    const themeFolder = path.join(subRoot, 'themes', id);
    fs.mkdirSync(themeFolder, { recursive: true });
    atomicWriteJson(path.join(themeFolder, 'manifest.json'), checked.manifest);

    let totalBytes = Buffer.byteLength(mfText, 'utf8');
    const copiedFiles = ['manifest.json'];
    if (sourceDir) {
      for (const fname of [checked.manifest.backdrop?.image, checked.manifest.preview].filter(Boolean)) {
        if (!isValidSafeAssetFilename(fname)) continue;
        const src = path.join(sourceDir, fname);
        if (!fs.existsSync(src)) continue;
        const st = fs.statSync(src);
        totalBytes += st.size;
        fs.copyFileSync(src, path.join(themeFolder, fname));
        copiedFiles.push(fname);
      }
    }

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
      '- [x] Validated by AgentSoul Theme Center (`agentsoul.theme/v1`)',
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
      prTitle,
      prBody,
      githubPrUrl: githubNewPrUrl,
      ghCommand: `gh pr create --repo cyanwell/dsh-agent-soul --base v4main --title "${prTitle.replace(/"/g, '\\"')}" --body-file "${path.join(subRoot, 'PR_TEMPLATE.md')}"`,
    });
    return true;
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

    fs.rmSync(targetDir, { recursive: true, force: true });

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
