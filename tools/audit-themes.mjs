#!/usr/bin/env node
// AgentSoul v4.0 Theme 3-Redline Audit CLI (R1 Hardened)
// Usage:
//   node tools/audit-themes.mjs --profile community --all [--json]
//   node tools/audit-themes.mjs --profile local --theme obsidian-prism [--json]
//   node tools/audit-themes.mjs --profile community <path-to-manifest-or-soultheme> [--json]

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  ALLOWED_AUDIT_PROFILES,
  SUPPORTED_SOULTHEME_SCHEMAS,
  THEME_AUDIT_SCHEMA,
  THEME_AUDIT_RULESET_VERSION,
  parseJsonRejectDuplicateKeys,
  auditThemeManifest,
  auditSoulthemePackage,
} from '../src/web/theme-audit.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');
const REGISTRY_PATH = path.join(REPO_ROOT, 'themes', 'registry.json');

function parseArgs(argv) {
  const opts = {
    profile: 'community',
    all: false,
    json: false,
    themeId: null,
    files: [],
    help: false,
    unknownArgs: [],
  };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--help' || arg === '-h') {
      opts.help = true;
    } else if (arg === '--all') {
      opts.all = true;
    } else if (arg === '--json') {
      opts.json = true;
    } else if (arg === '--profile') {
      if (i + 1 >= argv.length || argv[i + 1].startsWith('-')) {
        opts.unknownArgs.push('--profile (missing value)');
      } else {
        opts.profile = String(argv[++i]).trim().toLowerCase();
      }
    } else if (arg.startsWith('--profile=')) {
      opts.profile = arg.slice('--profile='.length).trim().toLowerCase();
    } else if (arg === '--theme') {
      if (i + 1 >= argv.length || argv[i + 1].startsWith('-')) {
        opts.unknownArgs.push('--theme (missing value)');
      } else {
        opts.themeId = String(argv[++i]).trim();
      }
    } else if (arg.startsWith('--theme=')) {
      opts.themeId = arg.slice('--theme='.length).trim();
    } else if (arg === '--file') {
      if (i + 1 >= argv.length || argv[i + 1].startsWith('-')) {
        opts.unknownArgs.push('--file (missing value)');
      } else {
        opts.files.push(argv[++i]);
      }
    } else if (arg.startsWith('-')) {
      opts.unknownArgs.push(arg);
    } else {
      opts.files.push(arg);
    }
  }
  return opts;
}

function readJsonStrict(filePath) {
  const raw = fs.readFileSync(filePath, 'utf8');
  return parseJsonRejectDuplicateKeys(raw);
}

function loadRegistryThemes() {
  if (!fs.existsSync(REGISTRY_PATH)) {
    throw new Error('themes/registry.json not found');
  }
  const reg = readJsonStrict(REGISTRY_PATH);
  const items = Array.isArray(reg.themes) ? reg.themes : [];
  if (items.length === 0) {
    throw new Error('themes/registry.json contains zero themes');
  }
  if (typeof reg.count === 'number' && reg.count !== items.length) {
    throw new Error(`themes/registry.json count (${reg.count}) does not match themes.length (${items.length})`);
  }
  const seenIds = new Set();
  const mapped = [];
  for (const entry of items) {
    const id = typeof entry?.id === 'string' ? entry.id.trim() : '';
    if (!id) throw new Error('themes/registry.json contains an entry with empty id');
    if (seenIds.has(id)) throw new Error(`themes/registry.json contains duplicate theme id: "${id}"`);
    seenIds.add(id);
    if (typeof entry?.path !== 'string' || !entry.path.trim()) {
      throw new Error(`themes/registry.json entry "${id}" missing path`);
    }
    const manifestPath = path.resolve(REPO_ROOT, entry.path);
    mapped.push({
      id,
      official: Boolean(entry.official),
      manifestPath,
      themeDir: path.dirname(manifestPath),
    });
  }
  return mapped;
}

function formatTextSummary(summary) {
  const lines = [];
  lines.push(`AgentSoul Theme Audit v${summary.rulesetVersion} [profile=${summary.profile}]`);
  lines.push(`Checked: ${summary.total} | Passed: ${summary.passed} | Failed: ${summary.failed} | Blocking Issues: ${summary.blockingIssuesCount}`);
  lines.push('');
  for (const r of summary.results) {
    const tag = r.ok ? 'PASS' : 'FAIL';
    const minText = r.metrics?.wcag?.minRatio != null ? r.metrics.wcag.minRatio.toFixed(2) : '-';
    const minBorder = r.metrics?.borders?.minBorderRatio != null ? r.metrics.borders.minBorderRatio.toFixed(3) : '-';
    lines.push(`  [${tag}] ${r.themeId || r.target} (text>=${minText}:1, border>=${minBorder}:1, blockers=${r.blockingIssues.length}, advisories=${r.advisories.length}, render=${r.redlines?.responsiveRender || 'pending'})`);
    for (const issue of r.blockingIssues) {
      lines.push(`         [BLOCKER][${issue.redline}] ${issue.code} @ ${issue.path}: ${issue.message}`);
    }
  }
  return lines.join('\n');
}

