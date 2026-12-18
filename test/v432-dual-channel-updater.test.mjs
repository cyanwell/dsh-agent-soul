import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

import {
  DEFAULT_UPDATE_PREFS,
  UPDATE_PREFS_FILENAME,
  stripVersionPrefix,
  parseSemver,
  compareSemver,
  isPrereleaseVersion,
  loadUpdatePrefs,
  saveUpdatePrefsAtomic,
  parseUpstreamReleasesPayload,
  evaluateDualChannelUpdate,
  createDualChannelUpdater,
  createUpdateRouter,
} from '../src/update/dual-channel-updater.mjs';

function makeTmpDir(prefix = 'as-dual-updater-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeMockResponse(body, { status = 200, ok = status >= 200 && status < 300 } = {}) {
  const textBody = typeof body === 'string' ? body : JSON.stringify(body);
  return {
    ok,
    status,
    async text() {
      return textBody;
    },
    async json() {
      return JSON.parse(textBody);
    },
  };
}

function startRouterServer(router) {
  return new Promise((resolve, reject) => {
    const srv = http.createServer(async (req, res) => {
      try {
        const handled = await router(req, res);
        if (!handled) {
          res.writeHead(404, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: false, error: 'NOT_FOUND' }));
        }
      } catch (err) {
        if (!res.headersSent) {
          res.writeHead(500, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: false, error: String(err?.message || err) }));
        }
      }
    });
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address();
      resolve({
        baseUrl: `http://127.0.0.1:${addr.port}`,
        close: () => new Promise((r) => srv.close(() => r())),
      });
    });
  });
}

// ============================================================================
// 1. 严格 SemVer 解析与比较（稳定版 + 预发布版 + v 前缀）
// ============================================================================

test('SemVer: strict ordering across stable, prerelease, rc, and v-prefixed versions', () => {
  assert.equal(stripVersionPrefix('  vV4.3.2 '), '4.3.2');
  assert.equal(isPrereleaseVersion('4.3.2'), false);
  assert.equal(isPrereleaseVersion('v4.3.2-pre.1'), true);
  assert.equal(isPrereleaseVersion('4.2.9-pre'), true);

  const orderedAsc = [
    '4.2.9-pre',
    '4.3.1',
    '4.3.2-alpha.1',
    '4.3.2-beta.1',
    '4.3.2-pre',
    '4.3.2-pre.1',
    '4.3.2-pre.2',
    '4.3.2-pre.10',
    '4.3.2-rc.1',
    '4.3.2',
    '4.3.3-pre.1',
    '4.3.3',
  ];

  for (let i = 0; i < orderedAsc.length; i += 1) {
    assert.equal(compareSemver(orderedAsc[i], orderedAsc[i]), 0, `${orderedAsc[i]} == self`);
    for (let j = i + 1; j < orderedAsc.length; j += 1) {
      assert.equal(
        compareSemver(orderedAsc[i], orderedAsc[j]),
        -1,
        `expected ${orderedAsc[i]} < ${orderedAsc[j]}`,
      );
      assert.equal(
        compareSemver(orderedAsc[j], orderedAsc[i]),
        1,
        `expected ${orderedAsc[j]} > ${orderedAsc[i]}`,
      );
    }
  }

  // v 前缀与 +build 元数据不影响等价性
  assert.equal(compareSemver('v4.3.2', '4.3.2'), 0);
  assert.equal(compareSemver('V4.3.2-pre.1+sha.abc123', '4.3.2-pre.1'), 0);

  // 非法版本号返回 null
  assert.equal(parseSemver(''), null);
  assert.equal(parseSemver('4.3'), null);
  assert.equal(parseSemver('4.3.2-'), null);
  assert.equal(compareSemver('invalid', '4.3.2'), null);
});

// ============================================================================
// 2. 双轨策略：默认 enablePreviewUpdates=false 严格忽略预览版
// ============================================================================

