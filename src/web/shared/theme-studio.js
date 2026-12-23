/**
 * AgentSoul v4 Wave 9 — Theme Creation Studio Web Engine (.soultheme v1.1)
 *
 * Pure ES Module with zero build step and zero external dependencies.
 * Visual & Security Hygiene:
 * - ZERO hardcoded hex/rgb/hsl colors or numeric RGB channel arrays (derives defaults from
 *   runtime CSS design tokens or normalized theme contract SSOT in theme-engine.js).
 * - Pure DOM node construction only (no raw HTML string injection; sanitized SVG Blobs).
 * - Zero browser WebStorage secret persistence.
 */

import { normalizeTheme } from './theme-engine.js';

export const STUDIO_SURFACE_STYLES = Object.freeze([
  { id: 'glass', label: '墨曜玻璃', desc: '经典磨砂折射层' },
  { id: 'liquid-glass', label: '光学液璃', desc: '高折射液态浮岛玻璃' },
  { id: 'paper', label: '宣纸手作', desc: '细墨线与纸纹质感' },
  { id: 'chamfer', label: '战术斜切', desc: '45° 精密工业切角' },
  { id: 'bookmark', label: '藏书票签', desc: '侧边书签索引结构' },
  { id: 'double-rim', label: '极光双线', desc: '内缩双细线镜框' },
  { id: 'solid', label: '纯色素面', desc: '低功耗零模糊不透明' },
  { id: 'tactical-hud', label: '战术视窗', desc: '24px 坐标微网格与非对称斜切' },
]);

export const STUDIO_ICON_KINDS = Object.freeze([
  'BrandOrb', 'Galaxy', 'Butterfly', 'VitalPulse', 'SearchEcho',
  'InkLedger', 'PluginCube', 'DualCoreShield', 'FederationMesh',
  'RefreshSync', 'Sparkles', 'Check', 'Warn', 'Error', 'Play',
  'Close', 'ChevronRight', 'Lock', 'Layers', 'Whale', 'ArkShield',
  'EyeDejaVu', 'CommitteeGroup', 'MoonGlass', 'CeladonLeaf',
  'VoiceWave', 'FloatingPet',
]);

export const STUDIO_SCENE_SLOTS = Object.freeze([
  { id: 'home', label: '首页舞台 (home)' },
  { id: 'profile', label: '个人档案 (profile)' },
  { id: 'themePreview', label: '主题预览 (themePreview)' },
  { id: 'avatarBackdrop', label: '角色后景 (avatarBackdrop)' },
  { id: 'avatarFrame', label: '角色框饰 (avatarFrame)' },
  { id: 'zen', label: 'Zen 背景 (zen)' },
]);

export const STUDIO_DENSITIES = Object.freeze([
  { id: 'Wide', label: 'Wide', widthPx: 1440, navMode: 'full', maxNavItems: 7 },
  { id: 'Medium', label: 'Medium', widthPx: 1200, navMode: 'balanced', maxNavItems: 7 },
  { id: 'Compact', label: 'Compact', widthPx: 1024, navMode: 'short', maxNavItems: 7 },
  { id: 'UltraCompact', label: 'UltraCompact', widthPx: 780, navMode: 'icon-overflow', maxNavItems: 5 },
]);

export const FONT_ROLE_ENV_MAP = Object.freeze({
  display: 'AGENT_SOUL_DISPLAY_FONT',
  body: 'AGENT_SOUL_BODY_FONT',
  mono: 'AGENT_SOUL_MONO_FONT',
});

export const ENV_VAR_TO_FONT_ROLE = Object.freeze({
  AGENT_SOUL_DISPLAY_FONT: 'display',
  AGENT_SOUL_BODY_FONT: 'body',
  AGENT_SOUL_MONO_FONT: 'mono',
});

export const ALLOWED_FONT_ENV_VARS = Object.freeze([
  FONT_ROLE_ENV_MAP.display,
  FONT_ROLE_ENV_MAP.body,
  FONT_ROLE_ENV_MAP.mono,
]);

export const FONT_LICENSE_OPTIONS = Object.freeze([
  { id: 'local-hint-only', label: '仅本机环境变量提示（不含字体文件，允许 PR）', commercialAllowed: true, embedsFont: false },
  { id: 'system-only', label: '仅系统默认字体栈（允许 PR）', commercialAllowed: true, embedsFont: false },
  { id: 'OFL-1.1', label: 'SIL Open Font License 1.1（开放商用，允许 PR）', commercialAllowed: true, embedsFont: true },
  { id: 'Apache-2.0', label: 'Apache-2.0 开放字体（开放商用，允许 PR）', commercialAllowed: true, embedsFont: true },
  { id: 'MIT', label: 'MIT 开放字体（开放商用，允许 PR）', commercialAllowed: true, embedsFont: true },
  { id: 'non-commercial', label: '非商用受限字体（仅限本机，阻断社区 PR）', commercialAllowed: false, embedsFont: true },
  { id: 'proprietary', label: '商业闭源 / 禁止再分发字体（仅限本机，阻断社区 PR）', commercialAllowed: false, embedsFont: true },
  { id: 'unknown', label: '未知许可字体（仅限本机，阻断社区 PR）', commercialAllowed: false, embedsFont: true },
]);

export const COMMERCIAL_OPEN_LICENSES = Object.freeze(new Set([
  'OFL-1.1',
  'Apache-2.0',
  'MIT',
  'CC0-1.0',
  'local-hint-only',
  'system-only',
]));

const BUILTIN_PROTECTED_IDS = Object.freeze(new Set([
  'agentsoul-ion',
  'abyssal-biolume',
  'obsidian-prism',
  'spatial-astral-study',
  'neo-celadon-editorial',
  'sunlit-conservatory',
  'astrolabe-lattice',
  'golden-dusk-study',
  'gemini-starcat',
  'p3r-reload',
  'horizon-porcelain',
  'horizon-void',
  'yanqing-obsidian',
  'moonlight-glass',
  'celadon-light',
  'deepseek-whale',
  'kinetic-monolith',
]));

const SVG_ALLOWED_TAGS = Object.freeze(new Set([
  'svg', 'g', 'path', 'rect', 'circle', 'ellipse', 'line', 'polyline', 'polygon',
]));

const SVG_ALLOWED_ATTRS = Object.freeze(new Set([
  'viewbox', 'width', 'height', 'xmlns',
  'fill', 'stroke', 'stroke-width', 'stroke-linecap', 'stroke-linejoin',
  'stroke-miterlimit', 'stroke-dasharray', 'stroke-dashoffset', 'stroke-opacity',
  'fill-opacity', 'fill-rule', 'clip-rule', 'opacity', 'transform',
  'preserveaspectratio', 'color',
  'd', 'cx', 'cy', 'r', 'rx', 'ry', 'x', 'y', 'x1', 'y1', 'x2', 'y2', 'points',
  'id', 'role', 'aria-label', 'aria-hidden', 'focusable',
]));

const MAX_SVG_BYTES = 64 * 1024;
const MAX_SVG_NODES = 256;
const MAX_SVG_DEPTH = 16;
const MAX_SVG_PATH_COMMANDS = 4096;

const STUDIO_STYLE_ID = 'as-theme-studio-v11-styles';

const STUDIO_CHROME_CSS = `
.ts-root {
  display: flex;
  flex-direction: column;
  gap: 16px;
  color: var(--text-primary);
  font-family: var(--font-sans);
}
.ts-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  padding: 14px 16px;
  border-radius: var(--radius-md);
  background: var(--bg-surface-strong);
  border: 1px solid var(--border-glow);
}
.ts-header-title {
  margin: 0;
  font-size: 16px;
  font-weight: 680;
  color: var(--text-primary);
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.ts-header-sub {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--text-secondary);
}
.ts-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.ts-dropzone {
  padding: 14px 16px;
  border-radius: var(--radius-md);
  border: 1.5px dashed var(--border-glow);
  background: var(--bg-hover);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  cursor: pointer;
  transition: background 150ms var(--ease-out), border-color 150ms var(--ease-out);
}
.ts-dropzone.is-over {
  background: var(--bg-active);
  border-color: var(--accent-ice);
}
.ts-drop-title {
  font-size: 13px;
  font-weight: 600;
  color: var(--text-primary);
}
.ts-drop-sub {
  font-size: 11.5px;
  color: var(--text-muted);
  margin-top: 3px;
}
.ts-workspace {
  display: grid;
  grid-template-columns: minmax(320px, 1.08fr) minmax(320px, 1.12fr) minmax(260px, 0.8fr);
  gap: 14px;
  align-items: start;
}
.ts-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 14px 15px;
  border-radius: var(--radius-md);
  background: var(--bg-surface);
  border: 1px solid var(--border-subtle);
}
.ts-slot-tabs {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
.ts-slot-btn {
  padding: 5px 10px;
  border-radius: var(--radius-pill);
  border: 1px solid var(--border-subtle);
  background: var(--bg-elevated);
  color: var(--text-secondary);
  font-size: 12px;
  cursor: pointer;
}
.ts-slot-btn.active {
  background: var(--bg-active);
  border-color: var(--accent-ice);
  color: var(--text-primary);
  font-weight: 600;
}
.ts-field-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}
.ts-field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}
.ts-field.is-full {
  grid-column: 1 / -1;
}
.ts-label {
  font-size: 11.5px;
  font-weight: 600;
  color: var(--text-secondary);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}
.ts-val {
  font-family: var(--font-mono);
  font-size: 11.5px;
  color: var(--accent-ice);
}
.ts-color-ctrl {
  display: flex;
  align-items: center;
  gap: 6px;
}
.ts-color-swatch-input {
  width: 30px;
  height: 28px;
  padding: 0;
  border: 1px solid var(--border-default);
  border-radius: 6px;
  background: transparent;
  cursor: pointer;
  flex: none;
}
.ts-surface-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(92px, 1fr));
  gap: 6px;
}
.ts-surface-btn {
  padding: 7px 6px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-elevated);
  color: var(--text-secondary);
  font-size: 11.5px;
  text-align: center;
  cursor: pointer;
}
.ts-surface-btn.active {
  background: var(--bg-active);
  border-color: var(--accent-ice);
  color: var(--text-primary);
  font-weight: 600;
}
.ts-preview-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}
.ts-density-bar {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
}
.ts-density-btn {
  padding: 4px 9px;
  border-radius: var(--radius-pill);
  border: 1px solid var(--border-subtle);
  background: var(--bg-elevated);
  color: var(--text-secondary);
  font-family: var(--font-mono);
  font-size: 11.5px;
  cursor: pointer;
}
.ts-density-btn.active {
  background: var(--bg-active);
  border-color: var(--accent-ice);
  color: var(--text-primary);
}
.ts-preview-stage {
  border-radius: var(--radius-md);
  border: 1px solid var(--border-default);
  padding: 12px;
  display: flex;
  flex-direction: column;
  gap: 10px;
  overflow: hidden;
  transition: max-width 180ms var(--ease-out);
}
.ts-preview-stage.is-reduced {
  transition: none;
}
.ts-preview-topbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 10px;
  border-radius: var(--radius-sm);
  border-style: solid;
  overflow: hidden;
}
.ts-preview-nav {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: nowrap;
  overflow: hidden;
}
.ts-preview-nav-item {
  font-size: 11.5px;
  padding: 2px 7px;
  border-radius: var(--radius-pill);
  border: 1px solid var(--border-subtle);
  white-space: nowrap;
}
.ts-preview-card {
  padding: 12px;
  border-style: solid;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.ts-preview-scene-box {
  position: relative;
  width: 100%;
  aspect-ratio: 16 / 9;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  overflow: hidden;
}
.ts-preview-scene-art {
  position: absolute;
  border: 1.5px dashed var(--accent-ice);
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: flex-start;
  padding: 6px;
  box-sizing: border-box;
  font-family: var(--font-mono);
  font-size: 11.5px;
}
.ts-preview-head-safe {
  width: 70%;
  height: 44%;
  border: 1px solid var(--status-ok);
  border-radius: 4px;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 11.5px;
}
.ts-meter-card {
  padding: 10px 11px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-elevated);
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.ts-meter-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: 12px;
}
.ts-badge {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: var(--radius-pill);
  font-family: var(--font-mono);
  font-size: 11.5px;
  font-weight: 600;
  border: 1px solid var(--border-default);
  background: var(--bg-surface);
  color: var(--text-secondary);
}
.ts-badge.ok {
  color: var(--status-ok);
  background: var(--status-ok-bg);
  border-color: var(--status-ok-border);
}
.ts-badge.warn {
  color: var(--status-warn);
  background: var(--status-warn-bg);
  border-color: var(--status-warn-border);
}
.ts-badge.bad {
  color: var(--status-bad);
  background: var(--status-bad-bg);
  border-color: var(--status-bad-border);
}
.ts-finding-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: 0;
  padding: 0;
  list-style: none;
}
.ts-finding-item {
  padding: 7px 9px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-input);
  font-size: 11.5px;
  line-height: 1.45;
  color: var(--text-secondary);
}
.ts-finding-item.blocker {
  border-color: var(--status-bad-border);
  background: var(--status-bad-bg);
  color: var(--text-primary);
}
.ts-finding-item.warning {
  border-color: var(--status-warn-border);
  background: var(--status-warn-bg);
  color: var(--text-primary);
}
.ts-svg-preview-box {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 10px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-input);
}
.ts-svg-preview-img {
  width: 28px;
  height: 28px;
  object-fit: contain;
  flex: none;
}
.ts-status-bar {
  padding: 9px 12px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-elevated);
  font-size: 12px;
  color: var(--text-secondary);
}
.ts-status-bar.ok {
  border-color: var(--status-ok-border);
  background: var(--status-ok-bg);
  color: var(--text-primary);
}
.ts-status-bar.bad {
  border-color: var(--status-bad-border);
  background: var(--status-bad-bg);
  color: var(--text-primary);
}
@media (max-width: 1180px) {
  .ts-workspace {
    grid-template-columns: 1fr;
  }
}
`;

// ── Pure Color & WCAG Contrast Math (Parity with Core theme-audit.mjs) ──────

export function parseColorToRgba(input) {
  if (typeof input !== 'string') return null;
  const s = input.trim();
  if (!s) return null;

  const hexMatch = /^#([0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.exec(s);
  if (hexMatch) {
    const raw = hexMatch[1];
    if (raw.length === 3 || raw.length === 4) {
      const r = parseInt(raw[0] + raw[0], 16);
      const g = parseInt(raw[1] + raw[1], 16);
      const b = parseInt(raw[2] + raw[2], 16);
      const a = raw.length === 4 ? parseInt(raw[3] + raw[3], 16) / 255 : 1;
      return { r, g, b, a };
    }
    const r = parseInt(raw.slice(0, 2), 16);
    const g = parseInt(raw.slice(2, 4), 16);
    const b = parseInt(raw.slice(4, 6), 16);
    const a = raw.length === 8 ? parseInt(raw.slice(6, 8), 16) / 255 : 1;
    return { r, g, b, a };
  }

  const fnMatch = /^rgba?\s*\(\s*([^)]+)\)$/i.exec(s);
  if (fnMatch) {
    const parts = fnMatch[1].split(/[,\s/]+/).filter(Boolean);
    if (parts.length < 3 || parts.length > 4) return null;
    const nums = parts.map((p) => Number(p));
    if (nums.some((n) => !Number.isFinite(n))) return null;
    const [r, g, b] = nums;
    const a = parts.length === 4 ? nums[3] : 1;
    if (r < 0 || r > 255 || g < 0 || g > 255 || b < 0 || b > 255 || a < 0 || a > 1) {
      return null;
    }
    return { r, g, b, a };
  }

  return null;
}

function rgbaToHex(c) {
  const to2 = (n) => Math.max(0, Math.min(255, Math.round(n))).toString(16).padStart(2, '0').toUpperCase();
  return `#${to2(c.r)}${to2(c.g)}${to2(c.b)}`;
}

function compositeOver(fg, bg) {
  const a = Math.max(0, Math.min(1, fg.a));
  if (a >= 0.999) return { r: fg.r, g: fg.g, b: fg.b, a: 1 };
  const inv = 1 - a;
  return {
    r: fg.r * a + bg.r * inv,
    g: fg.g * a + bg.g * inv,
    b: fg.b * a + bg.b * inv,
    a: 1,
  };
}

// P1-22: Exact IEC 61966-2-1 sRGB threshold 0.04045 matching Core theme-audit.mjs
function channelToLinear(c8) {
  const v = Math.max(0, Math.min(1, c8 / 255));
  return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
}

function relativeLuminance(c) {
  return 0.2126 * channelToLinear(c.r) + 0.7152 * channelToLinear(c.g) + 0.0722 * channelToLinear(c.b);
}

function fallbackCanvasRgba(isLight = false) {
  const contract = normalizeTheme({ colorScheme: isLight ? 'light' : 'dark' });
  const parsed = parseColorToRgba(contract.palette && contract.palette.surface && contract.palette.surface.canvas);
  return parsed || { r: 0, g: 0, b: 0, a: 1 };
}

/**
 * Compute exact unrounded WCAG 2.1 contrast ratio between foreground and background colors.
 * Handles alpha compositing of translucent foreground/card over an optional base backdrop color.
 */
export function computeContrastRatio(fgInput, bgInput, baseBackdropInput = null) {
  const fgRaw = parseColorToRgba(fgInput);
  const bgRaw = parseColorToRgba(bgInput);
  if (!fgRaw || !bgRaw) return 0;

  let bgOpaque = bgRaw;
  if (bgOpaque.a < 0.999) {
    const base = parseColorToRgba(baseBackdropInput) || fallbackCanvasRgba(false);
    bgOpaque = compositeOver(bgRaw, base);
  }
  const fgOpaque = compositeOver(fgRaw, bgOpaque);

  const l1 = relativeLuminance(fgOpaque);
  const l2 = relativeLuminance(bgOpaque);
  const lighter = Math.max(l1, l2);
  const darker = Math.min(l1, l2);
  return (lighter + 0.05) / (darker + 0.05);
}

/**
 * Derive an accessible default border color with >= 1.65:1 contrast against both canvas and card
 * strictly from the normalized theme contract palette (zero hardcoded color arrays).
 */
function ensureAccessibleBorderHex(candidateHex, canvasHex, cardHex, textHex) {
  const minCurrent = Math.min(
    computeContrastRatio(candidateHex, canvasHex, canvasHex),
    computeContrastRatio(candidateHex, cardHex, canvasHex)
  );
  if (minCurrent >= 1.75 && /^#[0-9a-f]{6}$/i.test(String(candidateHex || ''))) {
    return candidateHex;
  }
  const card = parseColorToRgba(cardHex) || fallbackCanvasRgba(false);
  const ink = parseColorToRgba(textHex) || fallbackCanvasRgba(true);
  for (let t = 0.25; t <= 0.85; t += 0.08) {
    const mixed = {
      r: card.r + (ink.r - card.r) * t,
      g: card.g + (ink.g - card.g) * t,
      b: card.b + (ink.b - card.b) * t,
      a: 1,
    };
    const hex = rgbaToHex(mixed);
    const r1 = computeContrastRatio(hex, canvasHex, canvasHex);
    const r2 = computeContrastRatio(hex, cardHex, canvasHex);
    if (r1 >= 1.85 && r2 >= 1.85) return hex;
  }
  return rgbaToHex(ink);
}

function readContractPaletteDefaults(baseTheme = null, doc = null) {
  const isLight = Boolean(
    baseTheme &&
      (baseTheme.colorScheme === 'light' || (baseTheme.meta && baseTheme.meta.colorScheme === 'light'))
  );
  const contract = normalizeTheme(baseTheme || { colorScheme: isLight ? 'light' : 'dark' });
  const p = contract.palette || {};
  const surf = p.surface || {};
  const txt = p.text || {};
  const acc = p.accent || {};
  const brd = p.border || {};

  // Optionally inspect live CSS design tokens from documentElement when available and no explicit baseTheme was supplied
  let cs = null;
  if (!baseTheme && doc && doc.documentElement && typeof globalThis.getComputedStyle === 'function') {
    try {
      cs = globalThis.getComputedStyle(doc.documentElement);
    } catch {
      cs = null;
    }
  }
  const cssToken = (varName) => {
    if (!cs || typeof cs.getPropertyValue !== 'function') return '';
    const v = cs.getPropertyValue(varName).trim();
    return parseColorToRgba(v) ? v : '';
  };

  const toOpaqueHex = (raw, fallbackRaw, baseHex) => {
    const c = parseColorToRgba(raw) || parseColorToRgba(fallbackRaw) || fallbackCanvasRgba(isLight);
    if (c.a < 0.999) {
      const base = parseColorToRgba(baseHex) || fallbackCanvasRgba(isLight);
      return rgbaToHex(compositeOver(c, base));
    }
    return rgbaToHex(c);
  };

  const canvas = toOpaqueHex(cssToken('--bg-canvas') || surf.canvas || surf.void, surf.canvas, null);
  const card = toOpaqueHex(cssToken('--bg-surface-strong') || surf.card || surf.surfaceStrong || surf.surface, surf.card || surf.canvas, canvas);
  const textPrimary = toOpaqueHex(cssToken('--text-primary') || txt.primary, txt.primary, card);
  const textSecondary = toOpaqueHex(cssToken('--text-secondary') || txt.secondary || txt.muted, txt.secondary, card);
  const accentPrimary = toOpaqueHex(cssToken('--accent-ice') || acc.primary, acc.primary, card);
  const accentSecondary = toOpaqueHex(cssToken('--accent-violet') || acc.secondary || acc.highlight, acc.secondary, card);
  const rawBorder = toOpaqueHex(cssToken('--border-default') || brd.default || brd.subtle, brd.default || textSecondary, card);
  const borderDefault = ensureAccessibleBorderHex(rawBorder, canvas, card, textPrimary);

  return {
    isLight,
    contract,
    tokens: {
      canvas,
      card,
      textPrimary,
      textSecondary,
      accentPrimary,
      accentSecondary,
      borderDefault,
    },
  };
}

