import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { fileURLToPath } from 'node:url';

import { handleThemesApi, listThemes, SOULTHEME_SCHEMA } from '../src/web/themes.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

const P3R_CHARACTER_IDS = [
  'p3r-gemini',
  'p3r-deepseek',
  'p3r-gpt',
  'p3r-claude',
  'p3r-kimi',
  'p3r-qwen',
  'p3r-minimax',
  'p3r-grok',
  'p3r-glm',
];

function startThemeServer(dataDir) {
  const srv = http.createServer(async (req, res) => {
    const url = new URL(req.url, 'http://127.0.0.1');
    const handled = await handleThemesApi(req, res, url.pathname, { dataDir });
    if (!handled) {
      res.writeHead(404);
      res.end('not found');
    }
  });
  return new Promise((resolve) => {
    srv.listen(0, '127.0.0.1', () => resolve({ srv, base: `http://127.0.0.1:${srv.address().port}` }));
  });
}

test('Wave4: top-level themes/ loads all 25 themes (13 official + 12 community incl. 9 P3R characters) and registry.json is valid', async () => {
  const regPath = path.join(REPO_ROOT, 'themes', 'registry.json');
  assert.ok(fs.existsSync(regPath), 'themes/registry.json should exist');
  const reg = JSON.parse(fs.readFileSync(regPath, 'utf8'));
  assert.equal(reg.count, 25);
  assert.equal(reg.themes.filter((t) => t.official).length, 13);
  assert.equal(reg.themes.find((t) => t.id === "agentsoul-ion").official, true);
  assert.equal(reg.themes.filter((t) => !t.official).length, 12);
  assert.equal(reg.maxGitThemeBytes, 2 * 1024 * 1024);
  for (const t of reg.themes) {
    assert.ok(t.sizeBytes <= reg.maxGitThemeBytes, `${t.id} exceeds 2MB limit`);
    assert.equal(t.wcagPass, true, `${t.id} must pass WCAG AA+`);
  }

  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-w4-themes-'));
  const { srv, base } = await startThemeServer(tmp);
  try {
    const listing = listThemes({ dataDir: tmp });
    assert.equal(listing.themes.length, 25);
    assert.equal(listing.state.activeThemeId, "agentsoul-ion");
    assert.ok(listing.themes.some((t) => t.id === 'abyssal-biolume'));
    assert.ok(listing.themes.some((t) => t.id === 'gemini-starcat'));
    assert.ok(listing.themes.some((t) => t.id === 'p3r-reload'));
    assert.ok(listing.themes.some((t) => t.id === 'horizon-porcelain'));
    assert.ok(listing.themes.some((t) => t.id === 'horizon-void'));
    assert.ok(listing.themes.some((t) => t.id === 'tide-letter-r2'));
    assert.ok(listing.themes.some((t) => t.id === 'endfield-industrial' && t.surface?.style === 'tactical-hud'));
    assert.ok(listing.themes.some((t) => t.id === 'weave-linen-day'));
    assert.ok(listing.themes.some((t) => t.id === 'weave-indigo-night'));
    for (const pid of ['p3r-reload', ...P3R_CHARACTER_IDS]) {
      const diskManifest = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'themes', pid, 'manifest.json'), 'utf8'));
      assert.equal(diskManifest.backdrop?.fit, 'negative-space', `${pid} should declare backdrop.fit="negative-space"`);
      assert.match(String(diskManifest.backdrop?.negativeSpaceColor || ''), /^#[0-9a-fA-F]{6}$/, `${pid} should declare hex negativeSpaceColor`);
      if (pid === 'p3r-glm') {
        assert.equal(diskManifest.tokens?.accent?.primary, '#34E89E', 'DEC-001: p3r-glm accent must stay #34E89E');
      }
      if (pid === 'p3r-reload') {
        assert.equal(diskManifest.tokens?.border?.strokeStrong, '#4C74B7', 'p3r-reload strokeStrong must match SSOT #4C74B7');
      }
    }
    for (const pid of P3R_CHARACTER_IDS) {
      const found = listing.themes.find((t) => t.id === pid);
      assert.ok(found, `missing P3R character theme ${pid}`);
      assert.ok(found.backdrop && found.backdrop.image === 'backdrop.webp', `${pid} should reference backdrop.webp`);
      const assetRes = await fetch(`${base}/api/themes/asset/${pid}/backdrop.webp`);
      assert.equal(assetRes.status, 200, `${pid} backdrop.webp HTTP status should be 200`);
      assert.equal(assetRes.headers.get('content-type'), 'image/webp');
      const buf = Buffer.from(await assetRes.arrayBuffer());
      assert.ok(buf.length > 1024, `${pid} backdrop.webp should be non-empty`);
    }

    // Switching active theme to any of the 9 P3R character themes works cleanly
    const swRes = await fetch(`${base}/api/themes/active`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ activeThemeId: 'p3r-deepseek' }),
    });
    assert.equal(swRes.status, 200);
    const swJson = await swRes.json();
    assert.equal(swJson.ok, true);
    assert.equal(swJson.state.activeThemeId, 'p3r-deepseek');
  } finally {
    await new Promise((resolve) => srv.close(resolve));
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('Wave4: package .soultheme, re-import with SHA256 verify, prepare-pr & validate-microrig', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-w4-pr-'));
  const { srv, base } = await startThemeServer(tmp);
  try {
    const templatePath = path.join(REPO_ROOT, 'themes', '_template', 'manifest.json');
    const tpl = JSON.parse(fs.readFileSync(templatePath, 'utf8'));
    tpl.id = 'starlight-mint';
    tpl.name = '星光薄荷 · Starlight Mint';
    tpl.author = 'community-tester';

    // 1. Package to .soultheme
    const pkgRes = await fetch(`${base}/api/themes/package`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ manifest: tpl }),
    });
    assert.equal(pkgRes.status, 200);
    const pkgJson = await pkgRes.json();
    assert.equal(pkgJson.ok, true);
    assert.equal(pkgJson.prEligible, true);
    assert.ok(fs.existsSync(pkgJson.filePath));
    const savedPkg = JSON.parse(fs.readFileSync(pkgJson.filePath, 'utf8'));
    assert.equal(savedPkg.schema, SOULTHEME_SCHEMA);

    // 2. Tampered .soultheme must be rejected on import
    const tampered = structuredClone(savedPkg);
    tampered.manifest.name = 'Tampered Name';
    const badImp = await fetch(`${base}/api/themes/import`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(tampered),
    });
    assert.equal(badImp.status, 400);

    // 3. Valid .soultheme imports cleanly
    const okImp = await fetch(`${base}/api/themes/import`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(savedPkg),
    });
    assert.equal(okImp.status, 200);
    const okImpJson = await okImp.json();
    assert.equal(okImpJson.ok, true);
    assert.equal(okImpJson.id, 'starlight-mint');

    // 4. Prepare PR folder & link
    const prRes = await fetch(`${base}/api/themes/prepare-pr`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ id: 'starlight-mint' }),
    });
    assert.equal(prRes.status, 200);
    const prJson = await prRes.json();
    assert.equal(prJson.ok, true);
    assert.equal(prJson.withinGitLimit, true);
    assert.ok(fs.existsSync(path.join(prJson.themeDir, 'manifest.json')));
    assert.ok(fs.existsSync(prJson.prTemplatePath));
    assert.ok(prJson.githubPrUrl.includes('cyanwell/dsh-agent-soul/compare/v4main'));

    // 5. Validate a real bundled .microrig v4 (Proposal D)
    const rigPath = path.join(REPO_ROOT, 'native', 'agent-soul-desktop', 'assets', 'v22', 'themes', 'gemini-starcat', 'gemini-starcat.microrig');
    if (fs.existsSync(rigPath)) {
      const rigRes = await fetch(`${base}/api/themes/validate-microrig`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ filePath: rigPath }),
      });
      assert.equal(rigRes.status, 200);
      const rigJson = await rigRes.json();
      assert.equal(rigJson.ok, true);
      assert.equal(rigJson.schemaVersion, 4);
      assert.equal(rigJson.privacyClean, true);
      assert.equal(rigJson.requiresExternalHosting, true);
      assert.ok(rigJson.poseCount >= 6);
      assert.ok(rigJson.transitionClipCount >= 12);
    }
  } finally {
    await new Promise((resolve) => srv.close(resolve));
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
