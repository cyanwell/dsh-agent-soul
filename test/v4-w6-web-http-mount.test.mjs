// test/v4-w6-web-http-mount.test.mjs
// AgentSoul v4 Wave 6.5 — Web & HTTP 挂载集成测试
// 覆盖：server.mjs 路由挂载、fail-closed 鉴权、只读门禁、静态模块分发、settings.html / echo.html 挂载及 write-manifest 全量契约

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { fileURLToPath } from 'node:url';

import { createServer } from '../src/web/server.mjs';
import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import {
  CODING_READ_ROUTES,
  CODING_WRITE_ROUTES,
} from '../src/harness/coding-http.mjs';
import {
  DEV_ACCOUNT_READ_ROUTES,
  DEV_ACCOUNT_WRITE_ROUTES,
  createDevAccountService,
  createMemorySecretStore,
} from '../src/web/dev-account-http.mjs';
import {
  HTTP_GET_READ_ROUTES,
  classifyHttp,
} from '../src/security/write-manifest.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function makeTmpDir(prefix = 'as-w6-mount-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

function httpReq(port, method, reqPath, body = null, token = '') {
  return new Promise((resolve, reject) => {
    const payload = body !== null && body !== undefined
      ? (typeof body === 'string' ? body : JSON.stringify(body))
      : null;
    const headers = {
      Host: `127.0.0.1:${port}`,
    };
    if (token) headers['X-Soul-Token'] = token;
    if (payload !== null) {
      headers['Content-Type'] = 'application/json; charset=utf-8';
      headers['Content-Length'] = Buffer.byteLength(payload);
    }
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      method,
      path: reqPath,
      headers,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { /* non-json */ }
        resolve({
          status: res.statusCode,
          headers: res.headers,
          text,
          json,
        });
      });
    });
    req.on('error', reject);
    if (payload !== null) req.write(payload);
    req.end();
  });
}

function createMockCloudClient() {
  return {
    async startDeviceAuth({ client }) {
      return {
        ok: true,
        status: 200,
        data: {
          device_code: 'internal-secret-device-code-never-expose',
          user_code: 'W6MNT-9042',
          verification_uri: 'https://agentsoul.ink/device',
          verification_uri_complete: 'https://agentsoul.ink/device?user_code=W6MNT-9042',
          expires_in: 600,
          interval: 5,
          client,
        },
      };
    },
    async pollDeviceAuth() {
      return { ok: false, status: 400, data: { error: 'authorization_pending' } };
    },
    async refreshSession() {
      return { ok: false, status: 401, data: { error: 'invalid_grant' } };
    },
    async logout() {
      return { ok: true, status: 200, data: { ok: true } };
    },
    async getMe() {
      return { ok: false, status: 401, data: { error: 'unauthorized' } };
    },
    async listSubmissions() {
      return { ok: true, status: 200, data: { submissions: [] } };
    },
  };
}

async function bootTestServer({ devAccountService = null } = {}) {
  const homeDir = makeTmpDir('as-w6-http-');
  const dataDir = path.join(homeDir, 'data');
  fs.mkdirSync(dataDir, { recursive: true });

  const store = new SessionStore(dataDir);
  const config = structuredClone(DEFAULTS);
  config.dataDir = dataDir;
  config.quiet = true;
  config.port = 0;
  config.repoRoot = REPO_ROOT;

  const llm = new LlmClient(config.llm);
  const tools = new ToolRegistry();
  const loop = { llm, async turn() { return { text: 'ok', steps: 1 }; } };

  const srv = createServer({
    store,
    loop,
    tools,
    config,
    llm,
    devAccountService,
  });

  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const port = srv.address().port;
  const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();

  return {
    srv,
    port,
    token,
    homeDir,
    async close() {
      await new Promise((resolve) => srv.close(resolve));
      rmDir(homeDir);
    },
  };
}

