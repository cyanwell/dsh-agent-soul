import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

import { handleThemesApi, listThemes, SOULTHEME_SCHEMA } from '../src/web/themes.mjs';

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

test('Wave4: top-level themes/ loads all 8 official + 3 community themes and registry.json is valid', () => {
  const regPath = path.resolve('themes', 'registry.json');
  assert.ok(fs.existsSync(regPath), 'themes/registry.json should exist');
  const reg = JSON.parse(fs.readFileSync(regPath, 'utf8'));
  assert.equal(reg.count, 11);
  assert.equal(reg.themes.filter((t) => t.official).length, 8);
  assert.equal(reg.themes.filter((t) => !t.official).length, 3);
  assert.equal(reg.maxGitThemeBytes, 2 * 1024 * 1024);
  for (const t of reg.themes) {
    assert.ok(t.sizeBytes <= reg.maxGitThemeBytes, `${t.id} exceeds 2MB limit`);
    assert.equal(t.wcagPass, true, `${t.id} must pass WCAG AA+`);
  }

  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-w4-themes-'));
  try {
    const listing = listThemes({ dataDir: tmp });
    assert.equal(listing.themes.length, 11);
    assert.ok(listing.themes.some((t) => t.id === 'abyssal-biolume'));
    assert.ok(listing.themes.some((t) => t.id === 'gemini-starcat'));
    assert.ok(listing.themes.some((t) => t.id === 'p3r-reload'));
    assert.ok(listing.themes.some((t) => t.id === 'horizon-porcelain'));
    assert.ok(listing.themes.some((t) => t.id === 'horizon-void'));
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('Wave4: package .soultheme, re-import with SHA256 verify, prepare-pr & validate-microrig', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-w4-pr-'));
  const { srv, base } = await startThemeServer(tmp);
  try {
    const templatePath = path.resolve('themes', '_template', 'manifest.json');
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
    const rigPath = path.resolve('native', 'agent-soul-desktop', 'assets', 'v22', 'themes', 'gemini-starcat', 'gemini-starcat.microrig');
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
