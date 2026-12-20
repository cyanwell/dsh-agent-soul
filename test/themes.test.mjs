// test/themes.test.mjs
// 主题中心后端与注册表全覆盖单测：
//   1. 8 套内置主题包结构校验 + WCAG 2.1 AA+ (>= 4.5:1) 全量门禁验证
//   2. WCAG 2.1 计算器与 agentsoul.theme/v1 Schema 严格校验（含低对比、非法 ID、原型污染）
//   3. POST /api/themes/active：状态原子持久化、别名解析、overrides 归一化与立绘自动联动
//   4. POST /api/themes/import / GET /api/themes/export/:id / DELETE /api/themes/:id：
//      魔数校验、12MB 上限、禁覆盖内置 ID、SVG/PNG 资产安全头（nosniff + CSP sandbox + attachment）、
//      路径穿越拦截、删除内置返回 403、删除当前活跃用户主题自动回退默认主题
//   5. 真实 HTTP Server 端到端集成：needsAuth 鉴权（无 token 401）+ AGENT_SOUL_READONLY=1 只读阻断（403 SOUL_READONLY）

import test from 'node:test';
import {compileThemeCss,normalizeTheme} from '../src/web/shared/theme-engine.js';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { Readable } from 'node:stream';

import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { createServer } from '../src/web/server.mjs';
import { needsAuth } from '../src/web/auth.mjs';
import { classifyHttp, HTTP_GET_READ_ROUTES } from '../src/security/write-manifest.mjs';
import {
  THEME_SCHEMA,
  DEFAULT_THEME_ID,
  MAX_IMPORT_ASSETS_BYTES,
  isThemesPath,
  listThemes,
  evaluateThemeWcag,
  validateThemeManifest,
  handleThemesApi,
} from '../src/web/themes.mjs';

const PNG_1X1 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
const WEBP_MIN = 'UklGRh4AAABXRUJQVlA4TBEAAAAvAUAAAAdQwEY0vP+BiOh/AAA=';
const SVG_WITH_SCRIPT = Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><script>/*TEST*/</script><rect width="2" height="2"/></svg>', 'utf8').toString('base64');
const FAKE_TXT = Buffer.from('plain text masquerading as png image', 'utf8').toString('base64');

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function makeMockReq(method, url, body = null) {
  const r = Readable.from(body != null ? [Buffer.from(JSON.stringify(body), 'utf8')] : []);
  r.method = method;
  r.url = url;
  r.headers = { 'content-type': 'application/json' };
  return r;
}

function makeMockRes() {
  return {
    status: 0,
    headers: {},
    body: null,
    writeHead(s, h) {
      this.status = s;
      Object.assign(this.headers, h || {});
    },
    end(b) {
      this.body = b;
    },
    json() {
      return this.body ? JSON.parse(Buffer.isBuffer(this.body) ? this.body.toString('utf8') : String(this.body)) : null;
    },
  };
}

function httpReq(port, method, reqPath, body = null, token = '') {
  return new Promise((resolve, reject) => {
    const payload = body == null ? null : Buffer.from(JSON.stringify(body), 'utf8');
    const headers = {};
    if (token) headers['X-Soul-Token'] = token;
    if (payload) {
      headers['Content-Type'] = 'application/json';
      headers['Content-Length'] = payload.length;
    }
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method,
      headers,
      timeout: 12000,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(Buffer.isBuffer(c) ? c : Buffer.from(c)));
      res.on('end', () => {
        const buf = Buffer.concat(chunks);
        const raw = buf.toString('utf8');
        let json = null;
        try { json = JSON.parse(raw); } catch {}
        resolve({ status: res.statusCode, headers: res.headers, raw, buf, json });
      });
    });
    req.on('error', reject);
    req.on('timeout', () => { try { req.destroy(); } catch {} reject(new Error('HTTP timeout')); });
    if (payload) req.write(payload);
    req.end();
  });
}

