import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

import { handleThemesApi } from '../src/web/themes.mjs';

import {
  STUDIO_SURFACE_STYLES,
  STUDIO_ICON_KINDS,
  STUDIO_DENSITIES,
  ALLOWED_FONT_ENV_VARS,
  FONT_ROLE_ENV_MAP,
  parseJsonRejectDuplicateKeys,
  computeContrastRatio,
  encodeSvgToBase64DataUri,
  decodeSvgAssetValue,
  sanitizeSvgMarkup,
  computeNegativeSpaceFraming,
  createDefaultStudioState,
  buildSoulthemeDraft,
  normalizeAuditReport,
  evaluateRenderEvidenceRecords,
  evaluateDraftThreeRedlines,
  mountThemeStudio,
} from '../src/web/shared/theme-studio.js';

import {
  normalizeTheme,
  compileThemeCss,
  resolveThemeAssetUrl,
  createThemeEngine,
} from '../src/web/shared/theme-engine.js';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');

const STUDIO_JS_PATH = path.join(ROOT, 'src', 'web', 'shared', 'theme-studio.js');
const ENGINE_JS_PATH = path.join(ROOT, 'src', 'web', 'shared', 'theme-engine.js');
const SURFACES_CSS_PATH = path.join(ROOT, 'src', 'web', 'shared', 'theme-surfaces.css');
const THEMES_HTML_PATH = path.join(ROOT, 'src', 'web', 'themes.html');
const CARGO_TOML_PATH = path.join(ROOT, 'native', 'agent-soul-desktop', 'Cargo.toml');
const RUNTIME_RS_PATH = path.join(ROOT, 'native', 'agent-soul-desktop', 'src', 'theme_runtime_v11.rs');
const THEME_CENTER_RS_PATH = path.join(ROOT, 'native', 'agent-soul-desktop', 'src', 'theme_center.rs');

// ── Minimal Pure-JS Mock DOM for Headless Studio Verification ───────────────

function createMockDom() {
  class MockClassList {
    constructor(el) {
      this._el = el;
      this._set = new Set();
    }
    _syncFromString(str) {
      this._set = new Set(String(str || '').split(/\s+/).filter(Boolean));
    }
    _syncToString() {
      this._el._className = Array.from(this._set).join(' ');
    }
    add(...names) {
      for (const n of names) if (n) this._set.add(n);
      this._syncToString();
    }
    remove(...names) {
      for (const n of names) this._set.delete(n);
      this._syncToString();
    }
    toggle(name, force) {
      const next = force === undefined ? !this._set.has(name) : Boolean(force);
      if (next) this._set.add(name);
      else this._set.delete(name);
      this._syncToString();
      return next;
    }
    contains(name) {
      return this._set.has(name);
    }
  }

  class MockElement {
    constructor(tagName, ownerDocument) {
      this.tagName = String(tagName).toUpperCase();
      this.ownerDocument = ownerDocument;
      this.children = [];
      this.parentNode = null;
      this.attributes = new Map();
      this.style = {};
      this.listeners = new Map();
      this._textContent = '';
      this._className = '';
      this.classList = new MockClassList(this);
      this.value = '';
      this.type = '';
      this.id = '';
      this.checked = false;
      this.placeholder = '';
      this.title = '';
    }
    get className() {
      return this._className;
    }
    set className(v) {
      this._className = String(v || '');
      this.classList._syncFromString(this._className);
    }
    get textContent() {
      if (this.children.length === 0) return this._textContent;
      return this._textContent + this.children.map((c) => c.textContent).join('');
    }
    set textContent(v) {
      this._textContent = String(v ?? '');
      this.children = [];
    }
    get firstChild() {
      return this.children[0] || null;
    }
    appendChild(child) {
      child.parentNode = this;
      this.children.push(child);
      return child;
    }
    removeChild(child) {
      const idx = this.children.indexOf(child);
      if (idx >= 0) {
        this.children.splice(idx, 1);
        child.parentNode = null;
      }
      return child;
    }
    replaceChildren(...nodes) {
      this.children = [];
      this._textContent = '';
      for (const n of nodes) {
        if (n) this.appendChild(n);
      }
    }
    setAttribute(k, v) {
      this.attributes.set(String(k), String(v));
      if (k === 'id') this.id = String(v);
    }
    getAttribute(k) {
      return this.attributes.has(String(k)) ? this.attributes.get(String(k)) : null;
    }
    addEventListener(type, fn) {
      if (!this.listeners.has(type)) this.listeners.set(type, []);
      this.listeners.get(type).push(fn);
    }
    dispatchEvent(evt) {
      const list = this.listeners.get(evt.type) || [];
      for (const fn of list) fn(evt);
    }
    click() {
      this.dispatchEvent({ type: 'click', target: this, stopPropagation() {}, preventDefault() {} });
    }
    remove() {
      if (this.parentNode) this.parentNode.removeChild(this);
    }
    querySelectorAll(selector) {
      const out = [];
      const attrMatch = /^([a-z0-9_-]*)\[([a-z0-9_-]+)(?:="([^"]*)")?\]$/i.exec(selector.trim());
      const visit = (node) => {
        for (const ch of node.children) {
          if (attrMatch) {
            const [, tag, attr, expected] = attrMatch;
            const tagOk = !tag || ch.tagName === tag.toUpperCase();
            const hasAttr = ch.attributes.has(attr);
            const valOk = expected === undefined || ch.attributes.get(attr) === expected;
            if (tagOk && hasAttr && valOk) out.push(ch);
          }
          visit(ch);
        }
      };
      visit(this);
      return out;
    }
    querySelector(selector) {
      return this.querySelectorAll(selector)[0] || null;
    }
  }

  const doc = {
    head: null,
    body: null,
    createElement(tag) {
      return new MockElement(tag, doc);
    },
    getElementById(id) {
      const find = (root) => {
        if (!root) return null;
        if (root.id === id) return root;
        for (const ch of root.children) {
          const hit = find(ch);
          if (hit) return hit;
        }
        return null;
      };
      return find(doc.head) || find(doc.body);
    },
  };
  doc.head = new MockElement('head', doc);
  doc.body = new MockElement('body', doc);
  return doc;
}

// ── 1. Static Hygiene Audits ────────────────────────────────────────────────

