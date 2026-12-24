import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import vm from 'node:vm';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { runUiDesignGate, MIN_WEB_FONT_PX, DEC_001_ACCENT_HEX, DEC_001_REJECTED_HEX } from '../tools/ui-design-gate.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');
const WEB_DIR = path.join(ROOT, 'src', 'web');

const ALL_PAGES = [
  'galaxy.html',
  'shell.html',
  'vital.html',
  'echo.html',
  'events.html',
  'plugins.html',
  'settings.html',
  'setup.html',
  'pairing.html',
  'phone.html',
];

const SHARED_MODULES = [
  'shared/tokens.css',
  'shared/base.css',
  'shared/components.css',
  'shared/api.js',
  'shared/shell.js',
  'shared/live2d-stage.js',
];

const GHOST_CSS_VARS = [
  '--as-dim2',
  '--as-green',
  '--as-amber',
  '--as-red',
  '--as-code-bg',
  '--as-overlay',
];

/** 提取 HTML 内所有内联 <script> 块（跳过仅带 src 属性的外链脚本，识别 importmap/json）。 */
function extractInlineScripts(html) {
  const blocks = [];
  const re = /<script\b([^>]*)>([\s\S]*?)<\/script>/gi;
  let m;
  while ((m = re.exec(html)) !== null) {
    const attrs = m[1] || '';
    const code = (m[2] || '').trim();
    if (/\bsrc\s*=/i.test(attrs) || !code) continue;
    const isJson = /\btype\s*=\s*['"]?(?:importmap|application\/json)['"]?/i.test(attrs);
    const isModule = /\btype\s*=\s*['"]?module['"]?/i.test(attrs);
    blocks.push({ isJson, isModule, code });
  }
  return blocks;
}

/** 校验内联脚本语法：importmap/JSON 用 JSON.parse，ESM 用 node --check，普通脚本用 vm.Script。 */
function checkScriptSyntax(code, { isJson, isModule, label }) {
  if (isJson) {
    JSON.parse(code);
    return;
  }
  if (!isModule) {
    new vm.Script(code, { filename: label });
    return;
  }
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-ui-check-'));
  const tmpFile = path.join(tmpDir, 'inline.mjs');
  try {
    fs.writeFileSync(tmpFile, code, 'utf8');
    execFileSync(process.execPath, ['--check', tmpFile], { stdio: 'pipe' });
  } finally {
    try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
  }
}

test('1. 全部 9 个工作台/功能页面均存在且非空', () => {
  for (const rel of ALL_PAGES) {
    const full = path.join(WEB_DIR, rel);
    assert.ok(fs.existsSync(full), `缺失页面文件：src/web/${rel}`);
    const st = fs.statSync(full);
    assert.ok(st.isFile() && st.size > 200, `页面文件为空或过小：src/web/${rel}`);
  }
});

test('2. 全部 6 个共享设计系统模块均存在且非空', () => {
  for (const rel of SHARED_MODULES) {
    const full = path.join(WEB_DIR, rel);
    assert.ok(fs.existsSync(full), `缺失共享模块：src/web/${rel}`);
    const st = fs.statSync(full);
    assert.ok(st.isFile() && st.size > 0, `共享模块为空：src/web/${rel}`);
  }
});

test('3. 零幽灵变量：shared/tokens.css 完整定义全部兼容 CSS 变量', () => {
  const tokensPath = path.join(WEB_DIR, 'shared', 'tokens.css');
  assert.ok(fs.existsSync(tokensPath), '缺失 src/web/shared/tokens.css');
  const css = fs.readFileSync(tokensPath, 'utf8');
  for (const v of GHOST_CSS_VARS) {
    const defRe = new RegExp(v.replace(/[-/\\^$*+?.()|[\]{}]/g, '\\$&') + '\\s*:');
    assert.match(css, defRe, `tokens.css 未定义变量 ${v}`);
  }
});

test('4. 零显卡杀手：aurora.js 不含旧版创建 24 个全屏 filter: blur 节点的逻辑', () => {
  const auroraPath = path.join(WEB_DIR, 'aurora.js');
  assert.ok(fs.existsSync(auroraPath), '缺失 src/web/aurora.js');
  const js = fs.readFileSync(auroraPath, 'utf8');
  assert.doesNotMatch(js, /filter\s*[:=]\s*['"`][^'"`]*blur\s*\(/i, 'aurora.js 仍包含内联 filter: blur() DOM 节点生成逻辑');
  assert.doesNotMatch(js, /for\s*\([^)]*<\s*24\b/i, 'aurora.js 仍包含旧版 24 层光斑循环');
});

test('5. setup.html 严禁包含被拒精简模式与外挂拆包误导文案', () => {
  const setupPath = path.join(WEB_DIR, 'setup.html');
  assert.ok(fs.existsSync(setupPath), '缺失 src/web/setup.html');
  const html = fs.readFileSync(setupPath, 'utf8');
  assert.doesNotMatch(html, /mode\s*['"]?\s*[:=]\s*['"]?memory/i, 'setup.html 严禁出现 mode: memory');
  assert.doesNotMatch(html, /精简模式/, 'setup.html 严禁出现「精简模式」文案');
  assert.doesNotMatch(html, /扩展包/, 'setup.html 严禁出现「扩展包」文案');
  assert.doesNotMatch(html, /\baddon\b/i, 'setup.html 严禁出现 addon 误导文案');
});

test('6. 全部 9 个 HTML 页面的内联 <script> 块均通过零 SyntaxError 校验', () => {
  for (const rel of ALL_PAGES) {
    const full = path.join(WEB_DIR, rel);
    assert.ok(fs.existsSync(full), `缺失页面：src/web/${rel}`);
    const html = fs.readFileSync(full, 'utf8');
    const scripts = extractInlineScripts(html);
    assert.ok(scripts.length > 0, `页面缺少内联脚本：src/web/${rel}`);
    scripts.forEach((blk, idx) => {
      assert.doesNotThrow(
        () => checkScriptSyntax(blk.code, { isJson: blk.isJson, isModule: blk.isModule, label: `${rel}#script-${idx}` }),
        `脚本语法错误：${rel} 第 ${idx + 1} 个内联 script`
      );
    });
  }
});

test('7. src/web/ 目录干净：不存在临时测试页与 .bak-* 遗留文件', () => {
  const entries = fs.readdirSync(WEB_DIR);
  assert.ok(!entries.includes('_bloomtest.html'), '存在遗留临时文件 src/web/_bloomtest.html');
  assert.ok(!entries.includes('_t3d.html'), '存在遗留临时文件 src/web/_t3d.html');
  const baks = entries.filter((name) => /\.bak-/i.test(name));
  assert.deepEqual(baks, [], `存在未清理备份文件：${baks.join(', ')}`);
});

test('8. 隐私与安全基线：8 个工作台与功能页面不含硬编码个人路径或明文密钥', () => {
  const pages = ALL_PAGES.filter((p) => p !== 'galaxy.html');
  for (const rel of pages) {
    const html = fs.readFileSync(path.join(WEB_DIR, rel), 'utf8');
    assert.doesNotMatch(html, /[A-Za-z]:\\Users\\[^\\/\s]+/i, `${rel} 不得包含硬编码本机用户路径`);
    assert.doesNotMatch(html, /\bsk-[A-Za-z0-9]{16,}\b/, `${rel} 不得包含硬编码 API Key`);
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// Phase 3 · ui-design-gate v2 规则回归与夹具兼容测试
// ═══════════════════════════════════════════════════════════════════════════

function withTempRepo(fn) {
  const tmpRepo = fs.mkdtempSync(path.join(os.tmpdir(), 'as-ui-gate-v2-'));
  try {
    return fn(tmpRepo);
  } finally {
    try { fs.rmSync(tmpRepo, { recursive: true, force: true }); } catch {}
  }
}

function makeMinimalThemeManifest(id, accentPrimary = '#66E3FF') {
  return {
    schema: 'agentsoul.theme/v1',
    id,
    name: `Theme ${id}`,
    shortLabel: id,
    description: 'Fixture theme with valid WCAG AA contrast.',
    author: 'Test Harness',
    version: '1.0.0',
    colorScheme: 'dark',
    tags: ['dark', 'community'],
    tokens: {
      surface: {
        void: '#080C14',
        canvas: '#0E1420',
        card: '#161F30',
      },
      text: {
        primary: '#F4F8FF',
        secondary: '#C2D8F2',
      },
      accent: {
        primary: accentPrimary,
      },
    },
  };
}

test('9. ui-design-gate v2: 11.5px 字号红线覆盖 px / rem / em / pt 四种单位与 base.css 14px 根字号', () => {
  assert.equal(MIN_WEB_FONT_PX, 11.5);

  // 9a) 默认根字号 16px：拦截 <11.5px 的 px/rem/em/pt，放行 >=11.5px 与 /* gate-allow-micro */
  withTempRepo((tmpRepo) => {
    fs.mkdirSync(path.join(tmpRepo, 'src', 'web'), { recursive: true });
    fs.writeFileSync(path.join(tmpRepo, 'src', 'web', 'bad-fonts.css'), [
      '.a { font-size: 11px; }',       // 11.00px -> FAIL
      '.b { font-size: 11.4px; }',     // 11.40px -> FAIL
      '.c { font-size: 0.71rem; }',    // 11.36px -> FAIL
      '.d { font-size: 0.71em; }',     // 11.36px -> FAIL
      '.e { font-size: 8.5pt; }',      // 11.33px -> FAIL
      '.ok1 { font-size: 11.5px; }',   // 11.50px -> PASS
      '.ok2 { font-size: 0.72rem; }',  // 11.52px -> PASS
      '.ok3 { font-size: 0.75em; }',   // 12.00px -> PASS
      '.ok4 { font-size: 9pt; }',      // 12.00px -> PASS
      '.ok5 { font-size: 9px; } /* gate-allow-micro */',
      '.ok6 { font-size: 0px; }',
    ].join('\n'));

    const report = runUiDesignGate({ rootDir: tmpRepo });
    assert.equal(report.ok, false);
    assert.equal(report.checks.webMinFont11px.pass, false);
    assert.equal(report.checks.webMinFont11px.failCount, 5);
    assert.equal(report.checks.ssotTokenSync.skipped, true);
    assert.equal(report.checks.undefinedCssVars.skipped, true);
  });

  // 9b) 若存在 src/web/shared/base.css 声明 14px 根字号，0.76rem (10.64px) 被拦截，0.822rem (11.51px) 通过
  withTempRepo((tmpRepo) => {
    fs.mkdirSync(path.join(tmpRepo, 'src', 'web', 'shared'), { recursive: true });
    fs.writeFileSync(
      path.join(tmpRepo, 'src', 'web', 'shared', 'base.css'),
      'html { font-size: calc(14px * var(--font-scale, 1)); }\n',
    );
    fs.writeFileSync(
      path.join(tmpRepo, 'src', 'web', 'shared', 'pet.js'),
      'const bad = "font-size: 0.76rem;";\nconst good = "font-size: 0.822rem;";\n',
    );

    const report = runUiDesignGate({ rootDir: tmpRepo });
    assert.equal(report.stats.rootFontPx, 14);
    assert.equal(report.checks.webMinFont11px.pass, false);
    assert.equal(report.checks.webMinFont11px.failCount, 1);
    assert.match(report.failures[0].message, /0\.76rem/);
  });
});

test('10. ui-design-gate v2: plugins/*/ui/ 扫描扩展至 .mjs/.js/.css/.html', () => {
  withTempRepo((tmpRepo) => {
    const uiDir = path.join(tmpRepo, 'plugins', 'committee-demo', 'ui');
    fs.mkdirSync(uiDir, { recursive: true });
    fs.writeFileSync(
      path.join(uiDir, 'view.mjs'),
      'export const css = ".chip { font-size: 11px; }";\nexport const cdn = "https://unpkg.com/pkg@1";\n',
    );

    const badReport = runUiDesignGate({ rootDir: tmpRepo });
    assert.equal(badReport.ok, false);
    assert.equal(badReport.stats.pluginUiFilesScanned, 1);
    assert.equal(badReport.checks.webMinFont11px.pass, false);
    assert.equal(badReport.checks.noExternalCdn.pass, false);

    fs.writeFileSync(
      path.join(uiDir, 'view.mjs'),
      'export const css = ".chip { font-size: 12px; }";\n',
    );
    const okReport = runUiDesignGate({ rootDir: tmpRepo });
    assert.equal(okReport.ok, true);
  });
});

test('11. ui-design-gate v2: 未定义 CSS 自定义属性 var(--foo) 检出与极简夹具优雅跳过', () => {
  // 11a) 缺失 tokens.css 时，跳过跨仓变量表查找，避免误杀极简夹具
  withTempRepo((tmpRepo) => {
    fs.mkdirSync(path.join(tmpRepo, 'src', 'web'), { recursive: true });
    fs.writeFileSync(
      path.join(tmpRepo, 'src', 'web', 'standalone.css'),
      '.box { color: var(--text-primary); font-size: 12px; }\n',
    );
    const report = runUiDesignGate({ rootDir: tmpRepo });
    assert.equal(report.checks.undefinedCssVars.skipped, true);
    assert.equal(report.checks.undefinedCssVars.pass, true);
    assert.equal(report.ok, true);
  });

  // 11b) 存在 tokens.css 时，精准检出未定义 var(--bg-card)，同时放行 tokens/theme-engine/local/注释
  withTempRepo((tmpRepo) => {
    fs.mkdirSync(path.join(tmpRepo, 'src', 'web', 'shared'), { recursive: true });
    fs.writeFileSync(
      path.join(tmpRepo, 'src', 'web', 'shared', 'tokens.css'),
      ':root { --text-primary: #EEF3FF; --status-bad: #F87171; }\n',
    );
    fs.writeFileSync(
      path.join(tmpRepo, 'src', 'web', 'shared', 'theme-engine.js'),
      'const vars = [`--accent-rgb: 118, 169, 250;`];\n',
    );
    fs.writeFileSync(
      path.join(tmpRepo, 'src', 'web', 'shared', 'pulse.css'),
      [
        '.card {',
        '  --local-pad: 12px;',
        '  padding: var(--local-pad);',
        '  color: var(--text-primary);',
        '  border-color: rgba(var(--accent-rgb), 0.3);',
        '  background: var(--bg-card, rgba(0,0,0,0.5));',
        '  /* color: var(--commented-ghost); */',
        '}',
      ].join('\n'),
    );

    const report = runUiDesignGate({ rootDir: tmpRepo });
    assert.equal(report.checks.undefinedCssVars.skipped, false);
    assert.equal(report.checks.undefinedCssVars.pass, false);
    assert.equal(report.checks.undefinedCssVars.failCount, 1);
    assert.match(report.failures[0].message, /--bg-card/);
  });

  // 11c) plugin .mjs 内裸 var(--missing-token) 拦截，而带显式回退 var(--name, #3b82f6) 与嵌套已定义 var() 放行
  withTempRepo((tmpRepo) => {
    fs.mkdirSync(path.join(tmpRepo, 'src', 'web', 'shared'), { recursive: true });
    fs.mkdirSync(path.join(tmpRepo, 'plugins', 'adversarial-probe', 'ui'), { recursive: true });
    fs.writeFileSync(
      path.join(tmpRepo, 'src', 'web', 'shared', 'tokens.css'),
      ':root { --accent-ice: #76A9FA; }\n',
    );
    const probePath = path.join(tmpRepo, 'plugins', 'adversarial-probe', 'ui', 'probe-plugin.mjs');
    fs.writeFileSync(
      probePath,
      [
        'export const styles = `',
        '  .probe-bad { color: var(--missing-token); }',
        '  .probe-nested-bad { border-color: var(--missing-a, var(--missing-b)); }',
        '  .probe-fallback-ok { background: var(--name, #3b82f6); }',
        '  .probe-nested-ok { outline-color: var(--focus-ring, var(--accent-ice)); }',
        '`;',
      ].join('\n'),
    );

    const badReport = runUiDesignGate({ rootDir: tmpRepo });
    assert.equal(badReport.checks.undefinedCssVars.skipped, false);
    assert.equal(badReport.checks.undefinedCssVars.pass, false);
    assert.equal(badReport.checks.undefinedCssVars.failCount, 2);
    assert.ok(badReport.failures.some((f) => f.file === 'plugins/adversarial-probe/ui/probe-plugin.mjs' && f.message.includes('--missing-token')));
    assert.ok(badReport.failures.some((f) => f.file === 'plugins/adversarial-probe/ui/probe-plugin.mjs' && f.message.includes('--missing-a')));

    fs.writeFileSync(
      probePath,
      [
        'export const styles = `',
        '  .probe-fallback-ok { background: var(--name, #3b82f6); }',
        '  .probe-nested-ok { outline-color: var(--focus-ring, var(--accent-ice)); }',
        '`;',
      ].join('\n'),
    );
    const okReport = runUiDesignGate({ rootDir: tmpRepo });
    assert.equal(okReport.checks.undefinedCssVars.pass, true);
    assert.equal(okReport.ok, true);
  });
});

test('12. ui-design-gate v2: DEC-001 强制锁定 p3r-glm 主强调色为 #34E89E（拒绝 #49E6FF）', () => {
  withTempRepo((tmpRepo) => {
    const glmDir = path.join(tmpRepo, 'themes', 'p3r-glm');
    fs.mkdirSync(glmDir, { recursive: true });
    fs.mkdirSync(path.join(tmpRepo, 'src', 'web'), { recursive: true });

    const mfPath = path.join(glmDir, 'manifest.json');
    const regPath = path.join(tmpRepo, 'themes', 'registry.json');
    const themesHtmlPath = path.join(tmpRepo, 'src', 'web', 'themes.html');

    fs.writeFileSync(mfPath, JSON.stringify(makeMinimalThemeManifest('p3r-glm', DEC_001_REJECTED_HEX), null, 2));
    fs.writeFileSync(regPath, JSON.stringify({
      schema: 'agentsoul.theme-registry/v1',
      count: 1,
      themes: [{ id: 'p3r-glm', path: 'themes/p3r-glm/manifest.json', sizeBytes: fs.statSync(mfPath).size }],
    }, null, 2));
    fs.writeFileSync(
      themesHtmlPath,
      `<script>const P3R_ROSTER_SPECS = [{ id: 'p3r-glm', accent: '${DEC_001_REJECTED_HEX}', negBg: '#262C34' }];</script>\n`,
    );

    const badReport = runUiDesignGate({ rootDir: tmpRepo });
    assert.equal(badReport.ok, false);
    assert.equal(badReport.checks.dec001Accent.pass, false);
    assert.equal(badReport.checks.dec001Accent.failCount, 2);

    fs.writeFileSync(mfPath, JSON.stringify(makeMinimalThemeManifest('p3r-glm', DEC_001_ACCENT_HEX), null, 2));
    fs.writeFileSync(
      themesHtmlPath,
      `<script>const P3R_ROSTER_SPECS = [{ id: 'p3r-glm', accent: '${DEC_001_ACCENT_HEX}', negBg: '#262C34' }];</script>\n`,
    );

    const okReport = runUiDesignGate({ rootDir: tmpRepo });
    assert.equal(okReport.checks.dec001Accent.pass, true);
    assert.equal(okReport.ok, true);
  });
});

test('13. ui-design-gate v2: SSOT token drift 检查（存在 SSOT 时校验漂移与同步脚本，缺失时跳过）', () => {
  withTempRepo((tmpRepo) => {
    fs.mkdirSync(path.join(tmpRepo, 'contracts'), { recursive: true });
    fs.mkdirSync(path.join(tmpRepo, 'tools'), { recursive: true });
    fs.mkdirSync(path.join(tmpRepo, 'src', 'web', 'themes', 'agentsoul-ion'), { recursive: true });
    fs.mkdirSync(path.join(tmpRepo, 'native', 'agent-soul-desktop', 'src'), { recursive: true });

    const ssotPath = path.join(tmpRepo, 'contracts', 'theme-tokens-ssot.json');
    const syncPath = path.join(tmpRepo, 'tools', 'sync-theme-tokens.mjs');
    const ionCssPath = path.join(tmpRepo, 'src', 'web', 'themes', 'agentsoul-ion', 'ion.tokens.css');
    const ionRsPath = path.join(tmpRepo, 'native', 'agent-soul-desktop', 'src', 'ion_tokens.rs');
    const onyxCssPath = path.join(tmpRepo, 'src', 'web', 'onyx.css');
    const onyxRsPath = path.join(tmpRepo, 'native', 'agent-soul-desktop', 'src', 'onyx.rs');

    fs.writeFileSync(ssotPath, JSON.stringify({
      schemaVersion: 1,
      decisions: { 'DEC-001': { authoritativeAccent: DEC_001_ACCENT_HEX } },
    }, null, 2));
    fs.writeFileSync(syncPath, 'process.exit(process.env.MOCK_DRIFT === "1" ? 1 : 0);\n');
    fs.writeFileSync(ionCssPath, ':root {\n  --ion-accent-primary: #55F4F1;\n}\n');
    fs.writeFileSync(ionRsPath, 'pub const ACCENT_PRIMARY: &str = "#000000";\n');
    fs.writeFileSync(onyxCssPath, '.onyx {\n  --card: #18171D;\n}\n');
    fs.writeFileSync(onyxRsPath, 'pub const ONYX_DARK: OnyxTokens = OnyxTokens {\n    card: hex(0x17171C),\n};\n');

    process.env.MOCK_DRIFT = '1';
    let driftReport;
    try {
      driftReport = runUiDesignGate({ rootDir: tmpRepo });
    } finally {
      delete process.env.MOCK_DRIFT;
    }
    assert.equal(driftReport.checks.ssotTokenSync.skipped, false);
    assert.equal(driftReport.checks.ssotTokenSync.pass, false);
    assert.ok(driftReport.checks.ssotTokenSync.failCount >= 3);

    // 对齐全部产物后通过
    fs.writeFileSync(ionRsPath, 'pub const ACCENT_PRIMARY: &str = "#55F4F1";\n');
    fs.writeFileSync(onyxCssPath, '.onyx {\n  --card: #17171C;\n}\n');
    const okReport = runUiDesignGate({ rootDir: tmpRepo });
    assert.equal(okReport.checks.ssotTokenSync.pass, true);
    assert.equal(okReport.ok, true);
  });
});
