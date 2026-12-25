#!/usr/bin/env node
// tools/audit-meta-sqlite-bloat.mjs —— 3FS-prep strictly READ-ONLY meta.sqlite bloat auditor
//
// 安全铁律：
//   1. 默认 --dry-run，且硬拒一切写/删/压缩参数（--vacuum / --prune / --delete / --write 等）；
//   2. 以只读模式打开 SQLite（readOnly: true + PRAGMA query_only = ON），绝不修改 meta.sqlite / WAL / SHM；
//   3. 绝不执行全表 dbstat 扫描或全量 BLOB 读取 —— 仅走 sqlite_master、PRAGMA 与覆盖索引计数，
//      确保在 18GB+ 生产库上也能快速、低内存安全完成审计。

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { openDatabase } from '../src/db/engine.mjs';
import { resolveMetaDbPath } from '../src/db/meta-path.mjs';

const DEFAULT_ACTIVE_MODEL = 'qwen3-0.6b';
const ROW_INDEX_OVERHEAD_BYTES = 180;
const FORBIDDEN_MUTATION_FLAGS = new Set([
  '--vacuum',
  '--prune',
  '--delete',
  '--write',
  '--apply',
  '--fix',
  '--clean',
  '--drop',
  '--execute',
  '--no-dry-run',
]);

const KEY_TABLES = Object.freeze([
  'echo_index_sources',
  'echo_words',
  'echo_summaries',
  'echo_vector_models',
  'echo_word_windows',
  'echo_word_vectors',
  'mo_ledger',
  'mo_ledger_supersede',
  'echo_hygiene_quarantine',
]);

const BYTES_PER_MB = 1024 * 1024;
const BYTES_PER_GB = 1024 * 1024 * 1024;

function formatBytes(bytes) {
  const n = Math.max(0, Number(bytes) || 0);
  return {
    bytes: n,
    mb: Number((n / BYTES_PER_MB).toFixed(2)),
    gb: Number((n / BYTES_PER_GB).toFixed(4)),
  };
}

function statSizeOrZero(filePath) {
  try {
    const st = fs.statSync(filePath);
    return st.isFile() ? Number(st.size) : 0;
  } catch {
    return 0;
  }
}

export function isModelActive(modelRow, activeModelSpec = DEFAULT_ACTIVE_MODEL) {
  const spec = String(activeModelSpec || DEFAULT_ACTIVE_MODEL).trim().toLowerCase();
  if (!spec || !modelRow) return false;
  const id = String(modelRow.model_id || '').toLowerCase();
  const key = String(modelRow.model_key || '').toLowerCase();
  const rev = String(modelRow.model_revision || '').toLowerCase();
  if (key === spec || id === spec || id.includes(spec)) return true;
  // Support shorthand like "qwen3-0.6b" matching "Qwen/Qwen3-Embedding-0.6B" or "qwen3-embedding-0.6b"
  if (spec === 'qwen3-0.6b') {
    return /qwen3[-_/a-z0-9]*0\.6b/.test(id) || /qwen3[-_/a-z0-9]*0\.6b/.test(rev);
  }
  const tokens = spec.split(/[-_/\s]+/).filter((t) => t.length >= 2);
  return tokens.length > 0 && tokens.every((t) => id.includes(t));
}

function tableExists(db, name) {
  const row = db
    .prepare("SELECT name FROM sqlite_master WHERE type IN ('table', 'view') AND name = ?")
    .get(name);
  return Boolean(row && row.name === name);
}

function safeScalarCount(db, sql, params = []) {
  try {
    const row = db.prepare(sql).get(...params);
    const val = row ? Number(Object.values(row)[0]) : 0;
    return Number.isFinite(val) ? val : 0;
  } catch {
    return null;
  }
}

/**
 * Strictly read-only audit of meta.sqlite bloat (never mutates DB, never runs full dbstat scan).
 */
