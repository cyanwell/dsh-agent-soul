// test/v26-github-theme-store-gate.test.mjs
// AgentSoul v2.6.0 单元测试：
//   1. GitHub CLI 社区协作引擎（src/web/github-collab-http.mjs）
//   2. 在线社区主题商店与外置资源安全解压（src/web/theme-store-http.mjs）
//   3. 前端美学自动质检门禁（tools/ui-design-gate.mjs）

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import zlib from 'node:zlib';
import { EventEmitter } from 'node:events';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

import {
  GITHUB_COLLAB_READ_ROUTES,
  GITHUB_COLLAB_WRITE_ROUTES,
  isGithubCollabPath,
  handleGithubCollabApi,
  detectGhCli,
  sanitizeCollaboratorText,
} from '../src/web/github-collab-http.mjs';

import {
  THEME_STORE_READ_ROUTES,
  THEME_STORE_WRITE_ROUTES,
  isThemeStorePath,
  handleThemeStoreApi,
  isAllowedThemeStoreUrl,
  extractZipSafely,
} from '../src/web/theme-store-http.mjs';

import { readThemeState, DEFAULT_THEME_ID } from '../src/web/themes.mjs';
import { runUiDesignGate } from '../tools/ui-design-gate.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

// ── 测试辅助：模拟 HTTP 请求/响应与最小 ZIP/PNG 构造 ─────────────────────────

function makeMockReq({ method = 'GET', url = '/', body = null, headers = {}, remoteAddress = '127.0.0.1' } = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.url = url;
  req.headers = { ...headers };
  req.socket = { remoteAddress };
  req.destroy = () => {};

  process.nextTick(() => {
    if (body !== null && body !== undefined) {
      const payload = typeof body === 'string' ? body : JSON.stringify(body);
      req.emit('data', Buffer.from(payload, 'utf8'));
    }
    req.emit('end');
  });
  return req;
}

function makeMockRes() {
  const res = {
    statusCode: 0,
    headers: {},
    bodyText: '',
    writableEnded: false,
    headersSent: false,
    writeHead(code, headers) {
      this.statusCode = code;
      this.headers = { ...(headers || {}) };
      this.headersSent = true;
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
  return res;
}

async function callHandler(handler, opts, deps = {}) {
  const req = makeMockReq(opts);
  const res = makeMockRes();
  const url = new URL(opts.url || '/', 'http://127.0.0.1:7310');
  const effDeps = { ...deps };
  if (effDeps.omitAuth) {
    delete effDeps.omitAuth;
  } else if (effDeps.auth === undefined && effDeps.checkAuth === undefined) {
    effDeps.auth = { ok: () => true };
  }
  const handled = await handler(req, res, url, effDeps);
  return { handled, status: res.statusCode, body: res.json(), res };
}

function makeValidThemeManifest(id, overrides = {}) {
  return {
    schema: 'agentsoul.theme/v1',
    id,
    name: `Test Theme ${id}`,
    shortLabel: '测试',
    description: 'Clean community test theme with WCAG AAA contrast.',
    author: 'Community Tester',
    version: '1.0.0',
    colorScheme: 'dark',
    tags: ['dark', 'community'],
    tokens: {
      surface: {
        void: '#040812',
        canvas: '#081022',
        card: '#0F1B33',
      },
      text: {
        primary: '#F4F8FF',
        secondary: '#C2D8F2',
      },
      accent: {
        primary: '#66E3FF',
      },
    },
    ...overrides,
  };
}

// 1x1 有效 PNG 魔数 + 最小体
const MINIMAL_PNG_BUF = Buffer.from([
  0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a,
  0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
  0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
  0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
  0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41,
  0x54, 0x08, 0xd7, 0x63, 0xf8, 0xff, 0xff, 0x3f,
  0x00, 0x05, 0xfe, 0x02, 0xfe, 0xdc, 0xcc, 0x59,
  0xe7, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
  0x44, 0xae, 0x42, 0x60, 0x82,
]);

/** 构造标准无加密 ZIP Buffer（支持自定义条目路径，便于测正常解压与 Zip Slip 攻击包）。 */
function buildTestZip(entries) {
  const localParts = [];
  const cdParts = [];
  let offset = 0;

  for (const item of entries) {
    const nameBuf = Buffer.from(item.name, 'utf8');
    const rawBuf = Buffer.isBuffer(item.data) ? item.data : Buffer.from(String(item.data || ''), 'utf8');
    const useDeflate = item.deflate === true;
    const compBuf = useDeflate ? zlib.deflateRawSync(rawBuf) : rawBuf;
    const method = useDeflate ? 8 : 0;
    const crc = zlib.crc32(rawBuf) >>> 0;
    const extAttr = item.symlink ? ((0o120777 << 16) >>> 0) : 0;

    const lh = Buffer.alloc(30);
    lh.writeUInt32LE(0x04034b50, 0);
    lh.writeUInt16LE(20, 4);
    lh.writeUInt16LE(0x0800, 6);
    lh.writeUInt16LE(method, 8);
    lh.writeUInt32LE(crc, 14);
    lh.writeUInt32LE(compBuf.length, 18);
    lh.writeUInt32LE(rawBuf.length, 22);
    lh.writeUInt16LE(nameBuf.length, 26);
    lh.writeUInt16LE(0, 28);

    localParts.push(lh, nameBuf, compBuf);

    const cd = Buffer.alloc(46);
    cd.writeUInt32LE(0x02014b50, 0);
    cd.writeUInt16LE(0x0314, 4);
    cd.writeUInt16LE(20, 6);
    cd.writeUInt16LE(0x0800, 8);
    cd.writeUInt16LE(method, 10);
    cd.writeUInt32LE(crc, 16);
    cd.writeUInt32LE(compBuf.length, 20);
    cd.writeUInt32LE(rawBuf.length, 24);
    cd.writeUInt16LE(nameBuf.length, 28);
    cd.writeUInt16LE(0, 30);
    cd.writeUInt16LE(0, 32);
    cd.writeUInt16LE(0, 34);
    cd.writeUInt16LE(0, 36);
    cd.writeUInt32LE(extAttr, 38);
    cd.writeUInt32LE(offset, 42);

    cdParts.push(cd, nameBuf);
    offset += lh.length + nameBuf.length + compBuf.length;
  }

  const cdBuf = Buffer.concat(cdParts);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(cdBuf.length, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);

  return Buffer.concat([...localParts, cdBuf, eocd]);
}

function makeMockFetchResponse({ status = 200, body = '', headers = {} } = {}) {
  const buf = Buffer.isBuffer(body) ? body : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body), 'utf8');
  const map = new Map(Object.entries(headers).map(([k, v]) => [k.toLowerCase(), String(v)]));
  return {
    status,
    headers: {
      get(k) {
        return map.get(String(k).toLowerCase()) || null;
      },
    },
    async arrayBuffer() {
      return buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength);
    },
  };
}

