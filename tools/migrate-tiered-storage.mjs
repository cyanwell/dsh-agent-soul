#!/usr/bin/env node
// tools/migrate-tiered-storage.mjs —— AgentSoul v4 Final (v2.0.0) 零丢失四域分层迁移与回滚工具。
// ============================================================================
// 支持 4 种运行模式（亦可作为 ESM 模块直接 import 调用）：
//   1. --dry-run  --library <dir> [--hot-days 90] [--cutoff <ISO>] [--exact-dbstat] [--json]
//        全只读扫描，严格 0 字节写盘，输出四域瘦身评估报告。
//   2. --shadow   --library <dir> --out <shadowDir> [--hot-days 90] [--cutoff <ISO>] [--sample-size 1000] [--force] [--json]
//        在独立影子目录构建完整瘦身四域库（External-Content FTS5 去冗余 raw_text + 抽离活跃向量至
//        vectors.sqlite + 淘汰废弃 model_key 并写 vector_gc_audit + 退役旧 echo_graph_* 双轨表 +
//        切分冷帧至季度只读分片 + ANALYZE + VACUUM），并执行 5 项硬核无损对账！
//   3. --apply    --library <dir> --backup <backupDir> [--hot-days 90] [--cutoff <ISO>] [--json]
//        先完整冷备原库并计算 SHA-256 封存 → 走影子构建与 5 项硬核对账全部 PASS 后原子替换 →
//        写入 tiered-migration-receipt.json；任何一项对账不通过立刻中止且原库纹丝不动！
//   4. --rollback --library <dir> [--receipt <path>] [--json]
//        校验冷备 SHA-256 并依据凭据一键逐字节还原原库。
//
// ★ 硬铁律：node:sqlite 仅经 ../src/db/engine.mjs 引入；绝不静默吞错、绝不绕过对账。
// ============================================================================

import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';

import { openDatabase, configureConnection } from '../src/db/engine.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { buildSearchText } from '../src/db/search.mjs';
import { makePtr } from '../src/db/ptr.mjs';
import { openEchoPtr } from '../src/db/echo.mjs';
import {
  VECTORS_DB_FILENAME,
  openVectorsStore,
  copyActiveVectorsFromMetaDb,
  identifyActiveModels,
  searchVectorsTwoStage,
  blobToFloat32,
} from '../src/db/vectors-store.mjs';
import {
  ARCHIVE_DIR_NAME,
  DEFAULT_HOT_DAYS,
  computeHotCutoffIso,
  quarterOfTimestamp,
  shardPathForQuarter,
  writeArchiveShard,
  listArchiveShards,
  verifyArchiveShard,
  openArchiveShardReadonly,
  resolveColdPtr,
} from '../src/db/archive-shard.mjs';
import {
  META_DB_FILENAME,
  LEGACY_EMBEDDED_GRAPH_TABLES,
  inspectTieredStorageHealth,
  ensureExternalContentFtsSchema,
  ensureArchiveRegistryTables,
  runDatabaseMaintenance,
} from '../src/db/tiered-storage.mjs';

export const RECEIPT_FILENAME = 'tiered-migration-receipt.json';
export const BACKUP_MANIFEST_FILENAME = 'backup-manifest.json';

// ── 通用文件系统与哈希辅助 ─────────────────────────────────────────────────

function sha256File(filePath) {
  const hash = createHash('sha256');
  const fd = fs.openSync(filePath, 'r');
  try {
    const buf = Buffer.allocUnsafe(1024 * 1024);
    for (;;) {
      const n = fs.readSync(fd, buf, 0, buf.length, null);
      if (n <= 0) break;
      hash.update(n === buf.length ? buf : buf.subarray(0, n));
    }
  } finally {
    fs.closeSync(fd);
  }
  return hash.digest('hex');
}

function fileSizeSafe(p) {
  try { return fs.existsSync(p) && fs.statSync(p).isFile() ? fs.statSync(p).size : 0; }
  catch { return 0; }
}

function tableExists(db, name) {
  return db.prepare("SELECT 1 AS x FROM sqlite_master WHERE type='table' AND name=?").get(name) !== undefined;
}

function movePathSafe(src, dst) {
  fs.mkdirSync(path.dirname(dst), { recursive: true });
  try {
    fs.renameSync(src, dst);
  } catch (err) {
    if (err && err.code === 'EXDEV') {
      const st = fs.statSync(src);
      if (st.isDirectory()) {
        fs.cpSync(src, dst, { recursive: true });
        fs.rmSync(src, { recursive: true, force: true });
      } else {
        fs.copyFileSync(src, dst);
        fs.rmSync(src, { force: true });
      }
      return;
    }
    throw err;
  }
}

function formatMiB(bytes) {
  const n = Number(bytes) || 0;
  if (n >= 1024 * 1024 * 1024) return (n / (1024 * 1024 * 1024)).toFixed(2) + ' GiB';
  return (n / (1024 * 1024)).toFixed(2) + ' MiB';
}

function failMig(code, message, details) {
  const err = new Error(message);
  err.code = code;
  if (details !== undefined) err.details = details;
  throw err;
}

// 确定性伪随机洗牌（xorshift32），确保抽样既均匀又可复现
function deterministicShuffle(arr, seed = 20261203) {
  const out = arr.slice();
  let s = seed >>> 0;
  for (let i = out.length - 1; i > 0; i -= 1) {
    s ^= (s << 13) >>> 0;
    s ^= (s >>> 17) >>> 0;
    s ^= (s << 5) >>> 0;
    const j = s % (i + 1);
    const tmp = out[i]; out[i] = out[j]; out[j] = tmp;
  }
  return out;
}

// ── Mode 1: --dry-run（纯只读评估，0 字节改动）────────────────────────────────

export function dryRunTieredMigration(options = {}) {
  const o = options || {};
  if (!o.libraryDir) failMig('INVALID_INPUT', '--library <dir> is required');
  const libraryDir = path.resolve(o.libraryDir);
  const report = inspectTieredStorageHealth({
    libraryDir,
    hotDays: o.hotDays === undefined ? DEFAULT_HOT_DAYS : Number(o.hotDays),
    cutoffIso: o.cutoffIso || null,
    anchorIso: o.anchorIso || null,
    nowMs: o.nowMs,
    exactDbstat: o.exactDbstat === true,
  });
  return {
    mode: 'dry-run',
    ok: true,
    bytesWritten: 0,
    health: report,
  };
}

// ── 影子库构建：逐表无损复制辅助 ───────────────────────────────────────────

function copySimpleTable(srcDb, dstDb, tableName, columns, orderBySql = 'rowid') {
  if (!tableExists(srcDb, tableName)) return 0;
  const srcCols = new Set(srcDb.prepare('PRAGMA table_info(' + tableName + ')').all().map((c) => c.name));
  const activeCols = columns.filter((c) => srcCols.has(c));
  if (activeCols.length === 0) return 0;
  const colList = activeCols.join(', ');
  const ph = activeCols.map(() => '?').join(', ');
  const ins = dstDb.prepare('INSERT INTO ' + tableName + ' (' + colList + ') VALUES (' + ph + ')');
  let count = 0;
  const sel = srcDb.prepare('SELECT ' + colList + ' FROM ' + tableName + ' ORDER BY ' + orderBySql);
  for (const row of sel.iterate()) {
    ins.run(...activeCols.map((c) => row[c]));
    count += 1;
  }
  return count;
}

function syncSqliteSequence(srcDb, dstDb, tableName) {
  try {
    if (!tableExists(srcDb, 'sqlite_sequence') || !tableExists(dstDb, 'sqlite_sequence')) return;
    const row = srcDb.prepare('SELECT seq FROM sqlite_sequence WHERE name=?').get(tableName);
    if (!row) return;
    dstDb.prepare('DELETE FROM sqlite_sequence WHERE name=?').run(tableName);
    dstDb.prepare('INSERT INTO sqlite_sequence (name, seq) VALUES (?, ?)').run(tableName, Number(row.seq));
  } catch { /* ignore */ }
}