function chooseButtonForeground(accentBgHex, darkThemeText, lightThemeText) {
  const cLight = computeContrastRatio(lightThemeText, accentBgHex);
  const cDark = computeContrastRatio(darkThemeText, accentBgHex);
  return cLight >= cDark ? lightThemeText : darkThemeText;
}

function getEndpointInkPair() {
  const darkBase = normalizeTheme({ colorScheme: 'dark' });
  const lightBase = normalizeTheme({ colorScheme: 'light' });
  const lightInk = (darkBase.palette && darkBase.palette.text && darkBase.palette.text.primary) || '';
  const darkInk = (lightBase.palette && lightBase.palette.text && lightBase.palette.text.primary) || '';
  return { darkInk, lightInk };
}

// ── Strict RFC 8259 JSON Parser Rejecting Duplicate Keys (P1-05) ────────────

export function parseJsonRejectDuplicateKeys(rawText) {
  if (typeof rawText !== 'string') {
    const err = new SyntaxError('JSON input must be a string');
    err.code = 'INVALID_JSON';
    throw err;
  }
  const src = rawText.charCodeAt(0) === 0xfeff ? rawText.slice(1) : rawText;
  let i = 0;
  const len = src.length;

  function skipWs() {
    while (i < len) {
      const c = src.charCodeAt(i);
      if (c === 32 || c === 9 || c === 10 || c === 13) i += 1;
      else break;
    }
  }

  function parseString() {
    if (src.charCodeAt(i) !== 34) throw new SyntaxError(`Expected '"' at position ${i}`);
    const start = i;
    i += 1;
    while (i < len) {
      const ch = src.charCodeAt(i);
      if (ch === 34) {
        i += 1;
        return JSON.parse(src.slice(start, i));
      }
      if (ch === 92) {
        i += 2;
        continue;
      }
      if (ch < 32) {
        throw new SyntaxError(`Unescaped control character in string at position ${i}`);
      }
      i += 1;
    }
    throw new SyntaxError('Unterminated JSON string');
  }

  function parseNumber() {
    const start = i;
    if (src.charCodeAt(i) === 45) i += 1;
    if (src.charCodeAt(i) === 48) {
      i += 1;
    } else if (src.charCodeAt(i) >= 49 && src.charCodeAt(i) <= 57) {
      while (i < len && src.charCodeAt(i) >= 48 && src.charCodeAt(i) <= 57) i += 1;
    } else {
      throw new SyntaxError(`Invalid number at position ${start}`);
    }
    if (src.charCodeAt(i) === 46) {
      i += 1;
      if (i >= len || src.charCodeAt(i) < 48 || src.charCodeAt(i) > 57) {
        throw new SyntaxError(`Invalid fraction in number at position ${i}`);
      }
      while (i < len && src.charCodeAt(i) >= 48 && src.charCodeAt(i) <= 57) i += 1;
    }
    if (src.charCodeAt(i) === 101 || src.charCodeAt(i) === 69) {
      i += 1;
      if (src.charCodeAt(i) === 43 || src.charCodeAt(i) === 45) i += 1;
      if (i >= len || src.charCodeAt(i) < 48 || src.charCodeAt(i) > 57) {
        throw new SyntaxError(`Invalid exponent in number at position ${i}`);
      }
      while (i < len && src.charCodeAt(i) >= 48 && src.charCodeAt(i) <= 57) i += 1;
    }
    const raw = src.slice(start, i);
    const num = Number(raw);
    if (!Number.isFinite(num)) throw new SyntaxError(`Invalid number ${raw}`);
    return num;
  }

  function parseArray(pathPrefix, depth) {
    if (depth > 64) throw new SyntaxError('JSON nesting depth limit exceeded');
    i += 1;
    skipWs();
    const arr = [];
    if (src.charCodeAt(i) === 93) {
      i += 1;
      return arr;
    }
    let idx = 0;
    while (i < len) {
      skipWs();
      arr.push(parseValue(`${pathPrefix}/${idx}`, depth + 1));
      idx += 1;
      skipWs();
      const ch = src.charCodeAt(i);
      if (ch === 44) {
        i += 1;
        continue;
      }
      if (ch === 93) {
        i += 1;
        return arr;
      }
      throw new SyntaxError(`Expected ',' or ']' in array at position ${i}`);
    }
    throw new SyntaxError('Unterminated JSON array');
  }

  function parseObject(pathPrefix, depth) {
    if (depth > 64) throw new SyntaxError('JSON nesting depth limit exceeded');
    i += 1;
    skipWs();
    const obj = {};
    const seen = new Set();
    if (src.charCodeAt(i) === 125) {
      i += 1;
      return obj;
    }
    while (i < len) {
      skipWs();
      const key = parseString();
      if (seen.has(key)) {
        const dupPath = `${pathPrefix}/${key}`;
        const err = new SyntaxError(`检测到重复 JSON 键 "${key}" (${dupPath})`);
        err.code = 'DUPLICATE_JSON_KEY';
        err.duplicateKey = key;
        err.jsonPath = dupPath;
        throw err;
      }
      seen.add(key);
      skipWs();
      if (src.charCodeAt(i) !== 58) {
        throw new SyntaxError(`Expected ':' after key "${key}" at position ${i}`);
      }
      i += 1;
      skipWs();
      const val = parseValue(`${pathPrefix}/${key}`, depth + 1);
      Object.defineProperty(obj, key, {
        value: val,
        enumerable: true,
        writable: true,
        configurable: true,
      });
      skipWs();
      const ch = src.charCodeAt(i);
      if (ch === 44) {
        i += 1;
        continue;
      }
      if (ch === 125) {
        i += 1;
        return obj;
      }
      throw new SyntaxError(`Expected ',' or '}' in object at position ${i}`);
    }
    throw new SyntaxError('Unterminated JSON object');
  }

  function parseValue(pathPrefix, depth) {
    skipWs();
    if (i >= len) throw new SyntaxError('Unexpected end of JSON input');
    const ch = src.charCodeAt(i);
    if (ch === 123) return parseObject(pathPrefix, depth);
    if (ch === 91) return parseArray(pathPrefix, depth);
    if (ch === 34) return parseString();
    if (ch === 116 && src.slice(i, i + 4) === 'true') { i += 4; return true; }
    if (ch === 102 && src.slice(i, i + 5) === 'false') { i += 5; return false; }
    if (ch === 110 && src.slice(i, i + 4) === 'null') { i += 4; return null; }
    if (ch === 45 || (ch >= 48 && ch <= 57)) return parseNumber();
    throw new SyntaxError(`Unexpected token '${src[i]}' at position ${i}`);
  }

  const value = parseValue('', 0);
  skipWs();
  if (i !== len) {
    throw new SyntaxError(`Unexpected trailing character '${src[i]}' at position ${i}`);
  }
  return value;
}

// ── Strict UTF-8 Base64 Data URI Codec for SVG Assets (P1-02) ───────────────

export function encodeSvgToBase64DataUri(svgXml) {
  const str = String(svgXml || '');
  let b64;
  if (typeof Buffer !== 'undefined') {
    b64 = Buffer.from(str, 'utf8').toString('base64');
  } else if (typeof btoa === 'function' && typeof TextEncoder !== 'undefined') {
    const bytes = new TextEncoder().encode(str);
    let bin = '';
    for (let i = 0; i < bytes.length; i += 1) bin += String.fromCharCode(bytes[i]);
    b64 = btoa(bin);
  } else {
    throw new Error('Base64 encoder unavailable');
  }
  return `data:image/svg+xml;base64,${b64}`;
}

export function decodeSvgAssetValue(rawOrDataUri) {
  if (typeof rawOrDataUri !== 'string') return '';
  const trimmed = rawOrDataUri.trim();
  if (!trimmed) return '';
  if (trimmed.startsWith('<')) return trimmed;
  const m = /^data:image\/svg\+xml(?:;charset=[^;,]+)?;base64,([A-Za-z0-9+/=]+)$/i.exec(trimmed);
  if (!m) return '';
  try {
    if (typeof Buffer !== 'undefined') {
      return Buffer.from(m[1], 'base64').toString('utf8');
    }
    if (typeof atob === 'function' && typeof TextDecoder !== 'undefined') {
      const bin = atob(m[1]);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i += 1) bytes[i] = bin.charCodeAt(i);
      return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
    }
  } catch {
    return '';
  }
  return '';
}

// ── Strict Single-Root Balanced SVG Static Subset Sanitizer & Reserializer (P1-11) ──

function validateViewBoxValue(val) {
  const parts = String(val || '').trim().split(/[\s,]+/).filter(Boolean).map(Number);
  if (parts.length !== 4 || parts.some((n) => !Number.isFinite(n))) return false;
  return parts[2] >= 1 && parts[2] <= 4096 && parts[3] >= 1 && parts[3] <= 4096;
}

function parsePositiveSvgDim(val) {
  const raw = String(val || '').trim();
  // P1-11: Strict decimal + lowercase `px` parity with Core & Rust (`24`, `24px`, `24.5`, `24.5px`; rejects `24PX`, `2.4e1`)
  if (!/^\d+(?:\.\d+)?(?:px)?$/.test(raw)) return null;
  const s = raw.endsWith('px') ? raw.slice(0, -2) : raw;
  const n = Number(s);
  return Number.isFinite(n) && n >= 1 && n <= 4096 ? n : null;
}

function isSafeSvgTransform(val) {
  let rest = String(val || '').trim();
  if (!rest) return true;
  const fnRe = /^(translate|scale|rotate|matrix|skewX|skewY)\(\s*([0-9eE.+\-,\s]+)\s*\)[\s,]*/;
  while (rest.length > 0) {
    const m = fnRe.exec(rest);
    if (!m) return false;
    rest = rest.slice(m[0].length);
  }
  return true;
}

function countPathCommands(d) {
  const matches = String(d || '').match(/[MmLlHhVvCcSsQqTtAaZz]/g);
  return matches ? matches.length : 0;
}