// ═══════════════════════════════════════════════════════════════════════════
// 一、GitHub CLI 社区协作引擎测试
// ═══════════════════════════════════════════════════════════════════════════

test('GitHub Collab: 路由导出、回环限制、鉴权与只读模式拦截', async () => {
  assert.ok(GITHUB_COLLAB_READ_ROUTES.includes('/api/github/status'));
  assert.ok(Object.prototype.hasOwnProperty.call(GITHUB_COLLAB_WRITE_ROUTES, 'POST /api/github/issue'));
  assert.ok(isGithubCollabPath('/api/github/status'));
  assert.ok(isGithubCollabPath('/api/github/theme-pr'));
  assert.equal(isGithubCollabPath('/api/other'), false);

  // 非回环访问一律 403
  const nonLoop = await callHandler(handleGithubCollabApi, {
    method: 'GET',
    url: '/api/github/status',
    remoteAddress: '192.168.1.99',
  });
  assert.equal(nonLoop.status, 403);
  assert.equal(nonLoop.body.code, 'LOOPBACK_ONLY');

  // 写端点缺少有效 token 返回 401
  const noAuth = await callHandler(handleGithubCollabApi, {
    method: 'POST',
    url: '/api/github/issue',
    body: { title: 'Test', body: 'Hello', dryRun: true },
  }, { auth: { ok: () => false } });
  assert.equal(noAuth.status, 401);
  assert.equal(noAuth.body.code, 'UNAUTHORIZED');

  // Fail-Closed：未传 auth 与 checkAuth 时必须拒绝 401
  const failClosedGithub = await callHandler(handleGithubCollabApi, {
    method: 'POST',
    url: '/api/github/issue',
    body: { title: 'Test', body: 'Hello', dryRun: true },
  }, { omitAuth: true });
  assert.equal(failClosedGithub.status, 401);
  assert.equal(failClosedGithub.body.code, 'UNAUTHORIZED');

  const failClosedStore = await callHandler(handleThemeStoreApi, {
    method: 'POST',
    url: '/api/themes/store/install',
    body: { themeId: 'demo' },
  }, { omitAuth: true });
  assert.equal(failClosedStore.status, 401);
  assert.equal(failClosedStore.body.code, 'UNAUTHORIZED');

  // 只读模式拦截非 dryRun 提交与 auth-login
  const roIssue = await callHandler(handleGithubCollabApi, {
    method: 'POST',
    url: '/api/github/issue',
    body: { title: 'Bug', body: 'Desc', dryRun: false },
  }, { readonly: true });
  assert.equal(roIssue.status, 403);
  assert.equal(roIssue.body.code, 'SOUL_READONLY');

  const roAuth = await callHandler(handleGithubCollabApi, {
    method: 'POST',
    url: '/api/github/auth-login',
    body: { launch: true },
  }, { readonly: true });
  assert.equal(roAuth.status, 403);
  assert.equal(roAuth.body.code, 'SOUL_READONLY');
});

test('GitHub Collab: GET /api/github/status 真实与 Mock 探测（严禁触碰 token）', async () => {
  // 1) Mock 已登录 gh：验证只调用 --version 与 auth status，绝不调用 auth token
  const invokedArgs = [];
  const mockExec = (exe, args) => {
    invokedArgs.push([exe, ...args]);
    if (args[0] === '--version') return 'gh version 2.103.3 (2026-10-26)\n';
    if (args[0] === 'auth' && args[1] === 'status') {
      return 'github.com\n  ✓ Logged in to github.com account octocat-dev (keyring)\n  - Token: *******************\n';
    }
    throw new Error('unexpected gh args: ' + args.join(' '));
  };

  const resOk = await callHandler(handleGithubCollabApi, {
    method: 'GET',
    url: '/api/github/status',
  }, {
    ghExe: 'C:\\Program Files\\GitHub CLI\\gh.exe',
    existsSyncFn: () => true,
    execFileSyncFn: mockExec,
  });

  assert.equal(resOk.status, 200);
  assert.equal(resOk.body.ok, true);
  assert.equal(resOk.body.installed, true);
  assert.equal(resOk.body.version, '2.103.3');
  assert.equal(resOk.body.authenticated, true);
  assert.equal(resOk.body.account, 'octocat-dev');
  assert.equal(resOk.body.repo, 'cyanwell/dsh-agent-soul');
  assert.equal('token' in resOk.body, false);
  assert.ok(!invokedArgs.some((a) => a.includes('token') || a.includes('--show-token')));

  // 2) Mock 未安装 gh
  const resMissing = await callHandler(handleGithubCollabApi, {
    method: 'GET',
    url: '/api/github/status',
  }, {
    existsSyncFn: () => false,
    execFileSyncFn: () => { throw new Error('ENOENT'); },
  });
  assert.equal(resMissing.status, 200);
  assert.equal(resMissing.body.installed, false);
  assert.equal(resMissing.body.authenticated, false);
  assert.equal(resMissing.body.installGuide.windows, 'winget install --id GitHub.cli -e');

  // 3) 真实探测本机 gh（不假设是否登录，仅验证不崩溃且返回脱敏路径）
  const realStatus = detectGhCli();
  assert.equal(typeof realStatus.installed, 'boolean');
  assert.equal(realStatus.repo, 'cyanwell/dsh-agent-soul');
  if (realStatus.installed) {
    assert.ok(realStatus.version && /^[0-9]+\.[0-9]+\.[0-9]+/.test(realStatus.version));
    assert.ok(!/\\Users\\(?!<USER>)/i.test(String(realStatus.ghPath || '')));
  }
});

