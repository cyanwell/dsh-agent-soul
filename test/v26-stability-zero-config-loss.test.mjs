// test/v26-stability-zero-config-loss.test.mjs
// AgentSoul v2.6.0 稳定版回归守门单测：
//   1. 零丢配置全链路：POST /api/config 切 provider 不串染、setup.mjs 保护已有 apiKeyRef 与老用户识别、
//      update-checker.mjs 安装根上退与便携更新脚本备份/校验/零覆盖、Setup.cs 保留路径与预备份守门
//   2. Core ESM 静态导入闭环：验证 src/core-entry.mjs 递归静态导入全部落在 PAYLOAD_TREES 内且零 .githooks/ 依赖
//   3. 全部 21 套主题与 Horizon Web 引擎无古风/星云图：horizon-void / horizon-porcelain 纯深空/瓷白极简玻璃，
//      9 位 P3R AI 娘主题 backdrop.webp 与 active 切换、主题商店本地降级全量 21 套
//   4. always-on-intent 缺 Rust always-on-engine.exe 时无缝降级至 js_fallback，status & emotion 稳定 200 JSON

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { fileURLToPath } from 'node:url';

import { saveSetupConfig, shouldRedirectToSetup } from '../src/web/setup.mjs';
import {
  resolveInstallRoot,
  detectInstallMode,
  buildPortableUpdateScript,
} from '../src/web/update-checker.mjs';
import { PAYLOAD_TREES } from '../tools/payload-policy.mjs';
import { listThemes, handleThemesApi } from '../src/web/themes.mjs';
import { handleThemeStoreApi } from '../src/web/theme-store-http.mjs';
import {
  normalizeTheme,
  resolveThemeAssetUrl,
  compileThemeCss,
  getThemeWcag,
} from '../src/web/shared/theme-engine.js';
import { activate as activateAlwaysOn } from '../plugins/always-on-intent/index.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function makeMockRes() {
  return {
    statusCode: 0,
    headers: {},
    bodyText: '',
    writableEnded: false,
    writeHead(code, headers) {
      this.statusCode = code;
      this.headers = { ...(headers || {}) };
    },
    end(chunk) {
      if (chunk !== undefined) {
        this.bodyText += Buffer.isBuffer(chunk) ? chunk.toString('utf8') : String(chunk);
      }
      this.writableEnded = true;
    },
    json() {
      return this.bodyText ? JSON.parse(this.bodyText) : null;
    },
  };
}

// ── 1. 零丢配置：setup.mjs 保护已有 apiKeyRef 与老用户识别 ─────────────────

