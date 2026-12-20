/**
 * AgentSoul v4 Unified Theme Engine — Zero-FOUC Runtime Compiler & State Manager
 * -------------------------------------------------------------------------------
 * - Synchronous first-paint hydration from localStorage['as-theme-cache-v1']
 * - Async reconciliation with GET /api/themes & persistence via POST /api/themes/active
 * - Compiles agentsoul.theme/v1 manifests + 5-axis overrides into full CSS custom properties:
 *     tokens.css modern vars + --as-* legacy vars + .onyx / --pt-* / --chart-1..5 + wallpaper + companion
 * - Supports non-destructive live preview (previewTheme / cancelPreview / Esc restore)
 * - Cross-tab localStorage synchronization & CustomEvent('as-theme-change') broadcast
 */

import { apiGet, apiPost, apiDelete, getToken } from './api.js';

const CACHE_KEY = 'as-theme-cache-v1';
const LEGACY_THEME_KEY = 'as-theme';
const RECENT_KEY = 'as-theme-recent-v1';
const STYLE_EL_ID = 'as-theme-vars';

const SURFACE_STYLES = new Set(['glass', 'liquid-glass', 'chamfer', 'double-rim', 'paper', 'bookmark', 'solid']);
const MOTION_MODES = new Set(['full', 'rich', 'normal', 'reduced', 'off', 'zen']);

export const P3R_CHARACTER_IDS = Object.freeze([
  'p3r-claude',
  'p3r-deepseek',
  'p3r-gemini',
  'p3r-glm',
  'p3r-gpt',
  'p3r-grok',
  'p3r-kimi',
  'p3r-minimax',
  'p3r-qwen',
]);

// 9 位 P3R 角色 Style 1 负空间立绘（2160x3240）实测边缘中位纯色表（与桌面端 0 色差对齐）
export const P3R_NEGATIVE_SPACE_BG_MAP = Object.freeze({
  'p3r-gemini': '#27126B',
  gemini: '#27126B',
  'p3r-deepseek': '#0A3EB8',
  deepseek: '#0A3EB8',
  'p3r-reload': '#0A3EB8',
  'p3r-gpt': '#C2D1ED',
  chatgpt: '#C2D1ED',
  gpt: '#C2D1ED',
  'p3r-claude': '#D94D17',
  claude: '#D94D17',
  'p3r-kimi': '#17192B',
  kimi: '#17192B',
  'p3r-qwen': '#E5EAFB',
  qwen: '#E5EAFB',
  'p3r-minimax': '#F66D60',
  minimax: '#F66D60',
  'p3r-grok': '#A10B2A',
  grok: '#A10B2A',
  'p3r-glm': '#262C34',
  glm: '#262C34',
});

const P3R_CHARACTER_SET = new Set(P3R_CHARACTER_IDS);

export function resolveP3rNegativeSpaceColor(theme, assetUrl = '', overrides = {}) {
  const bd = (theme && theme.backdrop) || {};
  if (typeof bd.negativeSpaceColor === 'string' && parseColorToRgb(bd.negativeSpaceColor)) {
    return rgbToHex(parseColorToRgb(bd.negativeSpaceColor));
  }
  const slug = String((overrides && overrides.p3rWallpaperSlug) || '').trim().toLowerCase();
  if (slug) {
    const baseChar = slug.replace(/[_-]s[12]$/, '');
    if (P3R_NEGATIVE_SPACE_BG_MAP[baseChar]) return P3R_NEGATIVE_SPACE_BG_MAP[baseChar];
  }
  const castId = String((overrides && overrides.p3rCastId) || '').trim().toLowerCase();
  if (castId && P3R_NEGATIVE_SPACE_BG_MAP[castId]) {
    return P3R_NEGATIVE_SPACE_BG_MAP[castId];
  }
  const tid = String((theme && theme.id) || '').trim().toLowerCase();
  if (tid && P3R_NEGATIVE_SPACE_BG_MAP[tid]) {
    return P3R_NEGATIVE_SPACE_BG_MAP[tid];
  }
  const u = String(assetUrl || '').toLowerCase();
  for (const [k, hex] of Object.entries(P3R_NEGATIVE_SPACE_BG_MAP)) {
    if (!k.startsWith('p3r-') && u.includes(k)) {
      return hex;
    }
  }
  return '';
}

export function isNegativeSpacePortraitBackdrop(theme, assetUrl = '', overrides = {}) {
  const bd = (theme && theme.backdrop) || {};
  const fit = typeof bd.fit === 'string' ? bd.fit.trim().toLowerCase() : '';
  const style = typeof bd.style === 'string' ? bd.style.trim().toLowerCase() : '';
  if (fit === 'negative-space' || fit === 'contain-portrait' || style === 'portrait') {
    return true;
  }
  if (fit === 'cover' || style === 'allout') {
    return false;
  }
  const slug = String((overrides && overrides.p3rWallpaperSlug) || '').trim().toLowerCase();
  if (slug && /(?:_s1|-s1)$/.test(slug)) {
    return true;
  }
  const url = String(assetUrl || '');
  const rawImg = typeof bd.image === 'string' ? bd.image : '';
  return /(?:_s1|-s1|style1|2160x3240|初始立绘|负空间|portrait)/i.test(`${url} ${rawImg}`);
}

export function classifyThemeGroup(theme) {
  if (!theme || typeof theme !== 'object') return 'flagship';
  const id = String(theme.id || '').toLowerCase();
  if (!theme.builtin) return 'community';
  if (P3R_CHARACTER_SET.has(id) || (id.startsWith('p3r-') && id !== 'p3r-reload')) {
    return 'p3r-character';
  }
  return 'flagship';
}

// ── Color & WCAG Utilities ──────────────────────────────────────────────────

export function parseColorToRgb(input) {
  if (!input) return null;
  if (Array.isArray(input) && input.length >= 3) {
    const r = Number(input[0]);
    const g = Number(input[1]);
    const b = Number(input[2]);
    if (Number.isFinite(r) && Number.isFinite(g) && Number.isFinite(b)) {
      return [clampByte(r), clampByte(g), clampByte(b)];
    }
    return null;
  }
  const str = String(input).trim();
  if (!str) return null;

  const hexMatch = str.match(/^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i);
  if (hexMatch) {
    const h = hexMatch[1];
    if (h.length === 3) {
      return [
        parseInt(h[0] + h[0], 16),
        parseInt(h[1] + h[1], 16),
        parseInt(h[2] + h[2], 16),
      ];
    }
    return [
      parseInt(h.slice(0, 2), 16),
      parseInt(h.slice(2, 4), 16),
      parseInt(h.slice(4, 6), 16),
    ];
  }

  const rgbMatch = str.match(/^rgba?\(\s*([\d.]+)\s*[,\s]\s*([\d.]+)\s*[,\s]\s*([\d.]+)/i);
  if (rgbMatch) {
    return [
      clampByte(Number(rgbMatch[1])),
      clampByte(Number(rgbMatch[2])),
      clampByte(Number(rgbMatch[3])),
    ];
  }

  const csvMatch = str.match(/^\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})\s*$/);
  if (csvMatch) {
    return [clampByte(Number(csvMatch[1])), clampByte(Number(csvMatch[2])), clampByte(Number(csvMatch[3]))];
  }

  return null;
}

function clampByte(v) {
  const n = Math.round(Number(v) || 0);
  return n < 0 ? 0 : n > 255 ? 255 : n;
}

function clamp(v, lo, hi) {
  const n = Number(v);
  if (!Number.isFinite(n)) return lo;
  return n < lo ? lo : n > hi ? hi : n;
}

export function rgbToHex(rgb) {
  if (!rgb || rgb.length < 3) return '#76A9FA';
  return (
    '#' +
    rgb
      .slice(0, 3)
      .map((c) => clampByte(c).toString(16).padStart(2, '0'))
      .join('')
      .toUpperCase()
  );
}

export function rgbaStr(color, alpha) {
  const rgb = parseColorToRgb(color) || [118, 169, 250];
  const a = clamp(alpha, 0, 1);
  return `rgba(${rgb[0]}, ${rgb[1]}, ${rgb[2]}, ${Number(a.toFixed(3))})`;
}