function sampleCustomManifest(id = 'midnight-orchid', overrides = {}) {
  return {
    schema: THEME_SCHEMA,
    id,
    name: '午夜兰亭 · Midnight Orchid',
    shortLabel: '兰亭',
    subtitle: '自定义高对比测试主题',
    colorScheme: 'dark',
    tokens: {
      surface: {
        canvas: '#0A0D18',
        card: '#12182B',
        elevated: '#1B2340',
      },
      text: {
        primary: '#F2F5FF',
        secondary: '#B2BEE0',
      },
      accent: {
        primary: '#7CD4FF',
        secondary: '#D4A5FF',
      },
    },
    surface: {
      style: 'glass',
      radiusPx: 14,
      glassBlurPx: 16,
    },
    backdrop: {
      mode: 'ambient',
      opacity: 0.4,
    },
    companion: {
      avatarId: 'default',
      stageMode: 'live2d',
    },
    ...overrides,
  };
}

test('1. 首批 8 套官方主题 + 社区精选主题全部加载且 100% 通过 WCAG 2.1 AA+ (>= 4.5:1) 门禁', () => {
  const dataDir = makeTmpDir('as-themes-builtin-');
  try {
    const res = listThemes({ dataDir });
    assert.equal(res.ok, true);
    assert.equal(DEFAULT_THEME_ID, "agentsoul-ion");
    assert.equal(res.state.activeThemeId, DEFAULT_THEME_ID);
    assert.ok(res.themes.length >= 11, `必须包含首批 8 套官方主题与 3 套社区精选主题，当前=${res.themes.length}`);

    const expectedIds = [
      'abyssal-biolume',
      'spatial-astral-study',
      'neo-celadon-editorial',
      'obsidian-prism',
      'sunlit-conservatory',
      'astrolabe-lattice',
      'golden-dusk-study',
      'gemini-starcat',
    ];
    const communityIds = [
      'p3r-reload',
      'horizon-porcelain',
      'horizon-void',
    ];
    const byId = new Map(res.themes.map((t) => [t.id, t]));
    for (const id of [...expectedIds, ...communityIds]) {
      const t = byId.get(id);
      assert.ok(t, '缺少内置主题：' + id);
      assert.equal(t.builtin, true);
      assert.equal(t.schema, THEME_SCHEMA);
      assert.equal(t.wcag.pass, true, `主题 ${id} 未通过 WCAG AA 门禁: ${JSON.stringify(t.wcag)}`);
      assert.ok(t.wcag.level === 'AA' || t.wcag.level === 'AAA', `主题 ${id} level=${t.wcag.level}`);
      for (const [k, r] of Object.entries(t.wcag.ratios)) {
        assert.ok(r >= 4.5, `${id} ${k} 对比度 ${r} < 4.5`);
      }
      assert.ok(t.wcag.ratios.textPrimaryOnCanvas >= 7.0, `${id} 主文字在 canvas 上应 >= 7.0`);
      assert.ok(t.wcag.ratios.textPrimaryOnCard >= 7.0, `${id} 主文字在 card 上应 >= 7.0`);
    }

    // 关键字段专项抽验
    const ion = byId.get('agentsoul-ion');
    assert.equal(ion.builtin, true);
    assert.equal(ion.schema, 'agentsoul.theme/v1.1');
    assert.equal(ion.wcag.pass, true);
    assert.equal(ion.backdrop.image, 'ion-tide.jpg');
    assert.equal(ion.sceneSlots.avatarBackdrop.asset,'stage-sea-wide.webp');
    const css=compileThemeCss(normalizeTheme(ion)).cssText;
    assert.match(css,/--bg-art-global: [^;]*ion-tide\.jpg/);
    assert.match(css,/--bg-art-stage: [^;]*stage-sea-wide\.webp/);
    assert.doesNotMatch(css,/--bg-art-stage: [^;]*ion-tide\.jpg/);
    assert.equal(ion.tokens.accent.primary, '#55F4F1');
    assert.equal(ion.tokens.accent.warm, '#FFCC80');
    const abyssal = byId.get('abyssal-biolume');
    assert.equal(abyssal.backdrop.fallbackAsset, '/assets/bg-whale-abyss.jpg');
    assert.equal(abyssal.companion.avatarId, 'default');

    const astral = byId.get('spatial-astral-study');
    assert.equal(astral.backdrop.fallbackAsset, '/assets/bg-nebula-ink.jpg');
    assert.ok(astral.aliases.includes('dark'));

    const celadon = byId.get('neo-celadon-editorial');
    assert.equal(celadon.colorScheme, 'light');
    assert.equal(celadon.surface.style, 'paper');
    assert.ok(celadon.aliases.includes('paper') && celadon.aliases.includes('light'));

    const prism = byId.get('obsidian-prism');
    assert.equal(prism.surface.style, 'chamfer');

    const sunlit = byId.get('sunlit-conservatory');
    assert.equal(sunlit.colorScheme, 'light');
    assert.equal(sunlit.surface.style, 'bookmark');

    const astrolabe = byId.get('astrolabe-lattice');
    assert.equal(astrolabe.surface.style, 'double-rim');

    const dusk = byId.get('golden-dusk-study');
    assert.equal(dusk.backdrop.fallbackAsset, '/assets/bg-yanqing-sanctum.jpg');

    const starcat = byId.get('gemini-starcat');
    assert.equal(starcat.codeNum, '11');
    assert.equal(starcat.colorScheme, 'dark');
    assert.equal(starcat.surface.style, 'double-rim');
    assert.equal(starcat.tokens.surface.canvas, '#060918');
    assert.equal(starcat.tokens.surface.card, '#0B1024');
    assert.equal(starcat.tokens.accent.primary, '#F6C86E');
    assert.equal(starcat.tokens.accent.secondary, '#F59AC2');
    assert.equal(starcat.backdrop.image, 'backdrop.webp');
    assert.equal(starcat.backdrop.fallbackAsset, '/assets/bg-nebula-ink.jpg');
    assert.equal(starcat.companion.avatarId, 'gemini-starcat');
    // 用 fileURLToPath：仓库路径里有非 ASCII 字符（比如中文目录）时，URL.pathname 是百分号编码的，existsSync 会判错
    const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
    const starcatBackdropExists = fs.existsSync(path.join(repoRoot, 'src', 'web', 'themes', 'gemini-starcat', 'backdrop.webp'));
    assert.equal(
      starcat.assets.resolvedBackdropUrl,
      starcatBackdropExists ? '/api/themes/asset/gemini-starcat/backdrop.webp' : '/assets/bg-nebula-ink.jpg',
    );

    // 社区精选主题专项抽验（MIT 署名 + externalAssets + 表面工艺）
    const p3r = byId.get('p3r-reload');
    assert.equal(p3r.codeNum, 'C1');
    assert.equal(p3r.license, 'MIT');
    assert.equal(p3r.surface.style, 'chamfer');
    assert.equal(p3r.backdrop.image, 'backdrop.webp');
    assert.ok(p3r.externalAssets && p3r.externalAssets.wallpapers4k && p3r.externalAssets.wallpapers4k.sha256);

    const hzLight = byId.get('horizon-porcelain');
    assert.equal(hzLight.codeNum, 'C2');
    assert.equal(hzLight.colorScheme, 'light');
    assert.equal(hzLight.license, 'MIT');
    assert.equal(hzLight.surface.style, 'liquid-glass');

    const hzVoid = byId.get('horizon-void');
    assert.equal(hzVoid.codeNum, 'C3');
    assert.equal(hzVoid.colorScheme, 'dark');
    assert.equal(hzVoid.license, 'MIT');
    assert.equal(hzVoid.surface.style, 'liquid-glass');
  } finally {
    rmDir(dataDir);
  }
});