test('GitHub Collab: POST /api/github/diagnostics 强制脱敏（拼接假密钥/路径/QQ 全擦除）', async () => {
  // 动态拼接假密钥，避免源码字面量触发仓库 privacy-guard 误报
  const fakeOpenAiKey = ['sk', 'proj', '9A8B7C6D5E4F3G2H1I0J9K8L7M6N'].join('-');
  const fakeGhPat = ['ghp', 'Z9Y8X7W6V5U4T3S2R1Q0P9O8N7M6L5K4J3I2'].join('_');
  const fakeWinPath = 'C:\\' + 'Users\\' + 'alice_local_dev\\Documents\\secret.env';
  const fakeQqLine = 'group_id' + ': ' + '839201746';

  const res = await callHandler(handleGithubCollabApi, {
    method: 'POST',
    url: '/api/github/diagnostics',
    body: {
      extraLogs: [
        `Authorization: Bearer ${fakeOpenAiKey}`,
        `fallback_pat=${fakeGhPat}`,
        `crash at ${fakeWinPath}`,
        fakeQqLine,
      ].join('\n'),
      userNote: `My key ${fakeOpenAiKey} at ${fakeWinPath}`,
    },
  }, {
    existsSyncFn: () => false,
    execFileSyncFn: () => { throw new Error('no gh'); },
    echoStatus: { mode: 'sqlite', health: 'ok' },
    aurabotStatus: { enabled: true, lastErrorCode: 'E_WS_RETRY' },
  });

  assert.equal(res.status, 200);
  assert.equal(res.body.ok, true);
  assert.equal(res.body.sanitized, true);
  assert.equal(res.body.verifiedClean, true);
  assert.ok(res.body.blockedSecretsCount >= 2, '应统计到被拦截的假密钥');
  assert.ok(!res.body.markdown.includes(fakeOpenAiKey), '不得残留 sk- 密钥');
  assert.ok(!res.body.markdown.includes(fakeGhPat), '不得残留 ghp_ 令牌');
  assert.ok(!res.body.markdown.includes('alice_local_dev'), '不得残留 Windows 用户名路径');
  assert.ok(!res.body.markdown.includes('839201746'), '不得残留非占位 QQ/群号');
  assert.ok(res.body.markdown.includes('[REDACTED_SECRET]'));
  assert.ok(res.body.markdown.includes('<USER>'));
  assert.equal(res.body.summary.echo.mode, 'sqlite');
  assert.equal(res.body.summary.aurabot.lastErrorCode, 'E_WS_RETRY');
});

test('GitHub Collab: POST /api/github/issue dryRun 双重脱敏、gh-cli 提交与 web-fallback 降级', async () => {
  const fakeSecret = ['sk', 'live', 'Q1W2E3R4T5Y6U7I8O9P0A1S2D3F4'].join('-');
  const fakePath = 'C:\\' + 'Users\\' + 'bob_private\\agent-soul\\config.json';

  // 1) dryRun 预览 + 双重脱敏拦截
  const dry = await callHandler(handleGithubCollabApi, {
    method: 'POST',
    url: '/api/github/issue',
    body: {
      title: `Crash when reading ${fakePath}`,
      body: `Token was ${fakeSecret} on my machine ${fakePath}`,
      category: 'bug',
      includeDiagnostics: true,
      dryRun: true,
    },
  }, {
    existsSyncFn: () => false,
    execFileSyncFn: () => { throw new Error('no gh'); },
  });

  assert.equal(dry.status, 200);
  assert.equal(dry.body.ok, true);
  assert.equal(dry.body.dryRun, true);
  assert.equal(dry.body.sanitized, true);
  assert.ok(dry.body.blockedSecretsCount >= 1);
  assert.ok(!dry.body.title.includes('bob_private'));
  assert.ok(!dry.body.body.includes(fakeSecret));
  assert.ok(!dry.body.prefillUrl.includes(fakeSecret));
  assert.ok(dry.body.prefillUrl.startsWith('https://github.com/cyanwell/dsh-agent-soul/issues/new?'));

  // 2) gh 已安装已登录：验证严格参数数组调用 gh issue create
  let capturedArgs = null;
  const created = await callHandler(handleGithubCollabApi, {
    method: 'POST',
    url: '/api/github/issue',
    body: {
      title: 'Feature idea: keyboard shortcut',
      body: 'Add shortcut for theme quick switch.',
      category: 'feature',
      includeDiagnostics: false,
      dryRun: false,
    },
  }, {
    ghExe: 'C:\\Program Files\\GitHub CLI\\gh.exe',
    existsSyncFn: () => true,
    execFileSyncFn: (_exe, args) => {
      if (args[0] === '--version') return 'gh version 2.103.3\n';
      if (args[0] === 'auth') return 'Logged in to github.com account contributor1 (keyring)\n';
      if (args[0] === 'issue' && args[1] === 'create') {
        capturedArgs = args;
        return 'https://github.com/cyanwell/dsh-agent-soul/issues/42\n';
      }
      throw new Error('unexpected');
    },
  });
  assert.equal(created.status, 200);
  assert.equal(created.body.mode, 'gh-cli');
  assert.equal(created.body.issueUrl, 'https://github.com/cyanwell/dsh-agent-soul/issues/42');
  assert.deepEqual(capturedArgs.slice(0, 4), ['issue', 'create', '--repo', 'cyanwell/dsh-agent-soul']);

  // 3) gh 未安装时优雅降级为 web-fallback
  const fallback = await callHandler(handleGithubCollabApi, {
    method: 'POST',
    url: '/api/github/issue',
    body: {
      title: 'Question about themes',
      body: 'How to share my theme?',
      category: 'question',
      includeDiagnostics: false,
      dryRun: false,
    },
  }, {
    existsSyncFn: () => false,
    execFileSyncFn: () => { throw new Error('ENOENT'); },
  });
  assert.equal(fallback.status, 200);
  assert.equal(fallback.body.mode, 'web-fallback');
  assert.ok(fallback.body.prefillUrl.includes('github.com/cyanwell/dsh-agent-soul/issues/new'));
});