test('1. theme-studio.js 静态卫生审计：零硬编码颜色、零数字 RGB 常量数组、零 innerHTML、零 localStorage、零 BOM', () => {
  const buf = fs.readFileSync(STUDIO_JS_PATH);
  assert.ok(!(buf[0] === 0xef && buf[1] === 0xbb && buf[2] === 0xbf), 'theme-studio.js 不得包含 UTF-8 BOM');

  const src = buf.toString('utf8');
  assert.doesNotMatch(src, /#[0-9a-fA-F]{3,8}\b/, 'theme-studio.js 严禁硬编码 hex 颜色字面量');
  assert.doesNotMatch(src, /\brgba?\s*\(\s*\d+/i, 'theme-studio.js 严禁硬编码 rgb/rgba 颜色字面量');
  assert.doesNotMatch(src, /\bhsla?\s*\(\s*\d+/i, 'theme-studio.js 严禁硬编码 hsl/hsla 颜色字面量');
  assert.doesNotMatch(src, /DEFAULT_(?:DARK|LIGHT)_CHANNELS|channelsToHex/, 'P2-02: theme-studio.js 严禁保留数字 RGB 通道常量数组');
  assert.doesNotMatch(src, /\.innerHTML\b|\.outerHTML\b|insertAdjacentHTML/i, 'theme-studio.js 严禁使用 innerHTML / insertAdjacentHTML');
  assert.doesNotMatch(src, /\blocalStorage\b|\bsessionStorage\b/, 'theme-studio.js 严禁使用 localStorage / sessionStorage');
  assert.doesNotMatch(src, /[A-Za-z]:\\Users\\|D:\\AI\\/i, 'theme-studio.js 严禁包含本机路径');
});

test('2. theme_center.rs 静态卫生审计：新增 v1.1 提示零硬编码 RGB、零豆腐块符号、含 ThemeKey P1-18 升级、零 BOM', () => {
  const buf = fs.readFileSync(THEME_CENTER_RS_PATH);
  assert.ok(!(buf[0] === 0xef && buf[1] === 0xbb && buf[2] === 0xbf), 'theme_center.rs 不得包含 UTF-8 BOM');
  const src = buf.toString('utf8');

  assert.match(src, /免重编译动态主题/, 'theme_center.rs 应包含「免重编译动态主题」徽章');
  assert.match(src, /本地字体提示/, 'theme_center.rs 应包含「本地字体提示」徽章');
  assert.match(src, /拖拽 \.soultheme v1\.1 即可免重编译导入/, 'theme_center.rs 应包含 v1.1 拖放导入提示');
  assert.match(src, /AGENT_SOUL_DISPLAY_FONT/, 'theme_center.rs 应提示本地字体环境变量');
  assert.match(src, /pub persisted_theme_key: ThemeKey/, 'P1-18: theme_center.rs 应保存 ThemeKey 持久化身份');
  assert.match(src, /pub fn revert_preview_key/, 'P1-18: theme_center.rs 应支持还原自定义 ThemeKey');

  const markerIdx = src.indexOf('导入 .soultheme / .json 文件（含 Wave 9 v1.1');
  assert.ok(markerIdx > 0, '未找到 Wave 9 v1.1 导入提示块');
  const snippet = src.slice(markerIdx, markerIdx + 1400);
  assert.doesNotMatch(snippet, /Color32::from_rgb|Color32::from_rgba/, 'v1.1 拖放导入卡片严禁硬编码 RGB');
  assert.doesNotMatch(snippet, /[→←↑↓↗↘✦★☆◆◇●○✓✗✅❌⚠🔥🚀]/u, 'v1.1 标签严禁包含易乱码豆腐块符号');
});

test('3. theme_runtime_v11.rs 结构审计：P0-01 完整 SFNT/epaint 校验 + P1-11/16/19/20/21 + 零路径 + 零 BOM', () => {
  const buf = fs.readFileSync(RUNTIME_RS_PATH);
  assert.ok(!(buf[0] === 0xef && buf[1] === 0xbb && buf[2] === 0xbf), 'theme_runtime_v11.rs 不得包含 UTF-8 BOM');
  const src = buf.toString('utf8');

  for (const sym of [
    'pub struct DynamicThemeRuntime',
    'pub struct ThemeSnapshot',
    'pub struct ThemeSnapshotRemoteDto',
    'pub struct ThemeOverridesRemoteDto',
    'pub enum ThemeKey',
    'pub fn validate_sfnt_font_bytes',
    '0x5F0F_3CF5',
    'ttf_parser::Face::parse',
    'FontRef::try_from_slice',
    'AGENT_SOUL_DISPLAY_FONT',
    'pub struct EmbeddedFontSpec',
    'pub fn display_font_family',
    'pub struct SvgIconOverrideRegistry',
    'pub fn compute_scene_slot_rect_with_anchor',
    '#[cfg(test)]',
  ]) {
    assert.ok(src.includes(sym), `theme_runtime_v11.rs 缺失核心符号: ${sym}`);
  }
  assert.doesNotMatch(src, /[A-Za-z]:\\Users\\|D:\\AI\\/i, 'theme_runtime_v11.rs 严禁包含本机路径');
});

// ── 2. Pure Protocol, Contrast, SVG Data URI & Redline Tests ────────────────

test('4. 纯函数校验：WCAG 0.04045 对比度、默认草稿空 sceneSlots 无悬空引用、无渲染证据显示 pending', () => {
  assert.equal(STUDIO_SURFACE_STYLES.length, 8);
  assert.ok(STUDIO_SURFACE_STYLES.some((s) => s.id === 'solid'));
  assert.ok(STUDIO_SURFACE_STYLES.some((s) => s.id === 'tactical-hud'));
  assert.equal(STUDIO_ICON_KINDS.length, 27);
  assert.equal(STUDIO_DENSITIES.length, 4);
  assert.ok(ALLOWED_FONT_ENV_VARS.includes('AGENT_SOUL_DISPLAY_FONT'));
  assert.equal(FONT_ROLE_ENV_MAP.body, 'AGENT_SOUL_BODY_FONT');
  assert.equal(FONT_ROLE_ENV_MAP.mono, 'AGENT_SOUL_MONO_FONT');

  const bw = computeContrastRatio('#FFFFFF', '#000000');
  assert.ok(Math.abs(bw - 21) < 0.01, `黑白对比度应为 21:1，实得 ${bw}`);
  assert.ok(Math.abs(computeContrastRatio('#112233', '#112233') - 1) < 0.001);

  const state = createDefaultStudioState();
  const pkg = buildSoulthemeDraft(state);
  assert.equal(pkg.schema, 'agentsoul.soultheme/v1.1');
  assert.equal(pkg.manifest.schema, 'agentsoul.theme/v1.1');
  assert.equal(pkg.manifest.typography.localFontHints[0].role, 'display');
  assert.equal(pkg.manifest.typography.localFontHints[0].envVar, 'AGENT_SOUL_DISPLAY_FONT');

  // P1-03: No dangling sceneSlots reference when no real image asset is bound!
  assert.equal(pkg.manifest.sceneSlots, undefined, '未绑定真实插画图片时必须省略 manifest.sceneSlots');
  assert.deepEqual(Object.keys(pkg.assets), [], '默认无附加资产时 assets 应为空对象');

  // P1-22: Without real Web + Native renderEvidence, pending MUST be 2 (never falsely 0!)
  const auditNoEvidence = evaluateDraftThreeRedlines(pkg, { profile: 'community' });
  assert.equal(auditNoEvidence.staticStatus, 'pass');
  assert.equal(auditNoEvidence.webRenderStatus, 'pending');
  assert.equal(auditNoEvidence.nativeRenderStatus, 'pending');
  assert.equal(auditNoEvidence.overallStatus, 'pending');
  assert.equal(auditNoEvidence.redlines.readability, 'pass');
  assert.equal(auditNoEvidence.redlines.security, 'pass');
  assert.equal(auditNoEvidence.redlines.responsive, 'pending');
  assert.equal(auditNoEvidence.visualEvidenceStatus, 'pending');
  assert.equal(auditNoEvidence.summary.pending, 2);
  assert.equal(auditNoEvidence.prBlocked, false);

  // P1-22: Empty / malformed renderEvidence objects MUST NEVER turn pending into pass!
  const auditMalformed = evaluateDraftThreeRedlines(pkg, {
    profile: 'community',
    renderEvidence: [{}, { platform: 'web', status: 'pass' }, { platform: 'web', status: 'pass', viewport: { width: 0, height: 900 }, metrics: { overflowX: 0 } }],
  });
  assert.equal(auditMalformed.webRenderStatus, 'pending');
  assert.equal(auditMalformed.nativeRenderStatus, 'pending');
  assert.equal(auditMalformed.overallStatus, 'pending');
  assert.equal(auditMalformed.summary.pending, 2);

  // With strict valid Web + Native renderEvidence, pending becomes 0 and overallStatus turns pass
  const auditWithEvidence = evaluateDraftThreeRedlines(pkg, {
    profile: 'community',
    renderEvidence: [
      { platform: 'web', status: 'pass', viewport: { width: 1440, height: 900 }, metrics: { overflowX: 0 } },
      { platform: 'native', status: 'pass', viewport: { width: 1280, height: 800 }, metrics: { overflowX: 0 } },
    ],
  });
  assert.equal(auditWithEvidence.summary.pending, 0);
  assert.equal(auditWithEvidence.webRenderStatus, 'pass');
  assert.equal(auditWithEvidence.nativeRenderStatus, 'pass');
  assert.equal(auditWithEvidence.visualEvidenceStatus, 'pass');
  assert.equal(auditWithEvidence.overallStatus, 'pass');
  assert.equal(auditWithEvidence.redlines.responsive, 'pass');

  // Failed native evidence turns overallStatus & redlines.responsive into fail
  const auditFailedNative = evaluateDraftThreeRedlines(pkg, {
    profile: 'community',
    renderEvidence: [
      { platform: 'web', status: 'pass', viewport: { width: 1440, height: 900 }, metrics: { overflowX: 0 } },
      { platform: 'native', status: 'fail', viewport: { width: 780, height: 600 }, metrics: { overflowX: 24 } },
    ],
  });
  assert.equal(auditFailedNative.webRenderStatus, 'pass');
  assert.equal(auditFailedNative.nativeRenderStatus, 'fail');
  assert.equal(auditFailedNative.overallStatus, 'fail');
  assert.equal(auditFailedNative.redlines.responsive, 'fail');
});

test('5. P1-02 & P1-11 & P1-03 & P1-13：SVG Data URI 双向编解码、严格重序列化、多槽位真实插画与字体角色绑定', () => {
  // SVG strict validator + reserializer
  const rawSvg = '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8" fill="currentColor"/></svg>';
  const san = sanitizeSvgMarkup(rawSvg);
  assert.equal(san.ok, true);
  assert.match(san.sanitized, /xmlns="http:\/\/www\.w3\.org\/2000\/svg"/);

  // Reject XSS, disallowed attr, duplicate attr, bad viewBox, unbalanced tag, multiple roots
  assert.equal(sanitizeSvgMarkup('<svg viewBox="0 0 24 24"><script>alert(1)</script></svg>').ok, false);
  assert.equal(sanitizeSvgMarkup('<svg viewBox="0 0 24 24" onload="x()"><circle cx="1" cy="1" r="1"/></svg>').ok, false);
  assert.equal(sanitizeSvgMarkup('<svg viewBox="0 0 24 24" data-bad="1"><circle cx="1" cy="1" r="1"/></svg>').ok, false);
  assert.equal(sanitizeSvgMarkup('<svg viewBox="0 0 24 24" fill="red" fill="blue"></svg>').ok, false);
  assert.equal(sanitizeSvgMarkup('<svg viewBox="0 0 0 24"><circle cx="1" cy="1" r="1"/></svg>').ok, false);
  assert.equal(sanitizeSvgMarkup('<svg viewBox="0 0 24 24"><g><circle cx="1" cy="1" r="1"/></svg>').ok, false);
  assert.equal(sanitizeSvgMarkup('<svg viewBox="0 0 24 24"/><svg viewBox="0 0 24 24"/>').ok, false);

  // Round-trip UTF-8 Base64 Data URI encoding
  const dataUri = encodeSvgToBase64DataUri(san.sanitized);
  assert.ok(dataUri.startsWith('data:image/svg+xml;base64,'));
  assert.equal(decodeSvgAssetValue(dataUri), san.sanitized);

  // Draft builder encodes iconOverrides into Base64 Data URI, binds real multi-slot scene images, and maps body font env to role='body'
  const st = createDefaultStudioState();
  st.iconOverrides.Galaxy = rawSvg;
  st.typography.localFontEnvVar = 'AGENT_SOUL_BODY_FONT';
  const fakePngUri = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';
  st.sceneSlots.slots.home.assetDataUri = fakePngUri;
  st.sceneSlots.slots.home.anchorX = 0.72;
  st.sceneSlots.slots.profile.assetDataUri = fakePngUri;

  const pkg = buildSoulthemeDraft(st);
  assert.equal(pkg.manifest.iconOverrides.Galaxy, 'assets/icons/galaxy.svg');
  assert.ok(pkg.assets['assets/icons/galaxy.svg'].startsWith('data:image/svg+xml;base64,'));
  assert.equal(pkg.manifest.typography.localFontHints[0].role, 'body');
  assert.equal(pkg.manifest.typography.localFontHints[0].envVar, 'AGENT_SOUL_BODY_FONT');
  assert.equal(pkg.manifest.sceneSlots.home.asset, 'assets/scenes/home.png');
  assert.equal(pkg.manifest.sceneSlots.profile.asset, 'assets/scenes/profile.png');
  assert.equal(pkg.manifest.sceneSlots.zen, undefined, '未绑定的 zen 槽位不应写入 manifest');
  assert.equal(pkg.assets['assets/scenes/home.png'], fakePngUri);
  assert.equal(pkg.assets['assets/scenes/profile.png'], fakePngUri);
});

test('6. 三红线精准拦截：正文 < 4.5:1、边框 < 1.65:1、非商用 PR 字体、越界缩放', () => {
  const lowText = createDefaultStudioState();
  lowText.tokens.textPrimary = '#2A3348';
  const rText = evaluateDraftThreeRedlines(lowText, { profile: 'community' });
  assert.equal(rText.redlines.readability, 'fail');
  assert.ok(rText.findings.some((f) => f.code.startsWith('R1_TEXT_PRIMARY')));

  const lowBorder = createDefaultStudioState();
  lowBorder.tokens.borderDefault = '#151D30';
  const rBorder = evaluateDraftThreeRedlines(lowBorder, { profile: 'community' });
  assert.equal(rBorder.redlines.readability, 'fail');
  assert.ok(rBorder.findings.some((f) => f.code.startsWith('R1_BORDER_')));

  const nonCommFont = createDefaultStudioState();
  nonCommFont.typography.fontLicense = 'non-commercial';
  nonCommFont.typography.embeddedFontAttached = true;
  const rFont = evaluateDraftThreeRedlines(nonCommFont, { profile: 'community' });
  assert.equal(rFont.redlines.security, 'fail');
  assert.equal(rFont.prBlocked, true);
  assert.ok(rFont.findings.some((f) => f.code === 'R2_NON_COMMERCIAL_FONT_PR_BLOCK'));

  const badScale = createDefaultStudioState();
  badScale.typography.scale = 1.6;
  const rScale = evaluateDraftThreeRedlines(badScale, { profile: 'community' });
  assert.equal(rScale.redlines.responsive, 'fail');
  assert.ok(rScale.findings.some((f) => f.code === 'R3_FONT_SCALE_RANGE'));
});

test('7. P1-20 跨端共享几何向量：1920x1080 放 2:3 竖图 anchor.x=0.72 精确等于 1022.4（与 Rust 0 像素差）', () => {
  const res = computeNegativeSpaceFraming(
    { width: 1920, height: 1080 },
    { width: 1000, height: 1500 },
    {
      fit: 'safe-cover',
      focalPoint: { x: 0.5, y: 0.24 },
      anchor: { x: 0.72, y: 0.5 },
      negativeSpaceFill: '#123B65',
    }
  );
  assert.equal(res.headProtected, true);
  assert.equal(res.resolvedFit, 'contain');
  assert.equal(res.hasNegativeSpace, true);
  assert.equal(res.fillColor, '#123B65');
  assert.ok(Math.abs(res.drawRect.width - 720) < 0.01);
  assert.ok(Math.abs(res.drawRect.height - 1080) < 0.01);
  assert.ok(
    Math.abs(res.drawRect.x - 1022.4) < 0.01,
    `1920x1080 anchor.x=0.72 左边界必须精确等于 1022.4，实得 ${res.drawRect.x}`
  );
});

// ── 3. Minimal DOM Mount, Export SHA-256 Gate & Error Adapter Tests ─────────

test('8. mountThemeStudio 交互：4 档密度、字体缩放、PR 阻断、P1-01 SHA-256 导出、P2-03 失败报告适配', async () => {
  const doc = createMockDom();
  const host = doc.createElement('div');
  doc.body.appendChild(host);

  const apiCalls = [];
  const validSha = 'a'.repeat(64);
  const handle = mountThemeStudio(host, {
    document: doc,
    apiPost: async (url, payload) => {
      apiCalls.push({ url, payload });
      if (url === '/api/themes/package') {
        return {
          ok: true,
          fileName: 'custom.soultheme',
          sha256: validSha,
          downloadUrl: '/api/themes/export/custom?format=soultheme&protocol=1.1',
        };
      }
      return { ok: true, id: payload.manifest && payload.manifest.id };
    },
    fetchText: async (url) => {
      if (url.includes('format=soultheme')) {
        return JSON.stringify({
          schema: 'agentsoul.soultheme/v1.1',
          sha256: validSha,
          manifest: { id: 'custom' },
          assets: {},
        });
      }
      return null;
    },
  });

  // 4 density switcher buttons
  for (const d of ['Wide', 'Medium', 'Compact', 'UltraCompact']) {
    const btn = host.querySelector(`button[data-density="${d}"]`);
    assert.ok(btn, `缺少密度切换按钮: ${d}`);
    btn.click();
    assert.equal(host.querySelector('div[data-preview-density]').getAttribute('data-preview-density'), d);
  }

  // 0.85x ~ 1.35x font scale & Zen / Reduced
  handle.setFontScale(1.35);
  assert.equal(host.querySelector('div[data-preview-scale]').getAttribute('data-preview-scale'), '1.35');
  handle.setMotionMode({ zen: true, reduced: true });
  assert.equal(host.querySelector('div[data-preview-zen]').getAttribute('data-preview-zen'), '1');
  assert.equal(host.querySelector('div[data-preview-reduced]').getAttribute('data-preview-reduced'), '1');

  // P1-01: Export succeeds when server returns verified sha256 package via downloadUrl
  const expOk = await handle.exportSoultheme();
  assert.equal(expOk.ok, true);
  assert.equal(expOk.sha256, validSha);

  // P1-01: Export MUST fail if server returns no sha256 package (never download unsigned local draft)
  const unsignedHandle = mountThemeStudio(host, {
    document: doc,
    apiPost: async () => ({ ok: true, fileName: 'unsigned.soultheme' }),
    fetchText: async () => null,
  });
  const expFail = await unsignedHandle.exportSoultheme();
  assert.equal(expFail.ok, false);
  assert.equal(expFail.error, 'PACKAGE_SHA256_UNAVAILABLE');

  // P2-03: Import error adapter reads res.data.audit + blockingIssues and NEVER displays "all passed"
  const adapted = normalizeAuditReport({
    ok: false,
    status: 400,
    error: '导入失败',
    data: {
      audit: {
        ok: false,
        status: 'fail',
        blockingIssues: [{ redline: 'R1', code: 'R1_BORDER_CONTRAST', message: '边框对比度不足' }],
        advisories: [],
      },
    },
  });
  assert.equal(adapted.status, 'fail');
  assert.equal(adapted.findings.length, 1);
  assert.equal(adapted.findings[0].code, 'R1_BORDER_CONTRAST');

  const failImportHandle = mountThemeStudio(host, {
    document: doc,
    apiPost: async () => ({
      ok: false,
      status: 400,
      error: '边框对比度不足',
      data: {
        audit: {
          ok: false,
          status: 'fail',
          blockingIssues: [{ redline: 'R1', code: 'R1_BORDER_CONTRAST', message: '边框对比度不足' }],
          advisories: [],
        },
      },
    }),
  });
  const impRes = await failImportHandle.importRawText(JSON.stringify(handle.getDraft()), 'bad.soultheme');
  assert.equal(impRes.ok, false);
  const findingsNode = host.querySelector('ul[data-studio-findings]');
  assert.match(findingsNode.textContent, /R1_BORDER_CONTRAST/);
  assert.doesNotMatch(findingsNode.textContent, /全部通过/);

  // Non-commercial font blocks PR before calling API
  const prCallsBefore = apiCalls.length;
  handle.setDraft({ typography: { fontLicense: 'non-commercial', embeddedFontAttached: true } });
  const prBlocked = await handle.submitCommunityPr();
  assert.equal(prBlocked.ok, false);
  assert.equal(prBlocked.blocked, true);
  assert.equal(apiCalls.length, prCallsBefore);

  failImportHandle.destroy();
});

test('9. P1-22 theme-engine.js v1.1 参数表与导出协议对齐：0.85-1.35、0-48px、solid、off、displayFont、protocol=1.1', () => {
  const norm = normalizeTheme({
    schema: 'agentsoul.theme/v1.1',
    id: 'v11-parity-sample',
    name: 'v1.1 Sample',
    colorScheme: 'dark',
    surface: { style: 'solid', glassBlurPx: 44, radiusPx: 12 },
    motion: { defaultMode: 'off' },
    typography: { displayFont: 'CustomDisplay', bodyFont: 'CustomBody', monoFont: 'CustomMono', scale: 1.32 },
  });
  assert.equal(norm.surface.style, 'solid', 'solid 表面材质不得被回退');
  assert.equal(norm.motion.defaultMode, 'off', 'motion: off 不得被回退为 normal');
  assert.equal(norm.typography.display, 'CustomDisplay');
  assert.equal(norm.typography.sans, 'CustomBody');
  assert.equal(norm.typography.mono, 'CustomMono');

  const compiled = compileThemeCss(norm, { fontScale: 1.35, glassBlurPx: 48, surfaceStyle: 'glass', motionMode: 'off' });
  assert.equal(compiled.overrides.fontScale, 1.35, 'fontScale 应支持 1.35 上限');
  assert.equal(compiled.overrides.glassBlurPx, 48, 'glassBlurPx 应支持 48px 上限');
  assert.equal(compiled.motionMode, 'off');
  assert.match(compiled.cssText, /--font-scale:\s*1\.35;/);
  assert.match(compiled.cssText, /--glass-blur-px:\s*48px;/);
  assert.match(compiled.cssText, /--font-display:\s*CustomDisplay;/);
  assert.match(compiled.cssText, /--font-sans:\s*CustomBody;/);
  assert.match(compiled.cssText, /--font-mono:\s*CustomMono;/);

  const engineSrc = fs.readFileSync(ENGINE_JS_PATH, 'utf8');
  assert.match(engineSrc, /format=soultheme&protocol=1\.1/, 'theme-engine.js exportTheme() 应默认携带 format=soultheme&protocol=1.1');
});

test('10. P2-01 themes.html 全页 DOM ID 严格唯一（含唯一 themeStudioV11Mount）且脚本零语法错误', () => {
  const html = fs.readFileSync(THEMES_HTML_PATH, 'utf8');

  // Verify every static id="..." in HTML body is globally unique!
  const bodyOnly = html.replace(/<script[\s\S]*?<\/script>/gi, '');
  const idCounts = new Map();
  const idRe = /\bid="([^"]+)"/g;
  let mId;
  while ((mId = idRe.exec(bodyOnly)) !== null) {
    const id = mId[1];
    idCounts.set(id, (idCounts.get(id) || 0) + 1);
  }
  const duplicates = Array.from(idCounts.entries()).filter(([, count]) => count > 1);
  assert.deepEqual(duplicates, [], `themes.html 存在重复 DOM ID: ${JSON.stringify(duplicates)}`);
  assert.equal(idCounts.get('themeStudioV11Mount'), 1, 'themeStudioV11Mount 必须在 themes.html 中恰好出现 1 次');

  assert.match(html, /import\s*\{[^}]*\bmountThemeStudio\b[^}]*\bparseJsonRejectDuplicateKeys\b[^}]*\}\s*from\s*['"]\/shared\/theme-studio\.js['"]/);
  assert.match(html, /parseJsonRejectDuplicateKeys\(txt\)/, 'P1-05: themes.html inspectImportText 必须使用 parseJsonRejectDuplicateKeys 拒绝重复键');
  assert.doesNotMatch(html, /themeEngine\.importBundle\(\{\s*manifest\s*\}\)/, 'P1-24: themes.html Remix 保存严禁再把 manifest 套进无 schema 的 { manifest } 壳');
  assert.match(html, /value="solid"/);
  assert.match(html, /id="rngFontScale"[^>]*min="85"[^>]*max="135"/);

  for (const id of ['tcHero', 'panel-gallery', 'panel-store', 'panel-studio', 'panel-iopr', 'importDropzone', 'btnPrSubmit']) {
    assert.ok(html.includes(`id="${id}"`), `themes.html 不得破坏既有节点 #${id}`);
  }

  const m = /<script\s+type="module">([\s\S]*?)<\/script>/i.exec(html);
  assert.ok(m && m[1], 'themes.html 缺少内联 ESM script');
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-w9-themes-check-'));
  const tmpFile = path.join(tmpDir, 'themes-inline.mjs');
  try {
    fs.writeFileSync(tmpFile, m[1], 'utf8');
    execFileSync(process.execPath, ['--check', tmpFile], { stdio: 'pipe' });
  } finally {
    try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
  }
});