// ============================================================================
// 1. write-manifest.mjs 覆盖全部 Coding 与 DevAccount 读/写路由
// ============================================================================

test('1. write-manifest.mjs 完整覆盖 CODING_WRITE_ROUTES、DEV_ACCOUNT_WRITE_ROUTES 与全部只读路由', () => {
  for (const routeKey of Object.keys(CODING_WRITE_ROUTES)) {
    const [method, rawPath] = routeKey.split(' ');
    const concretePath = rawPath.replace(':id', 'sample-id-1');
    const verdict = classifyHttp(method, concretePath);
    assert.equal(verdict.verdict, 'write', `Coding 写路由未登记为 write: ${routeKey}`);
  }

  for (const routeKey of Object.keys(DEV_ACCOUNT_WRITE_ROUTES)) {
    const [method, rawPath] = routeKey.split(' ');
    const verdict = classifyHttp(method, rawPath);
    assert.equal(verdict.verdict, 'write', `DevAccount 写路由未登记为 write: ${routeKey}`);
  }

  for (const readPath of [...CODING_READ_ROUTES, ...DEV_ACCOUNT_READ_ROUTES]) {
    assert.ok(HTTP_GET_READ_ROUTES.includes(readPath), `只读路由未登记到 HTTP_GET_READ_ROUTES: ${readPath}`);
    assert.equal(classifyHttp('GET', readPath).verdict, 'read', `GET ${readPath} 应判定为 read`);
  }
});

// ============================================================================
// 2. Real loopback HTTP Server: /api/coding/* GET/PUT 鉴权 + 只读门禁 + 正常读写
// ============================================================================