function escapeXmlAttr(str) {
  return String(str)
    .replace(/&/g, '&amp;')
    .replace(/"/g, '&quot;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;');
}

function serializeSvgAst(node) {
  const attrParts = Object.keys(node.attrs)
    .sort()
    .map((k) => `${k}="${escapeXmlAttr(node.attrs[k])}"`);
  const open = attrParts.length ? `<${node.tag} ${attrParts.join(' ')}` : `<${node.tag}`;
  if (!node.children.length) return `${open}/>`;
  return `${open}>${node.children.map(serializeSvgAst).join('')}</${node.tag}>`;
}

function findTagCloseIndex(str, start) {
  let quote = '';
  for (let i = start; i < str.length; i += 1) {
    const ch = str[i];
    if (quote) {
      if (ch === quote) quote = '';
    } else if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (ch === '>') {
      return i;
    }
  }
  return -1;
}

export function sanitizeSvgMarkup(rawSvg) {
  if (typeof rawSvg !== 'string') {
    return { ok: false, sanitized: '', reason: 'SVG 内容必须为字符串' };
  }
  const trimmed = rawSvg.trim();
  if (!trimmed) {
    return { ok: false, sanitized: '', reason: 'SVG 内容为空' };
  }
  const byteLen = typeof TextEncoder !== 'undefined'
    ? new TextEncoder().encode(trimmed).length
    : trimmed.length;
  if (byteLen > MAX_SVG_BYTES) {
    return { ok: false, sanitized: '', reason: `SVG 超出 64 KiB 上限 (${byteLen} B)` };
  }

  const forbiddenPatterns = [
    { re: /<!doctype/i, msg: '禁止 DOCTYPE 声明' },
    { re: /<!entity/i, msg: '禁止外部 XML 实体' },
    { re: /<!\[cdata\[/i, msg: '禁止 CDATA 段' },
    { re: /<\s*script\b/i, msg: '禁止 <script> 标签' },
    { re: /<\s*foreignObject\b/i, msg: '禁止 <foreignObject> 标签' },
    { re: /<\s*image\b/i, msg: '禁止 <image> 标签' },
    { re: /<\s*style\b/i, msg: '禁止内联 <style> 标签' },
    { re: /<\s*animate[a-z0-9_-]*\b/i, msg: '禁止 SVG 动画标签' },
    { re: /javascript\s*:/i, msg: '禁止 javascript: 协议' },
    { re: /vbscript\s*:/i, msg: '禁止 vbscript: 协议' },
  ];
  for (const rule of forbiddenPatterns) {
    if (rule.re.test(trimmed)) {
      return { ok: false, sanitized: '', reason: rule.msg };
    }
  }

  const stack = [];
  let root = null;
  let nodeCount = 0;
  let totalPathCommands = 0;
  let idx = 0;

  while (idx < trimmed.length) {
    while (idx < trimmed.length && /\s/.test(trimmed[idx])) idx += 1;
    if (idx >= trimmed.length) break;
    if (trimmed[idx] !== '<') {
      return { ok: false, sanitized: '', reason: '静态图标 SVG 不允许任意文本节点' };
    }
    if (trimmed.startsWith('<!--', idx)) {
      const end = trimmed.indexOf('-->', idx + 4);
      if (end < 0) return { ok: false, sanitized: '', reason: 'SVG 注释未闭合' };
      idx = end + 3;
      continue;
    }
    if (trimmed.startsWith('<?xml', idx)) {
      const end = trimmed.indexOf('?>', idx + 5);
      if (end < 0) return { ok: false, sanitized: '', reason: 'XML 声明未闭合' };
      idx = end + 2;
      continue;
    }
    if (trimmed.startsWith('<?', idx) || trimmed.startsWith('<!', idx)) {
      return { ok: false, sanitized: '', reason: '禁止 XML 处理指令或特殊声明' };
    }

    const closeGt = findTagCloseIndex(trimmed, idx + 1);
    if (closeGt < 0) return { ok: false, sanitized: '', reason: 'SVG 标签未闭合' };
    const inside = trimmed.slice(idx + 1, closeGt).trim();
    idx = closeGt + 1;
    if (!inside) return { ok: false, sanitized: '', reason: '检测到空标签' };

    if (inside.startsWith('/')) {
      const closeTag = inside.slice(1).trim().toLowerCase();
      const top = stack.pop();
      if (!top || top.tag !== closeTag) {
        return { ok: false, sanitized: '', reason: `SVG 闭合标签 </${closeTag}> 不匹配` };
      }
      if (stack.length > 0) {
        stack[stack.length - 1].children.push(top);
      } else {
        if (root) return { ok: false, sanitized: '', reason: 'SVG 必须为单根元素' };
        root = top;
      }
      continue;
    }

    if (root && stack.length === 0) {
      return { ok: false, sanitized: '', reason: 'SVG 必须为单根元素，禁止根外附加元素' };
    }

    const selfClosing = inside.endsWith('/');
    const body = selfClosing ? inside.slice(0, -1).trim() : inside;
    const spIdx = body.search(/\s/);
    const tagName = (spIdx < 0 ? body : body.slice(0, spIdx)).toLowerCase();
    const attrStr = spIdx < 0 ? '' : body.slice(spIdx + 1).trim();

    if (!SVG_ALLOWED_TAGS.has(tagName)) {
      return { ok: false, sanitized: '', reason: `不允许的 SVG 元素 <${tagName}>` };
    }
    if (stack.length === 0 && !root && tagName !== 'svg') {
      return { ok: false, sanitized: '', reason: 'SVG 根元素必须为 <svg>' };
    }

    nodeCount += 1;
    if (nodeCount > MAX_SVG_NODES) {
      return { ok: false, sanitized: '', reason: `SVG 节点数超过上限 (${MAX_SVG_NODES})` };
    }
    if (stack.length + 1 > MAX_SVG_DEPTH) {
      return { ok: false, sanitized: '', reason: `SVG 嵌套深度超过上限 (${MAX_SVG_DEPTH})` };
    }

    // Parse & strictly validate attributes
    const attrs = {};
    const seenAttrs = new Set();
    let ai = 0;
    while (ai < attrStr.length) {
      while (ai < attrStr.length && /\s/.test(attrStr[ai])) ai += 1;
      if (ai >= attrStr.length) break;
      const ns = ai;
      while (ai < attrStr.length && !/[\s=]/.test(attrStr[ai])) ai += 1;
      const rawName = attrStr.slice(ns, ai);
      const lowerName = rawName.toLowerCase();
      if (!lowerName) return { ok: false, sanitized: '', reason: 'SVG 属性名无效' };
      if (/^on[a-z]/i.test(lowerName) || lowerName === 'href' || lowerName === 'xlink:href') {
        return { ok: false, sanitized: '', reason: `禁止危险 SVG 属性 ${lowerName}` };
      }
      if (!SVG_ALLOWED_ATTRS.has(lowerName)) {
        return { ok: false, sanitized: '', reason: `不在白名单内的 SVG 属性 ${lowerName}` };
      }
      if (seenAttrs.has(lowerName)) {
        return { ok: false, sanitized: '', reason: `禁止重复 SVG 属性 ${lowerName}` };
      }
      seenAttrs.add(lowerName);

      while (ai < attrStr.length && /\s/.test(attrStr[ai])) ai += 1;
      if (attrStr[ai] !== '=') return { ok: false, sanitized: '', reason: `SVG 属性 ${lowerName} 缺少等号` };
      ai += 1;
      while (ai < attrStr.length && /\s/.test(attrStr[ai])) ai += 1;
      const quote = attrStr[ai];
      if (quote !== '"' && quote !== "'") {
        return { ok: false, sanitized: '', reason: `SVG 属性 ${lowerName} 值必须使用引号` };
      }
      ai += 1;
      const vs = ai;
      while (ai < attrStr.length && attrStr[ai] !== quote) ai += 1;
      if (ai >= attrStr.length) return { ok: false, sanitized: '', reason: `SVG 属性 ${lowerName} 引号未闭合` };
      const val = attrStr.slice(vs, ai).trim();
      ai += 1;

      const valLower = val.toLowerCase();
      if (
        valLower.includes('url(') ||
        valLower.includes('javascript:') ||
        valLower.includes('expression(') ||
        valLower.includes('data:') ||
        (valLower.includes('http://') && lowerName !== 'xmlns') ||
        valLower.includes('https://')
      ) {
        return { ok: false, sanitized: '', reason: `SVG 属性 ${lowerName} 包含不安全引用` };
      }
      if (lowerName === 'xmlns' && val !== 'http://www.w3.org/2000/svg') {
        return { ok: false, sanitized: '', reason: 'SVG xmlns 必须为 http://www.w3.org/2000/svg' };
      }
      if (lowerName === 'viewbox' && !validateViewBoxValue(val)) {
        return { ok: false, sanitized: '', reason: 'SVG viewBox 宽高必须在 1..4096 之间' };
      }
      if (lowerName === 'transform' && !isSafeSvgTransform(val)) {
        return { ok: false, sanitized: '', reason: 'SVG transform 包含不受支持的函数' };
      }
      if (lowerName === 'd' && tagName === 'path') {
        totalPathCommands += countPathCommands(val);
        if (totalPathCommands > MAX_SVG_PATH_COMMANDS) {
          return { ok: false, sanitized: '', reason: `SVG 路径命令总数超过上限 (${MAX_SVG_PATH_COMMANDS})` };
        }
      }

      const canonicalKey = lowerName === 'viewbox'
        ? 'viewBox'
        : (lowerName === 'preserveaspectratio' ? 'preserveAspectRatio' : lowerName);
      attrs[canonicalKey] = val;
    }

    const node = { tag: tagName, attrs, children: [] };
    if (selfClosing) {
      if (stack.length > 0) {
        stack[stack.length - 1].children.push(node);
      } else {
        if (root) return { ok: false, sanitized: '', reason: 'SVG 必须为单根元素' };
        root = node;
      }
    } else {
      stack.push(node);
    }
  }

  if (stack.length !== 0 || !root || root.tag !== 'svg') {
    return { ok: false, sanitized: '', reason: 'SVG 结构不完整或未正确闭合' };
  }

  if (!root.attrs.xmlns) {
    root.attrs.xmlns = 'http://www.w3.org/2000/svg';
  }
  if (!root.attrs.viewBox) {
    const w = parsePositiveSvgDim(root.attrs.width);
    const h = parsePositiveSvgDim(root.attrs.height);
    if (w && h) {
      root.attrs.viewBox = `0 0 ${w} ${h}`;
    } else {
      return { ok: false, sanitized: '', reason: 'SVG 缺少合法 viewBox（范围 1..4096）' };
    }
  }

  return { ok: true, sanitized: serializeSvgAst(root), reason: '' };
}

// ── Portrait Negative-Space Framing Math (Exact Parity with Rust v1.1 P1-20) ──

function clamp01(v, fallback = 0.5) {
  const n = Number(v);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(0, Math.min(1, n));
}

function clampProtectedRect(raw) {
  let x = clamp01(raw && raw.x, 0.22);
  let y = clamp01(raw && raw.y, 0.02);
  const rawW = Number(raw && (raw.width ?? raw.w));
  const rawH = Number(raw && (raw.height ?? raw.h));
  const w = Number.isFinite(rawW) ? Math.max(0.01, Math.min(1, rawW)) : 0.56;
  const h = Number.isFinite(rawH) ? Math.max(0.01, Math.min(1, rawH)) : 0.44;
  if (x + w > 1) x = Math.max(0, 1 - w);
  if (y + h > 1) y = Math.max(0, 1 - h);
  return {
    x,
    y,
    width: Math.min(w, Math.max(0, 1 - x)),
    height: Math.min(h, Math.max(0, 1 - y)),
  };
}

/**
 * Pure framing calculation for portrait / negative-space scene slots.
 * Matches Rust `compute_scene_slot_rect_with_anchor` identically:
 * 1920x1080 + 2:3 portrait (1000x1500) + anchor.x=0.72 => drawRect.x === 1022.4.
 */
export function computeNegativeSpaceFraming(viewport, imageSize, opts = {}) {
  const vw = Math.max(1, Number(viewport && viewport.width) || 1);
  const vh = Math.max(1, Number(viewport && viewport.height) || 1);
  const iw = Math.max(1, Number(imageSize && imageSize.width) || 1);
  const ih = Math.max(1, Number(imageSize && imageSize.height) || 1);

  const requestedFit = opts.fit === 'contain' || opts.fit === 'cover' || opts.fit === 'safe-cover'
    ? opts.fit
    : 'safe-cover';
  const fp = Array.isArray(opts.focalPoint)
    ? { x: opts.focalPoint[0], y: opts.focalPoint[1] }
    : (opts.focalPoint || {});
  const an = Array.isArray(opts.anchor)
    ? { x: opts.anchor[0], y: opts.anchor[1] }
    : (opts.anchor || {});

  const focalX = clamp01(fp.x, 0.5);
  const focalY = clamp01(fp.y, 0.22);
  const anchorX = clamp01(an.x, 0.5);
  const anchorY = clamp01(an.y, 0.5);

  const fallbackFill = rgbaToHex(fallbackCanvasRgba(false));
  const fillColor = typeof opts.negativeSpaceFill === 'string' && parseColorToRgba(opts.negativeSpaceFill)
    ? opts.negativeSpaceFill
    : fallbackFill;

  const prot = clampProtectedRect(opts.protectedRect || opts.protectedRegion || { x: 0.22, y: 0.02, width: 0.56, height: 0.44 });
  const protRight = Math.min(1, prot.x + prot.width);
  const protBottom = Math.min(1, prot.y + prot.height);

  const containScale = Math.min(vw / iw, vh / ih);
  const coverScale = Math.max(vw / iw, vh / ih);

  const buildContain = () => {
    const drawW = Math.min(vw, iw * containScale);
    const drawH = Math.min(vh, ih * containScale);
    const x = Math.max(0, Math.min(vw - drawW, vw * anchorX - drawW * 0.5));
    const y = Math.max(0, Math.min(vh - drawH, vh * anchorY - drawH * 0.5));
    return {
      resolvedFit: 'contain',
      drawRect: { x, y, width: drawW, height: drawH },
      uvRect: { x: 0, y: 0, width: 1, height: 1 },
      fillColor,
      headProtected: true,
      hasNegativeSpace: drawW < vw - 0.5 || drawH < vh - 0.5,
    };
  };

  if (requestedFit === 'contain') {
    return buildContain();
  }

  const visU = Math.min(1, vw / (iw * coverScale));
  const visV = Math.min(1, vh / (ih * coverScale));

  let u0 = Math.max(0, Math.min(1 - visU, focalX - visU * 0.5));
  let v0 = Math.max(0, Math.min(1 - visV, focalY - visV * 0.5));

  const canFitProtectedInCover = (protRight - prot.x) <= visU + 1e-6 && (protBottom - prot.y) <= visV + 1e-6;
  const portraitOnWidescreenSevereCrop = ih > iw && vw > vh && visV < 0.72;

  if (requestedFit === 'safe-cover') {
    if (!canFitProtectedInCover || portraitOnWidescreenSevereCrop) {
      return buildContain();
    }
    if (u0 > prot.x) u0 = prot.x;
    if (u0 + visU < protRight) u0 = Math.max(0, protRight - visU);
    if (v0 > prot.y) v0 = prot.y;
    if (v0 + visV < protBottom) v0 = Math.max(0, protBottom - visV);

    const headVisible =
      u0 <= prot.x + 1e-5 &&
      u0 + visU >= protRight - 1e-5 &&
      v0 <= prot.y + 1e-5 &&
      v0 + visV >= protBottom - 1e-5;
    if (!headVisible) {
      return buildContain();
    }
    return {
      resolvedFit: 'safe-cover',
      drawRect: { x: 0, y: 0, width: vw, height: vh },
      uvRect: { x: u0, y: v0, width: visU, height: visV },
      fillColor,
      headProtected: true,
      hasNegativeSpace: false,
    };
  }

  const headVisible =
    u0 <= prot.x + 1e-5 &&
    u0 + visU >= protRight - 1e-5 &&
    v0 <= prot.y + 1e-5 &&
    v0 + visV >= protBottom - 1e-5;

  return {
    resolvedFit: 'cover',
    drawRect: { x: 0, y: 0, width: vw, height: vh },
    uvRect: { x: u0, y: v0, width: visU, height: visV },
    fillColor,
    headProtected: headVisible,
    hasNegativeSpace: false,
  };
}

// ── Draft Builder (.soultheme v1.1) ─────────────────────────────────────────

function createEmptySceneSlotConfig(defaultFillHex) {
  return {
    assetDataUri: '',
    assetName: '',
    assetExt: 'webp',
    fit: 'safe-cover',
    focalX: 0.5,
    focalY: 0.22,
    anchorX: 0.5,
    anchorY: 0.5,
    negativeSpaceFill: defaultFillHex,
  };
}

function createInitialSceneSlotsMap(defaultFillHex) {
  const slots = {};
  for (const s of STUDIO_SCENE_SLOTS) {
    slots[s.id] = createEmptySceneSlotConfig(defaultFillHex);
  }
  return slots;
}

export function createDefaultStudioState(baseTheme = null, doc = null) {
  const { isLight, contract, tokens } = readContractPaletteDefaults(baseTheme, doc);
  const geo = (baseTheme && baseTheme.surface) || contract.surface || {};
  const typo = (baseTheme && baseTheme.typography) || {};

  const rawId = (baseTheme && baseTheme.id) ? `${baseTheme.id}-studio` : 'my-custom-studio';
  const safeId = String(rawId).toLowerCase().replace(/[^a-z0-9_-]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 48) || 'my-custom-studio';

  return {
    id: BUILTIN_PROTECTED_IDS.has(safeId) ? `${safeId}-remix` : safeId,
    name: (baseTheme && ((baseTheme.meta && baseTheme.meta.name) || baseTheme.name))
      ? `${(baseTheme.meta && baseTheme.meta.name) || baseTheme.name} · 创作版`
      : '星海书房 · 创作版',
    shortLabel: '创作版',
    subtitle: '基于 .soultheme v1.1 开放视觉协议打造的免重编译主题',
    author: 'Community',
    license: 'MIT',
    version: '1.1.0',
    colorScheme: isLight ? 'light' : 'dark',
    tokens,
    surface: {
      style: STUDIO_SURFACE_STYLES.some((s) => s.id === geo.style) ? geo.style : 'glass',
      radiusPx: clampNum(geo.radiusPx ?? geo.radiusMd, 0, 36, 14),
      glassBlurPx: clampNum(geo.glassBlurPx, 0, 48, isLight ? 6 : 18),
      borderWidthPx: clampNum(geo.borderWidthPx ?? geo.borderWidth, 0.5, 4, 1),
      chamferPx: clampNum(geo.chamferPx, 0, 24, 0),
      doubleRimInsetPx: clampNum(geo.doubleRimInsetPx ?? geo.doubleBorderInset, 0, 12, 0),
      noiseAmount: clampNum(geo.noiseAmount ?? geo.noiseOpacity, 0, 0.2, 0.03),
      floatingIsland: Boolean(geo.floatingIsland),
    },
    typography: {
      displayFont: typo.displayFont || 'system-ui',
      bodyFont: typo.bodyFont || 'system-ui',
      monoFont: typo.monoFont || 'monospace',
      scale: clampNum(typo.scale, 0.85, 1.35, 1.0),
      localFontEnvVar: FONT_ROLE_ENV_MAP.display,
      fontLicense: 'local-hint-only',
      licenseNotice: '由使用者自行取得本地字体并确认授权，公开主题包不包含字体文件。',
      embeddedFontAttached: false,
      embeddedFontRole: 'display',
      embeddedFontFormat: 'ttf',
      embeddedFontDataUri: '',
      embeddedFontSha256: '',
      embeddedFontLicenseText: '',
      embeddedFonts: [],
    },
    iconOverrides: {},
    sceneSlots: {
      activeSlot: 'home',
      slots: createInitialSceneSlotsMap(tokens.canvas),
    },
    motion: {
      defaultMode: 'full',
      zenPreview: false,
      reducedPreview: false,
    },
    density: 'Wide',
  };
}

function clampNum(val, min, max, fallback) {
  const n = Number(val);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, n));
}

function hasForbiddenLocalPath(str) {
  if (typeof str !== 'string' || !str) return false;
  return /[A-Za-z]:\\|\/(?:Users|home)\/[^/\s]+/i.test(str);
}

function encodeUtf8TextToDataUri(text) {
  const str = String(text || '');
  let b64;
  if (typeof Buffer !== 'undefined') {
    b64 = Buffer.from(str, 'utf8').toString('base64');
  } else if (typeof btoa === 'function' && typeof TextEncoder !== 'undefined') {
    const bytes = new TextEncoder().encode(str);
    let bin = '';
    for (let i = 0; i < bytes.length; i += 1) bin += String.fromCharCode(bytes[i]);
    b64 = btoa(bin);
  } else {
    return '';
  }
  return `data:text/plain;base64,${b64}`;
}

function decodeUtf8TextDataUri(raw) {
  if (typeof raw !== 'string') return '';
  const trimmed = raw.trim();
  if (!trimmed) return '';
  const m = /^data:text\/plain(?:;charset=[^;,]+)?;base64,([A-Za-z0-9+/=]+)$/i.exec(trimmed);
  if (!m) return trimmed;
  try {
    if (typeof Buffer !== 'undefined') {
      return Buffer.from(m[1], 'base64').toString('utf8');
    }
    if (typeof atob === 'function' && typeof TextDecoder !== 'undefined') {
      const bin = atob(m[1]);
      const bytes = new Uint8Array(bin.length);
      for (let idx = 0; idx < bin.length; idx += 1) bytes[idx] = bin.charCodeAt(idx);
      return new TextDecoder('utf-8', { fatal: false }).decode(bytes);
    }
  } catch {
    return '';
  }
  return '';
}

async function computeArrayBufferSha256Hex(arrayBuffer) {
  if (typeof crypto !== 'undefined' && crypto.subtle && typeof crypto.subtle.digest === 'function') {
    const hashBuf = await crypto.subtle.digest('SHA-256', arrayBuffer);
    const arr = new Uint8Array(hashBuf);
    let out = '';
    for (let idx = 0; idx < arr.length; idx += 1) {
      out += arr[idx].toString(16).padStart(2, '0');
    }
    return out;
  }
  return '';
}

function inferImageExtFromDataUri(dataUri) {
  const m = /^data:image\/(webp|png|jpeg|jpg);base64,/i.exec(String(dataUri || ''));
  if (!m) return 'webp';
  return m[1].toLowerCase() === 'jpeg' ? 'jpg' : m[1].toLowerCase();
}

/**
 * Build canonical `.soultheme` v1.1 package + manifest object from Studio draft state.
 * - P1-02: Encodes validated SVG icons as UTF-8 Base64 Data URIs (`data:image/svg+xml;base64,...`).
 * - P1-03: Omits `sceneSlots` entirely when no real image asset is bound (zero dangling refs).
 * - P1-13: Binds `localFontHints` with exact 1:1 `role <-> envVar` mapping and collects
 *          embedded font metadata (`sha256`, `licenseFile`, assets).
 */
export function buildSoulthemeDraft(inputState = {}, opts = {}) {
  const base = createDefaultStudioState();
  const inSlots = inputState.sceneSlots && inputState.sceneSlots.slots
    ? inputState.sceneSlots.slots
    : {};
  const mergedSlots = {};
  for (const def of STUDIO_SCENE_SLOTS) {
    mergedSlots[def.id] = {
      ...base.sceneSlots.slots[def.id],
      ...(inSlots[def.id] || {}),
    };
  }
  const s = {
    ...base,
    ...inputState,
    tokens: { ...base.tokens, ...(inputState.tokens || {}) },
    surface: { ...base.surface, ...(inputState.surface || {}) },
    typography: { ...base.typography, ...(inputState.typography || {}) },
    sceneSlots: {
      activeSlot: (inputState.sceneSlots && inputState.sceneSlots.activeSlot) || base.sceneSlots.activeSlot,
      slots: mergedSlots,
    },
    motion: { ...base.motion, ...(inputState.motion || {}) },
    iconOverrides: { ...(inputState.iconOverrides || {}) },
  };
  const forPr = Boolean(opts && opts.forPr);

  const safeId = String(s.id || '').trim().toLowerCase();
  const colorScheme = s.colorScheme === 'light' ? 'light' : 'dark';
  const styleId = STUDIO_SURFACE_STYLES.some((x) => x.id === s.surface.style) ? s.surface.style : 'glass';

  const chamferPx = Number(s.surface.chamferPx);
  const chamferCorners = styleId === 'chamfer'
    ? [chamferPx, 0, chamferPx, 0]
    : [0, 0, 0, 0];

  const licenseOpt = FONT_LICENSE_OPTIONS.find((x) => x.id === s.typography.fontLicense) || FONT_LICENSE_OPTIONS[0];
  const envVar = ALLOWED_FONT_ENV_VARS.includes(s.typography.localFontEnvVar)
    ? s.typography.localFontEnvVar
    : '';
  const mappedHintRole = envVar ? ENV_VAR_TO_FONT_ROLE[envVar] : null;

  const typography = {
    displayFont: String(s.typography.displayFont || 'system-ui').trim().slice(0, 64),
    bodyFont: String(s.typography.bodyFont || 'system-ui').trim().slice(0, 64),
    monoFont: String(s.typography.monoFont || 'monospace').trim().slice(0, 64),
    scale: Number(s.typography.scale),
  };

  // P1-13: Role strictly matches the selected host environment variable 1:1
  if (envVar && mappedHintRole) {
    const primaryFamily = mappedHintRole === 'mono'
      ? typography.monoFont
      : mappedHintRole === 'body'
        ? typography.bodyFont
        : typography.displayFont;
    typography.localFontHints = [
      {
        role: mappedHintRole,
        envVar,
        fallbackStack: [primaryFamily || (mappedHintRole === 'mono' ? 'monospace' : 'system-ui'), 'system-ui'],
        licenseNotice: String(s.typography.licenseNotice || '').trim().slice(0, 500),
        commercialAllowed: Boolean(licenseOpt.commercialAllowed),
      },
    ];
  }

  const assets = {};

  // P1-13 & P2-08: Respect `embeddedFontAttached` toggle strictly (omit embeddedFonts & assets when unchecked!),
  // preserve full multi-font array losslessly (TTF/OTF only), and preserve up to 500-char licenseNotice (Core parity).
  const existingFonts = Array.isArray(s.typography.embeddedFonts)
    ? s.typography.embeddedFonts.filter((x) => x && typeof x === 'object').map((x) => ({ ...x }))
    : [];

  if (s.typography.embeddedFontAttached && existingFonts.length > 0) {
    const outFonts = [];
    for (let idx = 0; idx < existingFonts.length; idx += 1) {
      const entry = existingFonts[idx];
      const fontRole = idx === 0 && ['display', 'body', 'mono'].includes(s.typography.embeddedFontRole)
        ? s.typography.embeddedFontRole
        : (['display', 'body', 'mono'].includes(entry.role) ? entry.role : 'display');
      const fmt = entry.format === 'otf' ? 'otf' : 'ttf';
      const fontId = String(entry.id || `studio-${fontRole}-font-${idx + 1}`).trim();
      const fontKey = String(entry.source || `assets/fonts/${fontId}.${fmt}`).trim();
      const licId = String(entry.license || licenseOpt.id || 'OFL-1.1').trim();
      const entryLicOpt = FONT_LICENSE_OPTIONS.find((x) => x.id === licId) || licenseOpt;
      const isRedistributable =
        entry.redistributionAllowed !== undefined
          ? Boolean(entry.redistributionAllowed)
          : (COMMERCIAL_OPEN_LICENSES.has(licId) && Boolean(entryLicOpt.commercialAllowed));
      const commAllowed =
        entry.commercialAllowed !== undefined
          ? Boolean(entry.commercialAllowed)
          : Boolean(entryLicOpt.commercialAllowed);
      const licBody = String(
        (idx === 0 && s.typography.embeddedFontLicenseText !== undefined && s.typography.embeddedFontLicenseText !== '')
          ? s.typography.embeddedFontLicenseText
          : (entry.licenseText || entry.licenseNotice || '')
      ).trim();
      const licenseKey = String(entry.licenseFile || (licBody ? `assets/licenses/${fontId}.txt` : '')).trim();
      const dataUri = (idx === 0 && s.typography.embeddedFontDataUri) ? s.typography.embeddedFontDataUri : (entry.dataUri || '');
      const sha256 = String((idx === 0 && s.typography.embeddedFontSha256) ? s.typography.embeddedFontSha256 : (entry.sha256 || '')).trim().toLowerCase();

      outFonts.push({
        id: fontId,
        role: fontRole,
        source: fontKey,
        format: fmt,
        sha256,
        license: licId,
        licenseFile: licBody ? licenseKey : '',
        licenseNotice: String(entry.licenseNotice || s.typography.licenseNotice || '').trim().slice(0, 500),
        commercialAllowed: commAllowed,
        redistributionAllowed: isRedistributable,
      });
      if (dataUri) {
        assets[fontKey] = dataUri;
      }
      if (licBody && licenseKey) {
        assets[licenseKey] = encodeUtf8TextToDataUri(licBody);
      }
    }
    typography.embeddedFonts = outFonts;
  } else if (licenseOpt.embedsFont && s.typography.embeddedFontAttached) {
    const fmt = s.typography.embeddedFontFormat === 'otf' ? 'otf' : 'ttf';
    const fontRole = ['display', 'body', 'mono'].includes(s.typography.embeddedFontRole)
      ? s.typography.embeddedFontRole
      : 'display';
    const fontId = `studio-${fontRole}-font`;
    const fontKey = `assets/fonts/${fontId}.${fmt}`;
    const licenseKey = `assets/licenses/${fontId}.txt`;
    const isRedistributable = COMMERCIAL_OPEN_LICENSES.has(licenseOpt.id) && Boolean(licenseOpt.commercialAllowed);
    const licBody = String(s.typography.embeddedFontLicenseText || s.typography.licenseNotice || '').trim();

    typography.embeddedFonts = [
      {
        id: fontId,
        role: fontRole,
        source: fontKey,
        format: fmt,
        sha256: String(s.typography.embeddedFontSha256 || '').trim().toLowerCase(),
        license: licenseOpt.id,
        licenseFile: licBody ? licenseKey : '',
        licenseNotice: String(s.typography.licenseNotice || '').trim().slice(0, 500),
        commercialAllowed: Boolean(licenseOpt.commercialAllowed),
        redistributionAllowed: isRedistributable,
      },
    ];
    if (s.typography.embeddedFontDataUri) {
      assets[fontKey] = s.typography.embeddedFontDataUri;
    }
    if (licBody) {
      assets[licenseKey] = encodeUtf8TextToDataUri(licBody);
    }
  }

  // P1-02: Encode SVG icon overrides as standard UTF-8 Base64 Data URIs in `assets`
  const iconOverridesOut = {};
  for (const [kind, rawSvg] of Object.entries(s.iconOverrides || {})) {
    if (!STUDIO_ICON_KINDS.includes(kind) || typeof rawSvg !== 'string' || !rawSvg.trim()) continue;
    const key = `assets/icons/${kind.toLowerCase()}.svg`;
    iconOverridesOut[kind] = key;
    const check = sanitizeSvgMarkup(rawSvg);
    const xmlForProtocol = check.ok ? check.sanitized : rawSvg.trim();
    assets[key] = encodeSvgToBase64DataUri(xmlForProtocol);
  }

  // P1-03: Only emit `sceneSlots` entries that have a real bound image asset (zero dangling refs!)
  const sceneSlotsOut = {};
  for (const def of STUDIO_SCENE_SLOTS) {
    const slotCfg = s.sceneSlots.slots[def.id];
    if (!slotCfg || typeof slotCfg.assetDataUri !== 'string' || !slotCfg.assetDataUri.trim()) {
      continue;
    }
    const ext = inferImageExtFromDataUri(slotCfg.assetDataUri);
    const assetKey = `assets/scenes/${def.id}.${ext}`;
    assets[assetKey] = slotCfg.assetDataUri.trim();
    sceneSlotsOut[def.id] = {
      asset: assetKey,
      fit: slotCfg.fit === 'contain' || slotCfg.fit === 'cover' ? slotCfg.fit : 'safe-cover',
      focalPoint: {
        x: clamp01(slotCfg.focalX, 0.5),
        y: clamp01(slotCfg.focalY, 0.22),
      },
      protectedRect: { x: 0.22, y: 0.02, width: 0.56, height: 0.44 },
      anchor: {
        x: clamp01(slotCfg.anchorX, 0.5),
        y: clamp01(slotCfg.anchorY, 0.5),
      },
      fill: {
        mode: 'solid',
        color: slotCfg.negativeSpaceFill || s.tokens.canvas,
      },
      opacity: 0.9,
      layer: 'background',
      decorative: true,
    };
  }

  const { darkInk, lightInk } = getEndpointInkPair();
  const btnFg = chooseButtonForeground(s.tokens.accentPrimary, darkInk, lightInk);

  const manifest = {
    schema: 'agentsoul.theme/v1.1',
    id: safeId,
    name: String(s.name || '').trim().slice(0, 80),
    shortLabel: String(s.shortLabel || '').trim().slice(0, 16),
    subtitle: String(s.subtitle || '').trim().slice(0, 120),
    author: String(s.author || 'Community').trim().slice(0, 64),
    license: String(s.license || 'MIT').trim().slice(0, 48),
    version: String(s.version || '1.1.0').trim(),
    colorScheme,
    tokens: {
      surface: {
        void: s.tokens.canvas,
        canvas: s.tokens.canvas,
        card: s.tokens.card,
        elevated: s.tokens.card,
        input: s.tokens.card,
      },
      text: {
        primary: s.tokens.textPrimary,
        secondary: s.tokens.textSecondary,
        muted: s.tokens.textSecondary,
      },
      accent: {
        primary: s.tokens.accentPrimary,
        secondary: s.tokens.accentSecondary,
        highlight: s.tokens.accentPrimary,
      },
      border: {
        default: s.tokens.borderDefault,
        subtle: s.tokens.borderDefault,
        glow: s.tokens.accentPrimary,
      },
      controls: {
        buttonPrimary: {
          foreground: btnFg,
          background: s.tokens.accentPrimary,
        },
        input: {
          foreground: s.tokens.textPrimary,
          background: s.tokens.card,
          border: s.tokens.borderDefault,
        },
      },
    },
    surface: {
      style: styleId,
      radiusPx: Number(s.surface.radiusPx),
      glassBlurPx: Number(s.surface.glassBlurPx),
      borderWidthPx: Number(s.surface.borderWidthPx),
      chamferPx,
      chamferCorners,
      doubleRimInsetPx: Number(s.surface.doubleRimInsetPx),
      noiseAmount: Number(s.surface.noiseAmount),
      floatingIsland: Boolean(s.surface.floatingIsland),
    },
    backdrop: {
      mode: styleId === 'solid' ? 'none' : 'ambient',
      opacity: styleId === 'solid' ? 0 : 0.72,
    },
    motion: {
      defaultMode: s.motion.zenPreview ? 'off' : (s.motion.reducedPreview ? 'reduced' : (s.motion.defaultMode || 'full')),
    },
    typography,
    ...(Object.keys(iconOverridesOut).length ? { iconOverrides: iconOverridesOut } : {}),
    ...(Object.keys(sceneSlotsOut).length ? { sceneSlots: sceneSlotsOut } : {}),
  };

  return {
    schema: 'agentsoul.soultheme/v1.1',
    manifest,
    assets,
    studioMeta: {
      fontLicense: licenseOpt.id,
      commercialAllowed: licenseOpt.commercialAllowed,
      embeddedFontAttached: Boolean(s.typography.embeddedFontAttached),
      density: s.density || 'Wide',
    },
  };
}

// ── Unified Audit Report Adapter (P2-03) ────────────────────────────────────

export function normalizeAuditReport(rawResponseOrAudit, fallbackAudit = null) {
  const candidate =
    (rawResponseOrAudit && rawResponseOrAudit.data && rawResponseOrAudit.data.audit) ||
    (rawResponseOrAudit && rawResponseOrAudit.audit) ||
    rawResponseOrAudit ||
    null;

  const base = fallbackAudit || {
    schema: 'agentsoul.theme-audit/v1',
    rulesetVersion: '1.1.0',
    status: 'fail',
    redlines: { readability: 'fail', security: 'fail', responsive: 'fail' },
    summary: { blockers: 1, warnings: 0, pending: 1 },
    metrics: { minTextRatio: 0, minBorderRatio: 0, pairs: [] },
    findings: [],
  };

  if (!candidate || typeof candidate !== 'object') return base;

  const findings = [];
  const pushItem = (item, defaultSev) => {
    if (!item || typeof item !== 'object') return;
    findings.push({
      redline: item.redline === 'R1' ? 'readability' : item.redline === 'R2' ? 'security' : item.redline === 'R3' ? 'responsive' : (item.redline || 'security'),
      code: item.code || 'AUDIT_ISSUE',
      severity: item.severity || defaultSev,
      path: item.path || '/',
      message: item.message || item.error || String(item.code || '审核未通过'),
      actual: item.actual,
      expected: item.expected,
    });
  };

  if (Array.isArray(candidate.findings)) {
    for (const f of candidate.findings) pushItem(f, 'blocker');
  }
  if (Array.isArray(candidate.blockingIssues)) {
    for (const b of candidate.blockingIssues) pushItem(b, 'blocker');
  }
  if (Array.isArray(candidate.advisories)) {
    for (const a of candidate.advisories) pushItem(a, 'warning');
  }

  const rawError = (rawResponseOrAudit && (rawResponseOrAudit.error || (rawResponseOrAudit.data && rawResponseOrAudit.data.error))) || '';
  const failedFlag =
    candidate.status === 'fail' ||
    candidate.ok === false ||
    (rawResponseOrAudit && rawResponseOrAudit.ok === false) ||
    findings.some((f) => f.severity === 'blocker');

  if (failedFlag && findings.filter((f) => f.severity === 'blocker').length === 0) {
    findings.push({
      redline: 'security',
      code: 'AUDIT_REJECTED',
      severity: 'blocker',
      path: '/',
      message: rawError || '主题包未通过服务端三红线门禁校验',
    });
  }

  const redlines = candidate.redlines && typeof candidate.redlines === 'object'
    ? {
        readability: candidate.redlines.readability || 'pass',
        security: candidate.redlines.security || 'pass',
        responsive: candidate.redlines.responsive || 'pass',
      }
    : {
        readability: findings.some((f) => f.redline === 'readability' && f.severity === 'blocker') ? 'fail' : 'pass',
        security: findings.some((f) => f.redline === 'security' && f.severity === 'blocker') ? 'fail' : 'pass',
        responsive: findings.some((f) => f.redline === 'responsive' && f.severity === 'blocker') ? 'fail' : 'pass',
      };

  const blockers = findings.filter((f) => f.severity === 'blocker').length;
  const warnings = findings.filter((f) => f.severity === 'warning').length;
  const pending = Number.isFinite(Number(candidate.summary && candidate.summary.pending))
    ? Number(candidate.summary.pending)
    : (findings.filter((f) => f.severity === 'pending').length);

  const validTri = (v) => (v === 'pass' || v === 'fail' || v === 'pending' ? v : null);
  const staticStatus =
    validTri(candidate.staticStatus) ||
    (failedFlag ? 'fail' : 'pass');
  const webRenderStatus =
    validTri(candidate.webRenderStatus) ||
    (pending > 0 ? 'pending' : (failedFlag ? 'fail' : 'pass'));
  const nativeRenderStatus =
    validTri(candidate.nativeRenderStatus) ||
    (pending > 0 ? 'pending' : (failedFlag ? 'fail' : 'pass'));
  const visualEvidenceStatus =
    validTri(candidate.visualEvidenceStatus) ||
    (webRenderStatus === 'fail' || nativeRenderStatus === 'fail'
      ? 'fail'
      : (webRenderStatus === 'pending' || nativeRenderStatus === 'pending' || pending > 0 ? 'pending' : 'pass'));
  const overallStatus =
    validTri(candidate.overallStatus) ||
    (staticStatus === 'fail' || visualEvidenceStatus === 'fail' || failedFlag
      ? 'fail'
      : (visualEvidenceStatus === 'pending' || pending > 0 ? 'pending' : 'pass'));

  return {
    schema: candidate.schema || 'agentsoul.theme-audit/v1',
    rulesetVersion: candidate.rulesetVersion || '1.1.0',
    themeId: candidate.themeId || base.themeId || '',
    profile: candidate.profile || base.profile || 'community',
    status: failedFlag ? 'fail' : (pending > 0 ? 'pending' : 'pass'),
    staticStatus,
    webRenderStatus,
    nativeRenderStatus,
    visualEvidenceStatus,
    overallStatus,
    prBlocked: failedFlag,
    summary: { blockers, warnings, pending },
    redlines,
    metrics: candidate.metrics || base.metrics,
    findings,
  };
}

// ── Live Three-Redline Audit Engine (R1 Readability / R2 Security & License / R3 Responsive) ──

export function evaluateDraftThreeRedlines(draftOrState, opts = {}) {
  const profile = opts.profile || 'community';
  const pkg = draftOrState && draftOrState.manifest
    ? draftOrState
    : buildSoulthemeDraft(draftOrState || {}, { forPr: profile === 'community' });
  const m = pkg.manifest || {};
  const tokens = m.tokens || {};
  const surf = tokens.surface || {};
  const txt = tokens.text || {};
  const acc = tokens.accent || {};
  const brd = tokens.border || {};
  const ctrls = tokens.controls || {};
  const geo = m.surface || {};
  const typo = m.typography || {};
  const findings = [];

  const pushFinding = (redline, code, severity, path, message, actual, expected) => {
    findings.push({ redline, code, severity, path, message, actual, expected });
  };

  // ── Redline 1: Readability (WCAG >= 4.5 text/accent, >= 1.65 border on canvas & card) ──
  const canvas = surf.canvas || '';
  const card = surf.card || canvas;
  const textChecks = [
    { code: 'R1_TEXT_PRIMARY_CANVAS', path: '/tokens/text/primary', fg: txt.primary, bg: canvas, label: '主正文 × 画布', min: 4.5 },
    { code: 'R1_TEXT_PRIMARY_CARD', path: '/tokens/text/primary', fg: txt.primary, bg: card, label: '主正文 × 卡片', min: 4.5 },
    { code: 'R1_TEXT_SECONDARY_CANVAS', path: '/tokens/text/secondary', fg: txt.secondary, bg: canvas, label: '次正文 × 画布', min: 4.5 },
    { code: 'R1_TEXT_SECONDARY_CARD', path: '/tokens/text/secondary', fg: txt.secondary, bg: card, label: '次正文 × 卡片', min: 4.5 },
    { code: 'R1_ACCENT_CANVAS', path: '/tokens/accent/primary', fg: acc.primary, bg: canvas, label: '主强调 × 画布', min: 4.5 },
    { code: 'R1_ACCENT_CARD', path: '/tokens/accent/primary', fg: acc.primary, bg: card, label: '主强调 × 卡片', min: 4.5 },
  ];

  const pairs = [];
  let minTextRatio = Infinity;
  for (const c of textChecks) {
    const ratio = computeContrastRatio(c.fg, c.bg, canvas);
    pairs.push({ label: c.label, ratio, min: c.min, pass: ratio >= c.min });
    if (ratio < minTextRatio) minTextRatio = ratio;
    if (ratio < c.min) {
      pushFinding(
        'readability',
        c.code,
        'blocker',
        c.path,
        `${c.label} 对比度不足（${ratio.toFixed(2)}:1 < ${c.min}:1）`,
        Number(ratio.toFixed(3)),
        c.min
      );
    }
  }

  const borderChecks = [
    { code: 'R1_BORDER_CANVAS', path: '/tokens/border/default', fg: brd.default, bg: canvas, label: '默认边框 × 画布', min: 1.65 },
    { code: 'R1_BORDER_CARD', path: '/tokens/border/default', fg: brd.default, bg: card, label: '默认边框 × 卡片', min: 1.65 },
  ];

  let minBorderRatio = Infinity;
  for (const c of borderChecks) {
    const ratio = computeContrastRatio(c.fg, c.bg, canvas);
    pairs.push({ label: c.label, ratio, min: c.min, pass: ratio >= c.min });
    if (ratio < minBorderRatio) minBorderRatio = ratio;
    if (ratio < c.min) {
      pushFinding(
        'readability',
        c.code,
        'blocker',
        c.path,
        `${c.label} 对比度不足（${ratio.toFixed(2)}:1 < ${c.min}:1）`,
        Number(ratio.toFixed(3)),
        c.min
      );
    }
  }

  // P1-22: Composite button background over `card` (matching Core theme-audit.mjs)
  if (ctrls.buttonPrimary) {
    const btnRatio = computeContrastRatio(ctrls.buttonPrimary.foreground, ctrls.buttonPrimary.background, card);
    pairs.push({ label: '主按钮文字 × 按钮底色', ratio: btnRatio, min: 4.5, pass: btnRatio >= 4.5 });
    if (btnRatio < 4.5) {
      pushFinding(
        'readability',
        'R1_BUTTON_PRIMARY',
        'blocker',
        '/tokens/controls/buttonPrimary',
        `主按钮文字对比度不足（${btnRatio.toFixed(2)}:1 < 4.5:1）`,
        Number(btnRatio.toFixed(3)),
        4.5
      );
    }
  }

  // ── Redline 2: Security, Copyright & Privacy ───────────────────────────────
  if (!m.id || !/^[a-z0-9][a-z0-9_-]{0,63}$/.test(String(m.id))) {
    pushFinding('security', 'R2_INVALID_ID', 'blocker', '/id', '主题 ID 必须为小写字母/数字/连字符/下划线（1–64 字符）', m.id, '^[a-z0-9][a-z0-9_-]{0,63}$');
  } else if (BUILTIN_PROTECTED_IDS.has(String(m.id).toLowerCase())) {
    pushFinding('security', 'R2_BUILTIN_COLLISION', 'blocker', '/id', `主题 ID「${m.id}」与内置保护主题冲突，禁止覆盖`, m.id, 'unique-custom-id');
  }

  const serialized = JSON.stringify(m);
  if (hasForbiddenLocalPath(serialized)) {
    pushFinding('security', 'R2_LOCAL_PATH_LEAK', 'blocker', '/', '检测到本机绝对路径泄漏，禁止导出或投稿', 'host-path', 'relative-asset-key');
  }

  // Validate asset closure & SVG static safe subset (decoding Data URIs first, P1-02)
  const rawAssets = pkg.assets || {};
  for (const [assetKey, assetVal] of Object.entries(rawAssets)) {
    if (assetKey.endsWith('.svg')) {
      const xml = decodeSvgAssetValue(assetVal);
      const check = sanitizeSvgMarkup(xml);
      if (!check.ok) {
        pushFinding('security', 'R2_UNSAFE_SVG', 'blocker', `/assets/${assetKey}`, `图标 SVG 安全检查未通过：${check.reason}`, assetKey, 'static-safe-svg');
      }
    }
  }

  // P1-03: Check sceneSlots references exist in assets
  const slotsObj = m.sceneSlots || {};
  for (const [slotName, slotSpec] of Object.entries(slotsObj)) {
    if (slotSpec && typeof slotSpec.asset === 'string' && slotSpec.asset && !rawAssets[slotSpec.asset]) {
      pushFinding(
        'security',
        'R2_ASSET_REF_MISSING',
        'blocker',
        `/sceneSlots/${slotName}/asset`,
        `插画槽位「${slotName}」引用的资产「${slotSpec.asset}」未包含在包内 assets 中`,
        slotSpec.asset,
        'present-in-assets'
      );
    }
  }

  // P1-13: Validate localFontHints env var whitelist AND 1:1 role match
  const hints = Array.isArray(typo.localFontHints) ? typo.localFontHints : [];
  for (const h of hints) {
    if (h.envVar && !ALLOWED_FONT_ENV_VARS.includes(h.envVar)) {
      pushFinding('security', 'R2_ENV_VAR_FORBIDDEN', 'blocker', '/typography/localFontHints', `环境变量「${h.envVar}」不在允许白名单中`, h.envVar, ALLOWED_FONT_ENV_VARS.join(','));
    } else if (h.envVar && FONT_ROLE_ENV_MAP[h.role] !== h.envVar) {
      pushFinding(
        'security',
        'R2_ENV_ROLE_MISMATCH',
        'blocker',
        '/typography/localFontHints',
        `字体角色「${h.role}」与环境变量「${h.envVar}」不匹配（应为 ${FONT_ROLE_ENV_MAP[h.role] || 'display/body/mono'}）`,
        `${h.role}:${h.envVar}`,
        `${h.role}:${FONT_ROLE_ENV_MAP[h.role]}`
      );
    }
  }

  const studioMeta = pkg.studioMeta || {};
  const embeddedFonts = Array.isArray(typo.embeddedFonts) ? typo.embeddedFonts : [];
  const selectedLicense = studioMeta.fontLicense || '';

  if (profile === 'community' || profile === 'package') {
    if (selectedLicense && !COMMERCIAL_OPEN_LICENSES.has(selectedLicense)) {
      pushFinding(
        'security',
        'R2_NON_COMMERCIAL_FONT_PR_BLOCK',
        'blocker',
        '/typography/fontLicense',
        `所选字体许可「${selectedLicense}」不可公开商用/再分发，已阻断社区 PR（请切换为「仅本机环境变量提示」或 OFL-1.1 / Apache-2.0 / MIT 开放字体）`,
        selectedLicense,
        'OFL-1.1 | Apache-2.0 | MIT | local-hint-only'
      );
    }
    for (const ef of embeddedFonts) {
      if (ef.commercialAllowed !== true || ef.redistributionAllowed !== true || !COMMERCIAL_OPEN_LICENSES.has(ef.license)) {
        pushFinding(
          'security',
          'R2_EMBEDDED_FONT_LICENSE',
          'blocker',
          '/typography/embeddedFonts',
          `内嵌字体「${ef.id || 'font'}」许可「${ef.license || 'unknown'}」未获公开商用再分发授权，阻断提交`,
          ef.license || 'unknown',
          'commercial+redistributable'
        );
      }
      if (profile === 'community' && (!ef.sha256 || !/^[a-f0-9]{64}$/i.test(ef.sha256) || !ef.licenseFile)) {
        pushFinding(
          'security',
          'R2_EMBEDDED_FONT_PROOF_MISSING',
          'blocker',
          '/typography/embeddedFonts',
          `公开内嵌字体「${ef.id || 'font'}」缺少 64 位 SHA-256 或完整许可文件引用`,
          ef.licenseFile || 'missing',
          'sha256+licenseFile'
        );
      }
      if (ef.source && !rawAssets[ef.source]) {
        pushFinding(
          'security',
          'R2_EMBEDDED_FONT_ASSET_MISSING',
          'blocker',
          '/typography/embeddedFonts',
          `内嵌字体「${ef.id || 'font'}」声明了 ${ef.source}，但未上传/打包字体二进制文件`,
          ef.source,
          'font-binary-in-assets'
        );
      }
      if (ef.licenseFile && !rawAssets[ef.licenseFile]) {
        pushFinding(
          'security',
          'R2_EMBEDDED_FONT_LICENSE_FILE_MISSING',
          'blocker',
          '/typography/embeddedFonts',
          `内嵌字体「${ef.id || 'font'}」引用的许可文件 ${ef.licenseFile} 未包含在包内 assets 中`,
          ef.licenseFile,
          'license-file-in-assets'
        );
      }
    }
  }

  // ── Redline 3: Responsive & Geometry Stability ─────────────────────────────
  const scale = Number(typo.scale ?? 1.0);
  if (!Number.isFinite(scale) || scale < 0.85 || scale > 1.35) {
    pushFinding('responsive', 'R3_FONT_SCALE_RANGE', 'blocker', '/typography/scale', `字号倍率 ${scale} 超出 [0.85, 1.35] 安全范围`, scale, '0.85..1.35');
  }

  const radiusPx = Number(geo.radiusPx ?? 14);
  if (!Number.isFinite(radiusPx) || radiusPx < 0 || radiusPx > 36) {
    pushFinding('responsive', 'R3_RADIUS_RANGE', 'blocker', '/surface/radiusPx', `圆角半径 ${radiusPx}px 超出 [0, 36] 范围`, radiusPx, '0..36');
  }
  const blurPx = Number(geo.glassBlurPx ?? 16);
  if (!Number.isFinite(blurPx) || blurPx < 0 || blurPx > 48) {
    pushFinding('responsive', 'R3_BLUR_RANGE', 'blocker', '/surface/glassBlurPx', `玻璃模糊 ${blurPx}px 超出 [0, 48] 范围`, blurPx, '0..48');
  }
  const borderW = Number(geo.borderWidthPx ?? 1);
  if (!Number.isFinite(borderW) || borderW < 0.5 || borderW > 4) {
    pushFinding('responsive', 'R3_BORDER_WIDTH_RANGE', 'blocker', '/surface/borderWidthPx', `描边线宽 ${borderW}px 超出 [0.5, 4] 范围`, borderW, '0.5..4');
  }
  const chamferPx = Number(geo.chamferPx ?? 0);
  if (!Number.isFinite(chamferPx) || chamferPx < 0 || chamferPx > 24) {
    pushFinding('responsive', 'R3_CHAMFER_RANGE', 'blocker', '/surface/chamferPx', `切角尺寸 ${chamferPx}px 超出 [0, 24] 范围`, chamferPx, '0..24');
  }
  const rimInset = Number(geo.doubleRimInsetPx ?? 0);
  if (!Number.isFinite(rimInset) || rimInset < 0 || rimInset > 12) {
    pushFinding('responsive', 'R3_DOUBLE_RIM_RANGE', 'blocker', '/surface/doubleRimInsetPx', `双线内缩 ${rimInset}px 超出 [0, 12] 范围`, rimInset, '0..12');
  }
  const noiseAmt = Number(geo.noiseAmount ?? 0.03);
  if (!Number.isFinite(noiseAmt) || noiseAmt < 0 || noiseAmt > 0.2) {
    pushFinding('responsive', 'R3_NOISE_RANGE', 'blocker', '/surface/noiseAmount', `噪声强度 ${noiseAmt} 超出 [0, 0.2] 范围`, noiseAmt, '0..0.2');
  }

  for (const [slotName, slotSpec] of Object.entries(slotsObj)) {
    if (!slotSpec || typeof slotSpec !== 'object') continue;
    const framing = computeNegativeSpaceFraming(
      { width: 1920, height: 1080 },
      { width: 1000, height: 1500 },
      {
        fit: slotSpec.fit,
        focalPoint: slotSpec.focalPoint,
        protectedRect: slotSpec.protectedRect || slotSpec.protectedRegion,
        anchor: slotSpec.anchor,
        negativeSpaceFill: slotSpec.fill && slotSpec.fill.color,
      }
    );
    if (!framing.headProtected) {
      pushFinding(
        'responsive',
        'R3_SCENE_HEAD_CLIPPED',
        'blocker',
        `/sceneSlots/${slotName}`,
        `竖图插画槽位「${slotName}」在 16:9 宽屏下可能裁切角色头部，请改用 safe-cover 或 contain`,
        slotSpec.fit,
        'safe-cover | contain'
      );
    }
  }

  // P1-22: Strictly validate renderEvidence entries (`platform`, `status`, `viewport`, `metrics`)
  const evidenceState = evaluateRenderEvidenceRecords(opts.renderEvidence);
  for (const invalidMsg of evidenceState.invalidReasons) {
    pushFinding(
      'responsive',
      'R3_RENDER_EVIDENCE_INVALID',
      'warning',
      '/renderEvidence',
      invalidMsg,
      'malformed',
      '{ platform: web|native, status: pass|fail, viewport: {width>0,height>0}, metrics: Object }'
    );
  }
  if (evidenceState.webRenderStatus === 'fail') {
    pushFinding(
      'responsive',
      'R3_WEB_RENDER_EVIDENCE_FAIL',
      'blocker',
      '/renderEvidence/web',
      'Web DOM 渲染度量证据报告失败（存在溢流、重叠或可读性回退）',
      'fail',
      'pass'
    );
  }
  if (evidenceState.nativeRenderStatus === 'fail') {
    pushFinding(
      'responsive',
      'R3_NATIVE_RENDER_EVIDENCE_FAIL',
      'blocker',
      '/renderEvidence/native',
      'Native Desktop 渲染度量证据报告失败（存在裁切、重叠或密度越界）',
      'fail',
      'pass'
    );
  }
  const pendingCount =
    (evidenceState.webRenderStatus === 'pending' ? 1 : 0) +
    (evidenceState.nativeRenderStatus === 'pending' ? 1 : 0);
  if (pendingCount > 0) {
    const missingPlatforms = [];
    if (evidenceState.webRenderStatus === 'pending') missingPlatforms.push('web');
    if (evidenceState.nativeRenderStatus === 'pending') missingPlatforms.push('native');
    pushFinding(
      'responsive',
      'R3_RENDER_EVIDENCE_PENDING',
      'pending',
      '/renderEvidence',
      `缺少有效的 ${missingPlatforms.join(' / ')} 端渲染度量证据，视觉响应式门禁处于待验证 (pending) 状态`,
      missingPlatforms.join(','),
      'valid web + native renderEvidence'
    );
  }

  const countBy = (rl, sev) => findings.filter((f) => f.redline === rl && f.severity === sev).length;
  const r1Blockers = countBy('readability', 'blocker');
  const r2Blockers = countBy('security', 'blocker');
  const r3Blockers = countBy('responsive', 'blocker');
  const totalBlockers = r1Blockers + r2Blockers + r3Blockers;
  const totalWarnings = findings.filter((f) => f.severity === 'warning').length;
  const staticStatus = totalBlockers > 0 ? 'fail' : 'pass';
  const visualEvidenceStatus =
    evidenceState.webRenderStatus === 'fail' || evidenceState.nativeRenderStatus === 'fail'
      ? 'fail'
      : (pendingCount > 0 ? 'pending' : 'pass');
  const overallStatus =
    staticStatus === 'fail' || visualEvidenceStatus === 'fail'
      ? 'fail'
      : (visualEvidenceStatus === 'pending' ? 'pending' : 'pass');

  return {
    schema: 'agentsoul.theme-audit/v1',
    rulesetVersion: '1.1.0',
    themeId: m.id || '',
    profile,
    status: staticStatus,
    staticStatus,
    webRenderStatus: evidenceState.webRenderStatus,
    nativeRenderStatus: evidenceState.nativeRenderStatus,
    visualEvidenceStatus,
    overallStatus,
    prBlocked: totalBlockers > 0,
    summary: {
      blockers: totalBlockers,
      warnings: totalWarnings,
      pending: pendingCount,
    },
    redlines: {
      readability: r1Blockers === 0 ? 'pass' : 'fail',
      security: r2Blockers === 0 ? 'pass' : 'fail',
      responsive: r3Blockers > 0 ? 'fail' : (pendingCount > 0 ? 'pending' : 'pass'),
    },
    metrics: {
      minTextRatio: Number.isFinite(minTextRatio) ? Number(minTextRatio.toFixed(2)) : 0,
      minBorderRatio: Number.isFinite(minBorderRatio) ? Number(minBorderRatio.toFixed(2)) : 0,
      pairs,
    },
    findings,
  };
}

export function evaluateRenderEvidenceRecords(renderEvidence) {
  let webRenderStatus = 'pending';
  let nativeRenderStatus = 'pending';
  const invalidReasons = [];

  if (!Array.isArray(renderEvidence) || renderEvidence.length === 0) {
    return { webRenderStatus, nativeRenderStatus, invalidReasons };
  }

  for (let idx = 0; idx < renderEvidence.length; idx += 1) {
    const rec = renderEvidence[idx];
    if (!rec || typeof rec !== 'object' || Array.isArray(rec)) {
      invalidReasons.push(`renderEvidence[${idx}] 必须为对象`);
      continue;
    }
    const platformRaw = String(rec.platform || '').trim().toLowerCase();
    const platform = platformRaw === 'web' || platformRaw === 'native' ? platformRaw : '';
    const statusNorm = typeof rec.status === 'string' ? rec.status.trim().toLowerCase() : '';
    if (!platform) {
      invalidReasons.push(`renderEvidence[${idx}] 缺少合法 platform（仅允许 web / native）`);
      continue;
    }

    // P1-22 Failure-First (100% Core parity): Any explicit fail (`ok === false` or `status === 'fail'`)
    // immediately fails the platform even if `viewport` or `metrics` is omitted!
    if (rec.ok === false || statusNorm === 'fail') {
      if (platform === 'web') webRenderStatus = 'fail';
      else nativeRenderStatus = 'fail';
      continue;
    }

    const vp = rec.viewport && typeof rec.viewport === 'object' ? rec.viewport : null;
    const vpValid = Boolean(
      vp &&
      Number.isFinite(Number(vp.width)) && Number(vp.width) > 0 &&
      Number.isFinite(Number(vp.height)) && Number(vp.height) > 0
    );
    // P1-22: Metrics must contain at least one finite number or boolean (reject `{ result: "unknown" }`)
    const hasMeasurableMetric = Boolean(
      rec.metrics &&
      typeof rec.metrics === 'object' &&
      !Array.isArray(rec.metrics) &&
      Object.values(rec.metrics).some(
        (v) => (typeof v === 'number' && Number.isFinite(v)) || typeof v === 'boolean'
      )
    );
    // Strict PASS: requires explicit `status === 'pass'` AND `ok !== false` AND valid viewport AND measurable metrics
    const isStrictPass = statusNorm === 'pass' && rec.ok !== false && vpValid && hasMeasurableMetric;
    if (!isStrictPass) {
      invalidReasons.push(
        `renderEvidence[${idx}] 未满足严格 PASS 条件（需显式 status="pass"、ok!==false、合法 viewport 与含有限数字/布尔指标的 metrics）`
      );
      continue;
    }
    if (platform === 'web') {
      if (webRenderStatus !== 'fail') webRenderStatus = 'pass';
    } else if (platform === 'native') {
      if (nativeRenderStatus !== 'fail') nativeRenderStatus = 'pass';
    }
  }

  return { webRenderStatus, nativeRenderStatus, invalidReasons };
}

// ── DOM Helper Utilities (Pure DOM Construction, Zero Secret Storage) ───────

function el(doc, tag, opts = {}, children = []) {
  const node = doc.createElement(tag);
  if (opts.className) node.className = opts.className;
  if (opts.text !== undefined) node.textContent = String(opts.text);
  if (opts.type) node.type = opts.type;
  if (opts.value !== undefined) node.value = String(opts.value);
  if (opts.placeholder) node.placeholder = opts.placeholder;
  if (opts.title) node.title = opts.title;
  if (opts.attrs) {
    for (const [k, v] of Object.entries(opts.attrs)) {
      if (v !== undefined && v !== null) node.setAttribute(k, String(v));
    }
  }
  if (opts.on) {
    for (const [evt, fn] of Object.entries(opts.on)) {
      node.addEventListener(evt, fn);
    }
  }
  for (const ch of children) {
    if (ch) node.appendChild(ch);
  }
  return node;
}

function ensureStudioStyles(doc) {
  if (!doc || !doc.head || typeof doc.getElementById !== 'function') return;
  if (doc.getElementById(STUDIO_STYLE_ID)) return;
  const styleEl = doc.createElement('style');
  styleEl.id = STUDIO_STYLE_ID;
  styleEl.textContent = STUDIO_CHROME_CSS;
  doc.head.appendChild(styleEl);
}

async function defaultApiPost(url, payload) {
  if (typeof fetch !== 'function') {
    return { ok: false, error: '当前环境无可用 fetch 接口' };
  }
  const headers = { 'Content-Type': 'application/json; charset=utf-8', Accept: 'application/json' };
  if (typeof window !== 'undefined' && typeof window.__SOUL_TOKEN === 'string' && window.__SOUL_TOKEN) {
    headers['X-Soul-Token'] = window.__SOUL_TOKEN;
  }
  const res = await fetch(url, {
    method: 'POST',
    headers,
    body: JSON.stringify(payload),
  });
  let data = null;
  try {
    data = await res.json();
  } catch {
    data = null;
  }
  if (!res.ok) {
    return {
      ok: false,
      status: res.status,
      error: (data && (data.error || data.message)) || `HTTP ${res.status}`,
      audit: data && data.audit,
      findings: data && data.findings,
      data,
    };
  }
  return data || { ok: true };
}

async function defaultFetchText(url) {
  if (typeof fetch !== 'function') return null;
  const headers = { Accept: 'application/json' };
  if (typeof window !== 'undefined' && typeof window.__SOUL_TOKEN === 'string' && window.__SOUL_TOKEN) {
    headers['X-Soul-Token'] = window.__SOUL_TOKEN;
  }
  const res = await fetch(url, { method: 'GET', headers, cache: 'no-store' });
  if (!res || !res.ok) return null;
  return res.text();
}

function triggerClientDownload(doc, filename, jsonText) {
  if (!doc || typeof Blob === 'undefined' || typeof URL === 'undefined' || typeof URL.createObjectURL !== 'function') {
    return false;
  }
  const blob = new Blob([jsonText], { type: 'application/json;charset=utf-8' });
  const href = URL.createObjectURL(blob);
  const a = doc.createElement('a');
  a.setAttribute('href', href);
  a.setAttribute('download', filename);
  if (doc.body && typeof doc.body.appendChild === 'function') {
    doc.body.appendChild(a);
    if (typeof a.click === 'function') a.click();
    if (typeof a.remove === 'function') a.remove();
  }
  if (typeof URL.revokeObjectURL === 'function') {
    setTimeout(() => URL.revokeObjectURL(href), 500);
  }
  return true;
}

function readFileAsDataUri(file) {
  return new Promise((resolve, reject) => {
    if (typeof FileReader !== 'undefined') {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result || ''));
      reader.onerror = () => reject(new Error('文件读取失败'));
      reader.readAsDataURL(file);
      return;
    }
    if (typeof file.arrayBuffer === 'function' && typeof Buffer !== 'undefined') {
      file.arrayBuffer().then((ab) => {
        const mime = file.type || 'image/webp';
        resolve(`data:${mime};base64,${Buffer.from(ab).toString('base64')}`);
      }, reject);
      return;
    }
    reject(new Error('当前环境不支持读取二进制图片'));
  });
}

