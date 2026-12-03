// src/db/archive-shard.mjs —— 只读季度冷归档分片（archive/echo-YYYYQ#.sqlite）。
// ============================================================================
// 设计目标（AgentSoul v4 Final · v2.0.0 四域分层 Domain 4）：
//   1. 将早于热窗（默认 hotDays = 90）且已定稿的冷 echo_words / frame_index 帧
//      按季度无损切分至只读单文件分片 archive/echo-YYYYQ#.sqlite。
//   2. 每个分片自带：
//      - 精简 External-Content FTS5（零 raw_text 冗余、零 _content 影子表）；
//      - shard_manifest 清单（行数 / 首尾时间 / words & frames 内容 SHA-256 / 整体校验码）；
//      - DELETE 日志模式 + VACUUM 紧凑封存（只读归档零 -wal/-shm 残留）。
//   3. 热库毫秒返回，深历史按需透明 ATTACH（事务内自动降级独立只读句柄），
//      与门牌冷回取 resolveColdPtr 一起恪守「100% 永不遗忘、一手优先」。
//
// ★ 架构铁律：node:sqlite 仅经 ./engine.mjs 引入；门牌解析复用 ./ptr.mjs。
// ============================================================================

import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { openDatabase, configureConnection } from './engine.mjs';
import { parsePtr, makePtr } from './ptr.mjs';
import { buildSearchText, buildQueryPlan, containsNeedle } from './search.mjs';
import { ECHO_PTR_NAMESPACES, ECHO_SUMMARY_PTR_PREFIX } from './schema.mjs';

export const ARCHIVE_DIR_NAME = 'archive';
export const SHARD_FILE_RE = /^echo-(\d{4}Q[1-4])\.sqlite$/;
export const DEFAULT_HOT_DAYS = 90;
export const SHARD_SCHEMA_VERSION = 1;

const SCAN_BATCH = 200;

function sha256Text(text) {
  return createHash('sha256').update(String(text), 'utf8').digest('hex');
}

function failShard(code, message, details) {
  const err = new Error(message);
  err.code = code;
  if (details !== undefined) err.details = details;
  throw err;
}

function tableExists(db, name) {
  return db.prepare("SELECT 1 AS x FROM sqlite_master WHERE type='table' AND name=?").get(name) !== undefined;
}

// ── 路径与时间季度辅助 ─────────────────────────────────────────────────────

/**
 * 解析 ISO 时间戳或毫秒时间戳，返回季度字符串 'YYYYQ1'..'YYYYQ4'；不可解析返回 null。
 */
export function quarterOfTimestamp(ts) {
  if (ts === undefined || ts === null || ts === '') return null;
  const ms = typeof ts === 'number' ? ts : Date.parse(String(ts));
  if (!Number.isFinite(ms)) return null;
  const d = new Date(ms);
  const year = d.getUTCFullYear();
  if (!Number.isFinite(year) || year < 1970 || year > 9999) return null;
  const q = Math.floor(d.getUTCMonth() / 3) + 1;
  return String(year).padStart(4, '0') + 'Q' + String(q);
}

/**
 * 计算热窗截止 ISO 时间戳（早于该时刻的已定稿数据可迁冷分片）。
 */
export function computeHotCutoffIso(options = {}) {
  const o = options || {};
  if (typeof o.cutoffIso === 'string' && o.cutoffIso.trim()) {
    const ms = Date.parse(o.cutoffIso.trim());
    if (!Number.isFinite(ms)) {
      failShard('ARCHIVE_CUTOFF_INVALID', 'cutoffIso is not a valid ISO-8601 timestamp', { cutoffIso: o.cutoffIso });
    }
    return new Date(ms).toISOString();
  }
  const hotDays = o.hotDays === undefined || o.hotDays === null ? DEFAULT_HOT_DAYS : Number(o.hotDays);
  if (!Number.isFinite(hotDays) || hotDays < 0) {
    failShard('ARCHIVE_HOT_DAYS_INVALID', 'hotDays must be a non-negative number', { hotDays: o.hotDays });
  }
  let anchorMs;
  if (typeof o.anchorIso === 'string' && o.anchorIso.trim()) {
    anchorMs = Date.parse(o.anchorIso.trim());
  } else if (typeof o.nowMs === 'number' && Number.isFinite(o.nowMs)) {
    anchorMs = o.nowMs;
  } else {
    anchorMs = Date.now();
  }
  if (!Number.isFinite(anchorMs)) anchorMs = Date.now();
  return new Date(anchorMs - hotDays * 86400000).toISOString();
}

export function resolveArchiveDir(libraryDirOrMetaPath) {
  if (typeof libraryDirOrMetaPath !== 'string' || !libraryDirOrMetaPath.trim()) {
    failShard('ARCHIVE_DIR_INVALID', 'libraryDir must be a non-empty string');
  }
  const p = path.resolve(libraryDirOrMetaPath);
  const base = /\.sqlite$/i.test(p) || /\.db$/i.test(p) ? path.dirname(p) : p;
  return path.join(base, ARCHIVE_DIR_NAME);
}

export function shardPathForQuarter(libraryDir, quarter) {
  if (!/^\d{4}Q[1-4]$/.test(String(quarter || ''))) {
    failShard('ARCHIVE_QUARTER_INVALID', 'quarter must match YYYYQ[1-4]', { quarter });
  }
  return path.join(resolveArchiveDir(libraryDir), 'echo-' + quarter + '.sqlite');
}

export function resolveLibraryDirFromMetaDb(metaDb) {
  if (!metaDb || typeof metaDb.prepare !== 'function') return null;
  try {
    const rows = metaDb.prepare('PRAGMA database_list').all();
    const main = rows.find((r) => r.name === 'main') || rows[0];
    const file = main && main.file ? String(main.file).trim() : '';
    return file ? path.dirname(file) : null;
  } catch {
    return null;
  }
}

// ── 冷归档分片 Schema（含精简 External-Content FTS5 与清单表）────────────────

