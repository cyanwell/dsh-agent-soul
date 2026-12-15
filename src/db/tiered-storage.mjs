// src/db/tiered-storage.mjs —— 四域分层统一协调器、External-Content FTS5 转换与健康体检。
// ============================================================================
// 四域分层架构（AgentSoul v4 Final · v2.0.0）：
//   Domain 1 · 热库 meta.sqlite       — 核心台账(mo_ledger)、摘要、90天热窗帧/词 + External-Content FTS5
//   Domain 2 · 向量分库 vectors.sqlite — 独立活跃 model_key 句窗向量（512B int8 + 2048B Float32）+ GC 审计
//   Domain 3 · 图库 echo-graph.db     — 外置唯一图真相（热库内滞后双轨 echo_graph_* 表退役）
//   Domain 4 · 冷分片 archive/echo-YYYYQ#.sqlite — 只读季度归档（零丢失、按需透明 ATTACH）
//
// ★ 架构铁律：
//   1. node:sqlite 仅经 ./engine.mjs 唯一入口引入。
//   2. inspectTieredStorageHealth 与 runDatabaseMaintenance({ readonly: true }) 严格 0 写盘。
// ============================================================================

import fs from 'node:fs';
import path from 'node:path';
import { openDatabase, configureConnection } from './engine.mjs';
import { buildSearchText } from './search.mjs';
import {
  VECTORS_DB_FILENAME,
  identifyActiveModels,
} from './vectors-store.mjs';
import {
  ARCHIVE_DIR_NAME,
  DEFAULT_HOT_DAYS,
  computeHotCutoffIso,
  listArchiveShards,
  quarterOfTimestamp,
} from './archive-shard.mjs';

export const GRAPH_DB_FILENAME = 'echo-graph.db';
export const META_DB_FILENAME = 'meta.sqlite';
export const LEGACY_EMBEDDED_GRAPH_TABLES = Object.freeze([
  'echo_graph_nodes',
  'echo_graph_edges',
  'echo_graph_state',
]);

function fileSizeSafe(p) {
  try {
    return fs.existsSync(p) && fs.statSync(p).isFile() ? fs.statSync(p).size : 0;
  } catch {
    return 0;
  }
}

function tableExists(db, name) {
  return db.prepare("SELECT 1 AS x FROM sqlite_master WHERE type='table' AND name=?").get(name) !== undefined;
}

function viewExists(db, name) {
  return db.prepare("SELECT 1 AS x FROM sqlite_master WHERE type='view' AND name=?").get(name) !== undefined;
}

function getMasterSql(db, name) {
  const row = db.prepare("SELECT sql FROM sqlite_master WHERE type='table' AND name=?").get(name);
  return row && row.sql ? String(row.sql) : '';
}

function dbMainFilePath(db) {
  try {
    const rows = db.prepare('PRAGMA database_list').all();
    const main = rows.find((r) => r.name === 'main') || rows[0];
    return main && main.file ? String(main.file).trim() : '';
  } catch {
    return '';
  }
}

// ── FTS5 External-Content 检测与转换 ────────────────────────────────────────

/**
 * 检查指定 FTS5 虚表（echo_words_fts / frame_fts / echo_summaries_fts）的结构模式。
 */
export function inspectFtsMode(db, tableName, { skipRowCount = false } = {}) {
  const exists = tableExists(db, tableName);
  if (!exists) {
    return {
      tableName,
      exists: false,
      isExternalContent: false,
      hasRedundantRawText: false,
      hasContentShadowTable: false,
      columns: [],
      rowCount: 0,
      ddl: '',
    };
  }
  const ddl = getMasterSql(db, tableName);
  const columns = db.prepare('PRAGMA table_info(' + tableName + ')').all().map((c) => String(c.name));
  const hasContentShadowTable = tableExists(db, tableName + '_content');
  const contentMatch = /\bcontent\s*=\s*['"]([^'"]*)['"]/i.exec(ddl);
  const isExternalContent = Boolean(contentMatch && contentMatch[1].length > 0 && !hasContentShadowTable);

  let hasRedundantRawText = false;
  if (tableName === 'echo_words_fts') {
    hasRedundantRawText = columns.includes('raw_text') || hasContentShadowTable;
  } else if (tableName === 'frame_fts') {
    const rawIndexed = /\braw_text\b(?!\s+UNINDEXED)/i.test(ddl);
    hasRedundantRawText = hasContentShadowTable || rawIndexed;
  } else {
    hasRedundantRawText = hasContentShadowTable;
  }

  let rowCount = 0;
  if (!skipRowCount) {
    try {
      if (tableExists(db, tableName + '_docsize')) {
        rowCount = Number(db.prepare('SELECT COUNT(*) AS n FROM ' + tableName + '_docsize').get().n);
      } else {
        rowCount = Number(db.prepare('SELECT COUNT(*) AS n FROM ' + tableName).get().n);
      }
    } catch {
      rowCount = 0;
    }
  }

  return {
    tableName,
    exists: true,
    isExternalContent,
    hasRedundantRawText,
    hasContentShadowTable,
    contentSource: contentMatch ? contentMatch[1] : null,
    columns,
    rowCount,
    ddl,
  };
}

/**
 * 将 echo_words_fts（及可选 frame_fts）转换为精简 External-Content FTS5，
 * 彻底消除冗余 raw_text 列与巨量 *_fts_content 影子表，并按 buildSearchText 流式重建倒排索引。
 *
 * 幂等：若已是目标 External-Content 结构且行数与主表一致（且未传 force:true），跳过重建。
 */