test('Dual-channel policy: default enablePreviewUpdates=false ignores newer preview and only notifies on stable', () => {
  const latestStableSame = {
    channel: 'stable',
    channelTag: '[稳定版]',
    channelLabel: '稳定版',
    version: '4.3.1',
    tag: 'v4.3.1',
    name: 'AgentSoul v4.3.1',
    releaseUrl: 'https://github.com/cyanwell/dsh-agent-soul/releases/tag/v4.3.1',
    highlights: ['当前稳定版'],
  };
  const latestPreviewNewer = {
    channel: 'preview',
    channelTag: '[预览版]',
    channelLabel: '预览版',
    version: '4.3.2-pre.1',
    tag: 'v4.3.2-pre.1',
    name: 'AgentSoul v4.3.2-pre.1 Preview',
    releaseUrl: 'https://github.com/cyanwell/dsh-agent-soul/releases/tag/v4.3.2-pre.1',
    highlights: ['新预览特性'],
  };

  // 默认配置下（enablePreviewUpdates=false），遇到更新的 4.3.2-pre.1 必须完全忽略
  const resIgnorePreview = evaluateDualChannelUpdate({
    currentVersion: '4.3.1',
    prefs: DEFAULT_UPDATE_PREFS,
    latestStable: latestStableSame,
    latestPreview: latestPreviewNewer,
  });
  assert.equal(resIgnorePreview.activeChannel, 'stable');
  assert.equal(resIgnorePreview.enablePreviewUpdates, false);
  assert.equal(resIgnorePreview.hasUpdate, false);
  assert.equal(resIgnorePreview.shouldPopup, false);
  assert.equal(resIgnorePreview.recommendedRelease, null);

  // 当有更新的稳定版 4.3.2 时，立即提示稳定版
  const latestStableNewer = { ...latestStableSame, version: '4.3.2', tag: 'v4.3.2', name: 'AgentSoul v4.3.2 正式版' };
  const resStableUpdate = evaluateDualChannelUpdate({
    currentVersion: '4.3.1',
    prefs: DEFAULT_UPDATE_PREFS,
    latestStable: latestStableNewer,
    latestPreview: latestPreviewNewer,
  });
  assert.equal(resStableUpdate.hasUpdate, true);
  assert.equal(resStableUpdate.shouldPopup, true);
  assert.equal(resStableUpdate.recommendedRelease.version, '4.3.2');
  assert.equal(resStableUpdate.recommendedRelease.channel, 'stable');
  assert.equal(resStableUpdate.recommendedRelease.channelTag, '[稳定版]');
});

// ============================================================================
// 3. 双轨策略：开启 enablePreviewUpdates=true 通知预览版且正式版优先
// ============================================================================