// ── Main Studio Mount Entry ─────────────────────────────────────────────────

export function mountThemeStudio(container, options = {}) {
  if (!container) {
    throw new Error('mountThemeStudio requires a valid container element');
  }
  const doc = options.document || container.ownerDocument || (typeof document !== 'undefined' ? document : null);
  if (!doc) {
    throw new Error('mountThemeStudio requires a document instance');
  }

  ensureStudioStyles(doc);

  const apiPostFn = typeof options.apiPost === 'function' ? options.apiPost : defaultApiPost;
  const fetchTextFn = typeof options.fetchText === 'function' ? options.fetchText : defaultFetchText;
  const onToast = typeof options.onToast === 'function' ? options.onToast : () => {};
  const onThemeImported = typeof options.onThemeImported === 'function' ? options.onThemeImported : () => {};

  const state = createDefaultStudioState(options.baseTheme || null, doc);
  let activeSlotTab = 'identity'; // 'identity' | 'palette' | 'surface' | 'creative'
  let selectedIconKind = STUDIO_ICON_KINDS[0];
  let statusNotice = { kind: 'info', text: 'Theme Creation Studio v1.1 已就绪：修改任意参数即时刷新三红线体检与四档密度预览。' };
  let lastImportAudit = null;
  const activeObjectUrls = [];

  function revokeObjectUrls() {
    while (activeObjectUrls.length > 0) {
      const u = activeObjectUrls.pop();
      if (typeof URL !== 'undefined' && typeof URL.revokeObjectURL === 'function') {
        try { URL.revokeObjectURL(u); } catch {}
      }
    }
  }

  function setStatus(kind, text) {
    statusNotice = { kind, text };
    renderStatusBar();
  }

  // Root structure
  const root = el(doc, 'div', { className: 'ts-root', attrs: { 'data-theme-studio': 'v1.1' } });
  const headerEl = el(doc, 'div', { className: 'ts-header' });
  const dropzoneEl = el(doc, 'div', { className: 'ts-dropzone', attrs: { 'data-studio-dropzone': '1', role: 'button', tabindex: '0' } });
  const statusBarEl = el(doc, 'div', { className: 'ts-status-bar', attrs: { 'data-studio-status': '1' } });
  const workspaceEl = el(doc, 'div', { className: 'ts-workspace' });

  const editorPanel = el(doc, 'section', { className: 'ts-panel', attrs: { 'aria-label': '四槽位主题编辑器' } });
  const previewPanel = el(doc, 'section', { className: 'ts-panel', attrs: { 'aria-label': '实时四档密度预览' } });
  const auditPanel = el(doc, 'section', { className: 'ts-panel', attrs: { 'aria-label': '三红线实时审核仪' } });

  workspaceEl.appendChild(editorPanel);
  workspaceEl.appendChild(previewPanel);
  workspaceEl.appendChild(auditPanel);

  root.appendChild(headerEl);
  root.appendChild(dropzoneEl);
  root.appendChild(statusBarEl);
  root.appendChild(workspaceEl);

  if (typeof container.replaceChildren === 'function') {
    container.replaceChildren(root);
  } else {
    while (container.firstChild) container.removeChild(container.firstChild);
    container.appendChild(root);
  }

  // ── Header Actions ────────────────────────────────────────────────────────
  function renderHeader() {
    const titleGroup = el(doc, 'div', {}, [
      el(doc, 'h2', { className: 'ts-header-title' }, [
        el(doc, 'span', { text: 'Theme Creation Studio' }),
        el(doc, 'span', { className: 'ts-badge ok', text: '.soultheme v1.1' }),
        el(doc, 'span', { className: 'ts-badge', text: '免重编译热加载' }),
      ]),
      el(doc, 'p', {
        className: 'ts-header-sub',
        text: '视觉不设限，协议只定槽位与红线 · 支持 7 种表面材质、字体许可隔离、安全 SVG 图标与多槽位竖图防裁头构图',
      }),
    ]);

    const btnExport = el(doc, 'button', {
      type: 'button',
      className: 'as-btn as-btn-primary',
      text: '一键导出 .soultheme',
      attrs: { 'data-studio-action': 'export' },
      on: { click: handleExportSoultheme },
    });

    const btnPreparePr = el(doc, 'button', {
      type: 'button',
      className: 'as-btn',
      text: '生成本地 PR 包',
      attrs: { 'data-studio-action': 'prepare-pr' },
      on: { click: () => handleSubmitPr('prepare') },
    });

    const btnSubmitPr = el(doc, 'button', {
      type: 'button',
      className: 'as-btn as-btn-primary',
      text: '一键提交社区 PR',
      attrs: { 'data-studio-action': 'submit-pr' },
      on: { click: () => handleSubmitPr('github') },
    });

    const actions = el(doc, 'div', { className: 'ts-actions' }, [btnExport, btnPreparePr, btnSubmitPr]);
    replaceChildrenSafe(headerEl, [titleGroup, actions]);
  }

  // ── Drag-and-Drop .soultheme Import Zone (P1-02 + P1-05 + P1-08 + P2-03) ──
  async function handleImportRawText(rawText, sourceLabel = '文件') {
    let parsed;
    try {
      // P1-05: Reject duplicate JSON keys at the very first parse boundary before upload!
      parsed = parseJsonRejectDuplicateKeys(String(rawText || '').trim());
    } catch (err) {
      const isDup = err && err.code === 'DUPLICATE_JSON_KEY';
      const code = isDup ? 'IMPORT_DUPLICATE_JSON_KEY' : 'IMPORT_JSON_PARSE';
      const errPath = (isDup && err.jsonPath) || '/';
      lastImportAudit = normalizeAuditReport({
        ok: false,
        error: isDup ? err.message : `JSON 解析失败：${err.message}`,
        audit: {
          status: 'fail',
          redlines: { readability: 'fail', security: 'fail', responsive: 'fail' },
          findings: [{ redline: 'security', code, severity: 'blocker', path: errPath, message: isDup ? err.message : `JSON 解析失败：${err.message}` }],
        },
      });
      setStatus('bad', isDup ? `导入 ${sourceLabel} 失败：${err.message}` : `导入 ${sourceLabel} 失败：无效的 JSON 格式`);
      renderAuditPanel();
      return { ok: false, error: isDup ? 'DUPLICATE_JSON_KEY' : 'INVALID_JSON', audit: lastImportAudit };
    }

    const candidateManifest = parsed && parsed.manifest && typeof parsed.manifest === 'object' ? parsed.manifest : parsed;
    const preAudit = evaluateDraftThreeRedlines(
      parsed && parsed.manifest ? parsed : { manifest: candidateManifest, assets: (parsed && parsed.assets) || {} },
      { profile: 'local' }
    );

    // P1-24: Preserve canonical top-level envelope (`agentsoul.soultheme/v1.1`, `agentsoul.soultheme/v1`,
    // `agentsoul.theme/v1.1`, `agentsoul.theme/v1`) directly — NEVER wrap a direct manifest into `{ manifest }`!
    const hasTopSchema = Boolean(parsed && typeof parsed.schema === 'string' && parsed.schema.trim());
    const payload = hasTopSchema || (parsed && parsed.manifest && typeof parsed.manifest === 'object')
      ? { ...parsed, requireAuditPass: true }
      : { ...candidateManifest, schema: 'agentsoul.theme/v1.1', requireAuditPass: true };
    const res = await apiPostFn('/api/themes/import', payload);

    // P1-08 & P2-03: Check both HTTP ok AND server audit status via unified adapter
    const serverAudit = (res && res.data && res.data.audit) || (res && res.audit) || null;
    const serverAuditFailed = Boolean(serverAudit && (serverAudit.ok === false || serverAudit.status === 'fail'));
    if (!res || res.ok === false || serverAuditFailed) {
      lastImportAudit = normalizeAuditReport(res, { ...preAudit, status: 'fail' });
      setStatus('bad', `导入未通过：${(res && res.error) || '请查看右侧三红线结构化报告'}`);
      onToast('主题导入未通过门禁', 'bad');
      renderAuditPanel();
      return { ok: false, audit: lastImportAudit };
    }

    lastImportAudit = null;
    loadManifestIntoState(candidateManifest, parsed && parsed.assets);
    setStatus('ok', `已通过门禁并导入主题「${state.name}」(${state.id})`);
    onToast(`已导入主题「${state.name}」`, 'ok');
    onThemeImported(res);
    renderAll();
    return { ok: true, res };
  }

  function loadManifestIntoState(m, assets = {}) {
    if (!m || typeof m !== 'object') return;
    if (m.id) state.id = String(m.id);
    if (m.name || (m.meta && m.meta.name)) state.name = String(m.name || m.meta.name);
    if (m.shortLabel || (m.meta && m.meta.shortLabel)) state.shortLabel = String(m.shortLabel || m.meta.shortLabel);
    if (m.subtitle || (m.meta && m.meta.subtitle)) state.subtitle = String(m.subtitle || m.meta.subtitle);
    if (m.author) state.author = String(m.author);
    if (m.license) state.license = String(m.license);
    if (m.colorScheme === 'light' || m.colorScheme === 'dark') state.colorScheme = m.colorScheme;
    const t = m.tokens || m.palette || {};
    if (t.surface && t.surface.canvas) state.tokens.canvas = t.surface.canvas;
    if (t.surface && t.surface.card) state.tokens.card = t.surface.card;
    if (t.text && t.text.primary) state.tokens.textPrimary = t.text.primary;
    if (t.text && t.text.secondary) state.tokens.textSecondary = t.text.secondary;
    if (t.accent && t.accent.primary) state.tokens.accentPrimary = t.accent.primary;
    if (t.accent && t.accent.secondary) state.tokens.accentSecondary = t.accent.secondary;
    if (t.border && t.border.default) state.tokens.borderDefault = t.border.default;
    if (m.surface && typeof m.surface === 'object') {
      if (STUDIO_SURFACE_STYLES.some((x) => x.id === m.surface.style)) state.surface.style = m.surface.style;
      if (Number.isFinite(Number(m.surface.radiusPx))) state.surface.radiusPx = clampNum(m.surface.radiusPx, 0, 36, 14);
      if (Number.isFinite(Number(m.surface.glassBlurPx))) state.surface.glassBlurPx = clampNum(m.surface.glassBlurPx, 0, 48, 16);
      if (Number.isFinite(Number(m.surface.borderWidthPx))) state.surface.borderWidthPx = clampNum(m.surface.borderWidthPx, 0.5, 4, 1);
      if (Number.isFinite(Number(m.surface.chamferPx))) state.surface.chamferPx = clampNum(m.surface.chamferPx, 0, 24, 0);
      if (Number.isFinite(Number(m.surface.doubleRimInsetPx))) state.surface.doubleRimInsetPx = clampNum(m.surface.doubleRimInsetPx, 0, 12, 0);
      if (Number.isFinite(Number(m.surface.noiseAmount))) state.surface.noiseAmount = clampNum(m.surface.noiseAmount, 0, 0.2, 0.03);
      state.surface.floatingIsland = Boolean(m.surface.floatingIsland);
    }
    if (m.typography && typeof m.typography === 'object') {
      if (m.typography.displayFont) state.typography.displayFont = String(m.typography.displayFont);
      if (m.typography.bodyFont) state.typography.bodyFont = String(m.typography.bodyFont);
      if (m.typography.monoFont) state.typography.monoFont = String(m.typography.monoFont);
      if (Number.isFinite(Number(m.typography.scale))) state.typography.scale = clampNum(m.typography.scale, 0.85, 1.35, 1.0);
      if (Array.isArray(m.typography.localFontHints) && m.typography.localFontHints[0] && m.typography.localFontHints[0].envVar) {
        const ev = String(m.typography.localFontHints[0].envVar);
        if (ALLOWED_FONT_ENV_VARS.includes(ev)) state.typography.localFontEnvVar = ev;
      }
      // P1-13 & P2-08: Hydrate ALL embeddedFonts + license texts losslessly from imported `.soultheme`
      if (Array.isArray(m.typography.embeddedFonts) && m.typography.embeddedFonts.length > 0) {
        const hydrated = [];
        for (const ef of m.typography.embeddedFonts) {
          if (!ef || typeof ef !== 'object') continue;
          const role = ['display', 'body', 'mono'].includes(ef.role) ? ef.role : 'display';
          const format = ef.format === 'otf' ? 'otf' : 'ttf';
          const dataUri = (ef.source && assets && typeof assets[ef.source] === 'string') ? assets[ef.source] : '';
          const licenseText = (ef.licenseFile && assets && typeof assets[ef.licenseFile] === 'string')
            ? decodeUtf8TextDataUri(assets[ef.licenseFile])
            : '';
          hydrated.push({
            id: String(ef.id || `studio-${role}-font`).trim(),
            role,
            source: String(ef.source || '').trim(),
            format,
            sha256: typeof ef.sha256 === 'string' ? ef.sha256.trim().toLowerCase() : '',
            license: typeof ef.license === 'string' ? ef.license.trim() : 'OFL-1.1',
            licenseFile: typeof ef.licenseFile === 'string' ? ef.licenseFile.trim() : '',
            licenseNotice: typeof ef.licenseNotice === 'string' ? ef.licenseNotice : '',
            commercialAllowed: ef.commercialAllowed !== undefined ? Boolean(ef.commercialAllowed) : undefined,
            redistributionAllowed: ef.redistributionAllowed !== undefined ? Boolean(ef.redistributionAllowed) : undefined,
            dataUri,
            licenseText,
          });
        }
        state.typography.embeddedFonts = hydrated;
        const first = hydrated[0];
        if (first) {
          state.typography.embeddedFontAttached = true;
          state.typography.embeddedFontRole = first.role;
          state.typography.embeddedFontFormat = first.format;
          if (first.license && FONT_LICENSE_OPTIONS.some((x) => x.id === first.license)) {
            state.typography.fontLicense = first.license;
          }
          state.typography.embeddedFontSha256 = first.sha256;
          state.typography.licenseNotice = first.licenseNotice || state.typography.licenseNotice;
          state.typography.embeddedFontDataUri = first.dataUri;
          state.typography.embeddedFontLicenseText = first.licenseText;
        }
      } else {
        state.typography.embeddedFonts = [];
        state.typography.embeddedFontAttached = false;
        state.typography.embeddedFontDataUri = '';
        state.typography.embeddedFontSha256 = '';
        state.typography.embeddedFontLicenseText = '';
      }
    }
    // P1-02: Decode protocol Base64 Data URI (or inline SVG) back to clean SVG XML for editing
    if (m.iconOverrides && typeof m.iconOverrides === 'object') {
      state.iconOverrides = {};
      for (const [k, ref] of Object.entries(m.iconOverrides)) {
        if (!STUDIO_ICON_KINDS.includes(k)) continue;
        const assetVal = (assets && typeof assets[ref] === 'string') ? assets[ref] : (typeof ref === 'string' ? ref : '');
        const decodedXml = decodeSvgAssetValue(assetVal);
        if (decodedXml) {
          const check = sanitizeSvgMarkup(decodedXml);
          if (check.ok) state.iconOverrides[k] = check.sanitized;
        }
      }
    }
    // P1-03: Hydrate per-slot sceneConfigs independently
    state.sceneSlots.slots = createInitialSceneSlotsMap(state.tokens.canvas);
    const inScenes = m.sceneSlots || m.stageIllustrations;
    if (inScenes && typeof inScenes === 'object') {
      for (const def of STUDIO_SCENE_SLOTS) {
        const spec = inScenes[def.id];
        if (!spec || typeof spec !== 'object') continue;
        const assetRef = spec.asset || spec.image || '';
        const dataUri = (assets && typeof assets[assetRef] === 'string') ? assets[assetRef] : '';
        const fp = Array.isArray(spec.focalPoint)
          ? { x: spec.focalPoint[0], y: spec.focalPoint[1] }
          : (spec.focalPoint || {});
        const an = Array.isArray(spec.anchor)
          ? { x: spec.anchor[0], y: spec.anchor[1] }
          : (spec.anchor || {});
        state.sceneSlots.slots[def.id] = {
          ...createEmptySceneSlotConfig(state.tokens.canvas),
          assetDataUri: dataUri,
          assetName: assetRef,
          fit: spec.fit === 'contain' || spec.fit === 'cover' ? spec.fit : 'safe-cover',
          focalX: clamp01(fp.x, 0.5),
          focalY: clamp01(fp.y, 0.22),
          anchorX: clamp01(an.x, 0.5),
          anchorY: clamp01(an.y, 0.5),
          negativeSpaceFill: (spec.fill && spec.fill.color) || spec.negativeSpaceFill || state.tokens.canvas,
        };
      }
    }
  }

  function renderDropzone() {
    const fileInput = el(doc, 'input', {
      type: 'file',
      attrs: { accept: '.soultheme,.json,.agentsoul-theme.json,application/json', style: 'display:none', 'data-studio-import-input': '1' },
      on: {
        change: async (e) => {
          const f = e.target && e.target.files && e.target.files[0];
          if (f && typeof f.text === 'function') {
            await handleImportRawText(await f.text(), f.name || '.soultheme');
          }
          if (e.target) e.target.value = '';
        },
      },
    });

    const left = el(doc, 'div', {}, [
      el(doc, 'div', { className: 'ts-drop-title', text: '拖入 .soultheme v1.1 主题包或点击导入（自动过三红线审核）' }),
      el(doc, 'div', { className: 'ts-drop-sub', text: '校验 JSON 结构并调用 POST /api/themes/import；未通过时在右侧展示结构化三红线报告' }),
    ]);

    const pickBtn = el(doc, 'button', {
      type: 'button',
      className: 'as-btn as-btn-sm',
      text: '选择 .soultheme 文件',
      on: {
        click: (e) => {
          e.stopPropagation();
          if (typeof fileInput.click === 'function') fileInput.click();
        },
      },
    });

    replaceChildrenSafe(dropzoneEl, [left, pickBtn, fileInput]);
  }

  dropzoneEl.addEventListener('click', () => {
    const inp = dropzoneEl.querySelector('input[data-studio-import-input]');
    if (inp && typeof inp.click === 'function') inp.click();
  });
  dropzoneEl.addEventListener('dragover', (e) => {
    e.preventDefault();
    dropzoneEl.classList.add('is-over');
  });
  dropzoneEl.addEventListener('dragleave', () => dropzoneEl.classList.remove('is-over'));
  dropzoneEl.addEventListener('drop', async (e) => {
    e.preventDefault();
    dropzoneEl.classList.remove('is-over');
    const f = e.dataTransfer && e.dataTransfer.files && e.dataTransfer.files[0];
    if (f && typeof f.text === 'function') {
      await handleImportRawText(await f.text(), f.name || '.soultheme');
    }
  });

  // ── Export & Community PR Handlers (P1-01) ────────────────────────────────
  async function handleExportSoultheme() {
    const pkg = buildSoulthemeDraft(state, { forPr: false });
    const audit = evaluateDraftThreeRedlines(pkg, { profile: 'package' });
    if (audit.staticStatus === 'fail') {
      setStatus('bad', `导出受阻：发现 ${audit.summary.blockers} 项红线阻断，请先按右侧报告修复`);
      renderAuditPanel();
      return { ok: false, audit };
    }
    const res = await apiPostFn('/api/themes/package', {
      protocol: '1.1',
      manifest: pkg.manifest,
      assets: pkg.assets,
    });
    const filename = (res && res.fileName) || `${pkg.manifest.id || 'custom-theme'}.soultheme`;

    if (!res || res.ok === false) {
      lastImportAudit = normalizeAuditReport(res, audit);
      setStatus('bad', `打包失败：${(res && res.error) || '服务端打包接口不可达，无法生成带 SHA-256 的标准 .soultheme 包'}`);
      onToast((res && res.error) || '导出 .soultheme 失败', 'bad');
      renderAuditPanel();
      return { ok: false, error: (res && res.error) || 'PACKAGE_FAILED', audit: lastImportAudit };
    }

    // P1-01: Must download the server-packaged artifact carrying a verified `sha256`!
    let verifiedPackageText = '';
    if (res.package && typeof res.package === 'object' && typeof res.package.sha256 === 'string' && res.package.sha256.length === 64) {
      verifiedPackageText = JSON.stringify(res.package, null, 2);
    } else if (typeof res.downloadUrl === 'string' && res.downloadUrl.trim()) {
      const fetched = await fetchTextFn(res.downloadUrl);
      if (fetched) {
        try {
          const parsedFetched = JSON.parse(fetched);
          if (parsedFetched && typeof parsedFetched.sha256 === 'string' && parsedFetched.sha256.length === 64) {
            verifiedPackageText = fetched;
          }
        } catch {
          verifiedPackageText = '';
        }
      }
    }

    if (!verifiedPackageText) {
      setStatus('bad', '服务端未返回包含 64 位 SHA-256 的完整 .soultheme 包，已阻止下载无校验和文件');
      onToast('无法获取带 SHA-256 的标准主题包', 'bad');
      return { ok: false, error: 'PACKAGE_SHA256_UNAVAILABLE', res };
    }

    triggerClientDownload(doc, filename, verifiedPackageText);
    setStatus('ok', `已打包并导出带 SHA-256 摘要的 ${filename}`);
    onToast(`已导出 ${filename}`, 'ok');
    return { ok: true, filename, sha256: res.sha256 || null, res };
  }

  async function handleSubmitPr(mode) {
    const pkg = buildSoulthemeDraft(state, { forPr: true });
    const audit = evaluateDraftThreeRedlines(pkg, { profile: 'community' });
    if (audit.prBlocked) {
      const firstBlocker = audit.findings.find((f) => f.severity === 'blocker');
      const firstMsg = firstBlocker ? firstBlocker.message : '三红线审核未通过';
      setStatus('bad', `社区 PR 已阻断（${audit.summary.blockers} 项阻断）：${firstMsg}`);
      onToast('社区 PR 门禁未通过', 'bad');
      renderAuditPanel();
      return { ok: false, blocked: true, audit };
    }

    const endpoint = mode === 'prepare' ? '/api/themes/prepare-pr' : '/api/github/theme-pr';
    const body = mode === 'prepare'
      ? { manifest: pkg.manifest, assets: pkg.assets }
      : {
          themeId: pkg.manifest.id,
          manifest: pkg.manifest,
          assets: pkg.assets,
          title: `feat(themes): add community theme "${pkg.manifest.name}" (${pkg.manifest.id})`,
          summary: pkg.manifest.subtitle,
        };
    const res = await apiPostFn(endpoint, body);
    if (!res || res.ok === false) {
      lastImportAudit = normalizeAuditReport(res, audit);
      setStatus('bad', `PR 提交未完成：${(res && res.error) || '请检查服务端与 gh 登录状态'}`);
      onToast((res && res.error) || 'PR 请求失败', 'bad');
      renderAuditPanel();
      return { ok: false, res };
    }
    setStatus('ok', mode === 'prepare' ? '已生成脱敏本地 PR 投稿包' : '已通过三红线门禁并提交社区主题 PR');
    onToast(mode === 'prepare' ? 'PR 投稿包已生成' : '主题 PR 已发起', 'ok');
    return { ok: true, res };
  }

  // ── 4-Slot Editor Panel ───────────────────────────────────────────────────
  function renderEditorPanel() {
    const slotDefs = [
      { id: 'identity', label: '1 · 身份许可' },
      { id: 'palette', label: '2 · 语义色板' },
      { id: 'surface', label: '3 · 7材质与几何' },
      { id: 'creative', label: '4 · 创意扩展 v1.1' },
    ];

    const tabBar = el(doc, 'div', { className: 'ts-slot-tabs', attrs: { role: 'tablist' } }, slotDefs.map((d) =>
      el(doc, 'button', {
        type: 'button',
        className: `ts-slot-btn${activeSlotTab === d.id ? ' active' : ''}`,
        text: d.label,
        attrs: { 'data-studio-slot': d.id, role: 'tab', 'aria-selected': activeSlotTab === d.id ? 'true' : 'false' },
        on: {
          click: () => {
            activeSlotTab = d.id;
            renderEditorPanel();
          },
        },
      })
    ));

    const body = el(doc, 'div', { className: 'ts-field-grid' });
    if (activeSlotTab === 'identity') {
      renderIdentitySlot(body);
    } else if (activeSlotTab === 'palette') {
      renderPaletteSlot(body);
    } else if (activeSlotTab === 'surface') {
      renderSurfaceSlot(body);
    } else {
      renderCreativeSlot(body);
    }

    replaceChildrenSafe(editorPanel, [tabBar, body]);
  }

  function addTextField(parent, labelText, value, onInput, opts = {}) {
    const wrap = el(doc, 'div', { className: `ts-field${opts.full ? ' is-full' : ''}` }, [
      el(doc, 'label', { className: 'ts-label', text: labelText }),
      el(doc, 'input', {
        type: 'text',
        className: 'as-input',
        value,
        placeholder: opts.placeholder || '',
        attrs: opts.dataAttr ? { [opts.dataAttr]: '1' } : {},
        on: {
          input: (e) => {
            onInput(e.target.value);
            renderPreviewPanel();
            renderAuditPanel();
          },
        },
      }),
    ]);
    parent.appendChild(wrap);
  }

  function renderIdentitySlot(parent) {
    addTextField(parent, '主题 ID (slug)', state.id, (v) => { state.id = v; }, { placeholder: 'my-aurora-theme', dataAttr: 'data-studio-id' });
    addTextField(parent, '主题名称', state.name, (v) => { state.name = v; }, { placeholder: '星海书房' });
    addTextField(parent, '短标签', state.shortLabel, (v) => { state.shortLabel = v; }, { placeholder: '星海' });
    addTextField(parent, '公开署名', state.author, (v) => { state.author = v; }, { placeholder: 'Community' });
    addTextField(parent, '主题简介', state.subtitle, (v) => { state.subtitle = v; }, { full: true, placeholder: '简述配色氛围与适用场景' });

    const schemeSel = el(doc, 'select', {
      className: 'as-select',
      attrs: { 'data-studio-scheme': '1' },
      on: {
        change: (e) => {
          state.colorScheme = e.target.value === 'light' ? 'light' : 'dark';
          renderPreviewPanel();
          renderAuditPanel();
        },
      },
    }, [
      el(doc, 'option', { value: 'dark', text: '深色极性 (dark)', attrs: state.colorScheme === 'dark' ? { selected: 'selected' } : {} }),
      el(doc, 'option', { value: 'light', text: '浅色极性 (light)', attrs: state.colorScheme === 'light' ? { selected: 'selected' } : {} }),
    ]);

    const licSel = el(doc, 'select', {
      className: 'as-select',
      on: {
        change: (e) => {
          state.license = e.target.value;
          renderAuditPanel();
        },
      },
    }, ['MIT', 'Apache-2.0', 'CC-BY-4.0', 'CC0-1.0', 'Local-Private'].map((lic) =>
      el(doc, 'option', { value: lic, text: lic, attrs: state.license === lic ? { selected: 'selected' } : {} })
    ));

    parent.appendChild(el(doc, 'div', { className: 'ts-field' }, [el(doc, 'label', { className: 'ts-label', text: '明暗极性' }), schemeSel]));
    parent.appendChild(el(doc, 'div', { className: 'ts-field' }, [el(doc, 'label', { className: 'ts-label', text: '主题许可 (SPDX)' }), licSel]));
  }

  function renderPaletteSlot(parent) {
    const colorDefs = [
      { key: 'canvas', label: '画布底色 (surface.canvas)' },
      { key: 'card', label: '卡片表面 (surface.card)' },
      { key: 'textPrimary', label: '主正文 (text.primary)' },
      { key: 'textSecondary', label: '次正文 (text.secondary)' },
      { key: 'accentPrimary', label: '主强调色 (accent.primary)' },
      { key: 'accentSecondary', label: '辅强调色 (accent.secondary)' },
      { key: 'borderDefault', label: '默认边框 (border.default)' },
    ];

    for (const def of colorDefs) {
      const hexInput = el(doc, 'input', {
        type: 'text',
        className: 'as-input as-mono',
        value: state.tokens[def.key],
        attrs: { 'data-studio-token': def.key },
        on: {
          input: (e) => {
            state.tokens[def.key] = e.target.value;
            renderPreviewPanel();
            renderAuditPanel();
          },
        },
      });
      const colorPicker = el(doc, 'input', {
        type: 'color',
        className: 'ts-color-swatch-input',
        value: /^#[0-9a-f]{6}$/i.test(state.tokens[def.key]) ? state.tokens[def.key] : state.tokens.accentPrimary,
        on: {
          input: (e) => {
            state.tokens[def.key] = e.target.value.toUpperCase();
            hexInput.value = state.tokens[def.key];
            renderPreviewPanel();
            renderAuditPanel();
          },
        },
      });
      parent.appendChild(el(doc, 'div', { className: 'ts-field' }, [
        el(doc, 'label', { className: 'ts-label', text: def.label }),
        el(doc, 'div', { className: 'ts-color-ctrl' }, [colorPicker, hexInput]),
      ]));
    }
  }

  function addSliderField(parent, labelText, val, min, max, step, unit, onChange, dataAttr) {
    const readout = el(doc, 'span', { className: 'ts-val', text: `${val}${unit}` });
    const slider = el(doc, 'input', {
      type: 'range',
      className: 'tc-range',
      value: String(val),
      attrs: { min: String(min), max: String(max), step: String(step), ...(dataAttr ? { [dataAttr]: '1' } : {}) },
      on: {
        input: (e) => {
          const num = Number(e.target.value);
          readout.textContent = `${num}${unit}`;
          onChange(num);
          renderPreviewPanel();
          renderAuditPanel();
        },
      },
    });
    parent.appendChild(el(doc, 'div', { className: 'ts-field' }, [
      el(doc, 'label', { className: 'ts-label' }, [el(doc, 'span', { text: labelText }), readout]),
      slider,
    ]));
  }

  function renderSurfaceSlot(parent) {
    const surfGrid = el(doc, 'div', { className: 'ts-surface-grid' }, STUDIO_SURFACE_STYLES.map((st) =>
      el(doc, 'button', {
        type: 'button',
        className: `ts-surface-btn${state.surface.style === st.id ? ' active' : ''}`,
        text: `${st.label} (${st.id})`,
        title: st.desc,
        attrs: { 'data-studio-surface': st.id },
        on: {
          click: () => {
            state.surface.style = st.id;
            renderEditorPanel();
            renderPreviewPanel();
            renderAuditPanel();
          },
        },
      })
    ));
    parent.appendChild(el(doc, 'div', { className: 'ts-field is-full' }, [
      el(doc, 'label', { className: 'ts-label', text: '7 种表面材质 (SurfaceStyle)' }),
      surfGrid,
    ]));

    addSliderField(parent, '圆角半径 (radiusPx)', state.surface.radiusPx, 0, 36, 1, 'px', (v) => { state.surface.radiusPx = v; }, 'data-studio-radius');
    addSliderField(parent, '玻璃模糊 (glassBlurPx)', state.surface.glassBlurPx, 0, 48, 1, 'px', (v) => { state.surface.glassBlurPx = v; }, 'data-studio-blur');
    addSliderField(parent, '边线宽度 (borderWidthPx)', state.surface.borderWidthPx, 0.5, 4, 0.5, 'px', (v) => { state.surface.borderWidthPx = v; });
    addSliderField(parent, '战术斜切 (chamferPx)', state.surface.chamferPx, 0, 24, 1, 'px', (v) => { state.surface.chamferPx = v; });
    addSliderField(parent, '双线内缩 (doubleRimInsetPx)', state.surface.doubleRimInsetPx, 0, 12, 0.5, 'px', (v) => { state.surface.doubleRimInsetPx = v; });
    addSliderField(parent, '微噪点 (noiseAmount)', state.surface.noiseAmount, 0, 0.2, 0.01, '', (v) => { state.surface.noiseAmount = v; });

    const islandChk = el(doc, 'input', {
      type: 'checkbox',
      attrs: state.surface.floatingIsland ? { checked: 'checked' } : {},
      on: {
        change: (e) => {
          state.surface.floatingIsland = Boolean(e.target.checked);
          renderPreviewPanel();
        },
      },
    });
    parent.appendChild(el(doc, 'label', { className: 'ts-field is-full ts-label' }, [
      el(doc, 'span', {}, [islandChk, el(doc, 'span', { text: ' 启用悬浮灵动岛顶栏 (floatingIsland)' })]),
    ]));
  }

  function renderCreativeSlot(parent) {
    // 1. Typography + 1:1 Role-Mapped Local Font Env Hint + Explicit License Selector
    addTextField(parent, '展示字体族 (displayFont)', state.typography.displayFont, (v) => { state.typography.displayFont = v; });
    addTextField(parent, '正文字体族 (bodyFont)', state.typography.bodyFont, (v) => { state.typography.bodyFont = v; });
    addTextField(parent, '等宽字体族 (monoFont)', state.typography.monoFont, (v) => { state.typography.monoFont = v; });

    const envSel = el(doc, 'select', {
      className: 'as-select',
      attrs: { 'data-studio-font-env': '1' },
      on: {
        change: (e) => {
          state.typography.localFontEnvVar = e.target.value;
          renderAuditPanel();
        },
      },
    }, [
      el(doc, 'option', { value: '', text: '不指定本机环境变量' }),
      ...ALLOWED_FONT_ENV_VARS.map((ev) =>
        el(doc, 'option', {
          value: ev,
          text: `${ev} (${ENV_VAR_TO_FONT_ROLE[ev]})`,
          attrs: state.typography.localFontEnvVar === ev ? { selected: 'selected' } : {},
        })
      ),
    ]);
    parent.appendChild(el(doc, 'div', { className: 'ts-field' }, [
      el(doc, 'label', { className: 'ts-label', text: '本机字体环境变量提示（角色一一绑定）' }),
      envSel,
    ]));

    const licSel = el(doc, 'select', {
      className: 'as-select',
      attrs: { 'data-studio-font-license': '1' },
      on: {
        change: (e) => {
          state.typography.fontLicense = e.target.value;
          renderEditorPanel();
          renderAuditPanel();
        },
      },
    }, FONT_LICENSE_OPTIONS.map((opt) =>
      el(doc, 'option', { value: opt.id, text: opt.label, attrs: state.typography.fontLicense === opt.id ? { selected: 'selected' } : {} })
    ));
    parent.appendChild(el(doc, 'div', { className: 'ts-field is-full' }, [
      el(doc, 'label', { className: 'ts-label', text: '字体版权与再分发许可（PR 门禁必检）' }),
      licSel,
    ]));

    // P1-13: Embedded Font authoring UI (binary upload + SHA-256 + license text)
    const activeLicOpt = FONT_LICENSE_OPTIONS.find((x) => x.id === state.typography.fontLicense) || FONT_LICENSE_OPTIONS[0];
    if (activeLicOpt.embedsFont) {
      const embedToggle = el(doc, 'input', {
        type: 'checkbox',
        attrs: {
          'data-studio-embed-font-toggle': '1',
          ...(state.typography.embeddedFontAttached ? { checked: 'checked' } : {}),
        },
        on: {
          change: (e) => {
            state.typography.embeddedFontAttached = Boolean(e.target.checked);
            renderEditorPanel();
            renderAuditPanel();
          },
        },
      });
      parent.appendChild(el(doc, 'label', { className: 'ts-field is-full ts-label' }, [
        el(doc, 'span', {}, [embedToggle, el(doc, 'span', { text: ' 在主题包内嵌入字体文件（embeddedFonts · 需提供字体文件、SHA-256 与许可正文）' })]),
      ]));

      if (state.typography.embeddedFontAttached) {
        const roleSel = el(doc, 'select', {
          className: 'as-select',
          attrs: { 'data-studio-embed-font-role': '1' },
          on: {
            change: (e) => {
              state.typography.embeddedFontRole = e.target.value;
              if (Array.isArray(state.typography.embeddedFonts) && state.typography.embeddedFonts[0]) {
                state.typography.embeddedFonts[0].role = e.target.value;
              }
              renderAuditPanel();
            },
          },
        }, [
          el(doc, 'option', { value: 'display', text: 'display（展示标题）', attrs: state.typography.embeddedFontRole === 'display' ? { selected: 'selected' } : {} }),
          el(doc, 'option', { value: 'body', text: 'body（正文）', attrs: state.typography.embeddedFontRole === 'body' ? { selected: 'selected' } : {} }),
          el(doc, 'option', { value: 'mono', text: 'mono（等宽代码）', attrs: state.typography.embeddedFontRole === 'mono' ? { selected: 'selected' } : {} }),
        ]);

        const fontFileInput = el(doc, 'input', {
          type: 'file',
          attrs: { accept: '.ttf,.otf', style: 'display:none', 'data-studio-font-file': '1' },
          on: {
            change: async (e) => {
              const f = e.target && e.target.files && e.target.files[0];
              if (f) {
                try {
                  const extMatch = /\.(ttf|otf)$/i.exec(f.name || '');
                  if (!extMatch) {
                    setStatus('bad', '内嵌字体仅支持 .ttf / .otf 格式');
                    if (e.target) e.target.value = '';
                    return;
                  }
                  const fmt = extMatch[1].toLowerCase();
                  const dataUri = await readFileAsDataUri(f);
                  let sha = '';
                  if (typeof f.arrayBuffer === 'function') {
                    const ab = await f.arrayBuffer();
                    sha = await computeArrayBufferSha256Hex(ab);
                  }
                  state.typography.embeddedFontFormat = fmt;
                  state.typography.embeddedFontDataUri = dataUri;
                  if (sha) state.typography.embeddedFontSha256 = sha;
                  if (Array.isArray(state.typography.embeddedFonts) && state.typography.embeddedFonts[0]) {
                    state.typography.embeddedFonts[0].format = fmt;
                    state.typography.embeddedFonts[0].dataUri = dataUri;
                    if (sha) state.typography.embeddedFonts[0].sha256 = sha;
                  }
                  renderEditorPanel();
                  renderAuditPanel();
                  setStatus('ok', `已加载内嵌字体「${f.name || 'font'}」（仅支持 TTF/OTF · SHA-256: ${state.typography.embeddedFontSha256.slice(0, 12) || '待计算'}…）`);
                } catch (err) {
                  setStatus('bad', `读取字体文件失败：${err.message}`);
                }
              }
              if (e.target) e.target.value = '';
            },
          },
        });

        const licFileInput = el(doc, 'input', {
          type: 'file',
          attrs: { accept: '.txt,.md,text/plain', style: 'display:none', 'data-studio-font-license-file': '1' },
          on: {
            change: async (e) => {
              const f = e.target && e.target.files && e.target.files[0];
              if (f && typeof f.text === 'function') {
                const txt = (await f.text()).trim();
                state.typography.embeddedFontLicenseText = txt;
                if (Array.isArray(state.typography.embeddedFonts) && state.typography.embeddedFonts[0]) {
                  state.typography.embeddedFonts[0].licenseText = txt;
                }
                renderEditorPanel();
                renderAuditPanel();
                setStatus('ok', `已载入字体许可文件：${f.name || 'LICENSE.txt'}`);
              }
              if (e.target) e.target.value = '';
            },
          },
        });

        const fontStatusRow = el(doc, 'div', { className: 'ts-svg-preview-box' }, [
          el(doc, 'span', {
            className: `ts-badge ${state.typography.embeddedFontDataUri && /^[a-f0-9]{64}$/i.test(state.typography.embeddedFontSha256) ? 'ok' : 'warn'}`,
            text: state.typography.embeddedFontDataUri
              ? `已选字体 (${state.typography.embeddedFontFormat} · 仅支持 TTF/OTF${Array.isArray(state.typography.embeddedFonts) && state.typography.embeddedFonts.length > 1 ? ` · 共 ${state.typography.embeddedFonts.length} 份` : ''}) · sha256=${(state.typography.embeddedFontSha256 || '缺失').slice(0, 10)}`
              : '未选择 .ttf / .otf 字体文件（仅支持 TTF / OTF）',
          }),
          el(doc, 'button', {
            type: 'button',
            className: 'as-btn as-btn-sm',
            text: '选择字体文件',
            on: { click: () => { if (typeof fontFileInput.click === 'function') fontFileInput.click(); } },
          }),
          el(doc, 'button', {
            type: 'button',
            className: 'as-btn as-btn-sm as-btn-ghost',
            text: '导入许可 .txt',
            on: { click: () => { if (typeof licFileInput.click === 'function') licFileInput.click(); } },
          }),
          fontFileInput,
          licFileInput,
        ]);

        const licTextInput = el(doc, 'textarea', {
          className: 'as-textarea as-mono',
          value: state.typography.embeddedFontLicenseText || '',
          placeholder: '粘贴完整 SIL OFL-1.1 / Apache-2.0 / MIT 许可正文（将写入 assets/licenses/<id>.txt）',
          attrs: { rows: '2', 'data-studio-font-license-text': '1' },
          on: {
            input: (e) => {
              state.typography.embeddedFontLicenseText = e.target.value;
              if (Array.isArray(state.typography.embeddedFonts) && state.typography.embeddedFonts[0]) {
                state.typography.embeddedFonts[0].licenseText = e.target.value;
              }
              renderAuditPanel();
            },
          },
        });

        parent.appendChild(el(doc, 'div', { className: 'ts-field' }, [
          el(doc, 'label', { className: 'ts-label', text: '内嵌字体角色 (embeddedFonts[].role)' }),
          roleSel,
        ]));
        parent.appendChild(el(doc, 'div', { className: 'ts-field is-full' }, [fontStatusRow]));
        parent.appendChild(el(doc, 'div', { className: 'ts-field is-full' }, [
          el(doc, 'label', { className: 'ts-label', text: '内嵌字体许可正文 (assets/licenses/<id>.txt)' }),
          licTextInput,
        ]));
      }
    }

    // 2. iconOverrides Safe SVG Upload / Preview (XML in editor, Base64 Data URI in protocol)
    const iconSel = el(doc, 'select', {
      className: 'as-select',
      on: {
        change: (e) => {
          selectedIconKind = e.target.value;
          renderEditorPanel();
        },
      },
    }, STUDIO_ICON_KINDS.map((k) =>
      el(doc, 'option', {
        value: k,
        text: state.iconOverrides[k] ? `${k} (已覆写)` : k,
        attrs: selectedIconKind === k ? { selected: 'selected' } : {},
      })
    ));

    const svgInput = el(doc, 'textarea', {
      className: 'as-textarea as-mono',
      value: state.iconOverrides[selectedIconKind] || '',
      placeholder: '<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><circle cx="12" cy="12" r="8" fill="currentColor"/></svg>',
      attrs: { rows: '3', 'data-studio-svg-input': '1' },
      on: {
        input: (e) => {
          const val = e.target.value.trim();
          if (!val) {
            delete state.iconOverrides[selectedIconKind];
          } else {
            state.iconOverrides[selectedIconKind] = val;
          }
          renderSvgPreviewBox();
          renderAuditPanel();
        },
      },
    });

    const svgFileInput = el(doc, 'input', {
      type: 'file',
      attrs: { accept: '.svg,image/svg+xml', style: 'display:none' },
      on: {
        change: async (e) => {
          const f = e.target && e.target.files && e.target.files[0];
          if (f && typeof f.text === 'function') {
            const raw = await f.text();
            const check = sanitizeSvgMarkup(raw);
            if (!check.ok) {
              setStatus('bad', `SVG 图标被安全拦截：${check.reason}`);
              return;
            }
            state.iconOverrides[selectedIconKind] = check.sanitized;
            svgInput.value = check.sanitized;
            renderSvgPreviewBox();
            renderAuditPanel();
            setStatus('ok', `已载入安全 SVG 图标槽位：${selectedIconKind}`);
          }
          if (e.target) e.target.value = '';
        },
      },
    });

    const svgPreviewBox = el(doc, 'div', { className: 'ts-svg-preview-box', attrs: { 'data-studio-svg-preview': '1' } });
    function renderSvgPreviewBox() {
      revokeObjectUrls();
      const raw = state.iconOverrides[selectedIconKind];
      if (!raw) {
        replaceChildrenSafe(svgPreviewBox, [
          el(doc, 'span', { className: 'ts-badge', text: '原生矢量默认' }),
          el(doc, 'span', { text: `槽位 ${selectedIconKind} 当前使用宿主默认图标` }),
        ]);
        return;
      }
      const check = sanitizeSvgMarkup(raw);
      if (!check.ok) {
        replaceChildrenSafe(svgPreviewBox, [
          el(doc, 'span', { className: 'ts-badge bad', text: '安全拦截' }),
          el(doc, 'span', { text: check.reason }),
        ]);
        return;
      }
      const children = [];
      if (typeof Blob !== 'undefined' && typeof URL !== 'undefined' && typeof URL.createObjectURL === 'function') {
        const blob = new Blob([check.sanitized], { type: 'image/svg+xml' });
        const url = URL.createObjectURL(blob);
        activeObjectUrls.push(url);
        children.push(el(doc, 'img', { className: 'ts-svg-preview-img', attrs: { src: url, alt: `${selectedIconKind} SVG preview` } }));
      }
      children.push(el(doc, 'span', { className: 'ts-badge ok', text: '安全 SVG 校验通过' }));
      children.push(el(doc, 'button', {
        type: 'button',
        className: 'as-btn as-btn-sm as-btn-ghost',
        text: '恢复默认',
        on: {
          click: () => {
            delete state.iconOverrides[selectedIconKind];
            svgInput.value = '';
            renderSvgPreviewBox();
            renderAuditPanel();
          },
        },
      }));
      replaceChildrenSafe(svgPreviewBox, children);
    }
    renderSvgPreviewBox();

    parent.appendChild(el(doc, 'div', { className: 'ts-field is-full' }, [
      el(doc, 'label', { className: 'ts-label' }, [
        el(doc, 'span', { text: 'iconOverrides 安全 SVG 图标覆写（27 槽位）' }),
        el(doc, 'button', {
          type: 'button',
          className: 'as-btn as-btn-sm',
          text: '上传 .svg',
          on: { click: () => { if (typeof svgFileInput.click === 'function') svgFileInput.click(); } },
        }),
      ]),
      iconSel,
      svgInput,
      svgFileInput,
      svgPreviewBox,
    ]));

    // 3. Per-Slot sceneSlots with real image binding (P1-03: no dangling refs when unbound)
    const activeSceneId = state.sceneSlots.activeSlot || 'home';
    const curSlot = state.sceneSlots.slots[activeSceneId] || createEmptySceneSlotConfig(state.tokens.canvas);
    state.sceneSlots.slots[activeSceneId] = curSlot;

    const slotSel = el(doc, 'select', {
      className: 'as-select',
      attrs: { 'data-studio-scene-slot': '1' },
      on: {
        change: (e) => {
          state.sceneSlots.activeSlot = e.target.value;
          renderEditorPanel();
          renderPreviewPanel();
        },
      },
    }, STUDIO_SCENE_SLOTS.map((sl) => {
      const bound = Boolean(state.sceneSlots.slots[sl.id] && state.sceneSlots.slots[sl.id].assetDataUri);
      return el(doc, 'option', {
        value: sl.id,
        text: bound ? `${sl.label} · 已绑定` : sl.label,
        attrs: activeSceneId === sl.id ? { selected: 'selected' } : {},
      });
    }));

    const fitSel = el(doc, 'select', {
      className: 'as-select',
      attrs: { 'data-studio-scene-fit': '1' },
      on: {
        change: (e) => {
          curSlot.fit = e.target.value;
          renderPreviewPanel();
          renderAuditPanel();
        },
      },
    }, [
      el(doc, 'option', { value: 'safe-cover', text: 'safe-cover（竖图自动防裁头）', attrs: curSlot.fit === 'safe-cover' ? { selected: 'selected' } : {} }),
      el(doc, 'option', { value: 'contain', text: 'contain（全身纯色负空间）', attrs: curSlot.fit === 'contain' ? { selected: 'selected' } : {} }),
      el(doc, 'option', { value: 'cover', text: 'cover（铺满裁切）', attrs: curSlot.fit === 'cover' ? { selected: 'selected' } : {} }),
    ]);

    const sceneFileInput = el(doc, 'input', {
      type: 'file',
      attrs: { accept: 'image/webp,image/png,image/jpeg,.webp,.png,.jpg,.jpeg', style: 'display:none', 'data-studio-scene-file': '1' },
      on: {
        change: async (e) => {
          const f = e.target && e.target.files && e.target.files[0];
          if (f) {
            try {
              const dataUri = await readFileAsDataUri(f);
              curSlot.assetDataUri = dataUri;
              curSlot.assetName = f.name || `${activeSceneId}.webp`;
              renderEditorPanel();
              renderPreviewPanel();
              renderAuditPanel();
              setStatus('ok', `已为槽位「${activeSceneId}」绑定插画资产：${curSlot.assetName}`);
            } catch (err) {
              setStatus('bad', `读取插画文件失败：${err.message}`);
            }
          }
          if (e.target) e.target.value = '';
        },
      },
    });

    const sceneAssetRow = el(doc, 'div', { className: 'ts-svg-preview-box' }, [
      el(doc, 'span', {
        className: `ts-badge ${curSlot.assetDataUri ? 'ok' : ''}`,
        text: curSlot.assetDataUri ? `已绑定：${curSlot.assetName || activeSceneId}` : '未绑定图片（导出时自动省略该槽位）',
      }),
      el(doc, 'button', {
        type: 'button',
        className: 'as-btn as-btn-sm',
        text: '选择插画图片',
        on: { click: () => { if (typeof sceneFileInput.click === 'function') sceneFileInput.click(); } },
      }),
      ...(curSlot.assetDataUri
        ? [el(doc, 'button', {
            type: 'button',
            className: 'as-btn as-btn-sm as-btn-ghost',
            text: '清除',
            on: {
              click: () => {
                curSlot.assetDataUri = '';
                curSlot.assetName = '';
                renderEditorPanel();
                renderPreviewPanel();
                renderAuditPanel();
              },
            },
          })]
        : []),
      sceneFileInput,
    ]);

    parent.appendChild(el(doc, 'div', { className: 'ts-field' }, [el(doc, 'label', { className: 'ts-label', text: '插画槽位 (sceneSlots)' }), slotSel]));
    parent.appendChild(el(doc, 'div', { className: 'ts-field' }, [el(doc, 'label', { className: 'ts-label', text: '构图模式 (fit)' }), fitSel]));
    parent.appendChild(el(doc, 'div', { className: 'ts-field is-full' }, [sceneAssetRow]));

    addSliderField(parent, '竖图焦点 X (focalPoint.x)', curSlot.focalX, 0, 1, 0.02, '', (v) => { curSlot.focalX = v; });
    addSliderField(parent, '竖图焦点 Y (focalPoint.y)', curSlot.focalY, 0, 1, 0.02, '', (v) => { curSlot.focalY = v; });
    addSliderField(parent, '构图锚点 X (anchor.x)', curSlot.anchorX, 0, 1, 0.02, '', (v) => { curSlot.anchorX = v; });
    addSliderField(parent, '构图锚点 Y (anchor.y)', curSlot.anchorY, 0, 1, 0.02, '', (v) => { curSlot.anchorY = v; });

    const negHex = el(doc, 'input', {
      type: 'text',
      className: 'as-input as-mono',
      value: curSlot.negativeSpaceFill,
      on: {
        input: (e) => {
          curSlot.negativeSpaceFill = e.target.value;
          renderPreviewPanel();
        },
      },
    });
    const negPicker = el(doc, 'input', {
      type: 'color',
      className: 'ts-color-swatch-input',
      value: /^#[0-9a-f]{6}$/i.test(curSlot.negativeSpaceFill)
        ? curSlot.negativeSpaceFill
        : state.tokens.canvas,
      on: {
        input: (e) => {
          curSlot.negativeSpaceFill = e.target.value.toUpperCase();
          negHex.value = curSlot.negativeSpaceFill;
          renderPreviewPanel();
        },
      },
    });
    parent.appendChild(el(doc, 'div', { className: 'ts-field is-full' }, [
      el(doc, 'label', { className: 'ts-label', text: '负空间纯色填充 (negativeSpaceFill)' }),
      el(doc, 'div', { className: 'ts-color-ctrl' }, [negPicker, negHex]),
    ]));
  }

  // ── 4-Density + FontScale (0.85x–1.35x) + Zen/Reduced Motion Live Preview ──
  function renderPreviewPanel() {
    const densitySpec = STUDIO_DENSITIES.find((d) => d.id === state.density) || STUDIO_DENSITIES[0];

    const densityBar = el(doc, 'div', { className: 'ts-density-bar', attrs: { 'data-studio-density-bar': '1' } }, STUDIO_DENSITIES.map((d) =>
      el(doc, 'button', {
        type: 'button',
        className: `ts-density-btn${state.density === d.id ? ' active' : ''}`,
        text: d.label,
        attrs: { 'data-density': d.id, 'aria-pressed': state.density === d.id ? 'true' : 'false' },
        on: {
          click: () => {
            state.density = d.id;
            renderPreviewPanel();
          },
        },
      })
    ));

    const zenBtn = el(doc, 'button', {
      type: 'button',
      className: `ts-density-btn${state.motion.zenPreview ? ' active' : ''}`,
      text: state.motion.zenPreview ? 'Zen: 开' : 'Zen: 关',
      attrs: { 'data-studio-toggle': 'zen' },
      on: {
        click: () => {
          state.motion.zenPreview = !state.motion.zenPreview;
          renderPreviewPanel();
          renderAuditPanel();
        },
      },
    });

    const reducedBtn = el(doc, 'button', {
      type: 'button',
      className: `ts-density-btn${state.motion.reducedPreview ? ' active' : ''}`,
      text: state.motion.reducedPreview ? 'Reduced: 开' : 'Reduced: 关',
      attrs: { 'data-studio-toggle': 'reduced' },
      on: {
        click: () => {
          state.motion.reducedPreview = !state.motion.reducedPreview;
          renderPreviewPanel();
          renderAuditPanel();
        },
      },
    });

    const toolbar = el(doc, 'div', { className: 'ts-preview-toolbar' }, [
      densityBar,
      el(doc, 'div', { className: 'ts-density-bar' }, [zenBtn, reducedBtn]),
    ]);

    const scaleReadout = el(doc, 'span', { className: 'ts-val', text: `${state.typography.scale.toFixed(2)}x` });
    const scaleSlider = el(doc, 'input', {
      type: 'range',
      className: 'tc-range',
      value: String(state.typography.scale),
      attrs: { min: '0.85', max: '1.35', step: '0.01', 'data-studio-font-scale': '1' },
      on: {
        input: (e) => {
          state.typography.scale = clampNum(e.target.value, 0.85, 1.35, 1.0);
          scaleReadout.textContent = `${state.typography.scale.toFixed(2)}x`;
          renderPreviewPanel();
          renderAuditPanel();
        },
      },
    });
    const scaleRow = el(doc, 'div', { className: 'ts-field' }, [
      el(doc, 'label', { className: 'ts-label' }, [
        el(doc, 'span', { text: '排印字号倍率 (0.85x ~ 1.35x)' }),
        scaleReadout,
      ]),
      scaleSlider,
    ]);

    const stage = el(doc, 'div', {
      className: `ts-preview-stage${state.motion.reducedPreview || state.motion.zenPreview ? ' is-reduced' : ''}`,
      attrs: {
        'data-preview-density': densitySpec.id,
        'data-preview-scale': state.typography.scale.toFixed(2),
        'data-preview-zen': state.motion.zenPreview ? '1' : '0',
        'data-preview-reduced': state.motion.reducedPreview ? '1' : '0',
      },
    });
    stage.style.background = state.tokens.canvas;
    stage.style.color = state.tokens.textPrimary;
    stage.style.borderColor = state.tokens.borderDefault;
    stage.style.fontSize = `${(14 * state.typography.scale).toFixed(1)}px`;

    const navLabels = densitySpec.navMode === 'icon-overflow'
      ? ['台', '忆', '灵', '主', '+3']
      : densitySpec.navMode === 'short'
        ? ['首页', '记忆', '灵境', '回声', '工坊', '插件', '设置']
        : ['星图首页', '回声记忆', '灵境舞台', '生命遥测', '主题中心', '插件市场', '系统设置'];

    const topbar = el(doc, 'div', { className: 'ts-preview-topbar' }, [
      el(doc, 'strong', { text: state.shortLabel || state.name || 'AgentSoul' }),
      el(doc, 'div', { className: 'ts-preview-nav' }, navLabels.map((lbl) =>
        el(doc, 'span', { className: 'ts-preview-nav-item', text: lbl })
      )),
      el(doc, 'span', { className: 'ts-val', text: `${densitySpec.id} · ${densitySpec.widthPx}px` }),
    ]);
    topbar.style.background = state.tokens.card;
    topbar.style.borderWidth = `${state.surface.borderWidthPx}px`;
    topbar.style.borderColor = state.tokens.borderDefault;
    topbar.style.borderRadius = `${Math.min(state.surface.radiusPx, 18)}px`;

    const card = el(doc, 'div', { className: 'ts-preview-card' }, [
      el(doc, 'div', { text: `${state.name || '未命名主题'} · ${state.surface.style}` }),
      el(doc, 'div', { text: state.subtitle || '语义正文与次级说明实时渲染预览' }),
    ]);
    card.style.background = state.tokens.card;
    card.style.borderWidth = `${state.surface.borderWidthPx}px`;
    card.style.borderColor = state.tokens.borderDefault;
    card.style.borderRadius = `${state.surface.radiusPx}px`;
    if (card.children[1]) card.children[1].style.color = state.tokens.textSecondary;

    const { darkInk, lightInk } = getEndpointInkPair();
    const primaryBtn = el(doc, 'span', { className: 'ts-badge', text: '主操作按钮' });
    primaryBtn.style.background = state.tokens.accentPrimary;
    primaryBtn.style.color = chooseButtonForeground(state.tokens.accentPrimary, darkInk, lightInk);
    primaryBtn.style.borderColor = state.tokens.accentPrimary;

    const secondaryBtn = el(doc, 'span', { className: 'ts-badge', text: '次操作按钮' });
    secondaryBtn.style.background = state.tokens.canvas;
    secondaryBtn.style.color = state.tokens.textPrimary;
    secondaryBtn.style.borderColor = state.tokens.borderDefault;

    card.appendChild(el(doc, 'div', { className: 'ts-actions' }, [primaryBtn, secondaryBtn]));

    const activeSlotId = state.sceneSlots.activeSlot || 'home';
    const curSlot = state.sceneSlots.slots[activeSlotId] || createEmptySceneSlotConfig(state.tokens.canvas);
    const framing = computeNegativeSpaceFraming(
      { width: 320, height: 180 },
      { width: 200, height: 300 },
      {
        fit: curSlot.fit,
        focalPoint: { x: curSlot.focalX, y: curSlot.focalY },
        anchor: { x: curSlot.anchorX, y: curSlot.anchorY },
        negativeSpaceFill: curSlot.negativeSpaceFill,
      }
    );

    const sceneBox = el(doc, 'div', {
      className: 'ts-preview-scene-box',
      attrs: { 'data-scene-resolved-fit': framing.resolvedFit, 'data-scene-head-protected': framing.headProtected ? '1' : '0' },
    });
    sceneBox.style.background = framing.fillColor;

    const artRect = el(doc, 'div', { className: 'ts-preview-scene-art' }, [
      el(doc, 'div', { className: 'ts-preview-head-safe', text: framing.headProtected ? '头部保护区' : '头部被裁切' }),
      el(doc, 'span', { text: `${activeSlotId} · ${framing.resolvedFit}` }),
    ]);
    artRect.style.left = `${(framing.drawRect.x / 320 * 100).toFixed(2)}%`;
    artRect.style.top = `${(framing.drawRect.y / 180 * 100).toFixed(2)}%`;
    artRect.style.width = `${(framing.drawRect.width / 320 * 100).toFixed(2)}%`;
    artRect.style.height = `${(framing.drawRect.height / 180 * 100).toFixed(2)}%`;
    sceneBox.appendChild(artRect);

    stage.appendChild(topbar);
    if (!state.motion.zenPreview) {
      stage.appendChild(card);
    } else {
      const zenNote = el(doc, 'div', { className: 'ts-preview-card', text: 'Zen 静谧模式已开启：隐藏非必要装饰与动效，专注内容与负空间构图' });
      zenNote.style.background = state.tokens.card;
      zenNote.style.borderWidth = `${state.surface.borderWidthPx}px`;
      zenNote.style.borderColor = state.tokens.borderDefault;
      zenNote.style.borderRadius = `${state.surface.radiusPx}px`;
      stage.appendChild(zenNote);
    }
    stage.appendChild(sceneBox);

    replaceChildrenSafe(previewPanel, [toolbar, scaleRow, stage]);
  }

  // ── Live Three-Redline Audit Panel (P1-22 pending honesty + P2-03 fail guard) ──
  function renderAuditPanel() {
    const pkg = buildSoulthemeDraft(state, { forPr: true });
    const liveAudit = evaluateDraftThreeRedlines(pkg, { profile: 'community' });
    const shown = lastImportAudit || liveAudit;

    const badgeOf = (status) => el(doc, 'span', {
      className: `ts-badge ${status === 'pass' ? 'ok' : status === 'pending' ? 'warn' : 'bad'}`,
      text: status === 'pass' ? '通过 PASS' : status === 'pending' ? '待验证 PENDING' : '阻断 FAIL',
    });

    const summaryCard = el(doc, 'div', {
      className: 'ts-meter-card',
      attrs: {
        'data-studio-audit-status': shown.status,
        'data-studio-visual-evidence': shown.visualEvidenceStatus || (shown.summary && shown.summary.pending > 0 ? 'pending' : 'pass'),
      },
    }, [
      el(doc, 'div', { className: 'ts-meter-row' }, [
        el(doc, 'strong', { text: lastImportAudit ? '导入三红线审核报告' : '实时三红线门禁 (Community PR)' }),
        badgeOf(shown.status === 'fail' ? 'fail' : (shown.summary && shown.summary.pending > 0 ? 'pending' : 'pass')),
      ]),
      el(doc, 'div', { className: 'ts-meter-row' }, [
        el(doc, 'span', { text: '红线一 · 可读性 (Text≥4.5 / Border≥1.65)' }),
        badgeOf(shown.redlines.readability),
      ]),
      el(doc, 'div', { className: 'ts-meter-row' }, [
        el(doc, 'span', { text: '红线二 · 安全、版权与隐私' }),
        badgeOf(shown.redlines.security),
      ]),
      el(doc, 'div', { className: 'ts-meter-row' }, [
        el(doc, 'span', { text: '红线三 · 响应式与渲染证据' }),
        badgeOf(shown.redlines.responsive),
      ]),
      el(doc, 'div', { className: 'ts-meter-row' }, [
        el(doc, 'span', { text: '静态 / Web / Native / 总评' }),
        el(doc, 'span', {
          className: `ts-badge ${shown.overallStatus === 'pass' ? 'ok' : shown.overallStatus === 'fail' ? 'bad' : 'warn'}`,
          text: `${shown.staticStatus || shown.status} · W:${shown.webRenderStatus || 'pending'} · N:${shown.nativeRenderStatus || 'pending'} · 总:${shown.overallStatus || shown.status}`,
          attrs: { 'data-studio-overall-status': shown.overallStatus || shown.status },
        }),
      ]),
    ]);

    const metricsCard = el(doc, 'div', { className: 'ts-meter-card' }, [
      el(doc, 'div', { className: 'ts-meter-row' }, [
        el(doc, 'span', { text: '最低正文/强调对比度' }),
        el(doc, 'span', {
          className: `ts-badge ${liveAudit.metrics.minTextRatio >= 4.5 ? 'ok' : 'bad'}`,
          text: `${liveAudit.metrics.minTextRatio}:1 (>=4.5)`,
          attrs: { 'data-metric': 'min-text' },
        }),
      ]),
      el(doc, 'div', { className: 'ts-meter-row' }, [
        el(doc, 'span', { text: '最低边框双底色对比度' }),
        el(doc, 'span', {
          className: `ts-badge ${liveAudit.metrics.minBorderRatio >= 1.65 ? 'ok' : 'bad'}`,
          text: `${liveAudit.metrics.minBorderRatio}:1 (>=1.65)`,
          attrs: { 'data-metric': 'min-border' },
        }),
      ]),
    ]);

    const findingsList = el(doc, 'ul', { className: 'ts-finding-list', attrs: { 'data-studio-findings': '1' } });
    const listItems = shown.findings || [];
    if (shown.status === 'fail' && listItems.length === 0) {
      // P2-03: Never display "all passed" when status is fail!
      findingsList.appendChild(el(doc, 'li', {
        className: 'ts-finding-item blocker',
        text: '[AUDIT_FAILED] 审核未通过，请检查服务端返回的阻断原因。',
      }));
    } else if (listItems.length === 0) {
      findingsList.appendChild(el(doc, 'li', {
        className: 'ts-finding-item',
        text: '静态与渲染证据全部通过，可一键导出 .soultheme 或发起社区 PR。',
      }));
    } else {
      for (const f of listItems) {
        findingsList.appendChild(el(doc, 'li', {
          className: `ts-finding-item ${f.severity === 'blocker' ? 'blocker' : 'warning'}`,
          text: `[${f.code}] ${f.message}`,
        }));
      }
    }

    const panelChildren = [summaryCard, metricsCard, findingsList];
    if (lastImportAudit) {
      panelChildren.push(el(doc, 'button', {
        type: 'button',
        className: 'as-btn as-btn-sm as-btn-ghost',
        text: '清除导入报告，恢复草稿实时体检',
        on: {
          click: () => {
            lastImportAudit = null;
            renderAuditPanel();
          },
        },
      }));
    }
    replaceChildrenSafe(auditPanel, panelChildren);
  }

  function renderStatusBar() {
    statusBarEl.className = `ts-status-bar${statusNotice.kind === 'ok' ? ' ok' : statusNotice.kind === 'bad' ? ' bad' : ''}`;
    statusBarEl.textContent = statusNotice.text;
  }

  function replaceChildrenSafe(parent, nodes) {
    if (typeof parent.replaceChildren === 'function') {
      parent.replaceChildren(...nodes);
    } else {
      while (parent.firstChild) parent.removeChild(parent.firstChild);
      for (const n of nodes) parent.appendChild(n);
    }
  }

  function renderAll() {
    renderHeader();
    renderDropzone();
    renderStatusBar();
    renderEditorPanel();
    renderPreviewPanel();
    renderAuditPanel();
  }

  renderAll();

  return {
    getDraft: () => buildSoulthemeDraft(state, { forPr: false }),
    getAuditReport: (profile = 'community', opts = {}) => evaluateDraftThreeRedlines(state, { profile, ...opts }),
    setDraft: (patch = {}) => {
      const { tokens, surface, typography, sceneSlots, motion, iconOverrides, ...rest } = patch || {};
      Object.assign(state, rest);
      if (tokens) Object.assign(state.tokens, tokens);
      if (surface) Object.assign(state.surface, surface);
      if (typography) {
        Object.assign(state.typography, typography);
        if (Array.isArray(state.typography.embeddedFonts) && state.typography.embeddedFonts[0]) {
          if (typography.embeddedFontRole !== undefined) {
            state.typography.embeddedFonts[0].role = typography.embeddedFontRole;
          }
          if (typography.embeddedFontLicenseText !== undefined) {
            state.typography.embeddedFonts[0].licenseText = typography.embeddedFontLicenseText;
          }
          if (typography.licenseNotice !== undefined) {
            state.typography.embeddedFonts[0].licenseNotice = typography.licenseNotice;
          }
        }
      }
      if (sceneSlots) {
        if (sceneSlots.activeSlot) state.sceneSlots.activeSlot = sceneSlots.activeSlot;
        if (sceneSlots.slots) {
          for (const [k, v] of Object.entries(sceneSlots.slots)) {
            state.sceneSlots.slots[k] = {
              ...(state.sceneSlots.slots[k] || createEmptySceneSlotConfig(state.tokens.canvas)),
              ...v,
            };
          }
        }
      }
      if (motion) Object.assign(state.motion, motion);
      if (iconOverrides) Object.assign(state.iconOverrides, iconOverrides);
      renderAll();
    },
    setDensity: (density) => {
      if (STUDIO_DENSITIES.some((d) => d.id === density)) {
        state.density = density;
        renderPreviewPanel();
      }
    },
    setFontScale: (scale) => {
      state.typography.scale = clampNum(scale, 0.85, 1.35, 1.0);
      renderPreviewPanel();
      renderAuditPanel();
    },
    setMotionMode: ({ zen, reduced } = {}) => {
      if (zen !== undefined) state.motion.zenPreview = Boolean(zen);
      if (reduced !== undefined) state.motion.reducedPreview = Boolean(reduced);
      renderPreviewPanel();
      renderAuditPanel();
    },
    importRawText: handleImportRawText,
    exportSoultheme: handleExportSoultheme,
    submitCommunityPr: () => handleSubmitPr('github'),
    destroy: () => {
      revokeObjectUrls();
      replaceChildrenSafe(container, []);
    },
  };
}