export function ensureExternalContentFtsSchema(db, options = {}) {
  const o = options || {};
  const rebuildWords = o.rebuildWords !== false;
  const rebuildFrames = o.rebuildFrames === true;
  const force = o.force === true;
  const batchSize = Math.max(200, Number(o.batchSize) || 5000);

  let wordsFtsRebuilt = false;
  let wordsIndexed = 0;
  let framesFtsRebuilt = false;
  let framesIndexed = 0;

  const execInScope = (fn) => {
    if (o.inTransaction) return fn();
    db.exec('BEGIN IMMEDIATE');
    try {
      const res = fn();
      db.exec('COMMIT');
      return res;
    } catch (err) {
      try { db.exec('ROLLBACK'); } catch { /* 已回滚 */ }
      throw err;
    }
  };

  execInScope(() => {
    if (rebuildWords && tableExists(db, 'echo_words')) {
      const mode = inspectFtsMode(db, 'echo_words_fts');
      const expectedWords = Number(db.prepare('SELECT COUNT(*) AS n FROM echo_words').get().n);
      const alreadyOptimal = mode.exists && mode.isExternalContent && !mode.hasRedundantRawText && mode.rowCount === expectedWords;
      if (force || !alreadyOptimal) {
        db.exec('DROP TABLE IF EXISTS echo_words_fts');
        db.exec('DROP VIEW IF EXISTS echo_words_fts_view');
        db.exec([
          'CREATE VIEW echo_words_fts_view AS',
          "  SELECT rowid AS rowid, '' AS search_text, echo_source_id, word_ord, session, seq FROM echo_words;",
          'CREATE VIRTUAL TABLE echo_words_fts USING fts5(',
          '  search_text,',
          '  echo_source_id UNINDEXED,',
          '  word_ord UNINDEXED,',
          '  session UNINDEXED,',
          '  seq UNINDEXED,',
          "  content='echo_words_fts_view',",
          "  content_rowid='rowid',",
          "  tokenize='unicode61 remove_diacritics 0'",
          ');',
        ].join('\n'));

        const sel = db.prepare('SELECT rowid AS rid, text FROM echo_words WHERE rowid > ? ORDER BY rowid LIMIT ?');
        const ins = db.prepare('INSERT INTO echo_words_fts (rowid, search_text) VALUES (?, ?)');
        let cursor = -1;
        for (;;) {
          const batch = sel.all(cursor, batchSize);
          if (batch.length === 0) break;
          for (const row of batch) {
            cursor = Number(row.rid);
            const built = buildSearchText(row.text);
            ins.run(cursor, built.searchText);
            wordsIndexed += 1;
          }
          if (batch.length < batchSize) break;
        }
        wordsFtsRebuilt = true;
      }
    }

    if (rebuildFrames && tableExists(db, 'frame_index')) {
      const mode = inspectFtsMode(db, 'frame_fts');
      const expectedFrames = Number(db.prepare('SELECT COUNT(*) AS n FROM frame_index').get().n);
      const alreadyOptimal = mode.exists && mode.isExternalContent && !mode.hasRedundantRawText && mode.rowCount === expectedFrames;
      if (force || !alreadyOptimal) {
        db.exec('DROP TABLE IF EXISTS frame_fts');
        db.exec('DROP VIEW IF EXISTS frame_fts_view');
        db.exec([
          'CREATE VIEW frame_fts_view AS',
          "  SELECT rowid AS rowid, '' AS search_text, snippet AS raw_text, ptr, source_id, session_id, seq FROM frame_index;",
          'CREATE VIRTUAL TABLE frame_fts USING fts5(',
          '  search_text,',
          '  raw_text UNINDEXED,',
          '  ptr UNINDEXED,',
          '  source_id UNINDEXED,',
          '  session_id UNINDEXED,',
          '  seq UNINDEXED,',
          "  content='frame_fts_view',",
          "  content_rowid='rowid',",
          "  tokenize='unicode61 remove_diacritics 0'",
          ');',
        ].join('\n'));

        const sel = db.prepare('SELECT rowid AS rid, snippet FROM frame_index WHERE rowid > ? ORDER BY rowid LIMIT ?');
        const ins = db.prepare('INSERT INTO frame_fts (rowid, search_text) VALUES (?, ?)');
        let cursor = -1;
        for (;;) {
          const batch = sel.all(cursor, batchSize);
          if (batch.length === 0) break;
          for (const row of batch) {
            cursor = Number(row.rid);
            const built = buildSearchText(row.snippet);
            ins.run(cursor, built.searchText);
            framesIndexed += 1;
          }
          if (batch.length < batchSize) break;
        }
        framesFtsRebuilt = true;
      }
    }
  });

  return {
    ok: true,
    wordsFtsRebuilt,
    wordsIndexed,
    framesFtsRebuilt,
    framesIndexed,
    echoWordsFts: inspectFtsMode(db, 'echo_words_fts'),
    frameFts: inspectFtsMode(db, 'frame_fts'),
  };
}

// ── 热库归档登记元数据表（不破坏已有 v1..v14 迁移历史）─────────────────────

export function ensureArchiveRegistryTables(db) {
  db.exec([
    'CREATE TABLE IF NOT EXISTS echo_archive_registry (',
    '  quarter               TEXT PRIMARY KEY,',
    '  shard_id              TEXT NOT NULL,',
    '  file_name             TEXT NOT NULL,',
    '  words_count           INTEGER NOT NULL CHECK (words_count >= 0),',
    '  frames_count          INTEGER NOT NULL CHECK (frames_count >= 0),',
    '  min_t                 TEXT,',
    '  max_t                 TEXT,',
    '  manifest_sha256       TEXT NOT NULL CHECK (length(manifest_sha256) = 64),',
    '  sealed_at             TEXT NOT NULL',
    ');',
    '',
    'CREATE TABLE IF NOT EXISTS echo_source_archive_counts (',
    '  echo_source_id        TEXT NOT NULL,',
    '  quarter               TEXT NOT NULL,',
    '  words_count           INTEGER NOT NULL CHECK (words_count >= 0),',
    '  PRIMARY KEY (echo_source_id, quarter)',
    ');',
  ].join('\n'));
}

// ── 数据库例行维护（ANALYZE + PRAGMA optimize，只读模式严格 0 写盘）──────────