export const ARCHIVE_SHARD_SCHEMA_SQL = [
  'CREATE TABLE IF NOT EXISTS shard_manifest (',
  '  shard_id              TEXT PRIMARY KEY,',
  "  quarter               TEXT NOT NULL CHECK (quarter GLOB '[0-9][0-9][0-9][0-9]Q[1-4]'),",
  '  schema_version        INTEGER NOT NULL DEFAULT 1,',
  '  words_count           INTEGER NOT NULL CHECK (words_count >= 0),',
  '  frames_count          INTEGER NOT NULL CHECK (frames_count >= 0),',
  '  sources_count         INTEGER NOT NULL CHECK (sources_count >= 0),',
  '  min_t                 TEXT,',
  '  max_t                 TEXT,',
  '  words_content_sha256  TEXT NOT NULL CHECK (length(words_content_sha256) = 64),',
  '  frames_content_sha256 TEXT NOT NULL CHECK (length(frames_content_sha256) = 64),',
  '  manifest_sha256       TEXT NOT NULL CHECK (length(manifest_sha256) = 64),',
  '  sealed_at             TEXT NOT NULL,',
  '  readonly_sealed       INTEGER NOT NULL DEFAULT 1 CHECK (readonly_sealed IN (0, 1))',
  ');',
  '',
  'CREATE TABLE IF NOT EXISTS echo_index_sources (',
  '  echo_source_id  TEXT PRIMARY KEY,',
  '  source_path     TEXT NOT NULL,',
  '  source_version  TEXT NOT NULL,',
  "  namespace       TEXT NOT NULL CHECK (namespace IN ('log', 'v4log')),",
  '  generation      INTEGER NOT NULL CHECK (generation >= 1),',
  "  state           TEXT NOT NULL CHECK (state IN ('pending', 'committed', 'failed')),",
  '  cursor_seq      INTEGER NOT NULL CHECK (cursor_seq >= 0),',
  '  cursor_json     TEXT NOT NULL,',
  '  words_count     INTEGER NOT NULL CHECK (words_count >= 0),',
  '  summaries_count INTEGER NOT NULL CHECK (summaries_count >= 0),',
  '  src_seq_count   INTEGER NOT NULL CHECK (src_seq_count >= 0),',
  '  source_sha256   TEXT NOT NULL CHECK (length(source_sha256) = 64),',
  '  source_bytes    INTEGER NOT NULL CHECK (source_bytes >= 0),',
  '  built_at        TEXT NOT NULL,',
  '  imported_at     TEXT NOT NULL,',
  '  importer        TEXT NOT NULL',
  ');',
  '',
  'CREATE TABLE IF NOT EXISTS echo_words (',
  '  echo_source_id TEXT NOT NULL,',
  '  word_ord       INTEGER NOT NULL CHECK (word_ord >= 0),',
  '  src_line       INTEGER NOT NULL CHECK (src_line >= 1),',
  '  t              TEXT NOT NULL CHECK (length(t) > 0),',
  '  session        TEXT NOT NULL CHECK (length(session) > 0),',
  '  ws             TEXT,',
  '  seq            INTEGER NOT NULL CHECK (seq >= 0),',
  '  turn           INTEGER,',
  '  log            TEXT,',
  '  role           TEXT NOT NULL CHECK (length(role) > 0),',
  '  kind           TEXT NOT NULL CHECK (length(kind) > 0),',
  '  len            INTEGER NOT NULL CHECK (len >= 0),',
  '  truncated      INTEGER NOT NULL CHECK (truncated IN (0, 1)),',
  '  text           TEXT NOT NULL CHECK (length(text) > 0),',
  '  content_hash   TEXT NOT NULL CHECK (length(content_hash) = 64),',
  "  content_class  TEXT NOT NULL DEFAULT 'other' CHECK (content_class IN ('dialogue', 'injection', 'other')),",
  '  PRIMARY KEY (echo_source_id, word_ord),',
  '  UNIQUE (echo_source_id, session, seq)',
  ');',
  '',
  'CREATE INDEX IF NOT EXISTS idx_shard_echo_words_session ON echo_words (session, seq);',
  'CREATE INDEX IF NOT EXISTS idx_shard_echo_words_time ON echo_words (t);',
  '',
  "CREATE VIEW IF NOT EXISTS echo_words_fts_view AS SELECT rowid AS rowid, '' AS search_text, echo_source_id, word_ord, session, seq FROM echo_words;",
  '',
  'CREATE VIRTUAL TABLE IF NOT EXISTS echo_words_fts USING fts5(',
  '  search_text,',
  '  echo_source_id UNINDEXED,',
  '  word_ord UNINDEXED,',
  '  session UNINDEXED,',
  '  seq UNINDEXED,',
  "  content='echo_words_fts_view',",
  "  content_rowid='rowid',",
  "  tokenize='unicode61 remove_diacritics 0'",
  ');',
  '',
  'CREATE TABLE IF NOT EXISTS sources (',
  '  source_id  TEXT PRIMARY KEY,',
  '  kind       TEXT NOT NULL,',
  '  namespace  TEXT NOT NULL UNIQUE,',
  '  authority  TEXT NOT NULL,',
  '  raw_path   TEXT NOT NULL,',
  "  path_kind  TEXT NOT NULL DEFAULT 'file',",
  '  created_at TEXT NOT NULL,',
  '  updated_at TEXT NOT NULL,',
  '  meta_json  TEXT',
  ');',
  '',
  'CREATE TABLE IF NOT EXISTS sessions (',
  '  source_id     TEXT NOT NULL,',
  '  session_id    TEXT NOT NULL,',
  '  container_id  TEXT,',
  '  first_seen_at TEXT NOT NULL,',
  '  last_seen_at  TEXT NOT NULL,',
  '  meta_json     TEXT,',
  '  PRIMARY KEY (source_id, session_id)',
  ');',
  '',
  'CREATE TABLE IF NOT EXISTS frame_index (',
  '  source_id         TEXT NOT NULL,',
  '  session_id        TEXT NOT NULL,',
  '  seq               INTEGER NOT NULL,',
  '  raw_path          TEXT NOT NULL,',
  '  frame_ordinal     INTEGER NOT NULL,',
  '  authority         TEXT NOT NULL,',
  '  ptr               TEXT NOT NULL UNIQUE,',
  '  snippet           TEXT NOT NULL,',
  '  content_hash      TEXT NOT NULL,',
  '  indexed_at        TEXT NOT NULL,',
  '  raw_rel_path      TEXT,',
  '  type              TEXT,',
  '  event_at          TEXT,',
  '  snippet_truncated INTEGER NOT NULL DEFAULT 0,',
  '  PRIMARY KEY (source_id, session_id, seq)',
  ');',
  '',
  'CREATE INDEX IF NOT EXISTS idx_shard_frame_index_session ON frame_index (session_id, seq);',
  'CREATE INDEX IF NOT EXISTS idx_shard_frame_index_ptr ON frame_index (ptr);',
  '',
  "CREATE VIEW IF NOT EXISTS frame_fts_view AS SELECT rowid AS rowid, '' AS search_text, snippet AS raw_text, ptr, source_id, session_id, seq FROM frame_index;",
  '',
  'CREATE VIRTUAL TABLE IF NOT EXISTS frame_fts USING fts5(',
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
].join('\n');