test('2. Loopback HTTP Server: /api/coding/config 读/写、fail-closed 鉴权与只读门禁', async () => {
  const prevRo = process.env.AGENT_SOUL_READONLY;
  delete process.env.AGENT_SOUL_READONLY;
  const app = await bootTestServer();

  try {
    // GET /api/coding/config 无需 token 返回默认配置
    const rGet = await httpReq(app.port, 'GET', '/api/coding/config');
    assert.equal(rGet.status, 200);
    assert.equal(rGet.json.ok, true);
    assert.equal(rGet.json.config.revision, 1);
    assert.equal(rGet.json.config.review.autoReview, true);

    // GET /api/coding/git/status & /api/coding/hooks 均开箱可达
    const rGit = await httpReq(app.port, 'GET', '/api/coding/git/status');
    assert.equal(rGit.status, 200);
    assert.equal(rGit.json.ok, true);
    assert.equal(typeof rGit.json.branch, 'string');

    const rHooks = await httpReq(app.port, 'GET', '/api/coding/hooks');
    assert.equal(rHooks.status, 200);
    assert.equal(rHooks.json.ok, true);
    assert.ok(Array.isArray(rHooks.json.hooks) && rHooks.json.hooks.length >= 1);

    // PUT /api/coding/config 无 token -> 401 fail-closed
    const rNoAuth = await httpReq(app.port, 'PUT', '/api/coding/config', {
      expectedRevision: 1,
      review: { reviewUntilClean: true },
    });
    assert.equal(rNoAuth.status, 401);
    assert.equal(rNoAuth.json.code, 'UNAUTHORIZED');

    // PUT /api/coding/config 错 token -> 401
    const rBadAuth = await httpReq(app.port, 'PUT', '/api/coding/config', {
      expectedRevision: 1,
      review: { reviewUntilClean: true },
    }, 'wrong-token-value');
    assert.equal(rBadAuth.status, 401);

    // PUT /api/coding/config 带合法 token -> 200 乐观锁递增
    const rPutOk = await httpReq(app.port, 'PUT', '/api/coding/config', {
      expectedRevision: 1,
      preferences: { maxConcurrentSubtasks: 6 },
      review: { reviewUntilClean: true, maxFixRounds: 7 },
    }, app.token);
    assert.equal(rPutOk.status, 200);
    assert.equal(rPutOk.json.ok, true);
    assert.equal(rPutOk.json.config.revision, 2);
    assert.equal(rPutOk.json.config.preferences.maxConcurrentSubtasks, 6);
    assert.equal(rPutOk.json.config.review.reviewUntilClean, true);

    // 读回确认状态已持久化到控制器
    const rGetAfter = await httpReq(app.port, 'GET', '/api/coding/config');
    assert.equal(rGetAfter.status, 200);
    assert.equal(rGetAfter.json.config.revision, 2);
    assert.equal(rGetAfter.json.config.review.maxFixRounds, 7);

    // 开启只读模式：PUT 即使带合法 token 也必须 403 SOUL_READONLY
    process.env.AGENT_SOUL_READONLY = '1';
    const rPutRo = await httpReq(app.port, 'PUT', '/api/coding/config', {
      expectedRevision: 2,
      review: { autoReview: false },
    }, app.token);
    assert.equal(rPutRo.status, 403);
    assert.equal(rPutRo.json.code, 'SOUL_READONLY');

    // 只读模式下 GET 仍正常 200
    const rGetRo = await httpReq(app.port, 'GET', '/api/coding/config');
    assert.equal(rGetRo.status, 200);
    assert.equal(rGetRo.json.config.review.autoReview, true);
  } finally {
    if (prevRo === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevRo;
    await app.close();
  }
});

// ============================================================================
// 3. Real loopback HTTP Server: /api/dev-account/* 路由可达、fail-closed 鉴权与只读门禁
// ============================================================================

test('3. Loopback HTTP Server: /api/dev-account/status 与 /device/start 鉴权、只读与脱敏回执', async () => {
  const prevRo = process.env.AGENT_SOUL_READONLY;
  delete process.env.AGENT_SOUL_READONLY;

  const mockSvc = createDevAccountService({
    secretStore: createMemorySecretStore(),
    cloudClient: createMockCloudClient(),
  });
  const app = await bootTestServer({ devAccountService: mockSvc });

  try {
    // GET /api/dev-account/status 可达且返回脱敏初始态
    const rStatus = await httpReq(app.port, 'GET', '/api/dev-account/status');
    assert.equal(rStatus.status, 200);
    assert.equal(rStatus.json.ok, true);
    assert.equal(rStatus.json.authenticated, false);
    assert.equal(rStatus.json.state, 'idle');

    // POST /api/dev-account/device/start 无 token -> 401 fail-closed
    const rNoAuth = await httpReq(app.port, 'POST', '/api/dev-account/device/start', { client: 'webui' });
    assert.equal(rNoAuth.status, 401);
    assert.equal(rNoAuth.json.code, 'UNAUTHORIZED');

    // POST /api/dev-account/device/start 带合法 token -> 200 且绝不泄露 device_code
    const rStart = await httpReq(app.port, 'POST', '/api/dev-account/device/start', { client: 'webui' }, app.token);
    assert.equal(rStart.status, 200);
    assert.equal(rStart.json.ok, true);
    assert.equal(rStart.json.userCode, 'W6MNT-9042');
    assert.equal(rStart.text.includes('internal-secret-device-code-never-expose'), false, 'device_code 绝不可透传给前端');

    // 只读模式拦截 POST /api/dev-account/device/start -> 403 SOUL_READONLY
    process.env.AGENT_SOUL_READONLY = '1';
    const rRo = await httpReq(app.port, 'POST', '/api/dev-account/device/start', { client: 'webui' }, app.token);
    assert.equal(rRo.status, 403);
    assert.equal(rRo.json.code, 'SOUL_READONLY');

    // 只读模式下 GET /api/dev-account/status 仍 200
    const rStatusRo = await httpReq(app.port, 'GET', '/api/dev-account/status');
    assert.equal(rStatusRo.status, 200);
    assert.equal(rStatusRo.json.ok, true);
  } finally {
    if (prevRo === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevRo;
    await app.close();
  }
});

// ============================================================================
// 4. 静态模块与页面挂载验证：/shared/*, /settings, /echo
// ============================================================================

test('4. Loopback HTTP Server: /shared/* 模块分发、settings.html 与 echo.html 挂载完整性', async () => {
  const prevRo = process.env.AGENT_SOUL_READONLY;
  delete process.env.AGENT_SOUL_READONLY;
  const app = await bootTestServer();

  try {
    // 4a. /shared/coding-panel.js 与 /shared/developer-workbench.js 均返回 200 + JS Content-Type
    for (const modPath of ['/shared/coding-panel.js', '/shared/developer-workbench.js']) {
      const rMod = await httpReq(app.port, 'GET', modPath);
      assert.equal(rMod.status, 200, `${modPath} 必须返回 200`);
      assert.match(
        String(rMod.headers['content-type'] || ''),
        /javascript/i,
        `${modPath} 必须返回 JavaScript MIME 类型`,
      );
      assert.ok(rMod.text.length > 500, `${modPath} 内容不应为空`);
    }

    // 4b. /settings 页面：包含 #sec-coding、#sec-developer、保留 #sec-harnesses，并挂载两个模块
    const rSet = await httpReq(app.port, 'GET', '/settings');
    assert.equal(rSet.status, 200);
    assert.match(rSet.text, /href="#sec-coding"/);
    assert.match(rSet.text, /href="#sec-developer"/);
    assert.match(rSet.text, /id="sec-coding"/);
    assert.match(rSet.text, /id="sec-developer"/);
    assert.match(rSet.text, /id="sec-harnesses"/, '必须完整保留 #sec-harnesses 供 Wave 7 使用');
    assert.match(rSet.text, /import\(['"]\/shared\/coding-panel\.js['"]\)/);
    assert.match(rSet.text, /import\(['"]\/shared\/developer-workbench\.js['"]\)/);
    assert.match(rSet.text, /mountCodingPanel\s*\(/);
    assert.match(rSet.text, /mountDeveloperWorkbench\s*\(/);

    // 4c. /echo 页面：包含只读 GeneVault & Isotropy 观测面板与三只读 API 路径，且新增样式零硬编码颜色
    const rEcho = await httpReq(app.port, 'GET', '/echo');
    assert.equal(rEcho.status, 200);
    assert.match(rEcho.text, /id="echoV4Observatory"/);
    assert.match(rEcho.text, /GeneVault\s*&amp;\s*Isotropy\s*Observatory/);
    assert.match(rEcho.text, /\/api\/echo\/vault\/status/);
    assert.match(rEcho.text, /\/api\/echo\/vault\/history/);
    assert.match(rEcho.text, /\/api\/echo\/isotropy\/status/);

    // 静态守卫：校验 echo.html 中新增的 .v4-obs-* 样式段绝无硬编码 hex / rgb / rgba / hsl 颜色字面量
    const echoSrc = fs.readFileSync(path.join(REPO_ROOT, 'src', 'web', 'echo.html'), 'utf8');
    const v4CssStart = echoSrc.indexOf('/* ── ECHO v4.0 只读版本仓与各向同性观测卡片');
    const v4CssEnd = echoSrc.indexOf('</style>', v4CssStart);
    assert.ok(v4CssStart > 0 && v4CssEnd > v4CssStart, '应找到 echo.html 中 v4 观测样式块');
    const v4CssBlock = echoSrc.slice(v4CssStart, v4CssEnd);
    assert.equal(
      /#[0-9a-fA-F]{3,8}\b|\brgba?\s*\(|\bhsla?\s*\(/i.test(v4CssBlock),
      false,
      'echo.html 新增 v4 观测样式块严禁出现任何硬编码颜色字面量',
    );
  } finally {
    if (prevRo === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevRo;
    await app.close();
  }
});
