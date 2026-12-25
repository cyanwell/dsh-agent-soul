#!/usr/bin/env node
/**
 * tools/meta-sqlite-audit-and-slim.mjs
 *
 * Strictly read-only by default (--audit) metadata auditor and human-reproducible
 * slimming/indexing planner for AgentSoul meta.sqlite.
 *
 * Hard invariants:
 *   1. Default / --audit mode opens SQLite strictly readOnly: true and NEVER runs
 *      any full-table scan on echo_word_windows or echo_words (< 1s even on 18 GB DBs).
 *   2. --slim-plan prints a cold-backup-first, 100% human-reproducible SQL slimming
 *      and rollback plan. It NEVER mutates any database.
 *   3. --apply-index-only --db <path> idempotently creates
 *      idx_echo_word_windows_model_only ONLY when explicitly requested.
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { openDatabase } from '../src/db/engine.mjs';
import {
  ensureModelOnlyWindowIndex,
  MODEL_ONLY_WINDOW_INDEX_NAME,
  MODEL_ONLY_WINDOW_INDEX_SQL,
} from '../src/db/migration-016.mjs';

const LEGACY_DEAD_TABLES = Object.freeze(['echo_graph_nodes', 'echo_graph_edges']);

function readPragmaScalar(db, pragmaName) {
  try {
    const row = db.prepare(`PRAGMA ${pragmaName}`).get();
    if (!row || typeof row !== 'object') return null;
    if (Object.prototype.hasOwnProperty.call(row, pragmaName)) return row[pragmaName];
    const keys = Object.keys(row);
    return keys.length ? row[keys[0]] : null;
  } catch {
    return null;
  }
}

function tableExists(db, name) {
  try {
    const row = db
      .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?")
      .get(name);
    return Boolean(row && row.name === name);
  } catch {
    return false;
  }
}

function toReadOnlyUri(absPath) {
  // SQLite URI form: file:///D:/path/to/meta.sqlite?mode=ro
  const u = pathToFileURL(absPath);
  u.searchParams.set('mode', 'ro');
  return u.href;
}

function openReadOnlyStrict(absPath) {
  // Prefer strict readOnly URI mode; fall back to readOnly path if SQLite build disables URI filenames.
  try {
    return openDatabase(toReadOnlyUri(absPath), { readOnly: true });
  } catch {
    return openDatabase(absPath, { readOnly: true });
  }
}

function formatBytes(bytes) {
  const n = Number(bytes) || 0;
  if (n >= 1024 ** 3) return `${(n / (1024 ** 3)).toFixed(2)} GiB`;
  if (n >= 1024 ** 2) return `${(n / (1024 ** 2)).toFixed(2)} MiB`;
  if (n >= 1024) return `${(n / 1024).toFixed(2)} KiB`;
  return `${n} B`;
}

/**
 * Strictly read-only, zero-table-scan audit of meta.sqlite.
 * Safe to run on multi-GB production databases (< 1s).
 */
