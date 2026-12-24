#!/usr/bin/env node
// tools/sync-themes-repo.mjs
// 将原生内置主题同步入顶层 themes/<slug>/（严禁覆盖 themes/p3r-glm DEC-001 #34E89E），校验 WCAG 2.1 + <= 2MB 社区 PR 体积红线 + 隐私路径零命中，并生成/校验 themes/registry.json。

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { evaluateThemeWcag, ID_RE } from '../src/web/themes.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');
const LEGACY_DIR = path.join(ROOT, 'src', 'web', 'themes');
const REPO_THEMES_DIR = path.join(ROOT, 'themes');
const MAX_PR_THEME_BYTES = 2 * 1024 * 1024;
const PRIVACY_PATH_RE = /(?:[A-Za-z]:\\Users\\[^\\/\s]+|\/Users\/[^/\s]+|\/home\/[^/\s]+)/i;

const DEC_001_THEME_ID = 'p3r-glm';
const DEC_001_ACCENT_HEX = '#34E89E';
const checkOnly = process.argv.includes('--check');

function dirSizeBytes(dir) {
  let total = 0;
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, ent.name);
    if (ent.isDirectory()) total += dirSizeBytes(full);
    else if (ent.isFile()) total += fs.statSync(full).size;
  }
  return total;
}

if (!checkOnly && fs.existsSync(LEGACY_DIR)) {
  fs.mkdirSync(REPO_THEMES_DIR, { recursive: true });
  for (const ent of fs.readdirSync(LEGACY_DIR, { withFileTypes: true })) {
    if (!ent.isDirectory() || ent.name.startsWith('_')) continue;
    // DEC-001 & SSOT guard: never overwrite p3r-glm or P3R cast manifests from legacy web theme dir
    if (ent.name === DEC_001_THEME_ID || ent.name.startsWith('p3r-')) continue;
    const srcDir = path.join(LEGACY_DIR, ent.name);
    const dstDir = path.join(REPO_THEMES_DIR, ent.name);
    fs.mkdirSync(dstDir, { recursive: true });
    for (const f of fs.readdirSync(srcDir, { withFileTypes: true })) {
      if (!f.isFile()) continue;
      // Do not copy generated CSS token sheets (e.g. ion.tokens.css) into themes/ pack dir
      if (f.name.endsWith('.css')) continue;
      const dstFile = path.join(dstDir, f.name);
      // Never overwrite an existing top-level themes/<slug>/manifest.json (authoritative repo pack)
      if (f.name === 'manifest.json' && fs.existsSync(dstFile)) continue;
      fs.copyFileSync(path.join(srcDir, f.name), dstFile);
    }
  }
}

const entries = [];
const errors = [];

for (const ent of fs.readdirSync(REPO_THEMES_DIR, { withFileTypes: true })) {
  if (!ent.isDirectory() || ent.name.startsWith('_') || ent.name.startsWith('.')) continue;
  const slug = ent.name;
  const dir = path.join(REPO_THEMES_DIR, slug);
  const manifestPath = path.join(dir, 'manifest.json');
  if (!fs.existsSync(manifestPath)) {
    errors.push(`${slug}: missing manifest.json`);
    continue;
  }
  const raw = fs.readFileSync(manifestPath, 'utf8');
  if (PRIVACY_PATH_RE.test(raw)) {
    errors.push(`${slug}: privacy path leak detected in manifest.json`);
  }
  let m;
  try {
    m = JSON.parse(raw.replace(/^\uFEFF/, ''));
  } catch (e) {
    errors.push(`${slug}: invalid JSON (${e.message})`);
    continue;
  }
  if (!ID_RE.test(slug) || m.id !== slug) {
    errors.push(`${slug}: folder name must match manifest.id (${m.id})`);
  }
  const totalBytes = dirSizeBytes(dir);
  if (totalBytes > MAX_PR_THEME_BYTES) {
    errors.push(`${slug}: total size ${totalBytes} exceeds 2MB git PR limit (move large .microrig to externalAssets)`);
  }
  const wcag = evaluateThemeWcag(m);
  if (slug === DEC_001_THEME_ID) {
    const accentPrimary = String(m?.tokens?.accent?.primary || '').trim().toUpperCase();
    if (accentPrimary !== DEC_001_ACCENT_HEX) {
      errors.push(`${slug}: DEC-001 violation (tokens.accent.primary=${accentPrimary || '<empty>'}, expected ${DEC_001_ACCENT_HEX})`);
    }
  }
  entries.push({
    id: m.id,
    codeNum: m.codeNum || '',
    name: m.name || m.id,
    shortLabel: m.shortLabel || m.id,
    author: m.author || 'AgentSoul',
    version: m.version || '1.0.0',
    colorScheme: m.colorScheme || 'dark',
    official: String(m.author || '').toLowerCase() === 'agentsoul',
    tags: Array.isArray(m.tags) ? m.tags : [],
    sizeBytes: totalBytes,
    wcagPass: Boolean(wcag && wcag.pass),
    path: `themes/${slug}/manifest.json`,
  });
}

entries.sort((a, b) => String(a.codeNum || 'ZZ').localeCompare(String(b.codeNum || 'ZZ')) || a.id.localeCompare(b.id));

if (errors.length) {
  console.error('Theme repo check FAILED:\n - ' + errors.join('\n - '));
  process.exit(1);
}

const registry = {
  schema: 'agentsoul.theme-registry/v1',
  maxGitThemeBytes: MAX_PR_THEME_BYTES,
  count: entries.length,
  themes: entries,
};

const registryPath = path.join(REPO_THEMES_DIR, 'registry.json');
const expectedRegistryText = JSON.stringify(registry, null, 2) + '\n';

if (checkOnly) {
  if (!fs.existsSync(registryPath)) {
    console.error('Theme repo check FAILED:\n - missing themes/registry.json (run node tools/sync-themes-repo.mjs)');
    process.exit(1);
  }
  const actualRegistryText = fs.readFileSync(registryPath, 'utf8').replace(/\r\n/g, '\n');
  if (actualRegistryText !== expectedRegistryText) {
    console.error('Theme repo check FAILED:\n - themes/registry.json is out of date with themes/ directories (run node tools/sync-themes-repo.mjs)');
    process.exit(1);
  }
} else {
  fs.writeFileSync(registryPath, expectedRegistryText, 'utf8');
}
const officialCount = entries.filter((e) => e.official).length;
const communityCount = entries.length - officialCount;
console.log(`Theme repo sync/check OK: ${entries.length} themes verified (${officialCount} official + ${communityCount} community).`);
