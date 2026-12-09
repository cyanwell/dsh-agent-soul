// 主题里「原样拼进 CSS」的值（accent.gradient、backdrop.scrim / ambient、decor.*）不能跳出 CSS 声明。
// 2.6 起社区主题可以一键在线安装，这些值来自远端 manifest，是不可信输入。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { validateThemeManifest, isSafeCssValue } from '../src/web/themes.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function baseManifest() {
  return {
    schema: 'agentsoul.theme/v1',
    id: 'css-injection-test',
    name: 'CSS 注入测试',
    colorScheme: 'dark',
    tokens: {
      surface: { canvas: '#060918', card: '#0B1024' },
      text: { primary: '#F3F5FF', secondary: '#B8C3E6' },
      accent: { primary: '#F6C86E' },
    },
  };
}

const INJECTIONS = [
  'red;} body{background:url(https://x.example/b)} :root{',
  'linear-gradient(red, blue); --x: 1',
  'url(https://x.example/a.png)',
  'image-set("https://x.example/a.png" 1x)',
  'red /* comment */',
  'expression(alert(1))',
  '@import "https://x.example/a.css"',
  'red\\;}',
  'attr(data-x)',
];

test('isSafeCssValue：正常的颜色和渐变放行，注入写法一律拒绝', () => {
  for (const ok of [
    '#9BB6FF',
    'rgba(199, 166, 255, 0.44)',
    'linear-gradient(135deg, #9BB6FF 0%, #C7A6FF 52%, #F5A9CB 100%)',
    'radial-gradient(circle at 18% 18%, rgba(155, 182, 255, 0.18), transparent 46%)',
  ]) {
    assert.equal(isSafeCssValue(ok), true, ok);
  }
  for (const bad of INJECTIONS) {
    assert.equal(isSafeCssValue(bad), false, bad);
  }
  assert.equal(isSafeCssValue(123), false);
  assert.equal(isSafeCssValue('#fff'.repeat(200), 500), false, '超长拒绝');
});

test('validateThemeManifest：gradient / scrim / ambient / decor 里的注入被拒', () => {
  for (const bad of INJECTIONS) {
    const a = baseManifest();
    a.tokens.accent.gradient = bad.slice(0, 300);
    assert.equal(validateThemeManifest(a).ok, false, 'gradient: ' + bad);

    const b = baseManifest();
    b.backdrop = { mode: 'ambient', scrim: bad };
    assert.equal(validateThemeManifest(b).ok, false, 'scrim: ' + bad);

    const c = baseManifest();
    c.backdrop = { mode: 'ambient', ambient: bad };
    assert.equal(validateThemeManifest(c).ok, false, 'ambient: ' + bad);

    const d = baseManifest();
    d.tokens.decor = { auroraSweep: bad };
    assert.equal(validateThemeManifest(d).ok, false, 'decor: ' + bad);
  }
  const e = baseManifest();
  e.tokens.decor = { 'bad key;': '#fff' };
  assert.equal(validateThemeManifest(e).ok, false, 'decor 键名');
  const f = baseManifest();
  f.tokens.decor = { doubleRim: null, seal: '#E11D48' };
  assert.equal(validateThemeManifest(f).ok, true, 'decor 里的 null 表示不设，放行');
});

test('仓库里的官方主题 manifest 全部通过新的校验', () => {
  const dir = path.join(ROOT, 'themes');
  let n = 0;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    if (!ent.isDirectory()) continue;
    const p = path.join(dir, ent.name, 'manifest.json');
    if (!fs.existsSync(p)) continue;
    n += 1;
    const r = validateThemeManifest(JSON.parse(fs.readFileSync(p, 'utf8')));
    assert.equal(r.ok, true, ent.name + ': ' + (r.errors || []).join('; '));
  }
  assert.ok(n >= 11, '至少 11 套官方主题');
});