export function auditMetaSqliteBloat(options = {}) {
  const t0 = Date.now();
  const dbPath = path.resolve(String(options.dbPath || resolveMetaDbPath({})));
  const activeModel = String(options.activeModel || DEFAULT_ACTIVE_MODEL).trim() || DEFAULT_ACTIVE_MODEL;
  const skipCounts = options.skipCounts === true;

  if (!fs.existsSync(dbPath)) {
    return {
      ok: false,
      dryRun: true,
      readOnly: true,
      code: 'META_DB_NOT_FOUND',
      error: `meta.sqlite not found at ${dbPath}`,
      dbPath,
    };
  }

  const fileBytes = statSizeOrZero(dbPath);
  const walBytes = statSizeOrZero(`${dbPath}-wal`);
  const shmBytes = statSizeOrZero(`${dbPath}-shm`);
  const totalDiskBytes = fileBytes + walBytes + shmBytes;

  let db;
  try {
    db = openDatabase(dbPath, { readOnly: true });
    db.exec('PRAGMA query_only = ON');
    db.exec('PRAGMA busy_timeout = 2000');

    const pageSize = Number(db.prepare('PRAGMA page_size').get()?.page_size || 0);
    const pageCount = Number(db.prepare('PRAGMA page_count').get()?.page_count || 0);
    const freelistCount = Number(db.prepare('PRAGMA freelist_count').get()?.freelist_count || 0);
    const journalMode = String(db.prepare('PRAGMA journal_mode').get()?.journal_mode || 'unknown');
    const autoVacuum = Number(db.prepare('PRAGMA auto_vacuum').get()?.auto_vacuum || 0);

    const allocatedBytes = pageSize * pageCount;
    const freelistBytes = pageSize * freelistCount;

    const existingTables = new Set(
      db.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").all().map((r) => String(r.name)),
    );

    const tableRowCounts = {};
    for (const tbl of KEY_TABLES) {
      if (!existingTables.has(tbl)) {
        tableRowCounts[tbl] = null;
        continue;
      }
      tableRowCounts[tbl] = skipCounts ? 'skipped' : safeScalarCount(db, `SELECT COUNT(*) FROM "${tbl}"`);
    }

    const sources = existingTables.has('echo_index_sources')
      ? db.prepare('SELECT echo_source_id, namespace, state, words_count, summaries_count, generation FROM echo_index_sources ORDER BY echo_source_id').all()
      : [];

    const models = existingTables.has('echo_vector_models')
      ? db.prepare('SELECT model_key, model_id, model_revision, dimension, created_at FROM echo_vector_models ORDER BY created_at').all()
      : [];

    const hasWindows = existingTables.has('echo_word_windows');
    const hasWordVectors = existingTables.has('echo_word_vectors');
    const modelBreakdown = [];
    let activeWindowRows = 0;
    let activeWindowEstBytes = 0;
    let legacyWindowRows = 0;
    let legacyWindowEstBytes = 0;
    let legacyWordVectorRows = 0;
    let legacyWordVectorEstBytes = 0;

    // Use covering index (echo_source_id, model_key, ...) per source/model so we never
    // read vector_blob payloads or run a slow full dbstat scan on an 18GB+ database.
    const countWinBySrcModel = (hasWindows && !skipCounts)
      ? db.prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE echo_source_id = ? AND model_key = ?')
      : null;
    const countVecByModel = (hasWordVectors && !skipCounts)
      ? db.prepare('SELECT COUNT(*) AS n FROM echo_word_vectors WHERE model_key = ?')
      : null;

    for (const m of models) {
      const dim = Number(m.dimension) || 0;
      const blobBytesPerRow = dim * 4;
      const active = isModelActive(m, activeModel);

      let windowRows = 0;
      const bySource = {};
      if (countWinBySrcModel && sources.length > 0) {
        for (const s of sources) {
          const cnt = Number(countWinBySrcModel.get(s.echo_source_id, m.model_key)?.n || 0);
          if (cnt > 0) {
            bySource[s.echo_source_id] = cnt;
            windowRows += cnt;
          }
        }
      } else if (hasWindows && !skipCounts) {
        windowRows = safeScalarCount(db, 'SELECT COUNT(*) AS n FROM echo_word_windows WHERE model_key = ?', [m.model_key]) || 0;
      }

      const wordVecRows = countVecByModel ? Number(countVecByModel.get(m.model_key)?.n || 0) : 0;
      const windowPayloadBytes = windowRows * blobBytesPerRow;
      const windowEstTotalBytes = windowRows * (blobBytesPerRow + ROW_INDEX_OVERHEAD_BYTES);
      const wordVecPayloadBytes = wordVecRows * blobBytesPerRow;
      const wordVecEstTotalBytes = wordVecRows * (blobBytesPerRow + ROW_INDEX_OVERHEAD_BYTES);

      if (active) {
        activeWindowRows += windowRows;
        activeWindowEstBytes += windowEstTotalBytes;
      } else {
        legacyWindowRows += windowRows;
        legacyWindowEstBytes += windowEstTotalBytes;
        legacyWordVectorRows += wordVecRows;
        legacyWordVectorEstBytes += wordVecEstTotalBytes;
      }

      modelBreakdown.push({
        modelKey: String(m.model_key),
        modelId: String(m.model_id),
        modelRevision: String(m.model_revision || ''),
        dimension: dim,
        classification: active ? 'active' : 'legacy_abandoned',
        windowRows,
        windowPayload: formatBytes(windowPayloadBytes),
        windowEstimatedTotal: formatBytes(windowEstTotalBytes),
        wordVectorRows: wordVecRows,
        wordVectorPayload: formatBytes(wordVecPayloadBytes),
        wordVectorEstimatedTotal: formatBytes(wordVecEstTotalBytes),
        bySource,
      });
    }

    const legacyModels = modelBreakdown.filter((m) => m.classification === 'legacy_abandoned');
    const activeModels = modelBreakdown.filter((m) => m.classification === 'active');

    const totalReclaimableBytes = freelistBytes + legacyWindowEstBytes + legacyWordVectorEstBytes + walBytes;
    const reclaimablePlan = {
      executed: false,
      mode: 'dry-run-read-only',
      fromFreelist: formatBytes(freelistBytes),
      fromLegacyWindowVectors: formatBytes(legacyWindowEstBytes),
      fromLegacyWordVectors: formatBytes(legacyWordVectorEstBytes),
      fromWalTruncation: formatBytes(walBytes),
      estimatedTotalReclaimable: formatBytes(totalReclaimableBytes),
      estimatedPostCompactSize: formatBytes(Math.max(0, totalDiskBytes - totalReclaimableBytes)),
      steps: [
        '1. Stop live core/vectorizers and take an offline backup copy of meta.sqlite (verify checksum).',
        legacyModels.length > 0
          ? `2. Delete ${legacyModels.length} legacy abandoned model_key(s) (${legacyModels.map((m) => m.modelId).join(', ')}) from echo_word_windows / echo_word_vectors offline (keep active ${activeModel}).`
          : `2. No legacy abandoned model_key rows detected for active model "${activeModel}".`,
        '3. Run offline VACUUM (with >= 1.1x free disk space) and PRAGMA integrity_check; or migrate window vectors to split vectors.sqlite for 3FS.',
      ],
    };

    return {
      ok: true,
      dryRun: true,
      readOnly: true,
      fastMode: true,
      usedDbstatScan: false,
      dbPath,
      activeModelSpec: activeModel,
      files: {
        main: formatBytes(fileBytes),
        wal: formatBytes(walBytes),
        shm: formatBytes(shmBytes),
        totalDisk: formatBytes(totalDiskBytes),
      },
      sqlite: {
        pageSize,
        pageCount,
        freelistCount,
        freelistRatio: pageCount > 0 ? Number((freelistCount / pageCount).toFixed(4)) : 0,
        journalMode,
        autoVacuum,
        allocated: formatBytes(allocatedBytes),
        freelist: formatBytes(freelistBytes),
      },
      tableRowCounts,
      sources: sources.map((s) => ({
        echoSourceId: s.echo_source_id,
        namespace: s.namespace,
        state: s.state,
        generation: Number(s.generation),
        wordsCount: Number(s.words_count),
        summariesCount: Number(s.summaries_count),
      })),
      models: modelBreakdown,
      summary: {
        activeModelCount: activeModels.length,
        legacyModelCount: legacyModels.length,
        activeWindowRows,
        activeWindowEstimated: formatBytes(activeWindowEstBytes),
        legacyWindowRows,
        legacyWindowEstimated: formatBytes(legacyWindowEstBytes),
        legacyWordVectorRows,
        legacyWordVectorEstimated: formatBytes(legacyWordVectorEstBytes),
      },
      reclaimablePlan,
      elapsedMs: Date.now() - t0,
    };
  } finally {
    try { db?.close(); } catch {}
  }
}

