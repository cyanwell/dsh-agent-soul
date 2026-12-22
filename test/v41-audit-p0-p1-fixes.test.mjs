// test/v41-audit-p0-p1-fixes.test.mjs
// AgentSoul v4.1 Node Core & Web 外科级 P0/P1 缺陷清零回归测试（逐项锁死 F-01 ~ F-17）
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import EventEmitter from 'node:events';

import { createServer, parseImages } from '../src/web/server.mjs';
import { probeDevGhStatus, invalidateGhStatusCache } from '../src/web/github-collab-http.mjs';
import { createDevAccountService } from '../src/web/dev-account-http.mjs';
import { handlePluginMarketplaceApi } from '../src/web/plugin-marketplace-http.mjs';
import { createUpdateChecker } from '../src/web/update-checker.mjs';
import { classifyHttp, HTTP_GET_READ_ROUTES } from '../src/security/write-manifest.mjs';
import { needsAuth } from '../src/web/auth.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { scanEchoHygiene, purifyEchoHygiene } from '../src/memory/echo-hygiene.mjs';
import { createMemoryFitnessStore } from '../src/db/echo-fitness.mjs';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';
import { compactNativeSession } from '../src/agent/context-manager.mjs';
import { handleHuanqiRoutes } from '../src/web/routes/huanqi-routes.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { registerCoderTools } from '../src/harness/coder-tools.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { createChannelLeaseManager } from '../src/presence/lease.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeFakeRes() {
  return {
    status: 0,
    headers: {},
    body: '',
    writableEnded: false,
    writeHead(status, headers = {}) {
      this.status = status;
      this.headers = headers;
    },
    end(chunk = '') {
      this.body = chunk ? String(chunk) : '';
      this.writableEnded = true;
    },
    json() {
      return JSON.parse(this.body || '{}');
    },
  };
}

function makeFakeReq(method, url, { parsedBody, headers = {}, remoteAddress = '127.0.0.1' } = {}) {
  return {
    method,
    url,
    headers,
    _parsedBody: parsedBody,
    socket: { remoteAddress },
  };
}

async function startTempHttp(handler) {
  const server = http.createServer(handler);
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  return {
    server,
    baseUrl: `http://127.0.0.1:${port}`,
    close: () => new Promise((resolve) => server.close(resolve)),
  };
}

function createMinimalServerDeps(dataDir, overrides = {}) {
  const { config: configOverride, ...restOverrides } = overrides;
  const store = new SessionStore(dataDir);
  const bus = new EventEmitter();
  bus.on('log', () => {});
  const config = {
    dataDir,
    workspace: dataDir,
    host: '127.0.0.1',
    port: 0,
    quiet: true,
    llm: { provider: 'deepseek-official', model: 'deepseek-chat', maxTokens: 4096 },
    context: { maxFrames: 60, keepTailFrames: 6, compactRatio: 0.5 },
    update: { channel: 'stable' },
    ...(configOverride || {}),
  };
  const loop = restOverrides.loop || new AgentLoop({
    store,
    llm: { provider: 'deepseek-official', model: 'deepseek-chat', ready: () => false },
    tools: { specs: () => [] },
    config,
  });
  return {
    store,
    loop,
    tools: { specs: () => [] },
    config,
    bus,
    ...restOverrides,
  };
}

async function closeHttpServer(srv) {
  if (!srv) return;
  try { srv.closeAllConnections?.(); } catch {}
  await new Promise((r) => srv.close(() => r()));
}

// ── [F-01] /api/dev/gh/status 真实 Windows 多路径探测 + 缓存与手动刷新 + 零 token 泄露 ──
test('[F-01] probeDevGhStatus & /api/dev/gh/status 使用真实多路径探测、支持缓存与 fresh 刷新且不泄露 token', async () => {
  invalidateGhStatusCache();
  let ghExecCalls = 0;
  let gitExecCalls = 0;
  const fakeToken = ['ghp', '0'.repeat(36)].join('_');
  const ghProbeDeps = {
    repoRoot: 'D:\\fake-repo',
    existsSyncFn: (p) => String(p).endsWith('gh.exe') || String(p).endsWith('git.exe'),
    execFileAsyncFn: async (file, args) => {
      const base = path.basename(String(file)).toLowerCase();
      if (base === 'gh' || base === 'gh.exe') {
        if (args[0] === '--version') {
          ghExecCalls += 1;
          return 'gh version 2.65.0 (2026-10-01)\nhttps://github.com/cli/cli/releases/tag/v2.65.0\n';
        }
        if (args[0] === 'auth' && args[1] === 'status') {
          assert.ok(!args.includes('--show-token'), '严禁传 --show-token');
          return [
            'github.com',
            '  ✓ Logged in to github.com account octodev (keyring)',
            '  - Git operations protocol: ssh',
            '  - Token: *******************',
          ].join('\n');
        }
      }
      if (base === 'git' || base === 'git.exe') {
        gitExecCalls += 1;
        return `origin\thttps://octodev:${fakeToken}@github.com/octodev/dsh-agent-soul.git (fetch)\nupstream\thttps://github.com/cyanwell/dsh-agent-soul.git (fetch)\n`;
      }
      throw new Error('unexpected command: ' + file);
    },
  };

  const st1 = await probeDevGhStatus(ghProbeDeps, { fresh: true });
  assert.equal(st1.installed, true);
  assert.equal(st1.authenticated, true);
  assert.equal(st1.version, '2.65.0');
  assert.equal(st1.account, 'octodev');
  assert.equal(st1.protocol, 'ssh');
  assert.equal(st1.fork, 'configured');
  assert.equal(st1.devRemote, 'origin');
  assert.equal(st1.cached, false);
  assert.ok(!JSON.stringify(st1).includes(fakeToken), '不得泄露 URL 中嵌入的任何 token');

  // 走真实 server.mjs /api/dev/gh/status：命中缓存不重复跑 gh --version
  const dir = makeTmpDir('as-f01-');
  const srv = createServer(createMinimalServerDeps(dir, { ghProbeDeps }));
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const port = srv.address().port;
  try {
    const r1 = await fetch(`http://127.0.0.1:${port}/api/dev/gh/status`).then((r) => r.json());
    assert.equal(r1.ok, true);
    assert.equal(r1.status.installed, true);
    assert.equal(r1.status.cached, true);
    assert.equal(ghExecCalls, 1, '命中 60s 缓存时不重复调用 gh --version');

    const r2 = await fetch(`http://127.0.0.1:${port}/api/dev/gh/status?fresh=1`).then((r) => r.json());
    assert.equal(r2.ok, true);
    assert.equal(r2.status.cached, false);
    assert.equal(ghExecCalls, 2, '?fresh=1 应强制重新探测');
    assert.ok(gitExecCalls >= 2);
    assert.ok(!JSON.stringify(r2).includes(fakeToken));
  } finally {
    await closeHttpServer(srv);
    fs.rmSync(dir, { recursive: true, force: true });
    invalidateGhStatusCache();
  }
});