function isConnectionReadonly(db) {
  try {
    const qo = db.prepare('PRAGMA query_only').get();
    if (qo && Number(qo.query_only) === 1) return true;
  } catch { /* ignore */ }
  return false;
}

/**
 * 执行数据库维护（ANALYZE + PRAGMA optimize + 可选 VACUUM）。
 * 当 readonly:true 或连接为只读模式时，严格 0 写盘立即返回。
 */
export function runDatabaseMaintenance(db, options = {}) {
  const o = options || {};
  if (o.readonly === true || isConnectionReadonly(db)) {
    return {
      ok: true,
      readonly: true,
      skipped: true,
      actions: [],
      reason: 'readonly-guard',
    };
  }
  const actions = [];
  db.exec('ANALYZE');
  actions.push('ANALYZE');
  db.exec('PRAGMA optimize');
  actions.push('PRAGMA optimize');
  if (o.vacuum === true) {
    db.exec('VACUUM');
    actions.push('VACUUM');
  }

  let stat1Rows = 0;
  try {
    if (tableExists(db, 'sqlite_stat1')) {
      stat1Rows = Number(db.prepare('SELECT COUNT(*) AS n FROM sqlite_stat1').get().n);
    }
  } catch { stat1Rows = 0; }

  const pageSize = Number((db.prepare('PRAGMA page_size').get() || {}).page_size || 4096);
  const pageCount = Number((db.prepare('PRAGMA page_count').get() || {}).page_count || 0);
  const freelistCount = Number((db.prepare('PRAGMA freelist_count').get() || {}).freelist_count || 0);

  return {
    ok: true,
    readonly: false,
    skipped: false,
    actions,
    stat1Rows,
    pageSize,
    pageCount,
    freelistCount,
    dbBytes: pageSize * pageCount,
  };
}

// ── 四域健康体检（纯只读，0 字节写盘）───────────────────────────────────────

function collectDbstatTableBytes(db) {
  const map = new Map();
  try {
    for (const r of db.prepare('SELECT name, SUM(pgsize) AS bytes FROM dbstat GROUP BY name').all()) {
      map.set(String(r.name), Number(r.bytes || 0));
    }
    return map;
  } catch {
    return null;
  }
}

function sumByPrefix(tableBytesMap, prefixes) {
  if (!tableBytesMap) return 0;
  let total = 0;
  for (const [name, bytes] of tableBytesMap.entries()) {
    if (prefixes.some((p) => name === p || name.startsWith(p + '_'))) {
      total += bytes;
    }
  }
  return total;
}

/**
 * 全面只读体检四域存储健康状态与可安全回收空间评估。
 * 保证对目标目录与全部 SQLite 文件严格 0 字节写入。
 */
