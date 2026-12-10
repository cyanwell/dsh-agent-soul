import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

import { formatTime } from '../src/web/shared/api.js';
import { listAvatars, handleAvatarsApi } from '../src/web/avatars.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');
const WEB_DIR = path.join(ROOT, 'src', 'web');
const SHARED_DIR = path.join(WEB_DIR, 'shared');

const CORE_WORKSPACES = [
  'galaxy.html',
  'shell.html',
  'vital.html',
  'echo.html',
  'events.html',
  'plugins.html',
  'settings.html',
  'pairing.html',
  'setup.html',
];

/**
 * 去除 JS 源码中的注释（保留引号内字符串与模板字面量中的内容，避免注释里伪造 import/export 干扰静态解析）。
 */
function stripJsComments(source) {
  let out = '';
  let i = 0;
  const len = source.length;
  let state = 'code'; // code | sq | dq | tpl | line | block
  while (i < len) {
    const ch = source[i];
    const next = source[i + 1] || '';
    if (state === 'line') {
      if (ch === '\n') {
        state = 'code';
        out += '\n';
      }
      i++;
      continue;
    }
    if (state === 'block') {
      if (ch === '*' && next === '/') {
        state = 'code';
        out += '  ';
        i += 2;
      } else {
        out += ch === '\n' ? '\n' : ' ';
        i++;
      }
      continue;
    }
    if (state === 'sq' || state === 'dq' || state === 'tpl') {
      out += ch;
      if (ch === '\\' && i + 1 < len) {
        out += next;
        i += 2;
        continue;
      }
      if ((state === 'sq' && ch === "'") || (state === 'dq' && ch === '"') || (state === 'tpl' && ch === '`')) {
        state = 'code';
      }
      i++;
      continue;
    }
    // state === 'code'
    if (ch === '/' && next === '/') {
      state = 'line';
      i += 2;
      continue;
    }
    if (ch === '/' && next === '*') {
      state = 'block';
      out += '  ';
      i += 2;
      continue;
    }
    if (ch === "'") state = 'sq';
    else if (ch === '"') state = 'dq';
    else if (ch === '`') state = 'tpl';
    out += ch;
    i++;
  }
  return out;
}

/**
 * 解析 HTML 中的 <script type="importmap"> 映射表和全部 <script type="module"> 脚本块。
 */