test('GitHub Collab: POST /api/github/theme-pr WCAG / 2MB / 隐私三重门禁与 dryRun/降级', async () => {
  const tmpData = fs.mkdtempSync(path.join(os.tmpdir(), 'as-theme-pr-test-'));
  try {
    // 1) 低对比度主题 -> WCAG 门禁拦截
    const badWcagDir = path.join(tmpData, 'themes', 'bad-contrast-theme');
    fs.mkdirSync(badWcagDir, { recursive: true });
    fs.writeFileSync(path.join(badWcagDir, 'manifest.json'), JSON.stringify(makeValidThemeManifest('bad-contrast-theme', {
      tokens: {
        surface: { canvas: '#111111', card: '#181818' },
        text: { primary: '#222222', secondary: '#252525' },
        accent: { primary: '#202020' },
      },
    }), null, 2));

    const rBadWcag = await callHandler(handleGithubCollabApi, {
      method: 'POST',
      url: '/api/github/theme-pr',
      body: { themeId: 'bad-contrast-theme', dryRun: true },
    }, { dataDir: tmpData });
    assert.equal(rBadWcag.status, 400);
    assert.equal(rBadWcag.body.code, 'THEME_PR_GATE_FAILED');
    assert.equal(rBadWcag.body.checks.wcag.pass, false);

    // 2) 超过 2MB 主题 -> 体积门禁拦截
    const bigDir = path.join(tmpData, 'themes', 'oversized-theme');
    fs.mkdirSync(bigDir, { recursive: true });
    fs.writeFileSync(path.join(bigDir, 'manifest.json'), JSON.stringify(makeValidThemeManifest('oversized-theme'), null, 2));
    fs.writeFileSync(path.join(bigDir, 'backdrop.png'), Buffer.alloc(2 * 1024 * 1024 + 4096, 1));

    const rBig = await callHandler(handleGithubCollabApi, {
      method: 'POST',
      url: '/api/github/theme-pr',
      body: { themeId: 'oversized-theme', dryRun: true },
    }, { dataDir: tmpData });
    assert.equal(rBig.status, 400);
    assert.equal(rBig.body.checks.size.pass, false);

    // 3) 含本机私密路径的主题 -> 隐私门禁拦截
    const leakDir = path.join(tmpData, 'themes', 'privacy-leak-theme');
    fs.mkdirSync(leakDir, { recursive: true });
    fs.writeFileSync(path.join(leakDir, 'manifest.json'), JSON.stringify(makeValidThemeManifest('privacy-leak-theme', {
      description: 'Exported from C:\\' + 'Users\\' + 'charlie_secret\\theme.json',
    }), null, 2));

    const rLeak = await callHandler(handleGithubCollabApi, {
      method: 'POST',
      url: '/api/github/theme-pr',
      body: { themeId: 'privacy-leak-theme', dryRun: true },
    }, { dataDir: tmpData });
    assert.equal(rLeak.status, 400);
    assert.equal(rLeak.body.checks.privacy.pass, false);

    // 4) 合规主题：dryRun 通过 + 未装 gh 时优雅降级 web-fallback
    const goodDir = path.join(tmpData, 'themes', 'aurora-mint-community');
    fs.mkdirSync(goodDir, { recursive: true });
    fs.writeFileSync(path.join(goodDir, 'manifest.json'), JSON.stringify(makeValidThemeManifest('aurora-mint-community', {
      backdrop: { mode: 'image', image: 'backdrop.png', opacity: 0.35 },
    }), null, 2));
    fs.writeFileSync(path.join(goodDir, 'backdrop.png'), MINIMAL_PNG_BUF);

    const rDry = await callHandler(handleGithubCollabApi, {
      method: 'POST',
      url: '/api/github/theme-pr',
      body: { themeId: 'aurora-mint-community', dryRun: true },
    }, { dataDir: tmpData });
    assert.equal(rDry.status, 200);
    assert.equal(rDry.body.ok, true);
    assert.equal(rDry.body.checks.wcag.pass, true);
    assert.equal(rDry.body.checks.size.pass, true);
    assert.equal(rDry.body.checks.privacy.pass, true);

    const rFallback = await callHandler(handleGithubCollabApi, {
      method: 'POST',
      url: '/api/github/theme-pr',
      body: { themeId: 'aurora-mint-community', dryRun: false },
    }, {
      dataDir: tmpData,
      existsSyncFn: () => false,
      execFileSyncFn: () => { throw new Error('no gh'); },
    });
    assert.equal(rFallback.status, 200);
    assert.equal(rFallback.body.mode, 'web-fallback');
    assert.ok(rFallback.body.soulthemeHint.includes('.soultheme'));

    // 5) 未先保存到本地主题库时，支持请求体直接传 manifest（桌面端一键提 PR 场景）
    const inlineManifest = makeValidThemeManifest('inline-glass-breeze');
    const rInlineDry = await callHandler(handleGithubCollabApi, {
      method: 'POST',
      url: '/api/github/theme-pr',
      body: { manifest: inlineManifest, dryRun: true },
    }, { dataDir: tmpData });
    assert.equal(rInlineDry.status, 200);
    assert.equal(rInlineDry.body.ok, true);
    assert.equal(rInlineDry.body.themeId, 'inline-glass-breeze');
    assert.equal(rInlineDry.body.checks.wcag.pass, true);
    assert.equal(rInlineDry.body.checks.privacy.pass, true);

    const rInlineFallback = await callHandler(handleGithubCollabApi, {
      method: 'POST',
      url: '/api/github/theme-pr',
      body: { manifest: inlineManifest, dryRun: false },
    }, {
      dataDir: tmpData,
      existsSyncFn: () => false,
      execFileSyncFn: () => { throw new Error('no gh'); },
    });
    assert.equal(rInlineFallback.status, 200);
    assert.equal(rInlineFallback.body.mode, 'web-fallback');
    assert.equal(rInlineFallback.body.themeId, 'inline-glass-breeze');

    // 6) inline manifest 同样走 WCAG + 隐私 + 内置重名拦截
    const rInlineDup = await callHandler(handleGithubCollabApi, {
      method: 'POST',
      url: '/api/github/theme-pr',
      body: { manifest: makeValidThemeManifest('p3r-gemini'), dryRun: true },
    }, { dataDir: tmpData });
    assert.equal(rInlineDup.status, 400);
    assert.equal(rInlineDup.body.code, 'THEME_PR_GATE_FAILED');

    // 7) 既未保存到本地又未传 manifest -> 404 且给出清晰中文引导
    const rMissing = await callHandler(handleGithubCollabApi, {
      method: 'POST',
      url: '/api/github/theme-pr',
      body: { themeId: 'unsaved-theme-id', dryRun: true },
    }, { dataDir: tmpData });
    assert.equal(rMissing.status, 404);
    assert.equal(rMissing.body.code, 'THEME_NOT_FOUND');
    assert.ok(String(rMissing.body.message || '').includes('保存到本地主题库'));
  } finally {
    fs.rmSync(tmpData, { recursive: true, force: true });
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 二、在线社区主题商店测试（清单拉取/降级、SSRF 防护、安装/卸载、Zip Slip 防护）
// ═══════════════════════════════════════════════════════════════════════════

test('Theme Store: 路由导出与 SSRF 域名白名单硬拦截', () => {
  assert.ok(THEME_STORE_READ_ROUTES.includes('/api/themes/store'));
  assert.ok(Object.prototype.hasOwnProperty.call(THEME_STORE_WRITE_ROUTES, 'POST /api/themes/store/install'));
  assert.ok(isThemeStorePath('/api/themes/store'));
  assert.ok(isThemeStorePath('/api/themes/store/external-asset'));

  // 合法白名单域名
  assert.equal(isAllowedThemeStoreUrl('https://raw.githubusercontent.com/cyanwell/dsh-agent-soul/v4main/themes/registry.json'), true);
  assert.equal(isAllowedThemeStoreUrl('https://github.com/cyanwell/dsh-agent-soul/releases/download/v2.6.0/pack.zip'), true);
  assert.equal(isAllowedThemeStoreUrl('https://objects.githubusercontent.com/github-production-release-asset/123'), true);

  // 非法/SSRF 攻击 URL
  assert.equal(isAllowedThemeStoreUrl('http://raw.githubusercontent.com/a/b'), false);
  assert.equal(isAllowedThemeStoreUrl('https://127.0.0.1/themes/registry.json'), false);
  assert.equal(isAllowedThemeStoreUrl('https://169.254.169.254/latest/meta-data/'), false);
  assert.equal(isAllowedThemeStoreUrl('https://evil.example.com/manifest.json'), false);
  assert.equal(isAllowedThemeStoreUrl('https://raw.githubusercontent.com@evil.example.com/x'), false);
  assert.equal(isAllowedThemeStoreUrl('file:///etc/passwd'), false);
});

test('Theme Store: GET /api/themes/store 远端拉取、缓存命中、离线双级降级', async () => {
  const tmpData = fs.mkdtempSync(path.join(os.tmpdir(), 'as-store-list-'));
  try {
    let fetchCalls = 0;
    const remoteRegistry = {
      schema: 'agentsoul.theme-registry/v1',
      count: 2,
      themes: [
        { id: 'abyssal-biolume', name: '深海鲸歌', official: true, colorScheme: 'dark' },
        { id: 'p3r-reload', name: '午夜电青', official: false, colorScheme: 'dark' },
      ],
    };

    // 1) 首次拉取命中远端并写缓存
    const r1 = await callHandler(handleThemeStoreApi, {
      method: 'GET',
      url: '/api/themes/store',
    }, {
      dataDir: tmpData,
      repoRoot: REPO_ROOT,
      fetchFn: async () => {
        fetchCalls += 1;
        return makeMockFetchResponse({ status: 200, body: remoteRegistry });
      },
    });
    assert.equal(r1.status, 200);
    assert.equal(r1.body.source, 'remote');
    assert.equal(fetchCalls, 1);
    const p3r = r1.body.themes.find((t) => t.id === 'p3r-reload');
    assert.ok(p3r);
    assert.equal(p3r.hasExternalAssets, true, '应从仓库 manifest 识别 p3r-reload 外置 4K 资源');
    assert.ok(fs.existsSync(path.join(tmpData, 'themes-store-cache.json')));

    // 2) TTL 内再次请求直接命中缓存（不再发网络请求）
    const r2 = await callHandler(handleThemeStoreApi, {
      method: 'GET',
      url: '/api/themes/store',
    }, {
      dataDir: tmpData,
      repoRoot: REPO_ROOT,
      fetchFn: async () => {
        fetchCalls += 1;
        throw new Error('should not hit network within TTL');
      },
    });
    assert.equal(r2.status, 200);
    assert.equal(r2.body.source, 'cache');
    assert.equal(fetchCalls, 1);

    // 3) 强制 ?fresh=1 且断网 -> 优雅回退缓存（cache-fallback）
    const r3 = await callHandler(handleThemeStoreApi, {
      method: 'GET',
      url: '/api/themes/store?fresh=1',
    }, {
      dataDir: tmpData,
      repoRoot: REPO_ROOT,
      fetchFn: async () => { throw new Error('ECONNREFUSED'); },
    });
    assert.equal(r3.status, 200);
    assert.equal(r3.body.source, 'cache-fallback');
    assert.equal(r3.body.stale, true);

    // 4) 删除缓存且断网 -> 优雅回退本地内置 themes/registry.json（local-fallback）
    fs.rmSync(path.join(tmpData, 'themes-store-cache.json'));
    const r4 = await callHandler(handleThemeStoreApi, {
      method: 'GET',
      url: '/api/themes/store',
    }, {
      dataDir: tmpData,
      repoRoot: REPO_ROOT,
      fetchFn: async () => { throw new Error('ENETUNREACH'); },
    });
    assert.equal(r4.status, 200);
    assert.equal(r4.body.source, 'local-fallback');
    assert.ok(r4.body.count >= 11);
  } finally {
    fs.rmSync(tmpData, { recursive: true, force: true });
  }
});

test('Theme Store: 安装（含 SSRF/302 重定向/WCAG 拦截）与卸载自动回退闭环', async () => {
  const tmpData = fs.mkdtempSync(path.join(os.tmpdir(), 'as-store-install-'));
  try {
    // 1) 非白名单域名 SSRF 直接被拦截
    const rSsrf = await callHandler(handleThemeStoreApi, {
      method: 'POST',
      url: '/api/themes/store/install',
      body: {
        id: 'evil-ssrf-theme',
        manifestUrl: 'https://evil.attacker.invalid/manifest.json',
      },
    }, { dataDir: tmpData });
    assert.equal(rSsrf.status, 400);
    assert.equal(rSsrf.body.code, 'DISALLOWED_URL');

    // 2) 白名单域名 302 重定向到内网元数据地址 -> 二跳拦截
    const rRedirectSsrf = await callHandler(handleThemeStoreApi, {
      method: 'POST',
      url: '/api/themes/store/install',
      body: {
        id: 'redirect-ssrf-theme',
        manifestUrl: 'https://github.com/cyanwell/dsh-agent-soul/raw/v4main/themes/x/manifest.json',
      },
    }, {
      dataDir: tmpData,
      fetchFn: async () => makeMockFetchResponse({
        status: 302,
        headers: { Location: 'https://169.254.169.254/latest/meta-data/' },
      }),
    });
    assert.equal(rRedirectSsrf.status, 400);
    assert.equal(rRedirectSsrf.body.code, 'DISALLOWED_URL');

    // 3) 合法白名单主题安装 + 激活
    const communityId = 'cyber-jade-community';
    const goodManifest = makeValidThemeManifest(communityId, {
      backdrop: { mode: 'image', image: 'backdrop.png', opacity: 0.4 },
    });
    const rInstall = await callHandler(handleThemeStoreApi, {
      method: 'POST',
      url: '/api/themes/store/install',
      body: {
        id: communityId,
        manifestUrl: `https://raw.githubusercontent.com/cyanwell/dsh-agent-soul/v4main/themes/${communityId}/manifest.json`,
        activate: true,
      },
    }, {
      dataDir: tmpData,
      repoRoot: REPO_ROOT,
      fetchFn: async (u) => {
        if (String(u).endsWith('/manifest.json')) {
          return makeMockFetchResponse({ status: 200, body: goodManifest });
        }
        if (String(u).endsWith('/backdrop.png')) {
          return makeMockFetchResponse({ status: 200, body: MINIMAL_PNG_BUF });
        }
        return makeMockFetchResponse({ status: 404 });
      },
    });
    assert.equal(rInstall.status, 200);
    assert.equal(rInstall.body.ok, true);
    assert.equal(rInstall.body.id, communityId);
    assert.ok(fs.existsSync(path.join(tmpData, 'themes', communityId, 'manifest.json')));
    assert.ok(fs.existsSync(path.join(tmpData, 'themes', communityId, 'backdrop.png')));
    assert.equal(readThemeState(tmpData).activeThemeId, communityId);

    // 4) 拒绝卸载内置官方主题
    const rDelOfficial = await callHandler(handleThemeStoreApi, {
      method: 'POST',
      url: '/api/themes/store/uninstall',
      body: { id: 'abyssal-biolume' },
    }, { dataDir: tmpData, repoRoot: REPO_ROOT });
    assert.equal(rDelOfficial.status, 403);
    assert.equal(rDelOfficial.body.code, 'BUILTIN_THEME_IMMUTABLE');

    // 5) 卸载正在使用的社区主题 -> 自动回退 abyssal-biolume
    const rUninstall = await callHandler(handleThemeStoreApi, {
      method: 'POST',
      url: '/api/themes/store/uninstall',
      body: { id: communityId },
    }, { dataDir: tmpData, repoRoot: REPO_ROOT });
    assert.equal(rUninstall.status, 200);
    assert.equal(rUninstall.body.ok, true);
    assert.equal(rUninstall.body.revertedToDefault, true);
    assert.equal(rUninstall.body.activeThemeId, DEFAULT_THEME_ID);
    assert.equal(fs.existsSync(path.join(tmpData, 'themes', communityId)), false);
    assert.equal(readThemeState(tmpData).activeThemeId, DEFAULT_THEME_ID);
  } finally {
    fs.rmSync(tmpData, { recursive: true, force: true });
  }
});

test('Theme Store: POST /api/themes/store/external-asset SHA-256 校验与 Zip Slip 防护', async () => {
  const tmpData = fs.mkdtempSync(path.join(os.tmpdir(), 'as-ext-asset-'));
  const tmpWallpapers = path.join(tmpData, 'wallpapers');
  try {
    const goodZip = buildTestZip([
      { name: '01-hero.png', data: MINIMAL_PNG_BUF, deflate: true },
      { name: '4k/02-night.png', data: MINIMAL_PNG_BUF, deflate: false },
    ]);
    const goodSha = crypto.createHash('sha256').update(goodZip).digest('hex');

    const evilZip = buildTestZip([
      { name: '../../escaped-pwn.txt', data: 'should never be written' },
    ]);
    const evilSha = crypto.createHash('sha256').update(evilZip).digest('hex');

    const themeId = 'ext-pack-theme';
    const themeDir = path.join(tmpData, 'themes', themeId);
    fs.mkdirSync(themeDir, { recursive: true });
    fs.writeFileSync(path.join(themeDir, 'manifest.json'), JSON.stringify(makeValidThemeManifest(themeId, {
      externalAssets: {
        goodPack: {
          filename: 'good-wallpapers.zip',
          url: 'https://github.com/cyanwell/dsh-agent-soul/releases/download/v2.6.0/good-wallpapers.zip',
          sha256: goodSha,
        },
        badHashPack: {
          filename: 'tampered.zip',
          url: 'https://github.com/cyanwell/dsh-agent-soul/releases/download/v2.6.0/tampered.zip',
          sha256: '0'.repeat(64),
        },
        zipSlipPack: {
          filename: 'evil-slip.zip',
          url: 'https://github.com/cyanwell/dsh-agent-soul/releases/download/v2.6.0/evil-slip.zip',
          sha256: evilSha,
        },
      },
    }), null, 2));

    const mockFetch = async (u) => {
      const s = String(u);
      if (s.endsWith('good-wallpapers.zip')) return makeMockFetchResponse({ status: 200, body: goodZip });
      if (s.endsWith('tampered.zip')) return makeMockFetchResponse({ status: 200, body: goodZip });
      if (s.endsWith('evil-slip.zip')) return makeMockFetchResponse({ status: 200, body: evilZip });
      return makeMockFetchResponse({ status: 404 });
    };

    // 1) 正常 ZIP + 匹配 SHA-256 -> 安全解压成功
    const rOk = await callHandler(handleThemeStoreApi, {
      method: 'POST',
      url: '/api/themes/store/external-asset',
      body: { themeId, assetKey: 'goodPack' },
    }, { dataDir: tmpData, wallpapersRoot: tmpWallpapers, fetchFn: mockFetch });
    assert.equal(rOk.status, 200);
    assert.equal(rOk.body.ok, true);
    assert.equal(rOk.body.sha256Verified, true);
    assert.equal(rOk.body.extractedCount, 2);
    assert.ok(fs.existsSync(path.join(tmpWallpapers, themeId, '01-hero.png')));
    assert.ok(fs.existsSync(path.join(tmpWallpapers, themeId, '4k', '02-night.png')));

    // 2) SHA-256 不匹配 -> 400 SHA256_MISMATCH
    const rBadHash = await callHandler(handleThemeStoreApi, {
      method: 'POST',
      url: '/api/themes/store/external-asset',
      body: { themeId, assetKey: 'badHashPack' },
    }, { dataDir: tmpData, wallpapersRoot: tmpWallpapers, fetchFn: mockFetch });
    assert.equal(rBadHash.status, 400);
    assert.equal(rBadHash.body.code, 'SHA256_MISMATCH');

    // 3) Zip Slip 攻击包 -> 400 ZIP_SLIP_BLOCKED 且目标外零逃逸文件
    const rSlip = await callHandler(handleThemeStoreApi, {
      method: 'POST',
      url: '/api/themes/store/external-asset',
      body: { themeId, assetKey: 'zipSlipPack' },
    }, { dataDir: tmpData, wallpapersRoot: tmpWallpapers, fetchFn: mockFetch });
    assert.equal(rSlip.status, 400);
    assert.equal(rSlip.body.code, 'ZIP_SLIP_BLOCKED');
    assert.equal(fs.existsSync(path.join(tmpData, 'escaped-pwn.txt')), false);

    // 4) 直接测 extractZipSafely 对反斜杠穿越与 symlink 条目的拦截
    const backslashSlip = buildTestZip([{ name: '..\\..\\escape-win.txt', data: 'nope' }]);
    assert.throws(
      () => extractZipSafely(backslashSlip, path.join(tmpWallpapers, 'bs-test')),
      (err) => err && err.code === 'ZIP_SLIP_BLOCKED',
    );
    const symlinkZip = buildTestZip([{ name: 'link-to-secret', data: '/etc/passwd', symlink: true }]);
    assert.throws(
      () => extractZipSafely(symlinkZip, path.join(tmpWallpapers, 'sym-test')),
      (err) => err && err.code === 'ZIP_SLIP_BLOCKED',
    );
  } finally {
    fs.rmSync(tmpData, { recursive: true, force: true });
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 三、前端美学自动质检门禁（tools/ui-design-gate.mjs）测试
// ═══════════════════════════════════════════════════════════════════════════

test('UI Design Gate: 当前真实仓库跑通且退出码为 0', () => {
  const out = execFileSync(process.execPath, [path.join(REPO_ROOT, 'tools', 'ui-design-gate.mjs'), '--json'], {
    encoding: 'utf8',
    windowsHide: true,
  });
  const report = JSON.parse(out);
  assert.equal(report.ok, true);
  assert.equal(report.failCount, 0);
  assert.equal(report.checks.noExternalCdn.pass, true);
  assert.equal(report.checks.noFilterInvert.pass, true);
  assert.equal(report.checks.nativeMinFont11px.pass, true);
  assert.equal(report.checks.themesBudgetAndRegistry.pass, true);
  assert.ok(report.stats.webFilesScanned > 0);
  assert.ok(report.stats.themesScanned >= 11);
});

test('UI Design Gate: 反例夹具精准拦截 CDN / filter:invert / <11px 蚂蚁字 / >2MB 主题 / registry 漂移', () => {
  const tmpRepo = fs.mkdtempSync(path.join(os.tmpdir(), 'as-ui-gate-neg-'));
  try {
    fs.mkdirSync(path.join(tmpRepo, 'src', 'web'), { recursive: true });
    fs.mkdirSync(path.join(tmpRepo, 'native', 'agent-soul-desktop', 'src'), { recursive: true });
    fs.mkdirSync(path.join(tmpRepo, 'themes', 'oversize-bad'), { recursive: true });

    // 1) 外链 CDN + filter: invert(
    fs.writeFileSync(path.join(tmpRepo, 'src', 'web', 'bad.html'), [
      '<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Inter">',
      '<script src="https://cdn.jsdelivr.net/npm/vue@3"></script>',
      '<style>html.dark { filter: invert(100%) hue-rotate(180deg); }</style>',
    ].join('\n'));

    // 2) Native < 11.0px 蚂蚁字
    fs.writeFileSync(
      path.join(tmpRepo, 'native', 'agent-soul-desktop', 'src', 'tiny.rs'),
      'let f = FontId::proportional(9.5);\nlet m = FontId::monospace(10.0);\n',
    );

    // 3) 主题体积 > 2MB 且未登记进 registry.json
    fs.writeFileSync(
      path.join(tmpRepo, 'themes', 'oversize-bad', 'manifest.json'),
      JSON.stringify(makeValidThemeManifest('oversize-bad'), null, 2),
    );
    fs.writeFileSync(
      path.join(tmpRepo, 'themes', 'oversize-bad', 'huge.png'),
      Buffer.alloc(2 * 1024 * 1024 + 1024, 0),
    );
    fs.writeFileSync(
      path.join(tmpRepo, 'themes', 'registry.json'),
      JSON.stringify({ schema: 'agentsoul.theme-registry/v1', count: 0, themes: [] }, null, 2),
    );

    const report = runUiDesignGate({ rootDir: tmpRepo });
    assert.equal(report.ok, false);
    assert.equal(report.checks.noExternalCdn.pass, false);
    assert.equal(report.checks.noFilterInvert.pass, false);
    assert.equal(report.checks.nativeMinFont11px.pass, false);
    assert.equal(report.checks.themesBudgetAndRegistry.pass, false);

    // CLI 退出码必须为 1
    let exitCode = 0;
    try {
      execFileSync(process.execPath, [path.join(REPO_ROOT, 'tools', 'ui-design-gate.mjs'), '--root', tmpRepo], {
        encoding: 'utf8',
        stdio: 'pipe',
        windowsHide: true,
      });
    } catch (e) {
      exitCode = e.status;
    }
    assert.equal(exitCode, 1);
  } finally {
    fs.rmSync(tmpRepo, { recursive: true, force: true });
  }
});

test('GitHub Collab: POST /api/github/install-hint 与 POST /api/github/auth-login（安全 OAuth 唤起）', async () => {
  const hintRes = await callHandler(handleGithubCollabApi, {
    method: 'POST',
    url: '/api/github/install-hint',
    body: {},
  }, {
    existsSyncFn: () => false,
    execFileSyncFn: () => { throw new Error('ENOENT'); },
  });
  assert.equal(hintRes.status, 200);
  assert.equal(hintRes.body.installCommand, 'winget install --id GitHub.cli -e');

  let spawnCall = null;
  const authRes = await callHandler(handleGithubCollabApi, {
    method: 'POST',
    url: '/api/github/auth-login',
    body: { launch: true },
  }, {
    ghExe: 'C:\\Program Files\\GitHub CLI\\gh.exe',
    existsSyncFn: () => true,
    execFileSyncFn: (_exe, args) => {
      if (args[0] === '--version') return 'gh version 2.103.3\n';
      const err = new Error('not logged in');
      err.stderr = 'You are not logged into any GitHub hosts.';
      throw err;
    },
    spawnFn: (exe, args, opts) => {
      spawnCall = { exe, args, opts };
      return { unref() {} };
    },
  });
  assert.equal(authRes.status, 200);
  assert.equal(authRes.body.launched, true);
  assert.equal(authRes.body.mode, 'oauth-web');
  assert.ok(spawnCall);
  assert.equal(spawnCall.opts.shell, false);
  assert.deepEqual(spawnCall.args, ['auth', 'login', '--web', '--hostname', 'github.com', '--git-protocol', 'https']);
});

test('Sanitizer: sanitizeCollaboratorText 幂等且二次复检零残留', () => {
  const fakePosix = '/' + 'Users/' + 'devperson/work';
  const sample = 'token=' + ['gho', '1234567890abcdefghij1234567890'].join('_') + ' home=' + fakePosix;
  const r = sanitizeCollaboratorText(sample);
  assert.equal(r.verifiedClean, true);
  assert.ok(r.blockedSecretsCount >= 1);
  assert.ok(!r.text.includes('devperson'));
  assert.ok(!r.text.includes('1234567890abcdefghij'));
});
