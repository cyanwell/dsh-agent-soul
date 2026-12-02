#!/usr/bin/env node
// tools/migrate-ledger-to-sqlite.mjs —— 《墨》账本无损迁移与退役 CLI（JSONL → SQLite mo_ledger）
// ============================================================================
// 用法：
//   node tools/migrate-ledger-to-sqlite.mjs --source <02-墨.jsonl> --db <meta.sqlite> [--apply] [--dry-run] [--no-retire] [--json]
//   node tools/migrate-ledger-to-sqlite.mjs --auto [--config <config.json>] [--apply] [--dry-run] [--no-retire] [--json]
//   node tools/migrate-ledger-to-sqlite.mjs --auto --inspect [--config <config.json>] [--json]
//
// 安全默认值：
//   · 默认 dry-run（不写库、不生成 .retired.json、不改权限），必须显式加 --apply 才真正落盘！
//   · 同时传入 --dry-run 与 --apply 时以安全侧（dry-run）为准。
//   · 绝不物理删除原始 JSONL 档案；退役仅写伴生 <source>.retired.json 凭据并尝试置只读。

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { loadConfig, appRoot } from '../src/config.mjs';
import { indexDbPath } from '../src/db/meta-path.mjs';
import {
  inspectLedgerMigration,
  migrateLedgerJsonlToSqlite,
} from '../src/db/ledger-migration.mjs';

const CLI_IMPORTER = 'migrate-ledger-to-sqlite/1';

const USAGE = [
  'Usage:',
  '  node tools/migrate-ledger-to-sqlite.mjs --source <jsonl> --db <meta.sqlite> [--apply] [--dry-run] [--no-retire] [--json]',
  '  node tools/migrate-ledger-to-sqlite.mjs --auto [--config <config.json>] [--apply] [--dry-run] [--no-retire] [--json]',
  '  node tools/migrate-ledger-to-sqlite.mjs --inspect [--auto | --source <jsonl> --db <meta.sqlite>] [--json]',
  '',
  'Safety:',
  '  Defaults to dry-run. Pass --apply explicitly to write SQLite and retire the JSONL archive.',
].join('\n');

export function parseCliArgs(argv) {
  const opts = {
    source: null,
    db: null,
    config: null,
    auto: false,
    apply: false,
    dryRun: false,
    noRetire: false,
    inspect: false,
    json: false,
    help: false,
  };
  const takesValue = { '--source': 'source', '--db': 'db', '--config': 'config' };

  for (let i = 0; i < argv.length; i += 1) {
    const a = String(argv[i]);
    if (takesValue[a]) {
      const v = argv[i + 1];
      if (v === undefined || String(v).startsWith('--')) {
        return { error: 'missing value for ' + a, code: 'USAGE_MISSING_ARG' };
      }
      opts[takesValue[a]] = String(v);
      i += 1;
    } else if (a === '--auto') {
      opts.auto = true;
    } else if (a === '--apply') {
      opts.apply = true;
    } else if (a === '--dry-run') {
      opts.dryRun = true;
    } else if (a === '--no-retire') {
      opts.noRetire = true;
    } else if (a === '--inspect') {
      opts.inspect = true;
    } else if (a === '--json') {
      opts.json = true;
    } else if (a === '--help' || a === '-h') {
      opts.help = true;
    } else {
      return { error: 'unknown argument: ' + a, code: 'USAGE_UNKNOWN_FLAG' };
    }
  }
  return { opts };
}

function collectAutoJsonlCandidates(cfg) {
  const out = [];
  const push = (p) => {
    if (!p || typeof p !== 'string' || !p.trim()) return;
    const abs = path.resolve(p);
    if (!out.some((x) => (process.platform === 'win32' ? x.toLowerCase() === abs.toLowerCase() : x === abs))) {
      out.push(abs);
    }
  };
  // 优先书房真账 <soul.root>/02-墨.jsonl，其次显式 config.ledger.file，再兜底 <dataDir>/ledger.jsonl
  if (cfg && cfg.soul && cfg.soul.root) push(path.join(cfg.soul.root, '02-墨.jsonl'));
  if (cfg && cfg.ledger && cfg.ledger.file) push(cfg.ledger.file);
  if (cfg && cfg.dataDir) push(path.join(cfg.dataDir, 'ledger.jsonl'));
  return out;
}