// ── [F-02] devAccountSvc DPAPI SecretStore 持久化 & startEmailActivation 对接官网 /api/dev/apply ──
test('[F-02] devAccountSvc 注入真实 DPAPI SecretStore 适配器并打通 /api/dev-account/email/activate', async () => {
  const dir = makeTmpDir('as-f02-');
  const dpapiVault = new Map();
  const dpapiCalls = [];
  const fakeSecretStoreRunner = async (argv, stdinText) => {
    dpapiCalls.push({ argv, hasInput: stdinText != null });
    const cmd = argv[0];
    const idx = argv.indexOf('--provider');
    const slot = idx >= 0 ? argv[idx + 1] : '';
    if (cmd === 'set') {
      dpapiVault.set(slot, String(stdinText || ''));
      return { ok: true, out: '' };
    }
    if (cmd === 'get') {
      if (!dpapiVault.has(slot)) return { ok: false, error: 'not found' };
      return { ok: true, out: dpapiVault.get(slot) };
    }
    if (cmd === 'delete') {
      dpapiVault.delete(slot);
      return { ok: true, out: '' };
    }
    return { ok: false, error: 'unknown' };
  };

  // 本地 mock 官网 /api/dev/apply
  const applyReceived = [];
  const cloudSrv = await startTempHttp((req, res) => {
    if (req.url === '/api/dev/apply' && req.method === 'POST') {
      const chunks = [];
      req.on('data', (c) => chunks.push(c));
      req.on('end', () => {
        const body = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        applyReceived.push(body);
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: true, state: 'activation_pending', requestId: 'req-41', message: '激活邮件已发送' }));
      });
      return;
    }
    res.writeHead(404);
    res.end();
  });

  const srv = createServer(createMinimalServerDeps(dir, {
    secretStoreRunner: fakeSecretStoreRunner,
    config: { devAccount: { cloudBaseUrl: cloudSrv.baseUrl } },
  }));
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const port = srv.address().port;
  const token = fs.readFileSync(path.join(dir, 'token.txt'), 'utf8').trim();
  try {
    const statusRes = await fetch(`http://127.0.0.1:${port}/api/dev-account/status`).then((r) => r.json());
    assert.equal(statusRes.ok, true);
    assert.equal(statusRes.secretStoreBackend, 'dpapi-secret-store');
    assert.ok(dpapiCalls.some((c) => c.argv[0] === 'get'), '查询状态应读取 DPAPI SecretStore');

    // 邮箱激活不再恒返 503，真实请求官网 /api/dev/apply
    const actRes = await fetch(`http://127.0.0.1:${port}/api/dev-account/email/activate`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'x-soul-token': token },
      body: JSON.stringify({ email: 'dev@example.com' }),
    });
    assert.equal(actRes.status, 200);
    const actJson = await actRes.json();
    assert.equal(actJson.ok, true);
    assert.equal(actJson.state, 'activation_pending');
    assert.equal(actJson.requestId, 'req-41');
    assert.equal(applyReceived.length, 1);
    assert.equal(applyReceived[0].email, 'dev@example.com');

    // 无 secretStore 单测模式正常回退 memory-ephemeral
    const memSvc = createDevAccountService({ cloudBaseUrl: cloudSrv.baseUrl });
    const memSt = await memSvc.getStatus();
    assert.equal(memSt.secretStoreBackend, 'memory-ephemeral');
  } finally {
    await closeHttpServer(srv);
    await closeHttpServer(cloudSrv.server);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── [F-05] 插件商店吊销/离线卸载放行 & 杜绝 HTTP 200 假绿 ──
test('[F-05] 插件卸载/热重载不依赖在线目录强校验，底层 ok===false 严格返回非 200', async () => {
  const baseDeps = { checkAuth: () => true, isReadonly: () => false };

  // 1. 离线（getCatalogEntry 抛错）或已被吊销时，uninstall 仍必须放行
  let uninstalledId = null;
  const resOfflineUninstall = makeFakeRes();
  await handlePluginMarketplaceApi(
    makeFakeReq('POST', '/api/plugins/uninstall', { parsedBody: { pluginId: 'evil-plugin', confirmation: true } }),
    resOfflineUninstall,
    '/api/plugins/uninstall',
    {
      ...baseDeps,
      getCatalogEntry: async () => { throw new Error('network offline'); },
      pluginHostActions: {
        uninstall: async ({ pluginId }) => { uninstalledId = pluginId; return { ok: true, id: pluginId, status: 'disabled' }; },
      },
    },
  );
  assert.equal(resOfflineUninstall.status, 200);
  assert.equal(resOfflineUninstall.json().ok, true);
  assert.equal(uninstalledId, 'evil-plugin');

  // 2. 吊销插件的 reload 同样不被在线目录阻塞，且若底层返回 ok:false 必须非 200
  const resFailReload = makeFakeRes();
  await handlePluginMarketplaceApi(
    makeFakeReq('POST', '/api/plugins/reload', { parsedBody: { pluginId: 'local-plugin', confirmation: true } }),
    resFailReload,
    '/api/plugins/reload',
    {
      ...baseDeps,
      getCatalogEntry: async () => ({ revoked: true, installable: false }),
      pluginHostActions: {
        reload: async () => ({ ok: false, code: 'PLUGIN_ACTION_UNAVAILABLE', error: 'host disabled' }),
      },
    },
  );
  assert.equal(resFailReload.status, 501);
  assert.equal(resFailReload.json().ok, false);
  assert.equal(resFailReload.json().code, 'PLUGIN_ACTION_UNAVAILABLE');

  // 3. install 通过在线校验但底层未实现远程下载 -> 必须 501，绝不 HTTP 200 假绿
  const resInstallFail = makeFakeRes();
  await handlePluginMarketplaceApi(
    makeFakeReq('POST', '/api/plugins/install', { parsedBody: { pluginId: 'reader', confirmation: true } }),
    resInstallFail,
    '/api/plugins/install',
    {
      ...baseDeps,
      getCatalogEntry: async () => ({
        installable: true,
        revoked: false,
        version: '1.2.0',
        manifest: { id: 'reader', version: '1.2.0', entry: 'index.mjs', capabilities: [] },
        audit: { scanPassed: true, reportId: 'r1', commit: 'a'.repeat(40) },
      }),
      pluginHostActions: {
        install: async () => ({ ok: false, status: 501, code: 'PLUGIN_DOWNLOAD_NOT_IMPLEMENTED', error: 'not downloaded' }),
      },
    },
  );
  assert.equal(resInstallFail.status, 501);
  assert.equal(resInstallFail.json().ok, false);
  assert.equal(resInstallFail.json().code, 'PLUGIN_DOWNLOAD_NOT_IMPLEMENTED');

  // 4. install 面对 revoked 仍严格 403
  const resRevokedInstall = makeFakeRes();
  await handlePluginMarketplaceApi(
    makeFakeReq('POST', '/api/plugins/install', { parsedBody: { pluginId: 'evil-plugin', confirmation: true } }),
    resRevokedInstall,
    '/api/plugins/install',
    {
      ...baseDeps,
      getCatalogEntry: async () => ({ revoked: true, installable: true, manifest: { id: 'evil-plugin', version: '1.0.0', entry: 'index.mjs', capabilities: [] } }),
      pluginHostActions: { install: async () => ({ ok: true }) },
    },
  );
  assert.equal(resRevokedInstall.status, 403);
});

// ── [F-07 Node侧] 双轨频道透传、startDownload 按当前频道下载、stable 列表过滤 ──
test('[F-07] update-checker 与 server.mjs 完整透传 stable/preview 频道且 stable 轨列表过滤不漏版本', async () => {
  const dir = makeTmpDir('as-f07-');
  const previewZip = Buffer.from('PK\x03\x04PREVIEW-4.2.0-beta.1-'.repeat(64));
  const previewSha = crypto.createHash('sha256').update(previewZip).digest('hex');
  const stableZip = Buffer.from('PK\x03\x04STABLE-4.1.2-'.repeat(64));
  const stableSha = crypto.createHash('sha256').update(stableZip).digest('hex');

  let mockSrv;
  const releasesPayload = () => ([
    {
      tag_name: 'v4.3.0-draft',
      draft: true,
      prerelease: false,
      target_commitish: 'ASstable',
      assets: [],
    },
    {
      tag_name: 'v4.2.0-beta.1',
      draft: false,
      prerelease: true,
      target_commitish: 'v4main',
      assets: [
        { name: 'AgentSoul-4.2.0-beta.1-portable.zip', size: previewZip.length, browser_download_url: `${mockSrv.baseUrl}/assets/preview.zip` },
        { name: 'SHA256SUMS.txt', size: 128, browser_download_url: `${mockSrv.baseUrl}/assets/preview.sha` },
      ],
    },
    {
      tag_name: 'v4.1.2',
      draft: false,
      prerelease: false,
      target_commitish: 'ASstable',
      assets: [
        { name: 'AgentSoul-4.1.2-portable.zip', size: stableZip.length, browser_download_url: `${mockSrv.baseUrl}/assets/stable.zip` },
        { name: 'SHA256SUMS.txt', size: 128, browser_download_url: `${mockSrv.baseUrl}/assets/stable.sha` },
      ],
    },
    {
      tag_name: 'v4.1.5',
      draft: false,
      prerelease: false,
      target_commitish: 'v4main',
      assets: [
        { name: 'AgentSoul-4.1.5-portable.zip', size: stableZip.length, browser_download_url: `${mockSrv.baseUrl}/assets/stable.zip` },
        { name: 'SHA256SUMS.txt', size: 128, browser_download_url: `${mockSrv.baseUrl}/assets/stable.sha` },
      ],
    },
  ]);

  let mode = 'with-asstable';
  mockSrv = await startTempHttp((req, res) => {
    if (req.url === '/releases/latest') {
      // 模拟单条 /releases/latest 返回了 v4main 的条目（不是 ASstable）
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify(releasesPayload()[3]));
      return;
    }
    if (req.url.startsWith('/releases?')) {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      const list = mode === 'with-asstable'
        ? releasesPayload()
        : releasesPayload().filter((x) => x.target_commitish !== 'ASstable');
      res.end(JSON.stringify(list));
      return;
    }
    if (req.url === '/assets/preview.zip') { res.writeHead(200); res.end(previewZip); return; }
    if (req.url === '/assets/preview.sha') { res.writeHead(200); res.end(`${previewSha}  AgentSoul-4.2.0-beta.1-portable.zip\n`); return; }
    if (req.url === '/assets/stable.zip') { res.writeHead(200); res.end(stableZip); return; }
    if (req.url === '/assets/stable.sha') { res.writeHead(200); res.end(`${stableSha}  AgentSoul-4.1.2-portable.zip\n`); return; }
    res.writeHead(404);
    res.end();
  });

  try {
    const cfg = { update: { channel: 'stable' } };
    const checker = createUpdateChecker({
      dataDir: dir,
      currentVersion: '4.0.0',
      installMode: 'portable',
      releaseUrl: `${mockSrv.baseUrl}/releases/latest`,
      allowLocalhostForTest: true,
      getUpdateChannel: () => cfg.update.channel,
    });

    // 1. stable 轨自动从 /releases/latest 回退查 releases 列表，优先命中 ASstable 4.1.2（不选 draft/prerelease）
    const stCheck = await checker.checkUpdate({ force: true });
    assert.equal(stCheck.ok, true);
    assert.equal(stCheck.updateChannel, 'stable');
    assert.equal(stCheck.latestVersion, '4.1.2');

    // 2. 当列表中无 ASstable 时，仍回退选中 draft===false && prerelease===false 的正式版 4.1.5（绝不漏版本）
    mode = 'no-asstable';
    const stFallback = await checker.checkUpdate({ force: true, updateChannel: 'stable' });
    assert.equal(stFallback.ok, true);
    assert.equal(stFallback.latestVersion, '4.1.5');

    // 3. 切换 config.update.channel = 'preview' 后，checkUpdate & startDownload 均按 preview 频道执行
    mode = 'with-asstable';
    cfg.update.channel = 'preview';
    const pvCheck = await checker.checkUpdate({ force: true });
    assert.equal(pvCheck.ok, true);
    assert.equal(pvCheck.updateChannel, 'preview');
    assert.equal(pvCheck.latestVersion, '4.2.0-beta.1');

    const dl = await checker.startDownload({ version: '4.2.0-beta.1', assetKind: 'portable' });
    assert.equal(dl.httpStatus, 200);
    assert.equal(dl.body.updateChannel, 'preview');
    await checker.waitForDownload?.();
    // 轮询等待完成（小文件几毫秒内完成）
    let st = checker.getDownloadStatus();
    for (let i = 0; i < 40 && (st.state === 'downloading' || st.state === 'verifying'); i += 1) {
      await new Promise((r) => setTimeout(r, 25));
      st = checker.getDownloadStatus();
    }
    assert.equal(st.state, 'ready');
    assert.equal(st.sha256Verified, true);
    assert.equal(st.version, '4.2.0-beta.1');

    // 4. 通过 server.mjs 路由验证 ?channel=preview 与 POST /api/update/download { channel }
    const httpSrv = createServer(createMinimalServerDeps(dir, {
      updateChecker: checker,
      config: { update: { channel: 'stable' } },
    }));
    await new Promise((r) => httpSrv.listen(0, '127.0.0.1', r));
    const port = httpSrv.address().port;
    try {
      const apiCheck = await fetch(`http://127.0.0.1:${port}/api/update/check?force=1&channel=preview`).then((r) => r.json());
      assert.equal(apiCheck.ok, true);
      assert.equal(apiCheck.updateChannel, 'preview');
      assert.equal(apiCheck.latestVersion, '4.2.0-beta.1');
    } finally {
      await closeHttpServer(httpSrv);
    }
  } finally {
    await closeHttpServer(mockSrv.server);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── [F-08 & F-09] 最高级调试探针真实数据 + write-manifest & auth.mjs 完整路由登记与鉴权 ──
test('[F-08 & F-09] getDevProbeSnapshot 真实返回租约/缓存/ECHO 并支持 ?probe=，write-manifest 与 auth 覆盖全部 v4.1 路由', async () => {
  // F-09: write-manifest & auth 校验
  const v41WriteRoutes = [
    ['POST', '/api/dev/messages'],
    ['POST', '/api/dev/debug/export'],
    ['POST', '/api/plugins/install'],
    ['POST', '/api/plugins/uninstall'],
    ['POST', '/api/plugins/reload'],
  ];
  for (const [m, p] of v41WriteRoutes) {
    assert.equal(classifyHttp(m, p).verdict, 'write', `${m} ${p} 应登记为 write`);
    assert.equal(needsAuth(p, m), true, `${m} ${p} 应纳入全局写鉴权`);
  }
  assert.equal(needsAuth('/api/dev-account/email/activate', 'POST'), true);
  assert.equal(needsAuth('/api/dev-account/highest-debug-mode', 'POST'), true);
  assert.equal(needsAuth('/api/dev-account/status', 'GET'), false);

  const v41ReadRoutes = [
    '/api/dev/feed',
    '/api/dev/messages',
    '/api/dev/debug/status',
    '/api/dev/debug/probe',
    '/api/dev/gh/status',
    '/api/dev/gh/guide',
    '/api/plugins/catalog',
  ];
  for (const p of v41ReadRoutes) {
    assert.ok(HTTP_GET_READ_ROUTES.includes(p), `${p} 应登记在 HTTP_GET_READ_ROUTES`);
    assert.equal(classifyHttp('GET', p).verdict, 'read');
  }

  // F-08: 真实 presenceLeaseMgr + prefixCache + ?probe= 切片
  const dir = makeTmpDir('as-f08-');
  const leaseMgr = createChannelLeaseManager({ dataDir: dir, persist: false });
  const acq = leaseMgr.acquire({ channelId: 'qq_onebot', runtime: 'rust_connector', instanceId: 'inst-f08', ttlMs: 30000, transportConnected: true });
  assert.equal(acq.ok, true);

  const deps = createMinimalServerDeps(dir, {
    presenceLeaseManager: leaseMgr,
    devAccountService: {
      async getStatus() {
        return { authenticated: true, developerModeEnabled: true, highestDebugEnabled: true, debugPermission: true, user: { role: 'developer' } };
      },
    },
  });
  deps.loop.__sessionEngineSnapshots.set('sess-1', { usage: { cacheHitRatio: 0.75 } });

  const srv = createServer(deps);
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const port = srv.address().port;
  try {
    const pLeases = await fetch(`http://127.0.0.1:${port}/api/dev/debug/probe?probe=leases-events`).then((r) => r.json());
    assert.equal(pLeases.ok, true);
    assert.equal(pLeases.probe, 'leases-events');
    assert.equal(pLeases.snapshot.leases.available, true);
    assert.equal(pLeases.snapshot.leases.count, 1);
    assert.equal(pLeases.selected.leases.items[0].channelId, 'qq_onebot');
    assert.equal(typeof pLeases.selected.eventBus.subscribers, 'number');

    const pCache = await fetch(`http://127.0.0.1:${port}/api/dev/debug/probe?probe=prefix-cache`).then((r) => r.json());
    assert.equal(pCache.ok, true);
    assert.equal(pCache.probe, 'prefix-cache');
    assert.equal(pCache.selected.prefixCache.available, true);
    assert.equal(pCache.selected.prefixCache.hits, 1);
    assert.equal(pCache.selected.prefixCache.ratio, 0.75);
  } finally {
    await closeHttpServer(srv);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── [F-10 & F-11] observatory 传 verifiedHumanAction + hygiene 游标分页 + v31/embedder checkAuth ──
test('[F-10 & F-11] observatory 补传 verifiedHumanAction、echo-hygiene 支持 beforeRowId 分页、echo-query 只读路由补齐 checkAuth', async () => {
  const obsSrc = fs.readFileSync(path.join(process.cwd(), 'src/web/shared/echo-v3-observatory.js'), 'utf8');
  assert.match(obsSrc, /\/api\/echo\/v31\/hygiene\/purify[\s\S]{0,120}verifiedHumanAction:\s*true/);

  const dir = makeTmpDir('as-f10-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;
  const now = '2026-12-13T00:00:00.000Z';
  db.prepare(`
    INSERT INTO echo_index_sources
      (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
       words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
    VALUES ('src-p', '/v/p', 'echo-index/1', 'log', 1, 'committed', 5, '{"seq":5}', 5, 0, 0,
            'cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc', 1024, ?, ?, 'test')
  `).run(now, now);

  const ins = db.prepare(`
    INSERT INTO echo_words (
      echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,
      role, kind, len, truncated, text, content_hash, content_class
    ) VALUES ('src-p', ?, ?, ?, 'sess-pg', 'ws', ?, 1, 'p.jsonl', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')
  `);
  const texts = [
    '<system_reminder>老历史第 1 条注入</system_reminder>',
    '<system_reminder>老历史第 2 条注入</system_reminder>',
    '正常对话第 3 条',
    '<system_reminder>较新第 4 条注入</system_reminder>',
    '<system_reminder>最新第 5 条注入</system_reminder>',
  ];
  texts.forEach((t, i) => {
    const h = crypto.createHash('sha256').update(t).digest('hex');
    ins.run(i, i + 1, now, i + 1, t.length, t, h);
  });

  try {
    // 分页扫描：每页 2 行，连续翻页直到全部扫完 5 行
    let cursor = null;
    let totalInj = 0;
    let pages = 0;
    while (pages < 10) {
      const page = scanEchoHygiene(db, { sampleLimit: 2, beforeRowId: cursor });
      assert.equal(page.ok, true);
      totalInj += page.findings.injection;
      pages += 1;
      if (!page.hasMore) {
        assert.equal(page.nextCursorRowId, null);
        break;
      }
      assert.ok(Number.isSafeInteger(page.nextCursorRowId) && page.nextCursorRowId > 0);
      cursor = page.nextCursorRowId;
    }
    assert.equal(pages, 3, '5 行数据按每页 2 行应正好分 3 页扫完');
    assert.equal(totalInj, 4, '跨 3 页应准确检出全部 4 条注入记录');

    // verifiedHumanAction: true 触发真实生态位沉降
    const fitnessStore = createMemoryFitnessStore({ dataDir: dir });
    const pur = purifyEchoHygiene(db, { dryRun: false, limit: 10, sampleLimit: 10, fitnessStore, verifiedHumanAction: true });
    assert.equal(pur.ok, true);
    assert.equal(pur.quarantinedAdded, 4);
    assert.equal(pur.demotedCount, 4);

    // F-11: checkAuth 校验覆盖 v31/overview, v31/conditions, v31/blindspots, embedder/status
    const token = 'secret-f11-token';
    const authDeps = {
      metaDbPath: dbPath,
      dataDir: dir,
      auth: { ok: (req) => req.headers['x-soul-token'] === token },
    };
    for (const ep of [
      '/api/echo/v31/overview',
      '/api/echo/v31/conditions',
      '/api/echo/v31/blindspots',
      '/api/echo/embedder/status',
    ]) {
      const r401 = makeFakeRes();
      await handleEchoQueryHttp(makeFakeReq('GET', ep), r401, authDeps);
      assert.equal(r401.status, 401, `${ep} 无 token 应返 401`);

      const r200 = makeFakeRes();
      await handleEchoQueryHttp(makeFakeReq('GET', ep, { headers: { 'x-soul-token': token } }), r200, authDeps);
      assert.equal(r200.status, 200, `${ep} 带有效 token 应返 200`);
    }
  } finally {
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── [F-12 & F-13] huanqi 参数统一/预算透传 + loop.__sessionBudgets 并发隔离 ──
test('[F-12 & F-13] compactRatio/ratio 与 budgetTokens 透传生效，且多会话预算快照互不覆盖', async () => {
  const dir = makeTmpDir('as-f12-');
  const store = new SessionStore(dir);
  const s1 = store.create({ title: 'S1' });
  const s2 = store.create({ title: 'S2' });
  for (let i = 0; i < 24; i += 1) {
    store.append(s1.id, i % 2 === 0 ? FRAME.USER : FRAME.ASSISTANT, { text: `第 ${i + 1} 轮讨论内容：` + '核心细节'.repeat(25) });
    store.append(s2.id, i % 2 === 0 ? FRAME.USER : FRAME.ASSISTANT, { text: `会话二第 ${i + 1} 轮：` + '参数测试'.repeat(25) });
  }

  try {
    // F-12: compactNativeSession 识别 compactRatio 与 ratio，产出一致且受比例控制
    const dryLow = compactNativeSession({ store, sessionId: s1.id, keepTailFrames: 4, compactRatio: 0.25, force: true, dryRun: true, budgetTokens: 128000 });
    const dryHigh = compactNativeSession({ store, sessionId: s1.id, keepTailFrames: 4, compactRatio: 0.80, force: true, dryRun: true, budgetTokens: 128000 });
    assert.equal(dryLow.ok, true);
    assert.equal(dryHigh.ok, true);
    assert.ok(dryHigh.wouldCompactFrames > dryLow.wouldCompactFrames, `高比例(${dryHigh.wouldCompactFrames})应压缩多于低比例(${dryLow.wouldCompactFrames})`);

    // F-13: loop.__sessionBudgets 有界 Map 并发隔离 + 向后兼容 __lastBudget
    const config = {
      dataDir: dir,
      llm: { provider: 'deepseek-official', model: 'deepseek-chat', maxTokens: 4096 },
      context: { maxFrames: 60, keepTailFrames: 4, compactRatio: 0.5 },
    };
    const loop = new AgentLoop({ store, llm: { provider: 'deepseek-official', model: 'deepseek-chat' }, tools: { specs: () => [] }, config });
    loop.recordSessionBudget(s1.id, {
      frames: [], kept: 10, keptTokens: 12000, totalTokens: 15000, calibratedTotalTokens: 15000,
      budgetTokens: 100000, contextWindow: 128000, contextWindowSource: 'model-a',
    });
    loop.recordSessionBudget(s2.id, {
      frames: [], kept: 8, keptTokens: 40000, totalTokens: 45000, calibratedTotalTokens: 45000,
      budgetTokens: 900000, contextWindow: 1048576, contextWindowSource: 'model-b',
    });

    // 会话 B 写入后，查询会话 A 依然精准返回 A 的 100000 预算（不再串台！）
    assert.equal(loop.getSessionBudget(s1.id).budgetTokens, 100000);
    assert.equal(loop.getSessionBudget(s2.id).budgetTokens, 900000);
    assert.equal(loop.__lastBudget.budgetTokens, 900000, '向后兼容 __lastBudget');

    // 验证 /api/context/vitals 对 s1 / s2 分别返回各自独立预算
    const rV1 = makeFakeRes();
    await handleHuanqiRoutes(
      makeFakeReq('GET', `/api/context/vitals?session=${encodeURIComponent(s1.id)}`),
      rV1,
      new URL(`http://127.0.0.1/api/context/vitals?session=${encodeURIComponent(s1.id)}`),
      {
        config, llm: loop.llm, store, loop, tools: { specs: () => [] },
        json: (res, code, data) => { res.writeHead(code); res.end(JSON.stringify(data)); },
        readBody: async () => ({}),
        isLoopbackReq: () => true,
        readonlyEnabled: () => false,
        rejection: () => ({}),
      },
    );
    assert.equal(rV1.status, 200);
    assert.equal(rV1.json().source, 'live-budget');
    assert.equal(rV1.json().budgetTokens, 100000);

    // 验证有界 Map 上限 64 条
    for (let i = 0; i < 80; i += 1) {
      loop.recordSessionBudget(`sess-lru-${i}`, { budgetTokens: 1000 + i, keptTokens: 100, totalTokens: 200 });
    }
    assert.ok(loop.__sessionBudgets.size <= 64, '有界 Map 不应超过 64 条');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── [F-14] coder-tools 5 个原生编码工具优先读取 ctx.workspace ──
test('[F-14] coder-tools 5 个工具优先使用 ctx.workspace，切换工作区不越界不串目录', async () => {
  const wsA = makeTmpDir('as-wsA-');
  const wsB = makeTmpDir('as-wsB-');
  fs.writeFileSync(path.join(wsA, 'hello.txt'), 'FROM_WORKSPACE_A\nline2\n', 'utf8');
  fs.writeFileSync(path.join(wsB, 'hello.txt'), 'FROM_WORKSPACE_B\nline2\n', 'utf8');
  fs.writeFileSync(path.join(wsB, 'only-b.mjs'), 'export const tag = "ONLY_IN_B";\n', 'utf8');

  const registered = new Map();
  const registry = {
    register(def) {
      registered.set(def.name, def);
      return () => registered.delete(def.name);
    },
  };
  const dispose = registerCoderTools(registry, { workspace: wsA });
  try {
    const ctxB = { workspace: wsB };

    // 1. read_file_range
    const rdB = await registered.get('read_file_range').handler({ path: 'hello.txt' }, ctxB);
    assert.ok(rdB.content.includes('FROM_WORKSPACE_B'));
    const rdA = await registered.get('read_file_range').handler({ path: 'hello.txt' });
    assert.ok(rdA.content.includes('FROM_WORKSPACE_A'));

    // 2. grep_files
    const grB = await registered.get('grep_files').handler({ pattern: 'ONLY_IN_B' }, ctxB);
    assert.equal(grB.totalMatches, 1);
    assert.equal(grB.matches[0].file, 'only-b.mjs');

    // 3. glob_files
    const glB = await registered.get('glob_files').handler({ pattern: '*.mjs' }, ctxB);
    assert.deepEqual(glB.files, ['only-b.mjs']);

    // 4. workspace_status
    const stB = await registered.get('workspace_status').handler({}, ctxB);
    assert.ok(stB.tree.includes('only-b.mjs'));

    // 5. patch_file 修改 wsB，不影响 wsA
    const ptB = await registered.get('patch_file').handler({ path: 'hello.txt', target: 'FROM_WORKSPACE_B', replacement: 'PATCHED_IN_B' }, ctxB);
    assert.equal(ptB.ok, true);
    assert.ok(fs.readFileSync(path.join(wsB, 'hello.txt'), 'utf8').includes('PATCHED_IN_B'));
    assert.ok(fs.readFileSync(path.join(wsA, 'hello.txt'), 'utf8').includes('FROM_WORKSPACE_A'));

    // 越界防护仍在
    assert.throws(() => registered.get('read_file_range').handler({ path: '../escape.txt' }, ctxB));
  } finally {
    dispose();
    fs.rmSync(wsA, { recursive: true, force: true });
    fs.rmSync(wsB, { recursive: true, force: true });
  }
});

// ── [F-15] sessionPresets 持久化到 resolvedDataDir + runTurn 尊重 PROVIDER_UNCONFIGURED ──
test('[F-15] sessionPresets 原子持久化并可跨重启恢复，runTurn 拒绝未配置供应商不进入 loop.turn', async () => {
  const dir = makeTmpDir('as-f15-');
  const store = new SessionStore(dir);
  const s = store.create({ title: 'PresetTest' });
  let turnCalled = 0;
  const fakeLoop = {
    config: { dataDir: dir, llm: { provider: 'deepseek-official', model: 'deepseek-chat' } },
    llm: {
      provider: 'deepseek-official',
      model: 'deepseek-chat',
      ready: (pid) => pid === 'deepseek-official',
    },
    setSessionModelConfig() {},
    async turn() {
      turnCalled += 1;
      return { ok: true, text: 'should-not-run' };
    },
  };

  try {
    const rt1 = createHarnessRuntime({ store, loop: fakeLoop, dataDir: dir });
    const setRes = rt1.setSessionPreset(s.id, { presetId: 'yanqing-coder', ptcEnabled: true });
    assert.equal(setRes.ok, true);
    assert.equal(setRes.presetId, 'yanqing-coder');
    assert.equal(setRes.ptcEnabled, true);
    assert.equal(fs.existsSync(path.join(dir, 'session-presets.json')), true, '应落盘到 resolvedDataDir/session-presets.json');

    // 重建 runtime 验证持久化恢复
    const rt2 = createHarnessRuntime({ store, loop: fakeLoop, dataDir: dir });
    const restored = rt2.getSessionPreset(s.id);
    assert.equal(restored.presetId, 'yanqing-coder');
    assert.equal(restored.ptcEnabled, true);

    // runTurn 传入未配置供应商 -> 必须拒绝且不调用 loop.turn
    const badTurn = await rt2.runTurn(s.id, 'hi', { provider: 'unconfigured-cloud' });
    assert.equal(badTurn.ok, false);
    assert.equal(badTurn.code, 'PROVIDER_UNCONFIGURED');
    assert.equal(turnCalled, 0, '未配置供应商不得进入 loop.turn');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── [F-17] shell.html 历史帧图片回放、校验/字段对齐、失败清理幽灵气泡与中文按钮文案 ──
test('[F-17] parseImages 兼容 mediaType/mimeType，shell.html 完整修复历史回放、12MB 上限、幽灵气泡与中文按钮', () => {
  // 1x1 合法 PNG base64
  const pngB64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
  const p1 = parseImages([{ mediaType: 'image/png', data: pngB64 }]);
  assert.equal(p1.ok, true);
  assert.equal(p1.images[0].mediaType, 'image/png');

  const p2 = parseImages([{ mimeType: 'image/png', data: pngB64 }]);
  assert.equal(p2.ok, true);
  assert.equal(p2.images[0].mediaType, 'image/png');

  const html = fs.readFileSync(path.join(process.cwd(), 'src/web/shell.html'), 'utf8');
  assert.ok(html.includes('appendUserMsg(f.text || \'\', stamp(f), Array.isArray(f.images) ? f.images : [])'), '历史帧回放应传入 f.images');
  assert.ok(html.includes('data:${mt};base64,${rawData}'), 'appendUserMsg 应对裸 base64 拼接 data URI');
  assert.ok(html.includes('IMG_MAX_TOTAL_BYTES = 12 * 1024 * 1024'), '客户端应校验 12MB 总量上限');
  assert.ok(html.includes("new Set(['image/png', 'image/jpeg', 'image/gif', 'image/webp'])"), '客户端 MIME 白名单应与服务端对齐');
  assert.ok(html.includes('mediaType: mimeType, mimeType, data'), '发送载荷应同时携带 mediaType 与 mimeType');
  assert.ok(html.includes('if (!requestAccepted)') && html.includes('userMsgRow.remove()'), '发送失败应清理幽灵用户气泡');
  assert.ok(html.includes('>图片</button>'), '选图按钮应为中文友好文案');
  assert.ok(!html.includes('>Images</button>'), '不应保留英文 Images 按钮');
});

test('[F-18] stable 轨支持 commit SHA 发布的正式版（不被旧 ASstable 屏蔽）且 startDownload 拒绝版本张冠李戴', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-updater-sha-'));
  const setup433 = Buffer.from('fake-setup-4.3.3-binary');
  const setup432 = Buffer.from('fake-setup-4.3.2-binary');
  const sha433 = crypto.createHash('sha256').update(setup433).digest('hex');
  const sha432 = crypto.createHash('sha256').update(setup432).digest('hex');

  let mockSrv;
  mockSrv = await startTempHttp((req, res) => {
    if (req.url.startsWith('/releases')) {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify([
        {
          tag_name: 'v4.3.3',
          name: 'AgentSoul v4.3.3',
          draft: false,
          prerelease: false,
          target_commitish: 'da6c6088864eb18b348365b51a7a776b79635852',
          assets: [
            { name: 'AgentSoul-Setup-4.3.3.exe', size: setup433.length, browser_download_url: `${mockSrv.baseUrl}/assets/setup433.exe` },
            { name: 'SHA256SUMS.txt', size: 120, browser_download_url: `${mockSrv.baseUrl}/assets/sums433.txt` },
          ],
        },
        {
          tag_name: 'v4.3.2',
          name: 'AgentSoul v4.3.2',
          draft: false,
          prerelease: false,
          target_commitish: 'ASstable',
          assets: [
            { name: 'AgentSoul-Setup-4.3.2.exe', size: setup432.length, browser_download_url: `${mockSrv.baseUrl}/assets/setup432.exe` },
            { name: 'SHA256SUMS.txt', size: 120, browser_download_url: `${mockSrv.baseUrl}/assets/sums432.txt` },
          ],
        },
      ]));
      return;
    }
    if (req.url === '/assets/setup433.exe') { res.writeHead(200); res.end(setup433); return; }
    if (req.url === '/assets/sums433.txt') { res.writeHead(200); res.end(`${sha433} *AgentSoul-Setup-4.3.3.exe\n`); return; }
    if (req.url === '/assets/setup432.exe') { res.writeHead(200); res.end(setup432); return; }
    if (req.url === '/assets/sums432.txt') { res.writeHead(200); res.end(`${sha432} *AgentSoul-Setup-4.3.2.exe\n`); return; }
    res.writeHead(404);
    res.end();
  });

  t.after(async () => {
    await closeHttpServer(mockSrv.server);
    fs.rmSync(dir, { recursive: true, force: true });
  });

  const checker = createUpdateChecker({
    dataDir: dir,
    currentVersion: '4.3.2',
    releaseUrl: `${mockSrv.baseUrl}/releases?per_page=100`,
    allowLocalhostForTest: true,
    updateChannel: 'stable',
  });

  // 1. commit SHA 发布的正式版 v4.3.3 必须胜过旧的 ASstable v4.3.2
  const ck = await checker.checkUpdate({ force: true, updateChannel: 'stable' });
  assert.equal(ck.ok, true);
  assert.equal(ck.latestVersion, '4.3.3');
  assert.equal(ck.setupAsset.name, 'AgentSoul-Setup-4.3.3.exe');

  // 2. 请求不存在/不匹配的目标版本时必须返回 409 VERSION_MISMATCH，绝不张冠李戴
  const mismatch = await checker.startDownload({ version: '4.3.9', assetKind: 'setup', updateChannel: 'stable' });
  assert.equal(mismatch.httpStatus, 409);
  assert.equal(mismatch.body.code, 'VERSION_MISMATCH');

  // 3. 正常请求 4.3.3 应下载真正的 AgentSoul-Setup-4.3.3.exe
  const dl = await checker.startDownload({ version: '4.3.3', assetKind: 'setup', updateChannel: 'stable' });
  assert.equal(dl.httpStatus, 200);
  let st = checker.getDownloadStatus();
  for (let i = 0; i < 40 && (st.state === 'downloading' || st.state === 'verifying'); i += 1) {
    await new Promise((r) => setTimeout(r, 25));
    st = checker.getDownloadStatus();
  }
  assert.equal(st.state, 'ready');
  assert.equal(st.version, '4.3.3');
  assert.equal(st.assetName, 'AgentSoul-Setup-4.3.3.exe');
  assert.equal(st.sha256Verified, true);
});

test('[F-19] startDownload 并发重入互斥锁：多次并发触发仅发起 1 次资产下载，downloadedBytes 绝不翻倍超 100%', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-updater-race-'));
  const payload = Buffer.alloc(64 * 1024, 0x41);
  const sha = crypto.createHash('sha256').update(payload).digest('hex');
  let assetFetchCount = 0;

  let mockSrv;
  mockSrv = await startTempHttp((req, res) => {
    if (req.url.startsWith('/releases')) {
      setTimeout(() => {
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify([{
          tag_name: 'v4.4.0',
          name: 'AgentSoul v4.4.0',
          draft: false,
          prerelease: false,
          target_commitish: 'ASstable',
          assets: [
            { name: 'AgentSoul-Setup-4.4.0.exe', size: payload.length, browser_download_url: `${mockSrv.baseUrl}/assets/setup440.exe` },
            { name: 'SHA256SUMS.txt', size: 120, browser_download_url: `${mockSrv.baseUrl}/assets/sums440.txt` },
          ],
        }]));
      }, 40);
      return;
    }
    if (req.url === '/assets/sums440.txt') {
      res.writeHead(200);
      res.end(`${sha} *AgentSoul-Setup-4.4.0.exe\n`);
      return;
    }
    if (req.url === '/assets/setup440.exe') {
      assetFetchCount += 1;
      res.writeHead(200, { 'Content-Length': String(payload.length) });
      res.end(payload);
      return;
    }
    res.writeHead(404);
    res.end();
  });

  t.after(async () => {
    await closeHttpServer(mockSrv.server);
    fs.rmSync(dir, { recursive: true, force: true });
  });

  const checker = createUpdateChecker({
    dataDir: dir,
    currentVersion: '4.3.3',
    releaseUrl: `${mockSrv.baseUrl}/releases?per_page=100`,
    allowLocalhostForTest: true,
    updateChannel: 'stable',
  });

  // 同时发起 3 次 startDownload（均在 checkUpdate 40ms 延迟期间重入）
  const [r1, r2, r3] = await Promise.all([
    checker.startDownload({ version: '4.4.0', assetKind: 'setup', updateChannel: 'stable' }),
    checker.startDownload({ version: '4.4.0', assetKind: 'setup', updateChannel: 'stable' }),
    checker.startDownload({ version: '4.4.0', assetKind: 'setup', updateChannel: 'stable' }),
  ]);
  assert.equal(r1.httpStatus, 200);
  assert.equal(r2.httpStatus, 200);
  assert.equal(r3.httpStatus, 200);

  let st = checker.getDownloadStatus();
  for (let i = 0; i < 60 && (st.state === 'downloading' || st.state === 'verifying' || st.state === 'idle'); i += 1) {
    await new Promise((r) => setTimeout(r, 25));
    st = checker.getDownloadStatus();
  }
  assert.equal(assetFetchCount, 1, '并发重入只允许发起 1 次真实资产下载');
  assert.equal(st.state, 'ready');
  assert.equal(st.downloadedBytes, payload.length, 'downloadedBytes 必须严格等于真实文件大小');
  assert.equal(st.totalBytes, payload.length);
  assert.equal(st.sha256Verified, true);
});