export function parseAuditArgs(argv) {
  let dbPath = null;
  let activeModel = DEFAULT_ACTIVE_MODEL;
  let json = false;
  let skipCounts = false;
  let dryRun = true;

  for (let i = 0; i < argv.length; i += 1) {
    const arg = String(argv[i] || '').trim();
    if (!arg) continue;
    if (FORBIDDEN_MUTATION_FLAGS.has(arg.toLowerCase())) {
      return { error: `Refusing mutation flag "${arg}": audit-meta-sqlite-bloat.mjs is strictly read-only (--dry-run).` };
    }
    if (arg === '--dry-run') {
      dryRun = true;
    } else if (arg === '--json') {
      json = true;
    } else if (arg === '--skip-counts') {
      skipCounts = true;
    } else if (arg === '--db' && argv[i + 1]) {
      dbPath = argv[++i];
    } else if (arg.startsWith('--db=')) {
      dbPath = arg.slice('--db='.length);
    } else if (arg === '--active-model' && argv[i + 1]) {
      activeModel = argv[++i];
    } else if (arg.startsWith('--active-model=')) {
      activeModel = arg.slice('--active-model='.length);
    } else if (arg === '--help' || arg === '-h') {
      return { help: true };
    } else {
      return { error: `Unknown argument: ${arg}` };
    }
  }

  return { dbPath, activeModel, json, skipCounts, dryRun };
}