export function auditMetaSqlite(dbPath) {
  const startedAt = Date.now();
  if (!dbPath || typeof dbPath !== 'string' || !dbPath.trim()) {
    throw new Error('auditMetaSqlite requires a non-empty dbPath');
  }
  const absPath = path.resolve(dbPath);
  if (!fs.existsSync(absPath)) {
    throw new Error(`Database file not found: ${absPath}`);
  }
  const fileStat = fs.statSync(absPath);
  const walPath = `${absPath}-wal`;
  const shmPath = `${absPath}-shm`;
  const walBytes = fs.existsSync(walPath) ? fs.statSync(walPath).size : 0;
  const shmBytes = fs.existsSync(shmPath) ? fs.statSync(shmPath).size : 0;

  const db = openReadOnlyStrict(absPath);
  try {
    const pageSize = Number(readPragmaScalar(db, 'page_size')) || 0;
    const pageCount = Number(readPragmaScalar(db, 'page_count')) || 0;
    const freelistCount = Number(readPragmaScalar(db, 'freelist_count')) || 0;
    const journalMode = String(readPragmaScalar(db, 'journal_mode') || '');
    const logicalBytes = pageSize * pageCount;
    const freelistBytes = pageSize * freelistCount;
    const freelistPct = pageCount > 0 ? Math.round((freelistCount / pageCount) * 1000) / 10 : 0;

    let schemaVersion = 0;
    if (tableExists(db, 'schema_migrations')) {
      try {
        const r = db.prepare('SELECT MAX(version) AS v FROM schema_migrations').get();
        schemaVersion = Number(r && r.v) || 0;
      } catch { /* ignore */ }
    }

    let stat1 = [];
    if (tableExists(db, 'sqlite_stat1')) {
      try {
        stat1 = db
          .prepare('SELECT tbl, idx, stat FROM sqlite_stat1 ORDER BY tbl, idx')
          .all()
          .map((r) => ({
            table: String(r.tbl || ''),
            index: r.idx ? String(r.idx) : null,
            stat: String(r.stat || ''),
          }));
      } catch { /* ignore */ }
    }

    let vectorModels = [];
    if (tableExists(db, 'echo_vector_models')) {
      try {
        vectorModels = db
          .prepare(
            'SELECT model_key, model_id, model_revision, dimension, preprocess_spec, created_at FROM echo_vector_models ORDER BY created_at DESC',
          )
          .all()
          .map((r) => ({
            modelKey: String(r.model_key || ''),
            modelId: String(r.model_id || ''),
            modelRevision: String(r.model_revision || ''),
            dimension: Number(r.dimension) || 0,
            preprocessSpec: String(r.preprocess_spec || ''),
            createdAt: String(r.created_at || ''),
          }));
      } catch { /* ignore */ }
    }

    let indexSources = [];
    const sourceWarnings = [];
    if (tableExists(db, 'echo_index_sources')) {
      try {
        indexSources = db
          .prepare(
            'SELECT echo_source_id, source_path, source_version, namespace, generation, state, words_count, summaries_count, built_at, imported_at FROM echo_index_sources ORDER BY imported_at DESC',
          )
          .all()
          .map((r) => ({
            echoSourceId: String(r.echo_source_id || ''),
            sourcePath: String(r.source_path || ''),
            sourceVersion: String(r.source_version || ''),
            namespace: String(r.namespace || ''),
            generation: Number(r.generation) || 0,
            state: String(r.state || ''),
            wordsCount: Number(r.words_count) || 0,
            summariesCount: Number(r.summaries_count) || 0,
            builtAt: String(r.built_at || ''),
            importedAt: String(r.imported_at || ''),
          }));
      } catch { /* ignore */ }

      const committedSources = indexSources.filter((s) => s.state === 'committed');
      if (committedSources.length === 0 && indexSources.length > 0) {
        sourceWarnings.push('NO_COMMITTED_ECHO_INDEX_SOURCES: echo_index_sources has rows but none are state=committed');
      }
      for (const s of indexSources) {
        const isV4SelfLive = s.sourceVersion === 'v4-self-live'
          || s.echoSourceId.includes('v4-self-live')
          || s.sourcePath.includes('v4-self-live');
        if (isV4SelfLive && s.state !== 'committed') {
          sourceWarnings.push(`V4_SELF_LIVE_MISMATCH: source ${s.echoSourceId} (${s.sourceVersion}) has state=${s.state} (expected committed)`);
        } else if (isV4SelfLive && s.namespace !== 'v4log') {
          sourceWarnings.push(`V4_SELF_LIVE_MISMATCH: source ${s.echoSourceId} (${s.sourceVersion}) has namespace=${s.namespace} (expected v4log)`);
        } else if (s.state !== 'committed') {
          sourceWarnings.push(`NON_COMMITTED_SOURCE: source ${s.echoSourceId} (${s.sourceVersion}) has state=${s.state}`);
        }
      }
      // Also flag if echo_window_state references a source_id absent from committed echo_index_sources
      if (tableExists(db, 'echo_window_state')) {
        try {
          const wsSources = db
            .prepare('SELECT DISTINCT echo_source_id FROM echo_window_state')
            .all()
            .map((r) => String(r.echo_source_id || ''))
            .filter(Boolean);
          const committedSet = new Set(committedSources.map((s) => s.echoSourceId));
          for (const wsId of wsSources) {
            if (!committedSet.has(wsId)) {
              sourceWarnings.push(
                wsId.includes('v4-self-live')
                  ? `V4_SELF_LIVE_MISMATCH: echo_window_state references ${wsId} which is missing/uncommitted in echo_index_sources`
                  : `WINDOW_STATE_SOURCE_MISMATCH: echo_window_state references ${wsId} which is missing/uncommitted in echo_index_sources`,
              );
            }
          }
        } catch { /* ignore */ }
      }
    }

    const hasEchoWordWindowsTable = tableExists(db, 'echo_word_windows');
    const windowIndexes = hasEchoWordWindowsTable
      ? db
          .prepare("SELECT name, sql FROM sqlite_master WHERE type = 'index' AND tbl_name = 'echo_word_windows' ORDER BY name")
          .all()
          .map((r) => ({ name: String(r.name || ''), sql: r.sql ? String(r.sql) : null }))
      : [];
    const hasModelOnlyWindowIndex = windowIndexes.some((idx) => idx.name === MODEL_ONLY_WINDOW_INDEX_NAME);

    let modelOnlyQueryPlan = [];
    if (hasEchoWordWindowsTable) {
      try {
        modelOnlyQueryPlan = db
          .prepare('EXPLAIN QUERY PLAN SELECT 1 AS x FROM echo_word_windows WHERE model_key = ? LIMIT 1')
          .all('0'.repeat(64))
          .map((r) => String(r.detail || ''));
      } catch { /* ignore */ }
    }

    const legacyDeadTables = LEGACY_DEAD_TABLES.filter((t) => tableExists(db, t));

    const findings = [];
    if (hasEchoWordWindowsTable && !hasModelOnlyWindowIndex) {
      findings.push({
        severity: 'CRITICAL',
        code: 'MISSING_MODEL_ONLY_WINDOW_INDEX',
        detail: `Missing ${MODEL_ONLY_WINDOW_INDEX_NAME} on echo_word_windows; model_key-only queries risk full-table scan.`,
      });
    }
    for (const w of sourceWarnings) {
      findings.push({
        severity: w.startsWith('V4_SELF_LIVE_MISMATCH') ? 'HIGH' : 'MEDIUM',
        code: w.split(':')[0],
        detail: w,
      });
    }
    if (legacyDeadTables.length > 0) {
      findings.push({
        severity: 'MEDIUM',
        code: 'LEGACY_DEAD_TABLES_PRESENT',
        detail: `Legacy graph tables still present in meta.sqlite: ${legacyDeadTables.join(', ')}`,
      });
    }
    if (freelistPct >= 10) {
      findings.push({
        severity: 'MEDIUM',
        code: 'HIGH_FREELIST_FRAGMENTATION',
        detail: `Freelist occupies ${freelistPct}% (${formatBytes(freelistBytes)}) of database pages.`,
      });
    }

    return {
      ok: true,
      readOnly: true,
      dbPath: absPath,
      auditedAt: new Date().toISOString(),
      elapsedMs: Date.now() - startedAt,
      fileBytes: fileStat.size,
      walBytes,
      shmBytes,
      schemaVersion,
      pragmas: {
        pageSize,
        pageCount,
        freelistCount,
        journalMode,
        logicalBytes,
        freelistBytes,
        freelistPct,
      },
      sqliteStat1: stat1,
      vectorModels,
      indexSources,
      sourceWarnings,
      echoWordWindows: {
        tableExists: hasEchoWordWindowsTable,
        indexes: windowIndexes,
        hasModelOnlyWindowIndex,
        modelOnlyQueryPlan,
      },
      legacyDeadTables,
      findings,
    };
  } finally {
    db.close();
  }
}

