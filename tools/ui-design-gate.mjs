#!/usr/bin/env node
// tools/ui-design-gate.mjs
// AgentSoul v2.6.0 —— 前端美学自动质检门禁（Visual Design Gate）
//
// 吸收 Visual Design Playbook (G-012 / G-014) 核心机检规则，覆盖四大渲染面：
//   1. src/web/ & plugins/*/ui/   ：零外链 CDN 脚本/字体、零 filter: invert() 假暗夜 hack、主舞台防 object-fit: cover、零 < 11.0px 蚂蚁字
//   2. native/agent-soul-desktop/ ：零 < 11.0px 蚂蚁字（FontId::proportional / FontId::monospace / type_scale::MICRO）
//   3. themes/                    ：全部主题包体积 <= 2 MB、registry.json 与目录 100% 一致、WCAG 2.1 AA+ & 隐私路径零泄漏
//
// 用法：
//   node tools/ui-design-gate.mjs [--json] [--root <repoRoot>]
// 退出码：0 = 通过，1 = 失败

import fs from 'node:fs';
import path from 'node:path';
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
const MIN_NATIVE_FONT_PX = 11.0;
const MIN_WEB_FONT_PX = 11.0;

// Web CSS / 内联样式蚂蚁字（< 11.0px，0px 布局技巧跳过；单行 /* gate-allow-micro */ 可显式豁免）
const WEB_FONT_SIZE_RE = /\bfont-size\s*:\s*([0-9]+(?:\.[0-9]+)?)\s*px\b/gi;
const GATE_ALLOW_MICRO_RE = /\/\*\s*gate-allow-micro\s*\*\//i;