function parseColorAlpha(input) {
  if (typeof input !== 'string') return 1;
  const s = input.trim();
  const rgba = s.match(/^rgba\(\s*[\d.]+\s*,\s*[\d.]+\s*,\s*[\d.]+\s*,\s*([\d.]+)\s*\)$/i);
  if (rgba) return clamp(Number(rgba[1]), 0, 1);
  const hex8 = s.match(/^#[0-9a-f]{6}([0-9a-f]{2})$/i);
  if (hex8) return clamp(parseInt(hex8[1], 16) / 255, 0, 1);
  return 1;
}

function ensureMinSurfaceAlpha(color, minAlpha, fallbackRgb) {
  const rgb = parseColorToRgb(color) || fallbackRgb;
  const curA = parseColorAlpha(color);
  if (curA >= minAlpha) {
    return typeof color === 'string' && color.trim() ? color.trim() : rgbaStr(rgb, curA);
  }
  return rgbaStr(rgb, minAlpha);
}

export function mixRgb(rgbA, rgbB, t) {
  const a = parseColorToRgb(rgbA) || [118, 169, 250];
  const b = parseColorToRgb(rgbB) || [167, 139, 250];
  const k = clamp(t, 0, 1);
  return [
    clampByte(a[0] + (b[0] - a[0]) * k),
    clampByte(a[1] + (b[1] - a[1]) * k),
    clampByte(a[2] + (b[2] - a[2]) * k),
  ];
}

function channelLum(c) {
  const s = clampByte(c) / 255;
  return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
}

export function computeContrastRatio(fg, bg) {
  const a = parseColorToRgb(fg);
  const b = parseColorToRgb(bg);
  if (!a || !b) return null;
  const l1 = 0.2126 * channelLum(a[0]) + 0.7152 * channelLum(a[1]) + 0.0722 * channelLum(a[2]);
  const l2 = 0.2126 * channelLum(b[0]) + 0.7152 * channelLum(b[1]) + 0.0722 * channelLum(b[2]);
  const hi = Math.max(l1, l2);
  const lo = Math.min(l1, l2);
  return Math.round(((hi + 0.05) / (lo + 0.05)) * 100) / 100;
}

export function getThemeWcag(theme) {
  if (theme && theme.wcag) {
    const rawRatio = theme.wcag.ratio ?? theme.wcag.minRatio;
    if (Number.isFinite(Number(rawRatio)) && Number(rawRatio) > 0) {
      const ratio = Number(rawRatio);
      return {
        ratio,
        grade: theme.wcag.grade || theme.wcag.level || (ratio >= 7 ? 'AAA' : ratio >= 4.5 ? 'AA' : 'A'),
      };
    }
  }
  const p = (theme && theme.palette) || {};
  const text = (p.text && (p.text.primary || p.text.ink)) || '#EEF3FF';
  const bg = (p.surface && (p.surface.canvas || p.surface.void || p.surface.surface)) || '#0B101D';
  const ratio = computeContrastRatio(text, bg) || 12.4;
  return {
    ratio,
    grade: ratio >= 7 ? 'AAA' : ratio >= 4.5 ? 'AA' : 'A',
  };
}

// ── Built-in Offline Fallback Manifests (agentsoul.theme/v1) ────────────────

export const FALLBACK_THEMES = Object.freeze([
  {
    schema: 'agentsoul.theme/v1',
    id: 'obsidian-starlight',
    builtin: true,
    meta: {
      codeNum: '01',
      name: '月曜星夜',
      shortLabel: '月曜',
      subtitle: '墨曜玻璃与冰蓝紫微光，AgentSoul 默认深空星轨旗舰态',
      colorScheme: 'dark',
      category: 'signature',
      tags: ['默认', '深空', '墨曜玻璃', '旗舰'],
      characterId: 'default',
      aliases: ['dark', 'default', 'obsidian'],
    },
    palette: {
      surface: {
        void: '#070A12',
        canvas: '#0B101D',
        surface: 'rgba(15, 22, 38, 0.72)',
        surfaceStrong: 'rgba(18, 26, 46, 0.88)',
        elevated: 'rgba(24, 34, 58, 0.82)',
        input: 'rgba(10, 15, 28, 0.78)',
        hover: 'rgba(118, 169, 250, 0.09)',
        active: 'rgba(118, 169, 250, 0.16)',
      },
      text: { primary: '#EEF3FF', secondary: '#A6B4D0', muted: '#6C7C9D' },
      accent: {
        primary: '#76A9FA',
        secondary: '#A78BFA',
        gradient: 'linear-gradient(135deg, #76A9FA 0%, #A78BFA 100%)',
      },
      border: {
        subtle: 'rgba(148, 179, 255, 0.12)',
        default: 'rgba(148, 179, 255, 0.18)',
        glow: 'rgba(147, 197, 253, 0.30)',
        violet: 'rgba(167, 139, 250, 0.32)',
      },
      semantic: { ok: '#3DD9B3', warn: '#F5B841', bad: '#F87171', info: '#60A5FA' },
      layers: {
        echo: '#76A9FA',
        vital: '#3DD9B3',
        capability: '#A78BFA',
        archive: '#C4D4FF',
        ops: '#34D399',
        events: '#C084FC',
      },
      onyx: {
        background: '#050507',
        card: '#18171D',
        border: '#303035',
        secondary: '#323137',
        foreground: '#F4F4F6',
        primary: '#76A9FA',
        charts: ['#76A9FA', '#3DD9B3', '#A78BFA', '#F5B841', '#F472B6'],
      },
    },
    surface: {
      style: 'glass',
      radiusSm: 10,
      radiusMd: 14,
      radiusLg: 20,
      borderWidth: 1,
      doubleBorderInset: 5,
      glassBlurPx: 16,
      glassSaturatePct: 148,
      noiseOpacity: 0.03,
      topEdgeGradient: 'linear-gradient(90deg, transparent 0%, rgba(196, 220, 255, 0.36) 28%, rgba(196, 181, 253, 0.30) 72%, transparent 100%)',
      spotlightPrimary: 'rgba(118, 169, 250, 0.15)',
      spotlightSecondary: 'rgba(167, 139, 250, 0.08)',
    },
    backdrop: {
      image: '',
      assetUrl: '/assets/bg-nebula-ink.jpg',
      fallbackAsset: '/assets/bg-nebula-ink.jpg',
      opacity: 0.76,
      stageOpacity: 0.28,
      ambientGradients: [
        'radial-gradient(960px 520px at 14% -8%, rgba(118, 169, 250, 0.13), transparent 62%)',
        'radial-gradient(840px 480px at 86% 6%, rgba(167, 139, 250, 0.11), transparent 60%)',
        'radial-gradient(760px 440px at 50% 108%, rgba(61, 217, 179, 0.06), transparent 64%)',
      ],
      scrim: 'radial-gradient(88% 72% at 50% 38%, rgba(7, 10, 18, 0.44) 0%, rgba(7, 10, 18, 0.78) 68%, rgba(7, 10, 18, 0.94) 100%)',
      starfield: true,
    },
    motion: {
      defaultMode: 'normal',
      ease: 'cubic-bezier(0.22, 1, 0.36, 1)',
      spring: 'cubic-bezier(0.34, 1.36, 0.64, 1)',
      ambientPulseSec: 8,
      iridescentSweep: false,
    },
    typography: {
      sans: "'Segoe UI Variable Display', 'Segoe UI', 'PingFang SC', 'Microsoft YaHei UI', system-ui, sans-serif",
      display: "'Segoe UI Variable Display', 'PingFang SC', 'Microsoft YaHei UI', system-ui, sans-serif",
      mono: "'Cascadia Code', 'JetBrains Mono', 'Consolas', monospace",
      scale: 1,
    },
    companion: {
      avatarId: 'default',
      defaultStageMode: 'galaxy',
      badgeMotif: 'butterfly',
      stageAuraRgb: [118, 169, 250],
      stageSecondaryRgb: [167, 139, 250],
      stageGoldRgb: [245, 184, 65],
      greetingLines: ['月光刚好，今天也一起稳稳推进吧 ✦', '星辉蝶羽已就位，随时听候调遣。'],
    },
  },
  {
    schema: 'agentsoul.theme/v1',
    id: 'gemini-starcat',
    builtin: true,
    meta: {
      codeNum: '02',
      name: '星语猫娘',
      shortLabel: '星猫',
      subtitle: '银白异瞳极光棱镜 × 软绒星云微光，专属全息镭射扫光与猫耳星环',
      colorScheme: 'dark',
      category: 'character',
      tags: ['角色联动', '星语猫娘', '异瞳极光', '镭射扫光'],
      characterId: 'starcat',
      aliases: ['starcat', 'catgirl', 'gemini'],
    },
    palette: {
      surface: {
        void: '#0A0816',
        canvas: '#120E24',
        surface: 'rgba(24, 19, 44, 0.74)',
        surfaceStrong: 'rgba(28, 22, 52, 0.90)',
        elevated: 'rgba(38, 30, 68, 0.84)',
        input: 'rgba(15, 11, 30, 0.80)',
        hover: 'rgba(244, 143, 212, 0.11)',
        active: 'rgba(130, 196, 255, 0.18)',
      },
      text: { primary: '#FAF5FF', secondary: '#C9BFE0', muted: '#8E82AA' },
      accent: {
        primary: '#7AD7FF',
        secondary: '#F48FD4',
        gradient: 'linear-gradient(135deg, #7AD7FF 0%, #C084FC 52%, #F48FD4 100%)',
      },
      border: {
        subtle: 'rgba(216, 180, 254, 0.16)',
        default: 'rgba(192, 168, 255, 0.24)',
        glow: 'rgba(122, 215, 255, 0.42)',
        violet: 'rgba(244, 143, 212, 0.42)',
      },
      semantic: { ok: '#5EEAD4', warn: '#FCD34D', bad: '#FB7185', info: '#7AD7FF' },
      layers: {
        echo: '#7AD7FF',
        vital: '#5EEAD4',
        capability: '#F48FD4',
        archive: '#FDE68A',
        ops: '#A78BFA',
        events: '#F9A8D4',
      },
      onyx: {
        background: '#080612',
        card: '#19142B',
        border: '#382D54',
        secondary: '#2B2244',
        foreground: '#FAF5FF',
        primary: '#7AD7FF',
        charts: ['#7AD7FF', '#F48FD4', '#C084FC', '#FCD34D', '#5EEAD4'],
      },
    },
    surface: {
      style: 'glass',
      radiusSm: 12,
      radiusMd: 16,
      radiusLg: 22,
      borderWidth: 1,
      doubleBorderInset: 5,
      glassBlurPx: 18,
      glassSaturatePct: 168,
      noiseOpacity: 0.025,
      topEdgeGradient: 'linear-gradient(90deg, transparent 0%, rgba(122, 215, 255, 0.52) 25%, rgba(244, 143, 212, 0.48) 65%, rgba(252, 211, 77, 0.42) 85%, transparent 100%)',
      spotlightPrimary: 'rgba(122, 215, 255, 0.17)',
      spotlightSecondary: 'rgba(244, 143, 212, 0.12)',
    },
    backdrop: {
      image: '',
      assetUrl: '/assets/bg-yanqing-sanctum.jpg',
      fallbackAsset: '/assets/bg-nebula-ink.jpg',
      opacity: 0.72,
      stageOpacity: 0.34,
      ambientGradients: [
        'radial-gradient(900px 500px at 14% -6%, rgba(122, 215, 255, 0.16), transparent 60%)',
        'radial-gradient(860px 500px at 88% 8%, rgba(244, 143, 212, 0.15), transparent 60%)',
        'radial-gradient(720px 420px at 52% 106%, rgba(252, 211, 77, 0.09), transparent 62%)',
      ],
      scrim: 'radial-gradient(88% 72% at 50% 38%, rgba(10, 8, 22, 0.42) 0%, rgba(10, 8, 22, 0.76) 68%, rgba(10, 8, 22, 0.94) 100%)',
      starfield: true,
    },
    motion: {
      defaultMode: 'rich',
      ease: 'cubic-bezier(0.22, 1, 0.36, 1)',
      spring: 'cubic-bezier(0.34, 1.42, 0.64, 1)',
      ambientPulseSec: 6.5,
      iridescentSweep: true,
    },
    typography: {
      sans: "'Segoe UI Variable Display', 'PingFang SC', 'Microsoft YaHei UI', system-ui, sans-serif",
      display: "'Segoe UI Variable Display', 'PingFang SC', system-ui, sans-serif",
      mono: "'Cascadia Code', 'JetBrains Mono', 'Consolas', monospace",
      scale: 1,
    },
    companion: {
      avatarId: 'default',
      defaultStageMode: 'live2d',
      badgeMotif: 'starcat',
      stageAuraRgb: [122, 215, 255],
      stageSecondaryRgb: [244, 143, 212],
      stageGoldRgb: [252, 211, 77],
      greetingLines: [
        '喵呜～星语频率已对齐，异瞳极光为你亮着呢 ✦',
        '尾巴尖捕捉到一条灵感信号，要现在一起拆开看吗？',
      ],
    },
  },
  {
    schema: 'agentsoul.theme/v1',
    id: 'xuanzhi-paper',
    builtin: true,
    meta: {
      codeNum: '03',
      name: '宣纸书房',
      shortLabel: '宣纸',
      subtitle: '温润宣纸纤维与松烟墨青，日间长阅读高对比留白雅境',
      colorScheme: 'light',
      category: 'editorial',
      tags: ['浅色', '宣纸', '书房', '护眼'],
      characterId: 'default',
      aliases: ['paper', 'light', 'xuanzhi'],
    },
    palette: {
      surface: {
        void: '#F3EFE6',
        canvas: '#FAF7F0',
        surface: 'rgba(255, 253, 248, 0.90)',
        surfaceStrong: 'rgba(255, 253, 248, 0.97)',
        elevated: 'rgba(246, 241, 232, 0.96)',
        input: 'rgba(255, 255, 255, 0.96)',
        hover: 'rgba(29, 78, 216, 0.075)',
        active: 'rgba(29, 78, 216, 0.14)',
      },
      text: { primary: '#131C2E', secondary: '#3B4960', muted: '#586880' },
      accent: {
        primary: '#1D4ED8',
        secondary: '#6D28D9',
        gradient: 'linear-gradient(135deg, #2563EB 0%, #7C3AED 100%)',
      },
      border: {
        subtle: 'rgba(22, 32, 51, 0.12)',
        default: 'rgba(22, 32, 51, 0.19)',
        glow: 'rgba(37, 99, 235, 0.36)',
        violet: 'rgba(124, 58, 237, 0.34)',
      },
      semantic: { ok: '#0B876F', warn: '#B46906', bad: '#C81E1E', info: '#1D4ED8' },
      layers: {
        echo: '#1D4ED8',
        vital: '#0B876F',
        capability: '#6D28D9',
        archive: '#475569',
        ops: '#047857',
        events: '#7E22CE',
      },
      onyx: {
        background: '#F4F1EA',
        card: '#FFFDF8',
        border: '#DDD6C7',
        secondary: '#ECE6DA',
        foreground: '#131C2E',
        primary: '#1D4ED8',
        charts: ['#1D4ED8', '#0B876F', '#6D28D9', '#B46906', '#BE185D'],
      },
    },
    surface: {
      style: 'paper',
      radiusSm: 8,
      radiusMd: 12,
      radiusLg: 16,
      borderWidth: 1,
      doubleBorderInset: 4,
      glassBlurPx: 10,
      glassSaturatePct: 112,
      noiseOpacity: 0.045,
      topEdgeGradient: 'linear-gradient(90deg, transparent 0%, rgba(255, 255, 255, 0.96) 50%, transparent 100%)',
      spotlightPrimary: 'rgba(37, 99, 235, 0.075)',
      spotlightSecondary: 'rgba(124, 58, 237, 0.045)',
    },
    backdrop: {
      image: '',
      assetUrl: '',
      fallbackAsset: '',
      opacity: 0.04,
      stageOpacity: 0.16,
      ambientGradients: [
        'radial-gradient(920px 520px at 12% -6%, rgba(37, 99, 235, 0.06), transparent 60%)',
        'radial-gradient(820px 480px at 88% 4%, rgba(124, 58, 237, 0.05), transparent 60%)',
      ],
      scrim: 'linear-gradient(180deg, rgba(243, 239, 230, 0.72) 0%, rgba(250, 247, 240, 0.92) 100%)',
      starfield: false,
    },
    motion: {
      defaultMode: 'normal',
      ease: 'cubic-bezier(0.22, 1, 0.36, 1)',
      spring: 'cubic-bezier(0.34, 1.24, 0.64, 1)',
      ambientPulseSec: 12,
      iridescentSweep: false,
    },
    typography: {
      sans: "'Segoe UI Variable Display', 'PingFang SC', 'Noto Serif SC', 'Microsoft YaHei UI', system-ui, sans-serif",
      display: "'Noto Serif SC', 'Songti SC', 'STSong', Georgia, serif",
      mono: "'Cascadia Code', 'JetBrains Mono', 'Consolas', monospace",
      scale: 1,
    },
    companion: {
      avatarId: 'default',
      defaultStageMode: 'galaxy',
      badgeMotif: 'seal',
      stageAuraRgb: [37, 99, 235],
      stageSecondaryRgb: [11, 135, 111],
      stageGoldRgb: [180, 105, 6],
      greetingLines: ['茶烟轻扬，案头卷宗已理顺，请慢用。', '宣纸留白，思绪也能更清澈地落下。'],
    },
  },
  {
    schema: 'agentsoul.theme/v1',
    id: 'celadon-double-rim',
    builtin: true,
    meta: {
      codeNum: '04',
      name: '青瓷双檐',
      shortLabel: '青瓷',
      subtitle: '黛墨底色配天青翡翠与鎏金双檐细框，沉稳东方典藏器物感',
      colorScheme: 'dark',
      category: 'craft',
      tags: ['双檐镶边', '东方器物', '天青', '深色'],
      characterId: 'default',
      aliases: ['celadon', 'jade', 'double-rim'],
    },
    palette: {
      surface: {
        void: '#071110',
        canvas: '#0C1917',
        surface: 'rgba(14, 29, 27, 0.78)',
        surfaceStrong: 'rgba(16, 34, 31, 0.92)',
        elevated: 'rgba(22, 44, 40, 0.86)',
        input: 'rgba(9, 20, 18, 0.82)',
        hover: 'rgba(79, 209, 197, 0.10)',
        active: 'rgba(79, 209, 197, 0.18)',
      },
      text: { primary: '#ECF7F4', secondary: '#A2C2BA', muted: '#698A82' },
      accent: {
        primary: '#4FD1C5',
        secondary: '#D6B26E',
        gradient: 'linear-gradient(135deg, #4FD1C5 0%, #D6B26E 100%)',
      },
      border: {
        subtle: 'rgba(129, 230, 217, 0.14)',
        default: 'rgba(129, 230, 217, 0.24)',
        glow: 'rgba(214, 178, 110, 0.42)',
        violet: 'rgba(79, 209, 197, 0.38)',
      },
      semantic: { ok: '#4FD1C5', warn: '#E4B865', bad: '#F07178', info: '#7AC7E8' },
      layers: {
        echo: '#4FD1C5',
        vital: '#68D391',
        capability: '#D6B26E',
        archive: '#C6E6DF',
        ops: '#38B2AC',
        events: '#ECC97B',
      },
      onyx: {
        background: '#050C0B',
        card: '#11211F',
        border: '#24413C',
        secondary: '#1B3430',
        foreground: '#ECF7F4',
        primary: '#4FD1C5',
        charts: ['#4FD1C5', '#D6B26E', '#68D391', '#7AC7E8', '#E9A87C'],
      },
    },
    surface: {
      style: 'double-rim',
      radiusSm: 6,
      radiusMd: 10,
      radiusLg: 14,
      borderWidth: 1,
      doubleBorderInset: 5,
      glassBlurPx: 14,
      glassSaturatePct: 132,
      noiseOpacity: 0.035,
      topEdgeGradient: 'linear-gradient(90deg, transparent 0%, rgba(214, 178, 110, 0.46) 35%, rgba(79, 209, 197, 0.42) 65%, transparent 100%)',
      spotlightPrimary: 'rgba(79, 209, 197, 0.14)',
      spotlightSecondary: 'rgba(214, 178, 110, 0.09)',
    },
    backdrop: {
      image: '',
      assetUrl: '/assets/bg-whale-abyss.jpg',
      fallbackAsset: '/assets/bg-nebula-ink.jpg',
      opacity: 0.68,
      stageOpacity: 0.28,
      ambientGradients: [
        'radial-gradient(900px 520px at 16% -6%, rgba(79, 209, 197, 0.13), transparent 62%)',
        'radial-gradient(840px 480px at 86% 10%, rgba(214, 178, 110, 0.10), transparent 60%)',
      ],
      scrim: 'radial-gradient(88% 72% at 50% 38%, rgba(7, 17, 16, 0.46) 0%, rgba(7, 17, 16, 0.80) 68%, rgba(7, 17, 16, 0.95) 100%)',
      starfield: true,
    },
    motion: {
      defaultMode: 'normal',
      ease: 'cubic-bezier(0.22, 1, 0.36, 1)',
      spring: 'cubic-bezier(0.34, 1.28, 0.64, 1)',
      ambientPulseSec: 10,
      iridescentSweep: false,
    },
    typography: {
      sans: "'Segoe UI Variable Display', 'PingFang SC', 'Microsoft YaHei UI', system-ui, sans-serif",
      display: "'Noto Serif SC', 'Songti SC', serif",
      mono: "'Cascadia Code', 'JetBrains Mono', 'Consolas', monospace",
      scale: 1,
    },
    companion: {
      avatarId: 'deepseek-whale',
      defaultStageMode: 'galaxy',
      badgeMotif: 'jade',
      stageAuraRgb: [79, 209, 197],
      stageSecondaryRgb: [214, 178, 110],
      stageGoldRgb: [236, 201, 123],
      greetingLines: ['天青釉色静定，所有脉络都在掌握之中。'],
    },
  },
  {
    schema: 'agentsoul.theme/v1',
    id: 'cyber-chamfer',
    builtin: true,
    meta: {
      codeNum: '05',
      name: '棱镜工坊',
      shortLabel: '棱镜',
      subtitle: '45° 精密斜切装甲角与琥珀青冷光，为硬核工程与双核监控而生',
      colorScheme: 'dark',
      category: 'industrial',
      tags: ['切角工业', '硬核', '工程终端', '深色'],
      characterId: 'default',
      aliases: ['chamfer', 'industrial', 'workshop'],
    },
    palette: {
      surface: {
        void: '#080B10',
        canvas: '#0E131B',
        surface: 'rgba(17, 23, 33, 0.82)',
        surfaceStrong: 'rgba(20, 27, 39, 0.94)',
        elevated: 'rgba(27, 36, 51, 0.88)',
        input: 'rgba(10, 14, 21, 0.86)',
        hover: 'rgba(56, 189, 248, 0.10)',
        active: 'rgba(245, 158, 11, 0.16)',
      },
      text: { primary: '#EAF0F7', secondary: '#9AA9BE', muted: '#64748B' },
      accent: {
        primary: '#38BDF8',
        secondary: '#F59E0B',
        gradient: 'linear-gradient(135deg, #38BDF8 0%, #F59E0B 100%)',
      },
      border: {
        subtle: 'rgba(148, 163, 184, 0.16)',
        default: 'rgba(148, 163, 184, 0.25)',
        glow: 'rgba(56, 189, 248, 0.44)',
        violet: 'rgba(245, 158, 11, 0.40)',
      },
      semantic: { ok: '#22C55E', warn: '#F59E0B', bad: '#EF4444', info: '#38BDF8' },
      layers: {
        echo: '#38BDF8',
        vital: '#22C55E',
        capability: '#F59E0B',
        archive: '#CBD5E1',
        ops: '#10B981',
        events: '#FB923C',
      },
      onyx: {
        background: '#06080C',
        card: '#131924',
        border: '#293548',
        secondary: '#1E293B',
        foreground: '#EAF0F7',
        primary: '#38BDF8',
        charts: ['#38BDF8', '#22C55E', '#F59E0B', '#FB923C', '#94A3B8'],
      },
    },
    surface: {
      style: 'chamfer',
      radiusSm: 2,
      radiusMd: 4,
      radiusLg: 6,
      borderWidth: 1,
      doubleBorderInset: 4,
      glassBlurPx: 12,
      glassSaturatePct: 128,
      noiseOpacity: 0.04,
      topEdgeGradient: 'linear-gradient(90deg, rgba(56, 189, 248, 0.55) 0%, rgba(245, 158, 11, 0.45) 40%, transparent 100%)',
      spotlightPrimary: 'rgba(56, 189, 248, 0.14)',
      spotlightSecondary: 'rgba(245, 158, 11, 0.08)',
    },
    backdrop: {
      image: '',
      assetUrl: '/assets/bg-workshop-sanctum.jpg',
      fallbackAsset: '/assets/bg-workshop-sanctum.jpg',
      opacity: 0.72,
      stageOpacity: 0.30,
      ambientGradients: [
        'radial-gradient(900px 460px at 14% -8%, rgba(56, 189, 248, 0.12), transparent 60%)',
        'radial-gradient(760px 440px at 88% 12%, rgba(245, 158, 11, 0.09), transparent 60%)',
      ],
      scrim: 'radial-gradient(88% 72% at 50% 38%, rgba(8, 11, 16, 0.48) 0%, rgba(8, 11, 16, 0.82) 68%, rgba(8, 11, 16, 0.96) 100%)',
      starfield: true,
    },
    motion: {
      defaultMode: 'normal',
      ease: 'cubic-bezier(0.2, 0.9, 0.25, 1)',
      spring: 'cubic-bezier(0.25, 1.15, 0.5, 1)',
      ambientPulseSec: 7,
      iridescentSweep: false,
    },
    typography: {
      sans: "'Segoe UI Variable Display', 'Segoe UI', 'PingFang SC', system-ui, sans-serif",
      display: "'Cascadia Code', 'JetBrains Mono', 'Segoe UI', sans-serif",
      mono: "'Cascadia Code', 'JetBrains Mono', 'Consolas', monospace",
      scale: 1,
    },
    companion: {
      avatarId: 'default',
      defaultStageMode: 'galaxy',
      badgeMotif: 'prism',
      stageAuraRgb: [56, 189, 248],
      stageSecondaryRgb: [245, 158, 11],
      stageGoldRgb: [251, 191, 36],
      greetingLines: ['棱镜工坊遥测锁相完成，双核链路全速待命。'],
    },
  },
  {
    schema: 'agentsoul.theme/v1',
    id: 'atelier-bookmark',
    builtin: true,
    meta: {
      codeNum: '06',
      name: '藏书票签',
      shortLabel: '藏书',
      subtitle: '朱砂书脊丝带与象牙铜版纸装帧，典雅实验室笔记浅色系',
      colorScheme: 'light',
      category: 'editorial',
      tags: ['浅色', '藏书票签', '书脊', '复古'],
      characterId: 'default',
      aliases: ['bookmark', 'atelier', 'ivory'],
    },
    palette: {
      surface: {
        void: '#EFE9DE',
        canvas: '#F8F4EC',
        surface: 'rgba(255, 252, 246, 0.92)',
        surfaceStrong: 'rgba(255, 252, 246, 0.98)',
        elevated: 'rgba(244, 237, 226, 0.96)',
        input: 'rgba(255, 255, 255, 0.96)',
        hover: 'rgba(180, 68, 52, 0.075)',
        active: 'rgba(180, 68, 52, 0.14)',
      },
      text: { primary: '#1F1B18', secondary: '#52473E', muted: '#7A6C60' },
      accent: {
        primary: '#B44434',
        secondary: '#2B5B6C',
        gradient: 'linear-gradient(135deg, #B44434 0%, #2B5B6C 100%)',
      },
      border: {
        subtle: 'rgba(48, 36, 26, 0.12)',
        default: 'rgba(48, 36, 26, 0.20)',
        glow: 'rgba(180, 68, 52, 0.38)',
        violet: 'rgba(43, 91, 108, 0.36)',
      },
      semantic: { ok: '#1F7A61', warn: '#B86A14', bad: '#BE2E2E', info: '#2B5B6C' },
      layers: {
        echo: '#2B5B6C',
        vital: '#1F7A61',
        capability: '#B44434',
        archive: '#6B5A4E',
        ops: '#3D6B59',
        events: '#8C4A5E',
      },
      onyx: {
        background: '#EFE9DE',
        card: '#FFFCF6',
        border: '#DDD2C1',
        secondary: '#EAE1D2',
        foreground: '#1F1B18',
        primary: '#B44434',
        charts: ['#B44434', '#2B5B6C', '#1F7A61', '#B86A14', '#8C4A5E'],
      },
    },
    surface: {
      style: 'bookmark',
      radiusSm: 6,
      radiusMd: 10,
      radiusLg: 14,
      borderWidth: 1,
      doubleBorderInset: 4,
      glassBlurPx: 8,
      glassSaturatePct: 110,
      noiseOpacity: 0.04,
      topEdgeGradient: 'linear-gradient(90deg, rgba(180, 68, 52, 0.65) 0%, rgba(43, 91, 108, 0.35) 55%, transparent 100%)',
      spotlightPrimary: 'rgba(180, 68, 52, 0.08)',
      spotlightSecondary: 'rgba(43, 91, 108, 0.05)',
    },
    backdrop: {
      image: '',
      assetUrl: '',
      fallbackAsset: '',
      opacity: 0.03,
      stageOpacity: 0.14,
      ambientGradients: [
        'radial-gradient(900px 480px at 10% 0%, rgba(180, 68, 52, 0.06), transparent 62%)',
        'radial-gradient(840px 460px at 90% 8%, rgba(43, 91, 108, 0.06), transparent 62%)',
      ],
      scrim: 'linear-gradient(180deg, rgba(239, 233, 222, 0.72) 0%, rgba(248, 244, 236, 0.94) 100%)',
      starfield: false,
    },
    motion: {
      defaultMode: 'normal',
      ease: 'cubic-bezier(0.22, 1, 0.36, 1)',
      spring: 'cubic-bezier(0.34, 1.24, 0.64, 1)',
      ambientPulseSec: 12,
      iridescentSweep: false,
    },
    typography: {
      sans: "'Segoe UI Variable Display', 'PingFang SC', 'Microsoft YaHei UI', system-ui, sans-serif",
      display: "'Noto Serif SC', Georgia, serif",
      mono: "'Cascadia Code', 'JetBrains Mono', 'Consolas', monospace",
      scale: 1,
    },
    companion: {
      avatarId: 'default',
      defaultStageMode: 'galaxy',
      badgeMotif: 'bookmark',
      stageAuraRgb: [180, 68, 52],
      stageSecondaryRgb: [43, 91, 108],
      stageGoldRgb: [184, 106, 20],
      greetingLines: ['今日书签已夹好，从上一页的脉络接着写吧。'],
    },
  },
]);

// ── Manifest Normalization & CSS Variable Compiler ──────────────────────────

function appendAssetCacheBust(url, versionTag) {
  const cleanUrl = typeof url === 'string' ? url.trim() : '';
  if (!cleanUrl) return '';
  if (!cleanUrl.startsWith('/api/themes/asset/')) return cleanUrl;
  const tag = typeof versionTag === 'string' ? versionTag.trim() : '';
  if (!tag || /[?&]v=/.test(cleanUrl)) return cleanUrl;
  const sep = cleanUrl.includes('?') ? '&' : '?';
  return `${cleanUrl}${sep}v=${encodeURIComponent(tag)}`;
}

export function resolveThemeAssetUrl(theme, cacheBustTag = '') {
  if (!theme || typeof theme !== 'object') return '';
  const bd = theme.backdrop || {};
  const mode = typeof bd.mode === 'string' ? bd.mode.trim().toLowerCase() : '';
  const hasExplicitImg = typeof bd.image === 'string' && bd.image.trim().length > 0;
  // 纯渐变 / 无图模式（如 horizon-void / horizon-porcelain）：显式不渲染古风或星云位图底图
  if ((mode === 'ambient' || mode === 'none' || mode === 'minimal') && !hasExplicitImg) {
    return '';
  }
  const as = theme.assets || {};
  const versionTag = String(
    cacheBustTag ||
    theme.assetDigest ||
    as.assetDigest ||
    as.digest ||
    theme.digest ||
    ''
  ).trim();
  if (typeof as.resolvedBackdropUrl === 'string' && as.resolvedBackdropUrl.trim()) {
    return appendAssetCacheBust(as.resolvedBackdropUrl.trim(), versionTag);
  }
  if (typeof as.backdropUrl === 'string' && as.backdropUrl.trim()) {
    return appendAssetCacheBust(as.backdropUrl.trim(), versionTag);
  }
  if (typeof bd.assetUrl === 'string' && bd.assetUrl.trim()) {
    return appendAssetCacheBust(bd.assetUrl.trim(), versionTag);
  }
  if (hasExplicitImg) {
    const img = bd.image.trim();
    if (/^(https?:|data:|\/)/i.test(img)) return appendAssetCacheBust(img, versionTag);
    if (theme.id) {
      return appendAssetCacheBust(
        `/api/themes/asset/${encodeURIComponent(theme.id)}/${encodeURIComponent(img)}`,
        versionTag
      );
    }
  }
  if (typeof bd.fallbackAsset === 'string' && bd.fallbackAsset.trim()) {
    return appendAssetCacheBust(bd.fallbackAsset.trim(), versionTag);
  }
  return '';
}

function cssUrlValue(url) {
  if (!url) return 'none';
  const safe = String(url).replace(/["'()\\]/g, (m) => '\\' + m);
  return `url("${safe}")`;
}

function sanitizeOverrides(raw) {
  if (!raw || typeof raw !== 'object') return {};
  const out = {};
  if (typeof raw.accentColor === 'string' && parseColorToRgb(raw.accentColor)) {
    out.accentColor = rgbToHex(parseColorToRgb(raw.accentColor));
  }
  const rawStyle = raw.surfaceStyle;
  if (typeof rawStyle === 'string' && SURFACE_STYLES.has(rawStyle)) {
    out.surfaceStyle = rawStyle;
  }
  const rawWpOp = raw.wallpaperOpacity !== undefined && raw.wallpaperOpacity !== null && raw.wallpaperOpacity !== ''
    ? raw.wallpaperOpacity
    : raw.backdropOpacity;
  if (rawWpOp !== undefined && rawWpOp !== null && rawWpOp !== '') {
    const num = Number(rawWpOp);
    if (Number.isFinite(num)) {
      const clamped = Math.round(clamp(num, 0, 1) * 100) / 100;
      out.wallpaperOpacity = clamped;
      out.backdropOpacity = clamped;
    }
  }
  if (typeof raw.syncAvatarOnThemeChange === 'boolean') {
    out.syncAvatarOnThemeChange = raw.syncAvatarOnThemeChange;
  }
  if (raw.glassBlurPx !== undefined && raw.glassBlurPx !== null && raw.glassBlurPx !== '') {
    const num = Number(raw.glassBlurPx);
    if (Number.isFinite(num)) out.glassBlurPx = Math.round(clamp(num, 0, 48));
  }
  if (typeof raw.motionMode === 'string' && MOTION_MODES.has(raw.motionMode)) {
    out.motionMode = raw.motionMode === 'full' ? 'normal' : raw.motionMode;
  }
  if (raw.fontScale !== undefined && raw.fontScale !== null && raw.fontScale !== '') {
    const num = Number(raw.fontScale);
    if (Number.isFinite(num)) out.fontScale = Math.round(clamp(num, 0.85, 1.35) * 100) / 100;
  }
  if (typeof raw.p3rWallpaperSlug === 'string' && raw.p3rWallpaperSlug.trim()) {
    out.p3rWallpaperSlug = raw.p3rWallpaperSlug.trim().slice(0, 64);
  }
  if (typeof raw.p3rCastId === 'string' && raw.p3rCastId.trim()) {
    out.p3rCastId = raw.p3rCastId.trim().slice(0, 32);
  }
  return out;
}

export function normalizeTheme(raw) {
  if (!raw || typeof raw !== 'object') return FALLBACK_THEMES[0];
  const rawMeta = (raw.meta && typeof raw.meta === 'object') ? raw.meta : {};
  const schemeRaw = rawMeta.colorScheme || raw.colorScheme || 'dark';
  const colorScheme = schemeRaw === 'light' ? 'light' : 'dark';
  const base = colorScheme === 'light' ? FALLBACK_THEMES[2] : FALLBACK_THEMES[0];

  const meta = {
    ...base.meta,
    ...rawMeta,
    ...(raw.codeNum != null ? { codeNum: String(raw.codeNum) } : {}),
    ...(raw.name != null ? { name: String(raw.name) } : {}),
    ...(raw.shortLabel != null ? { shortLabel: String(raw.shortLabel) } : {}),
    ...(raw.subtitle != null ? { subtitle: String(raw.subtitle) } : {}),
    ...(raw.description != null && !rawMeta.subtitle && !raw.subtitle ? { subtitle: String(raw.description) } : {}),
    ...(raw.author != null ? { author: String(raw.author) } : {}),
    ...(Array.isArray(raw.tags) ? { tags: raw.tags.slice() } : {}),
    ...(Array.isArray(raw.aliases) ? { aliases: raw.aliases.slice() } : {}),
    colorScheme,
  };
  if (!meta.category) {
    meta.category = (raw.companion && raw.companion.avatarId)
      ? 'character'
      : (colorScheme === 'light' ? 'editorial' : 'spatial');
  }

  const srcPal = (raw.palette && typeof raw.palette === 'object')
    ? raw.palette
    : ((raw.tokens && typeof raw.tokens === 'object') ? raw.tokens : {});
  const srcSurf = (srcPal.surface && typeof srcPal.surface === 'object') ? srcPal.surface : {};
  const srcText = (srcPal.text && typeof srcPal.text === 'object') ? srcPal.text : {};
  const srcAcc = (srcPal.accent && typeof srcPal.accent === 'object') ? srcPal.accent : {};
  const srcBdr = (srcPal.border && typeof srcPal.border === 'object') ? srcPal.border : {};
  const srcSem = (srcPal.semantic && typeof srcPal.semantic === 'object') ? srcPal.semantic : {};
  const srcDecor = (srcPal.decor && typeof srcPal.decor === 'object') ? srcPal.decor : {};

  const palette = {
    surface: {
      ...base.palette.surface,
      ...srcSurf,
      ...(srcSurf.glass ? { surface: srcSurf.glass } : {}),
      ...(srcSurf.glassStrong ? { surfaceStrong: srcSurf.glassStrong } : {}),
      ...(srcSurf.card && !srcSurf.glass ? { surface: srcSurf.card } : {}),
      ...(srcSurf.code ? { codeBg: srcSurf.code } : {}),
    },
    text: { ...base.palette.text, ...srcText },
    accent: {
      ...base.palette.accent,
      ...srcAcc,
      ...(srcDecor.auroraSweep ? { iridescentSheen: srcDecor.auroraSweep } : {}),
    },
    border: {
      ...base.palette.border,
      ...srcBdr,
      ...(srcDecor.doubleRim ? { doubleRim: srcDecor.doubleRim } : {}),
    },
    semantic: {
      ...base.palette.semantic,
      ...srcSem,
      ...(srcSem.err && !srcSem.bad ? { bad: srcSem.err } : {}),
    },
    layers: { ...base.palette.layers, ...((srcPal.layers && typeof srcPal.layers === 'object') ? srcPal.layers : {}) },
    onyx: { ...base.palette.onyx, ...((srcPal.onyx && typeof srcPal.onyx === 'object') ? srcPal.onyx : {}) },
  };

  const rawSf = (raw.surface && typeof raw.surface === 'object') ? raw.surface : {};
  const surface = {
    ...base.surface,
    ...rawSf,
    ...(rawSf.radiusPx != null ? { radiusMd: Number(rawSf.radiusPx), radiusSm: Math.max(4, Number(rawSf.radiusPx) - 4), radiusLg: Number(rawSf.radiusPx) + 6 } : {}),
    ...(rawSf.borderWidthPx != null ? { borderWidth: Number(rawSf.borderWidthPx) } : {}),
    ...(rawSf.doubleRimInsetPx != null ? { doubleBorderInset: Number(rawSf.doubleRimInsetPx) } : {}),
    ...(rawSf.noiseAmount != null ? { noiseOpacity: Number(rawSf.noiseAmount) } : {}),
  };
  if (!SURFACE_STYLES.has(surface.style)) surface.style = colorScheme === 'light' ? 'paper' : 'glass';

  const rawBd = (raw.backdrop && typeof raw.backdrop === 'object') ? raw.backdrop : null;
  const rawBdMode = rawBd && typeof rawBd.mode === 'string' ? rawBd.mode.trim().toLowerCase() : '';
  const isArtlessRaw = Boolean(
    rawBd && (
      ((rawBdMode === 'ambient' || rawBdMode === 'none' || rawBdMode === 'minimal') && !rawBd.image) ||
      (rawBd.image === null && rawBd.fallbackAsset === null)
    )
  );
  const hasCustomAmbientStr = Boolean(rawBd && typeof rawBd.ambient === 'string' && rawBd.ambient.trim());
  const hasExplicitRawImage = Boolean(rawBd && typeof rawBd.image === 'string' && rawBd.image.trim());
  const hasExplicitRawAssetUrl = Boolean(rawBd && typeof rawBd.assetUrl === 'string' && rawBd.assetUrl.trim());
  const backdrop = {
    ...base.backdrop,
    ...(rawBd || {}),
    ...(hasExplicitRawImage && !hasExplicitRawAssetUrl ? { assetUrl: '' } : {}),
    ...(isArtlessRaw ? { assetUrl: '', fallbackAsset: '' } : {}),
    ...(hasCustomAmbientStr && !Array.isArray(rawBd.ambientGradients) ? { ambientGradients: [] } : {}),
  };
  const rawMo = (raw.motion && typeof raw.motion === 'object') ? raw.motion : {};
  const mappedMode = rawMo.defaultMode === 'full' ? 'normal' : rawMo.defaultMode;
  const motion = {
    ...base.motion,
    ...rawMo,
    defaultMode: MOTION_MODES.has(mappedMode) ? mappedMode : 'normal',
    ...(rawMo.sheen === true || rawMo.aurora === true ? { iridescentSweep: true } : {}),
  };
  const rawTy = (raw.typography && typeof raw.typography === 'object') ? raw.typography : {};
  const typography = {
    ...base.typography,
    ...rawTy,
    ...(typeof rawTy.bodyFont === 'string' && rawTy.bodyFont.trim() ? { sans: rawTy.bodyFont.trim() } : {}),
    ...(typeof rawTy.displayFont === 'string' && rawTy.displayFont.trim() ? { display: rawTy.displayFont.trim() } : {}),
    ...(typeof rawTy.monoFont === 'string' && rawTy.monoFont.trim() ? { mono: rawTy.monoFont.trim() } : {}),
  };
  const rawCp = (raw.companion && typeof raw.companion === 'object') ? raw.companion : {};
  const companion = {
    ...base.companion,
    ...rawCp,
    ...(rawCp.stageMode && !rawCp.defaultStageMode ? { defaultStageMode: rawCp.stageMode } : {}),
  };
  const auditOk = raw.auditOk === false || (raw.audit && (raw.audit.ok === false || raw.audit.status === 'fail'))
    ? false
    : true;

  return {
    ...raw,
    schema: raw.schema || 'agentsoul.theme/v1',
    id: String(raw.id || base.id),
    builtin: Boolean(raw.builtin),
    auditOk,
    meta,
    palette,
    surface,
    backdrop,
    motion,
    typography,
    companion,
  };
}

export function compileThemeCss(rawTheme, rawOverrides = {}, runtimeMeta = {}) {
  const theme = normalizeTheme(rawTheme);
  const ov = sanitizeOverrides(rawOverrides);
  const isLight = theme.meta.colorScheme === 'light';

  const ps = theme.palette.surface;
  const pt = theme.palette.text;
  const pa = theme.palette.accent;
  const pb = theme.palette.border;
  const psem = theme.palette.semantic;
  const pl = theme.palette.layers;
  const po = theme.palette.onyx;
  const sf = theme.surface;
  const bd = theme.backdrop;
  const mo = theme.motion;
  const ty = theme.typography;
  const cp = theme.companion;

  const accentPrimary = ov.accentColor || pa.primary || pa.ice || (isLight ? '#1D4ED8' : '#76A9FA');
  const accentSecondary = pa.secondary || pa.violet || (isLight ? '#6D28D9' : '#A78BFA');
  const accentPrimaryRgb = parseColorToRgb(accentPrimary) || (isLight ? [29, 78, 216] : [118, 169, 250]);
  const accentSecondaryRgb = parseColorToRgb(accentSecondary) || (isLight ? [109, 40, 217] : [167, 139, 250]);

  const accentGradient = ov.accentColor
    ? `linear-gradient(135deg, ${accentPrimary} 0%, ${accentSecondary} 100%)`
    : (pa.gradient || `linear-gradient(135deg, ${accentPrimary} 0%, ${accentSecondary} 100%)`);

  const voidColor = ps.void || ps.bgVoid || (isLight ? '#F3EFE6' : '#070A12');
  const canvasColor = ps.canvas || ps.bgCanvas || (isLight ? '#FAF7F0' : '#0B101D');
  const rawSurfaceColor = ps.card || ps.surface || ps.bgSurface || (isLight ? 'rgba(255,253,248,0.93)' : 'rgba(15,22,38,0.84)');
  const rawSurfaceStrong = ps.cardStrong || ps.surfaceStrong || ps.bgSurfaceStrong || (isLight ? 'rgba(255,253,248,0.97)' : 'rgba(18,26,46,0.92)');
  const rawElevatedColor = ps.elevated || ps.bgElevated || (isLight ? 'rgba(246,241,232,0.96)' : 'rgba(24,34,58,0.88)');
  const rawInputColor = ps.input || ps.bgInput || (isLight ? 'rgba(255,255,255,0.96)' : 'rgba(10,15,28,0.84)');
  const fallbackSurfRgb = isLight ? [255, 253, 248] : [15, 22, 38];
  const surfaceColor = ensureMinSurfaceAlpha(rawSurfaceColor, isLight ? 0.92 : 0.82, fallbackSurfRgb);
  const surfaceStrong = ensureMinSurfaceAlpha(rawSurfaceStrong, isLight ? 0.95 : 0.90, fallbackSurfRgb);
  const surfaceInner = ensureMinSurfaceAlpha(rawSurfaceColor, isLight ? 0.94 : 0.86, fallbackSurfRgb);
  const elevatedColor = ensureMinSurfaceAlpha(rawElevatedColor, isLight ? 0.94 : 0.86, fallbackSurfRgb);
  const inputColor = ensureMinSurfaceAlpha(rawInputColor, isLight ? 0.94 : 0.82, fallbackSurfRgb);
  const hoverColor = ov.accentColor ? rgbaStr(accentPrimaryRgb, isLight ? 0.08 : 0.11) : (ps.hover || rgbaStr(accentPrimaryRgb, isLight ? 0.08 : 0.10));
  const activeColor = ov.accentColor ? rgbaStr(accentPrimaryRgb, isLight ? 0.15 : 0.18) : (ps.active || rgbaStr(accentPrimaryRgb, isLight ? 0.14 : 0.17));

  const textPrimary = pt.primary || (isLight ? '#131C2E' : '#EEF3FF');
  const textSecondary = pt.secondary || (isLight ? '#3B4960' : '#A6B4D0');
  const textMuted = pt.muted || (isLight ? '#586880' : '#6C7C9D');

  const borderSubtle = pb.subtle || (isLight ? 'rgba(22,32,51,0.12)' : 'rgba(148,179,255,0.12)');
  const borderDefault = pb.default || (isLight ? 'rgba(22,32,51,0.18)' : 'rgba(148,179,255,0.18)');
  const borderGlow = ov.accentColor ? rgbaStr(accentPrimaryRgb, isLight ? 0.40 : 0.38) : (pb.glow || rgbaStr(accentPrimaryRgb, 0.34));
  const borderViolet = pb.violet || rgbaStr(accentSecondaryRgb, 0.34);

  const innerHairline = isLight
    ? rgbaStr(parseColorToRgb(borderDefault) || [22, 32, 51], 0.14)
    : rgbaStr(mixRgb(accentPrimaryRgb, [255, 255, 255], 0.55), 0.16);
  const innerSpecularTop = isLight
    ? 'inset 0 1px 0 rgba(255, 255, 255, 0.96)'
    : `inset 0 1px 0 ${rgbaStr(mixRgb(accentPrimaryRgb, [255, 255, 255], 0.72), 0.22)}`;
  const navMistBg = rgbaStr(accentPrimaryRgb, isLight ? 0.095 : 0.145);
  const navBladeGlow = `0 0 12px ${rgbaStr(accentPrimaryRgb, isLight ? 0.36 : 0.58)}`;

  const okCol = psem.ok || (isLight ? '#0B876F' : '#3DD9B3');
  const warnCol = psem.warn || (isLight ? '#B46906' : '#F5B841');
  const badCol = psem.bad || psem.err || (isLight ? '#C81E1E' : '#F87171');
  const infoCol = ov.accentColor || psem.info || accentPrimary;

  const layerEcho = pl.echo || accentPrimary;
  const layerVital = pl.vital || okCol;
  const layerCap = pl.capability || accentSecondary;
  const layerArch = pl.archive || (isLight ? '#475569' : '#C4D4FF');
  const layerOps = pl.ops || okCol;
  const layerEv = pl.events || accentSecondary;

  const surfaceStyle = ov.surfaceStyle || sf.style || (isLight ? 'paper' : 'glass');
  const motionMode = ov.motionMode || mo.defaultMode || 'normal';
  const glassBlurPx = surfaceStyle === 'solid'
    ? 0
    : (ov.glassBlurPx !== undefined ? ov.glassBlurPx : clamp(sf.glassBlurPx ?? 16, 0, 48));
  const glassSaturatePct = clamp(sf.glassSaturatePct ?? 148, 80, 220);
  const radiusSm = clamp(sf.radiusSm ?? 10, 0, 24);
  const radiusMd = clamp(sf.radiusMd ?? 14, 0, 36);
  const radiusLg = clamp(sf.radiusLg ?? 20, 0, 36);
  const borderWidth = clamp(sf.borderWidth ?? 1, 0.5, 4);
  const doubleBorderInset = clamp(sf.doubleBorderInset ?? 5, 0, 12);
  const noiseOpacity = clamp(sf.noiseOpacity ?? 0.03, 0, 0.2);
  const fontScale = ov.fontScale !== undefined ? ov.fontScale : clamp(ty.scale ?? 1, 0.85, 1.35);

  const cacheBustTag = runtimeMeta && typeof runtimeMeta === 'object'
    ? String(runtimeMeta.assetDigest || runtimeMeta.digest || '').trim()
    : '';
  const assetUrl = resolveThemeAssetUrl(theme, cacheBustTag);
  const stageFile = rawTheme?.sceneSlots?.avatarBackdrop?.asset;
  const stageAsset = theme.id && typeof stageFile==='string' && /^[a-zA-Z0-9_-]+\.(?:webp|png|jpg|jpeg)$/i.test(stageFile)
    ? resolveThemeAssetUrl({id:theme.id,backdrop:{image:stageFile,mode:'image'}},cacheBustTag)
    : '';
  const isNegativeSpacePortrait = isNegativeSpacePortraitBackdrop(theme, assetUrl, ov);
  const negativeSpaceFill = isNegativeSpacePortrait
    ? (resolveP3rNegativeSpaceColor(theme, assetUrl, ov) || voidColor)
    : 'transparent';
  const bgArtSize = (typeof bd.size === 'string' && bd.size.trim())
    ? bd.size.trim()
    : (isNegativeSpacePortrait ? 'auto 97vh' : 'cover');
  const bgArtPos = (typeof bd.position === 'string' && bd.position.trim())
    ? bd.position.trim()
    : (isNegativeSpacePortrait ? '52% bottom' : 'center center');
  const backdropFit = isNegativeSpacePortrait ? 'negative-space' : 'cover';
  const isArtlessBackdrop = !assetUrl && (
    bd.mode === 'ambient' || bd.mode === 'none' || bd.mode === 'minimal' ||
    (bd.image === null && !bd.fallbackAsset)
  );
  const wpOpacity = ov.wallpaperOpacity !== undefined
    ? ov.wallpaperOpacity
    : (isArtlessBackdrop ? clamp(bd.opacity ?? (isLight ? 0.24 : 0.42), 0, 1) : clamp(bd.opacity ?? (isLight ? 0.045 : 0.76), 0, 1));
  const stageOpacity = ov.wallpaperOpacity !== undefined
    ? Math.round(clamp(ov.wallpaperOpacity * 0.56, 0, 0.85) * 100) / 100
    : clamp(bd.stageOpacity ?? (isLight ? 0.16 : 0.28), 0, 1);

  const ambientList = Array.isArray(bd.ambientGradients) && bd.ambientGradients.length
    ? bd.ambientGradients
    : (typeof bd.ambient === 'string' && bd.ambient.trim()
      ? [bd.ambient.trim()]
      : [
          `radial-gradient(960px 520px at 14% -8%, ${rgbaStr(accentPrimaryRgb, isLight ? 0.07 : 0.13)}, transparent 62%)`,
          `radial-gradient(840px 480px at 86% 6%, ${rgbaStr(accentSecondaryRgb, isLight ? 0.055 : 0.11)}, transparent 60%)`,
        ]);
  const bgAmbient = `${ambientList.join(', ')}, linear-gradient(180deg, ${voidColor} 0%, ${canvasColor} 100%)`;

  const voidRgb = parseColorToRgb(voidColor) || (isLight ? [243, 239, 230] : [7, 10, 18]);
  const canvasRgb = parseColorToRgb(canvasColor) || (isLight ? [250, 247, 240] : [11, 16, 29]);
  const surfaceRgb = parseColorToRgb(surfaceColor) || (isLight ? [255, 253, 248] : [15, 22, 38]);
  const scrimCss = bd.scrim || (
    isLight
      ? `linear-gradient(180deg, ${rgbaStr(voidRgb, 0.72)} 0%, ${rgbaStr(canvasRgb, 0.92)} 100%)`
      : `radial-gradient(88% 72% at 50% 38%, ${rgbaStr(voidRgb, 0.44)} 0%, ${rgbaStr(voidRgb, 0.78)} 68%, ${rgbaStr(voidRgb, 0.94)} 100%)`
  );

  const spotlightPrimary = ov.accentColor
    ? rgbaStr(accentPrimaryRgb, isLight ? 0.09 : 0.16)
    : (sf.spotlightPrimary || rgbaStr(accentPrimaryRgb, isLight ? 0.085 : 0.15));
  const spotlightSecondary = sf.spotlightSecondary || rgbaStr(accentSecondaryRgb, isLight ? 0.05 : 0.09);
  const topEdgeGradient = sf.topEdgeGradient || (
    isLight
      ? 'linear-gradient(90deg, transparent 0%, rgba(255, 255, 255, 0.96) 50%, transparent 100%)'
      : `linear-gradient(90deg, transparent 0%, ${rgbaStr(accentPrimaryRgb, 0.42)} 28%, ${rgbaStr(accentSecondaryRgb, 0.34)} 72%, transparent 100%)`
  );

  const shadowGlass = isLight
    ? '0 10px 28px rgba(22, 32, 51, 0.085), inset 0 1px 0 rgba(255, 255, 255, 0.92)'
    : `0 14px 44px rgba(3, 6, 16, 0.56), inset 0 1px 0 rgba(232, 242, 255, 0.14), inset 0 0 0 0.5px ${rgbaStr(accentPrimaryRgb, 0.10)}`;
  const shadowElevated = isLight
    ? '0 18px 44px rgba(22, 32, 51, 0.14), inset 0 1px 0 rgba(255, 255, 255, 0.96)'
    : `0 24px 66px rgba(2, 5, 14, 0.74), inset 0 1px 0 rgba(232, 242, 255, 0.18), inset 0 0 0 0.5px ${rgbaStr(accentPrimaryRgb, 0.16)}`;

  const shadowGlowIce = isLight
    ? `0 4px 18px ${rgbaStr(accentPrimaryRgb, 0.20)}`
    : `0 0 26px ${rgbaStr(accentPrimaryRgb, 0.30)}`;
  const shadowGlowViolet = isLight
    ? `0 4px 18px ${rgbaStr(accentSecondaryRgb, 0.20)}`
    : `0 0 26px ${rgbaStr(accentSecondaryRgb, 0.28)}`;

  // Onyx variables
  const onyxBg = po.background || voidColor;
  const onyxCard = po.card || (isLight ? '#FFFFFF' : rgbToHex(mixRgb(canvasRgb, surfaceRgb, 0.7)));
  const onyxBorder = po.border || (isLight ? '#E4E4E8' : rgbToHex(mixRgb(surfaceRgb, [255, 255, 255], 0.14)));
  const onyxSecondary = po.secondary || (isLight ? '#ECECF0' : rgbToHex(mixRgb(surfaceRgb, [255, 255, 255], 0.10)));
  const onyxFg = po.foreground || textPrimary;
  const onyxFgStrong = po.foregroundStrong || (isLight ? '#09090B' : '#FFFFFF');
  const onyxSecFg = po.secondaryForeground || textSecondary;
  const onyxMutedFg = po.mutedForeground || textMuted;
  const onyxPrimary = ov.accentColor || po.primary || accentPrimary;
  const onyxCharts = Array.isArray(po.charts) && po.charts.length >= 5
    ? po.charts
    : [onyxPrimary, okCol, accentSecondary, warnCol, badCol];
  const onyxOrbRgb = parseColorToRgb(onyxFg) || (isLight ? [24, 24, 27] : [244, 244, 246]);

  // Companion RGBs
  const auraRgb = ov.accentColor
    ? accentPrimaryRgb
    : (parseColorToRgb(cp.stageAuraRgb) || accentPrimaryRgb);
  const secondaryAuraRgb = parseColorToRgb(cp.stageSecondaryRgb) || accentSecondaryRgb;
  const goldAuraRgb = parseColorToRgb(cp.stageGoldRgb) || (parseColorToRgb(warnCol) || [245, 184, 65]);

  const dim2Color = rgbToHex(mixRgb(parseColorToRgb(textSecondary) || [166, 180, 208], parseColorToRgb(textMuted) || [108, 124, 157], 0.45));

  const rootVars = [
    `color-scheme: ${isLight ? 'light' : 'dark'};`,
    `--bg-void: ${voidColor};`,
    `--bg-canvas: ${canvasColor};`,
    `--bg-surface: ${surfaceColor};`,
    `--bg-surface-strong: ${surfaceStrong};`,
    `--bg-surface-inner: ${surfaceInner};`,
    `--bg-elevated: ${elevatedColor};`,
    `--bg-input: ${inputColor};`,
    `--bg-hover: ${hoverColor};`,
    `--bg-active: ${activeColor};`,
    `--inner-hairline: ${innerHairline};`,
    `--inner-specular-top: ${innerSpecularTop};`,
    `--nav-mist-bg: ${navMistBg};`,
    `--nav-blade-glow: ${navBladeGlow};`,

    `--border-subtle: ${borderSubtle};`,
    `--border-default: ${borderDefault};`,
    `--border-glow: ${borderGlow};`,
    `--border-violet: ${borderViolet};`,

    `--text-primary: ${textPrimary};`,
    `--text-secondary: ${textSecondary};`,
    `--text-muted: ${textMuted};`,

    `--accent-ice: ${accentPrimary};`,
    `--accent-violet: ${accentSecondary};`,
    `--accent-rgb: ${accentPrimaryRgb.join(', ')};`,
    `--accent-secondary-rgb: ${accentSecondaryRgb.join(', ')};`,
    `--status-ok: ${okCol};`,
    `--status-warn: ${warnCol};`,
    `--status-bad: ${badCol};`,
    `--status-info: ${infoCol};`,

    `--layer-echo: ${layerEcho};`,
    `--layer-vital: ${layerVital};`,
    `--layer-capability: ${layerCap};`,
    `--layer-archive: ${layerArch};`,
    `--layer-ops: ${layerOps};`,
    `--layer-events: ${layerEv};`,

    `--status-ok-bg: ${rgbaStr(okCol, isLight ? 0.11 : 0.13)};`,
    `--status-ok-border: ${rgbaStr(okCol, 0.36)};`,
    `--status-warn-bg: ${rgbaStr(warnCol, isLight ? 0.12 : 0.14)};`,
    `--status-warn-border: ${rgbaStr(warnCol, 0.38)};`,
    `--status-bad-bg: ${rgbaStr(badCol, isLight ? 0.10 : 0.14)};`,
    `--status-bad-border: ${rgbaStr(badCol, 0.38)};`,
    `--status-info-bg: ${rgbaStr(infoCol, isLight ? 0.10 : 0.14)};`,
    `--status-info-border: ${rgbaStr(infoCol, 0.35)};`,

    `--accent-gradient: ${accentGradient};`,
    `--accent-sheen: linear-gradient(115deg, transparent 22%, rgba(255, 255, 255, ${isLight ? 0.36 : 0.18}) 50%, transparent 78%);`,
    `--card-spotlight: ${spotlightPrimary};`,
    `--card-spotlight-2: ${spotlightSecondary};`,

    `--radius-sm: ${radiusSm}px;`,
    `--radius-md: ${radiusMd}px;`,
    `--radius-lg: ${radiusLg}px;`,
    `--surface-border-width: ${borderWidth}px;`,
    `--double-rim-inset: ${doubleBorderInset}px;`,
    `--glass-blur-px: ${glassBlurPx}px;`,
    `--glass-saturate-pct: ${glassSaturatePct}%;`,
    `--surface-noise-opacity: ${noiseOpacity};`,
    `--glass-top-edge: ${topEdgeGradient};`,
    `--shadow-glass: ${shadowGlass};`,
    `--shadow-elevated: ${shadowElevated};`,
    `--shadow-glow-ice: ${shadowGlowIce};`,
    `--shadow-glow-violet: ${shadowGlowViolet};`,

    `--ease-out: ${mo.ease || 'cubic-bezier(0.22, 1, 0.36, 1)'};`,
    `--ease-spring: ${mo.spring || 'cubic-bezier(0.34, 1.36, 0.64, 1)'};`,
    `--ambient-pulse-sec: ${clamp(mo.ambientPulseSec ?? 8, 2, 30)}s;`,

    `--font-sans: ${ty.bodyFont || ty.sans || FALLBACK_THEMES[0].typography.sans};`,
    `--font-display: ${ty.displayFont || ty.display || ty.bodyFont || ty.sans || FALLBACK_THEMES[0].typography.display};`,
    `--font-mono: ${ty.monoFont || ty.mono || FALLBACK_THEMES[0].typography.mono};`,
    `--font-scale: ${fontScale};`,
    `--theme-radius: ${radiusMd}px;`,
    `--theme-border-width: ${borderWidth}px;`,
    `--theme-glass-blur: ${glassBlurPx}px;`,
    `--theme-double-rim: ${doubleBorderInset}px;`,
    `--theme-noise-opacity: ${noiseOpacity};`,

    `--bg-art-global: ${cssUrlValue(assetUrl)};`,
    `--bg-art-stage: ${cssUrlValue(isArtlessBackdrop ? '' : (stageAsset || assetUrl || bd.fallbackAsset || '/assets/bg-nebula-ink.jpg'))};`,
    `--bg-art-nebula: ${cssUrlValue(isArtlessBackdrop ? '' : (assetUrl || '/assets/bg-nebula-ink.jpg'))};`,
    `--bg-art-fill: ${negativeSpaceFill};`,
    `--bg-art-size: ${bgArtSize};`,
    `--bg-art-pos: ${bgArtPos};`,
    `--bg-art-opacity: ${wpOpacity};`,
    `--bg-art-stage-opacity: ${stageOpacity};`,
    `--bg-ambient: ${bgAmbient};`,
    `--bg-scrim: ${scrimCss};`,
    `--starfield-opacity: ${bd.starfield === false ? 0 : 1};`,

    `--companion-aura-rgb: ${auraRgb.join(', ')};`,
    `--companion-secondary-rgb: ${secondaryAuraRgb.join(', ')};`,
    `--companion-gold-rgb: ${goldAuraRgb.join(', ')};`,

    // Legacy --as-* compatibility variables
    `--as-bg: ${voidColor};`,
    `--as-ink: ${textPrimary};`,
    `--as-dim: ${textSecondary};`,
    `--as-dim2: ${dim2Color};`,
    `--as-weak: ${textMuted};`,
    `--as-weak-d: ${dim2Color};`,
    `--as-ok: ${okCol};`,
    `--as-green: ${okCol};`,
    `--as-warn: ${warnCol};`,
    `--as-amber: ${warnCol};`,
    `--as-err: ${badCol};`,
    `--as-red: ${badCol};`,
    `--as-pend: ${accentPrimary};`,
    `--as-violet: ${accentSecondary};`,
    `--as-code-bg: ${isLight ? rgbaStr(mixRgb(voidRgb, [215, 208, 196], 0.45), 0.88) : rgbaStr(voidRgb, 0.86)};`,
    `--as-overlay: ${isLight ? 'rgba(22, 32, 51, 0.38)' : rgbaStr(voidRgb, 0.76)};`,
    `--as-glass-1: ${rgbaStr(surfaceRgb, isLight ? 0.92 : 0.76)};`,
    `--as-glass-2: ${rgbaStr(canvasRgb, isLight ? 0.88 : 0.68)};`,
    `--as-glass-m1: ${rgbaStr(surfaceRgb, isLight ? 0.95 : 0.84)};`,
    `--as-glass-m2: ${rgbaStr(canvasRgb, isLight ? 0.92 : 0.78)};`,
    `--as-glass-d1: ${rgbaStr(surfaceRgb, isLight ? 0.98 : 0.92)};`,
    `--as-glass-d2: ${rgbaStr(canvasRgb, isLight ? 0.96 : 0.88)};`,
    `--as-edge: ${borderDefault};`,
    `--as-edge-2: ${borderSubtle};`,
    `--as-edge-3: ${isLight ? 'rgba(30, 41, 59, 0.06)' : rgbaStr(accentPrimaryRgb, 0.06)};`,
    `--as-edge-hi: ${borderGlow};`,
    `--as-edge-ok: ${rgbaStr(okCol, 0.36)};`,
    `--as-edge-warn: ${rgbaStr(warnCol, 0.38)};`,
    `--as-edge-err: ${rgbaStr(badCol, 0.38)};`,
    `--as-tint: ${rgbaStr(accentPrimaryRgb, isLight ? 0.09 : 0.13)};`,
    `--as-tint-ok: ${rgbaStr(okCol, isLight ? 0.11 : 0.13)};`,
    `--as-tint-warn: ${rgbaStr(warnCol, isLight ? 0.12 : 0.14)};`,
    `--as-tint-err: ${rgbaStr(badCol, isLight ? 0.10 : 0.14)};`,
    `--as-r: ${radiusMd}px;`,
    `--as-r-sm: ${radiusSm}px;`,
    `--as-shadow: ${shadowGlass};`,
    `--as-glow: ${shadowGlowIce};`,
    `--as-text-shadow: ${isLight ? 'none' : '0 1px 3px rgba(3, 6, 16, 0.78)'};`,
    `--as-nav: linear-gradient(180deg, ${rgbaStr(surfaceRgb, isLight ? 0.96 : 0.92)}, ${rgbaStr(canvasRgb, isLight ? 0.93 : 0.88)});`,
    `--as-scrim-soft: linear-gradient(180deg, ${rgbaStr(voidRgb, isLight ? 0.65 : 0.42)}, ${rgbaStr(canvasRgb, isLight ? 0.92 : 0.80)});`,
    `--as-scrim-mid: linear-gradient(180deg, ${rgbaStr(voidRgb, isLight ? 0.78 : 0.54)}, ${rgbaStr(canvasRgb, isLight ? 0.96 : 0.86)});`,
    `--as-scrim-dense: linear-gradient(180deg, ${rgbaStr(voidRgb, isLight ? 0.88 : 0.68)}, ${rgbaStr(canvasRgb, isLight ? 0.99 : 0.92)});`,
  ];

  const onyxVars = [
    `color-scheme: ${isLight ? 'light' : 'dark'};`,
    `--background: ${onyxBg};`,
    `--card: ${onyxCard};`,
    `--border: ${onyxBorder};`,
    `--secondary: ${onyxSecondary};`,
    `--foreground: ${onyxFg};`,
    `--foreground-strong: ${onyxFgStrong};`,
    `--secondary-foreground: ${onyxSecFg};`,
    `--muted-foreground: ${onyxMutedFg};`,
    `--primary: ${onyxPrimary};`,
    `--success: ${okCol};`,
    `--warning: ${warnCol};`,
    `--error: ${badCol};`,
    `--ring: ${onyxPrimary};`,
    `--chart-1: ${onyxCharts[0]};`,
    `--chart-2: ${onyxCharts[1]};`,
    `--chart-3: ${onyxCharts[2]};`,
    `--chart-4: ${onyxCharts[3]};`,
    `--chart-5: ${onyxCharts[4]};`,
    `--pt-orb-rgb: ${onyxOrbRgb.join(', ')};`,
    `--pt-success-text: ${isLight ? okCol : `color-mix(in srgb, ${okCol} 78%, ${onyxFg})`};`,
    `--pt-error-text: ${isLight ? badCol : `color-mix(in srgb, ${badCol} 78%, ${onyxFg})`};`,
    `--pt-head-bg: color-mix(in srgb, ${onyxSecondary} 24%, ${onyxCard});`,
    `--pt-trail-line: color-mix(in srgb, ${onyxBorder} 100%, ${onyxFg} 8%);`,
    `--pt-badge-bg: color-mix(in srgb, ${onyxBorder} 50%, transparent);`,
    `--pt-pill-bg: color-mix(in srgb, ${onyxSecondary} 85%, transparent);`,
    `--pt-recorded: color-mix(in srgb, ${onyxPrimary} 22%, ${onyxSecondary});`,
  ];

  const cssText = `:root {\n  ${rootVars.join('\n  ')}\n}\n:root .onyx, .onyx {\n  ${onyxVars.join('\n  ')}\n}`;
  return {
    cssText,
    colorScheme: isLight ? 'light' : 'dark',
    surfaceStyle,
    motionMode,
    iridescent: Boolean(mo.iridescentSweep),
    backdropFit,
    negativeSpaceFill,
    assetUrl,
    overrides: ov,
    theme,
  };
}

// ── DOM Injection & Zero-FOUC Cache Hydration ───────────────────────────────

function injectStyleCss(cssText) {
  if (typeof document === 'undefined') return;
  let el = document.getElementById(STYLE_EL_ID);
  if (!el) {
    el = document.createElement('style');
    el.id = STYLE_EL_ID;
    el.setAttribute('data-source', 'as-theme-engine');
    const head = document.head || document.documentElement;
    head.appendChild(el);
  }
  if (el.textContent !== cssText) {
    el.textContent = cssText;
  }
}

function setDocumentAttributes({ themeId, colorScheme, surfaceStyle, motionMode, iridescent, backdropFit }) {
  if (typeof document === 'undefined') return;
  const root = document.documentElement;
  if (themeId) root.setAttribute('data-theme', themeId);
  if (colorScheme) root.setAttribute('data-color-scheme', colorScheme);
  if (surfaceStyle) root.setAttribute('data-surface-style', surfaceStyle);
  if (motionMode) root.setAttribute('data-motion', motionMode);
  root.setAttribute('data-theme-iridescent', iridescent ? '1' : '0');
  root.setAttribute('data-backdrop-fit', backdropFit || 'cover');
}

// 浏览器端自动检测自定义/负空间竖图，并实时中位采样左/右/顶边缘 RGB 实现 0 色差无缝融合
const _backdropProbeCache = new Map();
let _backdropProbeSeq = 0;

function sampleEdgeMedianHexFromImage(img) {
  if (typeof document === 'undefined' || !img || !img.naturalWidth || !img.naturalHeight) return '';
  try {
    const scale = Math.min(1, 220 / Math.max(img.naturalWidth, img.naturalHeight));
    const w = Math.max(8, Math.round(img.naturalWidth * scale));
    const h = Math.max(8, Math.round(img.naturalHeight * scale));
    const canvas = document.createElement('canvas');
    canvas.width = w;
    canvas.height = h;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    if (!ctx) return '';
    ctx.drawImage(img, 0, 0, w, h);
    const data = ctx.getImageData(0, 0, w, h).data;
    const rs = [];
    const gs = [];
    const bs = [];
    const pushPx = (x, y) => {
      const idx = (y * w + x) * 4;
      if (data[idx + 3] >= 16) {
        rs.push(data[idx]);
        gs.push(data[idx + 1]);
        bs.push(data[idx + 2]);
      }
    };
    const band = Math.max(2, Math.min(5, Math.floor(w / 40)));
    const y0 = Math.floor(h * 0.04);
    const y1 = Math.max(y0 + 1, Math.floor(h * 0.96));
    const x0 = Math.floor(w * 0.04);
    const x1 = Math.max(x0 + 1, Math.floor(w * 0.96));
    for (let y = y0; y < y1; y += 2) {
      for (let dx = 1; dx <= band; dx += 1) {
        pushPx(dx, y);
        pushPx(w - 1 - dx, y);
      }
    }
    for (let x = x0; x < x1; x += 2) {
      for (let dy = 1; dy <= band; dy += 1) {
        pushPx(x, dy);
      }
    }
    if (!rs.length) return '';
    rs.sort((a, b) => a - b);
    gs.sort((a, b) => a - b);
    bs.sort((a, b) => a - b);
    const mid = Math.floor(rs.length / 2);
    return rgbToHex([rs[mid], gs[mid], bs[mid]]);
  } catch {
    return '';
  }
}

function applyProbedBackdropFit(root, probed, fallbackHex) {
  if (!root || !probed) return;
  if (probed.isPortrait) {
    const fillHex = probed.edgeHex || fallbackHex;
    root.setAttribute('data-backdrop-fit', 'negative-space');
    if (fillHex && fillHex !== 'transparent') {
      root.style.setProperty('--bg-art-fill', fillHex);
    }
    root.style.setProperty('--bg-art-size', 'auto 97vh');
    root.style.setProperty('--bg-art-pos', '52% bottom');
  } else {
    root.style.removeProperty('--bg-art-fill');
    root.style.removeProperty('--bg-art-size');
    root.style.removeProperty('--bg-art-pos');
    root.setAttribute('data-backdrop-fit', 'cover');
  }
}

function probeBackdropPortraitAndEdgeColor(assetUrl, fallbackHex, explicitPortrait) {
  if (typeof document === 'undefined' || typeof Image === 'undefined') return;
  const root = document.documentElement;
  if (!assetUrl) {
    root.style.removeProperty('--bg-art-fill');
    root.style.removeProperty('--bg-art-size');
    root.style.removeProperty('--bg-art-pos');
    return;
  }
  const seq = ++_backdropProbeSeq;
  const cached = _backdropProbeCache.get(assetUrl);
  if (cached) {
    applyProbedBackdropFit(root, cached, fallbackHex);
    return;
  }
  if (!explicitPortrait) {
    root.style.removeProperty('--bg-art-fill');
    root.style.removeProperty('--bg-art-size');
    root.style.removeProperty('--bg-art-pos');
  }
  const img = new Image();
  img.crossOrigin = 'anonymous';
  img.decoding = 'async';
  img.onload = () => {
    if (seq !== _backdropProbeSeq) return;
    const isPortrait = explicitPortrait || img.naturalHeight > img.naturalWidth;
    const edgeHex = isPortrait ? sampleEdgeMedianHexFromImage(img) : '';
    const result = { isPortrait, edgeHex };
    _backdropProbeCache.set(assetUrl, result);
    applyProbedBackdropFit(root, result, fallbackHex);
  };
  img.onerror = () => {
    // 静默回退静态编译的 P3R_NEGATIVE_SPACE_BG_MAP
  };
  img.src = assetUrl;
}

function readCache() {
  try {
    const raw = localStorage.getItem(CACHE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === 'object' ? parsed : null;
  } catch {
    return null;
  }
}

function writeCache(payload) {
  try {
    localStorage.setItem(CACHE_KEY, JSON.stringify(payload));
  } catch {}
  try {
    const legacy = payload.colorScheme === 'light' ? 'paper' : 'dark';
    localStorage.setItem(LEGACY_THEME_KEY, legacy);
  } catch {}
}

function pushRecentTheme(themeId) {
  if (!themeId) return;
  try {
    const raw = localStorage.getItem(RECENT_KEY);
    const arr = raw ? JSON.parse(raw) : [];
    const list = Array.isArray(arr) ? arr.filter((x) => typeof x === 'string' && x !== themeId) : [];
    list.unshift(themeId);
    localStorage.setItem(RECENT_KEY, JSON.stringify(list.slice(0, 6)));
  } catch {}
}

export function getRecentThemeIds() {
  try {
    const raw = localStorage.getItem(RECENT_KEY);
    const arr = raw ? JSON.parse(raw) : [];
    return Array.isArray(arr) ? arr.filter((x) => typeof x === 'string') : [];
  } catch {
    return [];
  }
}

// Synchronous First-Paint Hydration (runs immediately on module load — Zero FOUC)
const _bootCache = (function hydrateSyncOnLoad() {
  if (typeof document === 'undefined') return null;
  const cached = readCache();
  if (cached && cached.cssText && cached.activeThemeId) {
    injectStyleCss(cached.cssText);
    setDocumentAttributes({
      themeId: cached.activeThemeId,
      colorScheme: cached.colorScheme || 'dark',
      surfaceStyle: cached.surfaceStyle || (cached.colorScheme === 'light' ? 'paper' : 'glass'),
      motionMode: cached.motionMode || 'normal',
      iridescent: Boolean(cached.iridescent),
      backdropFit: cached.backdropFit || 'cover',
    });
    return cached;
  }
  try {
    const legacy = localStorage.getItem(LEGACY_THEME_KEY);
    if (legacy === 'paper' || legacy === 'light') {
      const compiled = compileThemeCss(FALLBACK_THEMES[2], {});
      injectStyleCss(compiled.cssText);
      setDocumentAttributes({
        themeId: compiled.theme.id,
        colorScheme: 'light',
        surfaceStyle: compiled.surfaceStyle,
        motionMode: compiled.motionMode,
        iridescent: false,
      });
      return {
        activeThemeId: compiled.theme.id,
        overrides: {},
        colorScheme: 'light',
        surfaceStyle: compiled.surfaceStyle,
        motionMode: compiled.motionMode,
        iridescent: false,
        theme: compiled.theme,
        cssText: compiled.cssText,
      };
    }
  } catch {}
  return null;
})();

// ── Engine Singleton State & Public API ─────────────────────────────────────

export function createThemeEngine() {
  let themes = FALLBACK_THEMES.map((t) => normalizeTheme(t));
  let savedState = {
    activeThemeId: (_bootCache && _bootCache.activeThemeId) || 'obsidian-starlight',
    overrides: sanitizeOverrides((_bootCache && _bootCache.overrides) || {}),
  };
  let currentState = {
    activeThemeId: savedState.activeThemeId,
    overrides: { ...savedState.overrides },
  };
  let previewing = false;
  let initialized = false;
  let initPromise = null;
  let serverAvailable = false;
  let listenersBound = false;

  // Cross-end real-time theme hot-sync state (Desktop <-> Web)
  let _lastKnownUpdatedAt = (_bootCache && typeof _bootCache.remoteUpdatedAt === 'string')
    ? _bootCache.remoteUpdatedAt
    : '';
  let _lastKnownRevision = (_bootCache && Number.isFinite(Number(_bootCache.remoteRevision)))
    ? Number(_bootCache.remoteRevision)
    : 0;
  let _lastKnownDigest = (_bootCache && typeof _bootCache.remoteDigest === 'string')
    ? _bootCache.remoteDigest
    : '';
  let _lastKnownAssetDigest = (_bootCache && typeof _bootCache.remoteAssetDigest === 'string')
    ? _bootCache.remoteAssetDigest
    : '';
  let _writeProtectUntil = 0;
  let _syncTimer = null;
  let _syncInFlight = false;
  let _syncListenersBound = false;
  let _draggingRange = false;
  let _draggingResetTimer = null;
  let _syncSmoothTimer = null;
  let _prismSweepTimer = null;

  function shouldSuppressMotion(motionMode) {
    const mode = String(motionMode || (typeof document !== 'undefined' && document.documentElement && document.documentElement.getAttribute('data-motion')) || 'normal').toLowerCase();
    if (mode === 'reduced' || mode === 'zen' || mode === 'off') return true;
    if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
      try {
        if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return true;
      } catch {}
    }
    if (typeof navigator !== 'undefined' && navigator.connection && navigator.connection.saveData === true) {
      return true;
    }
    return false;
  }

  function triggerPrismSweep(motionMode) {
    if (typeof document === 'undefined' || !document.body) return;
    // 在 reduced-motion / zen / off / 低功耗省流模式下严格零动画、零 DOM 写入、零重绘
    if (shouldSuppressMotion(motionMode)) return;
    let overlay = document.getElementById('as-prism-sweep-overlay');
    if (!overlay) {
      overlay = document.createElement('div');
      overlay.id = 'as-prism-sweep-overlay';
      overlay.className = 'as-prism-sweep';
      overlay.setAttribute('aria-hidden', 'true');
      document.body.appendChild(overlay);
    }
    if (_prismSweepTimer) {
      clearTimeout(_prismSweepTimer);
      _prismSweepTimer = null;
    }
    overlay.classList.remove('sweeping');
    // 同步单帧重置，确保 0ms 瞬启触发棱镜虹光斜扫
    void overlay.offsetWidth;
    overlay.classList.add('sweeping');
    _prismSweepTimer = setTimeout(() => {
      overlay.classList.remove('sweeping');
      _prismSweepTimer = null;
    }, 460);
  }

  function overridesEqual(a, b) {
    const oa = sanitizeOverrides(a || {});
    const ob = sanitizeOverrides(b || {});
    const ka = Object.keys(oa);
    const kb = Object.keys(ob);
    if (ka.length !== kb.length) return false;
    for (let i = 0; i < ka.length; i += 1) {
      const k = ka[i];
      if (oa[k] !== ob[k]) return false;
    }
    return true;
  }

  function isRemoteNewer(remoteUpdatedAt, knownUpdatedAt) {
    const remote = typeof remoteUpdatedAt === 'string' ? remoteUpdatedAt.trim() : '';
    if (!remote) return false;
    const known = typeof knownUpdatedAt === 'string' ? knownUpdatedAt.trim() : '';
    if (!known) return true;
    if (remote === known) return false;
    const rMs = Date.parse(remote);
    const kMs = Date.parse(known);
    if (Number.isFinite(rMs) && Number.isFinite(kMs)) {
      return rMs > kMs;
    }
    return remote !== known;
  }

  function applySmoothSyncTransition() {
    if (typeof document === 'undefined' || !document.documentElement) return;
    if (shouldSuppressMotion()) return;
    const root = document.documentElement;
    if (!document.getElementById('as-theme-sync-transition')) {
      const stEl = document.createElement('style');
      stEl.id = 'as-theme-sync-transition';
      stEl.textContent =
        'html[data-theme-syncing="1"], html[data-theme-syncing="1"] body, html[data-theme-syncing="1"] .as-topbar, html[data-theme-syncing="1"] .as-card, html[data-theme-syncing="1"] .chat-pane {' +
        ' transition: background-color 280ms ease, color 240ms ease, border-color 260ms ease !important; }';
      (document.head || document.documentElement).appendChild(stEl);
    }
    root.setAttribute('data-theme-syncing', '1');
    if (_syncSmoothTimer) clearTimeout(_syncSmoothTimer);
    _syncSmoothTimer = setTimeout(() => {
      root.removeAttribute('data-theme-syncing');
      _syncSmoothTimer = null;
    }, 340);
  }

  if (_bootCache && _bootCache.theme && !themes.some((t) => t.id === _bootCache.theme.id)) {
    themes.push(normalizeTheme(_bootCache.theme));
  }

  function isThemeAuditBlocked(theme) {
    if (!theme || typeof theme !== 'object') return false;
    return (
      theme.auditOk === false ||
      Boolean(theme.audit && (theme.audit.ok === false || theme.audit.status === 'fail'))
    );
  }

  function findRawTheme(idOrAlias) {
    if (!idOrAlias) return null;
    const key = String(idOrAlias).trim().toLowerCase();
    const exact = themes.find((t) => t.id.toLowerCase() === key);
    if (exact) return exact;
    return themes.find((t) =>
      Array.isArray(t.meta && t.meta.aliases) &&
      t.meta.aliases.some((a) => String(a).toLowerCase() === key)
    ) || null;
  }

  function firstConsumableTheme() {
    return themes.find((t) => !isThemeAuditBlocked(t)) || FALLBACK_THEMES[0];
  }

  function findTheme(idOrAlias) {
    if (!idOrAlias) return firstConsumableTheme();
    const key = String(idOrAlias).trim().toLowerCase();
    const matched = findRawTheme(key);
    if (matched && !isThemeAuditBlocked(matched)) return matched;
    if (key === 'paper' || key === 'light') {
      return themes.find((t) => !isThemeAuditBlocked(t) && t.meta.colorScheme === 'light') || firstConsumableTheme();
    }
    if (key === 'dark') {
      return themes.find((t) => !isThemeAuditBlocked(t) && t.meta.colorScheme === 'dark') || firstConsumableTheme();
    }
    return firstConsumableTheme();
  }

  function dispatchChange(compiled, isPrev) {
    if (typeof window === 'undefined') return;
    window.dispatchEvent(
      new CustomEvent('as-theme-change', {
        detail: {
          theme: compiled.theme,
          themeId: compiled.theme.id,
          colorScheme: compiled.colorScheme,
          surfaceStyle: compiled.surfaceStyle,
          motionMode: compiled.motionMode,
          iridescent: compiled.iridescent,
          overrides: { ...compiled.overrides },
          previewing: Boolean(isPrev),
          // Legacy compatibility field: 'paper' or 'dark'
          legacyTheme: compiled.colorScheme === 'light' ? 'paper' : 'dark',
        },
      })
    );
  }

  function renderToDom(themeId, overrides, { persistCache = false, isPrev = false, sweep = false } = {}) {
    const prevThemeId = currentState && currentState.activeThemeId ? currentState.activeThemeId : '';
    const theme = findTheme(themeId);
    const compiled = compileThemeCss(theme, overrides, {
      assetDigest: _lastKnownAssetDigest,
      digest: _lastKnownDigest,
    });
    injectStyleCss(compiled.cssText);
    setDocumentAttributes({
      themeId: compiled.theme.id,
      colorScheme: compiled.colorScheme,
      surfaceStyle: compiled.surfaceStyle,
      motionMode: compiled.motionMode,
      iridescent: compiled.iridescent,
      backdropFit: compiled.backdropFit,
    });
    if (sweep && prevThemeId && prevThemeId !== compiled.theme.id) {
      triggerPrismSweep(compiled.motionMode);
    }
    probeBackdropPortraitAndEdgeColor(
      compiled.assetUrl,
      compiled.negativeSpaceFill && compiled.negativeSpaceFill !== 'transparent'
        ? compiled.negativeSpaceFill
        : resolveP3rNegativeSpaceColor(compiled.theme, compiled.assetUrl, compiled.overrides),
      compiled.backdropFit === 'negative-space'
    );

    currentState = {
      activeThemeId: compiled.theme.id,
      overrides: { ...compiled.overrides },
    };

    if (persistCache) {
      savedState = {
        activeThemeId: compiled.theme.id,
        overrides: { ...compiled.overrides },
      };
      writeCache({
        activeThemeId: compiled.theme.id,
        overrides: compiled.overrides,
        colorScheme: compiled.colorScheme,
        surfaceStyle: compiled.surfaceStyle,
        motionMode: compiled.motionMode,
        iridescent: compiled.iridescent,
        backdropFit: compiled.backdropFit,
        theme: compiled.theme,
        cssText: compiled.cssText,
        updatedAt: Date.now(),
        remoteUpdatedAt: _lastKnownUpdatedAt || undefined,
        remoteRevision: _lastKnownRevision,
        remoteDigest: _lastKnownDigest || undefined,
        remoteAssetDigest: _lastKnownAssetDigest || undefined,
      });
      pushRecentTheme(compiled.theme.id);
    }

    dispatchChange(compiled, isPrev);
    return compiled;
  }

  function bindGlobalListeners() {
    if (listenersBound || typeof window === 'undefined') return;
    listenersBound = true;

    window.addEventListener('storage', (ev) => {
      if (!ev) return;
      if (ev.key === CACHE_KEY && ev.newValue) {
        try {
          const next = JSON.parse(ev.newValue);
          if (next && next.activeThemeId) {
            if (next.theme && !themes.some((t) => t.id === next.theme.id)) {
              themes.push(normalizeTheme(next.theme));
            }
            previewing = false;
            savedState = {
              activeThemeId: next.activeThemeId,
              overrides: sanitizeOverrides(next.overrides || {}),
            };
            renderToDom(savedState.activeThemeId, savedState.overrides, { persistCache: false, isPrev: false });
          }
        } catch {}
      } else if (ev.key === LEGACY_THEME_KEY && ev.newValue) {
        const wantLight = ev.newValue === 'paper' || ev.newValue === 'light';
        const curTheme = findTheme(currentState.activeThemeId);
        if ((curTheme.meta.colorScheme === 'light') !== wantLight) {
          const target = findTheme(wantLight ? 'paper' : 'dark');
          previewing = false;
          renderToDom(target.id, {}, { persistCache: false, isPrev: false });
        }
      }
    });

    window.addEventListener('keydown', (ev) => {
      if (ev.key === 'Escape' && previewing && !ev.isComposing) {
        // Do not swallow Esc if a modal backdrop is currently open; let modal close first
        const openModal = document.querySelector('.as-modal-backdrop.open');
        if (openModal) return;
        cancelPreview();
      }
    });
  }

  async function refreshFromServer() {
    const res = await apiGet('/api/themes', { timeoutMs: 5000 });
    if (!res || res.ok === false || !Array.isArray(res.themes) || !res.themes.length) {
      serverAvailable = false;
      return { ok: false, offline: true, themes };
    }
    serverAvailable = true;
    themes = res.themes.map((t) => normalizeTheme(t));

    const st = res.state && typeof res.state === 'object' ? res.state : {};
    const snap = res.snapshot && typeof res.snapshot === 'object' ? res.snapshot : {};
    if (typeof st.updatedAt === 'string' && st.updatedAt.trim()) {
      _lastKnownUpdatedAt = st.updatedAt.trim();
    }
    const rev = Number(snap.revision ?? st.revision);
    if (Number.isFinite(rev) && rev >= 0) _lastKnownRevision = rev;
    const dig = String(snap.digest || st.manifestDigest || '').trim();
    if (dig) _lastKnownDigest = dig;
    const assetDig = String(snap.assetDigest || st.assetDigest || '').trim();
    if (assetDig) _lastKnownAssetDigest = assetDig;
    const serverId = st.activeThemeId || savedState.activeThemeId || themes[0].id;
    const serverOv = sanitizeOverrides(st.overrides || {});

    savedState = {
      activeThemeId: findTheme(serverId).id,
      overrides: serverOv,
    };

    if (!previewing) {
      renderToDom(savedState.activeThemeId, savedState.overrides, { persistCache: true, isPrev: false });
    }
    return {
      ok: true,
      themes,
      state: {
        ...savedState,
        revision: _lastKnownRevision,
        digest: _lastKnownDigest || null,
        updatedAt: _lastKnownUpdatedAt || null,
      },
    };
  }

  async function pollRemoteTheme() {
    if (typeof document === 'undefined') return false;
    if (document.visibilityState !== 'visible') return false;
    if (previewing || _draggingRange || _syncInFlight) return false;
    if (Date.now() < _writeProtectUntil) return false;

    _syncInFlight = true;
    try {
      const res = await apiGet('/api/themes', { timeoutMs: 3500 });
      if (!res || res.ok === false || !Array.isArray(res.themes) || !res.themes.length) {
        return false;
      }
      serverAvailable = true;
      // Re-check guards after async boundary in case user started dragging/previewing/writing
      if (previewing || _draggingRange || Date.now() < _writeProtectUntil) return false;

      themes = res.themes.map((t) => normalizeTheme(t));
      const remoteState = res.state && typeof res.state === 'object' ? res.state : {};
      const remoteSnap = res.snapshot && typeof res.snapshot === 'object' ? res.snapshot : {};
      const remoteUpdatedAt = typeof remoteState.updatedAt === 'string' ? remoteState.updatedAt.trim() : '';
      const remoteRev = Number(remoteSnap.revision ?? remoteState.revision);
      const remoteDigest = String(remoteSnap.digest || remoteState.manifestDigest || '').trim();
      const remoteAssetDigest = String(remoteSnap.assetDigest || remoteState.assetDigest || '').trim();

      const revAdvanced = Number.isFinite(remoteRev) && remoteRev > _lastKnownRevision;
      const digestChanged =
        (Boolean(remoteDigest) && remoteDigest !== _lastKnownDigest) ||
        (Boolean(remoteAssetDigest) && remoteAssetDigest !== _lastKnownAssetDigest);
      const tsNewer = Boolean(remoteUpdatedAt) && isRemoteNewer(remoteUpdatedAt, _lastKnownUpdatedAt);

      if (!revAdvanced && !digestChanged && !tsNewer) {
        return false;
      }

      const nextId = findTheme(remoteState.activeThemeId || savedState.activeThemeId || themes[0].id).id;
      const nextOv = sanitizeOverrides(remoteState.overrides || {});
      if (remoteUpdatedAt) _lastKnownUpdatedAt = remoteUpdatedAt;
      if (Number.isFinite(remoteRev) && remoteRev >= 0) _lastKnownRevision = remoteRev;
      if (remoteDigest) _lastKnownDigest = remoteDigest;
      if (remoteAssetDigest) _lastKnownAssetDigest = remoteAssetDigest;

      const changed =
        revAdvanced ||
        digestChanged ||
        nextId !== currentState.activeThemeId ||
        !overridesEqual(nextOv, currentState.overrides);

      if (!changed) return false;

      applySmoothSyncTransition();
      await applyTheme(nextId, nextOv, { persist: false });
      if (typeof window !== 'undefined') {
        window.dispatchEvent(
          new CustomEvent('as-theme-synced', {
            detail: {
              activeThemeId: nextId,
              overrides: nextOv,
              revision: _lastKnownRevision,
              digest: _lastKnownDigest || null,
              updatedAt: remoteUpdatedAt,
              source: 'remote-poll',
            },
          })
        );
      }
      return true;
    } catch {
      // Offline / network errors are silently absorbed to keep UI noise-free
      return false;
    } finally {
      _syncInFlight = false;
    }
  }

  function onSyncWindowFocus() {
    pollRemoteTheme().catch(() => {});
  }

  function onSyncVisibilityChange() {
    if (typeof document !== 'undefined' && document.visibilityState === 'visible') {
      pollRemoteTheme().catch(() => {});
    }
  }

  function onSyncPointerDown(ev) {
    const t = ev && ev.target;
    if (t && t.tagName === 'INPUT' && t.type === 'range') {
      _draggingRange = true;
      if (_draggingResetTimer) clearTimeout(_draggingResetTimer);
      _draggingResetTimer = setTimeout(() => {
        _draggingRange = false;
        _draggingResetTimer = null;
      }, 6000);
    }
  }

  function onSyncPointerEnd() {
    if (!_draggingRange) return;
    _draggingRange = false;
    if (_draggingResetTimer) {
      clearTimeout(_draggingResetTimer);
      _draggingResetTimer = null;
    }
  }

  function startCrossEndSync(intervalMs = 4000) {
    if (typeof window === 'undefined' || typeof document === 'undefined') return;
    const ms = Math.max(1500, Number(intervalMs) || 4000);
    if (_syncTimer) {
      clearInterval(_syncTimer);
      _syncTimer = null;
    }
    if (!_syncListenersBound) {
      _syncListenersBound = true;
      window.addEventListener('focus', onSyncWindowFocus);
      document.addEventListener('visibilitychange', onSyncVisibilityChange);
      document.addEventListener('pointerdown', onSyncPointerDown, true);
      document.addEventListener('mousedown', onSyncPointerDown, true);
      window.addEventListener('pointerup', onSyncPointerEnd, true);
      window.addEventListener('mouseup', onSyncPointerEnd, true);
      window.addEventListener('pointercancel', onSyncPointerEnd, true);
    }
    _syncTimer = setInterval(() => {
      pollRemoteTheme().catch(() => {});
    }, ms);
  }

  function stopCrossEndSync() {
    if (_syncTimer) {
      clearInterval(_syncTimer);
      _syncTimer = null;
    }
    if (_syncListenersBound && typeof window !== 'undefined' && typeof document !== 'undefined') {
      _syncListenersBound = false;
      window.removeEventListener('focus', onSyncWindowFocus);
      document.removeEventListener('visibilitychange', onSyncVisibilityChange);
      document.removeEventListener('pointerdown', onSyncPointerDown, true);
      document.removeEventListener('mousedown', onSyncPointerDown, true);
      window.removeEventListener('pointerup', onSyncPointerEnd, true);
      window.removeEventListener('mouseup', onSyncPointerEnd, true);
      window.removeEventListener('pointercancel', onSyncPointerEnd, true);
    }
    onSyncPointerEnd();
  }

  async function init() {
    bindGlobalListeners();
    if (initPromise) return initPromise;
    initPromise = (async () => {
      try {
        await refreshFromServer();
      } catch {
        // Keep fallback themes seamlessly
      }
      if (!initialized) {
        initialized = true;
        // Ensure DOM always has compiled vars even on clean first load when server is offline
        if (!document.getElementById(STYLE_EL_ID)) {
          renderToDom(savedState.activeThemeId, savedState.overrides, { persistCache: true, isPrev: false });
        }
      }
      startCrossEndSync(4000);
      return getActive();
    })();
    return initPromise;
  }

  function list() {
    return themes.slice();
  }

  function getActive() {
    const theme = findTheme(currentState.activeThemeId);
    const compiled = compileThemeCss(theme, currentState.overrides);
    return {
      activeThemeId: compiled.theme.id,
      theme: compiled.theme,
      overrides: { ...compiled.overrides },
      colorScheme: compiled.colorScheme,
      surfaceStyle: compiled.surfaceStyle,
      motionMode: compiled.motionMode,
      iridescent: compiled.iridescent,
      previewing,
      serverAvailable,
      savedState: {
        activeThemeId: savedState.activeThemeId,
        overrides: { ...savedState.overrides },
      },
    };
  }

  async function applyTheme(id, overrides = {}, opts = {}) {
    const rawTarget = findRawTheme(id);
    if (isThemeAuditBlocked(rawTarget)) {
      return {
        ok: false,
        persisted: false,
        blocked: true,
        code: 'THEME_AUDIT_BLOCKED',
        remoteError: '该主题未通过三红线审核门禁（auditOk=false），已禁止应用',
        active: getActive(),
      };
    }

    const persist = opts.persist !== false;
    const prevSaved = {
      activeThemeId: savedState.activeThemeId,
      overrides: { ...savedState.overrides },
    };
    const prevPreviewing = previewing;
    previewing = false;
    const target = findTheme(id);
    const cleanOv = sanitizeOverrides(overrides);
    const compiled = renderToDom(target.id, cleanOv, { persistCache: !persist, isPrev: false, sweep: true });

    let remoteResult = { ok: true, localOnly: !persist };
    if (persist) {
      _writeProtectUntil = Date.now() + 1500;
      try {
        const body = {
          activeThemeId: compiled.theme.id,
          overrides: cleanOv,
        };
        const expectedRev = Number.isFinite(Number(opts.expectedRevision))
          ? Number(opts.expectedRevision)
          : (_lastKnownRevision > 0 ? _lastKnownRevision : null);
        if (expectedRev !== null && expectedRev > 0) {
          body.expectedRevision = expectedRev;
        }
        const res = await apiPost('/api/themes/active', body);
        remoteResult = res || { ok: false, error: '无响应' };
        const resCode = String((res && res.data && res.data.code) || (res && res.code) || '');
        const isAuditRejected = Boolean(
          res && (res.status === 422 || resCode.includes('AUDIT_FAILED') || resCode === 'THEME_AUDIT_BLOCKED')
        );
        if (isAuditRejected) {
          // P1-08: Roll back DOM, memory state, and local cache to previously verified theme immediately!
          previewing = prevPreviewing;
          renderToDom(prevSaved.activeThemeId, prevSaved.overrides, { persistCache: true, isPrev: false });
          return {
            ok: false,
            persisted: false,
            status: res.status || 422,
            code: resCode || 'THEME_AUDIT_FAILED',
            remoteError: res.error || (res.data && res.data.error) || '服务端三红线审核拒绝应用该主题',
            audit: (res.data && res.data.audit) || res.audit || null,
            active: getActive(),
          };
        }
        if (res && res.status === 409) {
          const latestState = (res.data && res.data.state) || res.state || null;
          const remoteActive = (res.data && res.data.active) || res.active || null;
          renderToDom(prevSaved.activeThemeId, prevSaved.overrides, { persistCache: false, isPrev: false });
          return {
            ok: false,
            persisted: false,
            conflict: true,
            status: 409,
            code: 'THEME_REVISION_CONFLICT',
            remoteError: res.error || (res.data && res.data.error) || '主题已被其他终端更新（版本冲突 409），请刷新后重试',
            latestState,
            remoteActive,
            active: remoteActive || getActive(),
          };
        }
        if (res && res.ok !== false) {
          serverAvailable = true;
          savedState = {
            activeThemeId: compiled.theme.id,
            overrides: { ...compiled.overrides },
          };
          const resState = res.state && typeof res.state === 'object' ? res.state : {};
          const resSnap = res.snapshot && typeof res.snapshot === 'object' ? res.snapshot : {};
          const remoteTs = typeof resState.updatedAt === 'string' && resState.updatedAt.trim()
            ? resState.updatedAt.trim()
            : new Date().toISOString();
          _lastKnownUpdatedAt = remoteTs;
          const nextRev = Number(resSnap.revision ?? resState.revision);
          if (Number.isFinite(nextRev) && nextRev >= 0) _lastKnownRevision = nextRev;
          const nextDig = String(resSnap.digest || resState.manifestDigest || '').trim();
          if (nextDig) _lastKnownDigest = nextDig;
          const nextAssetDig = String(resSnap.assetDigest || resState.assetDigest || '').trim();
          if (nextAssetDig) _lastKnownAssetDigest = nextAssetDig;
          _writeProtectUntil = Date.now() + 1500;
          writeCache({
            activeThemeId: compiled.theme.id,
            overrides: compiled.overrides,
            colorScheme: compiled.colorScheme,
            surfaceStyle: compiled.surfaceStyle,
            motionMode: compiled.motionMode,
            iridescent: compiled.iridescent,
            backdropFit: compiled.backdropFit,
            theme: compiled.theme,
            cssText: compiled.cssText,
            updatedAt: Date.now(),
            remoteUpdatedAt: _lastKnownUpdatedAt,
            remoteRevision: _lastKnownRevision,
            remoteDigest: _lastKnownDigest || undefined,
            remoteAssetDigest: _lastKnownAssetDigest || undefined,
          });
          pushRecentTheme(compiled.theme.id);
        } else if (res && res.status === 0) {
          savedState = {
            activeThemeId: compiled.theme.id,
            overrides: { ...compiled.overrides },
          };
        }
      } catch (err) {
        remoteResult = { ok: false, error: String(err && err.message ? err.message : err) };
      }
    }
    return {
      ok: true,
      persisted: Boolean(remoteResult && remoteResult.ok !== false),
      conflict: false,
      remoteError: remoteResult && remoteResult.ok === false ? remoteResult.error : null,
      revision: _lastKnownRevision,
      active: getActive(),
    };
  }

  function previewTheme(id, overrides = {}) {
    const rawTarget = findRawTheme(id);
    if (isThemeAuditBlocked(rawTarget)) {
      return {
        ok: false,
        persisted: false,
        blocked: true,
        code: 'THEME_AUDIT_BLOCKED',
        error: '该主题未通过三红线审核门禁（auditOk=false），已禁止试穿',
        active: getActive(),
      };
    }
    if (!previewing) {
      savedState = {
        activeThemeId: currentState.activeThemeId,
        overrides: { ...currentState.overrides },
      };
    }
    previewing = true;
    const target = findTheme(id);
    const cleanOv = sanitizeOverrides(overrides);
    renderToDom(target.id, cleanOv, { persistCache: false, isPrev: true, sweep: true });
    return getActive();
  }

  function cancelPreview() {
    if (!previewing) return getActive();
    previewing = false;
    renderToDom(savedState.activeThemeId, savedState.overrides, { persistCache: false, isPrev: false });
    return getActive();
  }

  function isPreviewing() {
    return previewing;
  }

  async function importBundle(bundle) {
    if (!bundle || typeof bundle !== 'object') {
      return { ok: false, error: '主题包必须是有效 JSON 对象' };
    }
    // P1-24: Preserve canonical top-level protocol objects directly (NEVER wrap a schema-bearing manifest in `{ manifest }`)
    const hasTopSchema = typeof bundle.schema === 'string' && bundle.schema.trim().length > 0;
    const hasWrappedManifest = Boolean(bundle.manifest && typeof bundle.manifest === 'object');
    const payload = hasTopSchema || hasWrappedManifest
      ? bundle
      : { ...bundle, schema: 'agentsoul.theme/v1.1' };
    const manifestObj = hasWrappedManifest ? bundle.manifest : payload;

    const res = await apiPost('/api/themes/import', payload, { timeoutMs: 12000 });
    if (res && res.ok !== false) {
      serverAvailable = true;
      await refreshFromServer();
      return {
        ok: true,
        theme: res.theme ? normalizeTheme(res.theme) : findTheme(manifestObj && manifestObj.id),
        raw: res,
      };
    }

    // Offline graceful fallback: register locally in memory so user can still preview
    if (res && (res.status === 0 || res.status === 404)) {
      const norm = normalizeTheme({ ...(manifestObj || {}), builtin: false });
      const idx = themes.findIndex((t) => t.id === norm.id);
      if (idx >= 0) themes[idx] = norm;
      else themes.push(norm);
      return {
        ok: false,
        offlineLoaded: true,
        theme: norm,
        error: `主题服务暂不可达（${res.error || '离线'}），已仅在当前页面临时载入供预览`,
      };
    }

    return { ok: false, error: (res && res.error) || '导入主题失败', raw: res };
  }

  async function exportTheme(id, inlineAssets = true, ext = '.soultheme') {
    const rawTarget = findRawTheme(id || currentState.activeThemeId);
    const suffix = ext === '.agentsoul-theme.json' ? '.agentsoul-theme.json' : '.soultheme';
    if (isThemeAuditBlocked(rawTarget)) {
      return {
        ok: false,
        filename: `${rawTarget.id}${suffix}`,
        code: 'THEME_AUDIT_BLOCKED',
        error: '该主题未通过三红线审核门禁（auditOk=false），已禁止导出',
      };
    }
    const target = findTheme(id || currentState.activeThemeId);
    const filename = `${target.id}${suffix}`;
    const url = suffix === '.soultheme'
      ? `/api/themes/export/${encodeURIComponent(target.id)}?format=soultheme&protocol=1.1&inlineAssets=${inlineAssets ? '1' : '0'}`
      : `/api/themes/export/${encodeURIComponent(target.id)}?inlineAssets=${inlineAssets ? '1' : '0'}`;

    let failDetail = '';
    let auditRejected = false;
    try {
      const headers = new Headers({ Accept: 'application/json' });
      const tok = getToken();
      if (tok) headers.set('X-Soul-Token', tok);
      const res = await fetch(url, { method: 'GET', headers, cache: 'no-store' });
      if (res && res.ok) {
        const rawText = await res.text();
        if (suffix === '.soultheme') {
          let parsed = null;
          try {
            parsed = JSON.parse(rawText);
          } catch {
            return {
              ok: false,
              filename,
              code: 'SOULTHEME_EXPORT_FAILED',
              error: '服务端返回的 .soultheme 内容不是合法 JSON，已终止下载',
            };
          }
          const digest = parsed && typeof parsed.sha256 === 'string' ? parsed.sha256.trim() : '';
          if (!/^[a-f0-9]{64}$/i.test(digest)) {
            return {
              ok: false,
              filename,
              code: 'SOULTHEME_EXPORT_FAILED',
              error: '服务端返回的 .soultheme 缺少有效 64 位 SHA-256 校验和，已终止下载',
            };
          }
        }
        const blob = new Blob([rawText], { type: 'application/json;charset=utf-8' });
        triggerDownload(blob, filename);
        return { ok: true, filename, source: 'server' };
      }
      failDetail = res ? `HTTP ${res.status}` : '服务端无响应';
      if (res && res.status === 422) auditRejected = true;
      if (res) {
        try {
          const errBody = await res.json();
          if (errBody && errBody.error) failDetail = String(errBody.error);
          if (errBody && String(errBody.code || '').includes('AUDIT_FAILED')) auditRejected = true;
        } catch {
          // ignore non-json error body
        }
      }
    } catch (err) {
      failDetail = String(err && err.message ? err.message : err || '网络异常');
    }

    // P1-08: Any server 422 / AUDIT_FAILED rejection MUST stop download immediately (including plain JSON!)
    if (auditRejected) {
      return {
        ok: false,
        status: 422,
        filename,
        code: 'THEME_EXPORT_AUDIT_FAILED',
        error: `服务端三红线审核拒绝导出（${failDetail || 'HTTP 422'}），已禁止客户端回退下载`,
      };
    }

    // P1-23: Formal `.soultheme` export MUST fail loudly instead of silently downloading
    // an unsigned, asset-less `agentsoul.theme-bundle/v1` masquerading as `.soultheme`.
    if (suffix === '.soultheme') {
      return {
        ok: false,
        filename,
        code: 'SOULTHEME_EXPORT_FAILED',
        error: `正式 .soultheme 主题包导出失败（${failDetail || '服务端不可用'}），未下载无签名伪包`,
      };
    }

    const bundle = {
      format: 'agentsoul.theme-bundle/v1',
      exportedAt: new Date().toISOString(),
      manifest: target,
      assets: {},
    };
    const blob = new Blob([JSON.stringify(bundle, null, 2)], { type: 'application/json;charset=utf-8' });
    triggerDownload(blob, filename);
    return { ok: true, filename, source: 'client-fallback' };
  }

  /** Explicit offline draft export (always `.draft.json`, never masquerades as signed `.soultheme`). */
  function exportOfflineDraft(id) {
    const rawTarget = findRawTheme(id || currentState.activeThemeId);
    if (isThemeAuditBlocked(rawTarget)) {
      return {
        ok: false,
        filename: `${rawTarget.id}.draft.json`,
        code: 'THEME_AUDIT_BLOCKED',
        error: '该主题未通过三红线审核门禁（auditOk=false），已禁止导出',
      };
    }
    const target = findTheme(id || currentState.activeThemeId);
    const filename = `${target.id}.draft.json`;
    const draft = {
      format: 'agentsoul.theme-draft/v1',
      exportedAt: new Date().toISOString(),
      manifest: target,
    };
    const blob = new Blob([JSON.stringify(draft, null, 2)], { type: 'application/json;charset=utf-8' });
    triggerDownload(blob, filename);
    return { ok: true, filename, source: 'offline-draft' };
  }

  function triggerDownload(blob, filename) {
    const href = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = href;
    a.download = filename;
    a.style.display = 'none';
    document.body.appendChild(a);
    a.click();
    setTimeout(() => {
      URL.revokeObjectURL(href);
      a.remove();
    }, 300);
  }

  async function deleteTheme(id) {
    const target = findRawTheme(id);
    if (!target || target.builtin) {
      return { ok: false, error: '内置主题不可删除' };
    }
    const res = await apiDelete(`/api/themes/${encodeURIComponent(target.id)}`);
    if (!res || res.ok === false) {
      return { ok: false, error: (res && res.error) || '删除失败' };
    }
    const wasActive = savedState.activeThemeId === target.id || currentState.activeThemeId === target.id;
    await refreshFromServer();
    if (wasActive && !themes.some((t) => t.id === savedState.activeThemeId)) {
      await applyTheme(themes[0].id, {}, { persist: true });
    }
    return { ok: true, deletedId: target.id };
  }

  function toggleColorScheme() {
    const cur = getActive();
    const wantScheme = cur.colorScheme === 'light' ? 'dark' : 'light';
    const recent = getRecentThemeIds();
    for (const rid of recent) {
      const found = themes.find((t) => t.id === rid && t.meta.colorScheme === wantScheme);
      if (found) return applyTheme(found.id, {});
    }
    const fallback = themes.find((t) => t.meta.colorScheme === wantScheme) || themes[0];
    return applyTheme(fallback.id, {});
  }

  function setMotionMode(mode) {
    if (!MOTION_MODES.has(mode)) return Promise.resolve({ ok: false });
    const cur = getActive();
    const nextOv = { ...cur.overrides, motionMode: mode };
    if (previewing) {
      return Promise.resolve({ ok: true, active: previewTheme(cur.activeThemeId, nextOv) });
    }
    return applyTheme(cur.activeThemeId, nextOv, { persist: true });
  }

  const api = {
    init,
    refresh: refreshFromServer,
    startCrossEndSync,
    stopCrossEndSync,
    pollRemoteTheme,
    list,
    getActive,
    findTheme,
    applyTheme,
    previewTheme,
    cancelPreview,
    isPreviewing,
    importBundle,
    exportTheme,
    exportOfflineDraft,
    deleteTheme,
    toggleColorScheme,
    setMotionMode,
    getRecentThemeIds,
    resolveAssetUrl: resolveThemeAssetUrl,
    getWcag: getThemeWcag,
    compileThemeCss,
    classifyThemeGroup,
    resolveP3rNegativeSpaceColor,
    isNegativeSpacePortraitBackdrop,
    P3R_CHARACTER_IDS,
    P3R_NEGATIVE_SPACE_BG_MAP,
  };

  if (typeof window !== 'undefined') {
    window.asThemeEngine = api;
  }

  return api;
}

export const themeEngine = (typeof window !== 'undefined' && window.asThemeEngine) || createThemeEngine();
export default themeEngine;