// ── 4. Wave 9 R2 Closure Verification Tests (P0-01 / P1-05 / P1-11 / P1-13 / P1-17 / P1-21 / P1-22 / P1-23) ──

test('11. P0-01 & P1-21 Rust theme_runtime_v11.rs 零 catch_unwind、直连 ab_glyph/ttf-parser 与受控目录资源加载支撑', () => {
  const cargoToml = fs.readFileSync(CARGO_TOML_PATH, 'utf8');
  assert.match(cargoToml, /^ab_glyph\s*=\s*"0\.2"/m, 'Cargo.toml 应暴露锁定依赖 ab_glyph = "0.2"');
  assert.match(cargoToml, /^ttf-parser\s*=\s*"0\.25"/m, 'Cargo.toml 应暴露锁定依赖 ttf-parser = "0.25"');

  const rs = fs.readFileSync(RUNTIME_RS_PATH, 'utf8');
  const codeOnly = rs
    .split(/\r?\n/)
    .filter((line) => !/^\s*\/\//.test(line))
    .join('\n');
  assert.doesNotMatch(codeOnly, /catch_unwind/, 'P0-01: theme_runtime_v11.rs 代码不得依赖 catch_unwind');
  assert.match(codeOnly, /ttf_parser::Face::parse/, 'P0-01: 必须调用 ttf_parser::Face::parse');
  assert.match(codeOnly, /FontRef::try_from_slice/, 'P0-01: 必须调用 ab_glyph::FontRef::try_from_slice');
  assert.match(codeOnly, /DuplicateTableTag/, 'P0-01: 必须检测 SFNT 重复表标签');

  // P1-21 dir resource loaders
  assert.match(codeOnly, /pub fn resolve_and_install_active_fonts_with_dir\(/);
  assert.match(codeOnly, /pub fn resolve_icon_svg_from_dir\(/);
  assert.match(codeOnly, /pub fn resolve_scene_asset_path\(/);
  assert.match(codeOnly, /pub fn resolve_contained_theme_asset\(/);
});

test('12. P1-05 Studio 导入首个解析边界即拒绝重复键（根级与嵌套对象均拦截）', async () => {
  assert.throws(
    () => parseJsonRejectDuplicateKeys('{"id":"a","id":"b"}'),
    (err) => err && err.code === 'DUPLICATE_JSON_KEY' && err.duplicateKey === 'id'
  );
  assert.throws(
    () => parseJsonRejectDuplicateKeys('{"manifest":{"tokens":{"text":{"primary":"#fff","primary":"#000"}}}}'),
    (err) => err && err.code === 'DUPLICATE_JSON_KEY' && err.duplicateKey === 'primary'
  );
  assert.deepEqual(parseJsonRejectDuplicateKeys('{"a":1,"b":[true,null,"ok"]}'), { a: 1, b: [true, null, 'ok'] });

  const doc = createMockDom();
  const host = doc.createElement('div');
  doc.body.appendChild(host);
  let apiCalled = false;
  const handle = mountThemeStudio(host, {
    document: doc,
    apiPost: async () => {
      apiCalled = true;
      return { ok: true };
    },
  });

  const dupPayload = '{"manifest":{"id":"dup-test","name":"A","name":"B"}}';
  const res = await handle.importRawText(dupPayload, 'dup.soultheme');
  assert.equal(res.ok, false);
  assert.equal(res.error, 'DUPLICATE_JSON_KEY');
  assert.equal(apiCalled, false, '含重复键的 JSON 必须在首次解析边界直接拦截，绝不上传服务端');
  handle.destroy();
});

test('13. P1-11 三端 SVG 图标白名单与 viewBox 推导共享语料校验', () => {
  const corpusPass = [
    '<svg width="24" height="24" preserveAspectRatio="xMidYMid meet" role="img" aria-label="star" focusable="false" id="ico-1" color="currentColor"><path d="M2 12 L22 12" stroke="currentColor" stroke-miterlimit="4"/></svg>',
    '<svg viewBox="0 0 32 32" aria-hidden="true"><circle cx="16" cy="16" r="10" fill="none" stroke="currentColor" stroke-dasharray="2 2"/></svg>',
  ];
  for (const svg of corpusPass) {
    const r = sanitizeSvgMarkup(svg);
    assert.equal(r.ok, true, `合规语料应放行: ${r.reason}`);
    assert.match(r.sanitized, /viewBox="/);
  }
  const derived = sanitizeSvgMarkup(corpusPass[0]);
  assert.match(derived.sanitized, /viewBox="0 0 24 24"/);
  assert.match(derived.sanitized, /preserveAspectRatio="xMidYMid meet"/);
  assert.match(derived.sanitized, /stroke-miterlimit="4"/);

  const corpusFail = [
    '<svg><circle cx="12" cy="12" r="8"/></svg>',
    '<svg viewBox="0 0 24 24" onclick="x()"><circle cx="12" cy="12" r="8"/></svg>',
    '<svg viewBox="0 0 24 24" href="https://example.com"><circle cx="12" cy="12" r="8"/></svg>',
    '<svg viewBox="0 0 24 24"><foreignObject><div/></foreignObject></svg>',
  ];
  for (const svg of corpusFail) {
    assert.equal(sanitizeSvgMarkup(svg).ok, false, `非法语料必须拒绝: ${svg}`);
  }
});

test('14. P1-13 Studio 内嵌字体完整 UI、禁静默丢弃材料不全的字体、导入双向恢复', async () => {
  // Incomplete open-license embedded font MUST NOT be silently dropped when forPr=true; audit MUST block it explicitly!
  const st = createDefaultStudioState();
  st.typography.fontLicense = 'OFL-1.1';
  st.typography.embeddedFontAttached = true;
  st.typography.embeddedFontRole = 'display';
  st.typography.embeddedFontDataUri = '';
  st.typography.embeddedFontSha256 = '';
  st.typography.embeddedFontLicenseText = '';

  const draftForPr = buildSoulthemeDraft(st, { forPr: true });
  assert.equal(draftForPr.manifest.typography.embeddedFonts.length, 1, '材料不全的内嵌字体不得静默丢弃');
  const auditIncomplete = evaluateDraftThreeRedlines(draftForPr, { profile: 'community' });
  assert.equal(auditIncomplete.redlines.security, 'fail');
  assert.ok(auditIncomplete.findings.some((f) => f.code === 'R2_EMBEDDED_FONT_PROOF_MISSING'));
  assert.ok(auditIncomplete.findings.some((f) => f.code === 'R2_EMBEDDED_FONT_ASSET_MISSING'));

  // Complete embedded font + license passes R2 and survives import round-trip in Studio UI
  const fakeSha = 'b'.repeat(64);
  st.typography.embeddedFontDataUri = 'data:font/ttf;base64,AAEAAA==';
  st.typography.embeddedFontSha256 = fakeSha;
  st.typography.embeddedFontLicenseText = 'SIL Open Font License 1.1 full text';
  const completeDraft = buildSoulthemeDraft(st, { forPr: true });
  const auditComplete = evaluateDraftThreeRedlines(completeDraft, { profile: 'community' });
  assert.equal(auditComplete.redlines.security, 'pass');
  assert.ok(completeDraft.assets['assets/fonts/studio-display-font.ttf']);
  assert.ok(completeDraft.assets['assets/licenses/studio-display-font.txt']);

  const doc = createMockDom();
  const host = doc.createElement('div');
  doc.body.appendChild(host);
  const handle = mountThemeStudio(host, {
    document: doc,
    apiPost: async () => ({ ok: true }),
  });

  const imp = await handle.importRawText(JSON.stringify(completeDraft), 'font-roundtrip.soultheme');
  assert.equal(imp.ok, true);
  const roundtripped = handle.getDraft();
  assert.equal(roundtripped.manifest.typography.embeddedFonts.length, 1);
  assert.equal(roundtripped.manifest.typography.embeddedFonts[0].sha256, fakeSha);
  assert.ok(roundtripped.assets['assets/fonts/studio-display-font.ttf']);
  assert.ok(roundtripped.assets['assets/licenses/studio-display-font.txt']);

  // Verify embedded font UI controls render in creative tab
  const creativeTabBtn = host.querySelector('button[data-studio-slot="creative"]');
  assert.ok(creativeTabBtn);
  creativeTabBtn.click();
  assert.ok(host.querySelector('input[data-studio-embed-font-toggle]'));
  assert.ok(host.querySelector('input[data-studio-font-file]'));
  assert.ok(host.querySelector('textarea[data-studio-font-license-text]'));
  handle.destroy();
});

test('15. P1-17 & P1-22 & P1-23：motion=off CSS、资产 URL 破缓存、expectedRevision/409、正式 .soultheme 导出失败停下载', async () => {
  // P1-22: theme-surfaces.css must explicitly disable animations/transitions for [data-motion="off"]
  const surfacesCss = fs.readFileSync(SURFACES_CSS_PATH, 'utf8');
  assert.match(surfacesCss, /\[data-motion="off"\]\s*\*/, 'theme-surfaces.css 必须包含 [data-motion="off"] 规则');
  assert.match(surfacesCss, /transition:\s*none\s*!important;/, '[data-motion="off"] 必须强制关闭 transition');

  // P1-17: resolveThemeAssetUrl appends ?v=<assetDigest> to /api/themes/asset/... URLs
  const busted = resolveThemeAssetUrl(
    { id: 'custom-tide', backdrop: { image: 'bg.webp' }, assetDigest: 'dig12345' }
  );
  assert.equal(busted, '/api/themes/asset/custom-tide/bg.webp?v=dig12345');
  const compiled = compileThemeCss(
    { id: 'custom-tide', backdrop: { image: 'bg.webp' } },
    {},
    { assetDigest: 'rev999' }
  );
  assert.equal(compiled.assetUrl, '/api/themes/asset/custom-tide/bg.webp?v=rev999');

  // P1-17 & P1-23: Test createThemeEngine with mocked fetch for expectedRevision, 409 conflict, and failed .soultheme export
  const origFetch = globalThis.fetch;
  const origDoc = globalThis.document;
  const origWin = globalThis.window;
  const mockDoc = createMockDom();
  mockDoc.documentElement = mockDoc.createElement('html');
  let lastPostBody = null;
  let fetchMode = 'init';
  let downloadTriggered = false;

  const origCreateEl = mockDoc.createElement.bind(mockDoc);
  mockDoc.createElement = (tag) => {
    const node = origCreateEl(tag);
    if (String(tag).toLowerCase() === 'a') {
      node.click = () => { downloadTriggered = true; };
    }
    return node;
  };

  try {
    globalThis.document = mockDoc;
    globalThis.window = { addEventListener() {}, removeEventListener() {}, dispatchEvent() {} };
    const makeRes = (status, bodyObj) => ({
      ok: status >= 200 && status < 300,
      status,
      headers: new Headers({ 'content-type': 'application/json' }),
      json: async () => bodyObj,
      text: async () => JSON.stringify(bodyObj),
    });
    globalThis.fetch = async (url, init = {}) => {
      if (url === '/api/themes') {
        return makeRes(200, {
          ok: true,
          themes: [{ id: 'abyssal-biolume', name: 'Abyssal', colorScheme: 'dark', builtin: true }],
          state: { activeThemeId: 'abyssal-biolume', revision: 7, manifestDigest: 'd7', assetDigest: 'a7', overrides: {} },
          snapshot: { revision: 7, digest: 'd7', assetDigest: 'a7' },
        });
      }
      if (url === '/api/themes/active' && init.method === 'POST') {
        lastPostBody = JSON.parse(init.body);
        if (fetchMode === 'conflict-409') {
          return makeRes(409, { ok: false, error: 'revision conflict', state: { revision: 9 } });
        }
        return makeRes(200, { ok: true, state: { revision: 8, updatedAt: new Date().toISOString() }, snapshot: { revision: 8, digest: 'd8' } });
      }
      if (String(url).startsWith('/api/themes/export/')) {
        return makeRes(500, { ok: false, error: 'backend export down' });
      }
      return makeRes(404, { ok: false });
    };

    const engine = createThemeEngine();
    await engine.refresh();

    // Verify expectedRevision is sent and 409 conflict returns explicit conflict state
    fetchMode = 'conflict-409';
    const conflictRes = await engine.applyTheme('abyssal-biolume', { fontScale: 1.1 }, { persist: true });
    assert.equal(lastPostBody.expectedRevision, 7, 'applyTheme 必须携带已知 expectedRevision');
    assert.equal(conflictRes.ok, false);
    assert.equal(conflictRes.conflict, true);
    assert.equal(conflictRes.status, 409);

    // P1-23: Formal .soultheme export failure MUST NOT trigger fallback download & MUST return ok: false
    downloadTriggered = false;
    const expFail = await engine.exportTheme('abyssal-biolume', true, '.soultheme');
    assert.equal(expFail.ok, false);
    assert.equal(expFail.code, 'SOULTHEME_EXPORT_FAILED');
    assert.equal(downloadTriggered, false, '正式 .soultheme 导出失败时严禁下载伪包');

    engine.stopCrossEndSync();
  } finally {
    globalThis.fetch = origFetch;
    globalThis.document = origDoc;
    globalThis.window = origWin;
  }

  // Verify renderEvidence validator directly
  const evRes = evaluateRenderEvidenceRecords([{ platform: 'web', status: 'pass', viewport: { width: 1200, height: 800 }, metrics: { overflowX: 0 } }]);
  assert.equal(evRes.webRenderStatus, 'pass');
  assert.equal(evRes.nativeRenderStatus, 'pending');
});

// ── 5. Wave 9 R3 Final Closure & Real Core Integration Tests ────────────────

test('16. R3 P1-11 & P1-13 & P2-08 & P1-18 & P1-22：SVG 严格十进制词法、多字体无损往返、禁 WOFF2、ThemeCenter 同步、渲染证据严格校验', async () => {
  // P1-11: Strict decimal + lowercase `px` parity with Core & Rust
  assert.equal(sanitizeSvgMarkup('<svg width="24" height="24"><circle cx="12" cy="12" r="8"/></svg>').ok, true);
  assert.equal(sanitizeSvgMarkup('<svg width="24px" height="24.5px"><circle cx="12" cy="12" r="8"/></svg>').ok, true);
  assert.equal(sanitizeSvgMarkup('<svg width="24PX" height="24"><circle cx="12" cy="12" r="8"/></svg>').ok, false, '必须拒绝大写 24PX');
  assert.equal(sanitizeSvgMarkup('<svg width="2.4e1" height="24"><circle cx="12" cy="12" r="8"/></svg>').ok, false, '必须拒绝科学计数法 2.4e1');

  // P2-08: Studio font picker accepts ONLY .ttf,.otf (no woff2)
  const studioSrc = fs.readFileSync(STUDIO_JS_PATH, 'utf8');
  assert.doesNotMatch(studioSrc, /woff2/i, 'P2-08: Studio 不得再保留 WOFF2 选项');

  // P1-13: Multi-font (display + body + mono) import -> re-export lossless round-trip
  const sha1 = '1'.repeat(64);
  const sha2 = '2'.repeat(64);
  const sha3 = '3'.repeat(64);
  const multiFontPkg = {
    schema: 'agentsoul.soultheme/v1.1',
    manifest: {
      ...buildSoulthemeDraft(createDefaultStudioState()).manifest,
      id: 'multi-font-roundtrip',
      typography: {
        displayFont: 'OpenDisplay',
        bodyFont: 'OpenBody',
        monoFont: 'OpenMono',
        scale: 1.0,
        embeddedFonts: [
          { id: 'f-display', role: 'display', source: 'assets/fonts/f-display.ttf', format: 'ttf', sha256: sha1, license: 'OFL-1.1', licenseFile: 'assets/licenses/f-display.txt', commercialAllowed: true, redistributionAllowed: true },
          { id: 'f-body', role: 'body', source: 'assets/fonts/f-body.otf', format: 'otf', sha256: sha2, license: 'Apache-2.0', licenseFile: 'assets/licenses/f-body.txt', commercialAllowed: true, redistributionAllowed: true },
          { id: 'f-mono', role: 'mono', source: 'assets/fonts/f-mono.ttf', format: 'ttf', sha256: sha3, license: 'MIT', licenseFile: 'assets/licenses/f-mono.txt', commercialAllowed: true, redistributionAllowed: true },
        ],
      },
    },
    assets: {
      'assets/fonts/f-display.ttf': 'data:font/ttf;base64,AAEAAA==',
      'assets/fonts/f-body.otf': 'data:font/otf;base64,T1RUTw==',
      'assets/fonts/f-mono.ttf': 'data:font/ttf;base64,AAEAAA==',
      'assets/licenses/f-display.txt': 'data:text/plain;base64,T0ZMLTEuMQ==',
      'assets/licenses/f-body.txt': 'data:text/plain;base64,QXBhY2hlLTIuMA==',
      'assets/licenses/f-mono.txt': 'data:text/plain;base64,TUlU',
    },
  };

  const doc = createMockDom();
  const host = doc.createElement('div');
  doc.body.appendChild(host);
  const handle = mountThemeStudio(host, {
    document: doc,
    apiPost: async () => ({ ok: true }),
  });
  const impRes = await handle.importRawText(JSON.stringify(multiFontPkg), 'multi-font.soultheme');
  assert.equal(impRes.ok, true);
  const reExported = handle.getDraft();
  assert.equal(reExported.manifest.typography.embeddedFonts.length, 3, '多字体导入再导出必须保留全部 3 份字体');
  assert.deepEqual(
    reExported.manifest.typography.embeddedFonts.map((f) => f.role),
    ['display', 'body', 'mono']
  );
  assert.equal(reExported.manifest.typography.embeddedFonts[1].format, 'otf');
  assert.ok(reExported.assets['assets/fonts/f-display.ttf']);
  assert.ok(reExported.assets['assets/fonts/f-body.otf']);
  assert.ok(reExported.assets['assets/fonts/f-mono.ttf']);
  assert.ok(reExported.assets['assets/licenses/f-body.txt']);
  handle.destroy();

  // P1-22: Reject string-only metrics `{ result: "unknown" }`, mark `ok: false` as fail, preserve 4-state fields in normalizeAuditReport
  const badMetrics = evaluateRenderEvidenceRecords([
    { platform: 'web', status: 'pass', viewport: { width: 1440, height: 900 }, metrics: { result: 'unknown' } },
  ]);
  assert.equal(badMetrics.webRenderStatus, 'pending', '仅含字符串值的 metrics 不得判 PASS');
  assert.equal(badMetrics.invalidReasons.length, 1);

  const okFalseFail = evaluateRenderEvidenceRecords([
    { platform: 'native', ok: false, viewport: { width: 1280, height: 800 }, metrics: { overflowX: 12 } },
  ]);
  assert.equal(okFalseFail.nativeRenderStatus, 'fail', 'rec.ok === false 必须判为 fail');

  const normAudit = normalizeAuditReport({
    ok: true,
    audit: {
      status: 'pass',
      staticStatus: 'pass',
      webRenderStatus: 'pass',
      nativeRenderStatus: 'pending',
      overallStatus: 'pending',
      summary: { blockers: 0, warnings: 0, pending: 1 },
      redlines: { readability: 'pass', security: 'pass', responsive: 'pending' },
      findings: [],
    },
  });
  assert.equal(normAudit.staticStatus, 'pass');
  assert.equal(normAudit.webRenderStatus, 'pass');
  assert.equal(normAudit.nativeRenderStatus, 'pending');
  assert.equal(normAudit.overallStatus, 'pending');

  // P1-18: ThemeCenter Rust atomic builtin select & commit helper present
  const tcRs = fs.readFileSync(THEME_CENTER_RS_PATH, 'utf8');
  assert.match(tcRs, /pub fn select_builtin_and_commit\(/);
  assert.doesNotMatch(tcRs, /state\.draft_theme\s*=\s*tid;\s*\r?\n\s*let\s*\(saved_t,\s*saved_ov\)\s*=\s*state\.commit_current\(\)/);
});

test('17. R3 P1-17/P2-09 & P1-24 真实 Core handleThemesApi 四条客户端联调（Studio直导 / Web直导 / Remix保存 / 标准 .soultheme 包）', async () => {
  const tmpDataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-w9-r3-core-e2e-'));
  const server = http.createServer(async (req, res) => {
    const urlObj = new URL(req.url, 'http://127.0.0.1');
    const handled = await handleThemesApi(req, res, urlObj.pathname, { dataDir: tmpDataDir });
    if (!handled && !res.writableEnded) {
      res.statusCode = 404;
      res.end(JSON.stringify({ ok: false, error: 'not found' }));
    }
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  const baseUrl = `http://127.0.0.1:${port}`;

  const origFetch = globalThis.fetch;
  const origDoc = globalThis.document;
  const origWin = globalThis.window;
  const mockDoc = createMockDom();
  mockDoc.documentElement = mockDoc.createElement('html');

  const routeFetch = (url, init) => {
    const target = typeof url === 'string' && url.startsWith('/') ? `${baseUrl}${url}` : url;
    return origFetch(target, init);
  };

  try {
    globalThis.document = mockDoc;
    globalThis.window = { addEventListener() {}, removeEventListener() {}, dispatchEvent() {} };
    globalThis.fetch = routeFetch;

    const studioApiPost = async (url, payload) => {
      const r = await routeFetch(url, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      });
      const data = await r.json();
      if (!r.ok) return { ok: false, status: r.status, error: data.error, audit: data.audit, data };
      return data;
    };

    const host = mockDoc.createElement('div');
    mockDoc.body.appendChild(host);
    const studioHandle = mountThemeStudio(host, {
      document: mockDoc,
      apiPost: studioApiPost,
    });
    const engine = createThemeEngine();
    await engine.refresh();

    // Case 1: Studio directly imports a v1.1 manifest (NO `{ manifest }` wrapper!) -> Core 200
    const directV11A = {
      ...buildSoulthemeDraft(createDefaultStudioState()).manifest,
      id: 'r3-studio-direct-v11',
      name: 'R3 Studio Direct v1.1',
    };
    const r1 = await studioHandle.importRawText(JSON.stringify(directV11A), 'direct-v11.json');
    assert.equal(r1.ok, true, `Case 1 Studio 直接导入 v1.1 manifest 应 200 通过，实得: ${JSON.stringify(r1)}`);

    // Case 2: Web themeEngine.importBundle directly imports a v1.1 manifest -> Core 200
    const directV11B = {
      ...buildSoulthemeDraft(createDefaultStudioState()).manifest,
      id: 'r3-web-direct-v11',
      name: 'R3 Web Direct v1.1',
    };
    const r2 = await engine.importBundle(directV11B);
    assert.equal(r2.ok, true, `Case 2 Web importBundle 直接导入 v1.1 manifest 应 200 通过，实得: ${JSON.stringify(r2)}`);

    // Case 3: themes.html Remix save custom theme (direct v1 manifest stripped of server runtime fields, NO `{ manifest }` wrapper!) -> Core 200
    const baseTheme = engine.findTheme('abyssal-biolume');
    const remixManifest = JSON.parse(JSON.stringify(baseTheme));
    delete remixManifest.assets;
    delete remixManifest.wcag;
    delete remixManifest.source;
    delete remixManifest.installedAt;
    delete remixManifest.updatedAt;
    remixManifest.id = 'custom-r3-remix-e2e';
    remixManifest.builtin = false;
    remixManifest.schema = 'agentsoul.theme/v1';
    remixManifest.meta = { ...(remixManifest.meta || {}), name: 'R3 Remix Theme', category: 'custom' };
    remixManifest.motion = { ...(remixManifest.motion || {}), defaultMode: 'full' };
    const r3 = await engine.importBundle(remixManifest);
    assert.equal(r3.ok, true, `Case 3 Remix 直接保存自定义主题应 200 通过，实得: ${JSON.stringify(r3)}`);

    // Case 4: Standard `.soultheme` v1.1 signed package (packaged by Core `/api/themes/package` with real sha256) -> Studio & Web import 200
    const pkgDraft = buildSoulthemeDraft({
      ...createDefaultStudioState(),
      id: 'r3-signed-soultheme-pkg',
      name: 'R3 Signed Soultheme',
    });
    const packedRes = await studioApiPost('/api/themes/package', {
      manifest: pkgDraft.manifest,
      assets: pkgDraft.assets,
      profile: 'local',
    });
    assert.equal(packedRes.ok, true, `Core /api/themes/package 应成功生成标准签名包: ${JSON.stringify(packedRes)}`);
    assert.ok(packedRes.package && packedRes.package.schema === 'agentsoul.soultheme/v1.1');
    const r4 = await studioHandle.importRawText(JSON.stringify(packedRes.package), 'r3-signed.soultheme');
    assert.equal(r4.ok, true, `Case 4 标准 .soultheme v1.1 包导入应 200 通过，实得: ${JSON.stringify(r4)}`);

    // P1-17 & P2-09: Verify 409 conflict extracts `latestState` from `api.js` nested `res.data.state` against real Core!
    await engine.applyTheme('r3-studio-direct-v11', {}, { persist: true });
    const conflictRes = await engine.applyTheme('r3-web-direct-v11', {}, { persist: true, expectedRevision: 1 });
    assert.equal(conflictRes.ok, false);
    assert.equal(conflictRes.conflict, true);
    assert.equal(conflictRes.status, 409);
    assert.ok(conflictRes.latestState && typeof conflictRes.latestState === 'object', '409 必须从 res.data.state 提取出 latestState');

    studioHandle.destroy();
    engine.stopCrossEndSync();
  } finally {
    globalThis.fetch = origFetch;
    globalThis.document = origDoc;
    globalThis.window = origWin;
    await new Promise((resolve) => server.close(resolve));
    try { fs.rmSync(tmpDataDir, { recursive: true, force: true }); } catch {}
  }
});

// ── 6. Wave 9 R4 Final Approval Closure Tests (P1-08 / P1-13 / P1-18 / P1-22) ─

test('18. R4 P1-08：Web 隔离 auditOk=false 主题（预览/应用/导出零生效）+ Core 422 回滚且禁降级下载 JSON', async () => {
  const origFetch = globalThis.fetch;
  const origDoc = globalThis.document;
  const origWin = globalThis.window;
  const mockDoc = createMockDom();
  mockDoc.documentElement = mockDoc.createElement('html');
  let downloadTriggered = false;
  const origCreateEl = mockDoc.createElement.bind(mockDoc);
  mockDoc.createElement = (tag) => {
    const node = origCreateEl(tag);
    if (String(tag).toLowerCase() === 'a') {
      node.click = () => { downloadTriggered = true; };
    }
    return node;
  };

  const makeRes = (status, bodyObj) => ({
    ok: status >= 200 && status < 300,
    status,
    headers: new Headers({ 'content-type': 'application/json' }),
    json: async () => bodyObj,
    text: async () => JSON.stringify(bodyObj),
  });

  try {
    globalThis.document = mockDoc;
    globalThis.window = { addEventListener() {}, removeEventListener() {}, dispatchEvent() {} };
    globalThis.fetch = async (url, init = {}) => {
      if (url === '/api/themes') {
        return makeRes(200, {
          ok: true,
          themes: [
            { id: 'abyssal-biolume', name: 'Abyssal', colorScheme: 'dark', builtin: true, auditOk: true },
            { id: 'horizon-porcelain', name: 'Porcelain', colorScheme: 'light', builtin: true, auditOk: true },
            { id: 'bad-audit-theme', name: 'Bad Audit', colorScheme: 'dark', builtin: false, auditOk: false },
          ],
          state: { activeThemeId: 'abyssal-biolume', revision: 3, overrides: {} },
          snapshot: { revision: 3, digest: 'd3' },
        });
      }
      if (url === '/api/themes/active' && init.method === 'POST') {
        return makeRes(422, { ok: false, code: 'THEME_AUDIT_FAILED', error: 'WCAG readability failed' });
      }
      if (String(url).startsWith('/api/themes/export/')) {
        return makeRes(422, { ok: false, code: 'THEME_AUDIT_FAILED', error: 'export blocked by audit' });
      }
      return makeRes(404, { ok: false });
    };

    const engine = createThemeEngine();
    await engine.refresh();
    assert.equal(engine.getActive().activeThemeId, 'abyssal-biolume');
    assert.equal(mockDoc.documentElement.getAttribute('data-theme'), 'abyssal-biolume');

    // 1. auditOk === false isolated from findTheme / previewTheme / applyTheme / exportTheme
    assert.notEqual(engine.findTheme('bad-audit-theme').id, 'bad-audit-theme');
    const prevBlocked = engine.previewTheme('bad-audit-theme', {});
    assert.equal(prevBlocked.ok, false);
    assert.equal(prevBlocked.code, 'THEME_AUDIT_BLOCKED');
    assert.equal(engine.getActive().activeThemeId, 'abyssal-biolume');
    assert.equal(mockDoc.documentElement.getAttribute('data-theme'), 'abyssal-biolume');

    const applyBlocked = await engine.applyTheme('bad-audit-theme', {}, { persist: true });
    assert.equal(applyBlocked.ok, false);
    assert.equal(applyBlocked.persisted, false);
    assert.equal(applyBlocked.code, 'THEME_AUDIT_BLOCKED');
    assert.equal(engine.getActive().activeThemeId, 'abyssal-biolume');
    assert.equal(mockDoc.documentElement.getAttribute('data-theme'), 'abyssal-biolume');

    downloadTriggered = false;
    const expBlocked = await engine.exportTheme('bad-audit-theme', true, '.agentsoul-theme.json');
    assert.equal(expBlocked.ok, false);
    assert.equal(expBlocked.code, 'THEME_AUDIT_BLOCKED');
    assert.equal(downloadTriggered, false);

    // 2. Core HTTP 422 on applyTheme MUST return ok: false and roll back DOM & activeThemeId!
    const apply422 = await engine.applyTheme('horizon-porcelain', {}, { persist: true });
    assert.equal(apply422.ok, false);
    assert.equal(apply422.persisted, false);
    assert.equal(apply422.status, 422);
    assert.equal(engine.getActive().activeThemeId, 'abyssal-biolume', '422 审核拒绝必须回滚到此前有效主题');
    assert.equal(mockDoc.documentElement.getAttribute('data-theme'), 'abyssal-biolume');

    // 3. Core HTTP 422 on plain JSON export MUST stop download (NO client-fallback!)
    downloadTriggered = false;
    const exp422 = await engine.exportTheme('horizon-porcelain', true, '.agentsoul-theme.json');
    assert.equal(exp422.ok, false);
    assert.equal(exp422.status, 422);
    assert.equal(exp422.code, 'THEME_EXPORT_AUDIT_FAILED');
    assert.equal(downloadTriggered, false, '422 审核拒绝时普通 JSON 导出严禁回退下载');

    engine.stopCrossEndSync();
  } finally {
    globalThis.fetch = origFetch;
    globalThis.document = origDoc;
    globalThis.window = origWin;
  }

  // 4. themes.html marks auditOk===false cards disabled
  const html = fs.readFileSync(THEMES_HTML_PATH, 'utf8');
  assert.match(html, /auditOk\s*===\s*false/);
  assert.match(html, /data-audit-blocked="1"/);
});

test('19. R4 P1-13 & P1-18 & P1-22：取消嵌入省略字体、角色/许可编辑同步、420字许可零截断、渲染证据失败优先/严PASS、商店预览切Builtin', async () => {
  const sha1 = '1'.repeat(64);
  const sha2 = '2'.repeat(64);
  const sha3 = '3'.repeat(64);
  const longNotice420 = 'SIL Open Font License 1.1 Notice: ' + 'A'.repeat(386);
  assert.equal(longNotice420.length, 420);

  const threeFontPkg = {
    schema: 'agentsoul.soultheme/v1.1',
    manifest: {
      ...buildSoulthemeDraft(createDefaultStudioState()).manifest,
      id: 'r4-three-fonts',
      typography: {
        displayFont: 'OpenDisplay',
        bodyFont: 'OpenBody',
        monoFont: 'OpenMono',
        scale: 1.0,
        embeddedFonts: [
          { id: 'f-display', role: 'display', source: 'assets/fonts/f-display.ttf', format: 'ttf', sha256: sha1, license: 'OFL-1.1', licenseFile: 'assets/licenses/f-display.txt', licenseNotice: longNotice420, commercialAllowed: true, redistributionAllowed: true },
          { id: 'f-body', role: 'body', source: 'assets/fonts/f-body.otf', format: 'otf', sha256: sha2, license: 'Apache-2.0', licenseFile: 'assets/licenses/f-body.txt', commercialAllowed: true, redistributionAllowed: true },
          { id: 'f-mono', role: 'mono', source: 'assets/fonts/f-mono.ttf', format: 'ttf', sha256: sha3, license: 'MIT', licenseFile: 'assets/licenses/f-mono.txt', commercialAllowed: true, redistributionAllowed: true },
        ],
      },
    },
    assets: {
      'assets/fonts/f-display.ttf': 'data:font/ttf;base64,AAEAAA==',
      'assets/fonts/f-body.otf': 'data:font/otf;base64,T1RUTw==',
      'assets/fonts/f-mono.ttf': 'data:font/ttf;base64,AAEAAA==',
      'assets/licenses/f-display.txt': 'data:text/plain;base64,T0ZMLTEuMQ==',
      'assets/licenses/f-body.txt': 'data:text/plain;base64,QXBhY2hlLTIuMA==',
      'assets/licenses/f-mono.txt': 'data:text/plain;base64,TUlU',
    },
  };

  const doc = createMockDom();
  const host = doc.createElement('div');
  doc.body.appendChild(host);
  const handle = mountThemeStudio(host, {
    document: doc,
    apiPost: async () => ({ ok: true }),
  });

  // (1) Import 420-char licenseNotice -> re-export preserves all 420 chars without 300-char truncation!
  const imp = await handle.importRawText(JSON.stringify(threeFontPkg), 'three-fonts.soultheme');
  assert.equal(imp.ok, true);
  const afterImport = handle.getDraft();
  assert.equal(afterImport.manifest.typography.embeddedFonts[0].licenseNotice.length, 420, '420 字符合法许可声明不得被截断');

  // (2) Edit imported font role & license text -> re-export reflects updated values strictly!
  handle.setDraft({
    typography: {
      embeddedFontRole: 'mono',
      embeddedFontLicenseText: 'Updated OFL-1.1 Full License Body',
    },
  });
  const afterEdit = handle.getDraft();
  assert.equal(afterEdit.manifest.typography.embeddedFonts[0].role, 'mono');
  const expectedLicUri = `data:text/plain;base64,${Buffer.from('Updated OFL-1.1 Full License Body', 'utf8').toString('base64')}`;
  assert.equal(afterEdit.assets['assets/licenses/f-display.txt'], expectedLicUri);

  // (3) Uncheck embeddedFontAttached -> embeddedFonts & font/license assets MUST be completely omitted!
  handle.setDraft({ typography: { embeddedFontAttached: false } });
  const afterDisable = handle.getDraft();
  assert.equal(afterDisable.manifest.typography.embeddedFonts, undefined, '取消嵌入后不得再输出 embeddedFonts');
  assert.equal(
    Object.keys(afterDisable.assets).some((k) => k.startsWith('assets/fonts/') || k.startsWith('assets/licenses/')),
    false,
    '取消嵌入后不得残留字体或字体许可资产'
  );
  handle.destroy();

  // P1-22: Failure-First & Strict PASS parity with Core
  // (a) `{ platform: 'web', ok: false }` (missing viewport/metrics) alongside a PASS record MUST fail web!
  const failFirst = evaluateRenderEvidenceRecords([
    { platform: 'web', status: 'pass', viewport: { width: 1440, height: 900 }, metrics: { overflowX: 0 } },
    { platform: ' WEB ', ok: false },
  ]);
  assert.equal(failFirst.webRenderStatus, 'fail', '缺 viewport/metrics 的 ok:false 必须优先判 fail，不得被其他 PASS 覆盖');

  // (b) `{ platform: 'native', ok: true, viewport, metrics }` missing explicit `status: 'pass'` MUST NOT pass!
  const missingStatus = evaluateRenderEvidenceRecords([
    { platform: 'native', ok: true, viewport: { width: 1280, height: 800 }, metrics: { overflow: false } },
  ]);
  assert.equal(missingStatus.nativeRenderStatus, 'pending', '缺少显式 status:"pass" 仅凭 ok:true 不得判 PASS');

  // P1-18: Store builtin preview uses enter_preview_key with ThemeKey::Builtin(tid)
  const tcRs = fs.readFileSync(THEME_CENTER_RS_PATH, 'utf8');
  assert.match(tcRs, /state\.enter_preview_key\(preview_key\.clone\(\),\s*preview_theme,\s*preview_ov\.clone\(\)\)/);
  assert.match(tcRs, /\(\s*ThemeKey::Builtin\(tid\),\s*tid,\s*state\.draft_overrides\.clone\(\),\s*None,\s*\)/);
});
