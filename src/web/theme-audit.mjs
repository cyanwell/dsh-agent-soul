// AgentSoul v4.0 Theme Protocol v1.1 & 3-Redline Automated Audit Engine (R1 Hardened)
// Unified Core + CI + Store + PR audit engine:
//   - Strict JSON duplicate-key rejection (parseJsonRejectDuplicateKeys)
//   - RFC 8785 canonical JSON & SHA-256 package/manifest/asset-graph digests
//   - Strict Base64 canonical encoding validation for v1.1 Data URIs
//   - Unified ThemeAssetGraph (closure, no unreferenced/dangling assets, role/format binding)
//   - Real binary structure parsers: PNG IHDR, JPEG SOF0/SOF2, WebP VP8/VP8L/VP8X,
//     SFNT TTF/OTF Offset Table + Table Directory + head.unitsPerEm, WOFF2 48-byte header
//   - Strict single-root closed-tree XML/SVG parser with role-based static subset & re-serialization
//   - Shared validateExternalAsset() with HTTPS allowlist + 64-hex sha256 + 300 MiB sizeBytes
//   - Strict font license isolation (local vs community) & role<->envVar 1:1 mapping
//   - Unified sceneSlots canonical normalization & R3 render-evidence pending status

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

export const THEME_SCHEMA_V1 = 'agentsoul.theme/v1';
export const THEME_SCHEMA_V11 = 'agentsoul.theme/v1.1';
export const SOULTHEME_SCHEMA_V1 = 'agentsoul.soultheme/v1';
export const SOULTHEME_SCHEMA_V11 = 'agentsoul.soultheme/v1.1';
export const THEME_AUDIT_SCHEMA = 'agentsoul.theme-audit/v1';
export const THEME_AUDIT_RULESET_VERSION = '1.1.0';
export const THEME_SNAPSHOT_SCHEMA = 'agentsoul.theme-snapshot/v1';

export const SUPPORTED_THEME_SCHEMAS = Object.freeze([THEME_SCHEMA_V1, THEME_SCHEMA_V11]);
export const SUPPORTED_SOULTHEME_SCHEMAS = Object.freeze([SOULTHEME_SCHEMA_V1, SOULTHEME_SCHEMA_V11]);

export const MAX_MANIFEST_BYTES = 256 * 1024;
export const MAX_IMPORT_ASSETS_BYTES = 12 * 1024 * 1024;
export const MAX_COMMUNITY_PR_BYTES = 2 * 1024 * 1024;
export const MAX_EXTERNAL_ASSET_BYTES = 300 * 1024 * 1024;
export const MAX_SVG_BYTES = 64 * 1024;
export const MAX_SVG_NODES = 256;
export const MAX_SVG_DEPTH = 16;
export const MAX_SVG_PATH_COMMANDS = 4096;
export const MAX_IMAGE_DIMENSION = 8192;
export const MAX_IMAGE_PIXELS = 33_554_432; // 32 MiP (<= 33M px)
export const MAX_EMBEDDED_FONTS = 6;
export const MAX_LOCAL_FONT_BYTES = 32 * 1024 * 1024;
export const MAX_WOFF2_UNCOMPRESSED_BYTES = 24 * 1024 * 1024;
export const MAX_EXTERNAL_ASSETS_COUNT = 12;

export const BORDER_CONTRAST_MIN = 1.65;
export const TEXT_CONTRAST_MIN = 4.5;
export const FLAGSHIP_CONTRAST_ADVISORY = 7.0;
export const CONTROL_BOUNDARY_CONTRAST_MIN = 3.0;
export const MUTED_CONTRAST_MIN = 3.0;

export const ALLOWED_AUDIT_PROFILES = Object.freeze(['draft', 'local', 'package', 'community', 'flagship']);
export const AUDIT_PROFILE_RANK = Object.freeze({
  draft: 0,
  local: 1,
  package: 2,
  community: 3,
  flagship: 4,
});

export const ALLOWED_COLOR_SCHEMES = Object.freeze(new Set(['dark', 'light']));
export const ALLOWED_SURFACE_STYLES = Object.freeze(new Set([
  'glass',
  'liquid-glass',
  'paper',
  'chamfer',
  'bookmark',
  'double-rim',
  'solid',
  'tactical-hud',
]));
export const ALLOWED_BACKDROP_MODES = Object.freeze(new Set(['image', 'ambient', 'minimal', 'none']));
export const ALLOWED_MOTION_MODES = Object.freeze(new Set(['full', 'reduced', 'off']));
export const ALLOWED_FONT_ROLES = Object.freeze(new Set(['display', 'body', 'mono']));
export const ALLOWED_FONT_FORMATS = Object.freeze(new Set(['ttf', 'otf', 'woff2']));

export const FONT_ROLE_ENV_VAR_MAP = Object.freeze({
  display: 'AGENT_SOUL_DISPLAY_FONT',
  body: 'AGENT_SOUL_BODY_FONT',
  mono: 'AGENT_SOUL_MONO_FONT',
});
export const ALLOWED_LOCAL_FONT_ENV_VARS = Object.freeze(new Set(Object.values(FONT_ROLE_ENV_VAR_MAP)));

export const OPEN_FONT_LICENSES = Object.freeze(new Set([
  'MIT',
  'OFL-1.1',
  'Apache-2.0',
  'CC0-1.0',
  'Unlicense',
]));
const OPEN_FONT_LICENSES_LOWER = new Map(
  Array.from(OPEN_FONT_LICENSES).map((lic) => [lic.toLowerCase(), lic]),
);

export const ALLOWED_EXTERNAL_ASSET_HOSTS = Object.freeze([
  'raw.githubusercontent.com',
  'github.com',
  'objects.githubusercontent.com',
  'release-assets.githubusercontent.com',
]);
const ALLOWED_EXTERNAL_HOST_SET = new Set(ALLOWED_EXTERNAL_ASSET_HOSTS);
export const DEFAULT_STORE_REPO = 'cyanwell/dsh-agent-soul';

export const SUPPORTED_ICON_KINDS = Object.freeze(new Set([
  'BrandOrb', 'Galaxy', 'Butterfly',
  'VitalPulse', 'SearchEcho', 'InkLedger',
  'PluginCube', 'DualCoreShield', 'FederationMesh',
  'RefreshSync', 'Sparkles', 'Check',
  'Warn', 'Error', 'Play',
  'Close', 'ChevronRight', 'Lock',
  'Layers', 'Whale', 'ArkShield',
  'EyeDejaVu', 'CommitteeGroup', 'MoonGlass',
  'CeladonLeaf', 'VoiceWave', 'FloatingPet',
]));

export const ALLOWED_SCENE_SLOTS = Object.freeze(new Set([
  'home',
  'profile',
  'preview',
  'themePreview',
  'avatarBackdrop',
  'avatarFrame',
  'zen',
]));

export const ALLOWED_SCENE_FITS = Object.freeze(new Set(['contain', 'cover', 'safe-cover']));

export const BUILTIN_FLAGSHIP_IDS = Object.freeze(new Set([
  'agentsoul-ion',
  'abyssal-biolume',
  'gemini-starcat',
  'spatial-astral-study',
  'neo-celadon-editorial',
  'obsidian-prism',
  'sunlit-conservatory',
  'astrolabe-lattice',
  'golden-dusk-study',
]));

export const RESERVED_THEME_IDS = Object.freeze(new Set([
  'exports',
  'pr-submissions',
  '_exports',
  '_pr-submissions',
  '_internal',
  'backups',
  'staging',
  'tmp',
  'cache',
  'store',
  'runtime',
]));

export function isReservedThemeId(id) {
  if (typeof id !== 'string') return false;
  return RESERVED_THEME_IDS.has(id.trim().toLowerCase());
}