test('2. WCAG 2.1 计算器与 Schema 严格校验（低对比检测、非法 ID、原型污染防护）', () => {
  const lowContrast = sampleCustomManifest('low-contrast-demo', {
    tokens: {
      surface: { canvas: '#222222', card: '#2A2A2A' },
      text: { primary: '#444444', secondary: '#3A3A3A' },
      accent: { primary: '#555555' },
    },
  });
  const wcagBad = evaluateThemeWcag(lowContrast);
  assert.equal(wcagBad.pass, false);
  assert.equal(wcagBad.level, 'FAIL');
  assert.ok(wcagBad.violations.length === 6);

  assert.equal(validateThemeManifest({ schema: 'wrong/v0' }).ok, false);
  assert.equal(validateThemeManifest(sampleCustomManifest('../escape')).ok, false);
  assert.equal(validateThemeManifest(sampleCustomManifest('BadUpperCase')).ok, false);
  assert.equal(validateThemeManifest(JSON.parse('{"schema":"agentsoul.theme/v1","id":"ok-id","__proto__":{"polluted":true}}')).ok, false);
  assert.equal(validateThemeManifest(sampleCustomManifest('bad-scheme', { colorScheme: 'neon' })).ok, false);
  assert.equal(validateThemeManifest(sampleCustomManifest('bad-fallback', {
    backdrop: { fallbackAsset: '/etc/passwd' },
  })).ok, false);
});