export function ensureArchiveShardSchema(shardDb) {
  shardDb.exec(ARCHIVE_SHARD_SCHEMA_SQL);
}

/**
 * 计算分片确定性内容摘要（按规范主键排序流式 SHA-256）。
 */
export function computeShardContentHashes(shardDb) {
  const wordsHash = createHash('sha256');
  let wordsCount = 0;
  let minT = null;
  let maxT = null;
  let minMs = Infinity;
  let maxMs = -Infinity;

  const trackTs = (t) => {
    if (!t) return;
    const ms = Date.parse(String(t));
    if (!Number.isFinite(ms)) return;
    if (ms < minMs) { minMs = ms; minT = String(t); }
    if (ms > maxMs) { maxMs = ms; maxT = String(t); }
  };

  for (const r of shardDb.prepare('SELECT echo_source_id, word_ord, t, content_hash FROM echo_words ORDER BY echo_source_id, word_ord').iterate()) {
    wordsHash.update(String(r.echo_source_id)).update('\0').update(String(r.word_ord)).update('\0').update(String(r.content_hash)).update('\n');
    wordsCount += 1;
    trackTs(r.t);
  }

  const framesHash = createHash('sha256');
  let framesCount = 0;
  for (const r of shardDb.prepare('SELECT ptr, content_hash, event_at, indexed_at FROM frame_index ORDER BY source_id, session_id, seq').iterate()) {
    framesHash.update(String(r.ptr)).update('\0').update(String(r.content_hash)).update('\n');
    framesCount += 1;
    trackTs(r.event_at || r.indexed_at);
  }

  const sourcesCount = Number(shardDb.prepare('SELECT COUNT(*) AS n FROM echo_index_sources').get().n);

  return {
    wordsCount,
    framesCount,
    sourcesCount,
    minT,
    maxT,
    wordsContentSha256: wordsHash.digest('hex'),
    framesContentSha256: framesHash.digest('hex'),
  };
}

export function computeManifestSha256(fields) {
  const canonical = JSON.stringify({
    shardId: fields.shardId,
    quarter: fields.quarter,
    schemaVersion: Number(fields.schemaVersion || SHARD_SCHEMA_VERSION),
    wordsCount: Number(fields.wordsCount),
    framesCount: Number(fields.framesCount),
    sourcesCount: Number(fields.sourcesCount),
    minT: fields.minT || null,
    maxT: fields.maxT || null,
    wordsContentSha256: fields.wordsContentSha256,
    framesContentSha256: fields.framesContentSha256,
  });
  return sha256Text(canonical);
}

// ── 只读打开、列出与严格验真 ───────────────────────────────────────────────

/**
 * 以严格只读模式打开单个季度归档分片（附 query_only=ON 保护）。
 */
export function openArchiveShardReadonly(shardPath, options = {}) {
  const abs = path.resolve(shardPath);
  if (!fs.existsSync(abs)) {
    failShard('ARCHIVE_SHARD_NOT_FOUND', 'archive shard file does not exist: ' + abs, { shardPath: abs });
  }
  const db = openDatabase(abs, { readOnly: true });
  const timeoutMs = typeof options.timeoutMs === 'number' ? options.timeoutMs : 5000;
  configureConnection(db, { readOnly: true, timeoutMs });
  try { db.exec('PRAGMA query_only = ON'); } catch { /* 部分 SQLite 版本 readOnly 已锁 */ }
  let closed = false;
  return {
    db,
    path: abs,
    readOnly: true,
    get closed() { return closed; },
    close() {
      if (!closed) {
        closed = true;
        db.close();
      }
    },
  };
}

function readManifestFromDb(shardDb) {
  if (!tableExists(shardDb, 'shard_manifest')) return null;
  const r = shardDb.prepare('SELECT * FROM shard_manifest LIMIT 1').get();
  if (!r) return null;
  return {
    shardId: String(r.shard_id),
    quarter: String(r.quarter),
    schemaVersion: Number(r.schema_version),
    wordsCount: Number(r.words_count),
    framesCount: Number(r.frames_count),
    sourcesCount: Number(r.sources_count),
    minT: r.min_t || null,
    maxT: r.max_t || null,
    wordsContentSha256: String(r.words_content_sha256),
    framesContentSha256: String(r.frames_content_sha256),
    manifestSha256: String(r.manifest_sha256),
    sealedAt: String(r.sealed_at),
    readonlySealed: Number(r.readonly_sealed) === 1,
  };
}

/**
 * 列出记忆库目录下所有季度冷归档分片（按季度升序），只读加载清单并立即关闭句柄。
 * archive/ 目录不存在时静默返回 []（不建目录、不写盘）。
 */