test('Dual-channel policy: enablePreviewUpdates=true notifies preview with [预览版] tag and prefers stable 4.3.2 over 4.3.2-pre.1', () => {
  const stable431 = { channel: 'stable', version: '4.3.1', tag: 'v4.3.1', name: 'v4.3.1', highlights: [] };
  const stable432 = { channel: 'stable', version: '4.3.2', tag: 'v4.3.2', name: 'v4.3.2', highlights: ['正式稳定版'] };
  const preview432Pre1 = { channel: 'preview', version: '4.3.2-pre.1', tag: 'v4.3.2-pre.1', name: 'v4.3.2-pre.1', highlights: ['抢先预览'] };
  const preview433Pre1 = { channel: 'preview', version: '4.3.3-pre.1', tag: 'v4.3.3-pre.1', name: 'v4.3.3-pre.1', highlights: ['下一代预览'] };

  const prefs = { ...DEFAULT_UPDATE_PREFS, enablePreviewUpdates: true };

  // 场景 A：仅预览版 4.3.2-pre.1 比当前 4.3.1 新 -> 通知 [预览版]
  const onlyPreview = evaluateDualChannelUpdate({
    currentVersion: '4.3.1',
    prefs,
    latestStable: stable431,
    latestPreview: preview432Pre1,
  });
  assert.equal(onlyPreview.activeChannel, 'preview');
  assert.equal(onlyPreview.hasUpdate, true);
  assert.equal(onlyPreview.shouldPopup, true);
  assert.equal(onlyPreview.recommendedRelease.version, '4.3.2-pre.1');
  assert.equal(onlyPreview.recommendedRelease.channel, 'preview');
  assert.equal(onlyPreview.recommendedRelease.channelTag, '[预览版]');

  // 场景 B：正式版 4.3.2 与预览版 4.3.2-pre.1 同在 -> 稳定版 4.3.2 严格优先！
  const stableBeatsPre = evaluateDualChannelUpdate({
    currentVersion: '4.3.1',
    prefs,
    latestStable: stable432,
    latestPreview: preview432Pre1,
  });
  assert.equal(stableBeatsPre.hasUpdate, true);
  assert.equal(stableBeatsPre.shouldPopup, true);
  assert.equal(stableBeatsPre.recommendedRelease.version, '4.3.2');
  assert.equal(stableBeatsPre.recommendedRelease.channel, 'stable');
  assert.equal(stableBeatsPre.recommendedRelease.channelTag, '[稳定版]');

  // 场景 C：预览版 4.3.3-pre.1 严格高于稳定版 4.3.2 -> 推荐 [预览版] 4.3.3-pre.1
  const previewAheadOfStable = evaluateDualChannelUpdate({
    currentVersion: '4.3.1',
    prefs,
    latestStable: stable432,
    latestPreview: preview433Pre1,
  });
  assert.equal(previewAheadOfStable.hasUpdate, true);
  assert.equal(previewAheadOfStable.recommendedRelease.version, '4.3.3-pre.1');
  assert.equal(previewAheadOfStable.recommendedRelease.channel, 'preview');
  assert.equal(previewAheadOfStable.recommendedRelease.channelTag, '[预览版]');
});

// ============================================================================
// 4. 忽略版本（dismissedVersion）抑制当前弹窗并在下一版本恢复弹窗
// ============================================================================

test('Dismissed version suppresses shouldPopup for that version and pops up again for the next version', () => {
  const stable432 = { channel: 'stable', version: '4.3.2', tag: 'v4.3.2', name: 'v4.3.2', highlights: [] };
  const stable433 = { channel: 'stable', version: '4.3.3', tag: 'v4.3.3', name: 'v4.3.3', highlights: [] };

  const dismissedPrefs = { ...DEFAULT_UPDATE_PREFS, dismissedVersion: 'v4.3.2' };

  const on432 = evaluateDualChannelUpdate({
    currentVersion: '4.3.1',
    prefs: dismissedPrefs,
    latestStable: stable432,
  });
  assert.equal(on432.hasUpdate, true);
  assert.equal(on432.dismissed, true);
  assert.equal(on432.shouldPopup, false);

  const on433 = evaluateDualChannelUpdate({
    currentVersion: '4.3.1',
    prefs: dismissedPrefs,
    latestStable: stable433,
  });
  assert.equal(on433.hasUpdate, true);
  assert.equal(on433.dismissed, false);
  assert.equal(on433.shouldPopup, true);
  assert.equal(on433.recommendedRelease.version, '4.3.3');
});

// ============================================================================
// 5. 多源降级、离线与畸形 JSON 容错 + 偏好文件损坏容错
// ============================================================================

