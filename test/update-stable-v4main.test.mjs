import test from 'node:test';
import assert from 'node:assert/strict';
import { createUpdateChecker } from '../src/web/update-checker.mjs';

function release(tag_name, extra = {}) {
  return { tag_name, target_commitish: 'v4main', draft: false, prerelease: false, ...extra };
}

function checkerFor(payload) {
  return createUpdateChecker({ fetch: async () => Response.json(payload) });
}

test('stable compares v4main with legacy ASstable and still blocks a mismatched download', async () => {
  const checker = checkerFor([
    release('v4.4.0', { target_commitish: 'ASstable' }),
    release('v4.6.4', { assets: [{
      name: 'AgentSoul-Setup-4.6.4.exe',
      browser_download_url: 'https://github.com/cyanwell/dsh-agent-soul/releases/download/v4.6.4/AgentSoul-Setup-4.6.4.exe',
    }] }),
    release('v4.6.1'),
    release('v4.7.0-rc.1'),
    release('v4.8.0', { draft: true }),
    release('v4.9.0-beta.1', { prerelease: true }),
  ]);
  const stable = await checker.checkUpdate({ updateChannel: 'stable' });
  assert.equal(stable.latestVersion, '4.6.4');
  assert.equal(stable.setupAsset.name, 'AgentSoul-Setup-4.6.4.exe');
  const mismatch = await checker.startDownload({ version: '4.4.0', updateChannel: 'stable' });
  assert.equal(mismatch.httpStatus, 409);
  const preview = await checker.checkUpdate({ updateChannel: 'preview' });
  assert.equal(preview.latestVersion, '4.9.0-beta.1');
});

test('stable fallback excludes mislabeled v4main previews for both response shapes', async () => {
  const rc = release('v4.7.0-rc.1');
  for (const payload of [rc, [rc]]) {
    const result = await checkerFor(payload).checkUpdate({ updateChannel: 'stable' });
    assert.equal(result.ok, false);
    assert.ok(!result.latestVersion);
  }
});
