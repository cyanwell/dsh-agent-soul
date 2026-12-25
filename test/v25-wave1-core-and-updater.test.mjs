import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import { spawn } from 'node:child_process';
import { DatabaseSync } from 'node:sqlite';

import { createKernelClient } from '../src/native/kernel-client.mjs';
import {
  readEchoLayer,
  readCapabilityLayer,
  readOpsLayer,
  readEchoIntegrityItem,
  clearStatusDataCaches,
} from '../src/web/status-data.mjs';
import { echoAuthorityView } from '../src/adapters/echo-authority-view.mjs';
import {
  compareSemver,
  isAllowedDownloadUrl,
  extractReleaseHighlights,
  parseSha256Sums,
  createUpdateChecker,
} from '../src/web/update-checker.mjs';
import { createServer } from '../src/web/server.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { DEFAULTS } from '../src/config.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function startHttpServer(handler) {
  return new Promise((resolve, reject) => {
    const srv = http.createServer((req, res) => {
      Promise.resolve(handler(req, res)).catch((err) => {
        if (!res.headersSent) {
          res.writeHead(500, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: false, error: String((err && err.message) || err) }));
        }
      });
    });
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address();
      resolve({
        port: addr.port,
        baseUrl: `http://127.0.0.1:${addr.port}`,
        close: () => new Promise((r) => srv.close(() => r())),
      });
    });
  });
}