export const ID_RE = /^[a-z0-9][a-z0-9_-]{0,63}$/;
const SHA256_RE = /^[0-9a-fA-F]{64}$/;
const FORBIDDEN_KEYS = new Set(['__proto__', 'constructor', 'prototype']);
const WINDOWS_RESERVED_NAME_RE = /^(?:CON|PRN|AUX|NUL|COM[0-9¹²³]|LPT[0-9¹²³])(?:\..*)?$/i;
const ASSET_SEGMENT_RE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,95}$/;
const SAFE_FONT_FAMILY_RE = /^[A-Za-z0-9\u4e00-\u9fff\s,._\-'"`+]{1,64}$/;
const UNSAFE_CSS_INJECTION_RE = /[;{}<>\\@*]|(?:url|expression|import|javascript|vbscript)\s*\(/i;

const HOST_ABS_PATH_RE = /(?:^|[\s"'`(=:,])(?:[A-Za-z]:\\(?:[^\\/\s"'`<>|]+\\?)+|\\\\[A-Za-z0-9._-]+\\[^\s"'`<>|]+|\/(?:Users|home)\/[^/\s"'`<>|]+)/i;

const RASTER_IMAGE_EXT_SET = new Set(['.png', '.jpg', '.jpeg', '.webp']);
const IMAGE_EXT_SET = new Set(['.png', '.jpg', '.jpeg', '.webp', '.svg']);
const FONT_EXT_SET = new Set(['.woff2', '.ttf', '.otf']);
const LICENSE_EXT_SET = new Set(['.txt', '.md']);
const LICENSE_BASENAME_SET = new Set(['license', 'copying', 'notice']);
const MAX_PNG_UNCOMPRESSED_BYTES = 64 * 1024 * 1024;

const ALLOWED_SVG_CORE_ELEMENTS = new Set([
  'svg', 'g', 'path', 'rect', 'circle', 'ellipse', 'line', 'polyline', 'polygon',
]);
const ALLOWED_SVG_SCENE_EXTRA_ELEMENTS = new Set([
  'defs', 'lineargradient', 'radialgradient', 'stop', 'clippath', 'title', 'desc',
]);
const FORBIDDEN_SVG_ELEMENTS = new Set([
  'script', 'foreignobject', 'iframe', 'object', 'embed', 'applet',
  'image', 'use', 'style', 'link', 'meta', 'base', 'form', 'input',
  'audio', 'video', 'source', 'canvas', 'handler', 'listener', 'a',
  'animate', 'animatetransform', 'animatemotion', 'animatecolor', 'set',
  'feimage', 'discard',
]);

const ALLOWED_SVG_CORE_ATTRIBUTES = new Set([
  'xmlns', 'viewbox', 'width', 'height', 'preserveaspectratio',
  'fill', 'fill-opacity', 'fill-rule',
  'stroke', 'stroke-width', 'stroke-linecap', 'stroke-linejoin',
  'stroke-miterlimit', 'stroke-dasharray', 'stroke-dashoffset', 'stroke-opacity',
  'opacity', 'color', 'transform', 'clip-rule',
  'd', 'x', 'y', 'x1', 'y1', 'x2', 'y2', 'rx', 'ry', 'cx', 'cy', 'r', 'points',
  'id', 'role', 'aria-label', 'aria-hidden', 'focusable',
]);
const ALLOWED_SVG_SCENE_EXTRA_ATTRIBUTES = new Set([
  'clip-path', 'offset', 'stop-color', 'stop-opacity', 'gradientunits', 'gradienttransform', 'class',
]);

function isPlainObject(v) {
  return Boolean(v) && typeof v === 'object' && !Array.isArray(v);
}

export function hasDangerousKey(obj, depth = 0) {
  if (!obj || typeof obj !== 'object' || depth > 12) return false;
  if (Array.isArray(obj)) return obj.some((item) => hasDangerousKey(item, depth + 1));
  for (const k of Object.keys(obj)) {
    if (FORBIDDEN_KEYS.has(k)) return true;
    if (hasDangerousKey(obj[k], depth + 1)) return true;
  }
  return false;
}

export function hasHostAbsolutePath(text) {
  if (typeof text !== 'string' || !text) return false;
  return HOST_ABS_PATH_RE.test(text);
}

// ── Strict JSON Parser (Rejects Duplicate Keys at Any Object Nesting Level) ─

export function parseJsonRejectDuplicateKeys(rawText) {
  if (typeof rawText !== 'string') {
    const err = new SyntaxError('JSON input must be a string');
    err.code = 'INVALID_JSON';
    throw err;
  }
  const src = rawText.replace(/^\uFEFF/, '');
  const len = src.length;
  let pos = 0;

  function skipWs() {
    while (pos < len) {
      const ch = src.charCodeAt(pos);
      if (ch === 0x20 || ch === 0x09 || ch === 0x0a || ch === 0x0d) pos++;
      else break;
    }
  }

  function syntaxErr(msg, code = 'INVALID_JSON') {
    const err = new SyntaxError(msg + ' at position ' + pos);
    err.code = code;
    return err;
  }

  function parseString() {
    if (src[pos] !== '"') throw syntaxErr('Expected string');
    const start = pos++;
    while (pos < len) {
      const ch = src.charCodeAt(pos);
      if (ch === 0x22) { // "
        pos++;
        return JSON.parse(src.slice(start, pos));
      }
      if (ch === 0x5c) { // \
        pos++;
        if (pos >= len) throw syntaxErr('Unterminated escape sequence');
        const esc = src[pos++];
        if (esc === 'u') {
          if (pos + 4 > len || !/^[0-9a-fA-F]{4}$/.test(src.slice(pos, pos + 4))) {
            throw syntaxErr('Invalid unicode escape');
          }
          pos += 4;
        } else if (!'"\\/bfnrt'.includes(esc)) {
          throw syntaxErr('Invalid escape character');
        }
        continue;
      }
      if (ch < 0x20) throw syntaxErr('Unescaped control character in string');
      pos++;
    }
    throw syntaxErr('Unterminated string');
  }

  function parseNumber() {
    const start = pos;
    if (src[pos] === '-') pos++;
    if (pos >= len) throw syntaxErr('Invalid number');
    if (src[pos] === '0') {
      pos++;
    } else if (src[pos] >= '1' && src[pos] <= '9') {
      while (pos < len && src[pos] >= '0' && src[pos] <= '9') pos++;
    } else {
      throw syntaxErr('Invalid number');
    }
    if (src[pos] === '.') {
      pos++;
      if (pos >= len || src[pos] < '0' || src[pos] > '9') throw syntaxErr('Invalid decimal number');
      while (pos < len && src[pos] >= '0' && src[pos] <= '9') pos++;
    }
    if (src[pos] === 'e' || src[pos] === 'E') {
      pos++;
      if (src[pos] === '+' || src[pos] === '-') pos++;
      if (pos >= len || src[pos] < '0' || src[pos] > '9') throw syntaxErr('Invalid exponent');
      while (pos < len && src[pos] >= '0' && src[pos] <= '9') pos++;
    }
    return Number(src.slice(start, pos));
  }

  function parseValue(depth) {
    if (depth > 64) throw syntaxErr('JSON nesting depth exceeded');
    skipWs();
    if (pos >= len) throw syntaxErr('Unexpected end of JSON');
    const ch = src[pos];
    if (ch === '{') {
      pos++;
      skipWs();
      const seen = new Set();
      if (src[pos] === '}') {
        pos++;
        return;
      }
      while (true) {
        skipWs();
        const key = parseString();
        if (seen.has(key)) {
          throw syntaxErr(`Duplicate JSON key "${key}"`, 'JSON_DUPLICATE_KEY');
        }
        seen.add(key);
        skipWs();
        if (src[pos] !== ':') throw syntaxErr('Expected ":" after object key');
        pos++;
        parseValue(depth + 1);
        skipWs();
        if (src[pos] === ',') {
          pos++;
          continue;
        }
        if (src[pos] === '}') {
          pos++;
          return;
        }
        throw syntaxErr('Expected "," or "}" in object');
      }
    }
    if (ch === '[') {
      pos++;
      skipWs();
      if (src[pos] === ']') {
        pos++;
        return;
      }
      while (true) {
        parseValue(depth + 1);
        skipWs();
        if (src[pos] === ',') {
          pos++;
          continue;
        }
        if (src[pos] === ']') {
          pos++;
          return;
        }
        throw syntaxErr('Expected "," or "]" in array');
      }
    }
    if (ch === '"') {
      parseString();
      return;
    }
    if (ch === 't' && src.startsWith('true', pos)) { pos += 4; return; }
    if (ch === 'f' && src.startsWith('false', pos)) { pos += 5; return; }
    if (ch === 'n' && src.startsWith('null', pos)) { pos += 4; return; }
    if (ch === '-' || (ch >= '0' && ch <= '9')) {
      parseNumber();
      return;
    }
    throw syntaxErr('Unexpected token "' + ch + '"');
  }

  parseValue(0);
  skipWs();
  if (pos !== len) throw syntaxErr('Unexpected trailing characters');
  return JSON.parse(src);
}

// ── Color & WCAG 2.1 Contrast Calculator ────────────────────────────────────

export function parseColor(input) {
  if (typeof input !== 'string') return null;
  const s = input.trim();
  if (!s) return null;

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

export function compositeOver(fg, bg) {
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

function roundRatio(n, decimals = 3) {
  if (!Number.isFinite(n)) return 0;
  const mul = Math.pow(10, decimals);
  return Math.round(n * mul) / mul;
}

// ── RFC 8785 Canonical JSON & SHA-256 Package Digest ────────────────────────

export function canonicalizeJson(value) {
  if (value === null) return 'null';
  const t = typeof value;
  if (t === 'boolean') return value ? 'true' : 'false';
  if (t === 'number') {
    if (!Number.isFinite(value)) {
      throw new TypeError('Non-finite numbers are forbidden in canonical JSON');
    }
    return Object.is(value, -0) ? '0' : JSON.stringify(value);
  }
  if (t === 'string') return JSON.stringify(value);
  if (Array.isArray(value)) {
    return '[' + value.map((item) => (item === undefined ? 'null' : canonicalizeJson(item))).join(',') + ']';
  }
  if (t === 'object') {
    const keys = Object.keys(value)
      .filter((k) => value[k] !== undefined)
      .sort();
    return '{' + keys.map((k) => JSON.stringify(k) + ':' + canonicalizeJson(value[k])).join(',') + '}';
  }
  throw new TypeError('Unsupported value type in canonical JSON: ' + t);
}

export function computeManifestDigest(manifest) {
  const canonical = canonicalizeJson(manifest || {});
  return crypto.createHash('sha256').update(canonical, 'utf8').digest('hex');
}

export function computeCanonicalPackageDigest({ manifest, assets } = {}) {
  const payload = {
    manifest: manifest || {},
    assets: isPlainObject(assets) ? assets : {},
  };
  const canonical = canonicalizeJson(payload);
  return crypto.createHash('sha256').update(canonical, 'utf8').digest('hex');
}

// ── Shared External Asset Validation (Single Source for Core/Audit/Store) ───

export function isAllowedExternalAssetUrl(rawUrl, extraHosts = null) {
  if (typeof rawUrl !== 'string') return false;
  const s = rawUrl.trim();
  if (!s || s.length > 1024 || /[\r\n\0\s]/.test(s)) return false;
  let u;
  try {
    u = new URL(s);
  } catch {
    return false;
  }
  if (u.protocol !== 'https:') return false;
  if (u.username || u.password) return false;
  if (u.port && u.port !== '443') return false;
  const host = u.hostname.toLowerCase();
  if (!host) return false;
  if (ALLOWED_EXTERNAL_HOST_SET.has(host)) return true;
  if (Array.isArray(extraHosts) && extraHosts.map((x) => String(x).toLowerCase()).includes(host)) return true;
  return false;
}

export function isSafeExternalFilename(name) {
  if (typeof name !== 'string') return false;
  const s = name.trim();
  if (!s || s.length > 160 || s.includes('..') || s.includes('/') || s.includes('\\') || /[\0\s]/.test(s)) return false;
  if (!/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(s)) return false;
  if (WINDOWS_RESERVED_NAME_RE.test(s) || /[. ]$/.test(s)) return false;
  return true;
}

export function deriveReleaseExternalAssetUrl(entry, repo = DEFAULT_STORE_REPO) {
  const rawFn = typeof entry?.filename === 'string' ? entry.filename.trim() : '';
  if (!rawFn || !isSafeExternalFilename(rawFn)) return '';
  const releaseTag = (typeof entry?.releaseTag === 'string' && /^[A-Za-z0-9._-]{1,64}$/.test(entry.releaseTag.trim()))
    ? entry.releaseTag.trim()
    : '';
  return releaseTag
    ? `https://github.com/${repo}/releases/download/${encodeURIComponent(releaseTag)}/${encodeURIComponent(rawFn)}`
    : `https://github.com/${repo}/releases/latest/download/${encodeURIComponent(rawFn)}`;
}

export function validateExternalAsset(key, entry, opts = {}) {
  const {
    isV11 = false,
    strictUrl = false,
    requireSizeBytes = true,
    extraAllowedHosts = null,
    allowDerivedUrlForV1Upgrade = false,
  } = opts;
  const blockingIssues = [];
  const advisories = [];

  if (!isPlainObject(entry)) {
    blockingIssues.push({
      code: 'R2_EXTERNAL_ASSET_INVALID',
      redline: 'R2',
      severity: 'blocker',
      path: `/externalAssets/${key}`,
      message: `externalAssets.${key} must be an object`,
    });
    return { ok: false, blockingIssues, advisories, normalized: null };
  }

  const filename = typeof entry.filename === 'string' ? entry.filename.trim() : '';
  if (!filename || !isSafeExternalFilename(filename)) {
    blockingIssues.push({
      code: 'R2_EXTERNAL_ASSET_FILENAME_INVALID',
      redline: 'R2',
      severity: 'blocker',
      path: `/externalAssets/${key}/filename`,
      message: `externalAssets.${key}.filename must be a non-empty safe single-segment filename`,
    });
  }

  const sha256 = typeof entry.sha256 === 'string' ? entry.sha256.trim().toLowerCase() : '';
  if (!SHA256_RE.test(sha256)) {
    blockingIssues.push({
      code: 'R2_EXTERNAL_ASSET_SHA256_MISSING',
      redline: 'R2',
      severity: 'blocker',
      path: `/externalAssets/${key}/sha256`,
      message: `externalAssets.${key} must include a valid 64-hex sha256 digest`,
    });
  }

  let sizeBytes;
  if (entry.sizeBytes != null) {
    const sz = Number(entry.sizeBytes);
    if (!Number.isFinite(sz) || !Number.isInteger(sz) || sz < 1 || sz > MAX_EXTERNAL_ASSET_BYTES) {
      blockingIssues.push({
        code: 'R2_EXTERNAL_ASSET_SIZE_INVALID',
        redline: 'R2',
        severity: 'blocker',
        path: `/externalAssets/${key}/sizeBytes`,
        actual: entry.sizeBytes,
        expected: `1..${MAX_EXTERNAL_ASSET_BYTES}`,
        message: `externalAssets.${key}.sizeBytes must be an integer within 1..300 MiB`,
      });
    } else {
      sizeBytes = sz;
    }
  } else if (requireSizeBytes) {
    blockingIssues.push({
      code: 'R2_EXTERNAL_ASSET_SIZE_INVALID',
      redline: 'R2',
      severity: 'blocker',
      path: `/externalAssets/${key}/sizeBytes`,
      actual: null,
      expected: `1..${MAX_EXTERNAL_ASSET_BYTES}`,
      message: `externalAssets.${key}.sizeBytes is required (1..300 MiB)`,
    });
  }

  let resolvedUrl = typeof entry.url === 'string' ? entry.url.trim() : '';
  if (resolvedUrl) {
    if (!isAllowedExternalAssetUrl(resolvedUrl, extraAllowedHosts)) {
      blockingIssues.push({
        code: 'R2_EXTERNAL_ASSET_URL_DISALLOWED',
        redline: 'R2',
        severity: 'blocker',
        path: `/externalAssets/${key}/url`,
        message: `externalAssets.${key}.url must be an https:// URL on an approved host (${ALLOWED_EXTERNAL_ASSET_HOSTS.join(', ')})`,
      });
    }
  } else if (allowDerivedUrlForV1Upgrade && filename && isSafeExternalFilename(filename)) {
    const derived = deriveReleaseExternalAssetUrl(entry);
    if (derived && isAllowedExternalAssetUrl(derived, extraAllowedHosts)) {
      resolvedUrl = derived;
      advisories.push({
        code: 'R2_EXTERNAL_ASSET_URL_DERIVED',
        redline: 'R2',
        severity: 'advisory',
        path: `/externalAssets/${key}/url`,
        message: `Migrated legacy v1 externalAssets.${key} using release URL ${derived}`,
      });
    } else {
      blockingIssues.push({
        code: 'R2_EXTERNAL_ASSET_URL_MISSING',
        redline: 'R2',
        severity: 'blocker',
        path: `/externalAssets/${key}/url`,
        message: `externalAssets.${key} must include an approved https:// url`,
      });
    }
  } else if (isV11 || strictUrl) {
    blockingIssues.push({
      code: 'R2_EXTERNAL_ASSET_URL_MISSING',
      redline: 'R2',
      severity: 'blocker',
      path: `/externalAssets/${key}/url`,
      message: `externalAssets.${key} must include an approved https:// url`,
    });
  } else if (filename && isSafeExternalFilename(filename)) {
    advisories.push({
      code: 'R2_EXTERNAL_ASSET_URL_ADVISORY',
      redline: 'R2',
      severity: 'advisory',
      path: `/externalAssets/${key}/url`,
      message: `Legacy v1 externalAssets.${key} omits remote url; specify an approved https:// url when upgrading to v1.1`,
    });
  }

  for (const textField of ['description', 'license']) {
    if (typeof entry[textField] === 'string' && hasHostAbsolutePath(entry[textField])) {
      blockingIssues.push({
        code: 'R2_HOST_ABSOLUTE_PATH',
        redline: 'R2',
        severity: 'blocker',
        path: `/externalAssets/${key}/${textField}`,
        message: `Host absolute path detected in externalAssets.${key}.${textField}`,
      });
    }
  }

  const normalized = {
    ...(filename ? { filename: filename.slice(0, 128) } : {}),
    ...(resolvedUrl ? { url: resolvedUrl.slice(0, 1024) } : {}),
    ...(typeof entry.description === 'string' && entry.description.trim() ? { description: entry.description.trim().slice(0, 280) } : {}),
    ...(SHA256_RE.test(sha256) ? { sha256 } : {}),
    ...(sizeBytes != null ? { sizeBytes } : {}),
    ...(typeof entry.license === 'string' && entry.license.trim() ? { license: entry.license.trim().slice(0, 64) } : {}),
    ...(typeof entry.kind === 'string' && ['wallpaper', 'illustration', 'archive', 'microrig'].includes(entry.kind.trim())
      ? { kind: entry.kind.trim() }
      : {}),
  };

  return {
    ok: blockingIssues.length === 0,
    blockingIssues,
    advisories,
    normalized,
  };
}

// ── Asset Key, Magic-Byte & Real Binary Structure Parsers ───────────────────

export function isLicenseAssetKey(key) {
  if (typeof key !== 'string' || !key) return false;
  const ext = path.posix.extname(key).toLowerCase();
  if (LICENSE_EXT_SET.has(ext)) return true;
  if (!ext) {
    const base = path.posix.basename(key).toLowerCase();
    return LICENSE_BASENAME_SET.has(base);
  }
  return false;
}

export function isAllowedAssetKeyForRole(key, role, opts = {}) {
  if (!isValidAssetKey(key)) return false;
  const ext = path.posix.extname(key).toLowerCase();
  const normRole = String(role || '').trim().toLowerCase();
  if (normRole === 'icon') {
    return ext === '.svg';
  }
  if (normRole === 'image' || normRole === 'scene' || normRole === 'backdrop' || normRole === 'preview') {
    if (RASTER_IMAGE_EXT_SET.has(ext)) return true;
    if (opts.allowLegacySvgPreview === true && ext === '.svg') return true;
    return false;
  }
  if (normRole === 'font') {
    return FONT_EXT_SET.has(ext);
  }
  if (normRole === 'license') {
    return isLicenseAssetKey(key);
  }
  if (normRole === 'any') {
    return IMAGE_EXT_SET.has(ext) || FONT_EXT_SET.has(ext) || isLicenseAssetKey(key);
  }
  return false;
}

export function detectExpectedFormatFromAssetKey(key) {
  if (typeof key !== 'string' || !key) return 'unknown';
  const ext = path.posix.extname(key).toLowerCase();
  if (ext) return normalizeAssetFormat(ext);
  if (isLicenseAssetKey(key)) return 'license';
  return 'unknown';
}

export function isValidAssetKey(key) {
  if (typeof key !== 'string' || !key || key.length > 160) return false;
  if (/[^\x20-\x7E]/.test(key)) return false;
  if (key.includes('\\') || key.startsWith('/') || key.endsWith('/')) return false;
  if (/^[A-Za-z]:/.test(key)) return false;
  const parts = key.split('/');
  if (parts.length > 4) return false;
  for (const seg of parts) {
    if (!seg || seg === '.' || seg === '..' || seg.includes('..')) return false;
    if (seg.endsWith('.') || seg.endsWith(' ')) return false;
    if (WINDOWS_RESERVED_NAME_RE.test(seg)) return false;
    if (!ASSET_SEGMENT_RE.test(seg)) return false;
  }
  return true;
}

export function detectBinaryMagic(buf) {
  if (!Buffer.isBuffer(buf) && !(buf instanceof Uint8Array)) return 'unknown';
  const b = Buffer.isBuffer(buf) ? buf : Buffer.from(buf);
  if (b.length >= 8
    && b[0] === 0x89 && b[1] === 0x50 && b[2] === 0x4e && b[3] === 0x47
    && b[4] === 0x0d && b[5] === 0x0a && b[6] === 0x1a && b[7] === 0x0a) {
    return 'png';
  }
  if (b.length >= 3 && b[0] === 0xff && b[1] === 0xd8 && b[2] === 0xff) {
    return 'jpeg';
  }
  if (b.length >= 12
    && b.subarray(0, 4).toString('ascii') === 'RIFF'
    && b.subarray(8, 12).toString('ascii') === 'WEBP') {
    return 'webp';
  }
  if (b.length >= 4) {
    const head4 = b.subarray(0, 4).toString('ascii');
    if (head4 === 'wOF2') return 'woff2';
    if (head4 === 'OTTO') return 'otf';
    if ((b[0] === 0x00 && b[1] === 0x01 && b[2] === 0x00 && b[3] === 0x00) || head4 === 'true') {
      return 'ttf';
    }
  }
  if (b.length >= 4) {
    const head = b.subarray(0, Math.min(b.length, 1024)).toString('utf8').replace(/^\uFEFF/, '').trim();
    if (/^(?:<\?xml[\s\S]*?\?>\s*)?(?:<!--[\s\S]*?-->\s*)*<svg[\s>]/i.test(head)) {
      return 'svg';
    }
  }
  return 'unknown';
}

export function normalizeAssetFormat(extOrMime) {
  const s = String(extOrMime || '').trim().toLowerCase();
  if (s === '.png' || s === 'png' || s === 'image/png') return 'png';
  if (s === '.jpg' || s === '.jpeg' || s === 'jpg' || s === 'jpeg' || s === 'image/jpeg' || s === 'image/jpg') return 'jpeg';
  if (s === '.webp' || s === 'webp' || s === 'image/webp') return 'webp';
  if (s === '.svg' || s === 'svg' || s === 'image/svg+xml' || s.startsWith('image/svg+xml')) return 'svg';
  if (s === '.woff2' || s === 'woff2' || s === 'font/woff2' || s === 'application/font-woff2') return 'woff2';
  if (s === '.ttf' || s === 'ttf' || s === 'font/ttf' || s === 'application/x-font-ttf') return 'ttf';
  if (s === '.otf' || s === 'otf' || s === 'font/otf' || s === 'application/x-font-opentype') return 'otf';
  if (s === '.txt' || s === 'txt' || s === 'text/plain' || s === '.md' || s === 'md' || s === 'text/markdown' || s === 'license' || LICENSE_BASENAME_SET.has(s)) return 'license';
  return 'unknown';
}

function checkImageDimensions(width, height, format) {
  if (!Number.isInteger(width) || !Number.isInteger(height) || width < 1 || height < 1) {
    return { ok: false, error: `${format.toUpperCase()} has invalid dimensions (${width}x${height})` };
  }
  if (width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION) {
    return { ok: false, error: `${format.toUpperCase()} dimensions ${width}x${height} exceed ${MAX_IMAGE_DIMENSION}px max edge` };
  }
  if (width * height > MAX_IMAGE_PIXELS) {
    return { ok: false, error: `${format.toUpperCase()} pixel count ${width * height} exceeds ${MAX_IMAGE_PIXELS} pixel budget` };
  }
  return { ok: true, width, height };
}

function validatePngDecodedScanlines(raw, width, height, channels, bitDepth, interlaceMethod) {
  if (interlaceMethod === 0) {
    const rowBytes = Math.ceil((width * channels * bitDepth) / 8);
    const stride = 1 + rowBytes;
    const expectedLen = height * stride;
    if (raw.length !== expectedLen) {
      return { ok: false, error: `PNG IDAT decompressed length mismatch (expected ${expectedLen}, got ${raw.length})` };
    }
    for (let r = 0; r < height; r++) {
      const filterByte = raw[r * stride];
      if (filterByte > 4) {
        return { ok: false, error: `PNG row ${r} has invalid filter type ${filterByte}` };
      }
    }
    return { ok: true };
  }
  // Adam7 interlaced PNG
  const startX = [0, 4, 0, 2, 0, 1, 0];
  const stepX = [8, 8, 4, 4, 2, 2, 1];
  const startY = [0, 0, 4, 0, 2, 0, 1];
  const stepY = [8, 8, 8, 4, 4, 2, 2];
  let offset = 0;
  for (let p = 0; p < 7; p++) {
    const pw = width > startX[p] ? Math.ceil((width - startX[p]) / stepX[p]) : 0;
    const ph = height > startY[p] ? Math.ceil((height - startY[p]) / stepY[p]) : 0;
    if (pw === 0 || ph === 0) continue;
    const stride = 1 + Math.ceil((pw * channels * bitDepth) / 8);
    const passBytes = ph * stride;
    if (offset + passBytes > raw.length) {
      return { ok: false, error: `PNG Adam7 pass ${p + 1} truncated in IDAT stream` };
    }
    for (let r = 0; r < ph; r++) {
      const filterByte = raw[offset + r * stride];
      if (filterByte > 4) {
        return { ok: false, error: `PNG Adam7 pass ${p + 1} row ${r} has invalid filter type ${filterByte}` };
      }
    }
    offset += passBytes;
  }
  if (offset !== raw.length) {
    return { ok: false, error: `PNG Adam7 IDAT decompressed length mismatch (expected ${offset}, got ${raw.length})` };
  }
  return { ok: true };
}

function validateWebpVp8Payload(b, dataOff, chunkSize) {
  if (chunkSize < 10 || dataOff + chunkSize > b.length) {
    return { ok: false, error: 'Truncated WebP VP8 bitstream header' };
  }
  const frameTag = b[dataOff] | (b[dataOff + 1] << 8) | (b[dataOff + 2] << 16);
  const frameType = frameTag & 0x01; // 0 = keyframe, 1 = interframe
  if (frameType !== 0) {
    return { ok: false, error: 'Malformed WebP VP8 bitstream: first frame must be a keyframe' };
  }
  const firstPartitionLen = (frameTag >>> 5) & 0x7ffff;
  if (10 + firstPartitionLen > chunkSize) {
    return { ok: false, error: `Truncated WebP VP8 partition0 (${10 + firstPartitionLen} > ${chunkSize})` };
  }
  if (b[dataOff + 3] !== 0x9d || b[dataOff + 4] !== 0x01 || b[dataOff + 5] !== 0x2a) {
    return { ok: false, error: 'Malformed WebP VP8 frame sync code' };
  }
  const width = b.readUInt16LE(dataOff + 6) & 0x3fff;
  const height = b.readUInt16LE(dataOff + 8) & 0x3fff;
  const dim = checkImageDimensions(width, height, 'webp');
  if (!dim.ok) return dim;
  return { ...dim, binaryDecodeLevel: 'stream_structure_verified' };
}

function validateWebpVp8lPayload(b, dataOff, chunkSize) {
  if (chunkSize <= 5 || dataOff + chunkSize > b.length || b[dataOff] !== 0x2f) {
    return { ok: false, error: 'Malformed WebP VP8L lossless header or empty entropy payload' };
  }
  const bits = b.readUInt32LE(dataOff + 1);
  const versionBits = (bits >>> 29) & 0x07;
  if (versionBits !== 0) {
    return { ok: false, error: `Unsupported WebP VP8L version bits (${versionBits}, expected 0)` };
  }
  const width = (bits & 0x3fff) + 1;
  const height = ((bits >>> 14) & 0x3fff) + 1;
  const dim = checkImageDimensions(width, height, 'webp');
  if (!dim.ok) return dim;

  // Reject degenerate all-zero / truncated entropy payloads (P1-15)
  const entropy = b.subarray(dataOff + 5, dataOff + chunkSize);
  if (entropy.length < 2 || !entropy.some((byte) => byte !== 0)) {
    return { ok: false, error: 'Malformed WebP VP8L: degenerate all-zero or truncated lossless bitstream' };
  }

  // LSB-first VP8L bitstream prefix validation (transforms, color cache, prefix code header)
  const totalBits = entropy.length * 8;
  let bitPos = 0;
  function readBits(n) {
    if (bitPos + n > totalBits) return -1;
    let val = 0;
    for (let i = 0; i < n; i++) {
      const byteIdx = (bitPos + i) >>> 3;
      const bitIdx = (bitPos + i) & 7;
      val |= ((entropy[byteIdx] >>> bitIdx) & 1) << i;
    }
    bitPos += n;
    return val;
  }

  const hasTransform = readBits(1);
  if (hasTransform < 0) return { ok: false, error: 'Truncated WebP VP8L transform header' };
  if (hasTransform === 1) {
    // Validate first transform type (0..3) and reject obviously truncated transform preamble
    const txType = readBits(2);
    if (txType < 0) return { ok: false, error: 'Truncated WebP VP8L transform type' };
    if (txType === 0 || txType === 1) {
      // Predictor or Color transform requires 3-bit sizeBits
      if (readBits(3) < 0) return { ok: false, error: 'Truncated WebP VP8L transform sizeBits' };
    } else if (txType === 3) {
      // Color indexing transform requires 8-bit colorTableSize
      if (readBits(8) < 0) return { ok: false, error: 'Truncated WebP VP8L color-indexing table size' };
    }
  } else {
    // No transforms: validate color cache bits (if present), meta-prefix flag, and first Huffman prefix header
    const useColorCache = readBits(1);
    if (useColorCache < 0) return { ok: false, error: 'Truncated WebP VP8L color-cache flag' };
    if (useColorCache === 1) {
      const cacheBits = readBits(4);
      if (cacheBits < 1 || cacheBits > 11) {
        return { ok: false, error: `Invalid WebP VP8L color_cache_bits=${cacheBits} (expected 1..11)` };
      }
    }
    const useMetaPrefix = readBits(1);
    if (useMetaPrefix < 0) return { ok: false, error: 'Truncated WebP VP8L meta-prefix flag' };
    if (useMetaPrefix === 0) {
      // First prefix code (green/length/cache) header must be readable
      const isSimpleCode = readBits(1);
      if (isSimpleCode < 0) return { ok: false, error: 'Truncated WebP VP8L Huffman prefix code header' };
      if (isSimpleCode === 1) {
        const numSymbolsMinus1 = readBits(1);
        const isFirst8Bits = readBits(1);
        if (numSymbolsMinus1 < 0 || isFirst8Bits < 0) {
          return { ok: false, error: 'Truncated WebP VP8L simple Huffman code' };
        }
        if (readBits(isFirst8Bits ? 8 : 1) < 0) {
          return { ok: false, error: 'Truncated WebP VP8L simple Huffman symbol0' };
        }
        if (numSymbolsMinus1 === 1 && readBits(8) < 0) {
          return { ok: false, error: 'Truncated WebP VP8L simple Huffman symbol1' };
        }
      } else {
        const numCodeLenCodes = readBits(4);
        if (numCodeLenCodes < 0) return { ok: false, error: 'Truncated WebP VP8L normal Huffman code header' };
      }
    }
  }

  return { ...dim, binaryDecodeLevel: 'stream_structure_verified' };
}

function computeSfntTableChecksum(buf, offset, length, isHead = false) {
  let sum = 0;
  const paddedLen = (length + 3) & ~3;
  for (let i = 0; i < paddedLen; i += 4) {
    // OpenType spec: head.checkSumAdjustment at bytes 8..11 is treated as 0 when computing head checksum
    if (isHead && i === 8) continue;
    const b0 = i < length ? buf[offset + i] : 0;
    const b1 = i + 1 < length ? buf[offset + i + 1] : 0;
    const b2 = i + 2 < length ? buf[offset + i + 2] : 0;
    const b3 = i + 3 < length ? buf[offset + i + 3] : 0;
    const word = ((b0 << 24) | (b1 << 16) | (b2 << 8) | b3) >>> 0;
    sum = (sum + word) >>> 0;
  }
  return sum;
}

export function parseImageStructure(buf, format) {
  const b = Buffer.isBuffer(buf) ? buf : Buffer.from(buf);
  if (format === 'png') {
    if (b.length < 33) return { ok: false, error: 'Truncated PNG: missing IHDR chunk' };
    const ihdrLen = b.readUInt32BE(8);
    const ihdrType = b.subarray(12, 16).toString('ascii');
    if (ihdrLen !== 13 || ihdrType !== 'IHDR') {
      return { ok: false, error: 'Malformed PNG: first chunk must be 13-byte IHDR' };
    }
    const width = b.readUInt32BE(16);
    const height = b.readUInt32BE(20);
    const bitDepth = b[24];
    const colorType = b[25];
    const compressionMethod = b[26];
    const filterMethod = b[27];
    const interlaceMethod = b[28];
    const validDepths = { 0: [1, 2, 4, 8, 16], 2: [8, 16], 3: [1, 2, 4, 8], 4: [8, 16], 6: [8, 16] };
    const channelsByColorType = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 };
    if (!validDepths[colorType] || !validDepths[colorType].includes(bitDepth)) {
      return { ok: false, error: `Malformed PNG IHDR: invalid colorType=${colorType} bitDepth=${bitDepth}` };
    }
    if (compressionMethod !== 0 || filterMethod !== 0 || (interlaceMethod !== 0 && interlaceMethod !== 1)) {
      return { ok: false, error: `Malformed PNG IHDR: invalid compression/filter/interlace (${compressionMethod}/${filterMethod}/${interlaceMethod})` };
    }
    const dimCheck = checkImageDimensions(width, height, 'png');
    if (!dimCheck.ok) return dimCheck;

    // Walk chunks to verify structure bounds, collect IDAT payloads, and require IEND
    let off = 8;
    let sawIdat = false;
    let sawIend = false;
    const idatChunks = [];
    while (off + 12 <= b.length) {
      const cLen = b.readUInt32BE(off);
      const cType = b.subarray(off + 4, off + 8).toString('ascii');
      if (off + 12 + cLen > b.length) {
        return { ok: false, error: `Truncated PNG chunk "${cType}"` };
      }
      if (cType === 'IDAT') {
        sawIdat = true;
        if (cLen > 0) idatChunks.push(b.subarray(off + 8, off + 8 + cLen));
      }
      if (cType === 'IEND') { sawIend = true; break; }
      off += 12 + cLen;
    }
    if (!sawIdat || !sawIend || idatChunks.length === 0) {
      return { ok: false, error: 'Malformed PNG: missing IDAT or IEND chunk' };
    }

    const channels = channelsByColorType[colorType];
    const approxRawBytes = height * (1 + Math.ceil((width * channels * bitDepth) / 8)) + 4096;
    if (approxRawBytes > MAX_PNG_UNCOMPRESSED_BYTES) {
      return { ok: false, error: `PNG uncompressed payload (${approxRawBytes} bytes) exceeds ${MAX_PNG_UNCOMPRESSED_BYTES} byte budget` };
    }
    let inflated;
    try {
      inflated = zlib.inflateSync(Buffer.concat(idatChunks), {
        maxOutputLength: Math.min(MAX_PNG_UNCOMPRESSED_BYTES, approxRawBytes + 65536),
      });
    } catch (err) {
      return { ok: false, error: `Corrupt PNG IDAT zlib stream: ${String(err?.message || err)}` };
    }
    const scanCheck = validatePngDecodedScanlines(inflated, width, height, channels, bitDepth, interlaceMethod);
    if (!scanCheck.ok) return scanCheck;
    return { ...dimCheck, binaryDecodeLevel: 'full_pixel_decode' };
  }

  if (format === 'jpeg') {
    if (b.length < 16 || b[0] !== 0xff || b[1] !== 0xd8) {
      return { ok: false, error: 'Malformed JPEG: missing SOI marker' };
    }
    let off = 2;
    let dimCheck = null;
    let sawSos = false;
    let sawEoi = false;
    let totalEntropyBytes = 0;
    const definedQuantTables = new Set();
    const definedDcTables = new Set();
    const definedAcTables = new Set();
    const sofComponents = new Map();

    while (off < b.length) {
      if (b[off] !== 0xff) {
        return { ok: false, error: `Malformed JPEG: expected 0xFF marker prefix at offset ${off}` };
      }
      while (off < b.length && b[off] === 0xff) off++;
      if (off >= b.length) return { ok: false, error: 'Truncated JPEG marker' };
      const marker = b[off++];
      if (marker === 0xd9) {
        sawEoi = true;
        break;
      }
      if (marker === 0x01 || (marker >= 0xd0 && marker <= 0xd7)) continue;
      if (off + 2 > b.length) return { ok: false, error: 'Truncated JPEG marker length' };
      const segLen = b.readUInt16BE(off);
      if (segLen < 2 || off + segLen > b.length) {
        return { ok: false, error: 'Truncated JPEG segment' };
      }
      const segEnd = off + segLen;

      // DQT: Parse every quantization table (Pq in {0,1}, Tq in 0..3, 64/128 bytes)
      if (marker === 0xdb) {
        let p = off + 2;
        if (p >= segEnd) return { ok: false, error: 'Empty JPEG DQT segment' };
        while (p < segEnd) {
          const pqTq = b[p++];
          const pq = (pqTq >>> 4) & 0x0f;
          const tq = pqTq & 0x0f;
          if ((pq !== 0 && pq !== 1) || tq > 3) {
            return { ok: false, error: `Invalid JPEG DQT precision/id (Pq=${pq}, Tq=${tq})` };
          }
          const tableBytes = pq === 0 ? 64 : 128;
          if (p + tableBytes > segEnd) {
            return { ok: false, error: `Truncated JPEG DQT table Tq=${tq}` };
          }
          const qSlice = b.subarray(p, p + tableBytes);
          if (!qSlice.some((v) => v !== 0)) {
            return { ok: false, error: `Invalid JPEG DQT table Tq=${tq}: all quantization values are zero` };
          }
          definedQuantTables.add(tq);
          p += tableBytes;
        }
      }

      // DHT: Parse every Huffman table (Tc in {0,1}, Th in 0..3, 16-byte Li counts, Kraft prefix-code check)
      if (marker === 0xc4) {
        let p = off + 2;
        if (p >= segEnd) return { ok: false, error: 'Empty JPEG DHT segment' };
        while (p < segEnd) {
          if (p + 17 > segEnd) {
            return { ok: false, error: 'Truncated JPEG DHT header' };
          }
          const tcTh = b[p++];
          const tc = (tcTh >>> 4) & 0x0f;
          const th = tcTh & 0x0f;
          if (tc > 1 || th > 3) {
            return { ok: false, error: `Invalid JPEG DHT class/id (Tc=${tc}, Th=${th})` };
          }
          let symCount = 0;
          let codeSpace = 0;
          for (let len = 1; len <= 16; len++) {
            const count = b[p++];
            symCount += count;
            codeSpace = (codeSpace << 1) + count;
            if (codeSpace > (1 << len)) {
              return { ok: false, error: `Invalid JPEG DHT Huffman code lengths (Kraft overflow at bitlen=${len})` };
            }
          }
          if (symCount > 256 || p + symCount > segEnd) {
            return { ok: false, error: `Truncated or oversized JPEG DHT symbol table (count=${symCount})` };
          }
          if (tc === 0) definedDcTables.add(th);
          else definedAcTables.add(th);
          p += symCount;
        }
      }

      const isSof = (marker >= 0xc0 && marker <= 0xc3)
        || (marker >= 0xc5 && marker <= 0xc7)
        || (marker >= 0xc9 && marker <= 0xcb)
        || (marker >= 0xcd && marker <= 0xcf);
      if (isSof) {
        if (segLen < 8) return { ok: false, error: 'Truncated JPEG SOF segment' };
        const height = b.readUInt16BE(off + 3);
        const width = b.readUInt16BE(off + 5);
        const numComp = b[off + 7];
        if (numComp < 1 || segLen !== 8 + numComp * 3) {
          return { ok: false, error: `Malformed JPEG SOF component table (numComp=${numComp}, segLen=${segLen})` };
        }
        const dc = checkImageDimensions(width, height, 'jpeg');
        if (!dc.ok) return dc;
        if (!dimCheck) dimCheck = dc;
        sofComponents.clear();
        for (let c = 0; c < numComp; c++) {
          const compId = b[off + 8 + c * 3];
          const hv = b[off + 9 + c * 3];
          const h = (hv >>> 4) & 0x0f;
          const v = hv & 0x0f;
          const tq = b[off + 10 + c * 3];
          if (h < 1 || h > 4 || v < 1 || v > 4 || tq > 3) {
            return { ok: false, error: `Malformed JPEG SOF component ${compId} (H=${h}, V=${v}, Tq=${tq})` };
          }
          sofComponents.set(compId, { h, v, tq });
        }
      }

      if (marker === 0xda) {
        if (!dimCheck || sofComponents.size === 0) {
          return { ok: false, error: 'Malformed JPEG: SOS encountered before valid SOF frame header' };
        }
        for (const [compId, comp] of sofComponents.entries()) {
          if (!definedQuantTables.has(comp.tq)) {
            return { ok: false, error: `Malformed JPEG: SOF component ${compId} references undefined DQT table Tq=${comp.tq}` };
          }
        }
        if (segLen < 8) return { ok: false, error: 'Truncated JPEG SOS header segment' };
        const sosComponents = b[off + 2];
        if (sosComponents < 1 || sosComponents > sofComponents.size || segLen !== 6 + 2 * sosComponents) {
          return { ok: false, error: `Malformed JPEG SOS header (components=${sosComponents}, segLen=${segLen})` };
        }
        const ss = b[off + 3 + sosComponents * 2];
        const se = b[off + 4 + sosComponents * 2];
        if (ss > 63 || se > 63 || ss > se) {
          return { ok: false, error: `Malformed JPEG SOS spectral selection (Ss=${ss}, Se=${se})` };
        }
        for (let c = 0; c < sosComponents; c++) {
          const cs = b[off + 3 + c * 2];
          const tdTa = b[off + 4 + c * 2];
          const td = (tdTa >>> 4) & 0x0f;
          const ta = tdTa & 0x0f;
          if (!sofComponents.has(cs)) {
            return { ok: false, error: `Malformed JPEG: SOS references unknown component id=${cs}` };
          }
          if (ss === 0 && !definedDcTables.has(td)) {
            return { ok: false, error: `Malformed JPEG: SOS component ${cs} references undefined DC Huffman table Td=${td}` };
          }
          if (se > 0 && !definedAcTables.has(ta)) {
            return { ok: false, error: `Malformed JPEG: SOS component ${cs} references undefined AC Huffman table Ta=${ta}` };
          }
        }
      }

      off = segEnd;
      if (marker === 0xda) {
        // SOS: scan entropy-coded data until next non-stuffed/non-RST marker (or EOI)
        sawSos = true;
        const scanStart = off;
        let foundNextMarker = false;
        while (off < b.length) {
          if (b[off] !== 0xff) {
            off++;
            continue;
          }
          const markerStart = off;
          while (off < b.length && b[off] === 0xff) off++;
          if (off >= b.length) {
            return { ok: false, error: 'Truncated JPEG entropy stream before EOI' };
          }
          const nextByte = b[off];
          if (nextByte === 0x00 || (nextByte >= 0xd0 && nextByte <= 0xd7)) {
            off++;
            continue;
          }
          totalEntropyBytes += markerStart - scanStart;
          off = markerStart;
          foundNextMarker = true;
          break;
        }
        if (!foundNextMarker) {
          return { ok: false, error: 'Truncated JPEG: missing EOI marker after SOS scan' };
        }
      }
    }
    if (!dimCheck) return { ok: false, error: 'Malformed JPEG: no SOF frame header found' };
    if (definedQuantTables.size === 0) return { ok: false, error: 'Malformed JPEG: missing DQT quantization table' };
    if (definedDcTables.size === 0 && definedAcTables.size === 0) {
      return { ok: false, error: 'Malformed JPEG: missing DHT Huffman table' };
    }
    if (!sawSos) return { ok: false, error: 'Malformed JPEG: missing SOS entropy scan segment' };
    if (totalEntropyBytes < 1) return { ok: false, error: 'Malformed JPEG: empty entropy-coded scan data after SOS' };
    if (!sawEoi) return { ok: false, error: 'Truncated JPEG: missing EOI (0xFFD9) trailer' };
    return { ...dimCheck, binaryDecodeLevel: 'stream_structure_verified' };
  }

  if (format === 'webp') {
    if (b.length < 20) return { ok: false, error: 'Truncated WebP container' };
    const riffSize = b.readUInt32LE(4);
    if (riffSize < 12 || riffSize + 8 > b.length) {
      return { ok: false, error: `Truncated WebP RIFF payload (declared ${riffSize + 8}, actual ${b.length})` };
    }
    const containerEnd = 8 + riffSize;
    const chunkType = b.subarray(12, 16).toString('ascii');
    const chunkSize = b.readUInt32LE(16);
    if (20 + chunkSize > containerEnd) {
      return { ok: false, error: `Truncated WebP chunk "${chunkType}"` };
    }
    if (chunkType === 'VP8 ') {
      return validateWebpVp8Payload(b, 20, chunkSize);
    }
    if (chunkType === 'VP8L') {
      return validateWebpVp8lPayload(b, 20, chunkSize);
    }
    if (chunkType === 'VP8X') {
      if (chunkSize !== 10 || b.length < 30) {
        return { ok: false, error: 'Malformed WebP VP8X extended header' };
      }
      const flags = b[20];
      const isAnimated = Boolean(flags & 0x02);
      const canvasW = 1 + (b[24] | (b[25] << 8) | (b[26] << 16));
      const canvasH = 1 + (b[27] | (b[28] << 8) | (b[29] << 16));
      const dimCheck = checkImageDimensions(canvasW, canvasH, 'webp');
      if (!dimCheck.ok) return dimCheck;

      // Never return early on VP8X: walk all remaining RIFF chunks and verify real frame payload
      let off = 20 + chunkSize + (chunkSize & 1);
      let sawValidImageFrame = false;
      let sawAnim = false;
      let sawValidAnmf = false;
      while (off < containerEnd) {
        if (off + 8 > containerEnd) {
          return { ok: false, error: 'Truncated WebP sub-chunk header after VP8X' };
        }
        const subType = b.subarray(off, off + 4).toString('ascii');
        const subSize = b.readUInt32LE(off + 4);
        const dataOff = off + 8;
        if (dataOff + subSize > containerEnd) {
          return { ok: false, error: `Truncated WebP chunk "${subType}" inside VP8X container` };
        }
        if (subType === 'VP8 ') {
          const v = validateWebpVp8Payload(b, dataOff, subSize);
          if (!v.ok) return v;
          sawValidImageFrame = true;
        } else if (subType === 'VP8L') {
          const v = validateWebpVp8lPayload(b, dataOff, subSize);
          if (!v.ok) return v;
          sawValidImageFrame = true;
        } else if (subType === 'ANIM') {
          if (subSize < 6) return { ok: false, error: 'Malformed WebP ANIM chunk' };
          sawAnim = true;
        } else if (subType === 'ANMF') {
          if (subSize < 24) return { ok: false, error: 'Malformed WebP ANMF frame chunk' };
          // ANMF has 16-byte header followed by sub-chunks (VP8 / VP8L / ALPH)
          let fOff = dataOff + 16;
          const fEnd = dataOff + subSize;
          let frameHasBitstream = false;
          while (fOff + 8 <= fEnd) {
            const ft = b.subarray(fOff, fOff + 4).toString('ascii');
            const fsLen = b.readUInt32LE(fOff + 4);
            if (fOff + 8 + fsLen > fEnd) {
              return { ok: false, error: `Truncated WebP ANMF sub-chunk "${ft}"` };
            }
            if (ft === 'VP8 ') {
              const v = validateWebpVp8Payload(b, fOff + 8, fsLen);
              if (!v.ok) return v;
              frameHasBitstream = true;
            } else if (ft === 'VP8L') {
              const v = validateWebpVp8lPayload(b, fOff + 8, fsLen);
              if (!v.ok) return v;
              frameHasBitstream = true;
            }
            fOff += 8 + fsLen + (fsLen & 1);
          }
          if (!frameHasBitstream) {
            return { ok: false, error: 'WebP ANMF chunk missing valid VP8/VP8L bitstream' };
          }
          sawValidAnmf = true;
        }
        off = dataOff + subSize + (subSize & 1);
      }

      if (isAnimated) {
        if (!sawAnim || !sawValidAnmf) {
          return { ok: false, error: 'WebP animated VP8X container missing valid ANIM/ANMF frame chunks' };
        }
      } else if (!sawValidImageFrame) {
        return { ok: false, error: 'WebP VP8X container missing valid VP8/VP8L image frame chunk' };
      }
      return { ...dimCheck, binaryDecodeLevel: 'stream_structure_verified' };
    }
    return { ok: false, error: `Unsupported WebP chunk "${chunkType}"` };
  }

  return { ok: false, error: 'Unsupported raster image format: ' + format };
}

export function parseFontStructure(buf, format) {
  const b = Buffer.isBuffer(buf) ? buf : Buffer.from(buf);
  if (format === 'ttf' || format === 'otf') {
    if (b.length < 12) return { ok: false, error: 'Truncated SFNT header (< 12 bytes)' };
    const tag4 = b.subarray(0, 4).toString('ascii');
    const isTtfSig = (b[0] === 0x00 && b[1] === 0x01 && b[2] === 0x00 && b[3] === 0x00) || tag4 === 'true';
    const isOtfSig = tag4 === 'OTTO';
    if (format === 'ttf' && !isTtfSig) return { ok: false, error: 'Invalid TTF sfntVersion signature' };
    if (format === 'otf' && !isOtfSig) return { ok: false, error: 'Invalid OTF sfntVersion signature' };

    const numTables = b.readUInt16BE(4);
    if (numTables < 1 || numTables > 512) {
      return { ok: false, error: `Invalid SFNT numTables=${numTables}` };
    }
    const dirEnd = 12 + numTables * 16;
    if (dirEnd > b.length) {
      return { ok: false, error: `Truncated SFNT table directory (need ${dirEnd}, have ${b.length})` };
    }

    const tables = new Map();
    for (let i = 0; i < numTables; i++) {
      const recOff = 12 + i * 16;
      const tag = b.subarray(recOff, recOff + 4).toString('ascii');
      if (tables.has(tag)) {
        return { ok: false, error: `Duplicate SFNT table tag "${tag}" in table directory` };
      }
      const checkSum = b.readUInt32BE(recOff + 4);
      const offset = b.readUInt32BE(recOff + 8);
      const length = b.readUInt32BE(recOff + 12);
      if (offset < dirEnd || length === 0 || offset + length > b.length) {
        return { ok: false, error: `SFNT table "${tag}" out of bounds (offset=${offset}, length=${length}, file=${b.length})` };
      }
      const computedCheckSum = computeSfntTableChecksum(b, offset, length, tag === 'head');
      if (checkSum !== computedCheckSum) {
        return {
          ok: false,
          error: `SFNT table "${tag}" checksum mismatch (declared 0x${checkSum.toString(16)}, computed 0x${computedCheckSum.toString(16)})`,
        };
      }
      tables.set(tag, { offset, length, checkSum });
    }

    for (const reqTag of ['head', 'hhea', 'maxp', 'name', 'cmap', 'hmtx']) {
      if (!tables.has(reqTag)) {
        return { ok: false, error: `SFNT font missing required table "${reqTag}"` };
      }
    }
    if (format === 'otf' && !tables.has('CFF ') && !tables.has('CFF2')) {
      return { ok: false, error: 'OTF font missing required CFF/CFF2 outline table' };
    }
    const hasTrueTypeOutlines = tables.has('glyf') && tables.has('loca');
    if (format === 'ttf' && !hasTrueTypeOutlines && !tables.has('CFF ')) {
      return { ok: false, error: 'TTF font missing required glyf/loca outline tables' };
    }

    // Verify outline table payload is non-empty and not all-zero placeholder bytes
    const outlineTag = format === 'otf'
      ? (tables.has('CFF ') ? 'CFF ' : 'CFF2')
      : (hasTrueTypeOutlines ? 'glyf' : 'CFF ');
    const outlineTbl = tables.get(outlineTag);
    const outlineSlice = b.subarray(outlineTbl.offset, outlineTbl.offset + outlineTbl.length);
    if (!outlineSlice.some((byte) => byte !== 0)) {
      return { ok: false, error: `SFNT outline table "${outlineTag}" contains only zero placeholder bytes` };
    }

    const head = tables.get('head');
    if (head.length < 54) {
      return { ok: false, error: 'SFNT "head" table too short (< 54 bytes)' };
    }
    const headMagic = b.readUInt32BE(head.offset + 12);
    if (headMagic !== 0x5f0f3cf5) {
      return { ok: false, error: `Invalid SFNT head.magicNumber: 0x${headMagic.toString(16)}` };
    }
    const unitsPerEm = b.readUInt16BE(head.offset + 18);
    if (unitsPerEm < 16 || unitsPerEm > 16384) {
      return { ok: false, error: `Invalid SFNT head.unitsPerEm=${unitsPerEm} (expected 16..16384)` };
    }
    const indexToLocFormat = b.readInt16BE(head.offset + 50);
    if (indexToLocFormat !== 0 && indexToLocFormat !== 1) {
      return { ok: false, error: `Invalid SFNT head.indexToLocFormat=${indexToLocFormat} (expected 0 or 1)` };
    }

    const maxp = tables.get('maxp');
    if (maxp.length < 6) {
      return { ok: false, error: 'SFNT "maxp" table too short (< 6 bytes)' };
    }
    const maxpVersion = b.readUInt32BE(maxp.offset);
    const numGlyphs = b.readUInt16BE(maxp.offset + 4);
    if (numGlyphs < 1) {
      return { ok: false, error: 'SFNT maxp.numGlyphs must be >= 1' };
    }
    if (format === 'ttf' && hasTrueTypeOutlines) {
      if (maxpVersion !== 0x00010000 || maxp.length < 32) {
        return { ok: false, error: `Invalid TTF maxp version 0x${maxpVersion.toString(16)} or length ${maxp.length} (expected 0x00010000, >= 32 bytes)` };
      }
      const loca = tables.get('loca');
      const expectedLocaMin = (numGlyphs + 1) * (indexToLocFormat === 0 ? 2 : 4);
      if (loca.length < expectedLocaMin) {
        return { ok: false, error: `SFNT "loca" table too short (${loca.length} < ${expectedLocaMin} for numGlyphs=${numGlyphs}, indexToLocFormat=${indexToLocFormat})` };
      }
    } else if (format === 'otf') {
      // P1-15: OTF (CFF/CFF2) strictly requires maxp version 0.5 (0x00005000)
      if (maxpVersion !== 0x00005000) {
        return { ok: false, error: `Invalid OTF maxp version 0x${maxpVersion.toString(16)} (expected 0x00005000)` };
      }
    }

    const hhea = tables.get('hhea');
    if (hhea.length < 36) {
      return { ok: false, error: 'SFNT "hhea" table too short (< 36 bytes)' };
    }
    const numberOfHMetrics = b.readUInt16BE(hhea.offset + 34);
    if (numberOfHMetrics < 1 || numberOfHMetrics > numGlyphs) {
      return { ok: false, error: `Invalid SFNT hhea.numberOfHMetrics=${numberOfHMetrics} (numGlyphs=${numGlyphs})` };
    }

    const hmtx = tables.get('hmtx');
    const minHmtxLen = numberOfHMetrics * 4 + (numGlyphs - numberOfHMetrics) * 2;
    if (hmtx.length < minHmtxLen) {
      return { ok: false, error: `SFNT "hmtx" table too short (${hmtx.length} < ${minHmtxLen})` };
    }

    return {
      ok: true,
      format,
      numTables,
      unitsPerEm,
      numGlyphs,
      numberOfHMetrics,
      binaryDecodeLevel: 'full_sfnt_checksum_verified',
    };
  }

  if (format === 'woff2') {
    // P1-15: Pure zero-dependency Node runtime lacks a full WOFF2 Brotli-SFNT reconstructor.
    // Explicitly reject WOFF2 rather than approving unverified compressed payloads.
    return {
      ok: false,
      code: 'R2_WOFF2_UNSUPPORTED_DECODE',
      error: 'WOFF2 full Brotli-SFNT decode is not supported in zero-dependency runtime; please use structurally verified .ttf or .otf fonts',
    };
  }

  return { ok: false, error: 'Unsupported font format: ' + format };
}

export function validateBinaryAssetMagic(buf, expectedExtOrMime, opts = {}) {
  const b = Buffer.isBuffer(buf) ? buf : (buf instanceof Uint8Array ? Buffer.from(buf) : null);
  if (!b || b.length === 0) {
    return { ok: false, detected: 'unknown', expected: normalizeAssetFormat(expectedExtOrMime), error: 'Empty binary buffer' };
  }
  const expected = normalizeAssetFormat(expectedExtOrMime);
  if (expected === 'unknown') {
    return { ok: false, detected: detectBinaryMagic(b), expected, error: 'Unsupported asset format: ' + expectedExtOrMime };
  }
  if (expected === 'license') {
    const detected = detectBinaryMagic(b);
    if (detected !== 'unknown') {
      return { ok: false, detected, expected, error: 'License text file contains binary signature: ' + detected };
    }
    if (b.includes(0)) {
      return { ok: false, detected: 'binary', expected, error: 'License file contains NUL bytes' };
    }
    return { ok: true, detected: 'license', expected };
  }
  const detected = detectBinaryMagic(b);
  if (detected !== expected) {
    return {
      ok: false,
      detected,
      expected,
      error: `Magic-byte mismatch: declared ${expected}, detected ${detected}`,
    };
  }
  if (expected === 'png' || expected === 'jpeg' || expected === 'webp') {
    const st = parseImageStructure(b, expected);
    if (!st.ok) return { ok: false, detected, expected, code: st.code, error: st.error };
    return { ok: true, detected, expected, width: st.width, height: st.height, binaryDecodeLevel: st.binaryDecodeLevel };
  }
  if (expected === 'ttf' || expected === 'otf' || expected === 'woff2') {
    const st = parseFontStructure(b, expected);
    if (!st.ok) return { ok: false, detected, expected, code: st.code, error: st.error };
    return { ok: true, detected, expected, ...st };
  }
  return { ok: true, detected, expected };
}

export function decodeBase64DataUri(raw, maxBytes = MAX_IMPORT_ASSETS_BYTES, opts = {}) {
  const strictBase64 = opts.strictBase64 === true;
  const s = typeof raw === 'string' ? raw : '';
  const trimmed = strictBase64 ? s : s.trim();
  const m = /^data:([a-z0-9.+_-]+\/[a-z0-9.+_-]+)(?:;[a-z0-9=._-]+)*;base64,([\s\S]+)$/i.exec(trimmed);
  if (!m) {
    return { ok: false, error: 'Invalid base64 data URI' };
  }
  const mime = m[1].toLowerCase();
  const format = normalizeAssetFormat(mime);
  if (format === 'unknown') {
    return { ok: false, error: 'Unsupported data URI MIME type: ' + mime };
  }
  const rawB64 = m[2];
  if (strictBase64 && /\s/.test(rawB64)) {
    return { ok: false, error: 'Non-canonical base64: whitespace is forbidden in v1.1 data URIs' };
  }
  const b64 = strictBase64 ? rawB64 : rawB64.replace(/\s+/g, '');
  if (!b64 || b64.length % 4 !== 0 || !/^[A-Za-z0-9+/]+={0,2}$/.test(b64)) {
    return { ok: false, error: 'Malformed base64 payload' };
  }
  const approx = Math.floor((b64.length * 3) / 4);
  if (approx > maxBytes + 4) {
    return { ok: false, error: `Asset size exceeds limit (${maxBytes} bytes)` };
  }
  const buf = Buffer.from(b64, 'base64');
  if (!buf.length) {
    return { ok: false, error: 'Decoded asset is empty' };
  }
  if (strictBase64 && buf.toString('base64') !== b64) {
    return { ok: false, error: 'Non-canonical base64 padding or trailing bits in v1.1 data URI' };
  }
  if (buf.length > maxBytes) {
    return { ok: false, error: `Asset size ${buf.length} exceeds limit (${maxBytes} bytes)` };
  }
  const magic = validateBinaryAssetMagic(buf, format);
  if (!magic.ok) {
    return { ok: false, error: magic.error, mime, format, detected: magic.detected };
  }
  return {
    ok: true,
    mime,
    format,
    buf,
    sizeBytes: buf.length,
    width: magic.width,
    height: magic.height,
    sha256: crypto.createHash('sha256').update(buf).digest('hex'),
  };
}

// ── Strict Single-Root Closed-Tree SVG Parser & Role-Based Sanitizer ────────

function decodeXmlEntities(str) {
  return String(str || '')
    .replace(/&#x([0-9a-fA-F]+);/g, (_, hex) => {
      const cp = parseInt(hex, 16);
      return Number.isFinite(cp) && cp > 0 && cp <= 0x10ffff ? String.fromCodePoint(cp) : '';
    })
    .replace(/&#(\d+);/g, (_, dec) => {
      const cp = parseInt(dec, 10);
      return Number.isFinite(cp) && cp > 0 && cp <= 0x10ffff ? String.fromCodePoint(cp) : '';
    })
    .replace(/&quot;/gi, '"')
    .replace(/&apos;/gi, "'")
    .replace(/&lt;/gi, '<')
    .replace(/&gt;/gi, '>')
    .replace(/&amp;/gi, '&');
}

function escapeXmlAttr(str) {
  return String(str)
    .replace(/&/g, '&amp;')
    .replace(/"/g, '&quot;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;');
}

function escapeXmlText(str) {
  return String(str)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;');
}

function parseTagAttributesStrict(attrChunk) {
  const attrs = [];
  const errors = [];
  const seenLower = new Set();
  let i = 0;
  const len = attrChunk.length;
  while (i < len) {
    while (i < len && /\s/.test(attrChunk[i])) i++;
    if (i >= len) break;
    const nameStart = i;
    while (i < len && !/[\s=/>]/.test(attrChunk[i])) i++;
    const name = attrChunk.slice(nameStart, i);
    if (!name) {
      errors.push({ code: 'SVG_MALFORMED_ATTR', message: 'Malformed attribute syntax in SVG tag' });
      break;
    }
    const nameLower = name.toLowerCase();
    if (seenLower.has(nameLower)) {
      errors.push({ code: 'SVG_DUPLICATE_ATTRIBUTE', message: `Duplicate attribute "${name}" on SVG element` });
    }
    seenLower.add(nameLower);
    while (i < len && /\s/.test(attrChunk[i])) i++;
    let value = '';
    if (i < len && attrChunk[i] === '=') {
      i++;
      while (i < len && /\s/.test(attrChunk[i])) i++;
      if (i < len && (attrChunk[i] === '"' || attrChunk[i] === "'")) {
        const quote = attrChunk[i++];
        const valStart = i;
        while (i < len && attrChunk[i] !== quote) i++;
        if (i >= len) {
          errors.push({ code: 'SVG_UNTERMINATED_ATTR', message: `Unterminated quote for attribute "${name}"` });
          break;
        }
        value = attrChunk.slice(valStart, i);
        i++;
      } else {
        errors.push({ code: 'SVG_UNQUOTED_ATTR', message: `Attribute "${name}" must be quoted in strict XML` });
        const valStart = i;
        while (i < len && !/[\s>]/.test(attrChunk[i])) i++;
        value = attrChunk.slice(valStart, i);
      }
    } else {
      errors.push({ code: 'SVG_MALFORMED_ATTR', message: `Attribute "${name}" missing "=" value` });
    }
    attrs.push({ name, value });
  }
  return { attrs, errors };
}

function inspectDangerousValue(rawValue) {
  const decoded = decodeXmlEntities(rawValue).replace(/[\x00-\x1f\x7f]+/g, '').trim();
  const compact = decoded.replace(/\s+/g, '');
  const hits = [];
  if (/javascript\s*:/i.test(decoded) || /javascript:/i.test(compact)) {
    hits.push({ code: 'SVG_JAVASCRIPT_URI', message: 'javascript: URI is forbidden in SVG' });
  }
  if (/vbscript\s*:/i.test(decoded) || /vbscript:/i.test(compact)) {
    hits.push({ code: 'SVG_VBSCRIPT_URI', message: 'vbscript: URI is forbidden in SVG' });
  }
  if (/data\s*:\s*text\/html/i.test(decoded) || /data:text\/html/i.test(compact)) {
    hits.push({ code: 'SVG_DATA_HTML_URI', message: 'data:text/html URI is forbidden in SVG' });
  }
  if (/data\s*:\s*application\//i.test(decoded) || /data\s*:\s*image\/svg\+xml/i.test(decoded)) {
    hits.push({ code: 'SVG_DANGEROUS_DATA_URI', message: 'Executable or nested SVG data URI is forbidden' });
  }
  if (/(?:https?:\/\/|file:\/\/|ftp:\/\/|^\/\/)/i.test(decoded)) {
    hits.push({ code: 'SVG_EXTERNAL_URL_FORBIDDEN', message: 'External URL reference is forbidden in SVG (SSRF guard)' });
  }
  if (/@import\b/i.test(decoded) || /\bexpression\s*\(/i.test(decoded) || /-moz-binding/i.test(decoded) || /\bbehavior\s*:/i.test(decoded)) {
    hits.push({ code: 'SVG_CSS_INJECTION_FORBIDDEN', message: 'Dangerous CSS directive (@import/expression) is forbidden in SVG' });
  }
  if (/\burl\s*\(\s*['"]?\s*(?!#)/i.test(decoded)) {
    hits.push({ code: 'SVG_EXTERNAL_CSS_URL', message: 'Non-local CSS url(...) is forbidden in SVG' });
  }
  if (hasHostAbsolutePath(decoded)) {
    hits.push({ code: 'SVG_HOST_PATH_FORBIDDEN', message: 'Host absolute path detected inside SVG' });
  }
  return hits;
}

function countPathCommands(d) {
  const matches = String(d || '').match(/[MmZzLlHhVvCcSsQqTtAa]/g);
  return matches ? matches.length : 0;
}

function serializeSvgNode(node) {
  const attrStr = node.attrs.length
    ? ' ' + node.attrs.map((a) => `${a.name}="${escapeXmlAttr(a.value)}"`).join(' ')
    : '';
  if (!node.children.length && !node.text) {
    return `<${node.tag}${attrStr}/>`;
  }
  const inner = (node.text ? escapeXmlText(node.text) : '')
    + node.children.map((ch) => serializeSvgNode(ch)).join('');
  return `<${node.tag}${attrStr}>${inner}</${node.tag}>`;
}

export function sanitizeThemeSvg(svgInput, opts = {}) {
  const maxBytes = Number.isFinite(opts.maxBytes) ? opts.maxBytes : MAX_SVG_BYTES;
  const maxNodes = Number.isFinite(opts.maxNodes) ? opts.maxNodes : MAX_SVG_NODES;
  const maxDepth = Number.isFinite(opts.maxDepth) ? opts.maxDepth : MAX_SVG_DEPTH;
  const maxPathCommands = Number.isFinite(opts.maxPathCommands) ? opts.maxPathCommands : MAX_SVG_PATH_COMMANDS;
  const role = opts.role || (opts.allowGradients === false ? 'icon' : 'scene');
  const allowSceneExtras = role !== 'icon' && opts.allowGradients !== false;
  const requireXmlns = opts.requireXmlns !== false;
  const requireViewBox = opts.requireViewBox !== false;

  const violations = [];
  const strippedElements = [];
  const strippedAttributes = [];

  if (typeof svgInput !== 'string' && !Buffer.isBuffer(svgInput)) {
    return {
      ok: false,
      sanitizedSvg: '',
      violations: [{ code: 'SVG_INVALID_TYPE', message: 'SVG input must be a string or Buffer' }],
      strippedElements,
      strippedAttributes,
      stats: { bytes: 0, nodeCount: 0, maxDepth: 0, pathCommands: 0 },
    };
  }

  const text = (Buffer.isBuffer(svgInput) ? svgInput.toString('utf8') : svgInput).replace(/^\uFEFF/, '');
  const bytes = Buffer.byteLength(text, 'utf8');
  if (bytes === 0) {
    return {
      ok: false,
      sanitizedSvg: '',
      violations: [{ code: 'SVG_EMPTY', message: 'SVG payload is empty' }],
      strippedElements,
      strippedAttributes,
      stats: { bytes: 0, nodeCount: 0, maxDepth: 0, pathCommands: 0 },
    };
  }
  if (bytes > maxBytes) {
    return {
      ok: false,
      sanitizedSvg: '',
      violations: [{ code: 'SVG_OVERSIZED', message: `SVG size ${bytes} bytes exceeds ${maxBytes} bytes limit` }],
      strippedElements,
      strippedAttributes,
      stats: { bytes, nodeCount: 0, maxDepth: 0, pathCommands: 0 },
    };
  }

  if (/<!\s*(?:DOCTYPE|ENTITY|ELEMENT|ATTLIST)/i.test(text)) {
    violations.push({ code: 'SVG_DTD_FORBIDDEN', message: 'DTD/ENTITY declarations are forbidden in SVG' });
  }
  if (/<!\[CDATA\[/i.test(text)) {
    violations.push({ code: 'SVG_CDATA_FORBIDDEN', message: 'CDATA sections are forbidden in SVG' });
  }

  let pos = 0;
  const len = text.length;
  const stack = [];
  let root = null;
  let rootClosed = false;
  let rootHasValidXmlns = false;
  let rootHasValidViewBox = false;
  let rootHadInvalidViewBox = false;
  let rootWidthNum = null;
  let rootHeightNum = null;
  let totalNodes = 0;
  let observedMaxDepth = 0;
  let totalPathCommands = 0;
  let skipDepth = 0;
  let skipTagLower = '';
  let insideStyle = false;

  while (pos < len) {
    const lt = text.indexOf('<', pos);
    if (lt === -1) {
      const tail = text.slice(pos).trim();
      if (tail) {
        if (insideStyle) {
          for (const h of inspectDangerousValue(tail)) violations.push(h);
        } else {
          violations.push({ code: 'SVG_TRAILING_CONTENT', message: 'Unexpected trailing text outside <svg> root' });
        }
      }
      break;
    }
    if (lt > pos) {
      const txt = text.slice(pos, lt);
      if (insideStyle) {
        for (const h of inspectDangerousValue(txt)) violations.push(h);
      } else if (skipDepth === 0) {
        if (stack.length === 0 && txt.trim()) {
          violations.push({ code: 'SVG_TEXT_OUTSIDE_ROOT', message: 'Text outside <svg> root is forbidden' });
        } else if (stack.length > 0) {
          const cur = stack[stack.length - 1];
          if (allowSceneExtras && (cur.tagLower === 'title' || cur.tagLower === 'desc')) {
            const cleanTxt = txt.trim();
            if (cleanTxt) {
              for (const h of inspectDangerousValue(cleanTxt)) violations.push(h);
              cur.text += cleanTxt;
            }
          }
        }
      }
    }

    if (text.startsWith('<!--', lt)) {
      const end = text.indexOf('-->', lt + 4);
      if (end === -1) {
        violations.push({ code: 'SVG_MALFORMED_COMMENT', message: 'Unterminated XML comment' });
        break;
      }
      pos = end + 3;
      continue;
    }

    if (text.startsWith('<?', lt)) {
      const end = text.indexOf('?>', lt + 2);
      if (end === -1) {
        violations.push({ code: 'SVG_MALFORMED_PI', message: 'Unterminated processing instruction' });
        break;
      }
      const piBody = text.slice(lt + 2, end).trim();
      if (!/^xml\b/i.test(piBody)) {
        violations.push({ code: 'SVG_PI_FORBIDDEN', message: 'Non-XML processing instruction is forbidden' });
      }
      pos = end + 2;
      continue;
    }

    if (text.startsWith('<!', lt)) {
      if (text.startsWith('<![CDATA[', lt)) {
        const end = text.indexOf(']]>', lt + 9);
        if (end === -1) {
          violations.push({ code: 'SVG_MALFORMED_TAG', message: 'Unterminated CDATA section' });
          break;
        }
        for (const h of inspectDangerousValue(text.slice(lt + 9, end))) violations.push(h);
        pos = end + 3;
        continue;
      }
      const end = text.indexOf('>', lt + 2);
      if (end === -1) {
        violations.push({ code: 'SVG_MALFORMED_TAG', message: 'Unterminated XML declaration' });
        break;
      }
      pos = end + 1;
      continue;
    }

    let gt = lt + 1;
    let quoteChar = '';
    while (gt < len) {
      const ch = text[gt];
      if (quoteChar) {
        if (ch === quoteChar) quoteChar = '';
      } else if (ch === '"' || ch === "'") {
        quoteChar = ch;
      } else if (ch === '>') {
        break;
      }
      gt++;
    }
    if (gt >= len || quoteChar) {
      violations.push({ code: 'SVG_MALFORMED_TAG', message: 'Unterminated XML tag or attribute quote' });
      break;
    }

    const rawTagInner = text.slice(lt + 1, gt).trim();
    pos = gt + 1;

    if (!rawTagInner) {
      violations.push({ code: 'SVG_MALFORMED_TAG', message: 'Empty XML tag' });
      continue;
    }

    if (rawTagInner.startsWith('/')) {
      const closeTag = rawTagInner.slice(1).trim().toLowerCase();
      if (skipDepth > 0) {
        if (closeTag === skipTagLower) {
          skipDepth--;
          if (skipDepth === 0) {
            skipTagLower = '';
            insideStyle = false;
          }
        }
        continue;
      }
      if (stack.length === 0 || stack[stack.length - 1].tagLower !== closeTag) {
        violations.push({ code: 'SVG_UNMATCHED_CLOSING_TAG', message: `Unmatched closing tag </${closeTag}>` });
        continue;
      }
      stack.pop();
      if (stack.length === 0 && root) rootClosed = true;
      continue;
    }

    const selfClosing = rawTagInner.endsWith('/');
    const tagBody = selfClosing ? rawTagInner.slice(0, -1).trim() : rawTagInner;
    const spIdx = tagBody.search(/\s/);
    const rawTagName = spIdx === -1 ? tagBody : tagBody.slice(0, spIdx);
    const attrChunk = spIdx === -1 ? '' : tagBody.slice(spIdx + 1);
    const tagLower = rawTagName.toLowerCase();

    if (skipDepth > 0) {
      if (!selfClosing && tagLower === skipTagLower) skipDepth++;
      continue;
    }

    if (rootClosed) {
      violations.push({ code: 'SVG_MULTIPLE_ROOTS', message: `Unexpected element <${rawTagName}> after closing </svg> root` });
      if (!selfClosing) {
        skipDepth = 1;
        skipTagLower = tagLower;
      }
      continue;
    }

    const { attrs: parsedAttrs, errors: attrErrors } = parseTagAttributesStrict(attrChunk);
    for (const ae of attrErrors) violations.push(ae);

    const isAllowedEl = ALLOWED_SVG_CORE_ELEMENTS.has(tagLower)
      || (allowSceneExtras && ALLOWED_SVG_SCENE_EXTRA_ELEMENTS.has(tagLower));

    if (!isAllowedEl) {
      strippedElements.push(rawTagName);
      if (tagLower === 'script') {
        violations.push({ code: 'SVG_SCRIPT_FORBIDDEN', message: '<script> element is forbidden in SVG' });
      } else if (tagLower === 'foreignobject') {
        violations.push({ code: 'SVG_FOREIGN_OBJECT_FORBIDDEN', message: '<foreignObject> element is forbidden in SVG' });
      } else if (tagLower === 'image' || tagLower === 'use' || tagLower === 'feimage') {
        violations.push({ code: 'SVG_EXTERNAL_REF_ELEMENT', message: `<${rawTagName}> element is forbidden in SVG (SSRF/external reference risk)` });
      } else if (tagLower === 'style') {
        violations.push({ code: 'SVG_STYLE_ELEMENT_FORBIDDEN', message: '<style> element is forbidden in SVG' });
      } else if (FORBIDDEN_SVG_ELEMENTS.has(tagLower)) {
        violations.push({ code: 'SVG_FORBIDDEN_ELEMENT', message: `Forbidden SVG element: <${rawTagName}>` });
      } else {
        violations.push({ code: 'SVG_UNSUPPORTED_ELEMENT', message: `Unsupported SVG element outside safe subset: <${rawTagName}>` });
      }

      for (const a of parsedAttrs) {
        const aLower = a.name.toLowerCase();
        if (aLower.startsWith('on')) {
          violations.push({ code: 'SVG_EVENT_HANDLER_FORBIDDEN', message: `Event attribute "${a.name}" is forbidden` });
        }
        for (const h of inspectDangerousValue(a.value)) {
          violations.push(h);
        }
      }

      if (!selfClosing) {
        skipDepth = 1;
        skipTagLower = tagLower;
        insideStyle = tagLower === 'style';
      }
      continue;
    }

    totalNodes++;
    if (totalNodes > maxNodes) {
      violations.push({ code: 'SVG_TOO_MANY_NODES', message: `SVG node count exceeds limit (${maxNodes})` });
      break;
    }

    const depth = stack.length + 1;
    if (depth > observedMaxDepth) observedMaxDepth = depth;
    if (depth > maxDepth) {
      violations.push({ code: 'SVG_MAX_DEPTH_EXCEEDED', message: `SVG nesting depth ${depth} exceeds limit (${maxDepth})` });
      if (!selfClosing) {
        skipDepth = 1;
        skipTagLower = tagLower;
      }
      continue;
    }

    const cleanAttrs = [];
    for (const a of parsedAttrs) {
      const aLower = a.name.toLowerCase();
      if (aLower.startsWith('on')) {
        strippedAttributes.push(a.name);
        violations.push({ code: 'SVG_EVENT_HANDLER_FORBIDDEN', message: `Event handler attribute "${a.name}" is forbidden in SVG` });
        continue;
      }
      if (aLower === 'href' || aLower === 'xlink:href' || aLower.endsWith(':href')) {
        strippedAttributes.push(a.name);
        violations.push({ code: 'SVG_HREF_FORBIDDEN', message: `Attribute "${a.name}" is forbidden in SVG` });
        for (const h of inspectDangerousValue(a.value)) violations.push(h);
        continue;
      }
      if (aLower === 'style') {
        strippedAttributes.push(a.name);
        const cssHits = inspectDangerousValue(a.value);
        if (cssHits.length) {
          for (const h of cssHits) violations.push(h);
        } else {
          violations.push({ code: 'SVG_INLINE_STYLE_FORBIDDEN', message: 'Inline style attribute is forbidden in static SVG subset' });
        }
        continue;
      }
      if (aLower === 'xmlns') {
        const nsVal = decodeXmlEntities(a.value).trim();
        if (nsVal !== 'http://www.w3.org/2000/svg') {
          strippedAttributes.push(a.name);
          violations.push({ code: 'SVG_EXTERNAL_URL_FORBIDDEN', message: `Unsupported XML namespace "${nsVal}" (only http://www.w3.org/2000/svg allowed)` });
          continue;
        }
        if (!root && tagLower === 'svg') rootHasValidXmlns = true;
        cleanAttrs.push({ name: 'xmlns', value: 'http://www.w3.org/2000/svg' });
        continue;
      }
      if (aLower.startsWith('xmlns:')) {
        strippedAttributes.push(a.name);
        violations.push({ code: 'SVG_UNKNOWN_NAMESPACE', message: `Extra XML namespace "${a.name}" is forbidden in static SVG subset` });
        continue;
      }
      const valueHits = inspectDangerousValue(a.value);
      if (valueHits.length > 0) {
        strippedAttributes.push(a.name);
        for (const h of valueHits) violations.push(h);
        continue;
      }
      const attrAllowed = ALLOWED_SVG_CORE_ATTRIBUTES.has(aLower)
        || (allowSceneExtras && ALLOWED_SVG_SCENE_EXTRA_ATTRIBUTES.has(aLower));
      if (!attrAllowed) {
        strippedAttributes.push(a.name);
        violations.push({ code: 'SVG_UNSUPPORTED_ATTRIBUTE', message: `Attribute "${a.name}" is outside the static SVG safe subset` });
        continue;
      }
      if (aLower === 'viewbox') {
        const nums = a.value.trim().split(/[\s,]+/).map(Number);
        if (nums.length !== 4 || nums.some((n) => !Number.isFinite(n))
          || nums[2] < 1 || nums[2] > 4096 || nums[3] < 1 || nums[3] > 4096) {
          if (!root && tagLower === 'svg') rootHadInvalidViewBox = true;
          violations.push({ code: 'SVG_INVALID_VIEWBOX', message: `SVG viewBox "${a.value}" must have width/height in [1, 4096]` });
          continue;
        }
        if (!root && tagLower === 'svg') rootHasValidViewBox = true;
      }
      if (!root && tagLower === 'svg' && (aLower === 'width' || aLower === 'height')) {
        // P1-11: Strict decimal syntax aligned across Core / Studio / Rust (lowercase 'px' only, no scientific notation)
        const mDim = /^(\d+(?:\.\d+)?)(?:px)?$/.exec(a.value.trim());
        const numVal = mDim ? Number(mDim[1]) : NaN;
        if (Number.isFinite(numVal) && numVal >= 1 && numVal <= 4096) {
          if (aLower === 'width') rootWidthNum = numVal;
          else rootHeightNum = numVal;
        }
      }
      if (aLower === 'd' && tagLower === 'path') {
        totalPathCommands += countPathCommands(a.value);
        if (totalPathCommands > maxPathCommands) {
          violations.push({ code: 'SVG_TOO_MANY_PATH_COMMANDS', message: `SVG path commands exceed limit (${maxPathCommands})` });
        }
      }
      cleanAttrs.push({ name: a.name, value: decodeXmlEntities(a.value) });
    }

    const node = {
      tag: rawTagName,
      tagLower,
      attrs: cleanAttrs,
      children: [],
      text: '',
    };

    if (!root) {
      if (tagLower !== 'svg') {
        violations.push({ code: 'SVG_ROOT_NOT_SVG', message: `SVG root element must be <svg>, got <${rawTagName}>` });
        break;
      }
      root = node;
      if (selfClosing) rootClosed = true;
    } else if (stack.length > 0) {
      stack[stack.length - 1].children.push(node);
    }

    if (!selfClosing) {
      stack.push(node);
    }
  }

  if (stack.length > 0 || skipDepth > 0) {
    violations.push({ code: 'SVG_UNCLOSED_TAG', message: 'SVG document has unclosed XML element(s)' });
  }

  if (!root) {
    if (!violations.some((v) => v.code === 'SVG_ROOT_NOT_SVG')) {
      violations.push({ code: 'SVG_MISSING_ROOT', message: 'Missing valid <svg> root element' });
    }
  } else {
    if (requireXmlns && !rootHasValidXmlns) {
      violations.push({ code: 'SVG_XMLNS_REQUIRED', message: '<svg> root must declare xmlns="http://www.w3.org/2000/svg"' });
    }
    if (requireViewBox && !rootHasValidViewBox && !rootHadInvalidViewBox) {
      if (rootWidthNum != null && rootHeightNum != null) {
        root.attrs.push({ name: 'viewBox', value: `0 0 ${rootWidthNum} ${rootHeightNum}` });
        rootHasValidViewBox = true;
      } else {
        violations.push({
          code: 'SVG_VIEWBOX_REQUIRED',
          message: '<svg> root must declare a valid viewBox (or positive numeric width & height in [1, 4096])',
        });
      }
    }
  }

  // Ensure re-serialized clean SVG always carries standard xmlns
  if (root && !root.attrs.some((a) => a.name.toLowerCase() === 'xmlns')) {
    root.attrs.unshift({ name: 'xmlns', value: 'http://www.w3.org/2000/svg' });
  }

  const sanitizedSvg = root ? serializeSvgNode(root) : '';
  return {
    ok: violations.length === 0 && Boolean(root),
    sanitizedSvg,
    violations,
    strippedElements,
    strippedAttributes,
    stats: {
      bytes,
      nodeCount: totalNodes,
      maxDepth: observedMaxDepth,
      pathCommands: totalPathCommands,
    },
  };
}

// ── Unified ThemeAssetGraph Builder ─────────────────────────────────────────

// Optional v1.1 wallpaper collection. Use the same image and path validation
// for inventory, import, preview and export. Never admit an unreferenced file.
export function normalizeWallpaperGallery(value, issues = []) {
  if (value == null) return undefined;
  const fail = (index, reason) => issues.push({
    code: 'R2_INVALID_WALLPAPER_GALLERY',
    path: '/wallpaperGallery' + (index == null ? '' : '/' + index),
    message: reason,
  });
  if (!Array.isArray(value) || value.length > 32) {
    fail(null, 'Expected a list of at most 32 wallpapers');
    return undefined;
  }
  const seenIds = new Set(), seenPaths = new Set(), entries = [];
  value.forEach((item, index) => {
    const { id, asset, label } = isPlainObject(item) ? item : {};
    if(isPlainObject(item)&&Object.keys(item).some(key=>!['id','asset','label'].includes(key))){
      fail(index,'A wallpaper may only declare id, label and asset');
      return;
    }
    if (typeof id !== 'string' || !/^[a-z0-9][a-z0-9_-]{0,63}$/.test(id) ||
        typeof label !== 'string' || !label.trim() || label.length > 96 || /[\u0000-\u001f<>]/.test(label) ||
        typeof asset !== 'string' || !isValidAssetKey(asset) ||
        !isAllowedAssetKeyForRole(asset, 'scene') || !/\.(?:png|webp|jpe?g)$/i.test(asset)) {
      fail(index, 'Expected a wallpaper ID, plain label and safe local image path');
    } else if (seenIds.has(id) || seenPaths.has(asset.toLowerCase())) {
      fail(index, 'Duplicate wallpaper ID or image path');
    } else {
      seenIds.add(id);
      seenPaths.add(asset.toLowerCase());
      entries.push({ id, label: label.trim(), asset });
    }
  });
  return entries.length ? entries : undefined;
}

export function buildThemeAssetGraph(manifest, opts = {}) {
  const nodes = new Map();
  const inlineDataUris = [];
  const errors = [];
  const isV1Manifest = manifest?.schema === THEME_SCHEMA_V1;
  const allowLegacySvgPreview = opts.allowLegacySvgPreview === true || isV1Manifest;

  function addNode(key, { role, expectedKinds, expectedFormat = null, referencedBy, fontMeta = null }) {
    if (typeof key !== 'string' || !key.trim()) return;
    const k = key.trim();
    if (k.startsWith('data:')) {
      inlineDataUris.push({ role, expectedKinds, referencedBy, dataUri: k });
      return;
    }
    if (k.startsWith('<')) {
      inlineDataUris.push({ role, expectedKinds, referencedBy, inlineSvg: k });
      return;
    }
    if (!isValidAssetKey(k)) {
      errors.push({ code: 'R2_ASSET_KEY_INVALID', path: referencedBy, key: k, message: `Invalid asset key "${k}" at ${referencedBy}` });
      return;
    }
    if (!isAllowedAssetKeyForRole(k, role, { allowLegacySvgPreview })) {
      errors.push({
        code: 'R2_ASSET_EXT_ROLE_MISMATCH',
        path: referencedBy,
        key: k,
        message: `Asset "${k}" extension/name is not allowed for role "${role}" at ${referencedBy}`,
      });
    }
    const existing = nodes.get(k);
    if (existing) {
      existing.referencedBy.push(referencedBy);
      // Merge expected kinds by intersection so conflicting roles on same asset are caught
      const inter = existing.expectedKinds.filter((x) => expectedKinds.includes(x));
      if (inter.length === 0) {
        errors.push({
          code: 'R2_ASSET_ROLE_CONFLICT',
          path: referencedBy,
          key: k,
          message: `Asset "${k}" is referenced under incompatible roles (${existing.role} vs ${role})`,
        });
      } else {
        existing.expectedKinds = inter;
      }
      if (role === 'icon') existing.role = 'icon';
      if (fontMeta) {
        existing.fontMetas.push({ meta: fontMeta, referencedBy, expectedFormat });
        if (!existing.fontMeta) existing.fontMeta = fontMeta;
      }
      if (expectedFormat && existing.expectedFormat && existing.expectedFormat !== expectedFormat) {
        errors.push({
          code: 'R2_ASSET_FORMAT_CONFLICT',
          path: referencedBy,
          key: k,
          message: `Asset "${k}" declared with conflicting formats (${existing.expectedFormat} vs ${expectedFormat})`,
        });
      }
    } else {
      nodes.set(k, {
        key: k,
        role,
        expectedKinds: [...expectedKinds],
        expectedFormat,
        referencedBy: [referencedBy],
        fontMeta,
        fontMetas: fontMeta ? [{ meta: fontMeta, referencedBy, expectedFormat }] : [],
      });
    }
  }

  const imageKinds = allowLegacySvgPreview ? ['png', 'jpeg', 'webp', 'svg'] : ['png', 'jpeg', 'webp'];
  if (manifest?.backdrop?.image) {
    addNode(manifest.backdrop.image, {
      role: 'backdrop',
      expectedKinds: imageKinds,
      referencedBy: '/backdrop/image',
    });
  }
  if (manifest?.preview) {
    addNode(manifest.preview, {
      role: 'preview',
      expectedKinds: imageKinds,
      referencedBy: '/preview',
    });
  }
  if (Array.isArray(manifest?.typography?.embeddedFonts)) {
    manifest.typography.embeddedFonts.forEach((font, idx) => {
      if (!isPlainObject(font)) return;
      const fmt = typeof font.format === 'string' ? font.format.trim().toLowerCase() : '';
      if (font.source) {
        addNode(font.source, {
          role: 'font',
          expectedKinds: ALLOWED_FONT_FORMATS.has(fmt) ? [fmt] : ['woff2', 'ttf', 'otf'],
          expectedFormat: ALLOWED_FONT_FORMATS.has(fmt) ? fmt : null,
          referencedBy: `/typography/embeddedFonts/${idx}/source`,
          fontMeta: font,
        });
      }
      if (font.licenseFile) {
        addNode(font.licenseFile, {
          role: 'license',
          expectedKinds: ['license'],
          referencedBy: `/typography/embeddedFonts/${idx}/licenseFile`,
          fontMeta: font,
        });
      }
    });
  }
  if (isPlainObject(manifest?.iconOverrides)) {
    for (const [iconName, ref] of Object.entries(manifest.iconOverrides)) {
      if (typeof ref === 'string' && ref.trim()) {
        addNode(ref, {
          role: 'icon',
          expectedKinds: ['svg'],
          referencedBy: `/iconOverrides/${iconName}`,
        });
      }
    }
  }
  const gallery = normalizeWallpaperGallery(manifest?.wallpaperGallery, errors);
  gallery?.forEach(({ asset }, index) => addNode(asset, {
    role: 'scene', expectedKinds: ['png', 'jpeg', 'webp'],
    referencedBy: '/wallpaperGallery/' + index + '/asset',
  }));
  const scenes = manifest?.sceneSlots ?? manifest?.stageIllustrations;
  if (isPlainObject(scenes)) {
    for (const [slotName, slot] of Object.entries(scenes)) {
      const ref = isPlainObject(slot) ? (slot.asset ?? slot.image) : null;
      if (typeof ref === 'string' && ref.trim()) {
        addNode(ref, {
          role: 'scene',
          expectedKinds: ['png', 'jpeg', 'webp'],
          referencedBy: `/sceneSlots/${slotName}/asset`,
        });
      }
    }
  }

  return { nodes, inlineDataUris, errors };
}

// ── Font Asset Structure & License Isolation Validator ──────────────────────

function isApprovedOpenFontLicense(licenseStr) {
  if (typeof licenseStr !== 'string') return false;
  const trimmed = licenseStr.trim();
  if (!trimmed) return false;
  return OPEN_FONT_LICENSES_LOWER.has(trimmed.toLowerCase());
}

export function validateFontAsset(buf, ext, licenseMeta = {}, profile = 'community') {
  const normalizedProfile = ALLOWED_AUDIT_PROFILES.includes(profile) ? profile : 'community';
  const blockingIssues = [];
  const advisories = [];

  const isPublicProfile = normalizedProfile === 'community' || normalizedProfile === 'package' || normalizedProfile === 'flagship';
  const format = normalizeAssetFormat(ext);
  const b = Buffer.isBuffer(buf) ? buf : (buf instanceof Uint8Array ? Buffer.from(buf) : null);

  let magicValid = false;
  let structureValid = false;
  let binaryDecodeLevel = null;
  let sizeBytes = 0;
  let sha256 = null;

  if (!ALLOWED_FONT_FORMATS.has(format)) {
    blockingIssues.push({
      code: 'R2_FONT_UNSUPPORTED_FORMAT',
      redline: 'R2',
      severity: 'blocker',
      path: '/typography/embeddedFonts',
      message: `Unsupported font format "${ext}" (allowed: woff2, ttf, otf)`,
    });
  }

  if (!b || b.length === 0) {
    blockingIssues.push({
      code: 'R2_FONT_EMPTY_BUFFER',
      redline: 'R2',
      severity: 'blocker',
      path: '/typography/embeddedFonts',
      message: 'Font binary buffer is empty',
    });
  } else {
    sizeBytes = b.length;
    sha256 = crypto.createHash('sha256').update(b).digest('hex');
    const maxAllowed = normalizedProfile === 'local' ? MAX_LOCAL_FONT_BYTES : MAX_IMPORT_ASSETS_BYTES;
    if (sizeBytes > maxAllowed) {
      blockingIssues.push({
        code: 'R2_FONT_OVERSIZED',
        redline: 'R2',
        severity: 'blocker',
        path: '/typography/embeddedFonts',
        actual: sizeBytes,
        expected: maxAllowed,
        message: `Font binary (${sizeBytes} bytes) exceeds ${maxAllowed} byte limit`,
      });
    }
    const detected = detectBinaryMagic(b);
    magicValid = detected === format;
    if (!magicValid) {
      blockingIssues.push({
        code: 'R2_FONT_MAGIC_MISMATCH',
        redline: 'R2',
        severity: 'blocker',
        path: '/typography/embeddedFonts',
        actual: detected,
        expected: format,
        message: `Magic-byte mismatch: declared ${format}, detected ${detected}`,
      });
    } else {
      const struct = parseFontStructure(b, format);
      structureValid = struct.ok;
      binaryDecodeLevel = struct.binaryDecodeLevel || null;
      if (!struct.ok) {
        blockingIssues.push({
          code: struct.code || 'R2_FONT_STRUCTURE_INVALID',
          redline: 'R2',
          severity: 'blocker',
          path: '/typography/embeddedFonts',
          message: `Font binary structure validation failed: ${struct.error}`,
        });
      }
    }
  }

  const meta = isPlainObject(licenseMeta) ? licenseMeta : {};

  for (const field of ['source', 'path', 'filePath', 'localPath', 'licenseFile', 'licenseNotice', 'license', 'id']) {
    if (typeof meta[field] === 'string' && hasHostAbsolutePath(meta[field])) {
      blockingIssues.push({
        code: 'R2_FONT_HOST_PATH_FORBIDDEN',
        redline: 'R2',
        severity: 'blocker',
        path: `/typography/embeddedFonts/${field}`,
        message: `Host absolute path detected in font metadata field "${field}"`,
      });
    }
  }

  if (typeof meta.sha256 === 'string' && meta.sha256.trim()) {
    if (!SHA256_RE.test(meta.sha256.trim())) {
      blockingIssues.push({
        code: 'R2_FONT_INVALID_SHA256',
        redline: 'R2',
        severity: 'blocker',
        path: '/typography/embeddedFonts/sha256',
        message: 'Declared font sha256 must be a 64-character hex string',
      });
    } else if (sha256 && sha256 !== meta.sha256.trim().toLowerCase()) {
      blockingIssues.push({
        code: 'R2_FONT_SHA256_MISMATCH',
        redline: 'R2',
        severity: 'blocker',
        path: '/typography/embeddedFonts/sha256',
        message: 'Font binary SHA-256 does not match declared digest',
      });
    }
  } else if (isPublicProfile) {
    blockingIssues.push({
      code: 'R2_FONT_SHA256_MISSING',
      redline: 'R2',
      severity: 'blocker',
      path: '/typography/embeddedFonts/sha256',
      message: 'Public embedded font must declare a 64-hex sha256 digest',
    });
  }

  const licenseStr = typeof meta.license === 'string' ? meta.license.trim() : '';
  const licenseLower = licenseStr.toLowerCase();
  const isRestrictedLicenseName = /(?:non[-_\s]?commercial|restricted|proprietary|all[-_\s]?rights|personal[-_\s]?only|local[-_\s]?only|unknown)/i.test(licenseLower);

  if (isPublicProfile) {
    if (meta.commercialAllowed !== true) {
      blockingIssues.push({
        code: 'R2_FONT_NON_COMMERCIAL_BLOCKED',
        redline: 'R2',
        severity: 'blocker',
        path: '/typography/embeddedFonts/commercialAllowed',
        message: `Embedded font must explicitly declare commercialAllowed=true under "${normalizedProfile}" profile`,
      });
    }
    if (meta.redistributionAllowed !== true) {
      blockingIssues.push({
        code: 'R2_FONT_NO_REDISTRIBUTION_BLOCKED',
        redline: 'R2',
        severity: 'blocker',
        path: '/typography/embeddedFonts/redistributionAllowed',
        message: `Embedded font must explicitly declare redistributionAllowed=true under "${normalizedProfile}" profile`,
      });
    }
    if (!licenseStr || isRestrictedLicenseName || !isApprovedOpenFontLicense(licenseStr)) {
      blockingIssues.push({
        code: 'R2_FONT_LICENSE_UNAPPROVED',
        redline: 'R2',
        severity: 'blocker',
        path: '/typography/embeddedFonts/license',
        actual: licenseStr || '(missing)',
        expected: Array.from(OPEN_FONT_LICENSES).join(', '),
        message: `Font license "${licenseStr || 'missing'}" is not in approved open font license list (${Array.from(OPEN_FONT_LICENSES).join(', ')})`,
      });
    }
    if (typeof meta.licenseFile !== 'string' || !isValidAssetKey(meta.licenseFile.trim())) {
      blockingIssues.push({
        code: 'R2_FONT_LICENSE_FILE_MISSING',
        redline: 'R2',
        severity: 'blocker',
        path: '/typography/embeddedFonts/licenseFile',
        message: `Public embedded font must include a valid relative licenseFile under "${normalizedProfile}" profile`,
      });
    }
    if (typeof meta.licenseNotice !== 'string' || !meta.licenseNotice.trim() || meta.licenseNotice.trim().length > 500) {
      blockingIssues.push({
        code: 'R2_FONT_LICENSE_NOTICE_MISSING',
        redline: 'R2',
        severity: 'blocker',
        path: '/typography/embeddedFonts/licenseNotice',
        message: `Public embedded font must include a licenseNotice (1..500 chars) under "${normalizedProfile}" profile`,
      });
    }
  } else {
    if (meta.commercialAllowed !== true || meta.redistributionAllowed !== true || !isApprovedOpenFontLicense(licenseStr)) {
      advisories.push({
        code: 'R2_FONT_LOCAL_ONLY_ADVISORY',
        redline: 'R2',
        severity: 'advisory',
        path: '/typography/embeddedFonts/license',
        message: 'Font is restricted to local personal use and will be blocked from community/package distribution',
      });
    }
  }

  return {
    ok: blockingIssues.length === 0,
    format,
    magicValid,
    structureValid,
    ...(binaryDecodeLevel ? { binaryDecodeLevel } : {}),
    sizeBytes,
    sha256,
    profile: normalizedProfile,
    blockingIssues,
    advisories,
  };
}

// ── Redline 1: Readability / WCAG & Control States Audit ────────────────────

function pickBestContrastForeground(bg) {
  const light = { r: 248, g: 250, b: 252, a: 1 };
  const dark = { r: 10, g: 14, b: 22, a: 1 };
  return contrastRatio(light, bg) >= contrastRatio(dark, bg) ? light : dark;
}

function shiftColorLightness(c, delta) {
  return {
    r: Math.max(0, Math.min(255, Math.round(c.r + delta))),
    g: Math.max(0, Math.min(255, Math.round(c.g + delta))),
    b: Math.max(0, Math.min(255, Math.round(c.b + delta))),
    a: 1,
  };
}

function auditRedline1(manifest, profile, blockingIssues, advisories, opts = {}) {
  const tokens = isPlainObject(manifest?.tokens) ? manifest.tokens : {};
  const surface = isPlainObject(tokens.surface) ? tokens.surface : {};
  const text = isPlainObject(tokens.text) ? tokens.text : {};
  const accent = isPlainObject(tokens.accent) ? tokens.accent : {};
  const border = isPlainObject(tokens.border) ? tokens.border : {};
  const controls = isPlainObject(tokens.controls) ? tokens.controls : null;
  const legacyBorderSoft = opts.legacyV1BorderAdvisory === true && manifest?.schema === THEME_SCHEMA_V1;

  const canvasRaw = parseColor(surface.canvas);
  const cardRaw = parseColor(surface.card);
  const textPrimaryRaw = parseColor(text.primary);
  const textSecondaryRaw = parseColor(text.secondary);
  const accentPrimaryRaw = parseColor(accent.primary);

  const metrics = {
    wcag: {
      pass: false,
      level: 'FAIL',
      minRatio: 0,
      ratios: {},
    },
    borders: {
      borderOnCanvas: 0,
      borderOnCard: 0,
      minBorderRatio: 0,
      threshold: BORDER_CONTRAST_MIN,
    },
    controls: {},
  };

  if (!canvasRaw || !cardRaw || !textPrimaryRaw || !textSecondaryRaw || !accentPrimaryRaw) {
    blockingIssues.push({
      code: 'R1_CORE_TOKENS_MISSING',
      redline: 'R1',
      severity: 'blocker',
      path: '/tokens',
      message: 'Missing required core color tokens (surface.canvas, surface.card, text.primary, text.secondary, accent.primary)',
    });
    return metrics;
  }

  const canvasBg = canvasRaw.a < 1 ? compositeOver(canvasRaw, { r: 0, g: 0, b: 0, a: 1 }) : canvasRaw;
  const cardBg = cardRaw.a < 1 ? compositeOver(cardRaw, canvasBg) : cardRaw;

  const corePairs = [
    ['textPrimaryOnCanvas', '/tokens/text/primary', textPrimaryRaw, canvasBg, 'surface.canvas', true],
    ['textPrimaryOnCard', '/tokens/text/primary', textPrimaryRaw, cardBg, 'surface.card', true],
    ['textSecondaryOnCanvas', '/tokens/text/secondary', textSecondaryRaw, canvasBg, 'surface.canvas', false],
    ['textSecondaryOnCard', '/tokens/text/secondary', textSecondaryRaw, cardBg, 'surface.card', false],
    ['accentPrimaryOnCanvas', '/tokens/accent/primary', accentPrimaryRaw, canvasBg, 'surface.canvas', false],
    ['accentPrimaryOnCard', '/tokens/accent/primary', accentPrimaryRaw, cardBg, 'surface.card', false],
  ];

  let minCore = Infinity;
  let corePassed = true;
  for (const [key, tokenPath, fg, bg, bgName, isPrimaryText] of corePairs) {
    const exact = contrastRatio(fg, bg);
    metrics.wcag.ratios[key] = roundRatio(exact, 3);
    if (exact < minCore) minCore = exact;
    if (exact < TEXT_CONTRAST_MIN) {
      corePassed = false;
      blockingIssues.push({
        code: 'R1_TEXT_CONTRAST',
        redline: 'R1',
        severity: 'blocker',
        path: tokenPath,
        actual: roundRatio(exact, 3),
        expected: TEXT_CONTRAST_MIN,
        context: { pair: key, background: bgName },
        message: `${key} contrast ${roundRatio(exact, 2)}:1 is below ${TEXT_CONTRAST_MIN}:1`,
      });
    } else if (exact < FLAGSHIP_CONTRAST_ADVISORY && (isPrimaryText || profile === 'flagship')) {
      advisories.push({
        code: 'R1_FLAGSHIP_CONTRAST_ADVISORY',
        redline: 'R1',
        severity: 'advisory',
        path: tokenPath,
        actual: roundRatio(exact, 3),
        expected: FLAGSHIP_CONTRAST_ADVISORY,
        context: { pair: key, background: bgName },
        message: `${key} contrast ${roundRatio(exact, 2)}:1 is below flagship AAA recommendation (${FLAGSHIP_CONTRAST_ADVISORY}:1)`,
      });
    }
  }

  const textCodeRaw = parseColor(text.code) || textPrimaryRaw;
  const codeBgRaw = parseColor(surface.code) || canvasBg;
  const codeBg = codeBgRaw.a < 1 ? compositeOver(codeBgRaw, canvasBg) : codeBgRaw;
  const codeRatio = contrastRatio(textCodeRaw, codeBg);
  metrics.controls.textCodeOnCode = roundRatio(codeRatio, 3);
  if (codeRatio < TEXT_CONTRAST_MIN) {
    blockingIssues.push({
      code: 'R1_CODE_TEXT_CONTRAST',
      redline: 'R1',
      severity: 'blocker',
      path: '/tokens/text/code',
      actual: roundRatio(codeRatio, 3),
      expected: TEXT_CONTRAST_MIN,
      message: `text.code contrast on surface.code (${roundRatio(codeRatio, 2)}:1) is below ${TEXT_CONTRAST_MIN}:1`,
    });
  } else if (codeRatio < FLAGSHIP_CONTRAST_ADVISORY) {
    advisories.push({
      code: 'R1_FLAGSHIP_CODE_CONTRAST_ADVISORY',
      redline: 'R1',
      severity: 'advisory',
      path: '/tokens/text/code',
      actual: roundRatio(codeRatio, 3),
      expected: FLAGSHIP_CONTRAST_ADVISORY,
      message: `text.code contrast (${roundRatio(codeRatio, 2)}:1) is below flagship recommendation (${FLAGSHIP_CONTRAST_ADVISORY}:1)`,
    });
  }

  metrics.wcag.pass = corePassed;
  metrics.wcag.minRatio = roundRatio(minCore, 3);
  if (minCore >= 7.0) metrics.wcag.level = 'AAA';
  else if (minCore >= 4.5) metrics.wcag.level = 'AA';
  else if (minCore >= 3.0) metrics.wcag.level = 'AA-large';
  else metrics.wcag.level = 'FAIL';

  // Border default vs BOTH surface.canvas AND surface.card (alpha-composited)
  const borderDefaultRaw = parseColor(border.default);
  if (!borderDefaultRaw) {
    const borderMissingIssue = {
      code: 'R1_BORDER_DEFAULT_MISSING',
      redline: 'R1',
      severity: legacyBorderSoft ? 'advisory' : 'blocker',
      path: '/tokens/border/default',
      expected: BORDER_CONTRAST_MIN,
      message: 'tokens.border.default is required and must be a valid color',
    };
    if (legacyBorderSoft) advisories.push(borderMissingIssue);
    else blockingIssues.push(borderMissingIssue);
  } else {
    const borderCanvas = contrastRatio(borderDefaultRaw, canvasBg);
    const borderCard = contrastRatio(borderDefaultRaw, cardBg);
    metrics.borders.borderOnCanvas = roundRatio(borderCanvas, 3);
    metrics.borders.borderOnCard = roundRatio(borderCard, 3);
    metrics.borders.minBorderRatio = roundRatio(Math.min(borderCanvas, borderCard), 3);

    if (borderCanvas < BORDER_CONTRAST_MIN) {
      const issue = {
        code: 'R1_BORDER_CONTRAST',
        redline: 'R1',
        severity: legacyBorderSoft ? 'advisory' : 'blocker',
        path: '/tokens/border/default',
        actual: roundRatio(borderCanvas, 3),
        expected: BORDER_CONTRAST_MIN,
        context: { background: 'surface.canvas' },
        message: `border.default contrast on surface.canvas (${roundRatio(borderCanvas, 3)}:1) < ${BORDER_CONTRAST_MIN}:1`,
      };
      if (legacyBorderSoft) advisories.push(issue);
      else blockingIssues.push(issue);
    }
    if (borderCard < BORDER_CONTRAST_MIN) {
      const issue = {
        code: 'R1_BORDER_CONTRAST',
        redline: 'R1',
        severity: legacyBorderSoft ? 'advisory' : 'blocker',
        path: '/tokens/border/default',
        actual: roundRatio(borderCard, 3),
        expected: BORDER_CONTRAST_MIN,
        context: { background: 'surface.card' },
        message: `border.default contrast on surface.card (${roundRatio(borderCard, 3)}:1) < ${BORDER_CONTRAST_MIN}:1`,
      };
      if (legacyBorderSoft) advisories.push(issue);
      else blockingIssues.push(issue);
    }
  }

  // Control surfaces & default derived states (P1-22: hover/pressed/disabled/focus)
  const inputRaw = parseColor(surface.input) || canvasBg;
  const inputBg = inputRaw.a < 1 ? compositeOver(inputRaw, canvasBg) : inputRaw;
  const elevatedRaw = parseColor(surface.elevated) || cardBg;
  const elevatedBg = elevatedRaw.a < 1 ? compositeOver(elevatedRaw, cardBg) : elevatedRaw;
  const textMutedRaw = parseColor(text.muted) || textSecondaryRaw;

  const textOnInput = contrastRatio(textPrimaryRaw, inputBg);
  const textOnElevated = contrastRatio(textPrimaryRaw, elevatedBg);
  const mutedOnCard = contrastRatio(textMutedRaw, cardBg);
  const mutedOnInput = contrastRatio(textMutedRaw, inputBg);

  metrics.controls.textPrimaryOnInput = roundRatio(textOnInput, 3);
  metrics.controls.textPrimaryOnElevated = roundRatio(textOnElevated, 3);
  metrics.controls.textMutedOnCard = roundRatio(mutedOnCard, 3);
  metrics.controls.textMutedOnInput = roundRatio(mutedOnInput, 3);

  // Derived default primary button / hover / pressed / focus states (when explicit controls omitted)
  const accentBg = accentPrimaryRaw.a < 1 ? compositeOver(accentPrimaryRaw, cardBg) : accentPrimaryRaw;
  const derivedBtnFg = pickBestContrastForeground(accentBg);
  const derivedBtnRatio = contrastRatio(derivedBtnFg, accentBg);
  const derivedHoverBg = shiftColorLightness(accentBg, manifest?.colorScheme === 'light' ? -10 : 10);
  const derivedPressedBg = shiftColorLightness(accentBg, manifest?.colorScheme === 'light' ? -18 : -12);
  metrics.controls.derivedButtonPrimary = roundRatio(derivedBtnRatio, 3);
  metrics.controls.derivedButtonHover = roundRatio(contrastRatio(derivedBtnFg, derivedHoverBg), 3);
  metrics.controls.derivedButtonPressed = roundRatio(contrastRatio(derivedBtnFg, derivedPressedBg), 3);
  metrics.controls.derivedFocusRingMin = roundRatio(Math.min(contrastRatio(accentPrimaryRaw, canvasBg), contrastRatio(accentPrimaryRaw, cardBg)), 3);

  if (textOnInput < TEXT_CONTRAST_MIN) {
    blockingIssues.push({
      code: 'R1_INPUT_TEXT_CONTRAST',
      redline: 'R1',
      severity: 'blocker',
      path: '/tokens/surface/input',
      actual: roundRatio(textOnInput, 3),
      expected: TEXT_CONTRAST_MIN,
      message: `text.primary on surface.input (${roundRatio(textOnInput, 2)}:1) < ${TEXT_CONTRAST_MIN}:1`,
    });
  }
  if (textOnElevated < TEXT_CONTRAST_MIN) {
    blockingIssues.push({
      code: 'R1_ELEVATED_TEXT_CONTRAST',
      redline: 'R1',
      severity: 'blocker',
      path: '/tokens/surface/elevated',
      actual: roundRatio(textOnElevated, 3),
      expected: TEXT_CONTRAST_MIN,
      message: `text.primary on surface.elevated (${roundRatio(textOnElevated, 2)}:1) < ${TEXT_CONTRAST_MIN}:1`,
    });
  }
  if (mutedOnCard < MUTED_CONTRAST_MIN) {
    blockingIssues.push({
      code: 'R1_MUTED_TEXT_CONTRAST',
      redline: 'R1',
      severity: 'blocker',
      path: '/tokens/text/muted',
      actual: roundRatio(mutedOnCard, 3),
      expected: MUTED_CONTRAST_MIN,
      context: { background: 'surface.card' },
      message: `text.muted blends into surface.card (${roundRatio(mutedOnCard, 2)}:1 < ${MUTED_CONTRAST_MIN}:1)`,
    });
  } else if (mutedOnCard < TEXT_CONTRAST_MIN) {
    advisories.push({
      code: 'R1_MUTED_TEXT_ADVISORY',
      redline: 'R1',
      severity: 'advisory',
      path: '/tokens/text/muted',
      actual: roundRatio(mutedOnCard, 3),
      expected: TEXT_CONTRAST_MIN,
      message: `text.muted on surface.card (${roundRatio(mutedOnCard, 2)}:1) is readable but below 4.5:1 AA`,
    });
  }
  if (mutedOnInput < MUTED_CONTRAST_MIN) {
    blockingIssues.push({
      code: 'R1_MUTED_INPUT_CONTRAST',
      redline: 'R1',
      severity: 'blocker',
      path: '/tokens/text/muted',
      actual: roundRatio(mutedOnInput, 3),
      expected: MUTED_CONTRAST_MIN,
      context: { background: 'surface.input' },
      message: `text.muted blends into surface.input (${roundRatio(mutedOnInput, 2)}:1 < ${MUTED_CONTRAST_MIN}:1)`,
    });
  }

  // Explicit controls token checks (including hover/pressed/disabled/placeholder/focusRing)
  if (controls) {
    const controlSlots = ['buttonPrimary', 'buttonSecondary', 'buttonDanger', 'input', 'dropdown', 'dropdownSelected'];
    for (const slot of controlSlots) {
      const c = controls[slot];
      if (!isPlainObject(c)) continue;
      const fg = parseColor(c.foreground);
      const bg = parseColor(c.background);
      if (!fg || !bg) {
        blockingIssues.push({
          code: 'R1_CONTROL_COLOR_INVALID',
          redline: 'R1',
          severity: 'blocker',
          path: `/tokens/controls/${slot}`,
          message: `controls.${slot} must specify valid foreground and background colors`,
        });
        continue;
      }
      const resolvedBg = bg.a < 1 ? compositeOver(bg, cardBg) : bg;
      const r = contrastRatio(fg, resolvedBg);
      metrics.controls[slot] = roundRatio(r, 3);
      if (r < TEXT_CONTRAST_MIN) {
        blockingIssues.push({
          code: 'R1_CONTROL_CONTRAST',
          redline: 'R1',
          severity: 'blocker',
          path: `/tokens/controls/${slot}`,
          actual: roundRatio(r, 3),
          expected: TEXT_CONTRAST_MIN,
          message: `controls.${slot} foreground/background contrast (${roundRatio(r, 2)}:1) < ${TEXT_CONTRAST_MIN}:1`,
        });
      }
      for (const stateKey of ['hoverBackground', 'pressedBackground']) {
        if (c[stateKey] != null) {
          const stBgRaw = parseColor(c[stateKey]);
          if (!stBgRaw) {
            blockingIssues.push({
              code: 'R1_CONTROL_COLOR_INVALID',
              redline: 'R1',
              severity: 'blocker',
              path: `/tokens/controls/${slot}/${stateKey}`,
              message: `controls.${slot}.${stateKey} is not a valid color`,
            });
          } else {
            const stBg = stBgRaw.a < 1 ? compositeOver(stBgRaw, cardBg) : stBgRaw;
            const sr = contrastRatio(fg, stBg);
            metrics.controls[`${slot}_${stateKey}`] = roundRatio(sr, 3);
            if (sr < TEXT_CONTRAST_MIN) {
              blockingIssues.push({
                code: 'R1_CONTROL_STATE_CONTRAST',
                redline: 'R1',
                severity: 'blocker',
                path: `/tokens/controls/${slot}/${stateKey}`,
                actual: roundRatio(sr, 3),
                expected: TEXT_CONTRAST_MIN,
                message: `controls.${slot} ${stateKey} contrast (${roundRatio(sr, 2)}:1) < ${TEXT_CONTRAST_MIN}:1`,
              });
            }
          }
        }
      }
      if (c.disabledForeground != null && c.disabledBackground != null) {
        const dfg = parseColor(c.disabledForeground);
        const dbgRaw = parseColor(c.disabledBackground);
        if (dfg && dbgRaw) {
          const dbg = dbgRaw.a < 1 ? compositeOver(dbgRaw, cardBg) : dbgRaw;
          const dr = contrastRatio(dfg, dbg);
          metrics.controls[`${slot}_disabled`] = roundRatio(dr, 3);
          if (dr < CONTROL_BOUNDARY_CONTRAST_MIN) {
            advisories.push({
              code: 'R1_DISABLED_CONTRAST_ADVISORY',
              redline: 'R1',
              severity: 'advisory',
              path: `/tokens/controls/${slot}/disabledForeground`,
              actual: roundRatio(dr, 3),
              expected: CONTROL_BOUNDARY_CONTRAST_MIN,
              message: `controls.${slot} disabled contrast (${roundRatio(dr, 2)}:1) is below ${CONTROL_BOUNDARY_CONTRAST_MIN}:1 recommendation`,
            });
          }
        }
      }
      if (c.placeholder != null) {
        const ph = parseColor(c.placeholder);
        if (!ph) {
          blockingIssues.push({
            code: 'R1_CONTROL_PLACEHOLDER_INVALID',
            redline: 'R1',
            severity: 'blocker',
            path: `/tokens/controls/${slot}/placeholder`,
            message: `controls.${slot}.placeholder is not a valid color`,
          });
        } else {
          const pr = contrastRatio(ph, resolvedBg);
          if (pr < TEXT_CONTRAST_MIN) {
            blockingIssues.push({
              code: 'R1_PLACEHOLDER_CONTRAST',
              redline: 'R1',
              severity: 'blocker',
              path: `/tokens/controls/${slot}/placeholder`,
              actual: roundRatio(pr, 3),
              expected: TEXT_CONTRAST_MIN,
              message: `controls.${slot}.placeholder contrast (${roundRatio(pr, 2)}:1) < ${TEXT_CONTRAST_MIN}:1`,
            });
          }
        }
      }
    }
    if (controls.focusRing != null) {
      const fr = parseColor(controls.focusRing);
      if (!fr) {
        blockingIssues.push({
          code: 'R1_FOCUS_RING_INVALID',
          redline: 'R1',
          severity: 'blocker',
          path: '/tokens/controls/focusRing',
          message: 'controls.focusRing is not a valid color',
        });
      } else {
        const frc = Math.min(contrastRatio(fr, canvasBg), contrastRatio(fr, cardBg));
        metrics.controls.focusRingMin = roundRatio(frc, 3);
        if (frc < CONTROL_BOUNDARY_CONTRAST_MIN) {
          blockingIssues.push({
            code: 'R1_FOCUS_RING_CONTRAST',
            redline: 'R1',
            severity: 'blocker',
            path: '/tokens/controls/focusRing',
            actual: roundRatio(frc, 3),
            expected: CONTROL_BOUNDARY_CONTRAST_MIN,
            message: `controls.focusRing contrast (${roundRatio(frc, 2)}:1) < ${CONTROL_BOUNDARY_CONTRAST_MIN}:1`,
          });
        }
      }
    }
  }

  return metrics;
}

// ── Redline 2: Security, Licensing & Privacy Audit ──────────────────────────

function walkStringsForHostPaths(value, curPath, out) {
  if (typeof value === 'string') {
    if (hasHostAbsolutePath(value)) {
      out.push({ path: curPath, sample: value.slice(0, 80) });
    }
    return;
  }
  if (Array.isArray(value)) {
    value.forEach((item, idx) => walkStringsForHostPaths(item, `${curPath}/${idx}`, out));
    return;
  }
  if (isPlainObject(value)) {
    for (const [k, v] of Object.entries(value)) {
      walkStringsForHostPaths(v, `${curPath}/${k}`, out);
    }
  }
}

function auditRedline2Manifest(manifest, opts, blockingIssues, advisories) {
  const profile = opts.profile || 'community';
  const isPublicProfile = profile === 'community' || profile === 'package' || profile === 'flagship';
  const isV11 = manifest?.schema === THEME_SCHEMA_V11;

  if (hasDangerousKey(manifest)) {
    blockingIssues.push({
      code: 'R2_DANGEROUS_KEYS',
      redline: 'R2',
      severity: 'blocker',
      path: '/',
      message: 'Manifest contains forbidden prototype pollution keys',
    });
  }

  if (!SUPPORTED_THEME_SCHEMAS.includes(manifest?.schema)) {
    blockingIssues.push({
      code: 'UNSUPPORTED_THEME_SCHEMA',
      redline: 'R2',
      severity: 'blocker',
      path: '/schema',
      actual: manifest?.schema || null,
      expected: SUPPORTED_THEME_SCHEMAS.join(' | '),
      message: `Unsupported theme manifest schema: "${manifest?.schema}"`,
    });
  }

  const id = typeof manifest?.id === 'string' ? manifest.id.trim() : '';
  if (!ID_RE.test(id) || FORBIDDEN_KEYS.has(id)) {
    blockingIssues.push({
      code: 'R2_INVALID_THEME_ID',
      redline: 'R2',
      severity: 'blocker',
      path: '/id',
      message: `Invalid theme id "${id}"`,
    });
  } else if (isReservedThemeId(id)) {
    blockingIssues.push({
      code: 'R2_RESERVED_THEME_ID',
      redline: 'R2',
      severity: 'blocker',
      path: '/id',
      actual: id,
      message: `Theme id "${id}" is reserved for internal theme center management`,
    });
  } else if (opts.allowBuiltinId !== true) {
    const builtinSet = opts.builtinIds instanceof Set
      ? opts.builtinIds
      : (Array.isArray(opts.builtinIds) ? new Set(opts.builtinIds) : (opts.checkBuiltinCollision ? BUILTIN_FLAGSHIP_IDS : null));
    if (builtinSet && builtinSet.has(id)) {
      blockingIssues.push({
        code: 'R2_BUILTIN_ID_COLLISION',
        redline: 'R2',
        severity: 'blocker',
        path: '/id',
        actual: id,
        message: `Theme id "${id}" collides with a protected built-in flagship theme ID`,
      });
    }
  }

  const pathHits = [];
  walkStringsForHostPaths(manifest, '', pathHits);
  for (const hit of pathHits) {
    blockingIssues.push({
      code: 'R2_HOST_ABSOLUTE_PATH',
      redline: 'R2',
      severity: 'blocker',
      path: hit.path || '/',
      message: `Host absolute path detected at ${hit.path || '/'}`,
    });
  }

  // Unified externalAssets validation (P1-10)
  if (manifest?.externalAssets != null) {
    if (!isPlainObject(manifest.externalAssets)) {
      blockingIssues.push({
        code: 'R2_EXTERNAL_ASSETS_INVALID',
        redline: 'R2',
        severity: 'blocker',
        path: '/externalAssets',
        message: 'externalAssets must be an object',
      });
    } else {
      const entries = Object.entries(manifest.externalAssets);
      if (entries.length > MAX_EXTERNAL_ASSETS_COUNT) {
        blockingIssues.push({
          code: 'R2_EXTERNAL_ASSETS_TOO_MANY',
          redline: 'R2',
          severity: 'blocker',
          path: '/externalAssets',
          actual: entries.length,
          expected: MAX_EXTERNAL_ASSETS_COUNT,
          message: `externalAssets count ${entries.length} exceeds limit (${MAX_EXTERNAL_ASSETS_COUNT})`,
        });
      }
      for (const [k, entry] of entries) {
        const v = validateExternalAsset(k, entry, {
          isV11,
          strictUrl: opts.strictExternalUrl === true,
          extraAllowedHosts: opts.extraAllowedHosts,
        });
        blockingIssues.push(...v.blockingIssues);
        advisories.push(...v.advisories);
      }
    }
  }

  // Typography (P1-12 & P1-13)
  if (manifest?.typography != null) {
    if (!isPlainObject(manifest.typography)) {
      blockingIssues.push({
        code: 'R2_TYPOGRAPHY_INVALID',
        redline: 'R2',
        severity: 'blocker',
        path: '/typography',
        message: 'typography must be an object',
      });
    } else {
      const typo = manifest.typography;
      for (const roleKey of ['displayFont', 'bodyFont', 'monoFont']) {
        if (typo[roleKey] != null && typo[roleKey] !== '') {
          if (typeof typo[roleKey] !== 'string' || !SAFE_FONT_FAMILY_RE.test(typo[roleKey].trim()) || UNSAFE_CSS_INJECTION_RE.test(typo[roleKey])) {
            blockingIssues.push({
              code: 'R2_FONT_FAMILY_INVALID',
              redline: 'R2',
              severity: 'blocker',
              path: `/typography/${roleKey}`,
              message: `typography.${roleKey} must be a safe font family name (<= 64 chars, no paths or CSS injection)`,
            });
          }
        }
      }

      if (typo.localFontHints != null) {
        if (!Array.isArray(typo.localFontHints)) {
          blockingIssues.push({
            code: 'R2_LOCAL_FONT_HINTS_INVALID',
            redline: 'R2',
            severity: 'blocker',
            path: '/typography/localFontHints',
            message: 'typography.localFontHints must be an array',
          });
        } else {
          if (typo.localFontHints.length > 6) {
            blockingIssues.push({
              code: 'R2_LOCAL_FONT_HINTS_TOO_MANY',
              redline: 'R2',
              severity: 'blocker',
              path: '/typography/localFontHints',
              message: 'typography.localFontHints supports at most 6 entries',
            });
          }
          typo.localFontHints.forEach((hint, idx) => {
            if (!isPlainObject(hint)) {
              blockingIssues.push({
                code: 'R2_LOCAL_FONT_HINT_INVALID',
                redline: 'R2',
                severity: 'blocker',
                path: `/typography/localFontHints/${idx}`,
                message: 'Each localFontHint must be an object',
              });
              return;
            }
            const validRole = ALLOWED_FONT_ROLES.has(hint.role);
            if (!validRole) {
              blockingIssues.push({
                code: 'R2_LOCAL_FONT_ROLE_INVALID',
                redline: 'R2',
                severity: 'blocker',
                path: `/typography/localFontHints/${idx}/role`,
                message: `localFontHints[${idx}].role must be display | body | mono`,
              });
            }
            if (hint.envVar != null) {
              if (!ALLOWED_LOCAL_FONT_ENV_VARS.has(hint.envVar)) {
                blockingIssues.push({
                  code: 'R2_LOCAL_FONT_ENVVAR_FORBIDDEN',
                  redline: 'R2',
                  severity: 'blocker',
                  path: `/typography/localFontHints/${idx}/envVar`,
                  actual: hint.envVar,
                  expected: Array.from(ALLOWED_LOCAL_FONT_ENV_VARS).join(' | '),
                  message: `localFontHints[${idx}].envVar "${hint.envVar}" is not in approved env var allowlist`,
                });
              } else if (validRole && FONT_ROLE_ENV_VAR_MAP[hint.role] !== hint.envVar) {
                blockingIssues.push({
                  code: 'R2_LOCAL_FONT_ROLE_ENVVAR_MISMATCH',
                  redline: 'R2',
                  severity: 'blocker',
                  path: `/typography/localFontHints/${idx}/envVar`,
                  actual: hint.envVar,
                  expected: FONT_ROLE_ENV_VAR_MAP[hint.role],
                  message: `localFontHints[${idx}]: role "${hint.role}" must map to envVar "${FONT_ROLE_ENV_VAR_MAP[hint.role]}"`,
                });
              }
            }
            if (hint.path != null || hint.filePath != null || hint.localPath != null) {
              blockingIssues.push({
                code: 'R2_LOCAL_FONT_PATH_FORBIDDEN',
                redline: 'R2',
                severity: 'blocker',
                path: `/typography/localFontHints/${idx}`,
                message: 'localFontHints must never carry raw local file paths; use envVar allowlist instead',
              });
            }
            if (typeof hint.licenseNotice !== 'string' || !hint.licenseNotice.trim() || hint.licenseNotice.length > 500) {
              blockingIssues.push({
                code: 'R2_LOCAL_FONT_NOTICE_INVALID',
                redline: 'R2',
                severity: 'blocker',
                path: `/typography/localFontHints/${idx}/licenseNotice`,
                message: 'localFontHints must include a licenseNotice (1..500 chars)',
              });
            }
          });
        }
      }

      if (typo.embeddedFonts != null) {
        if (!Array.isArray(typo.embeddedFonts)) {
          blockingIssues.push({
            code: 'R2_EMBEDDED_FONTS_INVALID',
            redline: 'R2',
            severity: 'blocker',
            path: '/typography/embeddedFonts',
            message: 'typography.embeddedFonts must be an array',
          });
        } else {
          if (typo.embeddedFonts.length > MAX_EMBEDDED_FONTS) {
            blockingIssues.push({
              code: 'R2_EMBEDDED_FONTS_TOO_MANY',
              redline: 'R2',
              severity: 'blocker',
              path: '/typography/embeddedFonts',
              actual: typo.embeddedFonts.length,
              expected: MAX_EMBEDDED_FONTS,
              message: `embeddedFonts count ${typo.embeddedFonts.length} exceeds limit (${MAX_EMBEDDED_FONTS})`,
            });
          }
          typo.embeddedFonts.forEach((font, idx) => {
            if (!isPlainObject(font)) {
              blockingIssues.push({
                code: 'R2_EMBEDDED_FONT_INVALID',
                redline: 'R2',
                severity: 'blocker',
                path: `/typography/embeddedFonts/${idx}`,
                message: 'Each embeddedFont entry must be an object',
              });
              return;
            }
            if (!ALLOWED_FONT_ROLES.has(font.role)) {
              blockingIssues.push({
                code: 'R2_EMBEDDED_FONT_ROLE_INVALID',
                redline: 'R2',
                severity: 'blocker',
                path: `/typography/embeddedFonts/${idx}/role`,
                message: 'embeddedFont.role must be display | body | mono',
              });
            }
            const fontFmt = String(font.format || '').trim().toLowerCase();
            if (!ALLOWED_FONT_FORMATS.has(fontFmt)) {
              blockingIssues.push({
                code: 'R2_EMBEDDED_FONT_FORMAT_INVALID',
                redline: 'R2',
                severity: 'blocker',
                path: `/typography/embeddedFonts/${idx}/format`,
                message: 'embeddedFont.format must be ttf | otf | woff2',
              });
            } else if (fontFmt === 'woff2') {
              blockingIssues.push({
                code: 'R2_WOFF2_UNSUPPORTED_DECODE',
                redline: 'R2',
                severity: 'blocker',
                path: `/typography/embeddedFonts/${idx}/format`,
                actual: 'woff2',
                expected: 'ttf | otf',
                message: 'WOFF2 full Brotli-SFNT decode is not supported in zero-dependency runtime; please use structurally verified .ttf or .otf fonts',
              });
            }
            if (typeof font.source !== 'string' || !isAllowedAssetKeyForRole(font.source.trim(), 'font')) {
              blockingIssues.push({
                code: 'R2_EMBEDDED_FONT_SOURCE_INVALID',
                redline: 'R2',
                severity: 'blocker',
                path: `/typography/embeddedFonts/${idx}/source`,
                message: 'embeddedFont.source must be a valid relative font asset key (.ttf/.otf/.woff2, no host paths)',
              });
            }
            if (typeof font.sha256 !== 'string' || !SHA256_RE.test(font.sha256.trim())) {
              blockingIssues.push({
                code: 'R2_EMBEDDED_FONT_SHA256_MISSING',
                redline: 'R2',
                severity: 'blocker',
                path: `/typography/embeddedFonts/${idx}/sha256`,
                message: 'embeddedFont must declare a 64-hex sha256',
              });
            }

            const lic = typeof font.license === 'string' ? font.license.trim() : '';
            if (typeof font.licenseFile === 'string' && font.licenseFile.trim() && !isAllowedAssetKeyForRole(font.licenseFile.trim(), 'license')) {
              blockingIssues.push({
                code: 'R2_FONT_LICENSE_FILE_INVALID',
                redline: 'R2',
                severity: 'blocker',
                path: `/typography/embeddedFonts/${idx}/licenseFile`,
                message: `Embedded font "${font.id || idx}" licenseFile must be a valid relative license file (.txt/.md/LICENSE/COPYING/NOTICE)`,
              });
            }
            if (isPublicProfile) {
              if (font.commercialAllowed !== true) {
                blockingIssues.push({
                  code: 'R2_FONT_NON_COMMERCIAL_BLOCKED',
                  redline: 'R2',
                  severity: 'blocker',
                  path: `/typography/embeddedFonts/${idx}/commercialAllowed`,
                  message: `Embedded font "${font.id || idx}" must declare commercialAllowed=true under ${profile} profile`,
                });
              }
              if (font.redistributionAllowed !== true) {
                blockingIssues.push({
                  code: 'R2_FONT_NO_REDISTRIBUTION_BLOCKED',
                  redline: 'R2',
                  severity: 'blocker',
                  path: `/typography/embeddedFonts/${idx}/redistributionAllowed`,
                  message: `Embedded font "${font.id || idx}" must declare redistributionAllowed=true under ${profile} profile`,
                });
              }
              if (!isApprovedOpenFontLicense(lic)) {
                blockingIssues.push({
                  code: 'R2_FONT_LICENSE_UNAPPROVED',
                  redline: 'R2',
                  severity: 'blocker',
                  path: `/typography/embeddedFonts/${idx}/license`,
                  actual: lic || '(missing)',
                  expected: Array.from(OPEN_FONT_LICENSES).join(', '),
                  message: `Embedded font "${font.id || idx}" license "${lic || 'missing'}" is not an approved open font license`,
                });
              }
              if (typeof font.licenseFile !== 'string' || !isAllowedAssetKeyForRole(font.licenseFile.trim(), 'license')) {
                blockingIssues.push({
                  code: 'R2_FONT_LICENSE_FILE_MISSING',
                  redline: 'R2',
                  severity: 'blocker',
                  path: `/typography/embeddedFonts/${idx}/licenseFile`,
                  message: `Embedded font "${font.id || idx}" must include a valid relative licenseFile (.txt/.md/LICENSE/COPYING/NOTICE) under ${profile} profile`,
                });
              }
              if (typeof font.licenseNotice !== 'string' || !font.licenseNotice.trim() || font.licenseNotice.trim().length > 500) {
                blockingIssues.push({
                  code: 'R2_FONT_LICENSE_NOTICE_MISSING',
                  redline: 'R2',
                  severity: 'blocker',
                  path: `/typography/embeddedFonts/${idx}/licenseNotice`,
                  message: `Embedded font "${font.id || idx}" must include a licenseNotice (1..500 chars) under ${profile} profile`,
                });
              }
            } else if (font.commercialAllowed !== true || font.redistributionAllowed !== true || !isApprovedOpenFontLicense(lic)) {
              advisories.push({
                code: 'R2_FONT_LOCAL_ONLY_ADVISORY',
                redline: 'R2',
                severity: 'advisory',
                path: `/typography/embeddedFonts/${idx}/license`,
                message: `Embedded font "${font.id || idx}" is local-only and cannot be shared in community distribution`,
              });
            }
          });
        }
      }
    }
  }

  // iconOverrides checks (role='icon' strict 9-element subset)
  if (manifest?.iconOverrides != null) {
    if (!isPlainObject(manifest.iconOverrides)) {
      blockingIssues.push({
        code: 'R2_ICON_OVERRIDES_INVALID',
        redline: 'R2',
        severity: 'blocker',
        path: '/iconOverrides',
        message: 'iconOverrides must be an object map',
      });
    } else {
      for (const [iconName, ref] of Object.entries(manifest.iconOverrides)) {
        if (!/^[A-Za-z][A-Za-z0-9_-]{0,47}$/.test(iconName) || FORBIDDEN_KEYS.has(iconName)) {
          blockingIssues.push({
            code: 'R2_ICON_KEY_INVALID',
            redline: 'R2',
            severity: 'blocker',
            path: `/iconOverrides/${iconName}`,
            message: `Invalid iconOverrides key "${iconName}"`,
          });
          continue;
        }
        if (!SUPPORTED_ICON_KINDS.has(iconName)) {
          advisories.push({
            code: 'R2_ICON_KIND_UNKNOWN',
            redline: 'R2',
            severity: 'advisory',
            path: `/iconOverrides/${iconName}`,
            message: `Icon "${iconName}" is not in the standard 27 IconKind set`,
          });
        }
        if (typeof ref !== 'string' || !ref.trim()) {
          blockingIssues.push({
            code: 'R2_ICON_REF_INVALID',
            redline: 'R2',
            severity: 'blocker',
            path: `/iconOverrides/${iconName}`,
            message: `iconOverrides.${iconName} must be an SVG asset key or base64 data URI`,
          });
          continue;
        }
        const trimmed = ref.trim();
        if (trimmed.startsWith('data:')) {
          const dec = decodeBase64DataUri(trimmed, MAX_SVG_BYTES, { strictBase64: isV11 });
          if (!dec.ok || dec.format !== 'svg') {
            blockingIssues.push({
              code: 'R2_ICON_SVG_DATA_INVALID',
              redline: 'R2',
              severity: 'blocker',
              path: `/iconOverrides/${iconName}`,
              message: `iconOverrides.${iconName} data URI invalid: ${dec.error || 'must be SVG'}`,
            });
          } else {
            const san = sanitizeThemeSvg(dec.buf, { role: 'icon' });
            if (!san.ok) {
              blockingIssues.push({
                code: 'R2_SVG_UNSAFE',
                redline: 'R2',
                severity: 'blocker',
                path: `/iconOverrides/${iconName}`,
                message: `Unsafe SVG in iconOverrides.${iconName}: ${san.violations.map((v) => v.code).join(', ')}`,
                context: { violations: san.violations },
              });
            }
          }
        } else if (trimmed.startsWith('<')) {
          const san = sanitizeThemeSvg(trimmed, { role: 'icon' });
          if (!san.ok) {
            blockingIssues.push({
              code: 'R2_SVG_UNSAFE',
              redline: 'R2',
              severity: 'blocker',
              path: `/iconOverrides/${iconName}`,
              message: `Unsafe inline SVG in iconOverrides.${iconName}: ${san.violations.map((v) => v.code).join(', ')}`,
              context: { violations: san.violations },
            });
          }
        } else if (!isValidAssetKey(trimmed) || !trimmed.toLowerCase().endsWith('.svg')) {
          blockingIssues.push({
            code: 'R2_ICON_PATH_INVALID',
            redline: 'R2',
            severity: 'blocker',
            path: `/iconOverrides/${iconName}`,
            message: `iconOverrides.${iconName} must reference a safe relative .svg asset key`,
          });
        }
      }
    }
  }

  // sceneSlots / stageIllustrations checks
  const rawScenes = manifest?.sceneSlots ?? manifest?.stageIllustrations;
  if (manifest?.sceneSlots != null && manifest?.stageIllustrations != null) {
    try {
      if (canonicalizeJson(manifest.sceneSlots) !== canonicalizeJson(manifest.stageIllustrations)) {
        blockingIssues.push({
          code: 'R2_SCENE_SLOTS_CONFLICT',
          redline: 'R2',
          severity: 'blocker',
          path: '/sceneSlots',
          message: 'Both sceneSlots and legacy stageIllustrations are present with conflicting values',
        });
      }
    } catch {
      blockingIssues.push({
        code: 'R2_SCENE_SLOTS_CONFLICT',
        redline: 'R2',
        severity: 'blocker',
        path: '/sceneSlots',
        message: 'sceneSlots and stageIllustrations cannot be reconciled',
      });
    }
  }
  if (rawScenes != null) {
    if (!isPlainObject(rawScenes)) {
      blockingIssues.push({
        code: 'R2_SCENE_SLOTS_INVALID',
        redline: 'R2',
        severity: 'blocker',
        path: '/sceneSlots',
        message: 'sceneSlots must be an object',
      });
    } else {
      for (const [slotName, slot] of Object.entries(rawScenes)) {
        if (!ALLOWED_SCENE_SLOTS.has(slotName)) {
          blockingIssues.push({
            code: 'R2_SCENE_SLOT_UNKNOWN',
            redline: 'R2',
            severity: 'blocker',
            path: `/sceneSlots/${slotName}`,
            message: `Unsupported sceneSlots key "${slotName}"`,
          });
          continue;
        }
        if (!isPlainObject(slot)) {
          blockingIssues.push({
            code: 'R2_SCENE_SLOT_INVALID',
            redline: 'R2',
            severity: 'blocker',
            path: `/sceneSlots/${slotName}`,
            message: `sceneSlots.${slotName} must be an object`,
          });
          continue;
        }
        const imgRef = slot.asset ?? slot.image;
        if (typeof imgRef !== 'string' || !imgRef.trim()) {
          blockingIssues.push({
            code: 'R2_SCENE_IMAGE_MISSING',
            redline: 'R2',
            severity: 'blocker',
            path: `/sceneSlots/${slotName}/asset`,
            message: `sceneSlots.${slotName} requires an asset/image reference`,
          });
        } else if (imgRef.trim().startsWith('data:')) {
          const dec = decodeBase64DataUri(imgRef.trim(), MAX_IMPORT_ASSETS_BYTES, { strictBase64: isV11 });
          if (!dec.ok || !['png', 'jpeg', 'webp', 'svg'].includes(dec.format)) {
            blockingIssues.push({
              code: 'R2_SCENE_IMAGE_DATA_INVALID',
              redline: 'R2',
              severity: 'blocker',
              path: `/sceneSlots/${slotName}/asset`,
              message: `sceneSlots.${slotName} image data URI invalid: ${dec.error || 'unsupported format'}`,
            });
          } else if (dec.format === 'svg') {
            const san = sanitizeThemeSvg(dec.buf, { role: 'scene' });
            if (!san.ok) {
              blockingIssues.push({
                code: 'R2_SVG_UNSAFE',
                redline: 'R2',
                severity: 'blocker',
                path: `/sceneSlots/${slotName}/asset`,
                message: `Unsafe SVG in sceneSlots.${slotName}: ${san.violations.map((v) => v.code).join(', ')}`,
              });
            }
          }
        } else if (!isValidAssetKey(imgRef.trim()) || !IMAGE_EXT_SET.has(path.extname(imgRef.trim()).toLowerCase())) {
          blockingIssues.push({
            code: 'R2_SCENE_IMAGE_PATH_INVALID',
            redline: 'R2',
            severity: 'blocker',
            path: `/sceneSlots/${slotName}/asset`,
            message: `sceneSlots.${slotName} asset must be a valid relative image path`,
          });
        }

        if (slot.fit != null && !ALLOWED_SCENE_FITS.has(slot.fit)) {
          blockingIssues.push({
            code: 'R2_SCENE_FIT_INVALID',
            redline: 'R2',
            severity: 'blocker',
            path: `/sceneSlots/${slotName}/fit`,
            message: `sceneSlots.${slotName}.fit must be contain | cover | safe-cover`,
          });
        }
        if (slot.focalPoint != null) {
          let fx = NaN;
          let fy = NaN;
          if (Array.isArray(slot.focalPoint) && slot.focalPoint.length === 2) {
            fx = Number(slot.focalPoint[0]);
            fy = Number(slot.focalPoint[1]);
          } else if (isPlainObject(slot.focalPoint)) {
            fx = Number(slot.focalPoint.x);
            fy = Number(slot.focalPoint.y);
          }
          if (!Number.isFinite(fx) || !Number.isFinite(fy) || fx < 0 || fx > 1 || fy < 0 || fy > 1) {
            blockingIssues.push({
              code: 'R2_SCENE_FOCAL_INVALID',
              redline: 'R2',
              severity: 'blocker',
              path: `/sceneSlots/${slotName}/focalPoint`,
              message: `sceneSlots.${slotName}.focalPoint must have normalized coordinates in [0, 1]`,
            });
          }
        }
        const prot = slot.protectedRegion ?? slot.protectedRect;
        if (prot != null) {
          if (!isPlainObject(prot)) {
            blockingIssues.push({
              code: 'R2_SCENE_PROTECTED_INVALID',
              redline: 'R2',
              severity: 'blocker',
              path: `/sceneSlots/${slotName}/protectedRegion`,
              message: `sceneSlots.${slotName}.protectedRegion must be an object`,
            });
          } else {
            const rx = Number(prot.x);
            const ry = Number(prot.y);
            const rw = Number(prot.width);
            const rh = Number(prot.height);
            if ([rx, ry, rw, rh].some((n) => !Number.isFinite(n) || n < 0 || n > 1) || rx + rw > 1.0001 || ry + rh > 1.0001) {
              blockingIssues.push({
                code: 'R2_SCENE_PROTECTED_INVALID',
                redline: 'R2',
                severity: 'blocker',
                path: `/sceneSlots/${slotName}/protectedRegion`,
                message: `sceneSlots.${slotName}.protectedRegion must stay within [0, 1] bounds`,
              });
            }
          }
        }
        if (slot.negativeSpaceFill != null && !parseColor(slot.negativeSpaceFill)) {
          blockingIssues.push({
            code: 'R2_SCENE_FILL_INVALID',
            redline: 'R2',
            severity: 'blocker',
            path: `/sceneSlots/${slotName}/negativeSpaceFill`,
            message: `sceneSlots.${slotName}.negativeSpaceFill must be a valid color`,
          });
        }
        if (isPlainObject(slot.fill) && slot.fill.color != null && !parseColor(slot.fill.color)) {
          blockingIssues.push({
            code: 'R2_SCENE_FILL_INVALID',
            redline: 'R2',
            severity: 'blocker',
            path: `/sceneSlots/${slotName}/fill/color`,
            message: `sceneSlots.${slotName}.fill.color must be a valid color`,
          });
        }
        if (slot.opacity != null) {
          const op = Number(slot.opacity);
          if (!Number.isFinite(op) || op < 0 || op > 1) {
            blockingIssues.push({
              code: 'R2_SCENE_OPACITY_INVALID',
              redline: 'R2',
              severity: 'blocker',
              path: `/sceneSlots/${slotName}/opacity`,
              message: `sceneSlots.${slotName}.opacity must be within [0, 1]`,
            });
          }
        }
      }
    }
  }

  // Asset graph structural consistency
  const graph = buildThemeAssetGraph(manifest);
  for (const ge of graph.errors) {
    blockingIssues.push({
      code: ge.code,
      redline: 'R2',
      severity: 'blocker',
      path: ge.path,
      message: ge.message,
    });
  }
}

// ── Redline 3: Responsive Non-Breakage & Render Evidence Status ─────────────

function auditRedline3(manifest, opts, blockingIssues, advisories) {
  const name = typeof manifest?.name === 'string' ? manifest.name.trim() : '';
  if (!name || name.length > 80) {
    blockingIssues.push({
      code: 'R3_NAME_LENGTH',
      redline: 'R3',
      severity: 'blocker',
      path: '/name',
      actual: name.length,
      expected: '1..80',
      message: 'Theme name must be 1..80 characters',
    });
  }

  const rawShort = typeof manifest?.shortLabel === 'string' ? manifest.shortLabel.trim() : '';
  if (rawShort) {
    if (rawShort.length > 16 || /[\r\n\t]/.test(rawShort)) {
      blockingIssues.push({
        code: 'R3_SHORT_LABEL_TOO_LONG',
        redline: 'R3',
        severity: 'blocker',
        path: '/shortLabel',
        actual: rawShort.length,
        expected: '1..16',
        message: `shortLabel "${rawShort}" exceeds 16 characters or contains control chars`,
      });
    } else if (rawShort.length > 8) {
      advisories.push({
        code: 'R3_SHORT_LABEL_RECOMMENDED_LENGTH',
        redline: 'R3',
        severity: 'advisory',
        path: '/shortLabel',
        actual: rawShort.length,
        expected: '2..8',
        message: `shortLabel (${rawShort.length} chars) may truncate under Compact/UltraCompact density`,
      });
    }
  }

  const surf = isPlainObject(manifest?.surface) ? manifest.surface : {};
  if (surf.style != null && !ALLOWED_SURFACE_STYLES.has(String(surf.style))) {
    blockingIssues.push({
      code: 'R3_SURFACE_STYLE_UNSUPPORTED',
      redline: 'R3',
      severity: 'blocker',
      path: '/surface/style',
      actual: surf.style,
      message: `Unsupported surface.style "${surf.style}"`,
    });
  }

  const bounds = [
    ['radiusPx', 0, 36],
    ['glassBlurPx', 0, 48],
    ['borderWidthPx', 0.5, 4],
    ['chamferPx', 0, 24],
    ['doubleRimInsetPx', 0, 12],
    ['noiseAmount', 0, 0.2],
  ];
  for (const [field, min, max] of bounds) {
    if (surf[field] != null) {
      const n = Number(surf[field]);
      if (!Number.isFinite(n) || n < min || n > max) {
        blockingIssues.push({
          code: 'R3_GEOMETRY_OUT_OF_RANGE',
          redline: 'R3',
          severity: 'blocker',
          path: `/surface/${field}`,
          actual: surf[field],
          expected: `${min}..${max}`,
          message: `surface.${field} (${surf[field]}) must be within [${min}, ${max}]`,
        });
      }
    }
  }

  if (surf.chamferCorners != null) {
    if (!Array.isArray(surf.chamferCorners) || surf.chamferCorners.length !== 4
      || surf.chamferCorners.some((c) => !Number.isFinite(Number(c)) || Number(c) < 0 || Number(c) > 24)) {
      blockingIssues.push({
        code: 'R3_CHAMFER_CORNERS_INVALID',
        redline: 'R3',
        severity: 'blocker',
        path: '/surface/chamferCorners',
        actual: surf.chamferCorners,
        expected: '4 numbers in [0, 24]',
        message: 'surface.chamferCorners must be an array of 4 numbers in [0, 24]',
      });
    }
  }

  const rim = Number.isFinite(Number(surf.doubleRimInsetPx)) ? Number(surf.doubleRimInsetPx) : 0;
  const bw = Number.isFinite(Number(surf.borderWidthPx)) ? Number(surf.borderWidthPx) : 1;
  if (2 * (rim + bw) >= 32) {
    blockingIssues.push({
      code: 'R3_CONTROL_RIM_OVERFLOW',
      redline: 'R3',
      severity: 'blocker',
      path: '/surface/doubleRimInsetPx',
      actual: 2 * (rim + bw),
      expected: '< 32',
      message: 'Combined borderWidthPx and doubleRimInsetPx collapses a 32px control height',
    });
  }

  const manifestScale = manifest?.typography?.scale;
  if (manifestScale != null) {
    const sc = Number(manifestScale);
    if (!Number.isFinite(sc) || sc < 0.85 || sc > 1.35) {
      blockingIssues.push({
        code: 'R3_FONT_SCALE_OUT_OF_RANGE',
        redline: 'R3',
        severity: 'blocker',
        path: '/typography/scale',
        actual: manifestScale,
        expected: '0.85..1.35',
        message: `typography.scale (${manifestScale}) must be within [0.85, 1.35]`,
      });
    }
  }
  const overrideScale = opts?.overrides?.fontScale;
  if (overrideScale != null) {
    const sc = Number(overrideScale);
    if (!Number.isFinite(sc) || sc < 0.85 || sc > 1.35) {
      blockingIssues.push({
        code: 'R3_OVERRIDE_FONT_SCALE_OUT_OF_RANGE',
        redline: 'R3',
        severity: 'blocker',
        path: '/overrides/fontScale',
        actual: overrideScale,
        expected: '0.85..1.35',
        message: `overrides.fontScale (${overrideScale}) must be within [0.85, 1.35]`,
      });
    }
  }

  const mot = isPlainObject(manifest?.motion) ? manifest.motion : {};
  if (mot.defaultMode != null && !ALLOWED_MOTION_MODES.has(String(mot.defaultMode))) {
    blockingIssues.push({
      code: 'R3_MOTION_MODE_INVALID',
      redline: 'R3',
      severity: 'blocker',
      path: '/motion/defaultMode',
      actual: mot.defaultMode,
      expected: 'full | reduced | off',
      message: `motion.defaultMode "${mot.defaultMode}" must be full | reduced | off`,
    });
  }
  if (mot.allowReducedMotion === false || mot.allowZenFallback === false || mot.disableReducedMotion === true || mot.ignoreZenMode === true) {
    blockingIssues.push({
      code: 'R3_ACCESSIBILITY_FALLBACK_DISABLED',
      redline: 'R3',
      severity: 'blocker',
      path: '/motion',
      message: 'Themes must not disable reduced-motion or Zen fallback modes',
    });
  }

  // Evaluate supplied render evidence strictly (P1-22: require platform, status, viewport, and real metrics)
  const evidenceList = Array.isArray(opts?.renderEvidence) ? opts.renderEvidence : [];
  let webRenderStatus = 'pending';
  let nativeRenderStatus = 'pending';
  let validEvidenceCount = 0;
  let invalidEvidenceCount = 0;

  for (let i = 0; i < evidenceList.length; i++) {
    const ev = evidenceList[i];
    if (!isPlainObject(ev)) {
      invalidEvidenceCount++;
      advisories.push({
        code: 'R3_RENDER_EVIDENCE_INVALID',
        redline: 'R3',
        severity: 'advisory',
        path: `/renderEvidence/${i}`,
        message: `renderEvidence[${i}] must be a structured object with platform, status, viewport, and metrics`,
      });
      continue;
    }
    const platform = typeof ev.platform === 'string' ? ev.platform.trim().toLowerCase() : '';
    const explicitFail = ev.ok === false || ev.status === 'fail';
    const explicitPass = ev.status === 'pass' && ev.ok !== false;
    const validPlatform = platform === 'web' || platform === 'native';
    const vp = isPlainObject(ev.viewport) ? ev.viewport : null;
    const validViewport = Boolean(
      vp
      && Number.isFinite(Number(vp.width)) && Number(vp.width) > 0
      && Number.isFinite(Number(vp.height)) && Number(vp.height) > 0,
    );
    const metricsObj = isPlainObject(ev.metrics) ? ev.metrics : null;
    const validMetrics = Boolean(
      metricsObj
      && Object.values(metricsObj).some((v) => (typeof v === 'number' && Number.isFinite(v)) || typeof v === 'boolean'),
    );

    if (explicitFail) {
      validEvidenceCount++;
      if (platform === 'web') webRenderStatus = 'fail';
      else if (platform === 'native') nativeRenderStatus = 'fail';
      else {
        webRenderStatus = 'fail';
        nativeRenderStatus = 'fail';
      }
      blockingIssues.push({
        code: 'R3_RENDER_EVIDENCE_FAILED',
        redline: 'R3',
        severity: 'blocker',
        path: `/renderEvidence/${i}`,
        message: `Supplied ${validPlatform ? platform : 'unknown'} layout render evidence reported a failure`,
      });
      continue;
    }

    if (!validPlatform || !explicitPass || !validViewport || !validMetrics) {
      invalidEvidenceCount++;
      advisories.push({
        code: 'R3_RENDER_EVIDENCE_INVALID',
        redline: 'R3',
        severity: 'advisory',
        path: `/renderEvidence/${i}`,
        message: `renderEvidence[${i}] is incomplete (requires platform='web'|'native', status='pass', positive viewport {width,height}, and non-empty metrics); cannot be counted as render pass`,
      });
      continue;
    }

    validEvidenceCount++;
    if (platform === 'web' && webRenderStatus !== 'fail') webRenderStatus = 'pass';
    if (platform === 'native' && nativeRenderStatus !== 'fail') nativeRenderStatus = 'pass';
  }

  let renderStatus = 'pending';
  if (webRenderStatus === 'fail' || nativeRenderStatus === 'fail') {
    renderStatus = 'fail';
  } else if (webRenderStatus === 'pass' && nativeRenderStatus === 'pass') {
    renderStatus = 'pass';
  }

  const labelForDensity = rawShort || name.slice(0, 8);
  return {
    tiers: ['Wide', 'Medium', 'Compact', 'UltraCompact'],
    fontScaleRange: [0.85, 1.35],
    shortLabelChars: labelForDensity.length,
    reducedMotionCompatible: mot.allowReducedMotion !== false && mot.disableReducedMotion !== true,
    zenFallbackCompatible: mot.allowZenFallback !== false && mot.ignoreZenMode !== true,
    renderEvidenceStatus: renderStatus,
    webRenderStatus,
    nativeRenderStatus,
    validEvidenceCount,
    invalidEvidenceCount,
    renderEvidenceCount: evidenceList.length,
  };
}

// ── Unified Directory & Package Asset Graph Auditor ─────────────────────────

function collectFilesRecursively(rootDir, relPrefix = '', depth = 0, out = []) {
  if (depth > 4) return out;
  const fullDir = relPrefix ? path.join(rootDir, relPrefix) : rootDir;
  let entries;
  try { entries = fs.readdirSync(fullDir, { withFileTypes: true }); } catch { return out; }
  for (const e of entries) {
    const rel = relPrefix ? `${relPrefix}/${e.name}` : e.name;
    const full = path.join(fullDir, e.name);
    if (e.isSymbolicLink()) {
      out.push({ rel, full, symlink: true });
      continue;
    }
    if (e.isDirectory()) {
      collectFilesRecursively(rootDir, rel, depth + 1, out);
    } else if (e.isFile()) {
      out.push({ rel, full, symlink: false });
    }
  }
  return out;
}

function auditAssetBufferAgainstNode(assetKey, buf, node, profile, blockingIssues, advisories, decodeLevels = null, opts = {}) {
  const ext = path.extname(assetKey).toLowerCase();
  const extFmt = detectExpectedFormatFromAssetKey(assetKey);
  const detected = detectBinaryMagic(buf);

  // Font binary detection (including spoofed extension & multi-declaration verification on shared source)
  if (node?.role === 'font' || FONT_EXT_SET.has(ext) || ['woff2', 'ttf', 'otf'].includes(detected)) {
    const fontEntries = Array.isArray(node?.fontMetas) && node.fontMetas.length > 0
      ? node.fontMetas
      : [{ meta: node?.fontMeta || {}, referencedBy: `/assets/${assetKey}`, expectedFormat: node?.expectedFormat || null }];
    if (node && !node.expectedKinds.includes(detected)) {
      blockingIssues.push({
        code: 'R2_FONT_FORMAT_MISMATCH',
        redline: 'R2',
        severity: 'blocker',
        path: `/assets/${assetKey}`,
        actual: detected,
        expected: node.expectedKinds.join(' | '),
        message: `Asset "${assetKey}" actual font format (${detected}) does not match declared role/format (${node.expectedKinds.join('|')})`,
      });
    }
    for (const entry of fontEntries) {
      const expectedFmt = entry.expectedFormat || (FONT_EXT_SET.has(ext) ? extFmt : detected);
      const fontCheck = validateFontAsset(buf, expectedFmt, entry.meta || {}, profile);
      if (decodeLevels && fontCheck.binaryDecodeLevel) {
        decodeLevels[assetKey] = fontCheck.binaryDecodeLevel;
      }
      for (const bi of fontCheck.blockingIssues) {
        blockingIssues.push({ ...bi, path: entry.referencedBy || `/assets/${assetKey}` });
      }
      for (const adv of fontCheck.advisories) {
        advisories.push({ ...adv, path: entry.referencedBy || `/assets/${assetKey}` });
      }
    }
    return;
  }

  if (node?.role === 'license' || (isLicenseAssetKey(assetKey) && !IMAGE_EXT_SET.has(ext))) {
    const magic = validateBinaryAssetMagic(buf, 'license');
    if (!magic.ok) {
      blockingIssues.push({
        code: 'R2_ASSET_MAGIC_MISMATCH',
        redline: 'R2',
        severity: 'blocker',
        path: `/assets/${assetKey}`,
        message: `${assetKey}: ${magic.error}`,
      });
      return;
    }
    if (decodeLevels) decodeLevels[assetKey] = 'text_utf8_verified';
    const txt = buf.toString('utf8');
    if (hasHostAbsolutePath(txt)) {
      blockingIssues.push({
        code: 'R2_HOST_ABSOLUTE_PATH',
        redline: 'R2',
        severity: 'blocker',
        path: `/assets/${assetKey}`,
        message: `Host absolute path detected in license asset "${assetKey}"`,
      });
    }
    return;
  }

  if (IMAGE_EXT_SET.has(ext) || ['png', 'jpeg', 'webp', 'svg'].includes(detected)) {
    const expectedFmt = IMAGE_EXT_SET.has(ext) ? extFmt : detected;
    const magic = validateBinaryAssetMagic(buf, expectedFmt);
    if (!magic.ok) {
      blockingIssues.push({
        code: magic.code || 'R2_ASSET_MAGIC_MISMATCH',
        redline: 'R2',
        severity: 'blocker',
        path: `/assets/${assetKey}`,
        message: `${assetKey}: ${magic.error}`,
      });
      return;
    }
    if (decodeLevels && magic.binaryDecodeLevel) {
      decodeLevels[assetKey] = magic.binaryDecodeLevel;
    }
    if (node && !node.expectedKinds.includes(magic.detected)) {
      blockingIssues.push({
        code: 'R2_ASSET_ROLE_MISMATCH',
        redline: 'R2',
        severity: 'blocker',
        path: `/assets/${assetKey}`,
        actual: magic.detected,
        expected: node.expectedKinds.join(' | '),
        message: `Asset "${assetKey}" content type (${magic.detected}) does not match referenced role "${node.role}"`,
      });
    }
    if (magic.detected === 'svg') {
      const svgRole = node?.role === 'icon' ? 'icon' : 'scene';
      const san = sanitizeThemeSvg(buf, { role: svgRole });
      if (decodeLevels && san.ok) decodeLevels[assetKey] = 'svg_static_subset_parsed';
      if (!san.ok) {
        blockingIssues.push({
          code: 'R2_SVG_UNSAFE',
          redline: 'R2',
          severity: 'blocker',
          path: `/assets/${assetKey}`,
          message: `Unsafe SVG in "${assetKey}": ${san.violations.map((v) => v.code).join(', ')}`,
          context: { violations: san.violations },
        });
      }
    }
    return;
  }

  blockingIssues.push({
    code: 'R2_UNSUPPORTED_ASSET_FILE',
    redline: 'R2',
    severity: 'blocker',
    path: `/assets/${assetKey}`,
    message: `Unsupported asset file type: "${assetKey}"`,
  });
}

function auditThemeDirectoryFiles(themeDir, manifest, profile, blockingIssues, advisories, opts = {}) {
  const files = collectFilesRecursively(themeDir);
  const graph = buildThemeAssetGraph(manifest);
  const presentKeys = new Map();
  const binaryDecodeLevels = {};
  let totalBytes = 0;
  let assetCount = 0;

  for (const item of files) {
    if (item.symlink) {
      blockingIssues.push({
        code: 'R2_SYMLINK_FORBIDDEN',
        redline: 'R2',
        severity: 'blocker',
        path: `/files/${item.rel}`,
        message: `Symbolic link "${item.rel}" is forbidden inside theme directory`,
      });
      continue;
    }
    const st = fs.statSync(item.full);
    totalBytes += st.size;
    if (item.rel === 'manifest.json') continue;
    if (item.rel === 'README.md') {
      const readmeText = fs.readFileSync(item.full, 'utf8');
      if (hasHostAbsolutePath(readmeText)) {
        blockingIssues.push({
          code: 'R2_HOST_ABSOLUTE_PATH',
          redline: 'R2',
          severity: 'blocker',
          path: `/files/${item.rel}`,
          message: 'Host absolute path detected in README.md',
        });
      }
      continue;
    }

    assetCount++;
    if (!isValidAssetKey(item.rel)) {
      blockingIssues.push({
        code: 'R2_ASSET_KEY_INVALID',
        redline: 'R2',
        severity: 'blocker',
        path: `/files/${item.rel}`,
        message: `Invalid theme asset filename "${item.rel}"`,
      });
      continue;
    }

    const buf = fs.readFileSync(item.full);
    presentKeys.set(item.rel, crypto.createHash('sha256').update(buf).digest('hex'));
    const node = graph.nodes.get(item.rel) || null;
    if (!node) {
      blockingIssues.push({
        code: 'R2_UNREFERENCED_ASSET',
        redline: 'R2',
        severity: 'blocker',
        path: `/files/${item.rel}`,
        message: `Unreferenced asset "${item.rel}" is not declared in manifest asset graph`,
      });
    }
    auditAssetBufferAgainstNode(item.rel, buf, node, profile, blockingIssues, advisories, binaryDecodeLevels, opts);
  }

  // Closure check: every manifest-referenced asset must exist in directory
  for (const [refKey, node] of graph.nodes.entries()) {
    if (!presentKeys.has(refKey)) {
      blockingIssues.push({
        code: 'R2_ASSET_REF_MISSING',
        redline: 'R2',
        severity: 'blocker',
        path: node.referencedBy[0] || '/',
        actual: refKey,
        message: `Declared asset "${refKey}" is missing from theme directory`,
      });
    }
  }

  if (profile === 'community' && totalBytes > MAX_COMMUNITY_PR_BYTES) {
    blockingIssues.push({
      code: 'R2_COMMUNITY_SIZE_EXCEEDED',
      redline: 'R2',
      severity: 'blocker',
      path: '/',
      actual: totalBytes,
      expected: MAX_COMMUNITY_PR_BYTES,
      message: `Theme directory size (${totalBytes} bytes) exceeds 2 MiB community Git limit`,
    });
  }

  const assetGraphDigest = crypto
    .createHash('sha256')
    .update(canonicalizeJson(Object.fromEntries(presentKeys.entries())), 'utf8')
    .digest('hex');

  return { totalBytes, assetCount, assetGraphDigest, binaryDecodeLevels };
}

// ── Public Audit Entrypoints ────────────────────────────────────────────────

function buildAuditSummary(blockingIssues, advisories, renderStatus) {
  const pending = renderStatus === 'pending' ? 1 : 0;
  return {
    blockers: blockingIssues.length,
    warnings: advisories.length,
    pending,
  };
}

export function auditThemeManifest(manifest, opts = {}) {
  const profile = ALLOWED_AUDIT_PROFILES.includes(opts.profile) ? opts.profile : 'community';
  const blockingIssues = [];
  const advisories = [];

  if (!isPlainObject(manifest)) {
    const issue = {
      code: 'R2_MANIFEST_NOT_OBJECT',
      redline: 'R2',
      severity: 'blocker',
      path: '/',
      message: 'Theme manifest must be a JSON object',
    };
    return {
      schema: THEME_AUDIT_SCHEMA,
      rulesetVersion: THEME_AUDIT_RULESET_VERSION,
      ok: false,
      status: 'fail',
      themeId: null,
      profile,
      summary: { blockers: 1, warnings: 0, pending: 1 },
      blockingIssues: [issue],
      advisories: [],
      findings: [issue],
      redlines: { readability: 'fail', security: 'fail', responsive: 'fail', responsiveStatic: 'fail', responsiveRender: 'pending' },
      metrics: {},
      manifestDigest: null,
      generatedAt: new Date().toISOString(),
    };
  }

  let manifestDigest = null;
  let manifestBytes = 0;
  try {
    const canonical = canonicalizeJson(manifest);
    manifestBytes = Buffer.byteLength(canonical, 'utf8');
    manifestDigest = crypto.createHash('sha256').update(canonical, 'utf8').digest('hex');
    if (manifestBytes > MAX_MANIFEST_BYTES) {
      blockingIssues.push({
        code: 'R2_MANIFEST_OVERSIZED',
        redline: 'R2',
        severity: 'blocker',
        path: '/',
        actual: manifestBytes,
        expected: MAX_MANIFEST_BYTES,
        message: `Manifest size (${manifestBytes} bytes) exceeds 256 KiB limit`,
      });
    }
  } catch (err) {
    blockingIssues.push({
      code: 'R2_MANIFEST_CANONICAL_ERROR',
      redline: 'R2',
      severity: 'blocker',
      path: '/',
      message: 'Manifest cannot be canonicalized: ' + String(err?.message || err),
    });
  }

  const r1Metrics = auditRedline1(manifest, profile, blockingIssues, advisories, opts);
  auditRedline2Manifest(manifest, { ...opts, profile }, blockingIssues, advisories);
  const r3Metrics = auditRedline3(manifest, opts, blockingIssues, advisories);

  const graphErrors = buildThemeAssetGraph(manifest).errors;
  for (const ge of graphErrors) {
    blockingIssues.push({
      code: ge.code,
      redline: 'R2',
      severity: 'blocker',
      path: ge.path || '/',
      message: ge.message,
    });
  }

  let dirTotalBytes = manifestBytes;
  let dirAssetCount = 0;
  let assetGraphDigest = null;
  let binaryDecodeLevels = {};
  if (typeof opts.themeDir === 'string' && opts.themeDir && fs.existsSync(opts.themeDir)) {
    const dirResult = auditThemeDirectoryFiles(opts.themeDir, manifest, profile, blockingIssues, advisories, opts);
    dirTotalBytes = dirResult.totalBytes;
    dirAssetCount = dirResult.assetCount;
    assetGraphDigest = dirResult.assetGraphDigest;
    binaryDecodeLevels = dirResult.binaryDecodeLevels || {};
  }

  const r1Fail = blockingIssues.some((i) => i.redline === 'R1');
  const r2Fail = blockingIssues.some((i) => i.redline === 'R2');
  const r3Fail = blockingIssues.some((i) => i.redline === 'R3');
  const staticBlockers = blockingIssues.filter((i) => i.code !== 'R3_RENDER_EVIDENCE_FAILED');
  const staticStatus = staticBlockers.length === 0 ? 'pass' : 'fail';
  const webRenderStatus = r3Metrics.webRenderStatus;
  const nativeRenderStatus = r3Metrics.nativeRenderStatus;
  const renderStatus = r3Metrics.renderEvidenceStatus;
  const responsiveOverall = r3Fail ? 'fail' : (renderStatus === 'pending' ? 'pending' : 'pass');
  const overallStatus = blockingIssues.length > 0
    ? 'fail'
    : (renderStatus === 'pass' ? 'pass' : 'static_pass_render_pending');

  return {
    schema: THEME_AUDIT_SCHEMA,
    rulesetVersion: THEME_AUDIT_RULESET_VERSION,
    ok: blockingIssues.length === 0,
    status: blockingIssues.length === 0 ? 'pass' : 'fail',
    staticStatus,
    webRenderStatus,
    nativeRenderStatus,
    overallStatus,
    themeId: typeof manifest.id === 'string' ? manifest.id.trim() : null,
    profile,
    summary: buildAuditSummary(blockingIssues, advisories, renderStatus),
    blockingIssues,
    advisories,
    findings: [...blockingIssues, ...advisories],
    redlines: {
      readability: r1Fail ? 'fail' : 'pass',
      security: r2Fail ? 'fail' : 'pass',
      responsive: responsiveOverall,
      responsiveStatic: r3Fail ? 'fail' : 'pass',
      responsiveRender: renderStatus,
    },
    renderVerification: {
      status: renderStatus,
      webRenderStatus,
      nativeRenderStatus,
      validEvidenceCount: r3Metrics.validEvidenceCount,
      invalidEvidenceCount: r3Metrics.invalidEvidenceCount,
      evidenceCount: r3Metrics.renderEvidenceCount,
    },
    metrics: {
      ...r1Metrics,
      responsive: r3Metrics,
      manifestBytes,
      packageBytes: dirTotalBytes,
      assetCount: dirAssetCount,
      binaryDecodeLevels,
    },
    manifestDigest,
    ...(assetGraphDigest ? { assetGraphDigest } : {}),
    generatedAt: new Date().toISOString(),
  };
}

export function auditSoulthemePackage(pkg, opts = {}) {
  const profile = ALLOWED_AUDIT_PROFILES.includes(opts.profile) ? opts.profile : 'community';
  const blockingIssues = [];
  const advisories = [];

  if (!isPlainObject(pkg)) {
    const issue = {
      code: 'R2_PACKAGE_NOT_OBJECT',
      redline: 'R2',
      severity: 'blocker',
      path: '/',
      message: '.soultheme package must be a JSON object',
    };
    return {
      schema: THEME_AUDIT_SCHEMA,
      rulesetVersion: THEME_AUDIT_RULESET_VERSION,
      ok: false,
      status: 'fail',
      themeId: null,
      profile,
      summary: { blockers: 1, warnings: 0, pending: 1 },
      blockingIssues: [issue],
      advisories: [],
      findings: [issue],
      redlines: { readability: 'fail', security: 'fail', responsive: 'fail', responsiveStatic: 'fail', responsiveRender: 'pending' },
      metrics: {},
      manifestDigest: null,
      assetGraphDigest: null,
      generatedAt: new Date().toISOString(),
    };
  }

  if (hasDangerousKey(pkg)) {
    blockingIssues.push({
      code: 'R2_DANGEROUS_KEYS',
      redline: 'R2',
      severity: 'blocker',
      path: '/',
      message: '.soultheme package contains forbidden prototype pollution keys',
    });
  }

  const pkgSchema = pkg.schema;
  const isV11Pkg = pkgSchema === SOULTHEME_SCHEMA_V11;
  const isV1Pkg = pkgSchema === SOULTHEME_SCHEMA_V1;
  if (!isV11Pkg && !isV1Pkg) {
    blockingIssues.push({
      code: 'UNSUPPORTED_THEME_SCHEMA',
      redline: 'R2',
      severity: 'blocker',
      path: '/schema',
      actual: pkgSchema || null,
      expected: SUPPORTED_SOULTHEME_SCHEMAS.join(' | '),
      message: `Unsupported .soultheme package schema: "${pkgSchema}"`,
    });
  }

  if (!isPlainObject(pkg.manifest)) {
    blockingIssues.push({
      code: 'R2_PACKAGE_MANIFEST_MISSING',
      redline: 'R2',
      severity: 'blocker',
      path: '/manifest',
      message: '.soultheme package is missing manifest object',
    });
  } else {
    // Validate package schema vs manifest schema pairing (P1-04)
    if (isV1Pkg && pkg.manifest.schema !== THEME_SCHEMA_V1) {
      blockingIssues.push({
        code: 'R2_SCHEMA_PAIR_MISMATCH',
        redline: 'R2',
        severity: 'blocker',
        path: '/manifest/schema',
        actual: pkg.manifest.schema || null,
        expected: THEME_SCHEMA_V1,
        message: 'agentsoul.soultheme/v1 package requires an agentsoul.theme/v1 manifest',
      });
    } else if (isV11Pkg && pkg.manifest.schema !== THEME_SCHEMA_V11) {
      blockingIssues.push({
        code: 'R2_SCHEMA_PAIR_MISMATCH',
        redline: 'R2',
        severity: 'blocker',
        path: '/manifest/schema',
        actual: pkg.manifest.schema || null,
        expected: THEME_SCHEMA_V11,
        message: 'agentsoul.soultheme/v1.1 package requires an agentsoul.theme/v1.1 manifest',
      });
    }
  }

  const assets = isPlainObject(pkg.assets) ? pkg.assets : {};
  if (pkg.assets != null && !isPlainObject(pkg.assets)) {
    blockingIssues.push({
      code: 'R2_PACKAGE_ASSETS_INVALID',
      redline: 'R2',
      severity: 'blocker',
      path: '/assets',
      message: '.soultheme package assets must be an object',
    });
  }

  const declaredSha = typeof pkg.sha256 === 'string' ? pkg.sha256.trim().toLowerCase() : '';
  let canonicalDigest = null;
  if (isPlainObject(pkg.manifest)) {
    try {
      canonicalDigest = computeCanonicalPackageDigest({ manifest: pkg.manifest, assets });
    } catch (err) {
      blockingIssues.push({
        code: 'R2_PACKAGE_CANONICAL_ERROR',
        redline: 'R2',
        severity: 'blocker',
        path: '/',
        message: 'Package cannot be canonicalized: ' + String(err?.message || err),
      });
    }
  }

  if (!declaredSha || !SHA256_RE.test(declaredSha)) {
    blockingIssues.push({
      code: 'R2_PACKAGE_SHA256_MISSING',
      redline: 'R2',
      severity: 'blocker',
      path: '/sha256',
      message: '.soultheme package requires a valid 64-hex top-level sha256 digest',
    });
  } else if (canonicalDigest) {
    let matched = declaredSha === canonicalDigest;
    if (!matched && isV1Pkg) {
      const legacyDigest = crypto
        .createHash('sha256')
        .update(JSON.stringify({ manifest: pkg.manifest, assets }), 'utf8')
        .digest('hex');
      matched = declaredSha === legacyDigest;
    }
    if (!matched) {
      blockingIssues.push({
        code: 'R2_PACKAGE_SHA256_MISMATCH',
        redline: 'R2',
        severity: 'blocker',
        path: '/sha256',
        actual: declaredSha,
        expected: canonicalDigest,
        message: '.soultheme top-level sha256 does not match canonical { manifest, assets } digest',
      });
    }
  }

  const mfReport = isPlainObject(pkg.manifest)
    ? auditThemeManifest(pkg.manifest, { ...opts, profile })
    : null;
  if (mfReport) {
    blockingIssues.push(...mfReport.blockingIssues);
    advisories.push(...mfReport.advisories);
  }

  const graph = isPlainObject(pkg.manifest) ? buildThemeAssetGraph(pkg.manifest) : { nodes: new Map(), inlineDataUris: [], errors: [] };

  const seenKeysLower = new Set();
  const decodedAssets = new Map();
  const pkgBinaryDecodeLevels = {};
  let totalAssetBytes = 0;

  for (const [assetKey, rawVal] of Object.entries(assets)) {
    if (FORBIDDEN_KEYS.has(assetKey)) {
      blockingIssues.push({
        code: 'R2_DANGEROUS_KEYS',
        redline: 'R2',
        severity: 'blocker',
        path: `/assets/${assetKey}`,
        message: `Forbidden asset key "${assetKey}"`,
      });
      continue;
    }
    if (!isValidAssetKey(assetKey)) {
      blockingIssues.push({
        code: 'R2_ASSET_KEY_INVALID',
        redline: 'R2',
        severity: 'blocker',
        path: `/assets/${assetKey}`,
        message: `Invalid asset key "${assetKey}"`,
      });
      continue;
    }
    const lowerKey = assetKey.toLowerCase();
    if (seenKeysLower.has(lowerKey)) {
      blockingIssues.push({
        code: 'R2_ASSET_KEY_CASE_COLLISION',
        redline: 'R2',
        severity: 'blocker',
        path: `/assets/${assetKey}`,
        message: `Case-insensitive collision on asset key "${assetKey}"`,
      });
      continue;
    }
    seenKeysLower.add(lowerKey);

    if (typeof rawVal !== 'string' || !rawVal.trim()) {
      blockingIssues.push({
        code: 'R2_ASSET_VALUE_INVALID',
        redline: 'R2',
        severity: 'blocker',
        path: `/assets/${assetKey}`,
        message: `Asset "${assetKey}" must be a base64 data URI string`,
      });
      continue;
    }

    const dec = decodeBase64DataUri(rawVal, MAX_IMPORT_ASSETS_BYTES, { strictBase64: isV11Pkg });
    if (!dec.ok) {
      blockingIssues.push({
        code: 'R2_ASSET_DECODE_FAILED',
        redline: 'R2',
        severity: 'blocker',
        path: `/assets/${assetKey}`,
        message: `Asset "${assetKey}" failed validation: ${dec.error}`,
      });
      continue;
    }

    const keyFmt = detectExpectedFormatFromAssetKey(assetKey);
    const isLegacySlotKey = isV1Pkg && (assetKey === 'backdrop' || assetKey === 'preview');
    if (!isLegacySlotKey) {
      if (keyFmt === 'unknown') {
        blockingIssues.push({
          code: 'R2_UNSUPPORTED_ASSET_FILE',
          redline: 'R2',
          severity: 'blocker',
          path: `/assets/${assetKey}`,
          message: `Asset "${assetKey}" uses an unsupported extension or filename`,
        });
      } else if (keyFmt !== dec.format) {
        blockingIssues.push({
          code: 'R2_ASSET_EXT_MISMATCH',
          redline: 'R2',
          severity: 'blocker',
          path: `/assets/${assetKey}`,
          actual: dec.format,
          expected: keyFmt,
          message: `Asset "${assetKey}" extension/name (${keyFmt}) does not match binary format (${dec.format})`,
        });
      }
    }

    totalAssetBytes += dec.sizeBytes;
    decodedAssets.set(assetKey, dec);

    // Map legacy v1 slot aliases ('backdrop' / 'preview') to graph node if applicable
    let graphNode = graph.nodes.get(assetKey) || null;
    if (!graphNode && isV1Pkg && assetKey === 'backdrop' && pkg.manifest?.backdrop?.image) {
      graphNode = graph.nodes.get(pkg.manifest.backdrop.image) || null;
    }
    if (!graphNode && isV1Pkg && assetKey === 'preview' && pkg.manifest?.preview) {
      graphNode = graph.nodes.get(pkg.manifest.preview) || null;
    }
    if (!graphNode && !(isV1Pkg && (assetKey === 'backdrop' || assetKey === 'preview'))) {
      blockingIssues.push({
        code: 'R2_UNREFERENCED_ASSET',
        redline: 'R2',
        severity: 'blocker',
        path: `/assets/${assetKey}`,
        message: `Unreferenced asset "${assetKey}" in .soultheme package is not referenced by manifest`,
      });
    }

    auditAssetBufferAgainstNode(assetKey, dec.buf, graphNode, profile, blockingIssues, advisories, pkgBinaryDecodeLevels, opts);
  }

  if (totalAssetBytes > MAX_IMPORT_ASSETS_BYTES) {
    blockingIssues.push({
      code: 'R2_ASSETS_BUDGET_EXCEEDED',
      redline: 'R2',
      severity: 'blocker',
      path: '/assets',
      actual: totalAssetBytes,
      expected: MAX_IMPORT_ASSETS_BYTES,
      message: `Total bundled assets (${totalAssetBytes} bytes) exceed 12 MiB limit`,
    });
  }

  const totalPkgBytes = (mfReport?.metrics?.manifestBytes || 0) + totalAssetBytes;
  if (profile === 'community' && totalPkgBytes > MAX_COMMUNITY_PR_BYTES) {
    blockingIssues.push({
      code: 'R2_COMMUNITY_SIZE_EXCEEDED',
      redline: 'R2',
      severity: 'blocker',
      path: '/',
      actual: totalPkgBytes,
      expected: MAX_COMMUNITY_PR_BYTES,
      message: `Package size (${totalPkgBytes} bytes) exceeds 2 MiB community Git limit`,
    });
  }

  // Complete asset graph closure check for ALL declared references (including backdrop.image & preview!)
  for (const [refKey, node] of graph.nodes.entries()) {
    const presentDirectly = decodedAssets.has(refKey);
    const presentViaV1Slot = isV1Pkg
      && ((node.role === 'backdrop' && decodedAssets.has('backdrop'))
        || (node.role === 'preview' && decodedAssets.has('preview')));
    if (!presentDirectly && !presentViaV1Slot) {
      blockingIssues.push({
        code: 'R2_ASSET_REF_MISSING',
        redline: 'R2',
        severity: 'blocker',
        path: node.referencedBy[0] || '/',
        actual: refKey,
        message: `Referenced asset "${refKey}" is missing from .soultheme assets bundle`,
      });
    }
  }

  const assetGraphDigest = crypto
    .createHash('sha256')
    .update(canonicalizeJson(Object.fromEntries(Array.from(decodedAssets.entries()).map(([k, v]) => [k, v.sha256]))), 'utf8')
    .digest('hex');

  const r1Fail = blockingIssues.some((i) => i.redline === 'R1');
  const r2Fail = blockingIssues.some((i) => i.redline === 'R2');
  const r3Fail = blockingIssues.some((i) => i.redline === 'R3');
  const staticBlockers = blockingIssues.filter((i) => i.code !== 'R3_RENDER_EVIDENCE_FAILED');
  const staticStatus = staticBlockers.length === 0 ? 'pass' : 'fail';
  const webRenderStatus = mfReport?.renderVerification?.webRenderStatus || 'pending';
  const nativeRenderStatus = mfReport?.renderVerification?.nativeRenderStatus || 'pending';
  const renderStatus = mfReport?.renderVerification?.status || 'pending';
  const responsiveOverall = r3Fail ? 'fail' : (renderStatus === 'pending' ? 'pending' : 'pass');
  const overallStatus = blockingIssues.length > 0
    ? 'fail'
    : (renderStatus === 'pass' ? 'pass' : 'static_pass_render_pending');

  return {
    schema: THEME_AUDIT_SCHEMA,
    rulesetVersion: THEME_AUDIT_RULESET_VERSION,
    ok: blockingIssues.length === 0,
    status: blockingIssues.length === 0 ? 'pass' : 'fail',
    staticStatus,
    webRenderStatus,
    nativeRenderStatus,
    overallStatus,
    themeId: mfReport?.themeId || null,
    profile,
    summary: buildAuditSummary(blockingIssues, advisories, renderStatus),
    blockingIssues,
    advisories,
    findings: [...blockingIssues, ...advisories],
    redlines: {
      readability: r1Fail ? 'fail' : 'pass',
      security: r2Fail ? 'fail' : 'pass',
      responsive: responsiveOverall,
      responsiveStatic: r3Fail ? 'fail' : 'pass',
      responsiveRender: renderStatus,
    },
    renderVerification: {
      status: renderStatus,
      webRenderStatus,
      nativeRenderStatus,
      validEvidenceCount: mfReport?.renderVerification?.validEvidenceCount || 0,
      invalidEvidenceCount: mfReport?.renderVerification?.invalidEvidenceCount || 0,
      evidenceCount: mfReport?.renderVerification?.evidenceCount || 0,
    },
    metrics: {
      ...(mfReport?.metrics || {}),
      packageBytes: totalPkgBytes,
      assetBytes: totalAssetBytes,
      assetCount: decodedAssets.size,
      binaryDecodeLevels: {
        ...(mfReport?.metrics?.binaryDecodeLevels || {}),
        ...pkgBinaryDecodeLevels,
      },
    },
    manifestDigest: mfReport?.manifestDigest || null,
    assetGraphDigest,
    packageDigest: canonicalDigest,
    generatedAt: new Date().toISOString(),
  };
}