export function listArchiveShards(libraryDir) {
  const archiveDir = resolveArchiveDir(libraryDir);
  if (!fs.existsSync(archiveDir)) return [];
  let entries;
  try {
    entries = fs.readdirSync(archiveDir, { withFileTypes: true });
  } catch {
    return [];
  }
  const shards = [];
  for (const ent of entries) {
    if (!ent.isFile()) continue;
    const m = SHARD_FILE_RE.exec(ent.name);
    if (!m) continue;
    const quarter = m[1];
    const abs = path.join(archiveDir, ent.name);
    const bytes = fs.statSync(abs).size;
    let manifest = null;
    let openError = null;
    let handle = null;
    try {
      handle = openArchiveShardReadonly(abs);
      manifest = readManifestFromDb(handle.db);
    } catch (err) {
      openError = err && err.message ? err.message : String(err);
    } finally {
      if (handle) handle.close();
    }
    shards.push({
      quarter,
      shardId: manifest ? manifest.shardId : ('echo-' + quarter),
      fileName: ent.name,
      path: abs,
      bytes,
      manifest,
      openError,
    });
  }
  shards.sort((a, b) => a.quarter.localeCompare(b.quarter));
  return shards;
}

/**
 * 严格校验单个季度冷分片的完整性、FTS 对齐与内容 SHA-256。
 */
export function verifyArchiveShard(shardPath) {
  const abs = path.resolve(shardPath);
  const problems = [];
  if (!fs.existsSync(abs)) {
    return { ok: false, shardPath: abs, quarter: null, manifest: null, actual: null, problems: ['shard file missing'] };
  }
  const handle = openArchiveShardReadonly(abs);
  try {
    const db = handle.db;
    const manifest = readManifestFromDb(db);
    if (!manifest) {
      return { ok: false, shardPath: abs, quarter: null, manifest: null, actual: null, problems: ['shard_manifest missing or empty'] };
    }
    const computed = computeShardContentHashes(db);
    const wordsFtsCount = tableExists(db, 'echo_words_fts_docsize')
      ? Number(db.prepare('SELECT COUNT(*) AS n FROM echo_words_fts_docsize').get().n)
      : Number(db.prepare('SELECT COUNT(*) AS n FROM echo_words_fts').get().n);
    const framesFtsCount = tableExists(db, 'frame_fts_docsize')
      ? Number(db.prepare('SELECT COUNT(*) AS n FROM frame_fts_docsize').get().n)
      : Number(db.prepare('SELECT COUNT(*) AS n FROM frame_fts').get().n);
    const expectedManifestSha = computeManifestSha256({
      shardId: manifest.shardId,
      quarter: manifest.quarter,
      schemaVersion: manifest.schemaVersion,
      wordsCount: computed.wordsCount,
      framesCount: computed.framesCount,
      sourcesCount: computed.sourcesCount,
      minT: computed.minT,
      maxT: computed.maxT,
      wordsContentSha256: computed.wordsContentSha256,
      framesContentSha256: computed.framesContentSha256,
    });

    if (computed.wordsCount !== manifest.wordsCount) {
      problems.push('words_count mismatch: manifest=' + manifest.wordsCount + ' actual=' + computed.wordsCount);
    }
    if (wordsFtsCount !== computed.wordsCount) {
      problems.push('echo_words_fts count mismatch: words=' + computed.wordsCount + ' fts=' + wordsFtsCount);
    }
    if (computed.framesCount !== manifest.framesCount) {
      problems.push('frames_count mismatch: manifest=' + manifest.framesCount + ' actual=' + computed.framesCount);
    }
    if (framesFtsCount !== computed.framesCount) {
      problems.push('frame_fts count mismatch: frames=' + computed.framesCount + ' fts=' + framesFtsCount);
    }
    if (computed.wordsContentSha256 !== manifest.wordsContentSha256) {
      problems.push('words_content_sha256 mismatch');
    }
    if (computed.framesContentSha256 !== manifest.framesContentSha256) {
      problems.push('frames_content_sha256 mismatch');
    }
    if (expectedManifestSha !== manifest.manifestSha256) {
      problems.push('manifest_sha256 mismatch');
    }
    if ((computed.minT || null) !== (manifest.minT || null) || (computed.maxT || null) !== (manifest.maxT || null)) {
      problems.push('time range mismatch: manifest=[' + manifest.minT + '..' + manifest.maxT + '] actual=[' + computed.minT + '..' + computed.maxT + ']');
    }

    return {
      ok: problems.length === 0,
      shardPath: abs,
      quarter: manifest.quarter,
      manifest,
      actual: {
        wordsCount: computed.wordsCount,
        wordsFtsCount,
        framesCount: computed.framesCount,
        framesFtsCount,
        sourcesCount: computed.sourcesCount,
        minT: computed.minT,
        maxT: computed.maxT,
        wordsContentSha256: computed.wordsContentSha256,
        framesContentSha256: computed.framesContentSha256,
        manifestSha256: expectedManifestSha,
      },
      problems,
    };
  } finally {
    handle.close();
  }
}

// ── 冷归档分片原子写出 ─────────────────────────────────────────────────────

/**
 * 原子构建并封存单个季度只读分片（.tmp → 写入 → External-Content FTS5 → manifest → ANALYZE/VACUUM/DELETE mode → rename）。
 */