function waitMs(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

function writeMockKernelScript(scriptPath, countPath, readyAtCall = 3) {
  fs.writeFileSync(scriptPath, `
import http from 'node:http';
import fs from 'node:fs';
const countPath = ${JSON.stringify(countPath)};
let calls = 0;
const srv = http.createServer((req, res) => {
  if (req.url === '/kernel/health') {
    calls += 1;
    fs.writeFileSync(countPath, String(calls), 'utf8');
    const done = calls >= ${readyAtCall};
    const body = JSON.stringify({
      ok: true,
      rssMB: done ? 41 : 35,
      indexBuilt: done,
      indexBuilding: !done,
      sessions: 12,
      indexRows: done ? 54321 : 0,
    });
    res.writeHead(200, { 'Content-Type': 'application/json' });
    return res.end(body);
  }
  if (req.url === '/kernel/shutdown') {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ ok: true }));
    setTimeout(() => process.exit(0), 20);
    return;
  }
  res.writeHead(404);
  res.end();
});
srv.listen(0, '127.0.0.1', () => {
  const addr = srv.address();
  process.stdout.write(JSON.stringify({ ready: true, port: addr.port, pid: process.pid }) + '\\n');
});
process.stdin.resume();
process.stdin.on('end', () => process.exit(0));
`, 'utf8');
}

// ============================================================================
// 1. Report 1: kernel-client.mjs 后台轮询与 status() 异步防重入刷新
// ============================================================================

test('Wave1-1a: kernel-client background polling refreshes metrics from building to built and switches to keepalive', async () => {
  const dir = makeTmpDir('as-w1-kernel-poll-');
  const scriptPath = path.join(dir, 'mock-kernel.mjs');
  const countFile = path.join(dir, 'health-calls.txt');
  writeMockKernelScript(scriptPath, countFile, 3);

  const client = createKernelClient({
    binPath: scriptPath,
    dataDir: dir,
    fastPollMs: 60,
    keepalivePollMs: 5000,
    statusRefreshGapMs: 5000,
    spawnFn: (_bin, args, spawnOpts) => spawn(process.execPath, [scriptPath, ...args], spawnOpts),
  });

  try {
    const ok = await client.start(4000);
    assert.equal(ok, true);

    // 首次 start() 后抓到的是冷启动构建中的快照
    const s0 = client.status();
    assert.equal(s0.ready, true);
    assert.equal(s0.built, false);
    assert.equal(s0.building, true);
    assert.equal(s0.rows, 0);

    // 不调 overview()，纯靠后台 setInterval 轮询完成刷新
    let sFinal = s0;
    for (let i = 0; i < 30; i++) {
      await waitMs(40);
      sFinal = client.status();
      if (sFinal.built && !sFinal.building && sFinal.rows === 54321) break;
    }
    assert.equal(sFinal.built, true);
    assert.equal(sFinal.building, false);
    assert.equal(sFinal.rows, 54321);
    assert.equal(sFinal.rssMb, 41);
    assert.equal(sFinal.sessions, 12);

    // 验证已自动切到低频 keepalive（250ms 内不会再频繁打 /kernel/health）
    const callsAfterBuilt = Number(fs.readFileSync(countFile, 'utf8').trim());
    await waitMs(250);
    const callsLater = Number(fs.readFileSync(countFile, 'utf8').trim());
    assert.ok(callsLater - callsAfterBuilt <= 1, `expected keepalive low frequency, got delta=${callsLater - callsAfterBuilt}`);
  } finally {
    await client.stop(1500);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Wave1-1b: kernel-client status() triggers non-blocking refreshStatus() when building and interval elapsed', async () => {
  const dir = makeTmpDir('as-w1-kernel-stat-');
  const scriptPath = path.join(dir, 'mock-kernel.mjs');
  const countFile = path.join(dir, 'health-calls.txt');
  writeMockKernelScript(scriptPath, countFile, 2);

  const client = createKernelClient({
    binPath: scriptPath,
    dataDir: dir,
    fastPollMs: 60000, // 故意把后台轮询调很慢，单独验证 status() 触发的异步刷新
    keepalivePollMs: 60000,
    statusRefreshGapMs: 40,
    spawnFn: (_bin, args, spawnOpts) => spawn(process.execPath, [scriptPath, ...args], spawnOpts),
  });

  try {
    const ok = await client.start(4000);
    assert.equal(ok, true);
    assert.equal(client.status().built, false);

    await waitMs(60);
    // 连续多次调用 status() 只应触发一次防重入 refreshStatus()
    client.status();
    client.status();
    client.status();

    let updated = client.status();
    for (let i = 0; i < 20; i++) {
      await waitMs(25);
      updated = client.status();
      if (updated.built && updated.rows === 54321) break;
    }
    assert.equal(updated.built, true);
    assert.equal(updated.building, false);
    assert.equal(updated.rows, 54321);
    assert.equal(Number(fs.readFileSync(countFile, 'utf8').trim()), 2);
  } finally {
    await client.stop(1500);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ============================================================================
// 2. Report 2A/2B: status-data.mjs (ECHO 零无读数、书房、Capability 截断、Ops)
// ============================================================================

test('Wave1-2a: readEchoLayer reads Rust kernel rows, soulScan/SoulIndex without ReferenceError, meta.sqlite & echo-graph.db', async () => {
  const dir = makeTmpDir('as-w1-echo-');
  const soulDir = path.join(dir, 'soul');
  const dataDir = path.join(dir, 'data');
  fs.mkdirSync(soulDir, { recursive: true });
  fs.mkdirSync(dataDir, { recursive: true });
  fs.writeFileSync(path.join(soulDir, '01-charter.md'), '# 宪章\n测试书房内容\n'.repeat(20), 'utf8');
  fs.writeFileSync(path.join(soulDir, '02-diary.md'), '# 日记\n记录今天\n'.repeat(10), 'utf8');

  // 造真实 meta.sqlite（echo_index_sources）与 echo-graph.db（gn/ge）
  const metaDbPath = path.join(dataDir, 'meta.sqlite');
  const metaDb = new DatabaseSync(metaDbPath);
  metaDb.exec(`
    CREATE TABLE echo_index_sources (
      echo_source_id TEXT PRIMARY KEY,
      words_count INTEGER,
      summaries_count INTEGER
    );
    INSERT INTO echo_index_sources VALUES ('dsh', 12000, 340);
    INSERT INTO echo_index_sources VALUES ('v4', 560, 18);
  `);
  metaDb.close();

  const graphDbPath = path.join(dataDir, 'echo-graph.db');
  const graphDb = new DatabaseSync(graphDbPath);
  graphDb.exec(`
    CREATE TABLE gn (sid TEXT, node_id INTEGER);
    CREATE TABLE ge (sid TEXT, src INTEGER, dst TEXT);
    INSERT INTO gn VALUES ('dsh', 1), ('dsh', 2), ('v4', 3);
    INSERT INTO ge VALUES ('dsh', 1, '2'), ('dsh', 2, 'v4:3');
  `);
  graphDb.close();

  try {
    clearStatusDataCaches();
    const fakeStore = {
      ixBuilt: false, // 模拟 Rust 托管时 JS 内存索引未建
      list: () => [{ id: 's1', bytes: 2048 }, { id: 's2', bytes: 4096 }],
      buildIndexAsync() {
        throw new Error('delegatedToRust should not kick JS buildIndexAsync');
      },
    };
    const fakeKernel = {
      isReady: () => true,
      status: () => ({ ready: true, built: true, building: false, sessions: 25, rows: 98765, rssMb: 44 }),
      soulScan: async () => ({ ok: true, data: { files: 3756, mb: 48.7, tookMs: 11 } }),
    };

    const layer = await readEchoLayer({
      store: fakeStore,
      kernel: fakeKernel,
      config: { dataDir, soul: { root: soulDir } },
      opts: { core: { pid: process.pid, port: 7310, bootAt: Date.now() }, fresh: true },
    });

    assert.equal(layer.level, 'ok');
    const byLabel = new Map(layer.items.map((x) => [x.label, x]));
    assert.equal(byLabel.get('索引行')?.value, 98765);
    assert.notEqual(byLabel.get('索引行')?.na, true);
    assert.equal(byLabel.get('书房文件')?.value, 3756);
    assert.equal(byLabel.get('书房体积')?.value, 48.7);
    assert.equal(byLabel.get('ECHO 权威库')?.value, '12560 词 · 358 摘要');
    assert.equal(byLabel.get('ECHO 图谱')?.value, '3 节点 · 2 边');

    // 验证无 kernel 降级走 SoulIndex 时也不再抛 ReferenceError(config is not defined)
    clearStatusDataCaches();
    const layerFallback = await readEchoLayer({
      store: { ixBuilt: true, ix: new Map([['s1', [{}, {}]]]), list: () => [{ id: 's1', bytes: 1024 }] },
      kernel: null,
      config: { dataDir, soul: { root: soulDir } },
      opts: { core: { pid: process.pid, port: 7310, bootAt: Date.now() }, fresh: true },
    });
    const fbMap = new Map(layerFallback.items.map((x) => [x.label, x]));
    assert.equal(fbMap.get('书房文件')?.value, 2);
    assert.notEqual(fbMap.get('书房体积')?.na, true);
  } finally {
    clearStatusDataCaches();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Wave1-2b: readCapabilityLayer bounds tool name summaries to <= 160 chars with category counts', async () => {
  const toolMap = new Map();
  for (let i = 1; i <= 10; i++) toolMap.set(`core_tool_${i}`, {});
  for (let i = 1; i <= 30; i++) toolMap.set(`soul_very_long_bridge_tool_name_${i}`, {});
  for (let i = 1; i <= 12; i++) toolMap.set(`qq_bridge_action_tool_${i}`, {});
  for (let i = 1; i <= 6; i++) toolMap.set(`mcp_ext_tool_${i}`, {});

  const layer = await readCapabilityLayer({
    tools: { tools: toolMap },
    config: {},
    opts: { core: { pid: process.pid, port: 7310, bootAt: Date.now() } },
  });

  const builtinRow = layer.items.find((x) => x.label === '内置工具名');
  const mcpRow = layer.items.find((x) => x.label === 'MCP 工具名');
  assert.ok(builtinRow, '内置工具名 row must exist');
  assert.ok(String(builtinRow.value).length <= 160, `内置工具名 too long: ${String(builtinRow.value).length}`);
  assert.match(String(builtinRow.value), /共 58 项/);
  assert.match(String(builtinRow.sub), /核心 10/);
  assert.match(String(builtinRow.sub), /灵魂\/QQ 桥接 42/);
  assert.match(String(builtinRow.sub), /MCP 6/);
  if (mcpRow && !mcpRow.na) {
    assert.ok(String(mcpRow.value).length <= 160, `MCP 工具名 too long: ${String(mcpRow.value).length}`);
  }
});

test('Wave1-2c: readOpsLayer / readEchoIntegrityItem removes false background-computing warning when unprobed', () => {
  const dir = makeTmpDir('as-w1-ops-');
  try {
    const item = readEchoIntegrityItem({ dataDir: dir }, {});
    assert.equal(item.unprobed, true);
    assert.equal(item.bad, false);
    assert.doesNotMatch(String(item.why || item.sub || item.value), /正在后台计算/);
    assert.match(String(item.value), /未触发深度体检/);

    const ops = readOpsLayer({
      config: { dataDir: dir },
      core: { rssMB: 80, node: process.version, uptimeSec: 120 },
      opts: { core: { pid: process.pid, port: 7310, bootAt: Date.now() } },
    });
    assert.equal(ops.level, 'ok');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ============================================================================
// 3. echo-authority-view.mjs freshness 推导
// ============================================================================

test('Wave1-3: echoAuthorityView derives freshness.generatedAt and ageMs from sources.rows[].importedAt and sync.stats.lastAt', () => {
  const now = Date.parse('2026-12-08T17:00:00.000Z');
  const view = echoAuthorityView({
    now,
    store: {
      echoSourceStatus: () => ({
        available: true,
        aligned: true,
        rows: [
          { sourceId: 'dsh', importedAt: '2026-12-08T16:40:00.000Z', counts: { words: 100 } },
          { sourceId: 'v4', importedAt: '2026-12-08T16:55:00.000Z', counts: { words: 50 } },
        ],
      }),
    },
    echoLive: {
      view: () => ({
        dbPath: 'meta.sqlite',
        sourceRoot: 'sessions',
        enabled: true,
        running: false,
        stats: { lastAt: '2026-12-08T16:50:00.000Z', rounds: 3 },
      }),
    },
  });

  assert.equal(view.freshness.generatedAt, '2026-12-08T16:55:00.000Z');
  assert.equal(view.freshness.checkedAt, '2026-12-08T17:00:00.000Z');
  assert.equal(view.freshness.ageMs, 5 * 60 * 1000);

  // sync.stats.lastAt 更新时优先取更新的时间戳
  const view2 = echoAuthorityView({
    now,
    store: {
      echoSourceStatus: () => ({
        available: true,
        aligned: true,
        rows: [{ sourceId: 'dsh', importedAt: '2026-12-08T16:40:00.000Z' }],
      }),
    },
    echoLive: {
      view: () => ({
        dbPath: 'meta.sqlite',
        sourceRoot: 'sessions',
        enabled: true,
        running: false,
        stats: { lastAt: '2026-12-08T16:59:30.000Z' },
      }),
    },
  });
  assert.equal(view2.freshness.generatedAt, '2026-12-08T16:59:30.000Z');
  assert.equal(view2.freshness.ageMs, 30 * 1000);

  // 无时间戳保持 null
  const viewEmpty = echoAuthorityView({ now });
  assert.equal(viewEmpty.freshness.generatedAt, null);
  assert.equal(viewEmpty.freshness.ageMs, null);
});

// ============================================================================
// 4. update-checker.mjs (SemVer / Whitelist / Highlights / Mock Download / SHA256 / Apply)
// ============================================================================

test('Wave1-4a: update-checker SemVer, whitelist, highlights and SHA256SUMS parsing', () => {
  assert.equal(compareSemver('v2.5.0', '2.4.3'), 1);
  assert.equal(compareSemver('2.4.3', 'v2.4.3'), 0);
  assert.equal(compareSemver('2.5.0', '2.5.0-rc.1'), 1);
  assert.equal(compareSemver('2.5.0-beta.2', '2.5.0-beta.1'), 1);
  assert.equal(compareSemver('2.4.2', '2.4.3'), -1);

  assert.equal(isAllowedDownloadUrl('https://github.com/cyanwell/dsh-agent-soul/releases/download/v2.5.0/a.zip'), true);
  assert.equal(isAllowedDownloadUrl('https://api.github.com/repos/cyanwell/dsh-agent-soul/releases/latest'), true);
  assert.equal(isAllowedDownloadUrl('https://objects.githubusercontent.com/file.zip'), true);
  assert.equal(isAllowedDownloadUrl('https://release-assets.githubusercontent.com/file.zip'), true);
  // SSRF / 非法协议拦截
  assert.equal(isAllowedDownloadUrl('http://github.com/a.zip'), false);
  assert.equal(isAllowedDownloadUrl('https://evil.com/a.zip'), false);
  assert.equal(isAllowedDownloadUrl('https://github.com.evil.com/a.zip'), false);
  assert.equal(isAllowedDownloadUrl('http://127.0.0.1:7310/api/health'), false);

  const highlights = extractReleaseHighlights(`
## 更新亮点
- **零假死** Rust 内核指标后台轮询
* 修复 \`书房文件\` 无读数
1. 新增无痛检测更新接口
- 第四条 [文档](https://example.com)
- 第五条
- 第六条应被截断
  `, 5);
  assert.equal(highlights.length, 5);
  assert.equal(highlights[0], '零假死 Rust 内核指标后台轮询');
  assert.equal(highlights[1], '修复 书房文件 无读数');
  assert.equal(highlights[3], '第四条 文档');

  const sampleHash = 'a'.repeat(64);
  assert.equal(parseSha256Sums(`${sampleHash}  AgentSoul-2.5.0-portable.zip\n`, 'AgentSoul-2.5.0-portable.zip'), sampleHash);
  assert.equal(parseSha256Sums(`${sampleHash} *./AgentSoul-Setup-2.5.0.exe\n`, 'AgentSoul-Setup-2.5.0.exe'), sampleHash);
  assert.equal(parseSha256Sums(`${sampleHash}  other.zip\n`, 'missing.zip'), null);
});

test('Wave1-4b: update-checker ETag/cache, streaming mock download, SHA256 verify & tamper rejection, portable apply script', async () => {
  const dir = makeTmpDir('as-w1-upd-');
  const dataDir = path.join(dir, 'data');
  const installRoot = path.join(dir, 'install');
  fs.mkdirSync(dataDir, { recursive: true });
  fs.mkdirSync(installRoot, { recursive: true });
  fs.writeFileSync(path.join(installRoot, 'current.txt'), '2.4.3', 'utf8');

  const zipBytes = Buffer.from('PK\x03\x04MOCK-PORTABLE-ZIP-CONTENT-2.5.0-'.repeat(256));
  const goodSha = crypto.createHash('sha256').update(zipBytes).digest('hex');
  const badSha = '0'.repeat(64);
  let serveBadHash = false;
  let releaseHits = 0;

  let srv;
  srv = await startHttpServer((req, res) => {
    if (req.url === '/releases/latest') {
      releaseHits += 1;
      if (req.headers['if-none-match'] === '"etag-v250"') {
        res.writeHead(304, { ETag: '"etag-v250"' });
        return res.end();
      }
      const payload = {
        tag_name: 'v2.5.0',
        name: 'AgentSoul v2.5.0',
        html_url: 'https://github.com/cyanwell/dsh-agent-soul/releases/tag/v2.5.0',
        published_at: '2026-12-08T12:00:00Z',
        body: '- 优化 Rust 内核状态同步\n- 新增一键无痛更新',
        assets: [
          { name: 'AgentSoul-Setup-2.5.0.exe', size: 1024, browser_download_url: `${srv.baseUrl}/assets/AgentSoul-Setup-2.5.0.exe` },
          { name: 'AgentSoul-2.5.0-portable.zip', size: zipBytes.length, browser_download_url: `${srv.baseUrl}/assets/AgentSoul-2.5.0-portable.zip` },
          { name: 'SHA256SUMS.txt', size: 128, browser_download_url: `${srv.baseUrl}/assets/SHA256SUMS.txt` },
        ],
      };
      res.writeHead(200, { 'Content-Type': 'application/json', ETag: '"etag-v250"' });
      return res.end(JSON.stringify(payload));
    }
    if (req.url === '/assets/SHA256SUMS.txt') {
      const h = serveBadHash ? badSha : goodSha;
      res.writeHead(200, { 'Content-Type': 'text/plain' });
      return res.end(`${h}  AgentSoul-2.5.0-portable.zip\n`);
    }
    if (req.url === '/assets/AgentSoul-2.5.0-portable.zip') {
      res.writeHead(200, { 'Content-Type': 'application/zip', 'Content-Length': String(zipBytes.length) });
      return res.end(zipBytes);
    }
    res.writeHead(404);
    res.end();
  });

  const spawnedCalls = [];
  try {
    const checker = createUpdateChecker({
      dataDir,
      installRoot,
      currentVersion: '2.4.3',
      releaseUrl: `${srv.baseUrl}/releases/latest`,
      allowLocalhostForTest: true,
      applyLaunchDelayMs: 5,
      spawnProcess: (cmd, args, opts) => {
        spawnedCalls.push({ cmd, args, opts });
        return { unref() {} };
      },
    });

    // 1. 首次 check
    const r1 = await checker.checkUpdate({ force: false });
    assert.equal(r1.ok, true);
    assert.equal(r1.currentVersion, '2.4.3');
    assert.equal(r1.latestVersion, '2.5.0');
    assert.equal(r1.hasUpdate, true);
    assert.equal(r1.installMode, 'portable');
    assert.equal(r1.fromCache, false);
    assert.equal(r1.recommendedAsset?.name, 'AgentSoul-2.5.0-portable.zip');
    assert.equal(r1.setupAsset?.name, 'AgentSoul-Setup-2.5.0.exe');
    assert.equal(r1.sha256Asset?.name, 'SHA256SUMS.txt');
    assert.equal(r1.highlights.length, 2);
    assert.equal(releaseHits, 1);

    // 2. 内存缓存命中（不再请求远端）
    const r2 = await checker.checkUpdate({ force: false });
    assert.equal(r2.fromCache, true);
    assert.equal(releaseHits, 1);

    // 3. force=1 带 ETag 命中 304
    const r3 = await checker.checkUpdate({ force: true });
    assert.equal(r3.ok, true);
    assert.equal(r3.fromCache, true);
    assert.equal(releaseHits, 2);

    // 4. SHA256 篡改失败场景：必须删除损坏文件并置 error
    serveBadHash = true;
    const dlBad = await checker.startDownload({ version: '2.5.0', assetKind: 'portable' });
    assert.equal(dlBad.httpStatus, 200);
    await checker.waitForActiveDownload();
    const stBad = checker.getDownloadStatus();
    assert.equal(stBad.state, 'error');
    assert.equal(stBad.sha256Verified, false);
    assert.match(String(stBad.error), /SHA256/);
    assert.equal(fs.existsSync(stBad.filePath), false, 'corrupted file must be deleted');

    // 未通过校验时 apply 必须被拒绝 (409)
    const applyReject = await checker.applyUpdate({ mode: 'in_place', version: '2.5.0' });
    assert.equal(applyReject.httpStatus, 409);

    // 5. 正常 SHA256 下载并校验通过
    serveBadHash = false;
    const dlGood = await checker.startDownload({ version: '2.5.0', assetKind: 'portable' });
    assert.equal(dlGood.httpStatus, 200);
    await checker.waitForActiveDownload();
    const stGood = checker.getDownloadStatus();
    assert.equal(stGood.ok, true);
    assert.equal(stGood.state, 'ready');
    assert.equal(stGood.sha256Verified, true);
    assert.equal(stGood.progress, 1);
    assert.equal(stGood.downloadedBytes, zipBytes.length);
    assert.equal(fs.existsSync(stGood.filePath), true);

    // 6. open_folder 与 in_place（生成保留 data/ 的 PS1 脚本）
    const openRes = await checker.applyUpdate({ mode: 'open_folder', version: '2.5.0' });
    assert.equal(openRes.httpStatus, 200);
    assert.equal(openRes.body.shouldExitDesktop, false);

    const applyRes = await checker.applyUpdate({ mode: 'in_place', version: '2.5.0' });
    assert.equal(applyRes.httpStatus, 200);
    assert.equal(applyRes.body.shouldExitDesktop, true);
    assert.ok(fs.existsSync(applyRes.body.scriptPath), 'apply-portable-update.ps1 must be written');
    const ps1 = fs.readFileSync(applyRes.body.scriptPath, 'utf8');
    assert.match(ps1, /current\.txt/);
    assert.match(ps1, /AgentSoulNative\.exe/);
    assert.match(ps1, /data/);

    await waitMs(40);
    assert.ok(spawnedCalls.some((c) => c.cmd === 'powershell.exe'), 'powershell updater should be scheduled');
  } finally {
    await srv.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ============================================================================
// 5. server.mjs: ledger 配置回显/写入、/api/update/* HTTP 路由鉴权、/ 与 /dashboard 路由
// ============================================================================

test('Wave1-5: server exposes ledger config group, /api/update/* endpoints with write auth, and serves / & /dashboard cleanly', async () => {
  const dir = makeTmpDir('as-w1-srv-');
  const prevHome = process.env.AGENT_SOUL_HOME;
  process.env.AGENT_SOUL_HOME = dir;
  const dataDir = path.join(dir, 'data');
  fs.mkdirSync(dataDir, { recursive: true });
  const cfgPath = path.join(dir, 'config.json');
  fs.writeFileSync(cfgPath, JSON.stringify({ dataDir, ledger: { enabled: true, readonly: false, backend: 'sqlite' } }, null, 2), 'utf8');

  const store = new SessionStore(dataDir);
  const config = Object.assign({}, DEFAULTS, {
    dataDir,
    configFile: cfgPath,
    __managedTemp: true,
    host: '127.0.0.1',
    port: 0,
    ledger: { enabled: true, readonly: false, backend: 'sqlite', autoMigrateJsonl: true },
  });
  const stubLoop = {
    llm: { ready: () => false, protocol: 'openai', baseUrl: '', stats: () => ({ ready: false }) },
    systemPrompt: () => '',
  };
  const stubTools = { tools: new Map([['read_file', {}]]) };
  const stubPersona = { render: () => ({ text: '', used: 0, budget: 1000, dropped: [] }), stats: () => ({}) };

  const customUpdater = createUpdateChecker({
    dataDir,
    currentVersion: '2.4.3',
    fetch: async () => ({
      ok: true,
      status: 200,
      headers: { get: () => '"etag-1"' },
      json: async () => ({
        tag_name: 'v2.5.0',
        name: 'v2.5.0',
        html_url: 'https://github.com/cyanwell/dsh-agent-soul/releases/tag/v2.5.0',
        published_at: '2026-12-08T12:00:00Z',
        body: '- 新功能',
        assets: [],
      }),
    }),
  });

  const server = createServer({
    store,
    loop: stubLoop,
    tools: stubTools,
    config,
    bus: null,
    sched: null,
    persona: stubPersona,
    autonomy: null,
    ledger: null,
    control: null,
    degradation: null,
    updateChecker: customUpdater,
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  const base = `http://127.0.0.1:${port}`;
  const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();

  try {
    // 1. GET /api/config 包含 ledger.enabled
    const cfgRes = await fetch(`${base}/api/config`);
    assert.equal(cfgRes.status, 200);
    const cfgJson = await cfgRes.json();
    assert.equal(cfgJson.ok, true);
    const ledgerGroup = (cfgJson.groups || []).find((g) => g.id === 'ledger');
    assert.ok(ledgerGroup, 'ledger config group must be registered');
    const enabledField = ledgerGroup.fields.find((f) => f.key === 'ledger.enabled');
    assert.ok(enabledField, 'ledger.enabled field must exist');
    assert.equal(enabledField.type, 'bool');
    assert.equal(enabledField.value, true);

    // 2. POST /api/config 可修改 ledger.enabled 并读回一致
    const saveRes = await fetch(`${base}/api/config`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'x-soul-token': token },
      body: JSON.stringify({ patch: { 'ledger.enabled': false } }),
    });
    assert.equal(saveRes.status, 200);
    const saveJson = await saveRes.json();
    assert.equal(saveJson.ok, true);

    const cfgRes2 = await fetch(`${base}/api/config`);
    const cfgJson2 = await cfgRes2.json();
    const ledgerGroup2 = (cfgJson2.groups || []).find((g) => g.id === 'ledger');
    const enabledField2 = ledgerGroup2.fields.find((f) => f.key === 'ledger.enabled');
    assert.equal(enabledField2.value, false);

    // 3. GET /api/update/check & download-status 公开只读
    const updCheck = await fetch(`${base}/api/update/check`);
    assert.equal(updCheck.status, 200);
    const updJson = await updCheck.json();
    assert.equal(updJson.ok, true);
    assert.equal(updJson.hasUpdate, true);
    assert.equal(updJson.latestVersion, '2.5.0');

    const dlSt = await fetch(`${base}/api/update/download-status`);
    assert.equal(dlSt.status, 200);
    const dlStJson = await dlSt.json();
    assert.equal(dlStJson.state, 'idle');

    // 4. POST /api/update/download 无 token 必须 401；带 token 进入校验返回 404（mock release 无资产）
    const unauthDl = await fetch(`${base}/api/update/download`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ version: '2.5.0' }),
    });
    assert.equal(unauthDl.status, 401);

    const authDl = await fetch(`${base}/api/update/download`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'x-soul-token': token },
      body: JSON.stringify({ version: '2.5.0' }),
    });
    assert.equal(authDl.status, 404);

    // 5. GET / 与 GET /dashboard 直接 200，不再 302 跳回废弃星系
    const rootRes = await fetch(`${base}/?skipSetup=1`, { redirect: 'manual' });
    assert.equal(rootRes.status, 200);
    const dashRes = await fetch(`${base}/dashboard`, { redirect: 'manual' });
    assert.equal(dashRes.status, 200);
  } finally {
    if (prevHome === undefined) delete process.env.AGENT_SOUL_HOME;
    else process.env.AGENT_SOUL_HOME = prevHome;
    await new Promise((r) => server.close(() => r()));
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Wave1-4c: stable channel accepts formal v4main releases (v4.6.1) over older ASstable (v4.4.0) while still rejecting preview tags', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-w1-v4main-stable-'));
  try {
    const mockReleases = [
      {
        tag_name: 'v4.7.0-preview.1',
        name: 'AgentSoul v4.7.0-preview.1',
        draft: false,
        prerelease: false,
        target_commitish: 'v4main',
        html_url: 'https://github.com/cyanwell/dsh-agent-soul/releases/tag/v4.7.0-preview.1',
        published_at: '2026-12-25T01:00:00Z',
        assets: [],
      },
      {
        tag_name: 'v4.6.1',
        name: 'AgentSoul v4.6.1',
        draft: false,
        prerelease: false,
        target_commitish: 'v4main',
        html_url: 'https://github.com/cyanwell/dsh-agent-soul/releases/tag/v4.6.1',
        published_at: '2026-12-24T09:03:16Z',
        assets: [],
      },
      {
        tag_name: 'v4.4.0',
        name: 'AgentSoul v4.4.0',
        draft: false,
        prerelease: false,
        target_commitish: 'ASstable',
        html_url: 'https://github.com/cyanwell/dsh-agent-soul/releases/tag/v4.4.0',
        published_at: '2026-12-21T04:12:56Z',
        assets: [],
      },
    ];

    const checker = createUpdateChecker({
      dataDir: dir,
      currentVersion: '4.5.0',
      releaseApiUrl: 'https://api.github.com/repos/cyanwell/dsh-agent-soul/releases?per_page=100',
      fetch: async () => ({
        ok: true,
        status: 200,
        headers: { get: () => '"etag-v4main"' },
        json: async () => mockReleases,
      }),
    });

    const result = await checker.checkForUpdate({ force: true, channel: 'stable' });
    assert.equal(result.ok, true);
    assert.equal(result.latestVersion, '4.6.1');
    assert.equal(result.hasUpdate, true);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