export function inspectTieredStorageHealth({
  libraryDir,
  metaPath,
  metaDb,
  hotDays = DEFAULT_HOT_DAYS,
  cutoffIso = null,
  anchorIso = null,
  nowMs = null,
  exactDbstat = false,
  fast = false,
} = {}) {
  let resolvedMetaPath = metaPath ? path.resolve(metaPath) : null;
  let resolvedLibraryDir = libraryDir ? path.resolve(libraryDir) : null;

  if (!resolvedMetaPath && metaDb) {
    const f = dbMainFilePath(metaDb);
    if (f) resolvedMetaPath = path.resolve(f);
  }
  if (!resolvedLibraryDir && resolvedMetaPath) {
    resolvedLibraryDir = path.dirname(resolvedMetaPath);
  }
  if (!resolvedMetaPath && resolvedLibraryDir) {
    resolvedMetaPath = path.join(resolvedLibraryDir, META_DB_FILENAME);
  }

  let db = metaDb || null;
  let ownsMetaDb = false;
  if (!db) {
    if (!resolvedMetaPath || !fs.existsSync(resolvedMetaPath)) {
      const err = new Error('meta.sqlite not found at: ' + String(resolvedMetaPath));
      err.code = 'META_DB_NOT_FOUND';
      throw err;
    }
    db = openDatabase(resolvedMetaPath, { readOnly: true });
    configureConnection(db, { readOnly: true, timeoutMs: 5000 });
    ownsMetaDb = true;
  }

  try {
    // ── Domain 1: 热库基础页指标 ──────────────────────────────────────────
    const pageSize = Number((db.prepare('PRAGMA page_size').get() || {}).page_size || 4096);
    const pageCount = Number((db.prepare('PRAGMA page_count').get() || {}).page_count || 0);
    const freelistCount = Number((db.prepare('PRAGMA freelist_count').get() || {}).freelist_count || 0);
    const journalMode = String((db.prepare('PRAGMA journal_mode').get() || {}).journal_mode || 'unknown');
    const freelistBytes = freelistCount * pageSize;

    const hotBytes = resolvedMetaPath ? fileSizeSafe(resolvedMetaPath) : pageSize * pageCount;
    const hotWalBytes = resolvedMetaPath ? fileSizeSafe(resolvedMetaPath + '-wal') : 0;
    const hotShmBytes = resolvedMetaPath ? fileSizeSafe(resolvedMetaPath + '-shm') : 0;

    // ── Domain 2/3/4 磁盘文件体积 ─────────────────────────────────────────
    const vectorsPath = resolvedLibraryDir ? path.join(resolvedLibraryDir, VECTORS_DB_FILENAME) : null;
    const vectorsExists = Boolean(vectorsPath && fs.existsSync(vectorsPath));
    const vectorsBytes = vectorsExists ? fileSizeSafe(vectorsPath) : 0;
    const vectorsWalBytes = vectorsExists ? fileSizeSafe(vectorsPath + '-wal') : 0;

    const graphPath = resolvedLibraryDir ? path.join(resolvedLibraryDir, GRAPH_DB_FILENAME) : null;
    const graphExists = Boolean(graphPath && fs.existsSync(graphPath));
    const graphBytes = graphExists ? fileSizeSafe(graphPath) : 0;
    const graphWalBytes = graphExists ? fileSizeSafe(graphPath + '-wal') : 0;

    const archiveDir = resolvedLibraryDir ? path.join(resolvedLibraryDir, ARCHIVE_DIR_NAME) : null;
    const archiveShards = resolvedLibraryDir ? listArchiveShards(resolvedLibraryDir) : [];
    const archiveTotalBytes = archiveShards.reduce((a, s) => a + s.bytes, 0);

    // ── sqlite_stat1 (ANALYZE 状态) ───────────────────────────────────────
    const hasStat1 = tableExists(db, 'sqlite_stat1');
    const stat1Rows = hasStat1 ? Number(db.prepare('SELECT COUNT(*) AS n FROM sqlite_stat1').get().n) : 0;

    // ── 废弃 model_key 与热库内滞留向量分析 ───────────────────────────────
    const metaVecAnalysis = identifyActiveModels(db);
    let externalVecAnalysis = null;
    if (vectorsExists) {
      let extDb = null;
      try {
        extDb = openDatabase(vectorsPath, { readOnly: true });
        configureConnection(extDb, { readOnly: true, timeoutMs: 5000 });
        externalVecAnalysis = identifyActiveModels(extDb);
      } finally {
        if (extDb) extDb.close();
      }
    }

    const embeddedVectorsInMeta = (metaVecAnalysis.totalWindowRows + metaVecAnalysis.totalWordRows) > 0;
    const deprecatedModelsInMeta = metaVecAnalysis.deprecatedModels;
    const deprecatedRowsInMeta = deprecatedModelsInMeta.reduce((a, m) => a + m.totalRows, 0);
    const deprecatedBytesInMeta = deprecatedModelsInMeta.reduce((a, m) => a + m.estimatedBytes, 0);
    const activeModelsInMeta = metaVecAnalysis.allModels.filter((m) => metaVecAnalysis.activeModelKeys.includes(m.modelKey));
    const activeBytesInMeta = activeModelsInMeta.reduce((a, m) => a + m.estimatedBytes, 0);

    const useFastSampling = fast === true && hotBytes > 64 * 1024 * 1024;

    // ── 旧双轨图残留检查 ──────────────────────────────────────────────────
    const legacyGraphTables = {};
    let hasLegacyGraphTables = false;
    let legacyGraphNodes = 0;
    let legacyGraphEdges = 0;
    let legacyGraphWordRowid = null;
    for (const t of LEGACY_EMBEDDED_GRAPH_TABLES) {
      const ex = tableExists(db, t);
      let count = 0;
      if (ex) {
        if (useFastSampling && t !== 'echo_graph_state') {
          try {
            count = Number((db.prepare('SELECT COALESCE(MAX(rowid), 0) AS n FROM ' + t).get() || {}).n || 0);
          } catch {
            count = Number(db.prepare('SELECT COUNT(*) AS n FROM ' + t).get().n);
          }
        } else {
          count = Number(db.prepare('SELECT COUNT(*) AS n FROM ' + t).get().n);
        }
      }
      legacyGraphTables[t] = { exists: ex, rows: count };
      if (ex) hasLegacyGraphTables = true;
      if (t === 'echo_graph_nodes') legacyGraphNodes = count;
      if (t === 'echo_graph_edges') legacyGraphEdges = count;
    }
    if (legacyGraphTables.echo_graph_state && legacyGraphTables.echo_graph_state.exists) {
      try {
        const st = db.prepare("SELECT v FROM echo_graph_state WHERE k = 'word_rowid'").get();
        if (st && st.v !== undefined && st.v !== null) legacyGraphWordRowid = Number(st.v);
      } catch { /* ignore */ }
    }

    // ── FTS5 状态 ─────────────────────────────────────────────────────────
    const echoWordsFts = inspectFtsMode(db, 'echo_words_fts', { skipRowCount: useFastSampling });
    const frameFts = inspectFtsMode(db, 'frame_fts', { skipRowCount: useFastSampling });
    const echoSummariesFts = inspectFtsMode(db, 'echo_summaries_fts', { skipRowCount: useFastSampling });

    // ── 热/冷分布评估 ─────────────────────────────────────────────────────
    const cutoff = computeHotCutoffIso({ cutoffIso, anchorIso, nowMs, hotDays });
    const cutoffMs = Date.parse(cutoff);

    let wordsTotal = 0;
    let wordsTextBytes = 0;
    let wordsMaxRowid = 0;
    let wordsMinT = null;
    let wordsMaxT = null;
    let wordsHot = 0;
    let wordsCold = 0;
    let wordsUnknownTime = 0;
    const coldQuarters = {};

    if (tableExists(db, 'echo_words')) {
      if (useFastSampling) {
        // 大库快速体检路径：绝不在 HTTP 体检中全表扫描数 GB 的 text 列，改用元数据 + 均匀抽样 300 行（< 50ms）
        let srcSum = 0;
        if (tableExists(db, 'echo_index_sources')) {
          try {
            srcSum = Number((db.prepare('SELECT COALESCE(SUM(words_count), 0) AS n FROM echo_index_sources').get() || {}).n || 0);
          } catch { srcSum = 0; }
        }
        const ridRow = db.prepare('SELECT COALESCE(MIN(rowid), 0) AS min_rid, COALESCE(MAX(rowid), 0) AS max_rid FROM echo_words').get() || {};
        const minRid = Number(ridRow.min_rid || 0);
        wordsMaxRowid = Number(ridRow.max_rid || 0);
        wordsTotal = srcSum > 0 ? srcSum : Number((db.prepare('SELECT COUNT(*) AS n FROM echo_words').get() || {}).n || 0);
        const firstRow = minRid > 0 ? db.prepare('SELECT t FROM echo_words WHERE rowid = ?').get(minRid) : null;
        const lastRow = wordsMaxRowid > 0 ? db.prepare('SELECT t FROM echo_words WHERE rowid = ?').get(wordsMaxRowid) : null;
        wordsMinT = (firstRow && firstRow.t) || null;
        wordsMaxT = (lastRow && lastRow.t) || null;

        if (wordsTotal > 0 && wordsMaxRowid > 0) {
          const sampleN = Math.min(300, wordsTotal);
          const step = Math.max(1, Math.floor((wordsMaxRowid - minRid + 1) / sampleN));
          const stmtPick = db.prepare('SELECT t, length(CAST(text AS BLOB)) AS b FROM echo_words WHERE rowid >= ? LIMIT 1');
          let sampled = 0;
          let sampledBytes = 0;
          let sHot = 0;
          let sCold = 0;
          let sUnk = 0;
          const sQuarters = {};
          for (let i = 0; i < sampleN; i += 1) {
            const targetRid = minRid + i * step;
            const r = stmtPick.get(targetRid);
            if (!r) continue;
            sampled += 1;
            sampledBytes += Number(r.b || 0);
            if (hotDays > 0) {
              const ms = Date.parse(String(r.t || ''));
              if (!Number.isFinite(ms)) { sUnk += 1; sHot += 1; }
              else if (ms < cutoffMs) {
                sCold += 1;
                const q = quarterOfTimestamp(ms);
                if (q) sQuarters[q] = (sQuarters[q] || 0) + 1;
              } else { sHot += 1; }
            } else {
              sHot += 1;
            }
          }
          if (sampled > 0) {
            const scale = wordsTotal / sampled;
            wordsTextBytes = Math.round(sampledBytes * scale);
            wordsCold = Math.round(sCold * scale);
            wordsUnknownTime = Math.round(sUnk * scale);
            wordsHot = Math.max(0, wordsTotal - wordsCold);
            for (const [q, c] of Object.entries(sQuarters)) {
              coldQuarters[q] = Math.round(c * scale);
            }
          } else {
            wordsHot = wordsTotal;
          }
        }
      } else {
        const agg = db.prepare('SELECT COUNT(*) AS n, COALESCE(SUM(length(CAST(text AS BLOB))), 0) AS text_bytes, COALESCE(MAX(rowid), 0) AS max_rid, MIN(t) AS min_t, MAX(t) AS max_t FROM echo_words').get();
        wordsTotal = Number(agg.n);
        wordsTextBytes = Number(agg.text_bytes);
        wordsMaxRowid = Number(agg.max_rid);
        wordsMinT = agg.min_t || null;
        wordsMaxT = agg.max_t || null;

        if (wordsTotal > 0 && hotDays > 0) {
          // 先用极速索引/范围粗判：如果整表 min_t >= cutoff 则 100% 都是热行，免全表扫
          const minMs = wordsMinT ? Date.parse(wordsMinT) : NaN;
          if (Number.isFinite(minMs) && minMs >= cutoffMs) {
            wordsHot = wordsTotal;
          } else {
            for (const r of db.prepare('SELECT t FROM echo_words').iterate()) {
              const ms = Date.parse(String(r.t || ''));
              if (!Number.isFinite(ms)) {
                wordsUnknownTime += 1;
                wordsHot += 1;
              } else if (ms < cutoffMs) {
                wordsCold += 1;
                const q = quarterOfTimestamp(ms);
                if (q) coldQuarters[q] = (coldQuarters[q] || 0) + 1;
              } else {
                wordsHot += 1;
              }
            }
          }
        } else {
          wordsHot = wordsTotal;
        }
      }
    }

    let framesTotal = 0;
    let framesSnippetBytes = 0;
    let framesHot = 0;
    let framesCold = 0;
    let framesUnknownTime = 0;
    if (tableExists(db, 'frame_index')) {
      if (useFastSampling) {
        const ridRow = db.prepare('SELECT COALESCE(MIN(rowid), 0) AS min_rid, COALESCE(MAX(rowid), 0) AS max_rid FROM frame_index').get() || {};
        const minRid = Number(ridRow.min_rid || 0);
        const maxRid = Number(ridRow.max_rid || 0);
        framesTotal = Number((db.prepare('SELECT COUNT(*) AS n FROM frame_index').get() || {}).n || 0);
        if (framesTotal > 0 && maxRid > 0) {
          const sampleN = Math.min(200, framesTotal);
          const step = Math.max(1, Math.floor((maxRid - minRid + 1) / sampleN));
          const stmtPick = db.prepare('SELECT event_at, indexed_at, length(CAST(snippet AS BLOB)) AS b FROM frame_index WHERE rowid >= ? LIMIT 1');
          let sampled = 0;
          let sampledBytes = 0;
          let sCold = 0;
          let sUnk = 0;
          for (let i = 0; i < sampleN; i += 1) {
            const r = stmtPick.get(minRid + i * step);
            if (!r) continue;
            sampled += 1;
            sampledBytes += Number(r.b || 0);
            if (hotDays > 0) {
              const ms = Date.parse(String(r.event_at || r.indexed_at || ''));
              if (!Number.isFinite(ms)) sUnk += 1;
              else if (ms < cutoffMs) sCold += 1;
            }
          }
          if (sampled > 0) {
            const scale = framesTotal / sampled;
            framesSnippetBytes = Math.round(sampledBytes * scale);
            framesCold = Math.round(sCold * scale);
            framesUnknownTime = Math.round(sUnk * scale);
            framesHot = Math.max(0, framesTotal - framesCold);
          } else {
            framesHot = framesTotal;
          }
        }
      } else {
        const fAgg = db.prepare('SELECT COUNT(*) AS n, COALESCE(SUM(length(CAST(snippet AS BLOB))), 0) AS s_bytes FROM frame_index').get();
        framesTotal = Number(fAgg.n);
        framesSnippetBytes = Number(fAgg.s_bytes);
        if (framesTotal > 0 && hotDays > 0) {
          // 检查哪些 (source_id, session_id) 有 open 尾巴
          const openSessions = new Set();
          if (tableExists(db, 'sync_cursors')) {
            for (const c of db.prepare("SELECT source_id, session_id FROM sync_cursors WHERE tail_state = 'open' AND session_id IS NOT NULL").all()) {
              openSessions.add(c.source_id + '\0' + c.session_id);
            }
          }
          for (const r of db.prepare('SELECT source_id, session_id, event_at, indexed_at FROM frame_index').iterate()) {
            if (openSessions.has(r.source_id + '\0' + r.session_id)) {
              framesHot += 1;
              continue;
            }
            const ts = r.event_at || r.indexed_at;
            const ms = Date.parse(String(ts || ''));
            if (!Number.isFinite(ms)) {
              framesUnknownTime += 1;
              framesHot += 1;
            } else if (ms < cutoffMs) {
              framesCold += 1;
              const q = quarterOfTimestamp(ms);
              if (q) coldQuarters[q] = coldQuarters[q] || 0;
            } else {
              framesHot += 1;
            }
          }
        } else {
          framesHot = framesTotal;
        }
      }
    }

    const moLedgerRows = tableExists(db, 'mo_ledger') ? Number(db.prepare('SELECT COUNT(*) AS n FROM mo_ledger').get().n) : 0;
    const echoSummariesRows = tableExists(db, 'echo_summaries') ? Number(db.prepare('SELECT COUNT(*) AS n FROM echo_summaries').get().n) : 0;

    // ── 可安全回收空间评估 ────────────────────────────────────────────────
    // 小于 256MB 或调用方显式要求 exactDbstat 时使用 SQLite dbstat 逐页精确测算；
    // 超大库（如 14 GiB 生产库）使用零全页扫的高速度量模型，避免阻塞数分钟。
    const useDbstat = exactDbstat === true || hotBytes <= 256 * 1024 * 1024;
    const dbstatMap = useDbstat ? collectDbstatTableBytes(db) : null;
    const estimateMethod = dbstatMap ? 'dbstat-exact' : 'row-metrics-estimate';

    let legacyEmbeddedGraphBytes = 0;
    let ftsExternalContentSavingsBytes = 0;
    let deprecatedVectorsBytes = deprecatedBytesInMeta;
    let extractedActiveVectorsBytes = activeBytesInMeta;

    if (dbstatMap) {
      legacyEmbeddedGraphBytes = sumByPrefix(dbstatMap, LEGACY_EMBEDDED_GRAPH_TABLES);
      const totalVecPages = sumByPrefix(dbstatMap, ['echo_word_windows', 'echo_word_vectors', 'echo_window_state']);
      const totalVecRows = metaVecAnalysis.totalWindowRows + metaVecAnalysis.totalWordRows;
      if (totalVecPages > 0 && totalVecRows > 0) {
        deprecatedVectorsBytes = Math.round(totalVecPages * (deprecatedRowsInMeta / totalVecRows));
        extractedActiveVectorsBytes = Math.max(0, totalVecPages - deprecatedVectorsBytes);
      }
      if (echoWordsFts.exists && echoWordsFts.hasRedundantRawText) {
        // 去掉 _content 实表 + raw_text 倒排索引部分（估算占 _data/_idx 的 ~35%）
        const contentPg = dbstatMap.get('echo_words_fts_content') || 0;
        const dataPg = (dbstatMap.get('echo_words_fts_data') || 0) + (dbstatMap.get('echo_words_fts_idx') || 0);
        ftsExternalContentSavingsBytes += contentPg + Math.round(dataPg * 0.35);
      }
      if (frameFts.exists && frameFts.hasRedundantRawText) {
        const contentPg = dbstatMap.get('frame_fts_content') || 0;
        const dataPg = (dbstatMap.get('frame_fts_data') || 0) + (dbstatMap.get('frame_fts_idx') || 0);
        ftsExternalContentSavingsBytes += contentPg + Math.round(dataPg * 0.35);
      }
    } else {
      // 超大库高速精确推导：以热库实测页总额扣除核心表（echo_words + frame_index + 向量 + 旧图）反推 FTS 实占空间
      legacyEmbeddedGraphBytes = legacyGraphNodes * 160 + legacyGraphEdges * 95;
      const estimatedWordsTableBytes = Math.round(wordsTextBytes * 1.18) + wordsTotal * 180;
      const estimatedFramesTableBytes = Math.round(framesSnippetBytes * 1.18) + framesTotal * 260;
      const accountedNonFtsBytes = estimatedWordsTableBytes + estimatedFramesTableBytes + deprecatedVectorsBytes + extractedActiveVectorsBytes + legacyEmbeddedGraphBytes + freelistBytes;
      const inferredFtsTotalBytes = Math.max(0, hotBytes - accountedNonFtsBytes);
      // 转为 External-Content 去掉 _content 实表与 raw_text 倒排后，实测可缩减 FTS 占用的 ~55%–65%（取保守 55%）
      if (echoWordsFts.hasRedundantRawText || frameFts.hasRedundantRawText) {
        ftsExternalContentSavingsBytes = Math.round(inferredFtsTotalBytes * 0.55);
      }
    }

    const coldRatioWords = wordsTotal > 0 ? (wordsCold / wordsTotal) : 0;
    const coldRatioFrames = framesTotal > 0 ? (framesCold / framesTotal) : 0;
    const coldArchiveMovedFromHotBytes = Math.round(wordsTextBytes * 1.25 * coldRatioWords + framesSnippetBytes * 1.25 * coldRatioFrames);

    // 热库 meta.sqlite 预估总减重 = 废弃向量 + 抽离活跃向量 + 退役旧图 + FTS瘦身 + 冷归档移出 + freelist
    const rawHotShrink = deprecatedVectorsBytes + extractedActiveVectorsBytes + legacyEmbeddedGraphBytes + ftsExternalContentSavingsBytes + coldArchiveMovedFromHotBytes + freelistBytes;
    const estimatedHotMetaShrinkBytes = Math.min(Math.max(0, hotBytes - pageSize * 32), rawHotShrink);
    const estimatedHotMetaAfterBytes = Math.max(pageSize * 16, hotBytes - estimatedHotMetaShrinkBytes);
    // 净磁盘回收（活跃向量与冷分片只是搬家到独立分库，不算净删，且 int8 量化增加约 25% 向量存储）
    const q8OverheadBytes = Math.round(extractedActiveVectorsBytes * 0.25);
    const estimatedNetDiskSavingsBytes = Math.max(
      0,
      deprecatedVectorsBytes + legacyEmbeddedGraphBytes + ftsExternalContentSavingsBytes + freelistBytes - q8OverheadBytes,
    );

    const legacyGraphLagRows = (hasLegacyGraphTables && legacyGraphWordRowid !== null && wordsMaxRowid > legacyGraphWordRowid)
      ? (wordsMaxRowid - legacyGraphWordRowid)
      : 0;

    // ── 诊断建议 ──────────────────────────────────────────────────────────
    const recommendations = [];
    const metaActiveRows = metaVecAnalysis.allModels
      .filter((m) => metaVecAnalysis.activeModelKeys.includes(m.modelKey))
      .reduce((a, m) => a + m.totalRows, 0);
    const extTotalRows = externalVecAnalysis
      ? (externalVecAnalysis.totalWindowRows + externalVecAnalysis.totalWordRows)
      : 0;
    const isPartiallyTieredWithActiveMeta = Boolean(vectorsExists && embeddedVectorsInMeta && metaActiveRows > 0);
    const metaVectorsAheadOfExternal = Boolean(isPartiallyTieredWithActiveMeta && extTotalRows < metaActiveRows);

    if (isPartiallyTieredWithActiveMeta) {
      recommendations.push({
        severity: 'high',
        code: 'PARTIALLY_TIERED_VECTORS_SYNC_REQUIRED',
        safeOrder: [
          '增量同步/补齐 vectors.sqlite（将 meta.sqlite 中较新的活跃向量补齐写入 vectors.sqlite）',
          '校验 vectors.sqlite 与 meta.sqlite 的 source_generation 及 content_hash 完全一致',
          '确认读端已稳定切至 vectors.sqlite 后，再安全清理 meta.sqlite 旧向量表',
        ],
        doNotDeleteMetaVectorsYet: true,
        message: `检测到半迁移状态（partially-tiered）：meta.sqlite 仍有 ${metaActiveRows} 行活跃向量在服役（vectors.sqlite 当前 ${extTotalRows} 行${metaVectorsAheadOfExternal ? '，滞后于热库' : ''}）。切勿直接删除 meta.sqlite 向量！请严格按安全顺序执行：① 增量同步/补齐 vectors.sqlite → ② 校验 generation 与 content_hash 一致 → ③ 确认读端已切至 vectors.sqlite 后再清理 meta 旧表`,
      });
    }
    if (deprecatedRowsInMeta > 0 && !isPartiallyTieredWithActiveMeta) {
      recommendations.push({
        severity: 'high',
        code: 'DEPRECATED_VECTOR_MODELS',
        message: `热库存在 ${deprecatedModelsInMeta.length} 个废弃向量模型（${deprecatedRowsInMeta} 行），建议抽离活跃模型至 vectors.sqlite 并淘汰废弃模型`,
      });
    } else if (deprecatedRowsInMeta > 0 && isPartiallyTieredWithActiveMeta) {
      recommendations.push({
        severity: 'medium',
        code: 'DEPRECATED_VECTOR_MODELS_DEFER_CLEANUP',
        doNotDeleteMetaVectorsYet: true,
        message: `热库同时存在 ${deprecatedModelsInMeta.length} 个旧向量模型（${deprecatedRowsInMeta} 行），请在完成上述 ①→②→③ 同步校验并确认读端已切至 vectors.sqlite 后，再一并安全清理`,
      });
    }
    if (embeddedVectorsInMeta && !vectorsExists) {
      recommendations.push({
        severity: 'high',
        code: 'VECTORS_NOT_ISOLATED',
        message: '活跃向量仍内嵌在热库 meta.sqlite 中，建议解耦至独立 vectors.sqlite 并启用 int8+Float32 两阶段检索',
      });
    }
    if (echoWordsFts.hasRedundantRawText || frameFts.hasRedundantRawText) {
      recommendations.push({
        severity: 'high',
        code: 'FTS_REDUNDANT_CONTENT',
        message: 'FTS5 表仍包含冗余 raw_text / *_content 影子存储，建议升级为 External-Content FTS5',
      });
    }
    if (hasLegacyGraphTables) {
      recommendations.push({
        severity: 'medium',
        code: 'LEGACY_EMBEDDED_GRAPH_TABLES',
        message: `热库残留旧双轨 echo_graph_* 表（nodes=${legacyGraphNodes}, edges=${legacyGraphEdges}, lag=${legacyGraphLagRows}），外置 echo-graph.db 为唯一图真相`,
      });
    }
    if (stat1Rows === 0) {
      recommendations.push({
        severity: 'medium',
        code: 'SQLITE_NOT_ANALYZED',
        message: 'sqlite_stat1 为空（从未执行 ANALYZE），建议执行 runDatabaseMaintenance 刷新查询优化器统计信息',
      });
    }
    if (wordsCold > 0 || framesCold > 0) {
      recommendations.push({
        severity: 'info',
        code: 'COLD_DATA_ELIGIBLE_FOR_ARCHIVE',
        message: `存在早于 ${hotDays} 天热窗的已定稿历史数据（echo_words=${wordsCold}, frame_index=${framesCold}），可无损归档至只读季度分片`,
      });
    }

    let tierStatus = 'four-domain-optimal';
    if (embeddedVectorsInMeta || echoWordsFts.hasRedundantRawText || hasLegacyGraphTables) {
      tierStatus = (vectorsExists || archiveShards.length > 0) ? 'partially-tiered' : 'monolithic-legacy';
    }

    const totalLibraryBytes = hotBytes + hotWalBytes + hotShmBytes + vectorsBytes + vectorsWalBytes + graphBytes + graphWalBytes + archiveTotalBytes;

    return {
      ok: true,
      readonly: true,
      tierStatus,
      libraryDir: resolvedLibraryDir,
      domains: {
        hotMeta: {
          path: resolvedMetaPath,
          bytes: hotBytes,
          walBytes: hotWalBytes,
          shmBytes: hotShmBytes,
          totalBytes: hotBytes + hotWalBytes + hotShmBytes,
          pageSize,
          pageCount,
          freelistCount,
          freelistBytes,
          journalMode,
        },
        vectors: {
          path: vectorsPath,
          exists: vectorsExists,
          bytes: vectorsBytes,
          walBytes: vectorsWalBytes,
          totalBytes: vectorsBytes + vectorsWalBytes,
          isolated: vectorsExists && !embeddedVectorsInMeta,
        },
        graph: {
          path: graphPath,
          exists: graphExists,
          bytes: graphBytes,
          walBytes: graphWalBytes,
          totalBytes: graphBytes + graphWalBytes,
          externalPresent: graphExists,
        },
        archives: {
          dir: archiveDir,
          exists: Boolean(archiveDir && fs.existsSync(archiveDir)),
          shardCount: archiveShards.length,
          totalBytes: archiveTotalBytes,
          shards: archiveShards.map((s) => ({
            quarter: s.quarter,
            shardId: s.shardId,
            fileName: s.fileName,
            bytes: s.bytes,
            wordsCount: s.manifest ? s.manifest.wordsCount : 0,
            framesCount: s.manifest ? s.manifest.framesCount : 0,
            minT: s.manifest ? s.manifest.minT : null,
            maxT: s.manifest ? s.manifest.maxT : null,
          })),
        },
        totalLibraryBytes,
      },
      vectorsHealth: {
        embeddedVectorsInMeta,
        metaWindowRows: metaVecAnalysis.totalWindowRows,
        metaWordRows: metaVecAnalysis.totalWordRows,
        activeModelKeys: metaVecAnalysis.activeModelKeys.length > 0
          ? metaVecAnalysis.activeModelKeys
          : (externalVecAnalysis ? externalVecAnalysis.activeModelKeys : []),
        deprecatedModelsCount: deprecatedModelsInMeta.length,
        deprecatedRowsInMeta,
        deprecatedModels: deprecatedModelsInMeta.map((m) => ({
          modelKey: m.modelKey,
          modelId: m.modelId,
          granularity: m.granularity,
          windowRows: m.windowRows,
          wordRows: m.wordRows,
          totalRows: m.totalRows,
          estimatedBytes: m.estimatedBytes,
          reason: m.reason,
        })),
        externalVectors: externalVecAnalysis
          ? {
              activeModelKeys: externalVecAnalysis.activeModelKeys,
              windowRows: externalVecAnalysis.totalWindowRows,
              wordRows: externalVecAnalysis.totalWordRows,
              deprecatedModelsCount: externalVecAnalysis.deprecatedModels.length,
            }
          : null,
      },
      legacyGraphHealth: {
        hasLegacyGraphTables,
        tables: legacyGraphTables,
        wordRowidCursor: legacyGraphWordRowid,
        metaWordsMaxRowid: wordsMaxRowid,
        lagRows: legacyGraphLagRows,
        externalGraphPresent: graphExists,
        canSafelyRetire: hasLegacyGraphTables && (graphExists || legacyGraphLagRows > 0),
      },
      ftsHealth: {
        echoWordsFts: {
          exists: echoWordsFts.exists,
          isExternalContent: echoWordsFts.isExternalContent,
          hasRedundantRawText: echoWordsFts.hasRedundantRawText,
          hasContentShadowTable: echoWordsFts.hasContentShadowTable,
          columns: echoWordsFts.columns,
          rowCount: echoWordsFts.rowCount,
        },
        frameFts: {
          exists: frameFts.exists,
          isExternalContent: frameFts.isExternalContent,
          hasRedundantRawText: frameFts.hasRedundantRawText,
          hasContentShadowTable: frameFts.hasContentShadowTable,
          columns: frameFts.columns,
          rowCount: frameFts.rowCount,
        },
        echoSummariesFts: {
          exists: echoSummariesFts.exists,
          rowCount: echoSummariesFts.rowCount,
        },
      },
      analyzeHealth: {
        analyzed: stat1Rows > 0,
        hasStat1Table: hasStat1,
        stat1Rows,
      },
      tierDistribution: {
        hotDays,
        cutoffIso: cutoff,
        moLedgerRows,
        echoSummariesRows,
        echoWords: {
          totalRows: wordsTotal,
          totalTextBytes: wordsTextBytes,
          hotRows: wordsHot,
          coldRows: wordsCold,
          unknownTimeRows: wordsUnknownTime,
          minT: wordsMinT,
          maxT: wordsMaxT,
          coldQuarters,
        },
        frameIndex: {
          totalRows: framesTotal,
          totalSnippetBytes: framesSnippetBytes,
          hotRows: framesHot,
          coldRows: framesCold,
          unknownTimeRows: framesUnknownTime,
        },
      },
      reclaimEstimate: {
        method: estimateMethod,
        deprecatedVectorsBytes,
        extractedActiveVectorsBytes,
        legacyEmbeddedGraphBytes,
        ftsExternalContentSavingsBytes,
        coldArchiveMovedFromHotBytes,
        freelistBytes,
        estimatedHotMetaShrinkBytes,
        estimatedHotMetaAfterBytes,
        estimatedNetDiskSavingsBytes,
      },
      recommendations,
    };
  } finally {
    if (ownsMetaDb) db.close();
  }
}