export function writeArchiveShard(shardPath, payload) {
  const abs = path.resolve(shardPath);
  const quarter = String(payload.quarter || '');
  if (!/^\d{4}Q[1-4]$/.test(quarter)) {
    failShard('ARCHIVE_QUARTER_INVALID', 'quarter must match YYYYQ[1-4]', { quarter });
  }
  fs.mkdirSync(path.dirname(abs), { recursive: true });
  const tmpPath = abs + '.tmp-' + process.pid + '-' + Date.now().toString(36);
  const shardId = payload.shardId || ('echo-' + quarter);
  const sealedAt = payload.sealedAt || new Date().toISOString();

  const db = openDatabase(tmpPath, { readOnly: false });
  let closed = false;
  try {
    db.exec('PRAGMA busy_timeout = 5000');
    db.exec('PRAGMA synchronous = NORMAL');
    db.exec('PRAGMA journal_mode = MEMORY');
    ensureArchiveShardSchema(db);

    const words = Array.isArray(payload.words) ? payload.words : [];
    const frames = Array.isArray(payload.frames) ? payload.frames : [];
    const echoSources = Array.isArray(payload.echoSources) ? payload.echoSources : [];
    const frameSources = Array.isArray(payload.frameSources) ? payload.frameSources : [];
    const frameSessions = Array.isArray(payload.frameSessions) ? payload.frameSessions : [];

    // 统计本分片每个 echo_source_id 的实际词行数
    const perSourceWordCount = new Map();
    for (const w of words) {
      const sid = String(w.echo_source_id);
      perSourceWordCount.set(sid, (perSourceWordCount.get(sid) || 0) + 1);
    }

    db.exec('BEGIN IMMEDIATE');
    try {
      const insEchoSrc = db.prepare([
        'INSERT OR REPLACE INTO echo_index_sources (',
        '  echo_source_id, source_path, source_version, namespace, generation, state,',
        '  cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,',
        '  source_sha256, source_bytes, built_at, imported_at, importer',
        ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
      ].join(' '));
      for (const s of echoSources) {
        const wCount = perSourceWordCount.get(String(s.echo_source_id)) || 0;
        if (wCount === 0) continue;
        insEchoSrc.run(
          s.echo_source_id, s.source_path, s.source_version, s.namespace, Number(s.generation), s.state,
          Number(s.cursor_seq), s.cursor_json, wCount, 0, 0,
          s.source_sha256, Number(s.source_bytes), s.built_at, s.imported_at, s.importer,
        );
      }

      const insWord = db.prepare([
        'INSERT INTO echo_words (',
        '  echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,',
        '  role, kind, len, truncated, text, content_hash, content_class',
        ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
      ].join(' '));
      const insWordFts = db.prepare('INSERT INTO echo_words_fts (rowid, search_text) VALUES (?, ?)');
      for (const w of words) {
        const res = insWord.run(
          w.echo_source_id, Number(w.word_ord), Number(w.src_line), w.t, w.session, w.ws ?? null,
          Number(w.seq), w.turn === undefined ? null : w.turn, w.log ?? null, w.role, w.kind,
          Number(w.len), Number(w.truncated), w.text, w.content_hash, w.content_class || 'other',
        );
        const built = buildSearchText(w.text);
        insWordFts.run(Number(res.lastInsertRowid), built.searchText);
      }

      const insSrc = db.prepare(
        'INSERT OR IGNORE INTO sources (source_id, kind, namespace, authority, raw_path, path_kind, created_at, updated_at, meta_json) VALUES (?,?,?,?,?,?,?,?,?)',
      );
      for (const s of frameSources) {
        insSrc.run(s.source_id, s.kind, s.namespace, s.authority, s.raw_path, s.path_kind, s.created_at, s.updated_at, s.meta_json ?? null);
      }

      const insSess = db.prepare(
        'INSERT OR IGNORE INTO sessions (source_id, session_id, container_id, first_seen_at, last_seen_at, meta_json) VALUES (?,?,?,?,?,?)',
      );
      for (const s of frameSessions) {
        insSess.run(s.source_id, s.session_id, s.container_id ?? null, s.first_seen_at, s.last_seen_at, s.meta_json ?? null);
      }

      const insFrame = db.prepare([
        'INSERT INTO frame_index (',
        '  source_id, session_id, seq, raw_path, frame_ordinal, authority, ptr, snippet,',
        '  content_hash, indexed_at, raw_rel_path, type, event_at, snippet_truncated',
        ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
      ].join(' '));
      const insFrameFts = db.prepare('INSERT INTO frame_fts (rowid, search_text) VALUES (?, ?)');
      for (const f of frames) {
        const res = insFrame.run(
          f.source_id, f.session_id, Number(f.seq), f.raw_path, Number(f.frame_ordinal), f.authority,
          f.ptr, f.snippet, f.content_hash, f.indexed_at,
          f.raw_rel_path ?? null, f.type ?? null, f.event_at ?? null, Number(f.snippet_truncated || 0),
        );
        const built = buildSearchText(f.snippet);
        insFrameFts.run(Number(res.lastInsertRowid), built.searchText);
      }

      const hashes = computeShardContentHashes(db);
      const manifestSha256 = computeManifestSha256({
        shardId,
        quarter,
        schemaVersion: SHARD_SCHEMA_VERSION,
        wordsCount: hashes.wordsCount,
        framesCount: hashes.framesCount,
        sourcesCount: hashes.sourcesCount,
        minT: hashes.minT,
        maxT: hashes.maxT,
        wordsContentSha256: hashes.wordsContentSha256,
        framesContentSha256: hashes.framesContentSha256,
      });

      db.prepare([
        'INSERT OR REPLACE INTO shard_manifest (',
        '  shard_id, quarter, schema_version, words_count, frames_count, sources_count,',
        '  min_t, max_t, words_content_sha256, frames_content_sha256, manifest_sha256,',
        '  sealed_at, readonly_sealed',
        ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,1)',
      ].join(' ')).run(
        shardId, quarter, SHARD_SCHEMA_VERSION, hashes.wordsCount, hashes.framesCount, hashes.sourcesCount,
        hashes.minT, hashes.maxT, hashes.wordsContentSha256, hashes.framesContentSha256, manifestSha256, sealedAt,
      );

      db.exec('COMMIT');
    } catch (err) {
      try { db.exec('ROLLBACK'); } catch {}
      throw err;
    }

    // 封存优化：统计信息 + 单文件 DELETE 模式 + 紧缩 VACUUM
    db.exec('ANALYZE');
    db.exec('PRAGMA optimize');
    db.exec('PRAGMA journal_mode = DELETE');
    db.exec('VACUUM');
    const manifest = readManifestFromDb(db);
    db.close();
    closed = true;

    if (fs.existsSync(abs)) fs.rmSync(abs, { force: true });
    fs.renameSync(tmpPath, abs);
    const bytes = fs.statSync(abs).size;
    return {
      ok: true,
      shardId,
      quarter,
      path: abs,
      bytes,
      manifest,
    };
  } catch (err) {
    if (!closed) { try { db.close(); } catch {} }
    try { if (fs.existsSync(tmpPath)) fs.rmSync(tmpPath, { force: true }); } catch {}
    throw err;
  }
}