test('3. POST /api/themes/active：状态原子写、别名解析、overrides 与立绘联动', async () => {
  const dataDir = makeTmpDir('as-themes-active-');
  try {
    // 3a. 传别名 "dark" -> 解析为 "spatial-astral-study"
    const r1 = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/active', {
        activeThemeId: 'dark',
        overrides: {
          backdropOpacity: 0.72,
          glassBlurPx: 26,
          motionMode: 'reduced',
          fontScale: 1.1,
          syncAvatarOnThemeChange: true,
        },
      }),
      r1,
      '/api/themes/active',
      { dataDir },
    );
    assert.equal(r1.status, 200);
    const j1 = r1.json();
    assert.equal(j1.state.activeThemeId, 'spatial-astral-study');
    assert.equal(j1.state.overrides.backdropOpacity, 0.72);
    assert.equal(j1.state.overrides.glassBlurPx, 26);
    assert.equal(j1.state.overrides.motionMode, 'reduced');
    assert.equal(j1.state.overrides.fontScale, 1.1);

    // 确认落盘在 <dataDir>/themes/state.json 且无残留 *.tmp 文件
    const statePath = path.join(dataDir, 'themes', 'state.json');
    assert.ok(fs.existsSync(statePath));
    const leftoverTmp = fs.readdirSync(path.join(dataDir, 'themes')).filter((f) => f.includes('.tmp-'));
    assert.equal(leftoverTmp.length, 0);

    // 3b. 切换到 abyssal-biolume（companion.avatarId = "default"，内置存在）-> 自动同步 avatars/state.json
    const r2 = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/active', { activeThemeId: 'abyssal-biolume', syncStageMode: true }),
      r2,
      '/api/themes/active',
      { dataDir },
    );
    assert.equal(r2.status, 200);
    assert.equal(r2.json().syncedAvatar.synced, true);
    assert.equal(r2.json().syncedAvatar.avatarId, 'default');
    const avState1 = JSON.parse(fs.readFileSync(path.join(dataDir, 'avatars', 'state.json'), 'utf8'));
    assert.equal(avState1.activeId, 'default');
    assert.equal(avState1.stageMode, 'live2d');

    // 3c. 在用户目录准备 gemini-starcat 立绘，再切到 gemini-starcat -> 自动同步为 gemini-starcat
    const starcatAvatarDir = path.join(dataDir, 'avatars', 'gemini-starcat');
    fs.mkdirSync(starcatAvatarDir, { recursive: true });
    fs.writeFileSync(path.join(starcatAvatarDir, 'manifest.json'), JSON.stringify({ id: 'gemini-starcat', name: '星语猫娘' }), 'utf8');

    const r3 = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/active', { activeThemeId: 'gemini-starcat' }),
      r3,
      '/api/themes/active',
      { dataDir },
    );
    assert.equal(r3.status, 200);
    assert.equal(r3.json().syncedAvatar.synced, true);
    assert.equal(r3.json().syncedAvatar.avatarId, 'gemini-starcat');
    const avState2 = JSON.parse(fs.readFileSync(path.join(dataDir, 'avatars', 'state.json'), 'utf8'));
    assert.equal(avState2.activeId, 'gemini-starcat');

    // 3d. syncAvatarOnThemeChange = false 时，切回 abyssal-biolume 不覆盖立绘
    const r4 = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/active', {
        activeThemeId: 'abyssal-biolume',
        overrides: { syncAvatarOnThemeChange: false },
      }),
      r4,
      '/api/themes/active',
      { dataDir },
    );
    assert.equal(r4.status, 200);
    assert.equal(r4.json().syncedAvatar.synced, false);
    const avState3 = JSON.parse(fs.readFileSync(path.join(dataDir, 'avatars', 'state.json'), 'utf8'));
    assert.equal(avState3.activeId, 'gemini-starcat');
  } finally {
    rmDir(dataDir);
  }
});

