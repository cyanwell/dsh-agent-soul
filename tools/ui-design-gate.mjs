#!/usr/bin/env node
// tools/ui-design-gate.mjs
// AgentSoul v2 —— 前端美学自动质检门禁（Visual Design Gate v2）
//
// 吸收 Visual Design Playbook (G-012 / G-014) 与 Phase 3 SSOT 核心机检规则，覆盖四大渲染面：
//   1. src/web/ & plugins/*/ui/   ：零外链 CDN 脚本/字体、零 filter: invert() 假暗夜 hack、主舞台防 object-fit: cover、
//                                   零 < 11.5px 蚂蚁字（px/rem/em/pt 全单位 + .mjs 扫描）、零未定义 CSS 变量
//   2. native/agent-soul-desktop/ ：零 < 11.0px 蚂蚁字（FontId::proportional / FontId::monospace / type_scale::MICRO）
//   3. themes/                    ：全部主题包体积 <= 2 MB、registry.json 与目录 100% 一致、WCAG 2.1 AA+ & 隐私路径零泄漏
//   4. DEC-001 & SSOT / Heritage  ：p3r-glm 主强调色锁定 #34E89E（拒绝 #49E6FF 回归）、零 token drift、遗产计数不变量
//                                   （极简 tmpRepo 夹具无 SSOT / tokens.css 时优雅跳过仓库级检查）
//
// 用法：
//   node tools/ui-design-gate.mjs [--json] [--root <repoRoot>]
// 退出码：0 = 通过，1 = 失败

import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import {
  validateThemeManifest,
  evaluateThemeWcag,
  ID_RE,
  MAX_COMMUNITY_PR_BYTES,
} from '../src/web/themes.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_ROOT = path.resolve(HERE, '..');
const PRIVACY_PATH_RE = /(?:[A-Za-z]:\\Users\\[^\\/\s]+|\/Users\/[^/\s]+|\/home\/[^/\s]+)/i;
export const GATE_VERSION = 2;
export const MIN_NATIVE_FONT_PX = 11.0;
export const MIN_WEB_FONT_PX = 11.5;
export const DEC_001_THEME_ID = 'p3r-glm';
export const DEC_001_ACCENT_HEX = '#34E89E';
export const DEC_001_REJECTED_HEX = '#49E6FF';