// ── 透明联合查询（热库优先 + 冷分片按需 ATTACH）────────────────────────────

function normalizeTermsList(query, terms) {
  const raw = terms !== undefined && terms !== null
    ? (Array.isArray(terms) ? terms : [terms])
    : (query !== undefined && query !== null ? [query] : []);
  const out = [];
  for (const item of raw) {
    if (typeof item !== 'string') failShard('INVALID_INPUT', 'search term must be a string');
    const t = item.trim();
    if (t && !out.includes(t)) out.push(t);
  }
  return out;
}

function buildMultiTermPlan(terms) {
  const plans = terms.map((t) => {
    const p = buildQueryPlan(t);
    return { term: t, needle: p.needle, matchMode: p.matchMode, expression: p.expression };
  });
  const useFts = plans.length > 0 && plans.every((p) => p.matchMode === 'bigram' && p.expression);
  return {
    plans,
    useFts,
    expression: useFts ? plans.map((p) => p.expression).join(' ') : null,
    needles: plans.map((p) => p.needle),
  };
}

function allNeedlesMatch(text, needles) {
  for (const n of needles) {
    if (!containsNeedle(text, n)) return false;
  }
  return true;
}

function normalizeTimeBound(v, name) {
  if (v === undefined || v === null || v === '') return null;
  const ms = Date.parse(String(v).trim());
  if (!Number.isFinite(ms)) failShard('INVALID_INPUT', name + ' must be an ISO-8601 timestamp', { value: v });
  return new Date(ms).toISOString();
}

function shardOverlapsTimeRange(manifest, sinceIso, untilIso) {
  if (!manifest) return true;
  if (sinceIso && manifest.maxT) {
    const sinceMs = Date.parse(sinceIso);
    const maxMs = Date.parse(manifest.maxT);
    if (Number.isFinite(sinceMs) && Number.isFinite(maxMs) && maxMs < sinceMs) return false;
  }
  if (untilIso && manifest.minT) {
    const untilMs = Date.parse(untilIso);
    const minMs = Date.parse(manifest.minT);
    if (Number.isFinite(untilMs) && Number.isFinite(minMs) && minMs > untilMs) return false;
  }
  return true;
}

/**
 * 在指定 schema（'main' 或 ATTACH 的 'shard_N'）上执行 ECHO words 检索（与 echo.mjs 同语义）。
 */
function scanWordsInSchema(db, schemaName, plan, filters, limit, tier, shardQuarter) {
  const qPrefix = schemaName ? (schemaName + '.') : '';
  const whereParts = [];
  const filterParams = [];
  if (filters.sources && filters.sources.length > 0) {
    whereParts.push('AND w.echo_source_id IN (' + filters.sources.map(() => '?').join(',') + ')');
    filterParams.push(...filters.sources);
  }
  if (filters.since) {
    whereParts.push('AND julianday(w.t) >= julianday(?)');
    filterParams.push(filters.since);
  }
  if (filters.until) {
    whereParts.push('AND julianday(w.t) <= julianday(?)');
    filterParams.push(filters.until);
  }
  const tail = whereParts.length ? (' ' + whereParts.join(' ')) : '';

  const results = [];
  if (plan.useFts) {
    // 使用 FTS5 内置 rank 列（等价 bm25()，且原生支持 attached schema）
    const keySql = 'SELECT rowid AS rid, rank AS score FROM ' + qPrefix + 'echo_words_fts WHERE echo_words_fts MATCH ? ORDER BY rank, rowid LIMIT ? OFFSET ?';
    const keyStmt = db.prepare(keySql);
    let offset = 0;
    for (;;) {
      const keys = keyStmt.all(plan.expression, SCAN_BATCH, offset);
      if (keys.length === 0) break;
      offset += keys.length;
      const rids = keys.map((k) => Number(k.rid));
      const bodySql = [
        'SELECT w.rowid AS rid, w.echo_source_id, w.word_ord, w.session, w.seq, w.t, w.kind, w.role, w.content_class, w.text AS raw_text,',
        '       s.namespace, s.source_path, s.source_version',
        'FROM ' + qPrefix + 'echo_words w',
        'JOIN ' + qPrefix + "echo_index_sources s ON s.echo_source_id = w.echo_source_id AND s.state = 'committed'",
        'WHERE w.rowid IN (' + rids.map(() => '?').join(',') + ')' + tail,
      ].join(' ');
      const bodyRows = db.prepare(bodySql).all(...rids, ...filterParams);
      const byRid = new Map(bodyRows.map((b) => [Number(b.rid), b]));
      for (const k of keys) {
        const row = byRid.get(Number(k.rid));
        if (!row) continue;
        if (!filters.includeNonDialogue && row.content_class !== 'dialogue') continue;
        if (!allNeedlesMatch(row.raw_text, plan.needles)) continue;
        results.push({
          surface: 'words',
          tier,
          shard: shardQuarter,
          ptr: makePtr(row.namespace, row.session, Number(row.seq)),
          namespace: row.namespace,
          echoSourceId: row.echo_source_id,
          sourcePath: row.source_path,
          sourceVersion: row.source_version,
          wordOrd: Number(row.word_ord),
          session: row.session,
          seq: Number(row.seq),
          t: row.t,
          kind: row.kind,
          snippet: String(row.raw_text).slice(0, 200),
          rawText: row.raw_text,
          score: k.score === undefined ? null : Number(k.score),
          matchMode: plan.plans.length === 1 ? plan.plans[0].matchMode : 'and',
        });
        if (results.length >= limit) return results;
      }
      if (keys.length < SCAN_BATCH) break;
    }
    return results;
  }

  const rawSql = [
    'SELECT w.rowid AS rid, w.echo_source_id, w.word_ord, w.session, w.seq, w.t, w.kind, w.role, w.content_class, w.text AS raw_text,',
    '       s.namespace, s.source_path, s.source_version',
    'FROM ' + qPrefix + 'echo_words w',
    'JOIN ' + qPrefix + "echo_index_sources s ON s.echo_source_id = w.echo_source_id AND s.state = 'committed'",
    'WHERE w.rowid > ?' + tail,
    'ORDER BY w.rowid LIMIT ?',
  ].join(' ');
  const stmt = db.prepare(rawSql);
  let cursor = -1;
  for (;;) {
    const rows = stmt.all(cursor, ...filterParams, SCAN_BATCH);
    if (rows.length === 0) break;
    for (const row of rows) {
      cursor = Number(row.rid);
      if (!filters.includeNonDialogue && row.content_class !== 'dialogue') continue;
      if (!allNeedlesMatch(row.raw_text, plan.needles)) continue;
      results.push({
        surface: 'words',
        tier,
        shard: shardQuarter,
        ptr: makePtr(row.namespace, row.session, Number(row.seq)),
        namespace: row.namespace,
        echoSourceId: row.echo_source_id,
        sourcePath: row.source_path,
        sourceVersion: row.source_version,
        wordOrd: Number(row.word_ord),
        session: row.session,
        seq: Number(row.seq),
        t: row.t,
        kind: row.kind,
        snippet: String(row.raw_text).slice(0, 200),
        rawText: row.raw_text,
        score: null,
        matchMode: plan.plans.length === 1 ? plan.plans[0].matchMode : 'and',
      });
      if (results.length >= limit) return results;
    }
    if (rows.length < SCAN_BATCH) break;
  }
  return results;
}