/**
 * Generates a 100% human-reproducible, cold-backup-first SQL slimming & rollback plan.
 * Pure string generator — NEVER mutates any database.
 */
export function formatSlimPlan(audit) {
  const dbPath = audit.dbPath;
  const dir = path.dirname(dbPath);
  const base = path.basename(dbPath);
  const stamp = new Date().toISOString().replace(/[:.]/g, '-').slice(0, 19);
  const backupPath = path.join(dir, `${base}.backup.${stamp}`);
  const slimPath = path.join(dir, `${base}.slim.${stamp}`);

  const lines = [
    '========================================================================',
    'AgentSoul meta.sqlite · Cold-Backup-First Slimming & Indexing Plan',
    '========================================================================',
    `Target DB      : ${dbPath}`,
    `Current Size   : ${formatBytes(audit.fileBytes)} (WAL: ${formatBytes(audit.walBytes)}, Freelist: ${formatBytes(audit.pragmas.freelistBytes)} / ${audit.pragmas.freelistPct}%)`,
    `Schema Version : v${audit.schemaVersion}`,
    `Model-Only Idx : ${audit.echoWordWindows.hasModelOnlyWindowIndex ? 'PRESENT' : 'MISSING (CRITICAL)'}`,
    `Dead Tables    : ${audit.legacyDeadTables.length ? audit.legacyDeadTables.join(', ') : 'none'}`,
    '',
    'STEP 1 — Stop all writers (AgentSoul service / MCP server) before touching DB:',
    '  Verify zero processes hold meta.sqlite open before proceeding.',
    '',
    'STEP 2 — Create cold backup + SHA-256 checksum (MANDATORY rollback anchor):',
    `  Copy-Item -LiteralPath "${dbPath}" -Destination "${backupPath}"`,
    `  Get-FileHash -Algorithm SHA256 -LiteralPath "${dbPath}", "${backupPath}"`,
    '',
    'STEP 3 — Option A (Fast, non-destructive index-only fix, keeps DB size unchanged):',
    `  node tools/meta-sqlite-audit-and-slim.mjs --apply-index-only --db "${dbPath}"`,
    `  -- Equivalent raw SQL:`,
    `  ${MODEL_ONLY_WINDOW_INDEX_SQL}`,
    '',
    'STEP 4 — Option B (Full offline slimming into a NEW file via VACUUM INTO):',
    '  -- Run against a working copy or stopped DB:',
    `  PRAGMA busy_timeout = 30000;`,
    `  ${MODEL_ONLY_WINDOW_INDEX_SQL}`,
  ];

  if (audit.legacyDeadTables.length > 0) {
    lines.push('  -- Drop legacy dead graph tables (replaced by echo-graph.db):');
    for (const tbl of audit.legacyDeadTables) {
      lines.push(`  DROP TABLE IF EXISTS ${tbl};`);
    }
  } else {
    lines.push('  -- Legacy dead graph tables (echo_graph_nodes / echo_graph_edges): already absent.');
  }

  lines.push(
    '  -- Optional: inspect vectorModels in --audit output and delete retired model_key rows ONLY after verifying active tier.',
    `  ANALYZE;`,
    `  VACUUM INTO '${slimPath.replace(/'/g, "''")}';`,
    '',
    'STEP 5 — Independent verification on the slimmed copy BEFORE swapping:',
    `  node tools/meta-sqlite-audit-and-slim.mjs --audit --db "${slimPath}"`,
    `  -- Confirm: PRAGMA integrity_check = ok`,
    `  -- Confirm: EXPLAIN QUERY PLAN uses SEARCH echo_word_windows USING COVERING INDEX ${MODEL_ONLY_WINDOW_INDEX_NAME}`,
    '',
    'STEP 6 — Atomic swap (only after Step 5 passes):',
    `  Move-Item -LiteralPath "${dbPath}" -Destination "${dbPath}.pre-slim.${stamp}"`,
    `  Move-Item -LiteralPath "${slimPath}" -Destination "${dbPath}"`,
    '',
    'ROLLBACK — Exact deterministic rollback if anything looks off:',
    '  1. Stop AgentSoul service.',
    `  2. Copy-Item -Force -LiteralPath "${backupPath}" -Destination "${dbPath}"`,
    `  3. Remove stale "${dbPath}-wal" and "${dbPath}-shm" if present.`,
    `  4. Verify SHA-256 matches Step 2 backup hash and restart service.`,
    '========================================================================',
  );
  return lines.join('\n');
}