test('Upstream parser + fallback resilience: version.json -> releases-channels -> GitHub API & offline safety', async () => {
  const dir = makeTmpDir('as-dual-fallback-');
  try {
    // 5a. 偏好文件损坏 JSON 时安全回退默认偏好
    const prefsFile = path.join(dir, UPDATE_PREFS_FILENAME);
    fs.writeFileSync(prefsFile, '{broken-json!!!', 'utf8');
    const fallbackPrefs = loadUpdatePrefs(prefsFile);
    assert.deepEqual(fallbackPrefs, DEFAULT_UPDATE_PREFS);

    // 5b. 验证 version.json（含 channels）解析且继承顶层 highlights
    const parsedVersionJson = parseUpstreamReleasesPayload({
      version: '4.3.2',
      tag: 'v4.3.2',
      highlights: ['亮点 A', '亮点 B'],
      channels: {
        stable: { version: '4.3.2', tag: 'v4.3.2', branch: 'ASstable', name: 'AgentSoul v4.3.2' },
        preview: { version: '4.3.3-pre.1', tag: 'v4.3.3-pre.1', branch: 'v4main', name: 'AgentSoul v4.3.3-pre.1' },
      },
    });
    assert.equal(parsedVersionJson.latestStable.version, '4.3.2');
    assert.deepEqual(parsedVersionJson.latestStable.highlights, ['亮点 A', '亮点 B']);
    assert.equal(parsedVersionJson.latestPreview.version, '4.3.3-pre.1');
    assert.equal(parsedVersionJson.latestPreview.channelTag, '[预览版]');

    // 5c. 源 1 畸形 JSON -> 源 2 HTTP 503 -> 源 3 GitHub Releases API 成功回退
    const seenUrls = [];
    const fallbackUpdater = createDualChannelUpdater({
      dataDir: dir,
      currentVersion: '4.3.1',
      cacheTtlMs: 0,
      sources: [
        'https://agentsoul.ink/version.json',
        'https://agentsoul.ink/api/releases-channels',
        'https://api.github.com/repos/cyanwell/dsh-agent-soul/releases?per_page=30',
      ],
      fetchImpl: async (url) => {
        seenUrls.push(url);
        if (url.endsWith('/version.json')) {
          return makeMockResponse('<html>not json</html>', { status: 200 });
        }
        if (url.includes('/api/releases-channels')) {
          return makeMockResponse({ ok: false }, { status: 503 });
        }
        return makeMockResponse([
          {
            tag_name: 'v4.3.4-draft',
            draft: true,
            prerelease: false,
            target_commitish: 'ASstable',
          },
          {
            tag_name: 'v4.3.2-pre.2',
            name: 'AgentSoul v4.3.2-pre.2',
            draft: false,
            prerelease: true,
            target_commitish: 'v4main',
            html_url: 'https://github.com/cyanwell/dsh-agent-soul/releases/tag/v4.3.2-pre.2',
            body: '- 预览更新 1\n- 预览更新 2',
            assets: [],
          },
          {
            tag_name: 'v4.3.2',
            name: 'AgentSoul v4.3.2 稳定版',
            draft: false,
            prerelease: false,
            target_commitish: 'ASstable',
            html_url: 'https://github.com/cyanwell/dsh-agent-soul/releases/tag/v4.3.2',
            body: '- 稳定更新 1',
            assets: [
              {
                name: 'AgentSoul-Setup-4.3.2.exe',
                browser_download_url: 'https://github.com/cyanwell/dsh-agent-soul/releases/download/v4.3.2/AgentSoul-Setup-4.3.2.exe',
              },
            ],
          },
        ]);
      },
    });

    const checkRes = await fallbackUpdater.checkForUpdates({ force: true });
    assert.equal(seenUrls.length, 3);
    assert.equal(checkRes.ok, true);
    assert.equal(checkRes.source, 'https://api.github.com/repos/cyanwell/dsh-agent-soul/releases?per_page=30');
    assert.equal(checkRes.latestStable.version, '4.3.2');
    assert.equal(checkRes.latestPreview.version, '4.3.2-pre.2');
    assert.equal(checkRes.hasUpdate, true);
    assert.equal(checkRes.shouldPopup, true);
    assert.equal(checkRes.recommendedRelease.channelTag, '[稳定版]');
    assert.deepEqual(checkRes.recommendedRelease.highlights, ['稳定更新 1']);

    // 5d. 全离线场景：全部源抛网络错误，绝不崩溃，返回结构化失败对象
    const offlineUpdater = createDualChannelUpdater({
      dataDir: dir,
      currentVersion: '4.3.1',
      cacheTtlMs: 0,
      sources: ['https://agentsoul.ink/version.json', 'https://agentsoul.ink/api/releases-channels'],
      fetchImpl: async () => {
        throw new Error('ENOTFOUND agentsoul.ink');
      },
    });
    const offlineRes = await offlineUpdater.checkForUpdates({ force: true });
    assert.equal(offlineRes.ok, false);
    assert.equal(offlineRes.hasUpdate, false);
    assert.equal(offlineRes.shouldPopup, false);
    assert.match(offlineRes.error, /ENOTFOUND/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ============================================================================
// 6. HTTP Router 端到端测试（GET/POST /api/update/prefs, /check, /dismiss）
// ============================================================================

test('HTTP router: GET/POST /api/update/prefs, GET /api/update/check, POST /api/update/dismiss + atomic persistence', async () => {
  const dir = makeTmpDir('as-dual-router-');
  let upstreamPayload = {
    ok: true,
    version: '4.3.1',
    tag: 'v4.3.1',
    channels: {
      stable: {
        version: '4.3.1',
        tag: 'v4.3.1',
        branch: 'ASstable',
        name: 'AgentSoul v4.3.1 正式稳定版',
        releaseUrl: 'https://github.com/cyanwell/dsh-agent-soul/releases/tag/v4.3.1',
      },
      preview: {
        version: '4.3.2-pre.1',
        tag: 'v4.3.2-pre.1',
        branch: 'v4main',
        name: 'AgentSoul v4.3.2-pre.1 预览版',
        releaseUrl: 'https://github.com/cyanwell/dsh-agent-soul/releases/tag/v4.3.2-pre.1',
        highlights: ['新增双轨更新检测'],
      },
    },
  };

  const router = createUpdateRouter({
    dataDir: dir,
    currentVersion: '4.3.1',
    cacheTtlMs: 0,
    sources: ['https://agentsoul.ink/version.json'],
    fetchImpl: async () => makeMockResponse(upstreamPayload),
  });

  const srv = await startRouterServer(router);
  try {
    // 6a. GET /api/update/prefs 默认值
    const rPrefs0 = await fetch(`${srv.baseUrl}/api/update/prefs`);
    assert.equal(rPrefs0.status, 200);
    const jPrefs0 = await rPrefs0.json();
    assert.equal(jPrefs0.ok, true);
    assert.equal(jPrefs0.currentVersion, '4.3.1');
    assert.equal(jPrefs0.activeChannel, 'stable');
    assert.equal(jPrefs0.prefs.enablePreviewUpdates, false);
    assert.equal(jPrefs0.prefs.autoCheckOnStartup, true);
    assert.equal(jPrefs0.prefs.dismissedVersion, null);

    // 6b. 默认模式下 GET /api/update/check 忽略 4.3.2-pre.1
    const rCheck0 = await fetch(`${srv.baseUrl}/api/update/check`);
    assert.equal(rCheck0.status, 200);
    const jCheck0 = await rCheck0.json();
    assert.equal(jCheck0.ok, true);
    assert.equal(jCheck0.activeChannel, 'stable');
    assert.equal(jCheck0.enablePreviewUpdates, false);
    assert.equal(jCheck0.hasUpdate, false);
    assert.equal(jCheck0.shouldPopup, false);
    assert.equal(jCheck0.latestPreview.version, '4.3.2-pre.1');

    // 6c. POST /api/update/prefs 开启 enablePreviewUpdates=true 并原子落盘
    const rPrefs1 = await fetch(`${srv.baseUrl}/api/update/prefs`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ enablePreviewUpdates: true }),
    });
    assert.equal(rPrefs1.status, 200);
    const jPrefs1 = await rPrefs1.json();
    assert.equal(jPrefs1.ok, true);
    assert.equal(jPrefs1.activeChannel, 'preview');
    assert.equal(jPrefs1.prefs.enablePreviewUpdates, true);
    assert.equal(jPrefs1.prefs.channel, 'preview');

    // 验证磁盘原子持久化且无残留 .tmp 文件
    const filesInDir = fs.readdirSync(dir);
    assert.ok(filesInDir.includes(UPDATE_PREFS_FILENAME));
    assert.equal(filesInDir.some((f) => f.endsWith('.tmp')), false);
    const persisted = JSON.parse(fs.readFileSync(path.join(dir, UPDATE_PREFS_FILENAME), 'utf8'));
    assert.equal(persisted.enablePreviewUpdates, true);
    assert.equal(persisted.channel, 'preview');

    // 6d. 开启预览版后 GET /api/update/check 立即提示 [预览版] 4.3.2-pre.1
    const rCheck1 = await fetch(`${srv.baseUrl}/api/update/check?force=1`);
    const jCheck1 = await rCheck1.json();
    assert.equal(jCheck1.ok, true);
    assert.equal(jCheck1.hasUpdate, true);
    assert.equal(jCheck1.shouldPopup, true);
    assert.equal(jCheck1.dismissed, false);
    assert.equal(jCheck1.recommendedRelease.version, '4.3.2-pre.1');
    assert.equal(jCheck1.recommendedRelease.channelTag, '[预览版]');

    // 6e. POST /api/update/dismiss 忽略 4.3.2-pre.1 -> shouldPopup 变为 false
    const rDismiss = await fetch(`${srv.baseUrl}/api/update/dismiss`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ version: '4.3.2-pre.1' }),
    });
    assert.equal(rDismiss.status, 200);
    const jDismiss = await rDismiss.json();
    assert.equal(jDismiss.ok, true);
    assert.equal(jDismiss.dismissedVersion, '4.3.2-pre.1');

    const rCheck2 = await fetch(`${srv.baseUrl}/api/update/check?force=1`);
    const jCheck2 = await rCheck2.json();
    assert.equal(jCheck2.hasUpdate, true);
    assert.equal(jCheck2.dismissed, true);
    assert.equal(jCheck2.shouldPopup, false);

    // 6f. 下一版本 4.3.2 正式版发布后 -> 恢复弹窗且优先推荐 [稳定版] 4.3.2
    upstreamPayload = {
      ...upstreamPayload,
      version: '4.3.2',
      tag: 'v4.3.2',
      channels: {
        ...upstreamPayload.channels,
        stable: {
          version: '4.3.2',
          tag: 'v4.3.2',
          branch: 'ASstable',
          name: 'AgentSoul v4.3.2 正式稳定版',
          releaseUrl: 'https://github.com/cyanwell/dsh-agent-soul/releases/tag/v4.3.2',
        },
      },
    };
    const rCheck3 = await fetch(`${srv.baseUrl}/api/update/check?force=1`);
    const jCheck3 = await rCheck3.json();
    assert.equal(jCheck3.hasUpdate, true);
    assert.equal(jCheck3.dismissed, false);
    assert.equal(jCheck3.shouldPopup, true);
    assert.equal(jCheck3.recommendedRelease.version, '4.3.2');
    assert.equal(jCheck3.recommendedRelease.channelTag, '[稳定版]');

    // 6g. 校验非法请求参数、非匹配路径与持久化助手
    const rBad = await fetch(`${srv.baseUrl}/api/update/prefs`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ enablePreviewUpdates: 'yes' }),
    });
    assert.equal(rBad.status, 400);

    const rBadJson = await fetch(`${srv.baseUrl}/api/update/prefs`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: '{invalid',
    });
    assert.equal(rBadJson.status, 400);

    const rUnmatched = await fetch(`${srv.baseUrl}/api/other/route`);
    assert.equal(rUnmatched.status, 404);

    // 6h. 直接验证 saveUpdatePrefsAtomic 往返一致性
    const directSaved = saveUpdatePrefsAtomic(path.join(dir, 'nested', UPDATE_PREFS_FILENAME), {
      channel: 'stable',
      autoCheckOnStartup: false,
      dismissedVersion: 'v4.3.2',
    });
    assert.equal(directSaved.enablePreviewUpdates, false);
    assert.equal(directSaved.autoCheckOnStartup, false);
    assert.equal(directSaved.dismissedVersion, '4.3.2');
    assert.deepEqual(loadUpdatePrefs(path.join(dir, 'nested', UPDATE_PREFS_FILENAME)), directSaved);
  } finally {
    await srv.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