function formatReportText(report) {
  const lines = [];
  lines.push('=== meta.sqlite Bloat Audit (READ-ONLY --dry-run, no dbstat scan) ===');
  lines.push(`DB Path: ${report.dbPath}`);
  lines.push(`Main: ${report.files.main.gb} GB (${report.files.main.mb} MB) | WAL: ${report.files.wal.mb} MB | Total Disk: ${report.files.totalDisk.gb} GB`);
  lines.push(`SQLite: page_size=${report.sqlite.pageSize}, page_count=${report.sqlite.pageCount}, freelist_count=${report.sqlite.freelistCount} (${(report.sqlite.freelistRatio * 100).toFixed(2)}%, ${report.sqlite.freelist.gb} GB), journal_mode=${report.sqlite.journalMode}, auto_vacuum=${report.sqlite.autoVacuum}`);
  lines.push('');
  lines.push('Key Table Row Counts:');
  for (const [tbl, cnt] of Object.entries(report.tableRowCounts)) {
    lines.push(`  - ${tbl}: ${cnt === null ? '(missing)' : cnt}`);
  }
  lines.push('');
  lines.push(`Vector Models (active spec: ${report.activeModelSpec}):`);
  if (report.models.length === 0) {
    lines.push('  (none)');
  } else {
    for (const m of report.models) {
      lines.push(`  - [${m.classification}] ${m.modelId} (dim=${m.dimension}, key=${m.modelKey.slice(0, 12)}…) windows=${m.windowRows} (~${m.windowEstimatedTotal.gb} GB est, ${m.windowPayload.gb} GB payload) wordVecs=${m.wordVectorRows} (~${m.wordVectorEstimatedTotal.gb} GB est)`);
    }
  }
  lines.push('');
  lines.push('Reclaimable GB Plan (NOT EXECUTED):');
  lines.push(`  - Freelist:              ${report.reclaimablePlan.fromFreelist.gb} GB`);
  lines.push(`  - Legacy window vectors: ${report.reclaimablePlan.fromLegacyWindowVectors.gb} GB (${report.summary.legacyWindowRows} rows)`);
  lines.push(`  - Legacy word vectors:   ${report.reclaimablePlan.fromLegacyWordVectors.gb} GB (${report.summary.legacyWordVectorRows} rows)`);
  lines.push(`  - WAL truncation:        ${report.reclaimablePlan.fromWalTruncation.gb} GB`);
  lines.push(`  - TOTAL RECLAIMABLE:     ${report.reclaimablePlan.estimatedTotalReclaimable.gb} GB`);
  lines.push(`  - Est. Post-Compact:     ${report.reclaimablePlan.estimatedPostCompactSize.gb} GB`);
  for (const step of report.reclaimablePlan.steps) {
    lines.push(`  ${step}`);
  }
  lines.push(`Elapsed: ${report.elapsedMs} ms`);
  return lines.join('\n');
}

function isCliEntry() {
  const arg1 = process.argv[1];
  if (!arg1) return false;
  const self = fileURLToPath(import.meta.url);
  return path.resolve(arg1).toLowerCase() === path.resolve(self).toLowerCase();
}

if (isCliEntry()) {
  const parsed = parseAuditArgs(process.argv.slice(2));
  if (parsed.help) {
    console.log('Usage: node tools/audit-meta-sqlite-bloat.mjs [--db <path>] [--active-model qwen3-0.6b] [--dry-run] [--json] [--skip-counts]');
    process.exit(0);
  }
  if (parsed.error) {
    console.error(parsed.error);
    process.exit(2);
  }
  const report = auditMetaSqliteBloat(parsed);
  if (parsed.json) {
    console.log(JSON.stringify(report, null, 2));
  } else if (!report.ok) {
    console.error(`ERROR [${report.code}]: ${report.error}`);
  } else {
    console.log(formatReportText(report));
  }
  process.exit(report.ok ? 0 : 1);
}