test('Zero-Config-Loss: saveSetupConfig preserves existing apiKeyRef/providers when apiKeyRef is empty', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-zcl-setup-'));
  try {
    const cfgPath = path.join(tmp, 'config.json');
    const initial = {
      dataDir: 'D:/CustomData/AgentSoul',
      llm: {
        provider: 'deepseek',
        protocol: 'openai',
        baseUrl: 'https://api.deepseek.com/v1',
        model: 'deepseek-chat',
        apiKeyRef: 'dpapi:llm_deepseek',
        providers: {
          deepseek: {
            protocol: 'openai',
            baseUrl: 'https://api.deepseek.com/v1',
            model: 'deepseek-chat',
            apiKeyRef: 'dpapi:llm_deepseek',
          },
          openai: {
            protocol: 'openai',
            baseUrl: 'https://api.openai.com/v1',
            model: 'gpt-4o',
            apiKeyRef: 'dpapi:llm_openai',
          },
        },
      },
    };
    fs.writeFileSync(cfgPath, JSON.stringify(initial, null, 2), 'utf8');

    // 前端表单未重新输入密钥时往往提交 apiKeyRef: ""，绝对不能清空已有 dpapi 槽位或 providers
    saveSetupConfig({ llm: { model: 'deepseek-reasoner', apiKeyRef: '' } }, { root: tmp });
    const after = JSON.parse(fs.readFileSync(cfgPath, 'utf8'));
    assert.equal(after.dataDir, 'D:/CustomData/AgentSoul');
    assert.equal(after.llm.model, 'deepseek-reasoner');
    assert.equal(after.llm.apiKeyRef, 'dpapi:llm_deepseek');
    assert.equal(after.llm.providers.openai.apiKeyRef, 'dpapi:llm_openai');

    // 显式 clearApiKeyRef: true 才允许清空
    saveSetupConfig({ llm: { apiKeyRef: '', clearApiKeyRef: true } }, { root: tmp });
    const afterClear = JSON.parse(fs.readFileSync(cfgPath, 'utf8'));
    assert.equal(afterClear.llm.apiKeyRef, '');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('Zero-Config-Loss: shouldRedirectToSetup recognizes existing DPAPI secrets or meta.sqlite even with 0 sessions', () => {
  const tmpA = fs.mkdtempSync(path.join(os.tmpdir(), 'as-zcl-dpapi-'));
  const tmpB = fs.mkdtempSync(path.join(os.tmpdir(), 'as-zcl-fresh-'));
  try {
    // 已有 DPAPI 密钥槽位的升级用户不应被强跳 /setup
    fs.mkdirSync(path.join(tmpA, 'secrets'), { recursive: true });
    fs.writeFileSync(path.join(tmpA, 'secrets', 'llm_deepseek.dpapi'), Buffer.from('stub-dpapi'));
    assert.equal(shouldRedirectToSetup({ dataDir: tmpA, store: { list: () => [] } }), false);

    // 全新空目录才需要跳 /setup
    assert.equal(shouldRedirectToSetup({ dataDir: tmpB, store: { list: () => [] } }), true);
  } finally {
    fs.rmSync(tmpA, { recursive: true, force: true });
    fs.rmSync(tmpB, { recursive: true, force: true });
  }
});

// ── 2. 零丢配置：update-checker.mjs 根目录识别 & 便携更新脚本守门 ─────────

test('Zero-Config-Loss: resolveInstallRoot & detectInstallMode step up from app/<ver> layout', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-zcl-updroot-'));
  try {
    const appVer = path.join(tmp, 'app', '2.6.0');
    fs.mkdirSync(appVer, { recursive: true });
    fs.writeFileSync(path.join(tmp, 'app', 'current.txt'), '2.6.0', 'utf8');
    fs.writeFileSync(path.join(tmp, 'config.json'), '{}', 'utf8');
    fs.writeFileSync(path.join(tmp, 'uninstall.exe'), 'stub', 'utf8');

    const resolved = resolveInstallRoot({ installRoot: appVer, env: {} });
    assert.equal(path.resolve(resolved), path.resolve(tmp));
    assert.equal(detectInstallMode({ installRoot: appVer, env: {} }), 'installed');

    // 便携版标志优先识别为 portable
    fs.writeFileSync(path.join(tmp, 'portable.flag'), '1', 'utf8');
    assert.equal(detectInstallMode({ installRoot: appVer, env: {} }), 'portable');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('Zero-Config-Loss: buildPortableUpdateScript backs up configs, verifies core-entry before swap, and never overwrites user data', () => {
  const ps1 = buildPortableUpdateScript({
    zipPath: 'C:\\AgentSoul\\data\\updates\\2.6.1\\AgentSoul-2.6.1-portable.zip',
    installRoot: 'C:\\AgentSoul',
    version: '2.6.1',
    corePid: 12345,
    logPath: 'C:\\AgentSoul\\data\\updates\\2.6.1\\apply.log',
  });
  assert.ok(ps1.includes('pre-update-'), 'script must back up existing config.json/config.local.json');
  assert.ok(ps1.includes('always-on-engine'), 'script must wait for always-on-engine exit');
  assert.ok(ps1.includes('.new'), 'script must stage into app/<ver>.new before replacing');
  assert.ok(ps1.includes('core-entry.mjs') && ps1.includes('index.mjs'), 'script must verify critical entry files before touching current.txt');
  assert.ok(ps1.includes('"assets"'), 'script must sync assets/ alongside plugins/');
  assert.ok(ps1.includes('config.local.json') && ps1.includes('*.dpapi'), 'script must protect config.local.json and DPAPI secrets');
});

test('Zero-Config-Loss: Setup.cs & core-entry.mjs static guards are in place', () => {
  const setupCs = fs.readFileSync(path.join(REPO_ROOT, 'build', 'Setup.cs'), 'utf8');
  assert.ok(setupCs.includes('TryBackupUserConfigs'), 'Setup.cs must back up user config before upgrade extraction');
  assert.ok(setupCs.includes('"always-on-engine"'), 'Setup.cs must stop target always-on-engine processes');
  assert.ok(setupCs.includes('config.json') && setupCs.includes('config.local.json') && setupCs.includes('token.txt'));

  const coreEntry = fs.readFileSync(path.join(REPO_ROOT, 'src', 'core-entry.mjs'), 'utf8');
  assert.ok(coreEntry.includes('AGENT_SOUL_HOME'), 'core-entry.mjs must auto-resolve AGENT_SOUL_HOME under app/<ver> layout');
});

// ── 3. Core ESM 静态导入闭环校验（杜绝便携版缺失 .githooks/ 启动崩溃）────

test('Packaging Safety: src/core-entry.mjs recursive relative imports stay inside PAYLOAD_TREES (zero .githooks imports)', () => {
  const visited = new Set();
  const stack = [path.join(REPO_ROOT, 'src', 'core-entry.mjs')];
  const importRe = /\b(?:import|export)\s+(?:[^'"`;]*?\s+from\s+)?['"](\.[^'"\n]+)['"]/g;
  const dynRe = /\bimport\s*\(\s*['"](\.[^'"\n]+)['"]\s*\)/g;
  const violations = [];
  const allowedTop = new Set([...PAYLOAD_TREES, 'tools', 'plugins']);

  while (stack.length) {
    const file = stack.pop();
    const normFile = path.resolve(file);
    if (visited.has(normFile)) continue;
    visited.add(normFile);
    if (!fs.existsSync(normFile)) {
      violations.push(`MISSING: ${path.relative(REPO_ROOT, normFile)}`);
      continue;
    }
    const code = fs.readFileSync(normFile, 'utf8');
    for (const re of [importRe, dynRe]) {
      re.lastIndex = 0;
      let m;
      while ((m = re.exec(code)) !== null) {
        const spec = m[1];
        const target = path.resolve(path.dirname(normFile), spec);
        const rel = path.relative(REPO_ROOT, target).replace(/\\/g, '/');
        if (rel.startsWith('.githooks/') || rel === '.githooks') {
          violations.push(`FORBIDDEN_GITHOOKS_IMPORT: ${path.relative(REPO_ROOT, normFile)} -> ${rel}`);
          continue;
        }
        const top = rel.split('/')[0];
        if (!allowedTop.has(top) && !rel.endsWith('package.json')) {
          violations.push(`OUTSIDE_PAYLOAD: ${path.relative(REPO_ROOT, normFile)} -> ${rel}`);
        }
        if (/\.(mjs|js|cjs)$/i.test(target) && fs.existsSync(target) && !visited.has(target)) {
          stack.push(target);
        }
      }
    }
  }

  assert.ok(visited.size >= 20, `expected to walk Core module graph, visited=${visited.size}`);
  assert.deepEqual(violations, [], `ESM closure violations:\n${violations.join('\n')}`);
});

// ── 4. 全部 21 套主题 & Horizon Web 端无古风/星云底图校验 ──────────────────

test('Themes 21-Pack: Horizon Void & Horizon Porcelain compile as artless minimal glass (zero nebula wallpaper)', () => {
  for (const id of ['horizon-void', 'horizon-porcelain']) {
    const raw = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'themes', id, 'manifest.json'), 'utf8'));
    const norm = normalizeTheme(raw);
    const assetUrl = resolveThemeAssetUrl(norm);
    assert.equal(assetUrl, '', `${id} must NOT resolve a fallback bitmap wallpaper`);
    const { cssText: css } = compileThemeCss(norm);
    assert.ok(css.includes('--bg-art-global: none;'), `${id} must set --bg-art-global: none`);
    assert.ok(css.includes('--bg-art-stage: none;'), `${id} must set --bg-art-stage: none`);
    assert.ok(css.includes('--bg-art-nebula: none;'), `${id} must set --bg-art-nebula: none`);
    assert.ok(!css.includes('bg-nebula-ink.jpg'), `${id} must never reference bg-nebula-ink.jpg`);
    if (raw.backdrop && raw.backdrop.ambient) {
      assert.ok(css.includes(raw.backdrop.ambient.slice(0, 28)), `${id} must preserve its own backdrop.ambient gradient`);
    }
    const wcag = getThemeWcag(norm);
    assert.ok(wcag.ratio >= 4.5, `${id} WCAG ratio (${wcag.ratio}) must be >= 4.5`);
    assert.ok(wcag.grade === 'AA' || wcag.grade === 'AAA', `${id} WCAG grade must be AA/AAA`);
  }

  // 验证 9 套 P3R 主题在 theme-engine 中都正确解析 /api/themes/asset/<id>/backdrop.webp
  const tmpData = fs.mkdtempSync(path.join(os.tmpdir(), 'as-zcl-t20-'));
  try {
    const listing = listThemes({ dataDir: tmpData });
    assert.equal(listing.themes.length, 25);
    assert.equal(listing.state.activeThemeId, 'agentsoul-ion');
    const p3rChars = listing.themes.filter((t) => t.id.startsWith('p3r-') && t.id !== 'p3r-reload');
    assert.equal(p3rChars.length, 9);
    for (const t of p3rChars) {
      const norm = normalizeTheme(t);
      const url = resolveThemeAssetUrl(norm);
      assert.match(url, new RegExp(`^/api/themes/asset/${t.id}/backdrop\\.webp\\?v=[a-f0-9]{64}$`), `${t.id} should resolve to a content-addressed HTTP backdrop.webp`);
      const { cssText: css } = compileThemeCss(norm);
      assert.ok(css.includes(`/api/themes/asset/${t.id}/backdrop.webp`));
    }
  } finally {
    fs.rmSync(tmpData, { recursive: true, force: true });
  }
});

test('Theme Store: local-fallback exposes all 25 themes including 9 P3R AI character packs', async () => {
  const tmpData = fs.mkdtempSync(path.join(os.tmpdir(), 'as-zcl-store20-'));
  try {
    const req = { method: 'GET', url: '/api/themes/store', headers: {}, socket: { remoteAddress: '127.0.0.1' } };
    const res = makeMockRes();
    const handled = await handleThemeStoreApi(req, res, new URL('http://127.0.0.1:7310/api/themes/store'), {
      dataDir: tmpData,
      repoRoot: REPO_ROOT,
      fetchFn: async () => { throw new Error('offline'); },
    });
    assert.equal(handled, true);
    assert.equal(res.statusCode, 200);
    const body = res.json();
    assert.equal(body.ok, true);
    assert.equal(body.source, 'local-fallback');
    assert.equal(body.count, 25);
    assert.equal(body.themes.length, 25);
    assert.ok(body.themes.some(t => t.id === 'agentsoul-ion'));
    for (const pid of ['p3r-gemini', 'p3r-deepseek', 'p3r-gpt', 'p3r-claude', 'p3r-kimi', 'p3r-qwen', 'p3r-minimax', 'p3r-grok', 'p3r-glm']) {
      assert.ok(body.themes.some((t) => t.id === pid), `theme store missing ${pid}`);
    }
  } finally {
    fs.rmSync(tmpData, { recursive: true, force: true });
  }
});

// ── 5. always-on-intent 缺 Rust 二进制无缝降级到 js-engine-fallback.mjs ──

test('Always-On-Intent: seamlessly falls back to js_fallback without always-on-engine.exe and returns 200 JSON on status & emotion', async () => {
  const tmpData = fs.mkdtempSync(path.join(os.tmpdir(), 'as-zcl-aoi-fb-'));
  const prevEnv = process.env.ALWAYS_ON_ENGINE_BIN;
  process.env.ALWAYS_ON_ENGINE_BIN = 'none';

  const routes = [];
  const timers = [];
  const disposers = [];
  const ctx = {
    dataDir: tmpData,
    pluginDataDir: path.join(tmpData, 'plugins', 'always-on-intent', 'data'),
    config: { dataDir: tmpData },
    log() {},
    registerService() {},
    getService() { return null; },
    registerRoute(method, routePath, handler) { routes.push({ method, routePath, handler }); },
    registerTool() {},
    registerMcpTool() {},
    registerTailProvider() {},
    onDispose(fn) { if (typeof fn === 'function') disposers.push(fn); },
    setInterval(fn, ms) {
      const h = setInterval(fn, ms);
      if (typeof h.unref === 'function') h.unref();
      timers.push(h);
      return h;
    },
    clearInterval(h) { clearInterval(h); },
  };

  let handle = null;
  let srv = null;
  try {
    handle = await activateAlwaysOn(ctx);
    const mainRoute = routes.find((r) => r.routePath === '/api/p/always-on-intent/*') || routes[0];
    assert.ok(mainRoute, 'always-on-intent must register HTTP route');

    srv = http.createServer(async (req, res) => {
      const u = new URL(req.url, 'http://127.0.0.1');
      await mainRoute.handler(req, res, { pathname: u.pathname });
    });
    const base = await new Promise((resolve) => {
      srv.listen(0, '127.0.0.1', () => resolve(`http://127.0.0.1:${srv.address().port}`));
    });

    const stRes = await fetch(`${base}/api/p/always-on-intent/status`);
    assert.equal(stRes.status, 200);
    const stJson = await stRes.json();
    assert.equal(stJson.ok, true);
    assert.equal(stJson.rust.backend, 'js_fallback');
    assert.equal(stJson.rust.ready, true);

    const emRes = await fetch(`${base}/api/p/always-on-intent/emotion`);
    assert.equal(emRes.status, 200);
    const emJson = await emRes.json();
    assert.equal(emJson.ok, true);
    assert.ok(emJson.emotion && typeof emJson.emotion === 'object');
  } finally {
    for (const h of timers) clearInterval(h);
    if (srv) await new Promise((r) => srv.close(r));
    for (const d of disposers) { try { await d(); } catch {} }
    if (handle && typeof handle.dispose === 'function') await handle.dispose();
    if (prevEnv === undefined) delete process.env.ALWAYS_ON_ENGINE_BIN;
    else process.env.ALWAYS_ON_ENGINE_BIN = prevEnv;
    fs.rmSync(tmpData, { recursive: true, force: true });
  }
});