test('4. 导入/导出/删除/资产安全头与魔数校验全链路', async () => {
  const dataDir = makeTmpDir('as-themes-io-');
  try {
    // 4a. 禁止覆盖内置主题 ID
    const rBuiltIn = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/import', sampleCustomManifest('abyssal-biolume')),
      rBuiltIn,
      '/api/themes/import',
      { dataDir },
    );
    assert.equal(rBuiltIn.status, 403);
    assert.equal(rBuiltIn.json().code, 'BUILTIN_THEME_IMMUTABLE');

    // 4b. 魔数校验拦截伪造 PNG，且零残留
    const rFake = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/import', {
        manifest: sampleCustomManifest('fake-magic-theme'),
        assets: { backdrop: 'data:image/png;base64,' + FAKE_TXT },
      }),
      rFake,
      '/api/themes/import',
      { dataDir },
    );
    assert.equal(rFake.status, 400);
    assert.match(rFake.json().error, /魔数/);
    assert.equal(fs.existsSync(path.join(dataDir, 'themes', 'fake-magic-theme')), false);

    // 4c. 12MB 体积硬顶拦截
    const overBuf = Buffer.alloc(MAX_IMPORT_ASSETS_BYTES + 64, 0x00);
    // 写入合法 PNG 头，测试纯粹触发体积上限
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(overBuf, 0);
    const rBig = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/import', {
        manifest: sampleCustomManifest('too-big-theme'),
        assets: { backdrop: 'data:image/png;base64,' + overBuf.toString('base64') },
      }),
      rBig,
      '/api/themes/import',
      { dataDir },
    );
    assert.equal(rBig.status, 400);
    assert.match(rBig.json().error, /12MB/);

    // 4d. 合法导入（含 WebP backdrop + SVG preview）并激活
    const rOk = makeMockRes();
    await handleThemesApi(
      makeMockReq('POST', '/api/themes/import', {
        manifest: sampleCustomManifest('midnight-orchid'),
        assets: {
          backdrop: 'data:image/webp;base64,' + WEBP_MIN,
          preview: 'data:image/svg+xml;base64,' + SVG_WITH_SCRIPT,
        },
        activate: true,
      }),
      rOk,
      '/api/themes/import',
      { dataDir },
    );
    assert.equal(rOk.status, 200);
    const jOk = rOk.json();
    assert.equal(jOk.ok, true);
    assert.equal(jOk.id, 'midnight-orchid');
    assert.equal(jOk.state.activeThemeId, 'midnight-orchid');
    assert.equal(jOk.theme.assets.backdropUrl, '/api/themes/asset/midnight-orchid/backdrop.webp');
    assert.equal(jOk.theme.assets.previewUrl, '/api/themes/asset/midnight-orchid/preview.svg');

    // 4e. 读取资产响应头：WebP 有 nosniff + sandbox；SVG 额外带 attachment
    const rWebp = makeMockRes();
    await handleThemesApi(
      makeMockReq('GET', '/api/themes/asset/midnight-orchid/backdrop.webp'),
      rWebp,
      '/api/themes/asset/midnight-orchid/backdrop.webp',
      { dataDir },
    );
    assert.equal(rWebp.status, 200);
    assert.equal(rWebp.headers['X-Content-Type-Options'], 'nosniff');
    assert.match(rWebp.headers['Content-Security-Policy'], /\bsandbox\b/);
    assert.equal(rWebp.headers['Content-Disposition'], undefined);

    const rSvg = makeMockRes();
    await handleThemesApi(
      makeMockReq('GET', '/api/themes/asset/midnight-orchid/preview.svg'),
      rSvg,
      '/api/themes/asset/midnight-orchid/preview.svg',
      { dataDir },
    );
    assert.equal(rSvg.status, 200);
    assert.equal(rSvg.headers['X-Content-Type-Options'], 'nosniff');
    assert.match(rSvg.headers['Content-Security-Policy'], /\bsandbox\b/);
    assert.match(rSvg.headers['Content-Disposition'], /^attachment; filename="preview\.svg"$/);

    // 4f. 路径穿越与非法后缀拦截（不能读取 manifest.json 或父级目录）
    for (const badAsset of [
      '/api/themes/asset/midnight-orchid/manifest.json',
      '/api/themes/asset/midnight-orchid/..%2Fstate.json',
      '/api/themes/asset/..%2Favatars/base.png',
      '/api/themes/asset/midnight-orchid/a/b.png',
    ]) {
      const rBad = makeMockRes();
      await handleThemesApi(makeMockReq('GET', badAsset), rBad, badAsset, { dataDir });
      assert.equal(rBad.status, 400, '非法资产路径必须 400 拒绝: ' + badAsset);
    }

    // 4g. 导出标准包 + ?inlineAssets=1
    const rExp1 = makeMockRes();
    await handleThemesApi(
      makeMockReq('GET', '/api/themes/export/midnight-orchid'),
      rExp1,
      '/api/themes/export/midnight-orchid',
      { dataDir },
    );
    assert.equal(rExp1.status, 200);
    assert.match(rExp1.headers['Content-Disposition'], /midnight-orchid\.agentsoul-theme\.json/);
    assert.equal(rExp1.json().assets, undefined);

    const rExp2 = makeMockRes();
    await handleThemesApi(
      makeMockReq('GET', '/api/themes/export/midnight-orchid?inlineAssets=1'),
      rExp2,
      '/api/themes/export/midnight-orchid',
      { dataDir },
    );
    assert.equal(rExp2.status, 200);
    assert.match(rExp2.json().assets['backdrop.webp'], /^data:image\/webp;base64,/);
    assert.match(rExp2.json().assets['preview.svg'], /^data:image\/svg\+xml;base64,/);

    // 4h. DELETE 内置主题必须 403
    const rDelBuiltin = makeMockRes();
    await handleThemesApi(
      makeMockReq('DELETE', '/api/themes/gemini-starcat'),
      rDelBuiltin,
      '/api/themes/gemini-starcat',
      { dataDir },
    );
    assert.equal(rDelBuiltin.status, 403);

    // 4i. DELETE 当前激活的用户主题成功，且 activeThemeId 自动回退默认 ION
    const rDelUser = makeMockRes();
    await handleThemesApi(
      makeMockReq('DELETE', '/api/themes/midnight-orchid'),
      rDelUser,
      '/api/themes/midnight-orchid',
      { dataDir },
    );
    assert.equal(rDelUser.status, 200);
    assert.equal(rDelUser.json().state.activeThemeId, DEFAULT_THEME_ID);
    assert.equal(fs.existsSync(path.join(dataDir, 'themes', 'midnight-orchid')), false);
  } finally {
    rmDir(dataDir);
  }
});