function run() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help) {
    console.log('Usage: node tools/audit-themes.mjs [--profile community|local|package|draft|flagship] [--all] [--theme <id>] [--json] [file...]');
    process.exit(0);
  }

  if (opts.unknownArgs.length > 0) {
    console.error(`Unknown or invalid CLI argument(s): ${opts.unknownArgs.join(', ')}`);
    process.exit(2);
  }

  if (!ALLOWED_AUDIT_PROFILES.includes(opts.profile)) {
    console.error(`Invalid --profile "${opts.profile}". Allowed: ${ALLOWED_AUDIT_PROFILES.join(', ')}`);
    process.exit(2);
  }

  if (!opts.all && !opts.themeId && opts.files.length === 0) {
    opts.all = true;
  }

  const results = [];

  if (opts.all || opts.themeId) {
    let registryThemes;
    try {
      registryThemes = loadRegistryThemes();
    } catch (err) {
      console.error(`Registry consistency check failed: ${err.message}`);
      process.exit(1);
    }

    const selected = opts.themeId
      ? registryThemes.filter((t) => t.id === opts.themeId)
      : registryThemes;

    if (opts.themeId && selected.length === 0) {
      console.error(`Registered theme not found: ${opts.themeId}`);
      process.exit(2);
    }

    for (const item of selected) {
      let manifest;
      try {
        manifest = readJsonStrict(item.manifestPath);
      } catch (err) {
        results.push({
          target: path.relative(REPO_ROOT, item.manifestPath).replace(/\\/g, '/'),
          ok: false,
          status: 'fail',
          themeId: item.id,
          profile: opts.profile,
          blockingIssues: [{
            code: err.code === 'JSON_DUPLICATE_KEY' ? 'R2_JSON_DUPLICATE_KEY' : 'CLI_MANIFEST_PARSE_FAILED',
            redline: 'R2',
            severity: 'blocker',
            path: '/',
            message: err.message,
          }],
          advisories: [],
          redlines: { readability: 'fail', security: 'fail', responsive: 'fail', responsiveStatic: 'fail', responsiveRender: 'pending' },
          metrics: {},
          manifestDigest: null,
        });
        continue;
      }

      const report = auditThemeManifest(manifest, {
        profile: opts.profile,
        themeDir: item.themeDir,
        allowBuiltinId: true,
      });

      // P2-05: Registry ID vs manifest.id consistency check
      if (String(manifest?.id || '').trim() !== item.id) {
        report.blockingIssues.push({
          code: 'R2_REGISTRY_ID_MISMATCH',
          redline: 'R2',
          severity: 'blocker',
          path: '/id',
          actual: manifest?.id || null,
          expected: item.id,
          message: `Registry id "${item.id}" does not match manifest.id "${manifest?.id}"`,
        });
        report.ok = false;
        report.status = 'fail';
        report.redlines.security = 'fail';
        if (report.summary) report.summary.blockers = report.blockingIssues.length;
      }

      results.push({
        target: path.relative(REPO_ROOT, item.manifestPath).replace(/\\/g, '/'),
        ...report,
      });
    }
  }

  for (const rawFile of opts.files) {
    const absPath = path.resolve(process.cwd(), rawFile);
    if (!fs.existsSync(absPath)) {
      results.push({
        target: rawFile,
        ok: false,
        status: 'fail',
        themeId: null,
        profile: opts.profile,
        blockingIssues: [{
          code: 'CLI_FILE_NOT_FOUND',
          redline: 'R2',
          severity: 'blocker',
          path: '/',
          message: `File not found: ${rawFile}`,
        }],
        advisories: [],
        redlines: { readability: 'fail', security: 'fail', responsive: 'fail', responsiveStatic: 'fail', responsiveRender: 'pending' },
        metrics: {},
        manifestDigest: null,
      });
      continue;
    }

    let parsed;
    try {
      parsed = readJsonStrict(absPath);
    } catch (err) {
      results.push({
        target: rawFile,
        ok: false,
        status: 'fail',
        themeId: null,
        profile: opts.profile,
        blockingIssues: [{
          code: err.code === 'JSON_DUPLICATE_KEY' ? 'R2_JSON_DUPLICATE_KEY' : 'CLI_JSON_PARSE_FAILED',
          redline: 'R2',
          severity: 'blocker',
          path: '/',
          message: err.message,
        }],
        advisories: [],
        redlines: { readability: 'fail', security: 'fail', responsive: 'fail', responsiveStatic: 'fail', responsiveRender: 'pending' },
        metrics: {},
        manifestDigest: null,
      });
      continue;
    }

    const isPackage = parsed && typeof parsed === 'object' && SUPPORTED_SOULTHEME_SCHEMAS.includes(parsed.schema);
    const report = isPackage
      ? auditSoulthemePackage(parsed, { profile: opts.profile })
      : auditThemeManifest(parsed, {
          profile: opts.profile,
          themeDir: path.basename(absPath) === 'manifest.json' ? path.dirname(absPath) : undefined,
        });
    results.push({
      target: rawFile,
      ...report,
    });
  }

  if (results.length === 0) {
    console.error('No themes were audited (empty target set).');
    process.exit(1);
  }

  const passed = results.filter((r) => r.ok).length;
  const failed = results.length - passed;
  const blockingIssuesCount = results.reduce((sum, r) => sum + (r.blockingIssues?.length || 0), 0);

  const summary = {
    schema: THEME_AUDIT_SCHEMA,
    rulesetVersion: THEME_AUDIT_RULESET_VERSION,
    ok: failed === 0 && results.length > 0,
    profile: opts.profile,
    total: results.length,
    passed,
    failed,
    blockingIssuesCount,
    results,
  };

  if (opts.json) {
    console.log(JSON.stringify(summary, null, 2));
  } else {
    console.log(formatTextSummary(summary));
  }

  process.exit(summary.ok ? 0 : 1);
}

run();