/**
 * 热库 + 只读季度冷分片透明联合查询：
 *   - 先查热库 metaDb（毫秒返回）；
 *   - 当 includeCold !== false 且热库未满 limit（或 forceCold:true）时，
 *     按时间范围剪枝后按季度倒序对冷分片透明 ATTACH 查询并 DETACH；
 *   - 若 metaDb 当前正处于外部事务/SAVEPOINT 中无法 ATTACH，自动无缝降级为独立只读句柄查询后立即关闭。
 */
export function queryWithArchives(options = {}) {
  const o = options || {};
  const metaDb = o.metaDb;
  if (!metaDb || typeof metaDb.prepare !== 'function') {
    failShard('INVALID_INPUT', 'queryWithArchives requires a valid metaDb handle');
  }
  const libraryDir = o.libraryDir || resolveLibraryDirFromMetaDb(metaDb);
  const terms = normalizeTermsList(o.query, o.terms);
  const limit = Number.isSafeInteger(o.limit) ? Math.max(1, Math.min(500, o.limit)) : 50;
  const includeCold = o.includeCold !== false;
  const forceCold = o.forceCold === true;
  const filters = {
    sources: Array.isArray(o.sources) && o.sources.length > 0 ? o.sources : null,
    since: normalizeTimeBound(o.since, 'since'),
    until: normalizeTimeBound(o.until, 'until'),
    includeNonDialogue: o.includeNonDialogue === true,
  };

  if (terms.length === 0) {
    return {
      ok: true,
      terms: [],
      query: '',
      hotHits: 0,
      coldHits: 0,
      shardsScanned: [],
      shardsPruned: [],
      attachedShards: [],
      results: [],
    };
  }

  const plan = buildMultiTermPlan(terms);
  const hotResults = scanWordsInSchema(metaDb, null, plan, filters, limit, 'hot', null);
  const seenKeys = new Set(hotResults.map((r) => r.echoSourceId + '|' + r.wordOrd));
  const merged = hotResults.slice();

  const shardsScanned = [];
  const shardsPruned = [];
  const attachedShards = [];
  let coldHits = 0;

  if (includeCold && libraryDir && (forceCold || merged.length < limit)) {
    // 最新季度优先（倒序扫描，优先召回较近历史）
    const shards = listArchiveShards(libraryDir).slice().reverse();
    let aliasSeq = 0;
    for (const shard of shards) {
      if (!forceCold && merged.length >= limit) break;
      if (shard.openError) continue;
      if (!shardOverlapsTimeRange(shard.manifest, filters.since, filters.until)) {
        shardsPruned.push(shard.quarter);
        continue;
      }

      const remaining = forceCold ? limit : Math.max(1, limit - merged.length);
      const alias = 'archive_q_' + String(aliasSeq++);
      let shardHits = [];
      let attached = false;
      try {
        metaDb.prepare('ATTACH DATABASE ? AS ' + alias).run(shard.path);
        attached = true;
        attachedShards.push(shard.quarter);
        shardHits = scanWordsInSchema(metaDb, alias, plan, filters, remaining, 'cold', shard.quarter);
      } catch (err) {
        const msg = String((err && err.message) || err);
        if (/cannot ATTACH database within transaction/i.test(msg)) {
          // 外部事务内无法 ATTACH：安全回退为独立只读分片句柄
          const ro = openArchiveShardReadonly(shard.path);
          try {
            shardHits = scanWordsInSchema(ro.db, null, plan, filters, remaining, 'cold', shard.quarter);
          } finally {
            ro.close();
          }
        } else {
          throw err;
        }
      } finally {
        if (attached) {
          try { metaDb.exec('DETACH DATABASE ' + alias); } catch { /* 忽略已分离 */ }
        }
      }

      shardsScanned.push(shard.quarter);
      for (const hit of shardHits) {
        const k = hit.echoSourceId + '|' + hit.wordOrd;
        if (seenKeys.has(k)) continue;
        seenKeys.add(k);
        merged.push(hit);
        coldHits += 1;
        if (!forceCold && merged.length >= limit) break;
      }
    }
  }

  // 若 forceCold=true，综合热冷结果按分数/时间排序后截断至 limit
  if (forceCold && merged.length > limit) {
    merged.sort((a, b) => {
      if (a.score !== null && b.score !== null && a.score !== b.score) return a.score - b.score;
      return String(b.t || '').localeCompare(String(a.t || ''));
    });
    merged.length = limit;
  }

  return {
    ok: true,
    terms,
    query: terms.join(' + '),
    hotHits: hotResults.length,
    coldHits,
    shardsScanned,
    shardsPruned,
    attachedShards,
    results: merged,
  };
}

// ── 门牌冷回取（resolveColdPtr）────────────────────────────────────────────