test('5. 鉴权 + write-manifest + 真实 HTTP Server 端到端与 AGENT_SOUL_READONLY=1 只读门禁', async () => {
  // 纯函数核对
  assert.equal(isThemesPath('/api/themes'), true);
  assert.equal(isThemesPath('/api/themes/active'), true);
  assert.equal(isThemesPath('/api/themes-other'), false);

  assert.equal(needsAuth('/api/themes', 'GET'), false);
  assert.equal(needsAuth('/api/themes/asset/abyssal-biolume/backdrop.webp', 'GET'), false);
  assert.equal(needsAuth('/api/themes/export/abyssal-biolume', 'GET'), false);
  assert.equal(needsAuth('/api/themes/active', 'POST'), true);
  assert.equal(needsAuth('/api/themes/import', 'POST'), true);
  assert.equal(needsAuth('/api/themes/custom-1', 'DELETE'), true);

  assert.ok(HTTP_GET_READ_ROUTES.includes('/themes'));
  assert.ok(HTTP_GET_READ_ROUTES.includes('/api/themes'));
  assert.equal(classifyHttp('GET', '/themes').verdict, 'read');
  assert.equal(classifyHttp('GET', '/api/themes').verdict, 'read');
  assert.equal(classifyHttp('POST', '/api/themes/active').verdict, 'write');
  assert.equal(classifyHttp('POST', '/api/themes/import').verdict, 'write');
  assert.equal(classifyHttp('DELETE', '/api/themes/custom-1').verdict, 'write');

  // 启动真实 HTTP Server
  const prevRo = process.env.AGENT_SOUL_READONLY;
  const homeDir = makeTmpDir('as-themes-http-');
  const dataDir = path.join(homeDir, 'data');
  fs.mkdirSync(dataDir, { recursive: true });
  delete process.env.AGENT_SOUL_READONLY;

  const store = new SessionStore(dataDir);
  const config = structuredClone(DEFAULTS);
  config.dataDir = dataDir;
  config.quiet = true;
  config.port = 0;
  const llm = new LlmClient(config.llm);
  const tools = new ToolRegistry();
  const loop = { llm, async turn() { return { text: 'ok', steps: 1 }; } };
  const srv = createServer({ store, loop, tools, config, llm });

  try {
    await new Promise((r) => srv.listen(0, '127.0.0.1', r));
    const port = srv.address().port;
    const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();

    // 读接口无需 token -> 200
    const rList = await httpReq(port, 'GET', '/api/themes');
    assert.equal(rList.status, 200);
    assert.equal(rList.json.ok, true);
    assert.ok(rList.json.themes.length >= 11);

    // 社区精选主题轻量 WebP 资产可公开只读访问且带 nosniff
    const rP3rAsset = await httpReq(port, 'GET', '/api/themes/asset/p3r-reload/backdrop.webp');
    assert.equal(rP3rAsset.status, 200);
    assert.equal(rP3rAsset.headers['content-type'], 'image/webp');
    assert.equal(rP3rAsset.headers['x-content-type-options'], 'nosniff');

    // 写接口无 token -> 401
    for (const [m, ep, b] of [
      ['POST', '/api/themes/active', { activeThemeId: 'gemini-starcat' }],
      ['POST', '/api/themes/import', sampleCustomManifest('http-custom-1')],
      ['DELETE', '/api/themes/http-custom-1', null],
    ]) {
      const rNoTok = await httpReq(port, m, ep, b, '');
      assert.equal(rNoTok.status, 401, `${m} ${ep} 无 token 必须 401`);
    }

    // 带 token 正常导入 -> 激活 -> 读资产 -> 删除
    const rImp = await httpReq(port, 'POST', '/api/themes/import', {
      manifest: sampleCustomManifest('http-custom-1'),
      assets: { preview: 'data:image/png;base64,' + PNG_1X1 },
    }, token);
    assert.equal(rImp.status, 200);
    assert.equal(rImp.json.ok, true);

    const rAsset = await httpReq(port, 'GET', '/api/themes/asset/http-custom-1/preview.png');
    assert.equal(rAsset.status, 200);
    assert.equal(rAsset.headers['x-content-type-options'], 'nosniff');
    assert.match(String(rAsset.headers['content-security-policy']), /\bsandbox\b/);

    // 只读模式：所有写口即使带合法 token 也必须返回 403 SOUL_READONLY
    process.env.AGENT_SOUL_READONLY = '1';
    for (const [m, ep, b] of [
      ['POST', '/api/themes/active', { activeThemeId: 'gemini-starcat' }],
      ['POST', '/api/themes/import', sampleCustomManifest('http-custom-2')],
      ['DELETE', '/api/themes/http-custom-1', null],
    ]) {
      const rRo = await httpReq(port, m, ep, b, token);
      assert.equal(rRo.status, 403, `${m} ${ep} 只读模式必须 403`);
      assert.equal(rRo.json && rRo.json.code, 'SOUL_READONLY');
    }

    // 只读模式下读口仍然正常 200
    const rListRo = await httpReq(port, 'GET', '/api/themes');
    assert.equal(rListRo.status, 200);
    assert.equal(rListRo.json.ok, true);
  } finally {
    if (prevRo === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevRo;
    srv.closeAllConnections?.();
    await new Promise((r) => srv.close(r));
    rmDir(homeDir);
  }
});