export async function runMigrateCli(argv) {
  const parsed = parseCliArgs(argv);
  if (parsed.error) {
    return {
      exitCode: 2,
      json: argv.includes('--json'),
      payload: { ok: false, code: parsed.code, message: parsed.error, usage: USAGE },
    };
  }
  const { opts } = parsed;
  if (opts.help) {
    return {
      exitCode: 0,
      json: opts.json,
      helpText: USAGE,
      payload: { ok: true, code: 'HELP', usage: USAGE },
    };
  }

  let dbPath = opts.db ? path.resolve(opts.db) : null;
  let sourceFile = opts.source ? path.resolve(opts.source) : null;
  let candidates = sourceFile ? [sourceFile] : [];
  let resolvedFrom = 'args';

  if (opts.auto) {
    const configPath = opts.config ? path.resolve(opts.config) : path.join(appRoot(), 'config.json');
    let cfg;
    try {
      cfg = loadConfig(configPath);
    } catch (err) {
      return {
        exitCode: 3,
        json: opts.json,
        payload: {
          ok: false,
          code: 'CONFIG_LOAD_FAILED',
          message: String((err && err.message) || err),
          configPath,
        },
      };
    }
    if (!dbPath) dbPath = path.resolve(indexDbPath(cfg));
    const autoCands = collectAutoJsonlCandidates(cfg);
    if (!sourceFile) {
      candidates = autoCands;
      sourceFile = autoCands.find((p) => fs.existsSync(p)) || null;
    } else {
      candidates = [sourceFile, ...autoCands.filter((p) => p !== sourceFile)];
    }
    resolvedFrom = 'config:' + configPath;
  }

  if (opts.inspect) {
    if (!dbPath && !candidates.length) {
      return {
        exitCode: 2,
        json: opts.json,
        payload: { ok: false, code: 'USAGE_MISSING_ARG', message: 'provide --auto or --db / --source for --inspect' },
      };
    }
    const report = inspectLedgerMigration({ dbPath, jsonlPaths: candidates });
    return {
      exitCode: report.ok ? 0 : 3,
      json: opts.json,
      payload: { ...report, mode: 'inspect', resolvedFrom },
    };
  }

  if (!dbPath) {
    return {
      exitCode: 2,
      json: opts.json,
      payload: { ok: false, code: 'USAGE_MISSING_ARG', message: 'missing required --db <meta.sqlite> (or use --auto)' },
    };
  }
  if (!sourceFile) {
    return {
      exitCode: 3,
      json: opts.json,
      payload: {
        ok: false,
        code: 'SOURCE_NOT_FOUND',
        message: opts.auto
          ? 'no existing JSONL ledger found via --auto config resolution'
          : 'missing required --source <jsonl> (or use --auto)',
        tried: candidates,
        dbPath,
        resolvedFrom,
      },
    };
  }

  // 安全侧默认 dry-run：必须显式传 --apply 且未传 --dry-run 才落盘
  const effectiveDryRun = opts.dryRun || !opts.apply;
  const result = await migrateLedgerJsonlToSqlite({
    dbPath,
    sourceFile,
    retire: !opts.noRetire,
    dryRun: effectiveDryRun,
    importer: CLI_IMPORTER,
  });

  const payload = {
    ...result,
    resolvedFrom,
    ...(effectiveDryRun && result.ok ? { hint: 'DRY-RUN: add --apply to commit migration to SQLite' } : {}),
  };

  let exitCode = 0;
  if (!result.ok) {
    if (result.code === 'MIGRATION_WRITE_FAILED' || result.code === 'MIGRATION_VERIFY_FAILED' || result.code === 'META_LOCK_BUSY') {
      exitCode = 4;
    } else {
      exitCode = 3;
    }
  }
  return { exitCode, json: opts.json, payload };
}

async function main() {
  const res = await runMigrateCli(process.argv.slice(2));
  if (res.helpText && !res.json) {
    process.stdout.write(res.helpText + '\n');
  } else {
    process.stdout.write((res.json ? JSON.stringify(res.payload) : JSON.stringify(res.payload, null, 2)) + '\n');
  }
  process.exitCode = res.exitCode;
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))) {
  main().catch((err) => {
    const out = { ok: false, code: 'INTERNAL', message: String((err && err.stack) || err) };
    process.stderr.write(JSON.stringify(out) + '\n');
    process.exitCode = 4;
  });
}