// G-014: 外链 CDN 脚本/样式/字体（离线断网会导致白屏或字体塌陷）
const CDN_URL_RE = /https?:\/\/(?:cdn\.jsdelivr\.net|unpkg\.com|cdnjs\.cloudflare\.com|fonts\.googleapis\.com|fonts\.gstatic\.com|cdn\.bootcdn\.net|cdn\.staticfile\.org|cdn\.tailwindcss\.com|ajax\.googleapis\.com)[^"'\s)>]*/gi;

// G-012: 假暗夜 CSS filter: invert(...) 反相 hack
const FILTER_INVERT_RE = /filter\s*:\s*[^;{}]*invert\s*\(/gi;

// G-012: 主舞台 / 画布使用 object-fit: cover 裁切构图
const STAGE_OBJECT_FIT_COVER_RE = /(#world|canvas|\.stage)[^{]*\{[^}]*object-fit\s*:\s*cover[^}]*\}/gis;

// Native egui 蚂蚁字（< 11.0px）
const NATIVE_FONT_CALL_RE = /FontId::(proportional|monospace)\s*\(\s*([0-9]+(?:\.[0-9]+)?)\s*\)/g;
const NATIVE_MICRO_CONST_RE = /\bpub\s+const\s+MICRO\s*:\s*f32\s*=\s*([0-9]+(?:\.[0-9]+)?)\s*;/g;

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

export function runUiDesignGate({ rootDir = DEFAULT_ROOT } = {}) {
  const absRoot = path.resolve(rootDir);
  const webDir = path.join(absRoot, 'src', 'web');
  const pluginsDir = path.join(absRoot, 'plugins');
  const themesDir = path.join(absRoot, 'themes');
  const nativeSrcDir = path.join(absRoot, 'native', 'agent-soul-desktop', 'src');

  const failures = [];
  const warnings = [];
  const stats = {
    webFilesScanned: 0,
    pluginUiFilesScanned: 0,
    nativeFilesScanned: 0,
    themesScanned: 0,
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
        const px = Number(mFont[1]);
        if (Number.isFinite(px) && px > 0 && px < MIN_WEB_FONT_PX) {
          addFail(
            'WEB-MIN-FONT-11PX',
            rel,
            i + 1,
            `检测到 < ${MIN_WEB_FONT_PX.toFixed(1)}px Web 蚂蚁字：font-size: ${mFont[1]}px（最低可读字号红线为 11px）`,
          );
        }
      }
    }
  };

  // ── Check 1 & 2：扫描 src/web/（零外链 CDN + 零 filter: invert + 主舞台 object-fit） ──
  const webFiles = walkFiles(webDir, /\.(html|htm|css|js|mjs)$/i);
  stats.webFilesScanned = webFiles.length;

  for (const fp of webFiles) {
    const rel = toRel(absRoot, fp);
    const ext = path.extname(fp).toLowerCase();
    const content = fs.readFileSync(fp, 'utf8');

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

    // 2) 零 filter: invert( 假暗夜 hack（G-012）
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

    // 2.5) Web 零 < 11px 蚂蚁字（覆盖 .html / .htm / .css / .js）
    if (ext === '.css' || ext === '.html' || ext === '.htm' || ext === '.js') {
      scanWebMinFont(fp, rel, content);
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

  // ── Check 2.6：扫描 plugins/*/ui/（零 < 11.0px Web 蚂蚁字） ──
  if (fs.existsSync(pluginsDir)) {
    const pluginUiFiles = [];
    for (const ent of fs.readdirSync(pluginsDir, { withFileTypes: true })) {
      if (!ent.isDirectory() || ent.name.startsWith('.')) continue;
      const uiDir = path.join(pluginsDir, ent.name, 'ui');
      if (fs.existsSync(uiDir)) {
        pluginUiFiles.push(...walkFiles(uiDir, /\.(html|htm|css|js)$/i));
      }
    }
    stats.pluginUiFilesScanned = pluginUiFiles.length;
    for (const fp of pluginUiFiles) {
      const rel = toRel(absRoot, fp);
      const content = fs.readFileSync(fp, 'utf8');
      scanWebMinFont(fp, rel, content);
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

  // ── Check 4：校验 themes/ 体积 <= 2MB + registry.json 与目录一致 + CSS 规则 ──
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

  const ruleCount = (prefix) => failures.filter((f) => f.rule.startsWith(prefix)).length;
  const checks = {
    noExternalCdn: { pass: ruleCount('G-014-NO-CDN') === 0, failCount: ruleCount('G-014-NO-CDN') },
    noFilterInvert: { pass: ruleCount('G-012-NO-FILTER-INVERT') === 0, failCount: ruleCount('G-012-NO-FILTER-INVERT') },
    noStageCoverCrop: { pass: ruleCount('G-012-STAGE-CONTAIN') === 0, failCount: ruleCount('G-012-STAGE-CONTAIN') },
    webMinFont11px: { pass: ruleCount('WEB-MIN-FONT-11PX') === 0, failCount: ruleCount('WEB-MIN-FONT-11PX') },
    nativeMinFont11px: { pass: ruleCount('NATIVE-MIN-FONT-11PX') === 0, failCount: ruleCount('NATIVE-MIN-FONT-11PX') },
    themesBudgetAndRegistry: { pass: ruleCount('THEME-') === 0, failCount: ruleCount('THEME-') },
  };

  return {
    ok: failures.length === 0,
    passed: failures.length === 0,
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
    console.log(`=== AgentSoul UI Design Gate (v2.6.0) ===`);
    console.log(`Root   : ${report.root}`);
    console.log(`Scanned: ${report.stats.webFilesScanned} web files, ${report.stats.pluginUiFilesScanned} plugin UI files, ${report.stats.nativeFilesScanned} Rust UI files, ${report.stats.themesScanned} theme packs`);
    console.log(`Checks :`);
    console.log(`  [${report.checks.noExternalCdn.pass ? 'PASS' : 'FAIL'}] Zero external CDN scripts/fonts (G-014)`);
    console.log(`  [${report.checks.noFilterInvert.pass ? 'PASS' : 'FAIL'}] Zero filter: invert() fake dark-mode hacks (G-012)`);
    console.log(`  [${report.checks.noStageCoverCrop.pass ? 'PASS' : 'FAIL'}] Zero main-stage object-fit: cover cropping (G-012)`);
    console.log(`  [${report.checks.webMinFont11px.pass ? 'PASS' : 'FAIL'}] Zero < 11.0px ant-sized fonts in Web & Plugin UI`);
    console.log(`  [${report.checks.nativeMinFont11px.pass ? 'PASS' : 'FAIL'}] Zero < 11.0px ant-sized fonts in native desktop UI`);
    console.log(`  [${report.checks.themesBudgetAndRegistry.pass ? 'PASS' : 'FAIL'}] Themes <= 2 MB & registry.json synced with directories`);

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
