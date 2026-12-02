import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import vm from 'node:vm';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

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