function extractModuleScripts(html) {
  const importMap = {};
  const modules = [];
  const re = /<script\b([^>]*)>([\s\S]*?)<\/script>/gi;
  let m;
  while ((m = re.exec(html)) !== null) {
    const attrs = m[1] || '';
    const code = (m[2] || '').trim();
    if (!code) continue;
    if (/\btype\s*=\s*['"]?importmap['"]?/i.test(attrs)) {
      try {
        const parsed = JSON.parse(code);
        if (parsed && parsed.imports && typeof parsed.imports === 'object') {
          Object.assign(importMap, parsed.imports);
        }
      } catch {
        // 语法错误会在 syntax check 中捕获
      }
      continue;
    }
    if (/\bsrc\s*=/i.test(attrs)) continue;
    if (/\btype\s*=\s*['"]?module['"]?/i.test(attrs)) {
      modules.push(code);
    }
  }
  return { importMap, modules };
}

/**
 * 解析一段 ES Module 源码中的全部静态 import 语句。
 * 支持：
 *   - import { a, b as c, default as d } from 'spec'
 *   - import Def from 'spec'
 *   - import * as Ns from 'spec'
 *   - import Def, { a, b as c } from 'spec'
 *   - import Def, * as Ns from 'spec'
 *   - import 'spec'
 */
function parseStaticImports(code) {
  const clean = stripJsComments(code);
  const imports = [];

  // 1) 带 from 子句的静态 import（支持多行）
  const fromRe = /(?:^|[;\n])\s*import\s+([\s\S]*?)\s+from\s+['"]([^'"]+)['"]\s*;?/g;
  let m;
  while ((m = fromRe.exec(clean)) !== null) {
    const clause = m[1].trim();
    const spec = m[2].trim();
    const rec = { spec, named: [], needsDefault: false, isNamespace: false, raw: m[0].trim() };

    let rest = clause;
    // 处理默认导入（单独或混合）
    if (!rest.startsWith('{') && !rest.startsWith('*')) {
      const commaIdx = rest.indexOf(',');
      if (commaIdx === -1) {
        rec.needsDefault = true;
        rest = '';
      } else {
        rec.needsDefault = true;
        rest = rest.slice(commaIdx + 1).trim();
      }
    }
    if (rest.startsWith('*')) {
      rec.isNamespace = true;
    } else if (rest.startsWith('{')) {
      const braceEnd = rest.lastIndexOf('}');
      const inner = braceEnd > 0 ? rest.slice(1, braceEnd) : rest.slice(1);
      for (const part of inner.split(',')) {
        const item = part.trim();
        if (!item) continue;
        const asMatch = item.match(/^([A-Za-z_$][\w$]*)\s+as\s+([A-Za-z_$][\w$]*)$/);
        const orig = asMatch ? asMatch[1] : item;
        if (orig === 'default') rec.needsDefault = true;
        else rec.named.push(orig);
      }
    }
    imports.push(rec);
  }

  // 2) 副作用 import 'spec'
  const sideEffectRe = /(?:^|[;\n])\s*import\s+['"]([^'"]+)['"]\s*;?/g;
  while ((m = sideEffectRe.exec(clean)) !== null) {
    imports.push({ spec: m[1].trim(), named: [], needsDefault: false, isNamespace: false, raw: m[0].trim() });
  }

  return imports;
}

/**
 * 将网页内 import specifier 解析为磁盘上的绝对路径。
 */
function resolveWebSpecifier(spec, fromFile, importMap = {}) {
  const mapped = importMap[spec] || spec;
  if (/^https?:\/\//i.test(mapped)) return null;
  if (mapped.startsWith('/')) {
    return path.join(WEB_DIR, mapped.slice(1));
  }
  if (mapped.startsWith('./') || mapped.startsWith('../')) {
    return path.resolve(path.dirname(fromFile), mapped);
  }
  return null;
}

/**
 * 解析 JS 模块的实际静态导出符号集合（含再导出 export { ... } from / export * from）。
 */
function parseModuleExports(filePath, visited = new Set()) {
  const abs = path.resolve(filePath);
  if (visited.has(abs)) return { named: new Set(), hasDefault: false };
  visited.add(abs);

  const src = fs.readFileSync(abs, 'utf8');
  const clean = stripJsComments(src);
  const named = new Set();
  let hasDefault = false;

  // export default ...
  if (/(?:^|[;\n])\s*export\s+default\b/.test(clean)) {
    hasDefault = true;
  }

  // export [async] function [*] Name
  for (const m of clean.matchAll(/(?:^|[;\n])\s*export\s+(?:async\s+)?function\s*\*?\s*([A-Za-z_$][\w$]*)/g)) {
    named.add(m[1]);
  }

  // export class Name
  for (const m of clean.matchAll(/(?:^|[;\n])\s*export\s+class\s+([A-Za-z_$][\w$]*)/g)) {
    named.add(m[1]);
  }

  // export const/let/var Name (supports simple comma-separated or destructured declarations)
  for (const m of clean.matchAll(/(?:^|[;\n])\s*export\s+(?:const|let|var)\s+([A-Za-z_$][\w$]*)/g)) {
    named.add(m[1]);
  }
  for (const m of clean.matchAll(/(?:^|[;\n])\s*export\s+(?:const|let|var)\s*\{([^}]+)\}\s*=/g)) {
    for (const part of m[1].split(',')) {
      const p = part.trim();
      if (!p) continue;
      const col = p.match(/^[A-Za-z_$][\w$]*\s*:\s*([A-Za-z_$][\w$]*)/);
      const id = col ? col[1] : p.replace(/=.*$/, '').trim();
      if (/^[A-Za-z_$][\w$]*$/.test(id)) named.add(id);
    }
  }

  // export { a, b as c } [from '...']
  for (const m of clean.matchAll(/(?:^|[;\n])\s*export\s*\{([\s\S]*?)\}(?:\s*from\s*['"]([^'"]+)['"])?/g)) {
    const inner = m[1];
    for (const part of inner.split(',')) {
      const item = part.trim();
      if (!item) continue;
      const asMatch = item.match(/^([A-Za-z_$][\w$]*)\s+as\s+([A-Za-z_$][\w$]*)$/);
      const exported = asMatch ? asMatch[2] : item;
      if (exported === 'default') hasDefault = true;
      else if (/^[A-Za-z_$][\w$]*$/.test(exported)) named.add(exported);
    }
  }

  // export * as ns from '...'
  for (const m of clean.matchAll(/(?:^|[;\n])\s*export\s*\*\s*as\s+([A-Za-z_$][\w$]*)\s+from\s*['"]([^'"]+)['"]/g)) {
    named.add(m[1]);
  }

  // export * from '...'
  for (const m of clean.matchAll(/(?:^|[;\n])\s*export\s*\*\s*from\s*['"]([^'"]+)['"]/g)) {
    const target = resolveWebSpecifier(m[1], abs);
    if (target && fs.existsSync(target)) {
      const sub = parseModuleExports(target, visited);
      for (const s of sub.named) named.add(s);
    }
  }

  return { named, hasDefault };
}

/** 校验一段 import 清单与磁盘实际模块导出是否 100% 匹配，返回错误列表。 */
function validateImports(imports, { fromFile, label, importMap = {} }) {
  const errors = [];
  for (const imp of imports) {
    const target = resolveWebSpecifier(imp.spec, fromFile, importMap);
    if (!target) {
      errors.push(`${label}: 无法解析模块路径 "${imp.spec}"`);
      continue;
    }
    if (!fs.existsSync(target) || !fs.statSync(target).isFile()) {
      errors.push(`${label}: 导入模块不存在 "${imp.spec}" -> ${path.relative(ROOT, target)}`);
      continue;
    }
    // 命名空间导入仅要求模块存在且可加载
    if (!imp.needsDefault && imp.named.length === 0) continue;

    const ex = parseModuleExports(target);
    if (imp.needsDefault && !ex.hasDefault) {
      errors.push(`${label}: 模块 "${imp.spec}" 缺少 default 导出`);
    }
    for (const sym of imp.named) {
      if (!ex.named.has(sym)) {
        errors.push(`${label}: 模块 "${imp.spec}" 缺少命名导出 "${sym}"（实际导出: ${[...ex.named].join(', ') || '无'}）`);
      }
    }
  }
  return errors;
}

function checkMjsSyntax(code, label) {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-esm-check-'));
  const tmpFile = path.join(tmpDir, 'check.mjs');
  try {
    fs.writeFileSync(tmpFile, code, 'utf8');
    execFileSync(process.execPath, ['--check', tmpFile], { stdio: 'pipe' });
  } catch (err) {
    const stderr = err && err.stderr ? String(err.stderr) : String(err);
    throw new Error(`${label} 语法校验失败:\n${stderr}`);
  } finally {
    try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
  }
}

test('1. 硬门禁：全部 src/web/*.html 的 <script type="module"> import 符号表与导出 100% 匹配', () => {
  const htmlFiles = fs.readdirSync(WEB_DIR).filter((f) => f.endsWith('.html')).sort();
  for (const page of CORE_WORKSPACES) {
    assert.ok(htmlFiles.includes(page), `核心页面缺失：src/web/${page}`);
  }

  const allErrors = [];
  let totalImportsChecked = 0;

  for (const file of htmlFiles) {
    const full = path.join(WEB_DIR, file);
    const html = fs.readFileSync(full, 'utf8');
    const { importMap, modules } = extractModuleScripts(html);
    modules.forEach((code, idx) => {
      const imports = parseStaticImports(code);
      totalImportsChecked += imports.length;
      const errs = validateImports(imports, {
        fromFile: full,
        label: `src/web/${file}#module-${idx + 1}`,
        importMap,
      });
      allErrors.push(...errs);
    });
  }

  assert.ok(totalImportsChecked >= 15, `扫描到的 ES Module import 数量过少 (${totalImportsChecked})，疑似解析遗漏`);
  assert.deepEqual(allErrors, [], `发现缺失导出或损坏的模块导入：\n${allErrors.join('\n')}`);
});

test('2. 硬门禁：全部 src/web/shared/*.js 内部 import 符号表与导出 100% 匹配且零 SyntaxError', () => {
  const jsFiles = fs.readdirSync(SHARED_DIR).filter((f) => f.endsWith('.js')).sort();
  assert.ok(jsFiles.includes('api.js'), '缺少 shared/api.js');
  assert.ok(jsFiles.includes('shell.js'), '缺少 shared/shell.js');
  assert.ok(jsFiles.includes('live2d-stage.js'), '缺少 shared/live2d-stage.js');

  const allErrors = [];
  for (const file of jsFiles) {
    const full = path.join(SHARED_DIR, file);
    const code = fs.readFileSync(full, 'utf8');
    checkMjsSyntax(code, `src/web/shared/${file}`);
    const imports = parseStaticImports(code);
    allErrors.push(...validateImports(imports, {
      fromFile: full,
      label: `src/web/shared/${file}`,
    }));
  }
  assert.deepEqual(allErrors, [], `shared/*.js 存在损坏的模块导入：\n${allErrors.join('\n')}`);
});

test('3. 语法铁闸：全部核心 HTML 页面的 <script type="module"> 通过 node --check 零 SyntaxError', () => {
  const htmlFiles = fs.readdirSync(WEB_DIR).filter((f) => f.endsWith('.html')).sort();
  for (const file of htmlFiles) {
    const full = path.join(WEB_DIR, file);
    const html = fs.readFileSync(full, 'utf8');
    const { modules } = extractModuleScripts(html);
    modules.forEach((code, idx) => {
      assert.doesNotThrow(
        () => checkMjsSyntax(code, `src/web/${file}#module-${idx + 1}`),
        `${file} 第 ${idx + 1} 个 module 脚本存在 SyntaxError`
      );
    });
  }
});

test('4. 门禁负向自证：伪造缺失导出 import 必然被静态检查拦截', () => {
  const fakeCode = `import { apiGet, totallyNonExistentExport } from '/shared/api.js';`;
  const imports = parseStaticImports(fakeCode);
  const errs = validateImports(imports, {
    fromFile: path.join(WEB_DIR, 'plugins.html'),
    label: 'negative-test',
  });
  assert.equal(errs.length, 1);
  assert.match(errs[0], /totallyNonExistentExport/);
});

test('5. 静态资源引用门禁：页面与共享样式引用的 /shared /assets /vendor 与默认 9 态立绘全部存在', () => {
  const filesToScan = [
    ...CORE_WORKSPACES.map((f) => path.join(WEB_DIR, f)),
    ...fs.readdirSync(SHARED_DIR).map((f) => path.join(SHARED_DIR, f)),
  ];

  const missing = [];
  const checked = new Set();

  for (const full of filesToScan) {
    const txt = fs.readFileSync(full, 'utf8');
    const relLabel = path.relative(ROOT, full);

    // 匹配 '/shared/...', '/assets/...', '/vendor/...'
    for (const m of txt.matchAll(/['"`](\/(?:shared|assets|vendor)\/[A-Za-z0-9._/-]+)['"`]/g)) {
      const ref = m[1];
      if (checked.has(`${relLabel}::${ref}`)) continue;
      checked.add(`${relLabel}::${ref}`);
      const diskPath = path.join(WEB_DIR, ref.slice(1));
      if (!fs.existsSync(diskPath) || !fs.statSync(diskPath).isFile()) {
        missing.push(`${relLabel} 引用不存在的静态资源: ${ref}`);
      }
    }

    // 匹配 '/api/avatars/asset/<id>/<file>'
    for (const m of txt.matchAll(/['"`]\/api\/avatars\/asset\/([A-Za-z0-9_-]+)\/([A-Za-z0-9._-]+)['"`]/g)) {
      const [, id, file] = m;
      const diskPath = path.join(WEB_DIR, 'avatars', id, file);
      if (!fs.existsSync(diskPath) || !fs.statSync(diskPath).isFile()) {
        missing.push(`${relLabel} 引用不存在的内置角色资源: /api/avatars/asset/${id}/${file}`);
      }
    }
  }

  // 校验 default 角色 9 态 manifest 与磁盘 9 张 PNG 100% 齐全
  const manifestPath = path.join(WEB_DIR, 'avatars', 'default', 'manifest.json');
  const mf = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
  const expectedLayers = ['base', 'eyesClosed', 'mouthOpen', 'alert', 'happy', 'think', 'focus', 'butterfly', 'sleepy'];
  for (const k of expectedLayers) {
    assert.ok(mf.layers && typeof mf.layers[k] === 'string', `default manifest 缺失图层 ${k}`);
    const f = path.join(WEB_DIR, 'avatars', 'default', mf.layers[k]);
    assert.ok(fs.existsSync(f) && fs.statSync(f).size > 1024, `default 角色立绘缺失或过小: ${mf.layers[k]}`);
  }

  assert.deepEqual(missing, [], `发现悬空静态资源引用：\n${missing.join('\n')}`);
});

test('6. formatTime 健壮性：Unix 秒/毫秒、Date、ISO-8601、无效值与 relative 模式', () => {
  const fixedNow = new Date(2026, 11, 2, 15, 30, 45).getTime(); // 2026-12-02 15:30:45 local

  // 无效值
  assert.equal(formatTime(null, { now: fixedNow }), '—');
  assert.equal(formatTime(undefined, { now: fixedNow }), '—');
  assert.equal(formatTime('', { now: fixedNow }), '—');
  assert.equal(formatTime('not-a-date', { now: fixedNow }), '—');
  assert.equal(formatTime(NaN, { now: fixedNow }), '—');
  assert.equal(formatTime(0, { now: fixedNow }), '—');

  // 当天显示 HH:mm:ss
  const sameDayMs = new Date(2026, 11, 2, 9, 5, 8).getTime();
  assert.equal(formatTime(sameDayMs, { now: fixedNow }), '09:05:08');
  assert.equal(formatTime(Math.floor(sameDayMs / 1000), { now: fixedNow }), '09:05:08');
  assert.equal(formatTime(String(Math.floor(sameDayMs / 1000)), { now: fixedNow }), '09:05:08');
  assert.equal(formatTime(new Date(sameDayMs), { now: fixedNow }), '09:05:08');
  assert.equal(formatTime(new Date(sameDayMs).toISOString(), { now: fixedNow }), '09:05:08');

  // 跨天同年显示 MM-DD HH:mm
  const prevDayMs = new Date(2026, 10, 28, 21, 14, 0).getTime();
  assert.equal(formatTime(prevDayMs, { now: fixedNow }), '11-28 21:14');

  // 跨年显示 YYYY-MM-DD HH:mm
  const prevYearMs = new Date(2025, 0, 5, 8, 9, 0).getTime();
  assert.equal(formatTime(prevYearMs, { now: fixedNow }), '2025-01-05 08:09');

  // relative 模式
  assert.equal(formatTime(fixedNow - 15_000, { now: fixedNow, relative: true }), '刚刚');
  assert.equal(formatTime(fixedNow - 5 * 60_000, { now: fixedNow, relative: true }), '5 分钟前');
  assert.equal(formatTime(fixedNow - 3 * 3600_000, { now: fixedNow, relative: true }), '3 小时前');
  assert.equal(formatTime(fixedNow - 2 * 86400_000, { now: fixedNow, relative: true }), '2 天前');
});

test('7. avatars.mjs 9 态全量透传且支持 HEAD 请求', async () => {
  const tmpData = fs.mkdtempSync(path.join(os.tmpdir(), 'as-avatars-test-'));
  try {
    const listed = listAvatars({ dataDir: tmpData });
    assert.equal(listed.ok, true);
    const def = listed.avatars.find((a) => a.id === 'default');
    assert.ok(def, '缺少默认角色 default');
    for (const key of ['base', 'eyesClosed', 'mouthOpen', 'alert', 'happy', 'think', 'focus', 'butterfly', 'sleepy']) {
      assert.equal(def.layers[key], `/api/avatars/asset/default/${key}.png`, `default.layers.${key} 未透传`);
    }

    // 模拟 HEAD /api/avatars/asset/default/happy.png
    let statusCode = 0;
    let headers = {};
    let bodyLen = 0;
    const mockRes = {
      writeHead(code, hdrs) { statusCode = code; headers = hdrs || {}; },
      end(chunk) { if (chunk) bodyLen += Buffer.byteLength(chunk); },
    };
    const handled = await handleAvatarsApi(
      { method: 'HEAD' },
      mockRes,
      '/api/avatars/asset/default/happy.png',
      { dataDir: tmpData }
    );
    assert.equal(handled, true);
    assert.equal(statusCode, 200);
    assert.equal(headers['Content-Type'], 'image/png');
    assert.ok(Number(headers['Content-Length']) > 1000);
    assert.equal(bodyLen, 0, 'HEAD 响应不得发送响应体');
  } finally {
    try { fs.rmSync(tmpData, { recursive: true, force: true }); } catch {}
  }
});

test('8. P1 语义一致性：galaxy / settings / setup 严格区分已连接控制通道与仅本机已安装', () => {
  for (const page of ['galaxy.html', 'settings.html', 'setup.html']) {
    const html = fs.readFileSync(path.join(WEB_DIR, page), 'utf8');
    assert.match(html, /已安装 · (?:未连控制通道|可联动)/, `${page} 缺少「已安装 · 未连控制通道 / 可联动」中性状态文案`);
    assert.doesNotMatch(
      html,
      /as-pill '\s*\+\s*\(h\.installed\s*\?\s*'ok'/,
      `${page} 不得把仅本机安装 (h.installed) 误标为绿色 ok 徽章`
    );
  }
});