function mapShardSourceRow(row) {
  return {
    echoSourceId: row.echo_source_id,
    sourcePath: row.source_path,
    sourceVersion: row.source_version,
    namespace: row.namespace,
    generation: Number(row.generation),
    state: row.state,
    cursorSeq: Number(row.cursor_seq),
    cursorJson: row.cursor_json,
    wordsCount: Number(row.words_count),
    summariesCount: Number(row.summaries_count),
    srcSeqCount: Number(row.src_seq_count),
    sourceSha256: row.source_sha256,
    sourceBytes: Number(row.source_bytes),
    builtAt: row.built_at,
    importedAt: row.imported_at,
    importer: row.importer,
  };
}

/**
 * 从季度冷归档分片中透明回取门牌（log:<sid>#seq=<n> 或 v4log:<sid>#seq=<n>）。
 * - 摘要门牌 idx: 留在热库，不进冷分片，返回 null。
 * - 先在所有冷分片的 echo_words 中精确解析；跨源歧义遵循 ECHO 宪章抛 ECHO_PTR_AMBIGUOUS。
 * - 若 echo_words 未命中，再检查冷分片中的 frame_index。
 * - 未命中返回 null（由上层决定是否抛 NOT_FOUND）。
 */
export function resolveColdPtr({ libraryDir, ptr, echoSourceId = null } = {}) {
  if (!libraryDir || typeof ptr !== 'string' || !ptr.trim()) return null;
  if (ptr.startsWith(ECHO_SUMMARY_PTR_PREFIX + ':')) return null;

  let parsed;
  try {
    parsed = parsePtr(ptr);
  } catch {
    return null;
  }
  if (!ECHO_PTR_NAMESPACES.includes(parsed.namespace)) return null;

  const shards = listArchiveShards(libraryDir).slice().reverse();
  if (shards.length === 0) return null;

  const wordMatches = [];
  let frameMatch = null;

  for (const shard of shards) {
    if (shard.openError) continue;
    const ro = openArchiveShardReadonly(shard.path);
    try {
      const db = ro.db;
      const rows = db.prepare([
        'SELECT w.*, s.source_path, s.source_version, s.namespace AS src_namespace,',
        '       s.generation, s.state, s.cursor_seq, s.cursor_json, s.words_count,',
        '       s.summaries_count, s.src_seq_count, s.source_sha256, s.source_bytes,',
        '       s.built_at, s.imported_at, s.importer',
        'FROM echo_words w JOIN echo_index_sources s ON s.echo_source_id = w.echo_source_id',
        'WHERE s.namespace = ? AND w.session = ? AND w.seq = ?',
        '  AND (? IS NULL OR w.echo_source_id = ?)',
        'ORDER BY w.echo_source_id',
      ].join(' ')).all(parsed.namespace, parsed.sessionId, parsed.seq, echoSourceId || null, echoSourceId || null);

      for (const r of rows) {
        wordMatches.push({
          shard: { quarter: shard.quarter, shardId: shard.shardId, path: shard.path },
          source: mapShardSourceRow({
            echo_source_id: r.echo_source_id,
            source_path: r.source_path,
            source_version: r.source_version,
            namespace: r.src_namespace,
            generation: r.generation,
            state: r.state,
            cursor_seq: r.cursor_seq,
            cursor_json: r.cursor_json,
            words_count: r.words_count,
            summaries_count: r.summaries_count,
            src_seq_count: r.src_seq_count,
            source_sha256: r.source_sha256,
            source_bytes: r.source_bytes,
            built_at: r.built_at,
            imported_at: r.imported_at,
            importer: r.importer,
          }),
          word: {
            wordOrd: Number(r.word_ord),
            srcLine: Number(r.src_line),
            t: r.t,
            session: r.session,
            ws: r.ws,
            seq: Number(r.seq),
            turn: r.turn === null ? null : Number(r.turn),
            log: r.log,
            role: r.role,
            kind: r.kind,
            len: Number(r.len),
            truncated: Number(r.truncated) === 1,
            text: r.text,
            contentHash: r.content_hash,
          },
        });
      }

      if (!frameMatch && wordMatches.length === 0 && tableExists(db, 'frame_index')) {
        const fr = db.prepare('SELECT * FROM frame_index WHERE ptr = ?').get(ptr);
        if (fr) {
          frameMatch = {
            status: 'ok',
            kind: 'frame',
            tier: 'cold',
            shard: { quarter: shard.quarter, shardId: shard.shardId, path: shard.path },
            ptr: fr.ptr,
            namespace: parsed.namespace,
            frame: {
              sourceId: fr.source_id,
              sessionId: fr.session_id,
              seq: Number(fr.seq),
              rawPath: fr.raw_path,
              rawRelPath: fr.raw_rel_path ?? null,
              frameOrdinal: Number(fr.frame_ordinal),
              authority: fr.authority,
              ptr: fr.ptr,
              snippet: fr.snippet,
              snippetTruncated: Number(fr.snippet_truncated) === 1,
              contentHash: fr.content_hash,
              type: fr.type ?? null,
              eventAt: fr.event_at ?? null,
              indexedAt: fr.indexed_at,
            },
          };
        }
      }
    } finally {
      ro.close();
    }
  }

  if (wordMatches.length > 1) {
    // 按 (echoSourceId) 去重判断是否真歧义
    const distinctSources = new Map();
    for (const m of wordMatches) distinctSources.set(m.source.echoSourceId, m);
    if (distinctSources.size > 1) {
      failShard(
        'ECHO_PTR_AMBIGUOUS',
        'cold ptr ' + ptr + ' matches ' + distinctSources.size + ' ECHO sources; refusing to guess',
        { ptr, kind: 'word', tier: 'cold', candidates: Array.from(distinctSources.values()).map((x) => x.source) },
      );
    }
  }

  if (wordMatches.length >= 1) {
    const hit = wordMatches[0];
    return {
      status: 'ok',
      kind: 'word',
      tier: 'cold',
      shard: hit.shard,
      ptr,
      namespace: parsed.namespace,
      source: hit.source,
      word: hit.word,
    };
  }

  return frameMatch;
}