/**
 * Explicitly creates idx_echo_word_windows_model_only on dbPath (idempotent).
 * Only called when user explicitly passes --apply-index-only.
 */
export function applyModelOnlyIndex(dbPath) {
  if (!dbPath || typeof dbPath !== 'string' || !dbPath.trim()) {
    throw new Error('applyModelOnlyIndex requires a non-empty dbPath');
  }
  const absPath = path.resolve(dbPath);
  if (!fs.existsSync(absPath)) {
    throw new Error(`Database file not found: ${absPath}`);
  }
  const startedAt = Date.now();
  const db = openDatabase(absPath, { readOnly: false });
  try {
    db.exec('PRAGMA busy_timeout = 30000;');
    const result = ensureModelOnlyWindowIndex(db);
    let plan = [];
    if (result.tableExists) {
      plan = db
        .prepare('EXPLAIN QUERY PLAN SELECT 1 AS x FROM echo_word_windows WHERE model_key = ? LIMIT 1')
        .all('0'.repeat(64))
        .map((r) => String(r.detail || ''));
    }
    return {
      ok: true,
      dbPath: absPath,
      elapsedMs: Date.now() - startedAt,
      ...result,
      queryPlan: plan,
    };
  } finally {
    db.close();
  }
}

function parseCliArgs(argv) {
  const args = {
    db: null,
    audit: false,
    slimPlan: false,
    applyIndexOnly: false,
    json: false,
    help: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if (a === '--db' && argv[i + 1]) {
      args.db = argv[++i];
    } else if (a.startsWith('--db=')) {
      args.db = a.slice('--db='.length);
    } else if (a === '--audit') {
      args.audit = true;
    } else if (a === '--slim-plan') {
      args.slimPlan = true;
    } else if (a === '--apply-index-only') {
      args.applyIndexOnly = true;
    } else if (a === '--json') {
      args.json = true;
    } else if (a === '-h' || a === '--help') {
      args.help = true;
    }
  }
  if (!args.audit && !args.slimPlan && !args.applyIndexOnly) {
    args.audit = true;
  }
  return args;
}

function printUsage() {
  console.log([
    'Usage:',
    '  node tools/meta-sqlite-audit-and-slim.mjs --db <path> --audit [--json]',
    '  node tools/meta-sqlite-audit-and-slim.mjs --db <path> --slim-plan',
    '  node tools/meta-sqlite-audit-and-slim.mjs --db <path> --apply-index-only',
  ].join('\n'));
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));
if (isMain) {
  const args = parseCliArgs(process.argv.slice(2));
  if (args.help || !args.db) {
    printUsage();
    process.exit(args.help ? 0 : 1);
  }
  try {
    if (args.applyIndexOnly) {
      const res = applyModelOnlyIndex(args.db);
      console.log(JSON.stringify(res, null, 2));
    } else {
      const report = auditMetaSqlite(args.db);
      if (args.slimPlan) {
        console.log(formatSlimPlan(report));
      } else if (args.json) {
        console.log(JSON.stringify(report, null, 2));
      } else {
        console.log(JSON.stringify(report, null, 2));
      }
    }
  } catch (err) {
    console.error(`[meta-sqlite-audit-and-slim] ERROR: ${err && err.message ? err.message : err}`);
    process.exit(1);
  }
}