// Web CSS / 内联样式蚂蚁字（< 11.5px，覆盖 px / rem / em / pt 四种单位，0 布局技巧跳过；单行 /* gate-allow-micro */ 可显式豁免）
const WEB_FONT_SIZE_RE = /(?:^|[\s;{}"'`(,])font-size\s*:\s*([0-9]*\.?[0-9]+)\s*(px|rem|em|pt)\b/gi;
const GATE_ALLOW_MICRO_RE = /\/\*\s*gate-allow-micro\s*\*\//i;

// G-014: 外链 CDN 脚本/样式/字体（离线断网会导致白屏或字体塌陷）
const CDN_URL_RE = /https?:\/\/(?:cdn\.jsdelivr\.net|unpkg\.com|cdnjs\.cloudflare\.com|fonts\.googleapis\.com|fonts\.gstatic\.com|cdn\.bootcdn\.net|cdn\.staticfile\.org|cdn\.tailwindcss\.com|ajax\.googleapis\.com)[^"'\s)>]*/gi;

// G-012: 假暗夜 CSS filter: invert(...) 反相 hack
const FILTER_INVERT_RE = /filter\s*:\s*[^;{}]*invert\s*\(/gi;
const FE_TURBULENCE_RE = /\bfeTurbulence\b/gi;
const LANXI_FONT_RE = /Lanxi-/gi;
const LEGACY_RESPONSIVE_PAGES = [
  'context.html', 'dashboard.html', 'diary.html', 'galaxy-lab.html', 'galaxy.html', 'lumen.html',
  'organs.html', 'pairing.html', 'params.html', 'plugins.html', 'sphere.html', 'status.html', 'waker.html', 'yantai.html',
];

// G-012: 主舞台 / 画布使用 object-fit: cover 裁切构图
const STAGE_OBJECT_FIT_COVER_RE = /(#world|canvas|\.stage)[^{]*\{[^}]*object-fit\s*:\s*cover[^}]*\}/gis;

// Native egui 蚂蚁字（< 11.0px）
const NATIVE_FONT_CALL_RE = /FontId::(proportional|monospace)\s*\(\s*([0-9]+(?:\.[0-9]+)?)\s*\)/g;
const NATIVE_MICRO_CONST_RE = /\bpub\s+const\s+MICRO\s*:\s*f32\s*=\s*([0-9]+(?:\.[0-9]+)?)\s*;/g;

// Theme engine / 挂载宿主运行时动态注入或允许覆盖的 CSS 自定义属性
const KNOWN_DYNAMIC_CSS_VARS = new Set([
  '--bg-ambient',
  '--bg-art-fill',
  '--bg-art-size',
  '--bg-art-pos',
  '--bg-scrim',
  '--accent-rgb',
  '--accent-secondary-rgb',
  '--font-scale',
  '--companion-aura-rgb',
  '--companion-secondary-rgb',
  '--companion-gold-rgb',
  '--mx',
  '--my',
  '--ov-dock-top',
  '--ov-dock-right',
  '--ov-launcher-right',
  '--ov-launcher-bottom',
]);

function walkFiles(rootDir, extRe) {
  const out = [];
  if (!rootDir || !fs.existsSync(rootDir)) return out;
  const walk = (dir) => {
    let entries;
    try { entries = fs.readdirSync(dir, { withFileTypes: true }); } catch { return; }
    for (const ent of entries) {
      if (ent.name === 'node_modules' || ent.name === 'target' || ent.name.startsWith('.')) continue;
      const full = path.join(dir, ent.name);
      if (ent.isDirectory()) walk(full);
      else if (ent.isFile() && extRe.test(ent.name)) out.push(full);
    }
  };
  walk(rootDir);
  return out;
}

function lineNumberAt(text, index) {
  let line = 1;
  for (let i = 0; i < index && i < text.length; i += 1) {
    if (text.charCodeAt(i) === 10) line += 1;
  }
  return line;
}

function findBodyMonospaceRules(cssText) {
  const hits = [];
  const ruleRe = /([^{}]+)\{([^{}]*)\}/g;
  let match;
  while ((match = ruleRe.exec(cssText)) !== null) {
    if (!/(?:^|[,\s])body(?:$|[.#:[\s])/i.test(match[1])) continue;
    if (/font(?:-family)?\s*:[^;}]*monospace/i.test(match[2])) {
      hits.push(match.index);
    }
  }
  return hits;
}

function stripCssCommentsPreserveLines(cssText) {
  return String(cssText || '')
    .replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, ' '))
    .replace(/<!--[\s\S]*?-->/g, (m) => m.replace(/[^\n]/g, ' '));
}

function extractCssVarCalls(text) {
  const calls = [];
  const startRe = /\bvar\s*\(/gi;
  let m;
  while ((m = startRe.exec(text)) !== null) {
    const openIdx = text.indexOf('(', m.index);
    if (openIdx < 0) continue;
    let depth = 1;
    let i = openIdx + 1;
    let commaIdx = -1;
    while (i < text.length && depth > 0) {
      const ch = text[i];
      if (ch === '(') depth += 1;
      else if (ch === ')') depth -= 1;
      else if (ch === ',' && depth === 1 && commaIdx === -1) commaIdx = i;
      i += 1;
    }
    if (depth !== 0) continue;
    const innerEnd = i - 1;
    const arg0 = (commaIdx >= 0 ? text.slice(openIdx + 1, commaIdx) : text.slice(openIdx + 1, innerEnd)).trim();
    const fallback = commaIdx >= 0 ? text.slice(commaIdx + 1, innerEnd).trim() : null;
    const nameMatch = /^(--[a-zA-Z0-9_-]+)$/.exec(arg0);
    if (nameMatch) {
      calls.push({ name: nameMatch[1], fallback, index: m.index });
    }
    startRe.lastIndex = i;
  }
  return calls;
}

function isCssVarCallResolved(name, fallback, definedSet, localSet, strictCssFile) {
  if (definedSet.has(name) || localSet.has(name)) return true;
  if (strictCssFile) return false;
  if (!fallback) return false;
  const nestedCalls = extractCssVarCalls(fallback);
  if (nestedCalls.length === 0) return true;
  return nestedCalls.every((sub) => isCssVarCallResolved(sub.name, sub.fallback, definedSet, localSet, false));
}

function dirSizeBytes(dir) {
  let total = 0;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, ent.name);
    if (ent.isDirectory()) total += dirSizeBytes(full);
    else if (ent.isFile()) total += fs.statSync(full).size;
  }
  return total;
}

function toRel(rootDir, absPath) {
  return path.relative(rootDir, absPath).replace(/\\/g, '/');
}

function normHex(v) {
  return String(v || '').trim().toUpperCase();
}

function detectRootFontPx(absRoot, explicitRootFontPx) {
  if (Number.isFinite(explicitRootFontPx) && explicitRootFontPx > 0) {
    return explicitRootFontPx;
  }
  const baseCssPath = path.join(absRoot, 'src', 'web', 'shared', 'base.css');
  if (fs.existsSync(baseCssPath)) {
    const baseCss = stripCssCommentsPreserveLines(fs.readFileSync(baseCssPath, 'utf8'));
    const m = /html\s*\{[^}]*font-size\s*:\s*(?:calc\(\s*)?([0-9]+(?:\.[0-9]+)?)\s*px/i.exec(baseCss);
    if (m) {
      const px = Number(m[1]);
      if (Number.isFinite(px) && px > 0) return px;
    }
  }
  return 16.0;
}

function convertWebFontToPx(value, unit, rootFontPx) {
  const u = String(unit || 'px').toLowerCase();
  if (u === 'px') return value;
  if (u === 'rem' || u === 'em') return value * rootFontPx;
  if (u === 'pt') return value * (96 / 72);
  return value;
}

function collectDefinedCssVars(cssText, outSet) {
  const stripped = stripCssCommentsPreserveLines(cssText);
  const defRe = /(--[a-zA-Z0-9_-]+)\s*:/g;
  let m;
  while ((m = defRe.exec(stripped)) !== null) {
    outSet.add(m[1]);
  }
}

function collectDynamicVarsFromThemeEngine(jsText, outSet) {
  const defRe = /['"`](--[a-zA-Z0-9_-]+)\s*:/g;
  const setPropRe = /setProperty\(\s*['"](--[a-zA-Z0-9_-]+)['"]/g;
  let m;
  while ((m = defRe.exec(jsText)) !== null) outSet.add(m[1]);
  while ((m = setPropRe.exec(jsText)) !== null) outSet.add(m[1]);
}

function extractP3rGlmAccentFromSsot(ssot) {
  const candidates = [];
  if (!ssot || typeof ssot !== 'object') return candidates;

  const dec001 = ssot.decisions?.['DEC-001'] || ssot.dec001;
  if (dec001 && typeof dec001 === 'object') {
    const val = dec001.authoritativeAccent || dec001.accentPrimary || dec001.accent;
    if (typeof val === 'string') candidates.push({ path: 'decisions.DEC-001', value: val });
  }

  const checkCollection = (col, label) => {
    if (!col) return;
    if (Array.isArray(col)) {
      const hit = col.find((item) => item && item.id === DEC_001_THEME_ID);
      if (hit) {
        const val = hit.tokens?.accent?.primary || hit.accent?.primary || hit.accentPrimary || (typeof hit.accent === 'string' ? hit.accent : null);
        if (typeof val === 'string') candidates.push({ path: `${label}[id=${DEC_001_THEME_ID}]`, value: val });
      }
    } else if (typeof col === 'object' && col[DEC_001_THEME_ID] && typeof col[DEC_001_THEME_ID] === 'object') {
      const hit = col[DEC_001_THEME_ID];
      const val = hit.tokens?.accent?.primary || hit.accent?.primary || hit.accentPrimary || (typeof hit.accent === 'string' ? hit.accent : null);
      if (typeof val === 'string') candidates.push({ path: `${label}.${DEC_001_THEME_ID}`, value: val });
    }
  };

  checkCollection(ssot.themes, 'themes');
  checkCollection(ssot.p3rCast, 'p3rCast');
  checkCollection(ssot.p3rRoster, 'p3rRoster');
  checkCollection(ssot.palettes, 'palettes');
  return candidates;
}

export function runUiDesignGate({ rootDir = DEFAULT_ROOT, rootFontPx: explicitRootFontPx } = {}) {
  const absRoot = path.resolve(rootDir);
  const webDir = path.join(absRoot, 'src', 'web');
  const pluginsDir = path.join(absRoot, 'plugins');
  const themesDir = path.join(absRoot, 'themes');
  const nativeSrcDir = path.join(absRoot, 'native', 'agent-soul-desktop', 'src');
  const tokensCssPath = path.join(webDir, 'shared', 'tokens.css');
  const ssotPath = path.join(absRoot, 'contracts', 'theme-tokens-ssot.json');
  const syncThemeTokensPath = path.join(absRoot, 'tools', 'sync-theme-tokens.mjs');

  const rootFontPx = detectRootFontPx(absRoot, explicitRootFontPx);
  const hasTokensCss = fs.existsSync(tokensCssPath);
  const hasSsot = fs.existsSync(ssotPath);

  const failures = [];
  const warnings = [];
  const stats = {
    gateVersion: GATE_VERSION,
    rootFontPx,
    webFilesScanned: 0,
    pluginUiFilesScanned: 0,
    cssFilesCheckedForVars: 0,
    nativeFilesScanned: 0,
    themesScanned: 0,
    ssotChecked: hasSsot,
    cssVarsLookupSkipped: !hasTokensCss,
  };

  const addFail = (rule, file, line, message) => {
    failures.push({ rule, file, line: line || null, message });
  };
  const addWarn = (rule, file, line, message) => {
    warnings.push({ rule, file, line: line || null, message });
  };

  const scanWebMinFont = (fp, rel, content) => {
    const lines = content.split(/\r?\n/);
    for (let i = 0; i < lines.length; i += 1) {
      const lineText = lines[i];
      if (GATE_ALLOW_MICRO_RE.test(lineText)) continue;
      WEB_FONT_SIZE_RE.lastIndex = 0;
      let mFont;
      while ((mFont = WEB_FONT_SIZE_RE.exec(lineText)) !== null) {
        const rawNum = Number(mFont[1]);
        const unit = mFont[2].toLowerCase();
        const px = convertWebFontToPx(rawNum, unit, rootFontPx);
        if (Number.isFinite(px) && px > 0 && px < MIN_WEB_FONT_PX) {
          addFail(
            'WEB-MIN-FONT-11.5PX',
            rel,
            i + 1,
            `检测到 < ${MIN_WEB_FONT_PX.toFixed(1)}px Web 蚂蚁字：font-size: ${mFont[1]}${unit}（折合 ${px.toFixed(2)}px @root=${rootFontPx}px，最低可读字号红线为 ${MIN_WEB_FONT_PX.toFixed(1)}px）`,
          );
        }
      }
    }
  };

  const scanWebCommon = (fp, rel, ext, content) => {
    // 1) 零外链 CDN 脚本/字体（G-014）
    CDN_URL_RE.lastIndex = 0;
    let mCdn;
    while ((mCdn = CDN_URL_RE.exec(content)) !== null) {
      addFail(
        'G-014-NO-CDN',
        rel,
        lineNumberAt(content, mCdn.index),
        `检测到禁止的外链 CDN 资源（离线运行会断字体或白屏）：${mCdn[0]}`,
      );
    }

    // 2) 零 filter: invert( 假暗夜 hack & 主舞台 object-fit: cover（G-012）
    if (ext === '.css' || ext === '.html' || ext === '.htm') {
      FILTER_INVERT_RE.lastIndex = 0;
      let mInv;
      while ((mInv = FILTER_INVERT_RE.exec(content)) !== null) {
        addFail(
          'G-012-NO-FILTER-INVERT',
          rel,
          lineNumberAt(content, mInv.index),
          '检测到 `filter: invert(` 假暗夜反相 hack，请使用原生双色板语义变量替代。',
        );
      }

      STAGE_OBJECT_FIT_COVER_RE.lastIndex = 0;
      let mCover;
      while ((mCover = STAGE_OBJECT_FIT_COVER_RE.exec(content)) !== null) {
        addFail(
          'G-012-STAGE-CONTAIN',
          rel,
          lineNumberAt(content, mCover.index),
          `主舞台/画布 (${mCover[1]}) 禁止使用 \`object-fit: cover\`，请改用 \`object-fit: contain\` 防非 16:9 视口裁切。`,
        );
      }
    }

    // 2.5) Web 零 < 11.5px 蚂蚁字（覆盖 .html / .htm / .css / .js / .mjs）
    if (ext === '.css' || ext === '.html' || ext === '.htm' || ext === '.js' || ext === '.mjs') {
      scanWebMinFont(fp, rel, content);
    }
  };

  // ── Check 1 & 2：扫描 src/web/（零外链 CDN + 零 filter: invert + 主舞台 object-fit + 零 <11.5px） ──
  const webFiles = walkFiles(webDir, /\.(html|htm|css|js|mjs)$/i);
  stats.webFilesScanned = webFiles.length;

  for (const fp of webFiles) {
    const rel = toRel(absRoot, fp);
    const ext = path.extname(fp).toLowerCase();
    const content = fs.readFileSync(fp, 'utf8');

    scanWebCommon(fp, rel, ext, content);

    if (ext === '.css' || ext === '.js' || ext === '.mjs' || ext === '.html' || ext === '.htm' || ext === '.svg') {
      FE_TURBULENCE_RE.lastIndex = 0;
      let noiseMatch;
      while ((noiseMatch = FE_TURBULENCE_RE.exec(content)) !== null) {
        addFail('WEB-NO-FE-TURBULENCE', rel, lineNumberAt(content, noiseMatch.index), 'feTurbulence noise filters are prohibited in theme surfaces');
      }
      LANXI_FONT_RE.lastIndex = 0;
      let lanxiMatch;
      while ((lanxiMatch = LANXI_FONT_RE.exec(content)) !== null) {
        addFail('WEB-NO-LANXI-FONT', rel, lineNumberAt(content, lanxiMatch.index), 'Lanxi- font-family references are prohibited');
      }
      if (ext === '.css' || ext === '.html' || ext === '.htm') {
        const cssForBodyCheck = stripCssCommentsPreserveLines(content);
        for (const bodyRuleIndex of findBodyMonospaceRules(cssForBodyCheck)) {
          addFail('WEB-NO-BODY-MONOSPACE', rel, lineNumberAt(cssForBodyCheck, bodyRuleIndex), 'body-level monospace hard-coding is prohibited');
        }
      }
    }

    // 柔和提示：HTML 可见区域未清理占位文案
    if (ext === '.html' || ext === '.htm') {
      const visibleHtml = content
        .replace(/<script[\s\S]*?<\/script>/gi, ' ')
        .replace(/<style[\s\S]*?<\/style>/gi, ' ')
        .replace(/<!--[\s\S]*?-->/g, ' ');
      const placeholderHit = visibleHtml.match(/Lorem ipsum|TODO_UI|占位文案/i);
      if (placeholderHit) {
        addWarn(
          'G-014-PLACEHOLDER',
          rel,
          null,
          `检测到疑似占位文案「${placeholderHit[0]}」，建议交付前清理。`,
        );
      }
    }
  }

  // ── Check 2.6：扫描 plugins/*/ui/（覆盖 .html / .htm / .css / .js / .mjs） ──
  if (hasTokensCss) {
    const tokensText = stripCssCommentsPreserveLines(fs.readFileSync(tokensCssPath, 'utf8'));
    const scrimDeclarations = [...tokensText.matchAll(/--as-scrim-[a-z0-9-]+\s*:\s*([^;]+);/gi)];
    for (const match of scrimDeclarations.slice(-3)) {
      const alphas = [...match[1].matchAll(/rgba?\(\s*[^,()]+\s*,\s*[^,()]+\s*,\s*[^,()]+\s*,\s*([0-9]*\.?[0-9]+)\s*\)/gi)].map((m) => Number(m[1]));
      if (alphas.length === 0 || alphas.some((alpha) => alpha > 0.5)) {
        addFail('WEB-LIGHT-SCRIM-ALPHA', 'src/web/shared/tokens.css', lineNumberAt(tokensText, match.index), `light scrim alpha must be <= 0.50 (${alphas.length ? Math.max(...alphas).toFixed(2) : 'unparseable'})`);
      }
    }
  }
  for (const pageName of LEGACY_RESPONSIVE_PAGES) {
    const pagePath = path.join(webDir, pageName);
    if (!fs.existsSync(pagePath)) continue;
    const pageText = stripCssCommentsPreserveLines(fs.readFileSync(pagePath, 'utf8'));
    for (const width of ['960px', '680px']) {
      const breakpointRe = new RegExp(String.raw`@media\s*\([^)]*max-width\s*:\s*${width}\s*\)`, 'i');
      if (!breakpointRe.test(pageText)) {
        addFail('WEB-LEGACY-RESPONSIVE', toRel(absRoot, pagePath), null, `legacy HTML page is missing @media max-width: ${width}`);
      }
    }
  }

  const pluginUiFiles = [];
  if (fs.existsSync(pluginsDir)) {
    for (const ent of fs.readdirSync(pluginsDir, { withFileTypes: true })) {
      if (!ent.isDirectory() || ent.name.startsWith('.')) continue;
      const uiDir = path.join(pluginsDir, ent.name, 'ui');
      if (fs.existsSync(uiDir)) {
        pluginUiFiles.push(...walkFiles(uiDir, /\.(html|htm|css|js|mjs)$/i));
      }
    }
    stats.pluginUiFilesScanned = pluginUiFiles.length;
    for (const fp of pluginUiFiles) {
      const rel = toRel(absRoot, fp);
      const ext = path.extname(fp).toLowerCase();
      const content = fs.readFileSync(fp, 'utf8');
      scanWebCommon(fp, rel, ext, content);
    }
  }

  // ── Check 2.7：CSS 未定义自定义属性 var(--foo) 检测（覆盖 .css/.html/.htm/.js/.mjs；tokens.css 缺失时优雅跳过跨仓查表） ──
  const scannedVarFiles = [
    ...webFiles,
    ...pluginUiFiles,
  ].filter((fp) => /\.(css|html|htm|js|mjs)$/i.test(fp));
  if (hasTokensCss) {
    const definedCssVars = new Set(KNOWN_DYNAMIC_CSS_VARS);
    const coreTokenSources = [
      tokensCssPath,
      path.join(webDir, 'themes', 'agentsoul-ion', 'ion.tokens.css'),
      path.join(webDir, 'shared', 'theme-surfaces.css'),
      path.join(webDir, 'onyx.css'),
      path.join(webDir, 'shared', 'base.css'),
      path.join(webDir, 'shared', 'preset-ui.css'),
      path.join(webDir, 'shared', 'components.css'),
      path.join(webDir, 'shared', 'ion-motion-v3.css'),
    ];
    for (const srcPath of coreTokenSources) {
      if (fs.existsSync(srcPath)) {
        collectDefinedCssVars(fs.readFileSync(srcPath, 'utf8'), definedCssVars);
      }
    }
    const themeEnginePath = path.join(webDir, 'shared', 'theme-engine.js');
    if (fs.existsSync(themeEnginePath)) {
      collectDynamicVarsFromThemeEngine(fs.readFileSync(themeEnginePath, 'utf8'), definedCssVars);
    }

    stats.cssFilesCheckedForVars = scannedVarFiles.length;
    for (const fp of scannedVarFiles) {
      const rel = toRel(absRoot, fp);
      const ext = path.extname(fp).toLowerCase();
      const strictCssFile = ext === '.css';
      const stripped = stripCssCommentsPreserveLines(fs.readFileSync(fp, 'utf8'));
      const localDefs = new Set();
      collectDefinedCssVars(stripped, localDefs);
      if (!strictCssFile) {
        collectDynamicVarsFromThemeEngine(stripped, localDefs);
      }

      const calls = extractCssVarCalls(stripped);
      for (const call of calls) {
        if (!isCssVarCallResolved(call.name, call.fallback, definedCssVars, localDefs, strictCssFile)) {
          addFail(
            'CSS-UNDEFINED-VAR',
            rel,
            lineNumberAt(stripped, call.index),
            `检测到未定义的 CSS 自定义属性引用：var(${call.name})（既未在 tokens/ion/surfaces 等核心表中定义，也未在当前文件或已知主题动态属性中声明${strictCssFile ? '' : '，且无有效回退值'}）`,
          );
        }
      }
    }
  }

  // ── Check 3：扫描 native/agent-soul-desktop/src/（零 < 11.0px 蚂蚁字） ──
  const rustFiles = walkFiles(nativeSrcDir, /\.rs$/i);
  stats.nativeFilesScanned = rustFiles.length;

  for (const fp of rustFiles) {
    const rel = toRel(absRoot, fp);
    const content = fs.readFileSync(fp, 'utf8');

    NATIVE_FONT_CALL_RE.lastIndex = 0;
    let mFont;
    while ((mFont = NATIVE_FONT_CALL_RE.exec(content)) !== null) {
      const kind = mFont[1];
      const px = Number(mFont[2]);
      if (Number.isFinite(px) && px < MIN_NATIVE_FONT_PX) {
        addFail(
          'NATIVE-MIN-FONT-11PX',
          rel,
          lineNumberAt(content, mFont.index),
          `检测到 < ${MIN_NATIVE_FONT_PX.toFixed(1)}px 蚂蚁字：FontId::${kind}(${mFont[2]})（最低可读字号红线为 11.0px）`,
        );
      }
    }

    NATIVE_MICRO_CONST_RE.lastIndex = 0;
    let mMicro;
    while ((mMicro = NATIVE_MICRO_CONST_RE.exec(content)) !== null) {
      const px = Number(mMicro[1]);
      if (Number.isFinite(px) && px < MIN_NATIVE_FONT_PX) {
        addFail(
          'NATIVE-MIN-FONT-11PX',
          rel,
          lineNumberAt(content, mMicro.index),
          `type_scale::MICRO 定义为 ${mMicro[1]}px < ${MIN_NATIVE_FONT_PX.toFixed(1)}px 可读字号红线`,
        );
      }
    }
  }

  // ── Check 4：校验 themes/ 体积 <= 2MB + registry.json 与目录一致 + CSS 规则 + DEC-001 ──
  if (fs.existsSync(themesDir)) {
    const themeCssFiles = walkFiles(themesDir, /\.css$/i);
    for (const fp of themeCssFiles) {
      const rel = toRel(absRoot, fp);
      const content = fs.readFileSync(fp, 'utf8');
      FILTER_INVERT_RE.lastIndex = 0;
      let mInv;
      while ((mInv = FILTER_INVERT_RE.exec(content)) !== null) {
        addFail('G-012-NO-FILTER-INVERT', rel, lineNumberAt(content, mInv.index), '主题样式禁止使用 `filter: invert(` 假暗夜反相 hack');
      }
      CDN_URL_RE.lastIndex = 0;
      let mCdn;
      while ((mCdn = CDN_URL_RE.exec(content)) !== null) {
        addFail('G-014-NO-CDN', rel, lineNumberAt(content, mCdn.index), `主题样式禁止外链 CDN：${mCdn[0]}`);
      }
    }

    const dirSlugs = [];
    for (const ent of fs.readdirSync(themesDir, { withFileTypes: true })) {
      if (!ent.isDirectory() || ent.name.startsWith('_') || ent.name.startsWith('.')) continue;
      dirSlugs.push(ent.name);
    }
    dirSlugs.sort();
    stats.themesScanned = dirSlugs.length;

    const dirSizeMap = new Map();
    for (const slug of dirSlugs) {
      const tDir = path.join(themesDir, slug);
      const relDir = toRel(absRoot, tDir);
      const mfPath = path.join(tDir, 'manifest.json');
      const totalBytes = dirSizeBytes(tDir);
      dirSizeMap.set(slug, totalBytes);

      if (totalBytes > MAX_COMMUNITY_PR_BYTES) {
        addFail(
          'THEME-MAX-2MB',
          relDir,
          null,
          `主题包 "${slug}" 体积 ${totalBytes} 字节超过 2 MB（${MAX_COMMUNITY_PR_BYTES} 字节）上限，请将大资源移至 externalAssets`,
        );
      }
      if (!fs.existsSync(mfPath)) {
        addFail('THEME-MANIFEST-MISSING', relDir, null, `主题目录 "${slug}" 缺少 manifest.json`);
        continue;
      }
      const rawText = fs.readFileSync(mfPath, 'utf8');
      if (PRIVACY_PATH_RE.test(rawText)) {
        addFail('THEME-PRIVACY-PATH', toRel(absRoot, mfPath), null, `主题 "${slug}" manifest.json 包含本机绝对路径`);
      }
      let parsed;
      try {
        parsed = JSON.parse(rawText.replace(/^\uFEFF/, ''));
      } catch (e) {
        addFail('THEME-MANIFEST-JSON', toRel(absRoot, mfPath), null, `manifest.json 解析失败：${e.message}`);
        continue;
      }
      if (!ID_RE.test(slug) || parsed.id !== slug) {
        addFail('THEME-ID-MISMATCH', toRel(absRoot, mfPath), null, `目录名 "${slug}" 与 manifest.id ("${parsed.id}") 不一致`);
      }
      const checked = validateThemeManifest(parsed);
      if (!checked.ok) {
        addFail('THEME-SCHEMA', toRel(absRoot, mfPath), null, `Schema 校验失败：${(checked.errors || []).join('; ')}`);
      } else {
        const wcag = checked.wcag || evaluateThemeWcag(checked.manifest);
        if (!wcag || !wcag.pass) {
          addFail('THEME-WCAG', toRel(absRoot, mfPath), null, `WCAG 2.1 AA 未通过：${wcag ? wcag.violations.join('; ') : 'unknown'}`);
        }
      }

      // DEC-001：p3r-glm 主强调色锁定 #34E89E（拒绝 #49E6FF 回归）
      if (slug === DEC_001_THEME_ID) {
        const primary = normHex(parsed?.tokens?.accent?.primary);
        if (primary !== DEC_001_ACCENT_HEX) {
          const lineMatch = /"primary"\s*:\s*"[^"]*"/.exec(rawText);
          addFail(
            'DEC-001-ACCENT',
            toRel(absRoot, mfPath),
            lineMatch ? lineNumberAt(rawText, lineMatch.index) : null,
            `DEC-001 违规：${DEC_001_THEME_ID} tokens.accent.primary 为 "${primary || '(empty)'}"，必须锁定为 ${DEC_001_ACCENT_HEX}（严禁回归 ${DEC_001_REJECTED_HEX}）`,
          );
        }
      }
    }

    // 校验 themes/registry.json 与目录 100% 一致
    const regPath = path.join(themesDir, 'registry.json');
    const relReg = toRel(absRoot, regPath);
    if (!fs.existsSync(regPath)) {
      addFail('THEME-REGISTRY-MISSING', relReg, null, '缺少 themes/registry.json（请运行 node tools/sync-themes-repo.mjs 生成）');
    } else {
      let reg;
      try {
        reg = JSON.parse(fs.readFileSync(regPath, 'utf8').replace(/^\uFEFF/, ''));
      } catch (e) {
        addFail('THEME-REGISTRY-JSON', relReg, null, `themes/registry.json 解析失败：${e.message}`);
        reg = null;
      }
      if (reg) {
        const items = Array.isArray(reg.themes) ? reg.themes : [];
        if (reg.count !== items.length) {
          addFail('THEME-REGISTRY-COUNT', relReg, null, `registry.json count (${reg.count}) 与 themes.length (${items.length}) 不一致`);
        }
        const regIds = items.map((x) => String((x && x.id) || '')).filter(Boolean).sort();
        const dirSet = new Set(dirSlugs);
        const regSet = new Set(regIds);

        for (const slug of dirSlugs) {
          if (!regSet.has(slug)) {
            addFail('THEME-REGISTRY-DRIFT', relReg, null, `目录 themes/${slug} 未登记在 themes/registry.json 中`);
          }
        }
        for (const item of items) {
          const id = String((item && item.id) || '');
          if (!dirSet.has(id)) {
            addFail('THEME-REGISTRY-DRIFT', relReg, null, `registry.json 中登记了不存在的主题目录：${id}`);
            continue;
          }
          const expectedPath = `themes/${id}/manifest.json`;
          if (item.path !== expectedPath) {
            addFail('THEME-REGISTRY-PATH', relReg, null, `registry.json 条目 "${id}" path 为 "${item.path}"，应为 "${expectedPath}"`);
          }
          if (Number(item.sizeBytes) > MAX_COMMUNITY_PR_BYTES) {
            addFail('THEME-MAX-2MB', relReg, null, `registry.json 条目 "${id}" 声明体积超过 2 MB`);
          }
        }
      }
    }
  }

  // ── Check 5：DEC-001 在 src/web/themes.html 中的硬编码防回归 ──
  const themesHtmlPath = path.join(webDir, 'themes.html');
  if (fs.existsSync(themesHtmlPath)) {
    const themesHtml = fs.readFileSync(themesHtmlPath, 'utf8');
    const glmEntryRe = /\{\s*[^}]*\bid\s*:\s*(['"])p3r-glm\1[^}]*\}/g;
    let mGlm;
    while ((mGlm = glmEntryRe.exec(themesHtml)) !== null) {
      const entryText = mGlm[0];
      const accentMatch = /\baccent\s*:\s*(['"])(#[0-9a-fA-F]{3,8})\1/.exec(entryText);
      if (accentMatch) {
        const hex = normHex(accentMatch[2]);
        if (hex !== DEC_001_ACCENT_HEX) {
          addFail(
            'DEC-001-ACCENT',
            'src/web/themes.html',
            lineNumberAt(themesHtml, mGlm.index + accentMatch.index),
            `DEC-001 违规：src/web/themes.html 中 p3r-glm accent 为 "${hex}"，必须锁定为 ${DEC_001_ACCENT_HEX}（严禁回归 ${DEC_001_REJECTED_HEX}）`,
          );
        }
      }
    }
  }

  // ── Check 6：SSOT Token Drift 与 Heritage 计数（缺失 contracts/theme-tokens-ssot.json 时优雅跳过） ──
  if (hasSsot) {
    let ssot = null;
    try {
      ssot = JSON.parse(fs.readFileSync(ssotPath, 'utf8').replace(/^\uFEFF/, ''));
    } catch (e) {
      addFail('SSOT-SCHEMA', 'contracts/theme-tokens-ssot.json', null, `SSOT 解析失败：${e.message}`);
    }

    if (ssot) {
      const ssotDec001Entries = extractP3rGlmAccentFromSsot(ssot);
      for (const hit of ssotDec001Entries) {
        if (normHex(hit.value) !== DEC_001_ACCENT_HEX) {
          addFail(
            'DEC-001-ACCENT',
            'contracts/theme-tokens-ssot.json',
            null,
            `DEC-001 违规：SSOT ${hit.path} 为 "${normHex(hit.value)}"，必须锁定为 ${DEC_001_ACCENT_HEX}`,
          );
        }
      }

      if (fs.existsSync(syncThemeTokensPath)) {
        try {
          execFileSync(process.execPath, [syncThemeTokensPath, '--check'], {
            cwd: absRoot,
            encoding: 'utf8',
            stdio: 'pipe',
            windowsHide: true,
          });
        } catch (err) {
          const detail = [err.stderr, err.stdout, err.message].filter(Boolean).join(' | ').trim().slice(0, 400);
          addFail(
            'SSOT-TOKEN-DRIFT',
            'tools/sync-theme-tokens.mjs',
            null,
            `SSOT 同步检查 (--check) 失败：${detail || 'exit non-zero'}`,
          );
        }
      }

      // 交叉校验 ion.tokens.css <-> ion_tokens.rs
      const ionCssPath = path.join(webDir, 'themes', 'agentsoul-ion', 'ion.tokens.css');
      const ionRsPath = path.join(nativeSrcDir, 'ion_tokens.rs');
      if (fs.existsSync(ionCssPath) && fs.existsSync(ionRsPath)) {
        const ionCss = fs.readFileSync(ionCssPath, 'utf8');
        const ionRs = fs.readFileSync(ionRsPath, 'utf8');
        const rustConsts = new Map();
        for (const rm of ionRs.matchAll(/pub\s+const\s+([A-Z0-9_]+)\s*:\s*&str\s*=\s*"([^"]*)";/g)) {
          rustConsts.set(rm[1], rm[2]);
        }
        for (const cm of ionCss.matchAll(/--ion-([a-z0-9-]+)\s*:\s*([^;]+);/gi)) {
          const key = cm[1].replace(/-/g, '_').toUpperCase();
          const cssVal = cm[2].trim();
          const rsVal = rustConsts.get(key);
          if (rsVal === undefined) {
            addFail('SSOT-TOKEN-DRIFT', toRel(absRoot, ionRsPath), null, `ion_tokens.rs 缺少与 --ion-${cm[1]} 对应的常量 ${key}`);
          } else if (rsVal.toLowerCase() !== cssVal.toLowerCase()) {
            addFail('SSOT-TOKEN-DRIFT', toRel(absRoot, ionCssPath), null, `ION Token 漂移：--ion-${cm[1]} (${cssVal}) != ${key} (${rsVal})`);
          }
        }
      }

      // 交叉校验 onyx.css <-> onyx.rs（ONYX_DARK 核心字段）
      const onyxCssPath = path.join(webDir, 'onyx.css');
      const onyxRsPath = path.join(nativeSrcDir, 'onyx.rs');
      if (fs.existsSync(onyxCssPath) && fs.existsSync(onyxRsPath)) {
        const onyxCss = stripCssCommentsPreserveLines(fs.readFileSync(onyxCssPath, 'utf8'));
        const onyxRs = fs.readFileSync(onyxRsPath, 'utf8');
        const cssDarkBlock = /\.onyx\s*\{([\s\S]*?)\n\}/.exec(onyxCss)?.[1] || '';
        const rsDarkBlock = /pub\s+const\s+ONYX_DARK\s*:\s*OnyxTokens\s*=\s*OnyxTokens\s*\{([\s\S]*?)\n\};/.exec(onyxRs)?.[1] || '';
        if (cssDarkBlock && rsDarkBlock) {
          const cssVars = {};
          for (const m of cssDarkBlock.matchAll(/(--[a-z0-9-]+)\s*:\s*([^;]+);/gi)) {
            cssVars[m[1]] = m[2].trim().toUpperCase();
          }
          const rsFields = {};
          for (const m of rsDarkBlock.matchAll(/([a-z_]+)\s*:\s*hex\((0x[0-9a-fA-F]{6})\)/g)) {
            rsFields[m[1]] = `#${m[2].slice(2).toUpperCase()}`;
          }
          const pairs = [
            ['background', '--background'],
            ['card', '--card'],
            ['border', '--border'],
            ['secondary', '--secondary'],
            ['foreground', '--foreground'],
            ['primary', '--primary'],
            ['success', '--success'],
            ['warning', '--warning'],
            ['error', '--error'],
          ];
          for (const [rf, ck] of pairs) {
            if (rsFields[rf] && cssVars[ck] && rsFields[rf] !== cssVars[ck]) {
              addFail('SSOT-TOKEN-DRIFT', toRel(absRoot, onyxCssPath), null, `Onyx Token 漂移：${ck} (${cssVars[ck]}) != ONYX_DARK.${rf} (${rsFields[rf]})`);
            }
          }
        }
      }

      // Heritage 计数不变量（仅当对应目录/文件存在时验证）
      const expectedWebHtml = Number(ssot.heritageCounts?.webHtmlCount ?? ssot.heritageCounts?.webHtmlPages ?? 25);
      if (fs.existsSync(webDir)) {
        const htmlPages = fs.readdirSync(webDir, { withFileTypes: true }).filter((d) => d.isFile() && /\.html$/i.test(d.name));
        if (htmlPages.length > 0 && htmlPages.length < expectedWebHtml) {
          addFail('HERITAGE-COUNT', 'src/web', null, `Web HTML 页面数 ${htmlPages.length} 低于遗产红线 ${expectedWebHtml}`);
        }
      }

      const themeRsPath = path.join(nativeSrcDir, 'theme.rs');
      const expectedDesktopThemes = Number(ssot.heritageCounts?.themeIdCount ?? ssot.heritageCounts?.desktopThemes ?? 16);
      if (fs.existsSync(themeRsPath)) {
        const themeRs = fs.readFileSync(themeRsPath, 'utf8');
        const allBlock = /impl\s+ThemeId\s*\{[\s\S]*?const\s+ALL\s*:\s*\[[^\]]+\]\s*=\s*\[([\s\S]*?)\];/.exec(themeRs);
        if (allBlock) {
          const items = allBlock[1].split(',').map((s) => s.replace(/\/\/.*$/, '').trim()).filter(Boolean);
          if (items.length < expectedDesktopThemes) {
            addFail('HERITAGE-COUNT', toRel(absRoot, themeRsPath), null, `ThemeId::ALL 数量 ${items.length} 低于遗产红线 ${expectedDesktopThemes}`);
          }
        }
      }

      const surfaceWhitelistFiles = [
        'src/web/themes.mjs',
        'src/web/theme-audit.mjs',
        'src/web/shared/theme-studio.js',
        'src/web/shared/theme-engine.js',
      ];
      for (const relFile of surfaceWhitelistFiles) {
        const absFile = path.join(absRoot, relFile);
        if (fs.existsSync(absFile)) {
          const txt = fs.readFileSync(absFile, 'utf8');
          if (!/['"]tactical-hud['"]/.test(txt)) {
            addFail('HERITAGE-SURFACE-STYLE', relFile, null, `${relFile} 缺少 SurfaceStyle 'tactical-hud'（8 表面遗产不变量）`);
          }
        }
      }
    }
  }

  const ruleCount = (prefix) => failures.filter((f) => f.rule.startsWith(prefix)).length;
  const checks = {
    noFeTurbulence: { pass: ruleCount('WEB-NO-FE-TURBULENCE') === 0, failCount: ruleCount('WEB-NO-FE-TURBULENCE') },
    noLanxiFonts: { pass: ruleCount('WEB-NO-LANXI-FONT') === 0, failCount: ruleCount('WEB-NO-LANXI-FONT') },
    noBodyMonospace: { pass: ruleCount('WEB-NO-BODY-MONOSPACE') === 0, failCount: ruleCount('WEB-NO-BODY-MONOSPACE') },
    lightScrimAlpha: { pass: ruleCount('WEB-LIGHT-SCRIM-ALPHA') === 0, failCount: ruleCount('WEB-LIGHT-SCRIM-ALPHA') },
    legacyResponsive: { pass: ruleCount('WEB-LEGACY-RESPONSIVE') === 0, failCount: ruleCount('WEB-LEGACY-RESPONSIVE') },
    noExternalCdn: { pass: ruleCount('G-014-NO-CDN') === 0, failCount: ruleCount('G-014-NO-CDN') },
    noFilterInvert: { pass: ruleCount('G-012-NO-FILTER-INVERT') === 0, failCount: ruleCount('G-012-NO-FILTER-INVERT') },
    noStageCoverCrop: { pass: ruleCount('G-012-STAGE-CONTAIN') === 0, failCount: ruleCount('G-012-STAGE-CONTAIN') },
    webMinFont11px: { pass: ruleCount('WEB-MIN-FONT-') === 0, failCount: ruleCount('WEB-MIN-FONT-') },
    undefinedCssVars: { pass: ruleCount('CSS-UNDEFINED-VAR') === 0, failCount: ruleCount('CSS-UNDEFINED-VAR'), skipped: !hasTokensCss },
    nativeMinFont11px: { pass: ruleCount('NATIVE-MIN-FONT-11PX') === 0, failCount: ruleCount('NATIVE-MIN-FONT-11PX') },
    themesBudgetAndRegistry: { pass: ruleCount('THEME-') === 0, failCount: ruleCount('THEME-') },
    dec001Accent: { pass: ruleCount('DEC-001-') === 0, failCount: ruleCount('DEC-001-') },
    ssotTokenSync: {
      pass: ruleCount('SSOT-') === 0 && ruleCount('HERITAGE-') === 0,
      failCount: ruleCount('SSOT-') + ruleCount('HERITAGE-'),
      skipped: !hasSsot,
    },
  };

  return {
    ok: failures.length === 0,
    passed: failures.length === 0,
    gateVersion: GATE_VERSION,
    root: absRoot,
    stats,
    checks,
    failCount: failures.length,
    warnCount: warnings.length,
    failures,
    warnings,
  };
}

function parseCliArgs(argv) {
  let json = false;
  let rootDir = DEFAULT_ROOT;
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if (a === '--json') json = true;
    else if (a === '--root' && argv[i + 1]) {
      rootDir = path.resolve(argv[i + 1]);
      i += 1;
    }
  }
  return { json, rootDir };
}

function isDirectRun() {
  if (!process.argv[1]) return false;
  const self = fileURLToPath(import.meta.url);
  const norm = (p) => {
    try { return fs.realpathSync(p).toLowerCase(); } catch { return path.resolve(p).toLowerCase(); }
  };
  return norm(process.argv[1]) === norm(self);
}

if (isDirectRun()) {
  const { json, rootDir } = parseCliArgs(process.argv.slice(2));
  const report = runUiDesignGate({ rootDir });

  if (json) {
    console.log(JSON.stringify(report, null, 2));
  } else {
    console.log(`=== AgentSoul UI Design Gate (v2) ===`);
    console.log(`Root   : ${report.root}`);
    console.log(`Scanned: ${report.stats.webFilesScanned} web files, ${report.stats.pluginUiFilesScanned} plugin UI files, ${report.stats.nativeFilesScanned} Rust UI files, ${report.stats.themesScanned} theme packs (rootFont=${report.stats.rootFontPx}px)`);
    console.log(`Checks :`);
    console.log(`  [${report.checks.noFeTurbulence.pass ? 'PASS' : 'FAIL'}] Zero feTurbulence theme-surface noise`);
    console.log(`  [${report.checks.noLanxiFonts.pass ? 'PASS' : 'FAIL'}] Zero Lanxi- font references`);
    console.log(`  [${report.checks.noBodyMonospace.pass ? 'PASS' : 'FAIL'}] Zero body-level monospace hard-coding`);
    console.log(`  [${report.checks.lightScrimAlpha.pass ? 'PASS' : 'FAIL'}] Light scrim alpha <= 0.50`);
    console.log(`  [${report.checks.legacyResponsive.pass ? 'PASS' : 'FAIL'}] Legacy pages include 960px and 680px breakpoints`);
    console.log(`  [${report.checks.noExternalCdn.pass ? 'PASS' : 'FAIL'}] Zero external CDN scripts/fonts (G-014)`);
    console.log(`  [${report.checks.noFilterInvert.pass ? 'PASS' : 'FAIL'}] Zero filter: invert() fake dark-mode hacks (G-012)`);
    console.log(`  [${report.checks.noStageCoverCrop.pass ? 'PASS' : 'FAIL'}] Zero main-stage object-fit: cover cropping (G-012)`);
    console.log(`  [${report.checks.webMinFont11px.pass ? 'PASS' : 'FAIL'}] Zero < 11.5px ant-sized fonts in Web & Plugin UI (px/rem/em/pt)`);
    console.log(`  [${report.checks.undefinedCssVars.skipped ? 'SKIP' : report.checks.undefinedCssVars.pass ? 'PASS' : 'FAIL'}] Zero undefined CSS custom property references`);
    console.log(`  [${report.checks.nativeMinFont11px.pass ? 'PASS' : 'FAIL'}] Zero < 11.0px ant-sized fonts in native desktop UI`);
    console.log(`  [${report.checks.themesBudgetAndRegistry.pass ? 'PASS' : 'FAIL'}] Themes <= 2 MB & registry.json synced with directories`);
    console.log(`  [${report.checks.dec001Accent.pass ? 'PASS' : 'FAIL'}] DEC-001: p3r-glm accent locked to #34E89E`);
    console.log(`  [${report.checks.ssotTokenSync.skipped ? 'SKIP' : report.checks.ssotTokenSync.pass ? 'PASS' : 'FAIL'}] SSOT token sync & Heritage invariants`);

    if (report.failures.length > 0) {
      console.log(`\nFailures (${report.failures.length}):`);
      for (const f of report.failures) {
        console.log(`  [FAIL] [${f.rule}] ${f.file}${f.line ? ':' + f.line : ''} — ${f.message}`);
      }
    }
    if (report.warnings.length > 0) {
      console.log(`\nWarnings (${report.warnings.length}):`);
      for (const w of report.warnings) {
        console.log(`  [WARN] [${w.rule}] ${w.file}${w.line ? ':' + w.line : ''} — ${w.message}`);
      }
    }

    console.log(`\nRESULT: ${report.ok ? 'PASS' : 'FAIL'} (${report.failCount} fail, ${report.warnCount} warn)`);
  }

  process.exit(report.ok ? 0 : 1);
}