function copyMoLedgerExact(srcDb, dstDb) {
  if (!tableExists(srcDb, 'mo_ledger')) return { batches: 0, rows: 0 };

  // 1. 保留并临时卸载 mo_ledger 与 mo_import_batches 上的写入触发器，按原 row_id 100% 无损复制，再逐个重建原触发器。
  const triggerRows = dstDb.prepare(
    "SELECT name, sql FROM sqlite_master WHERE type='trigger' AND tbl_name IN ('mo_ledger', 'mo_import_batches') AND sql IS NOT NULL",
  ).all();

  for (const tr of triggerRows) {
    dstDb.exec('DROP TRIGGER IF EXISTS "' + tr.name.replace(/"/g, '""') + '"');
  }

  const batches = copySimpleTable(
    srcDb, dstDb, 'mo_import_batches',
    ['batch_id', 'source_path', 'source_sha256', 'source_bytes', 'physical_lines', 'blank_lines', 'rows_imported', 'imported_at', 'importer'],
    'batch_id ASC',
  );
  syncSqliteSequence(srcDb, dstDb, 'mo_import_batches');

  const rows = copySimpleTable(
    srcDb, dstDb, 'mo_ledger',
    ['row_id', 't', 'type', 'text', 'by', 'actor_session', 'ref', 'feel', 'by_user', 'legacy_line', 'legacy_raw', 'import_batch_id'],
    'row_id ASC',
  );
  syncSqliteSequence(srcDb, dstDb, 'mo_ledger');

  for (const tr of triggerRows) {
    dstDb.exec(tr.sql);
  }
  return { batches, rows };
}

function copyTriggerProtectedTable(srcDb, dstDb, tableName, columns, orderBySql) {
  if (!tableExists(srcDb, tableName)) return 0;
  const triggerRows = dstDb.prepare(
    "SELECT name, sql FROM sqlite_master WHERE type='trigger' AND tbl_name = ? AND sql IS NOT NULL",
  ).all(tableName);
  for (const tr of triggerRows) {
    dstDb.exec('DROP TRIGGER IF EXISTS "' + tr.name.replace(/"/g, '""') + '"');
  }
  const n = copySimpleTable(srcDb, dstDb, tableName, columns, orderBySql);
  syncSqliteSequence(srcDb, dstDb, tableName);
  for (const tr of triggerRows) {
    dstDb.exec(tr.sql);
  }
  return n;
}

// ── 5 项硬核无损对账（verifyTieredMigration）────────────────────────────────

function hashMoLedgerRows(db) {
  const h = createHash('sha256');
  let count = 0;
  if (!tableExists(db, 'mo_ledger')) return { count: 0, sha256: h.digest('hex'), rows: [] };
  const cols = ['row_id', 't', 'type', 'text', 'by', 'actor_session', 'ref', 'feel', 'by_user', 'legacy_line', 'legacy_raw', 'import_batch_id'];
  const presentCols = new Set(db.prepare('PRAGMA table_info(mo_ledger)').all().map((c) => c.name));
  const selectExpr = cols.map((c) => (presentCols.has(c) ? c : ('NULL AS ' + c))).join(', ');
  const rows = db.prepare('SELECT ' + selectExpr + ' FROM mo_ledger ORDER BY row_id ASC').all();
  for (const r of rows) {
    const rec = cols.map((c) => r[c] === undefined ? null : r[c]);
    h.update(JSON.stringify(rec)).update('\n');
    count += 1;
  }
  return { count, sha256: h.digest('hex'), rows };
}

function exactCosineTopK(db, tableName, modelKey, queryVec, dim, topK) {
  let qNormSq = 0;
  for (let i = 0; i < dim; i += 1) qNormSq += queryVec[i] * queryVec[i];
  const qNorm = Math.sqrt(qNormSq);
  const isWindow = tableName === 'echo_word_windows';
  const sql = isWindow
    ? 'SELECT echo_source_id, word_ord, window_ord, vector_blob FROM echo_word_windows WHERE model_key=?'
    : 'SELECT echo_source_id, word_ord, vector_blob FROM echo_word_vectors WHERE model_key=?';
  const scored = [];
  for (const r of db.prepare(sql).iterate(modelKey)) {
    const fv = blobToFloat32(r.vector_blob, dim);
    let dot = 0;
    let vnSq = 0;
    for (let i = 0; i < dim; i += 1) {
      dot += queryVec[i] * fv[i];
      vnSq += fv[i] * fv[i];
    }
    const vNorm = Math.sqrt(vnSq);
    const score = (qNorm > 0 && vNorm > 0) ? (dot / (qNorm * vNorm)) : 0;
    scored.push({
      echoSourceId: String(r.echo_source_id),
      wordOrd: Number(r.word_ord),
      windowOrd: isWindow ? Number(r.window_ord) : null,
      score,
    });
  }
  scored.sort((a, b) =>
    (b.score - a.score)
    || a.echoSourceId.localeCompare(b.echoSourceId)
    || (a.wordOrd - b.wordOrd)
    || ((a.windowOrd || 0) - (b.windowOrd || 0)),
  );
  return scored.slice(0, topK);
}

/**
 * 执行全部 5 项硬核无损对账（任何 1 项不通过，ok 必为 false！）：
 *   1. mo_ledger 全量逐行比对（100% 字节一致）；
 *   2. echo_words（热库 + 全冷分片）总行数 & content_hash 集合 100% 一致（+ 全分片校验 & frame_index 守恒）；
 *   3. echo_summaries（含 echo_summary_src_seqs）100% 一致；
 *   4. 随机抽样 1000 条门牌（不足则全量）跨热/冷库解析率 100%；
 *   5. 活跃 model_key 向量数与采样余弦检索结果 Top-5 等价。
 */
export function verifyTieredMigration({
  sourceLibraryDir,
  targetLibraryDir,
  activeModelKeys = null,
  sampleSize = 1000,
  vectorSampleQueries = 5,
} = {}) {
  const srcDir = path.resolve(sourceLibraryDir);
  const dstDir = path.resolve(targetLibraryDir);
  const srcMetaPath = path.join(srcDir, META_DB_FILENAME);
  const dstMetaPath = path.join(dstDir, META_DB_FILENAME);
  const dstVecPath = path.join(dstDir, VECTORS_DB_FILENAME);

  const srcDb = openDatabase(srcMetaPath, { readOnly: true });
  configureConnection(srcDb, { readOnly: true, timeoutMs: 5000 });
  const dstDb = openDatabase(dstMetaPath, { readOnly: true });
  configureConnection(dstDb, { readOnly: true, timeoutMs: 5000 });

  let dstVecStore = null;
  if (fs.existsSync(dstVecPath)) {
    dstVecStore = openVectorsStore(dstVecPath, { readOnly: true });
  }

  try {
    const checks = [];

    // ── Check 1: mo_ledger 全量逐行字节一致 ───────────────────────────────
    {
      const srcMo = hashMoLedgerRows(srcDb);
      const dstMo = hashMoLedgerRows(dstDb);
      let firstMismatch = null;
      if (srcMo.count !== dstMo.count || srcMo.sha256 !== dstMo.sha256) {
        const len = Math.max(srcMo.rows.length, dstMo.rows.length);
        for (let i = 0; i < len; i += 1) {
          const a = JSON.stringify(srcMo.rows[i] || null);
          const b = JSON.stringify(dstMo.rows[i] || null);
          if (a !== b) { firstMismatch = { index: i, src: srcMo.rows[i] || null, dst: dstMo.rows[i] || null }; break; }
        }
      }
      const ok = srcMo.count === dstMo.count && srcMo.sha256 === dstMo.sha256 && firstMismatch === null;
      checks.push({
        id: '1_mo_ledger_exact',
        ok,
        sourceRows: srcMo.count,
        targetRows: dstMo.count,
        sourceSha256: srcMo.sha256,
        targetSha256: dstMo.sha256,
        firstMismatch,
      });
    }

    // ── Check 2: echo_words（热库 + 全冷分片）总行数 & content_hash 集合 100% 一致 ──
    {
      const srcMap = new Map();
      let srcCount = 0;
      if (tableExists(srcDb, 'echo_words')) {
        for (const r of srcDb.prepare('SELECT echo_source_id, word_ord, content_hash FROM echo_words').iterate()) {
          srcMap.set(r.echo_source_id + '\0' + r.word_ord, String(r.content_hash));
          srcCount += 1;
        }
      }

      const dstMap = new Map();
      let hotCount = 0;
      let coldCount = 0;
      const duplicateKeys = [];
      const shardVerifications = [];

      if (tableExists(dstDb, 'echo_words')) {
        for (const r of dstDb.prepare('SELECT echo_source_id, word_ord, content_hash FROM echo_words').iterate()) {
          const k = r.echo_source_id + '\0' + r.word_ord;
          if (dstMap.has(k)) duplicateKeys.push(k);
          dstMap.set(k, String(r.content_hash));
          hotCount += 1;
        }
      }

      const shards = listArchiveShards(dstDir);
      for (const shard of shards) {
        const ver = verifyArchiveShard(shard.path);
        shardVerifications.push({ quarter: shard.quarter, ok: ver.ok, problems: ver.problems, wordsCount: ver.actual ? ver.actual.wordsCount : 0 });
        const ro = openArchiveShardReadonly(shard.path);
        try {
          for (const r of ro.db.prepare('SELECT echo_source_id, word_ord, content_hash FROM echo_words').iterate()) {
            const k = r.echo_source_id + '\0' + r.word_ord;
            if (dstMap.has(k)) duplicateKeys.push(k);
            dstMap.set(k, String(r.content_hash));
            coldCount += 1;
          }
        } finally {
          ro.close();
        }
      }

      let missingInTarget = 0;
      let hashMismatch = 0;
      let extraInTarget = 0;
      for (const [k, h] of srcMap.entries()) {
        if (!dstMap.has(k)) missingInTarget += 1;
        else if (dstMap.get(k) !== h) hashMismatch += 1;
      }
      for (const k of dstMap.keys()) {
        if (!srcMap.has(k)) extraInTarget += 1;
      }

      // 顺带校验热库 FTS 对齐与 frame_index 热冷守恒
      const hotFtsCount = tableExists(dstDb, 'echo_words_fts_docsize')
        ? Number(dstDb.prepare('SELECT COUNT(*) AS n FROM echo_words_fts_docsize').get().n)
        : (tableExists(dstDb, 'echo_words_fts') ? Number(dstDb.prepare('SELECT COUNT(*) AS n FROM echo_words_fts').get().n) : 0);

      let frameMismatch = 0;
      let srcFramesCount = 0;
      let dstFramesCount = 0;
      if (tableExists(srcDb, 'frame_index')) {
        const srcFrameMap = new Map();
        for (const f of srcDb.prepare('SELECT ptr, content_hash FROM frame_index').iterate()) {
          srcFrameMap.set(String(f.ptr), String(f.content_hash));
          srcFramesCount += 1;
        }
        const dstFrameMap = new Map();
        for (const f of dstDb.prepare('SELECT ptr, content_hash FROM frame_index').iterate()) {
          dstFrameMap.set(String(f.ptr), String(f.content_hash));
          dstFramesCount += 1;
        }
        for (const shard of shards) {
          const ro = openArchiveShardReadonly(shard.path);
          try {
            if (tableExists(ro.db, 'frame_index')) {
              for (const f of ro.db.prepare('SELECT ptr, content_hash FROM frame_index').iterate()) {
                dstFrameMap.set(String(f.ptr), String(f.content_hash));
                dstFramesCount += 1;
              }
            }
          } finally {
            ro.close();
          }
        }
        if (srcFramesCount !== dstFramesCount || srcFrameMap.size !== dstFrameMap.size) {
          frameMismatch += Math.abs(srcFramesCount - dstFramesCount) + 1;
        } else {
          for (const [p, h] of srcFrameMap.entries()) {
            if (dstFrameMap.get(p) !== h) frameMismatch += 1;
          }
        }
      }

      const allShardsOk = shardVerifications.every((s) => s.ok);
      const ok = srcCount === (hotCount + coldCount)
        && duplicateKeys.length === 0
        && missingInTarget === 0
        && hashMismatch === 0
        && extraInTarget === 0
        && hotFtsCount === hotCount
        && allShardsOk
        && frameMismatch === 0;

      checks.push({
        id: '2_echo_words_conservation',
        ok,
        sourceWords: srcCount,
        targetHotWords: hotCount,
        targetColdWords: coldCount,
        targetTotalWords: hotCount + coldCount,
        hotFtsRows: hotFtsCount,
        duplicateKeys: duplicateKeys.length,
        missingInTarget,
        hashMismatch,
        extraInTarget,
        shardVerifications,
        sourceFrames: srcFramesCount,
        targetFrames: dstFramesCount,
        frameMismatch,
      });
    }

    // ── Check 3: echo_summaries + echo_summary_src_seqs 100% 一致 ─────────
    {
      const hashSummaries = (db) => {
        const h = createHash('sha256');
        let count = 0;
        let seqCount = 0;
        if (tableExists(db, 'echo_summaries')) {
          for (const r of db.prepare(
            'SELECT echo_source_id, cmp_id, ord, src_line, t, session, ws, log, shadowed_tokens, shadowed_chars, provider, model, status, summary, full_json, src_seq_count, content_hash FROM echo_summaries ORDER BY echo_source_id, cmp_id',
          ).iterate()) {
            h.update(JSON.stringify(r)).update('\n');
            count += 1;
          }
        }
        if (tableExists(db, 'echo_summary_src_seqs')) {
          for (const r of db.prepare(
            'SELECT echo_source_id, cmp_id, ord, seq FROM echo_summary_src_seqs ORDER BY echo_source_id, cmp_id, ord',
          ).iterate()) {
            h.update('SEQ:' + r.echo_source_id + '|' + r.cmp_id + '|' + r.ord + '|' + r.seq + '\n');
            seqCount += 1;
          }
        }
        return { count, seqCount, sha256: h.digest('hex') };
      };
      const s = hashSummaries(srcDb);
      const d = hashSummaries(dstDb);
      const ok = s.count === d.count && s.seqCount === d.seqCount && s.sha256 === d.sha256;
      checks.push({
        id: '3_echo_summaries_exact',
        ok,
        sourceSummaries: s.count,
        targetSummaries: d.count,
        sourceSrcSeqs: s.seqCount,
        targetSrcSeqs: d.seqCount,
        sourceSha256: s.sha256,
        targetSha256: d.sha256,
      });
    }

    // ── Check 4: 随机抽样 1000 条门牌（不足全量）跨热/冷解析率 100% ───────
    {
      const sourceWordTotal = tableExists(srcDb, 'echo_words')
        ? Number(srcDb.prepare('SELECT COUNT(*) AS n FROM echo_words').get().n)
        : 0;
      let allRows = [];
      if (tableExists(srcDb, 'echo_words') && tableExists(srcDb, 'echo_index_sources')) {
        allRows = srcDb.prepare([
          'SELECT w.echo_source_id, w.word_ord, w.session, w.seq, w.content_hash, w.text, s.namespace',
          'FROM echo_words w JOIN echo_index_sources s ON s.echo_source_id = w.echo_source_id',
          'ORDER BY w.echo_source_id, w.word_ord',
        ].join(' ')).all();
      }
      const targetSampleCount = Math.min(Math.max(1, Number(sampleSize) || 1000), allRows.length);
      const sampled = allRows.length <= targetSampleCount
        ? allRows
        : deterministicShuffle(allRows, 20261203).slice(0, targetSampleCount);

      let resolvedHot = 0;
      let resolvedCold = 0;
      const failures = [];

      // 检测每个 (namespace, session, seq) 在源库是否本就有多源同名
      const ptrCounts = new Map();
      for (const r of allRows) {
        const p = makePtr(r.namespace, r.session, Number(r.seq));
        ptrCounts.set(p, (ptrCounts.get(p) || 0) + 1);
      }

      for (const row of sampled) {
        const ptr = makePtr(row.namespace, row.session, Number(row.seq));
        const isMultiSource = (ptrCounts.get(ptr) || 0) > 1;
        let got = null;
        try {
          if (isMultiSource) {
            // 多源同名门牌显式按 echoSourceId 核验
            const hotRow = dstDb.prepare('SELECT text, content_hash FROM echo_words WHERE echo_source_id=? AND session=? AND seq=?').get(row.echo_source_id, row.session, Number(row.seq));
            if (hotRow) {
              got = { tier: 'hot', word: { text: hotRow.text, contentHash: hotRow.content_hash } };
            } else {
              const coldRes = resolveColdPtr({ libraryDir: dstDir, ptr, echoSourceId: row.echo_source_id });
              if (coldRes && coldRes.kind === 'word') got = { tier: 'cold', word: coldRes.word };
            }
          } else {
            const res = openEchoPtr(dstDb, ptr, { libraryDir: dstDir, includeCold: true });
            got = { tier: res.tier === 'cold' ? 'cold' : 'hot', word: res.word };
          }
        } catch (err) {
          failures.push({ ptr, echoSourceId: row.echo_source_id, reason: err && err.message ? err.message : String(err) });
          continue;
        }
        if (!got || !got.word) {
          failures.push({ ptr, echoSourceId: row.echo_source_id, reason: 'unresolved' });
          continue;
        }
        if (got.word.contentHash !== row.content_hash || got.word.text !== row.text) {
          failures.push({ ptr, echoSourceId: row.echo_source_id, reason: 'content_mismatch' });
          continue;
        }
        if (got.tier === 'cold') resolvedCold += 1;
        else resolvedHot += 1;
      }

      const resolvedTotal = resolvedHot + resolvedCold;
      let status = 'verified';
      let skipped = false;
      let skippedReason = null;
      let resolutionRate = null;
      let ok = false;

      if (sampled.length === 0) {
        if (sourceWordTotal > 0) {
          // 源库存在 echo_words 但 JOIN 抽样为空：绝不允许真空判通过！
          status = 'empty-sample-mismatch';
          resolutionRate = 0;
          ok = false;
          failures.push({
            ptr: null,
            echoSourceId: null,
            reason: `empty-sample-despite-source-words (sourceWordTotal=${sourceWordTotal})`,
          });
        } else {
          // 源库本身无词条：显式标记 skipped/empty-sample，绝不伪造 resolutionRate=1 (100%)
          status = 'skipped';
          skipped = true;
          skippedReason = 'empty-sample';
          resolutionRate = null;
          ok = true;
        }
      } else {
        resolutionRate = resolvedTotal / sampled.length;
        ok = failures.length === 0 && resolvedTotal === sampled.length;
        status = ok ? 'verified' : 'failed';
      }

      checks.push({
        id: '4_ptr_sample_resolution',
        ok,
        status,
        skipped,
        ...(skippedReason ? { skippedReason } : {}),
        sourceWordTotal,
        sampled: sampled.length,
        resolvedHot,
        resolvedCold,
        resolvedTotal,
        resolutionRate,
        failures: failures.slice(0, 10),
      });
    }

    // ── Check 5: 活跃 model_key 向量数与采样余弦检索 Top-5 等价 ───────────
    {
      const srcVecAnalysis = identifyActiveModels(srcDb, { activeModelKeys });
      const activeKeys = srcVecAnalysis.activeModelKeys;
      const modelReports = [];
      let allOk = true;

      if (activeKeys.length > 0 && !dstVecStore) {
        allOk = false;
        modelReports.push({ ok: false, reason: 'vectors.sqlite missing in target directory while source has active models' });
      } else {
        for (const mk of activeKeys) {
          const srcModel = srcVecAnalysis.allModels.find((m) => m.modelKey === mk);
          if (!srcModel) continue;
          const vecDb = dstVecStore.db;
          const dstWinCount = Number(vecDb.prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE model_key=?').get(mk).n);
          const dstWordCount = Number(vecDb.prepare('SELECT COUNT(*) AS n FROM echo_word_vectors WHERE model_key=?').get(mk).n);
          const countsMatch = dstWinCount === srcModel.windowRows && dstWordCount === srcModel.wordRows;

          const targetTable = srcModel.windowRows > 0 ? 'echo_word_windows'
            : (srcModel.wordRows > 0 ? 'echo_word_vectors' : null);

          let queriesTested = 0;
          let top5Equivalent = true;
          const queryDiffs = [];

          if (targetTable && countsMatch) {
            const totalForTable = targetTable === 'echo_word_windows' ? srcModel.windowRows : srcModel.wordRows;
            const kQueries = Math.min(Math.max(1, Number(vectorSampleQueries) || 5), totalForTable);
            // 确定性等步长抽取真实向量作为查询（含混合双向量插值查询，防止只测自己=1.0）
            const step = Math.max(1, Math.floor(totalForTable / kQueries));
            const sampleBlobs = [];
            for (let qIdx = 0; qIdx < kQueries; qIdx += 1) {
              const offset = Math.min(totalForTable - 1, qIdx * step);
              const row = srcDb.prepare('SELECT vector_blob FROM ' + targetTable + ' WHERE model_key=? ORDER BY rowid LIMIT 1 OFFSET ?').get(mk, offset);
              if (row && row.vector_blob) sampleBlobs.push(blobToFloat32(row.vector_blob, srcModel.dimension));
            }

            const topK = Math.min(5, totalForTable);
            for (let qi = 0; qi < sampleBlobs.length; qi += 1) {
              // 混合当前向量与下一向量（0.85 / 0.15），形成非平凡查询向量
              const baseVec = sampleBlobs[qi];
              const nextVec = sampleBlobs[(qi + 1) % sampleBlobs.length];
              const qVec = new Float32Array(srcModel.dimension);
              for (let d = 0; d < srcModel.dimension; d += 1) {
                qVec[d] = qi === 0 ? baseVec[d] : (baseVec[d] * 0.85 + nextVec[d] * 0.15);
              }
              const expected = exactCosineTopK(srcDb, targetTable, mk, qVec, srcModel.dimension, topK);
              const actual = searchVectorsTwoStage(vecDb, qVec, {
                modelKey: mk,
                table: targetTable === 'echo_word_windows' ? 'windows' : 'words',
                topK,
                coarseK: Math.max(topK * 16, 128),
              });
              queriesTested += 1;

              const keyOf = (r) => r.echoSourceId + '|' + r.wordOrd + '|' + (r.windowOrd === null ? '' : r.windowOrd);
              const expTop = expected.map((r) => ({ k: keyOf(r), s: r.score }));
              const actTop = actual.results.map((r) => ({ k: keyOf(r), s: r.score }));
              const sameLen = expTop.length === actTop.length;
              let matched = sameLen;
              if (sameLen) {
                for (let j = 0; j < expTop.length; j += 1) {
                  // 分数相等的 tie 或同一键且 Float32 精度差 < 1e-5
                  const scoreClose = Math.abs(expTop[j].s - actTop[j].s) < 1e-5;
                  if (!scoreClose || (expTop[j].k !== actTop[j].k && Math.abs(expTop[j].s - actTop[j].s) >= 1e-6)) {
                    matched = false;
                    break;
                  }
                }
              }
              if (!matched) {
                top5Equivalent = false;
                queryDiffs.push({ queryIndex: qi, expected: expTop, actual: actTop });
              }
            }
          }

          const modelOk = countsMatch && top5Equivalent;
          if (!modelOk) allOk = false;
          modelReports.push({
            modelKey: mk,
            ok: modelOk,
            sourceWindowRows: srcModel.windowRows,
            targetWindowRows: dstWinCount,
            sourceWordRows: srcModel.wordRows,
            targetWordRows: dstWordCount,
            queriesTested,
            top5Equivalent,
            queryDiffs,
          });
        }
      }

      checks.push({
        id: '5_active_vectors_top5_equivalence',
        ok: allOk,
        activeModelKeys: activeKeys,
        models: modelReports,
      });
    }

    return {
      ok: checks.every((c) => c.ok),
      checks,
    };
  } finally {
    srcDb.close();
    dstDb.close();
    if (dstVecStore) dstVecStore.close();
  }
}

// ── Mode 2: --shadow（独立影子目录构建四域瘦身库 + 5 项硬核对账）─────────────

export function shadowTieredMigration(options = {}) {
  const o = options || {};
  if (!o.libraryDir) failMig('INVALID_INPUT', '--library <dir> is required');
  if (!o.outDir) failMig('INVALID_INPUT', '--out <shadowDir> is required');

  const srcDir = path.resolve(o.libraryDir);
  const shadowDir = path.resolve(o.outDir);
  const srcMetaPath = path.join(srcDir, META_DB_FILENAME);

  if (!fs.existsSync(srcMetaPath)) {
    failMig('META_DB_NOT_FOUND', 'source meta.sqlite not found: ' + srcMetaPath, { srcMetaPath });
  }
  if (srcDir.toLowerCase() === shadowDir.toLowerCase()) {
    failMig('SHADOW_DIR_COLLISION', '--out shadow directory must be different from --library directory', { srcDir, shadowDir });
  }
  if (fs.existsSync(shadowDir)) {
    const existing = fs.readdirSync(shadowDir);
    if (existing.length > 0 && o.force !== true) {
      failMig('SHADOW_DIR_NOT_EMPTY', 'shadow output directory is not empty (pass --force to overwrite): ' + shadowDir, { shadowDir });
    }
    if (o.force === true) {
      fs.rmSync(shadowDir, { recursive: true, force: true });
    }
  }
  fs.mkdirSync(shadowDir, { recursive: true });

  const hotDays = o.hotDays === undefined ? DEFAULT_HOT_DAYS : Number(o.hotDays);
  const cutoffIso = computeHotCutoffIso({
    cutoffIso: o.cutoffIso || null,
    anchorIso: o.anchorIso || null,
    nowMs: o.nowMs,
    hotDays,
  });
  const cutoffMs = Date.parse(cutoffIso);
  const nowIso = o.nowIso || new Date().toISOString();

  const beforeMetaBytes = fileSizeSafe(srcMetaPath);
  const beforeWalBytes = fileSizeSafe(srcMetaPath + '-wal');
  const shadowMetaPath = path.join(shadowDir, META_DB_FILENAME);
  const shadowVecPath = path.join(shadowDir, VECTORS_DB_FILENAME);

  const srcDb = openDatabase(srcMetaPath, { readOnly: true });
  configureConnection(srcDb, { readOnly: true, timeoutMs: 5000 });

  const shadowStore = openMetaStore({ path: shadowMetaPath, mode: 'readwrite' });
  let shadowVecStore = null;

  try {
    // Step 1: 初始化标准 v14 热库 schema，并保留源库原始 schema_migrations 历史记录
    shadowStore.migrate();
    const dstDb = shadowStore.db;
    dstDb.exec('PRAGMA foreign_keys = OFF');

    if (tableExists(srcDb, 'schema_migrations')) {
      dstDb.exec('DELETE FROM schema_migrations');
      copySimpleTable(
        srcDb, dstDb, 'schema_migrations',
        ['version', 'name', 'checksum', 'applied_at', 'node_version', 'sqlite_version'],
        'version ASC',
      );
    }

    // Step 2: 逐行无损复制核心元数据与《墨》台账
    const moCopied = copyMoLedgerExact(srcDb, dstDb);
    const sourcesCopied = copyTriggerProtectedTable(
      srcDb, dstDb, 'sources',
      ['source_id', 'kind', 'namespace', 'authority', 'raw_path', 'path_kind', 'created_at', 'updated_at', 'meta_json'],
      'source_id ASC',
    );
    const sessionsCopied = copySimpleTable(
      srcDb, dstDb, 'sessions',
      ['source_id', 'session_id', 'container_id', 'first_seen_at', 'last_seen_at', 'meta_json'],
      'source_id, session_id',
    );
    const cursorsCopied = copySimpleTable(
      srcDb, dstDb, 'sync_cursors',
      ['source_id', 'stream_key', 'session_id', 'next_seq', 'frame_ordinal', 'tail_offset', 'file_fingerprint', 'tail_state', 'updated_at'],
      'source_id, stream_key',
    );
    const relocationsCopied = copySimpleTable(
      srcDb, dstDb, 'source_relocations',
      ['relocation_id', 'source_id', 'old_root', 'new_root', 'frames_total', 'frames_relocatable', 'frames_unresolved', 'at'],
      'relocation_id ASC',
    );
    const artifactsCopied = copySimpleTable(
      srcDb, dstDb, 'artifacts',
      ['artifact_id', 'source_id', 'rel_path', 'kind', 'title', 'producer_session', 'producer_task', 'created_at', 'updated_at', 'status', 'bytes', 'sha256', 'metadata_json', 'last_seen_at'],
      'artifact_id ASC',
    );
    const artifactEventsCopied = copyTriggerProtectedTable(
      srcDb, dstDb, 'artifact_events',
      ['event_id', 'artifact_id', 'action', 'from_status', 'to_status', 'bytes', 'sha256', 'detail_json', 'created_at'],
      'event_id ASC',
    );

    const echoSourcesCopied = copySimpleTable(
      srcDb, dstDb, 'echo_index_sources',
      ['echo_source_id', 'source_path', 'source_version', 'namespace', 'generation', 'state', 'cursor_seq', 'cursor_json', 'words_count', 'summaries_count', 'src_seq_count', 'source_sha256', 'source_bytes', 'built_at', 'imported_at', 'importer'],
      'echo_source_id ASC',
    );
    const echoBuildsCopied = copyTriggerProtectedTable(
      srcDb, dstDb, 'echo_source_builds',
      ['build_id', 'echo_source_id', 'generation', 'source_sha256', 'source_bytes', 'words_count', 'summaries_count', 'src_seq_count', 'cursor_seq', 'cursor_json', 'built_at', 'imported_at', 'importer'],
      'build_id ASC',
    );
    const echoSummariesCopied = copySimpleTable(
      srcDb, dstDb, 'echo_summaries',
      ['echo_source_id', 'cmp_id', 'ord', 'src_line', 't', 'session', 'ws', 'log', 'shadowed_tokens', 'shadowed_chars', 'provider', 'model', 'status', 'summary', 'full_json', 'src_seq_count', 'content_hash'],
      'echo_source_id, cmp_id',
    );
    const echoSrcSeqsCopied = copySimpleTable(
      srcDb, dstDb, 'echo_summary_src_seqs',
      ['echo_source_id', 'cmp_id', 'ord', 'seq'],
      'echo_source_id, cmp_id, ord',
    );

    // 重建 echo_summaries_fts 与 echo_summaries 严格对齐
    if (echoSummariesCopied > 0) {
      dstDb.exec('DELETE FROM echo_summaries_fts');
      const insSumFts = dstDb.prepare('INSERT INTO echo_summaries_fts (rowid, search_text, raw_text, echo_source_id, cmp_id) VALUES (?, ?, ?, ?, ?)');
      for (const s of dstDb.prepare('SELECT rowid AS rid, echo_source_id, cmp_id, summary FROM echo_summaries ORDER BY rowid').iterate()) {
        const built = buildSearchText(s.summary);
        insSumFts.run(Number(s.rid), built.searchText, s.summary, s.echo_source_id, s.cmp_id);
      }
    }

    // Step 3: 热/冷切分 echo_words 与 frame_index
    const coldQuarterWords = new Map(); // quarter -> row[]
    const coldQuarterFrames = new Map(); // quarter -> row[]
    const hotWordsCountBySource = new Map();
    const coldWordsCountBySourceQuarter = new Map(); // `${sid}|${q}` -> count
    let hotWordsTotal = 0;
    let coldWordsTotal = 0;

    if (tableExists(srcDb, 'echo_words')) {
      const hasContentClass = srcDb.prepare('PRAGMA table_info(echo_words)').all().some((c) => c.name === 'content_class');
      const selWordsSql = hasContentClass
        ? 'SELECT echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class FROM echo_words ORDER BY echo_source_id, word_ord'
        : "SELECT echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, 'other' AS content_class FROM echo_words ORDER BY echo_source_id, word_ord";
      const insHotWord = dstDb.prepare([
        'INSERT INTO echo_words (',
        '  echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,',
        '  role, kind, len, truncated, text, content_hash, content_class',
        ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
      ].join(' '));

      dstDb.exec('BEGIN IMMEDIATE');
      try {
        for (const r of srcDb.prepare(selWordsSql).iterate()) {
          const tsMs = Date.parse(String(r.t || ''));
          const q = (hotDays > 0 && Number.isFinite(tsMs) && tsMs < cutoffMs) ? quarterOfTimestamp(tsMs) : null;
          if (q) {
            let bucket = coldQuarterWords.get(q);
            if (!bucket) { bucket = []; coldQuarterWords.set(q, bucket); }
            bucket.push(Object.assign({}, r));
            coldWordsTotal += 1;
            const key = r.echo_source_id + '|' + q;
            coldWordsCountBySourceQuarter.set(key, (coldWordsCountBySourceQuarter.get(key) || 0) + 1);
          } else {
            insHotWord.run(
              r.echo_source_id, Number(r.word_ord), Number(r.src_line), r.t, r.session, r.ws ?? null,
              Number(r.seq), r.turn === undefined ? null : r.turn, r.log ?? null, r.role, r.kind,
              Number(r.len), Number(r.truncated), r.text, r.content_hash, r.content_class || 'other',
            );
            hotWordsTotal += 1;
            hotWordsCountBySource.set(r.echo_source_id, (hotWordsCountBySource.get(r.echo_source_id) || 0) + 1);
          }
        }
        // 更新热库 echo_index_sources.words_count 为热库实留行数（保持热库 aligned=true 自洽）
        const updSrcCount = dstDb.prepare('UPDATE echo_index_sources SET words_count = ? WHERE echo_source_id = ?');
        for (const s of dstDb.prepare('SELECT echo_source_id FROM echo_index_sources').all()) {
          updSrcCount.run(hotWordsCountBySource.get(s.echo_source_id) || 0, s.echo_source_id);
        }
        dstDb.exec('COMMIT');
      } catch (err) {
        try { dstDb.exec('ROLLBACK'); } catch {}
        throw err;
      }
    }

    // 切分 frame_index（open tail_state 的活跃流帧永远留在热库）
    let hotFramesTotal = 0;
    let coldFramesTotal = 0;
    if (tableExists(srcDb, 'frame_index')) {
      const openSessions = new Set();
      if (tableExists(srcDb, 'sync_cursors')) {
        for (const c of srcDb.prepare("SELECT source_id, session_id FROM sync_cursors WHERE tail_state = 'open' AND session_id IS NOT NULL").all()) {
          openSessions.add(c.source_id + '\0' + c.session_id);
        }
      }
      const insHotFrame = dstDb.prepare([
        'INSERT INTO frame_index (',
        '  source_id, session_id, seq, raw_path, frame_ordinal, authority, ptr, snippet,',
        '  content_hash, indexed_at, raw_rel_path, type, event_at, snippet_truncated',
        ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
      ].join(' '));

      dstDb.exec('BEGIN IMMEDIATE');
      try {
        for (const f of srcDb.prepare('SELECT * FROM frame_index ORDER BY rowid ASC').iterate()) {
          const isOpen = openSessions.has(f.source_id + '\0' + f.session_id);
          const ts = f.event_at || f.indexed_at;
          const tsMs = Date.parse(String(ts || ''));
          const q = (!isOpen && hotDays > 0 && o.skipFrameArchive !== true && Number.isFinite(tsMs) && tsMs < cutoffMs)
            ? quarterOfTimestamp(tsMs)
            : null;
          if (q) {
            let bucket = coldQuarterFrames.get(q);
            if (!bucket) { bucket = []; coldQuarterFrames.set(q, bucket); }
            bucket.push(Object.assign({}, f));
            coldFramesTotal += 1;
          } else {
            insHotFrame.run(
              f.source_id, f.session_id, Number(f.seq), f.raw_path, Number(f.frame_ordinal), f.authority,
              f.ptr, f.snippet, f.content_hash, f.indexed_at,
              f.raw_rel_path ?? null, f.type ?? null, f.event_at ?? null, Number(f.snippet_truncated || 0),
            );
            hotFramesTotal += 1;
          }
        }
        dstDb.exec('COMMIT');
      } catch (err) {
        try { dstDb.exec('ROLLBACK'); } catch {}
        throw err;
      }
    }

    // Step 4: 封存只读季度冷归档分片 archive/echo-YYYYQ#.sqlite 并登记热库元数据
    const allQuarters = Array.from(new Set([...coldQuarterWords.keys(), ...coldQuarterFrames.keys()])).sort();
    const writtenShards = [];
    if (allQuarters.length > 0) {
      const allEchoSources = tableExists(srcDb, 'echo_index_sources') ? srcDb.prepare('SELECT * FROM echo_index_sources').all() : [];
      const allFrameSources = tableExists(srcDb, 'sources') ? srcDb.prepare('SELECT * FROM sources').all() : [];
      const allFrameSessions = tableExists(srcDb, 'sessions') ? srcDb.prepare('SELECT * FROM sessions').all() : [];

      ensureArchiveRegistryTables(dstDb);
      const insReg = dstDb.prepare([
        'INSERT OR REPLACE INTO echo_archive_registry (quarter, shard_id, file_name, words_count, frames_count, min_t, max_t, manifest_sha256, sealed_at)',
        'VALUES (?,?,?,?,?,?,?,?,?)',
      ].join(' '));
      const insSrcArch = dstDb.prepare(
        'INSERT OR REPLACE INTO echo_source_archive_counts (echo_source_id, quarter, words_count) VALUES (?,?,?)',
      );

      for (const q of allQuarters) {
        const shardPath = shardPathForQuarter(shadowDir, q);
        const qWords = coldQuarterWords.get(q) || [];
        const qFrames = coldQuarterFrames.get(q) || [];
        const res = writeArchiveShard(shardPath, {
          quarter: q,
          echoSources: allEchoSources,
          words: qWords,
          frameSources: allFrameSources,
          frameSessions: allFrameSessions,
          frames: qFrames,
          sealedAt: nowIso,
        });
        writtenShards.push(res);
        insReg.run(
          q, res.shardId, path.basename(res.path),
          res.manifest.wordsCount, res.manifest.framesCount,
          res.manifest.minT, res.manifest.maxT, res.manifest.manifestSha256, res.manifest.sealedAt,
        );
      }

      for (const [key, cnt] of coldWordsCountBySourceQuarter.entries()) {
        const [sid, q] = key.split('|');
        insSrcArch.run(sid, q, cnt);
      }
    }

    // Step 5: 热库 External-Content FTS5 转换（去冗余 raw_text 与 *_content 实表）
    const ftsResult = ensureExternalContentFtsSchema(dstDb, {
      rebuildWords: true,
      rebuildFrames: true,
      force: true,
    });

    // Step 6: 退役热库内旧双轨 echo_graph_* 表
    const retiredGraphTables = [];
    for (const t of LEGACY_EMBEDDED_GRAPH_TABLES) {
      if (tableExists(srcDb, t)) {
        const oldRows = Number(srcDb.prepare('SELECT COUNT(*) AS n FROM ' + t).get().n);
        retiredGraphTables.push({ table: t, retiredRows: oldRows });
      }
      dstDb.exec('DROP TABLE IF EXISTS ' + t);
    }

    // Step 7: 抽离活跃向量至独立 vectors.sqlite 并记录废弃模型 GC 审计
    const srcVecAnalysis = identifyActiveModels(srcDb, { activeModelKeys: o.activeModelKeys });
    let vectorExtractResult = {
      activeModelKeys: [],
      deprecatedModels: [],
      copiedModels: 0,
      copiedWindowRows: 0,
      copiedWordRows: 0,
      gcAuditEntries: [],
    };
    if (srcVecAnalysis.allModels.length > 0) {
      shadowVecStore = openVectorsStore(shadowVecPath, { readOnly: false });
      vectorExtractResult = copyActiveVectorsFromMetaDb(srcDb, shadowVecStore.db, {
        activeModelKeys: o.activeModelKeys,
        withQ8: true,
        now: nowIso,
      });
      runDatabaseMaintenance(shadowVecStore.db, { readonly: false, vacuum: true });
      shadowVecStore.close();
      shadowVecStore = null;
    }

    // Step 8: 恢复外键检查 + 热库 ANALYZE + PRAGMA optimize + VACUUM
    dstDb.exec('PRAGMA foreign_keys = ON');
    const maintenanceResult = runDatabaseMaintenance(dstDb, { readonly: false, vacuum: true });
    // 关闭写入句柄并 checkpoint WAL 使体积测量精确
    try { dstDb.exec('PRAGMA wal_checkpoint(TRUNCATE)'); } catch { /* ignore */ }
    shadowStore.close();
    srcDb.close();

    // Step 9: 5 项硬核无损对账！
    const reconciliation = verifyTieredMigration({
      sourceLibraryDir: srcDir,
      targetLibraryDir: shadowDir,
      activeModelKeys: o.activeModelKeys || null,
      sampleSize: o.sampleSize === undefined ? 1000 : Number(o.sampleSize),
      vectorSampleQueries: o.vectorSampleQueries === undefined ? 5 : Number(o.vectorSampleQueries),
    });

    const afterHotMetaBytes = fileSizeSafe(shadowMetaPath);
    const afterVectorsBytes = fileSizeSafe(shadowVecPath);
    const afterArchivesBytes = writtenShards.reduce((a, s) => a + s.bytes, 0);
    const afterTotalBytes = afterHotMetaBytes + afterVectorsBytes + afterArchivesBytes;

    return {
      mode: 'shadow',
      ok: reconciliation.ok,
      sourceLibraryDir: srcDir,
      shadowDir,
      hotDays,
      cutoffIso,
      copied: {
        moLedgerRows: moCopied.rows,
        moImportBatches: moCopied.batches,
        sources: sourcesCopied,
        sessions: sessionsCopied,
        syncCursors: cursorsCopied,
        sourceRelocations: relocationsCopied,
        artifacts: artifactsCopied,
        artifactEvents: artifactEventsCopied,
        echoSources: echoSourcesCopied,
        echoBuilds: echoBuildsCopied,
        echoSummaries: echoSummariesCopied,
        echoSummarySrcSeqs: echoSrcSeqsCopied,
        hotWords: hotWordsTotal,
        coldWords: coldWordsTotal,
        hotFrames: hotFramesTotal,
        coldFrames: coldFramesTotal,
      },
      fts: {
        wordsRebuilt: ftsResult.wordsFtsRebuilt,
        wordsIndexed: ftsResult.wordsIndexed,
        framesRebuilt: ftsResult.framesFtsRebuilt,
        framesIndexed: ftsResult.framesIndexed,
        echoWordsExternalContent: ftsResult.echoWordsFts.isExternalContent,
        frameFtsExternalContent: ftsResult.frameFts.isExternalContent,
      },
      vectors: {
        path: fs.existsSync(shadowVecPath) ? shadowVecPath : null,
        activeModelKeys: vectorExtractResult.activeModelKeys,
        copiedWindowRows: vectorExtractResult.copiedWindowRows,
        copiedWordRows: vectorExtractResult.copiedWordRows,
        deprecatedRetiredCount: vectorExtractResult.deprecatedModels.length,
        gcAuditEntries: vectorExtractResult.gcAuditEntries,
      },
      retiredLegacyGraphTables: retiredGraphTables,
      archives: writtenShards.map((s) => ({
        quarter: s.quarter,
        shardId: s.shardId,
        path: s.path,
        bytes: s.bytes,
        wordsCount: s.manifest.wordsCount,
        framesCount: s.manifest.framesCount,
        manifestSha256: s.manifest.manifestSha256,
      })),
      maintenance: maintenanceResult,
      sizes: {
        beforeMetaBytes,
        beforeWalBytes,
        beforeTotalBytes: beforeMetaBytes + beforeWalBytes,
        afterHotMetaBytes,
        afterVectorsBytes,
        afterArchivesBytes,
        afterTotalBytes,
        hotMetaSavedBytes: beforeMetaBytes - afterHotMetaBytes,
        hotMetaShrinkRatio: beforeMetaBytes > 0 ? Number(((beforeMetaBytes - afterHotMetaBytes) / beforeMetaBytes).toFixed(4)) : 0,
      },
      reconciliation,
    };
  } catch (err) {
    try { shadowVecStore && shadowVecStore.close(); } catch {}
    try { !shadowStore.closed && shadowStore.close(); } catch {}
    try { srcDb.close(); } catch {}
    throw err;
  }
}

// ── Mode 3: --apply（冷备 SHA-256 封存 → 影子构建 + 5 项硬对账 → 原子替换）──

function collectBackupTargets(libraryDir) {
  const candidates = [
    META_DB_FILENAME,
    META_DB_FILENAME + '-wal',
    META_DB_FILENAME + '-shm',
    VECTORS_DB_FILENAME,
    VECTORS_DB_FILENAME + '-wal',
    VECTORS_DB_FILENAME + '-shm',
  ];
  const files = [];
  for (const rel of candidates) {
    const abs = path.join(libraryDir, rel);
    if (fs.existsSync(abs) && fs.statSync(abs).isFile()) {
      files.push({ rel, abs });
    }
  }
  const archDir = path.join(libraryDir, ARCHIVE_DIR_NAME);
  if (fs.existsSync(archDir) && fs.statSync(archDir).isDirectory()) {
    for (const ent of fs.readdirSync(archDir, { withFileTypes: true })) {
      if (ent.isFile()) {
        files.push({ rel: path.posix.join(ARCHIVE_DIR_NAME, ent.name), abs: path.join(archDir, ent.name) });
      }
    }
  }
  return files;
}

export function applyTieredMigration(options = {}) {
  const o = options || {};
  if (!o.libraryDir) failMig('INVALID_INPUT', '--library <dir> is required');
  if (!o.backupDir) failMig('INVALID_INPUT', '--backup <backupDir> is required');

  const libraryDir = path.resolve(o.libraryDir);
  const backupDir = path.resolve(o.backupDir);
  const metaPath = path.join(libraryDir, META_DB_FILENAME);

  if (!fs.existsSync(metaPath)) {
    failMig('META_DB_NOT_FOUND', 'meta.sqlite not found in library: ' + libraryDir, { metaPath });
  }
  if (libraryDir.toLowerCase() === backupDir.toLowerCase()) {
    failMig('BACKUP_DIR_COLLISION', '--backup directory must not equal --library directory');
  }
  if (fs.existsSync(path.join(backupDir, BACKUP_MANIFEST_FILENAME)) && o.force !== true) {
    failMig('BACKUP_ALREADY_EXISTS', 'backup directory already contains a backup manifest: ' + backupDir, { backupDir });
  }

  const nowIso = o.nowIso || new Date().toISOString();
  const runId = Date.now().toString(36) + '-' + process.pid;

  // Step 1: 完整冷备原库并计算 SHA-256 封存
  fs.mkdirSync(backupDir, { recursive: true });
  const origFiles = collectBackupTargets(libraryDir);
  const backupEntries = [];
  for (const item of origFiles) {
    const dst = path.join(backupDir, item.rel.split('/').join(path.sep));
    fs.mkdirSync(path.dirname(dst), { recursive: true });
    fs.copyFileSync(item.abs, dst);
    const srcSha = sha256File(item.abs);
    const dstSha = sha256File(dst);
    if (srcSha !== dstSha) {
      failMig('BACKUP_VERIFY_FAILED', 'backup copy SHA-256 mismatch for ' + item.rel, { rel: item.rel, srcSha, dstSha });
    }
    backupEntries.push({
      rel: item.rel,
      bytes: fs.statSync(dst).size,
      sha256: dstSha,
    });
  }
  const backupManifest = {
    manifestVersion: 1,
    createdAt: nowIso,
    libraryDir,
    backupDir,
    files: backupEntries,
  };
  fs.writeFileSync(path.join(backupDir, BACKUP_MANIFEST_FILENAME), JSON.stringify(backupManifest, null, 2) + '\n', 'utf8');

  // Step 2: 在同卷临时影子目录构建并执行全部 5 项硬核无损对账
  const shadowDir = path.join(libraryDir, '.tiered-shadow-' + runId);
  let shadowReport;
  try {
    shadowReport = shadowTieredMigration(Object.assign({}, o, {
      libraryDir,
      outDir: shadowDir,
      force: true,
      nowIso,
    }));
  } catch (err) {
    try { fs.rmSync(shadowDir, { recursive: true, force: true }); } catch {}
    throw err;
  }

  // 可选测试注入钩子（默认无）
  if (typeof o._beforeApplyVerifyHook === 'function') {
    o._beforeApplyVerifyHook({ shadowDir, shadowReport });
    shadowReport.reconciliation = verifyTieredMigration({
      sourceLibraryDir: libraryDir,
      targetLibraryDir: shadowDir,
      activeModelKeys: o.activeModelKeys || null,
      sampleSize: o.sampleSize === undefined ? 1000 : Number(o.sampleSize),
    });
    shadowReport.ok = shadowReport.reconciliation.ok;
  }

  // 任何一项对账不通过：立即中止，原库纹丝不动！
  if (!shadowReport.ok || !shadowReport.reconciliation || shadowReport.reconciliation.ok !== true) {
    try { fs.rmSync(shadowDir, { recursive: true, force: true }); } catch {}
    failMig('RECONCILIATION_FAILED', 'tiered migration reconciliation failed; aborting apply without touching live library', {
      reconciliation: shadowReport.reconciliation,
      backupDir,
    });
  }

  // Step 3: 原子替换（先暂存旧文件至 staging，再移入影子产物，任何异常立刻恢复原位）
  const stagingDir = path.join(libraryDir, '.tiered-staging-' + runId);
  fs.mkdirSync(stagingDir, { recursive: true });
  const movedOut = [];
  const movedIn = [];

  try {
    const liveFilesToSwap = [
      META_DB_FILENAME,
      META_DB_FILENAME + '-wal',
      META_DB_FILENAME + '-shm',
      VECTORS_DB_FILENAME,
      VECTORS_DB_FILENAME + '-wal',
      VECTORS_DB_FILENAME + '-shm',
    ];
    for (const rel of liveFilesToSwap) {
      const livePath = path.join(libraryDir, rel);
      if (fs.existsSync(livePath)) {
        const stPath = path.join(stagingDir, rel);
        movePathSafe(livePath, stPath);
        movedOut.push({ rel, livePath, stPath });
      }
    }
    const liveArchiveDir = path.join(libraryDir, ARCHIVE_DIR_NAME);
    if (fs.existsSync(liveArchiveDir)) {
      const stArch = path.join(stagingDir, ARCHIVE_DIR_NAME);
      movePathSafe(liveArchiveDir, stArch);
      movedOut.push({ rel: ARCHIVE_DIR_NAME, livePath: liveArchiveDir, stPath: stArch });
    }

    // 移入新热库 meta.sqlite
    movePathSafe(path.join(shadowDir, META_DB_FILENAME), path.join(libraryDir, META_DB_FILENAME));
    movedIn.push(META_DB_FILENAME);

    // 移入独立 vectors.sqlite（若有）
    const shadowVec = path.join(shadowDir, VECTORS_DB_FILENAME);
    if (fs.existsSync(shadowVec)) {
      movePathSafe(shadowVec, path.join(libraryDir, VECTORS_DB_FILENAME));
      movedIn.push(VECTORS_DB_FILENAME);
    }

    // 移入只读季度冷分片 archive/（若有）
    const shadowArch = path.join(shadowDir, ARCHIVE_DIR_NAME);
    if (fs.existsSync(shadowArch)) {
      movePathSafe(shadowArch, path.join(libraryDir, ARCHIVE_DIR_NAME));
      movedIn.push(ARCHIVE_DIR_NAME);
    }
  } catch (swapErr) {
    // 原子恢复原位
    for (const rel of movedIn) {
      try { fs.rmSync(path.join(libraryDir, rel), { recursive: true, force: true }); } catch {}
    }
    for (const item of movedOut) {
      try { movePathSafe(item.stPath, item.livePath); } catch {}
    }
    try { fs.rmSync(stagingDir, { recursive: true, force: true }); } catch {}
    try { fs.rmSync(shadowDir, { recursive: true, force: true }); } catch {}
    failMig('ATOMIC_SWAP_FAILED', 'atomic swap failed and original library was restored: ' + (swapErr && swapErr.message), {
      cause: swapErr && swapErr.message,
    });
  }

  // 清理临时 staging / shadow 目录
  try { fs.rmSync(stagingDir, { recursive: true, force: true }); } catch {}
  try { fs.rmSync(shadowDir, { recursive: true, force: true }); } catch {}

  // Step 4: 计算应用后四域文件 SHA-256 并写入迁移凭据 tiered-migration-receipt.json
  const appliedFiles = collectBackupTargets(libraryDir).map((item) => ({
    rel: item.rel,
    bytes: fs.statSync(item.abs).size,
    sha256: sha256File(item.abs),
  }));

  const receipt = {
    receiptVersion: 1,
    appliedAt: nowIso,
    libraryDir,
    backupDir,
    hotDays: shadowReport.hotDays,
    cutoffIso: shadowReport.cutoffIso,
    backupManifest,
    appliedFiles,
    sizes: shadowReport.sizes,
    copied: shadowReport.copied,
    fts: shadowReport.fts,
    vectors: {
      activeModelKeys: shadowReport.vectors.activeModelKeys,
      copiedWindowRows: shadowReport.vectors.copiedWindowRows,
      copiedWordRows: shadowReport.vectors.copiedWordRows,
      deprecatedRetiredCount: shadowReport.vectors.deprecatedRetiredCount,
    },
    retiredLegacyGraphTables: shadowReport.retiredLegacyGraphTables,
    archives: shadowReport.archives.map((a) => ({
      quarter: a.quarter,
      shardId: a.shardId,
      fileName: path.basename(a.path),
      bytes: a.bytes,
      wordsCount: a.wordsCount,
      framesCount: a.framesCount,
      manifestSha256: a.manifestSha256,
    })),
    reconciliation: shadowReport.reconciliation,
  };

  const receiptPath = path.join(libraryDir, RECEIPT_FILENAME);
  fs.writeFileSync(receiptPath, JSON.stringify(receipt, null, 2) + '\n', 'utf8');

  return {
    mode: 'apply',
    ok: true,
    libraryDir,
    backupDir,
    receiptPath,
    receipt,
  };
}

// ── Mode 4: --rollback（校验冷备 SHA-256 并一键逐字节还原原库）──────────────

export function rollbackTieredMigration(options = {}) {
  const o = options || {};
  if (!o.libraryDir) failMig('INVALID_INPUT', '--library <dir> is required');
  const libraryDir = path.resolve(o.libraryDir);
  const receiptPath = o.receiptPath ? path.resolve(o.receiptPath) : path.join(libraryDir, RECEIPT_FILENAME);

  if (!fs.existsSync(receiptPath)) {
    failMig('RECEIPT_NOT_FOUND', 'migration receipt not found: ' + receiptPath, { receiptPath });
  }
  const receipt = JSON.parse(fs.readFileSync(receiptPath, 'utf8'));
  const backupDir = receipt.backupDir ? path.resolve(receipt.backupDir) : null;
  const backupFiles = receipt.backupManifest && Array.isArray(receipt.backupManifest.files)
    ? receipt.backupManifest.files
    : [];

  if (!backupDir || !fs.existsSync(backupDir) || backupFiles.length === 0) {
    failMig('BACKUP_MISSING', 'backup directory or manifest files missing', { backupDir });
  }

  // Step 1: 严校验全部冷备文件 SHA-256（拒绝拿损坏的冷备覆盖）
  for (const bf of backupFiles) {
    const abs = path.join(backupDir, bf.rel.split('/').join(path.sep));
    if (!fs.existsSync(abs)) {
      failMig('BACKUP_FILE_MISSING', 'backup file missing: ' + bf.rel, { rel: bf.rel, abs });
    }
    const actualSha = sha256File(abs);
    if (actualSha !== bf.sha256) {
      failMig('BACKUP_CHECKSUM_MISMATCH', 'backup file checksum mismatch for ' + bf.rel, {
        rel: bf.rel, expected: bf.sha256, actual: actualSha,
      });
    }
  }

  // Step 2: 清理当前迁移产物（含新 meta.sqlite / vectors.sqlite / archive/ 及任何 WAL/SHM）
  for (const rel of [
    META_DB_FILENAME,
    META_DB_FILENAME + '-wal',
    META_DB_FILENAME + '-shm',
    VECTORS_DB_FILENAME,
    VECTORS_DB_FILENAME + '-wal',
    VECTORS_DB_FILENAME + '-shm',
    ARCHIVE_DIR_NAME,
  ]) {
    const p = path.join(libraryDir, rel);
    if (fs.existsSync(p)) {
      fs.rmSync(p, { recursive: true, force: true });
    }
  }

  // Step 3: 逐文件从冷备精准恢复并复验 SHA-256
  const restored = [];
  for (const bf of backupFiles) {
    const src = path.join(backupDir, bf.rel.split('/').join(path.sep));
    const dst = path.join(libraryDir, bf.rel.split('/').join(path.sep));
    fs.mkdirSync(path.dirname(dst), { recursive: true });
    fs.copyFileSync(src, dst);
    const restoredSha = sha256File(dst);
    if (restoredSha !== bf.sha256) {
      failMig('ROLLBACK_VERIFY_FAILED', 'restored file checksum mismatch for ' + bf.rel, {
        rel: bf.rel, expected: bf.sha256, actual: restoredSha,
      });
    }
    restored.push({ rel: bf.rel, bytes: fs.statSync(dst).size, sha256: restoredSha });
  }

  // Step 4: 将原凭据归档为已回滚凭据
  const rolledBackAt = new Date().toISOString();
  const rolledReceipt = Object.assign({}, receipt, { rolledBackAt, restored });
  const rolledPath = path.join(libraryDir, 'tiered-migration-receipt.rolled-back.json');
  fs.writeFileSync(rolledPath, JSON.stringify(rolledReceipt, null, 2) + '\n', 'utf8');
  if (path.resolve(receiptPath) !== path.resolve(rolledPath)) {
    fs.rmSync(receiptPath, { force: true });
  }

  return {
    mode: 'rollback',
    ok: true,
    libraryDir,
    backupDir,
    rolledBackAt,
    restored,
    rolledReceiptPath: rolledPath,
  };
}

// ── CLI 参数解析与人类可读报告渲染 ──────────────────────────────────────────

function parseCliArgs(argv) {
  const opts = {
    mode: null,
    libraryDir: null,
    outDir: null,
    backupDir: null,
    receiptPath: null,
    hotDays: DEFAULT_HOT_DAYS,
    cutoffIso: null,
    anchorIso: null,
    activeModelKeys: null,
    sampleSize: 1000,
    exactDbstat: false,
    force: false,
    json: false,
    help: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if (a === '--dry-run') opts.mode = 'dry-run';
    else if (a === '--shadow') opts.mode = 'shadow';
    else if (a === '--apply') opts.mode = 'apply';
    else if (a === '--rollback') opts.mode = 'rollback';
    else if (a === '--library') opts.libraryDir = argv[++i];
    else if (a === '--out') opts.outDir = argv[++i];
    else if (a === '--backup') opts.backupDir = argv[++i];
    else if (a === '--receipt') opts.receiptPath = argv[++i];
    else if (a === '--hot-days') opts.hotDays = Number(argv[++i]);
    else if (a === '--cutoff') opts.cutoffIso = argv[++i];
    else if (a === '--anchor') opts.anchorIso = argv[++i];
    else if (a === '--active-models') opts.activeModelKeys = String(argv[++i] || '').split(',').map((s) => s.trim()).filter(Boolean);
    else if (a === '--sample-size') opts.sampleSize = Number(argv[++i]);
    else if (a === '--exact-dbstat') opts.exactDbstat = true;
    else if (a === '--force') opts.force = true;
    else if (a === '--json') opts.json = true;
    else if (a === '--help' || a === '-h') opts.help = true;
    else failMig('CLI_UNKNOWN_ARG', 'unknown argument: ' + a);
  }
  return opts;
}

function printHumanDryRun(result) {
  const h = result.health;
  const d = h.domains;
  const r = h.reclaimEstimate;
  console.log('=== AgentSoul v4 四域分层存储只读体检报告 (--dry-run · 0 字节写盘) ===');
  console.log('状态: ' + h.tierStatus + ' | 库目录: ' + h.libraryDir);
  console.log('');
  console.log('[四域体积分布]');
  console.log('  Domain 1 热库 meta.sqlite : ' + formatMiB(d.hotMeta.bytes) + ' (wal=' + formatMiB(d.hotMeta.walBytes) + ', pages=' + d.hotMeta.pageCount + ', freelist=' + d.hotMeta.freelistCount + ')');
  console.log('  Domain 2 向量 vectors.sqlite: ' + (d.vectors.exists ? formatMiB(d.vectors.bytes) : '未独立 (内嵌于热库)'));
  console.log('  Domain 3 图库 echo-graph.db : ' + (d.graph.exists ? formatMiB(d.graph.bytes) : '缺失'));
  console.log('  Domain 4 冷分片 archive/    : ' + d.archives.shardCount + ' 片 / ' + formatMiB(d.archives.totalBytes));
  console.log('  四域总计                     : ' + formatMiB(d.totalLibraryBytes));
  console.log('');
  console.log('[核心健康项]');
  console.log('  sqlite_stat1 (ANALYZE)     : ' + (h.analyzeHealth.analyzed ? ('已分析 (' + h.analyzeHealth.stat1Rows + ' 行)') : '未分析 (0 行)'));
  console.log('  echo_words_fts             : externalContent=' + h.ftsHealth.echoWordsFts.isExternalContent + ' redundantRawText=' + h.ftsHealth.echoWordsFts.hasRedundantRawText + ' contentShadow=' + h.ftsHealth.echoWordsFts.hasContentShadowTable + ' rows=' + h.ftsHealth.echoWordsFts.rowCount);
  console.log('  frame_fts                  : externalContent=' + h.ftsHealth.frameFts.isExternalContent + ' redundantRawText=' + h.ftsHealth.frameFts.hasRedundantRawText + ' contentShadow=' + h.ftsHealth.frameFts.hasContentShadowTable + ' rows=' + h.ftsHealth.frameFts.rowCount);
  console.log('  旧双轨 echo_graph_* 残留   : ' + (h.legacyGraphHealth.hasLegacyGraphTables
    ? ('是 (nodes=' + h.legacyGraphHealth.tables.echo_graph_nodes.rows + ', edges=' + h.legacyGraphHealth.tables.echo_graph_edges.rows + ', word_rowid=' + h.legacyGraphHealth.wordRowidCursor + ', lag=' + h.legacyGraphHealth.lagRows + ')')
    : '无'));
  console.log('  废弃向量模型               : ' + h.vectorsHealth.deprecatedModelsCount + ' 个 / ' + h.vectorsHealth.deprecatedRowsInMeta + ' 行');
  for (const m of h.vectorsHealth.deprecatedModels) {
    console.log('    - ' + m.modelKey.slice(0, 12) + '... (' + m.granularity + '): win=' + m.windowRows + ', word=' + m.wordRows + ', est=' + formatMiB(m.estimatedBytes) + ' [' + m.reason + ']');
  }
  console.log('  活跃向量模型               : ' + (h.vectorsHealth.activeModelKeys.join(', ') || '无'));
  console.log('');
  console.log('[热冷分布 (hotDays=' + h.tierDistribution.hotDays + ', cutoff=' + h.tierDistribution.cutoffIso + ')]');
  console.log('  mo_ledger (永留热库)       : ' + h.tierDistribution.moLedgerRows + ' 行');
  console.log('  echo_summaries (永留热库)  : ' + h.tierDistribution.echoSummariesRows + ' 行');
  console.log('  echo_words                 : total=' + h.tierDistribution.echoWords.totalRows + ' (' + formatMiB(h.tierDistribution.echoWords.totalTextBytes) + ' 原文), hot=' + h.tierDistribution.echoWords.hotRows + ', cold=' + h.tierDistribution.echoWords.coldRows + ', range=[' + h.tierDistribution.echoWords.minT + ' .. ' + h.tierDistribution.echoWords.maxT + ']');
  console.log('  frame_index                : total=' + h.tierDistribution.frameIndex.totalRows + ', hot=' + h.tierDistribution.frameIndex.hotRows + ', cold=' + h.tierDistribution.frameIndex.coldRows);
  console.log('');
  console.log('[预估可安全瘦身空间 (method=' + r.method + ')]');
  console.log('  废弃模型向量回收           : ' + formatMiB(r.deprecatedVectorsBytes));
  console.log('  活跃向量抽离至独立分库     : ' + formatMiB(r.extractedActiveVectorsBytes));
  console.log('  退役旧双轨 echo_graph_*    : ' + formatMiB(r.legacyEmbeddedGraphBytes));
  console.log('  External-Content FTS5 瘦身 : ' + formatMiB(r.ftsExternalContentSavingsBytes));
  console.log('  冷归档迁出热库             : ' + formatMiB(r.coldArchiveMovedFromHotBytes));
  console.log('  预估热库 meta.sqlite 减重  : ' + formatMiB(r.estimatedHotMetaShrinkBytes) + ' → 瘦身后约 ' + formatMiB(r.estimatedHotMetaAfterBytes));
  console.log('  预估四域总盘净回收         : ' + formatMiB(r.estimatedNetDiskSavingsBytes));
}

function isDirectRun() {
  if (!process.argv[1]) return false;
  try {
    return path.resolve(process.argv[1]).toLowerCase() === path.resolve(fileURLToPath(import.meta.url)).toLowerCase();
  } catch {
    return false;
  }
}

if (isDirectRun()) {
  try {
    const opts = parseCliArgs(process.argv.slice(2));
    if (opts.help || !opts.mode) {
      console.log([
        'Usage:',
        '  node tools/migrate-tiered-storage.mjs --dry-run  --library <dir> [--hot-days 90] [--cutoff <ISO>] [--exact-dbstat] [--json]',
        '  node tools/migrate-tiered-storage.mjs --shadow   --library <dir> --out <shadowDir> [--hot-days 90] [--cutoff <ISO>] [--sample-size 1000] [--force] [--json]',
        '  node tools/migrate-tiered-storage.mjs --apply    --library <dir> --backup <backupDir> [--hot-days 90] [--cutoff <ISO>] [--json]',
        '  node tools/migrate-tiered-storage.mjs --rollback --library <dir> [--receipt <path>] [--json]',
      ].join('\n'));
      process.exit(opts.help ? 0 : 2);
    }

    let result;
    if (opts.mode === 'dry-run') {
      result = dryRunTieredMigration(opts);
      if (opts.json) console.log(JSON.stringify(result, null, 2));
      else printHumanDryRun(result);
    } else if (opts.mode === 'shadow') {
      result = shadowTieredMigration(opts);
      console.log(JSON.stringify(result, null, 2));
    } else if (opts.mode === 'apply') {
      result = applyTieredMigration(opts);
      console.log(JSON.stringify(result, null, 2));
    } else if (opts.mode === 'rollback') {
      result = rollbackTieredMigration(opts);
      console.log(JSON.stringify(result, null, 2));
    }
    process.exit(result && result.ok ? 0 : 1);
  } catch (err) {
    console.error(JSON.stringify({
      ok: false,
      code: (err && err.code) || 'MIGRATION_ERROR',
      message: err && err.message ? err.message : String(err),
      details: (err && err.details) || null,
    }, null, 2));
    process.exit(1);
  }
}
