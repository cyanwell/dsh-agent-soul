// src/db/vectors-store.mjs —— 独立向量分库（vectors.sqlite）与 int8+Float32 两阶段低内存检索。
// ============================================================================
// 设计目标（AgentSoul v4 Final · v2.0.0 四域分层 Domain 2）：
//   1. 将向量存储从热库 meta.sqlite 彻底解耦至同目录 vectors.sqlite，
//      同时保留向旧 meta.sqlite 的只读向后兼容回退探测。
//   2. 仅保留当前活跃 model_key 的向量；淘汰废弃 model_key 时必须落盘
//      vector_gc_audit 审计元数据（严禁静默删库不留痕）。
//   3. 两阶段低内存检索（int8 标量量化粗排 + Float32 精排）：
//      - 存储侧并行保存 512B vec_q8 + q8_scale + vec_norm（4× 内存压缩）与 2048B vector_blob；
//      - Stage 1 仅扫描 vec_q8 计算近似余弦，选出 Top-coarseK 候选；
//      - Stage 2 仅对 coarseK 个候选回取精确 Float32 vector_blob 做最终余弦精排，
//        兼顾毫秒级低内存与 Float32 零损失排序精度。
//
// ★ 架构铁律：node:sqlite 仅经 ./engine.mjs 唯一入口引入，绝不直接 import 'node:sqlite'。
// ============================================================================

import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { openDatabase, configureConnection } from './engine.mjs';

export const VECTORS_DB_FILENAME = 'vectors.sqlite';
export const VECTORS_STORE_SCHEMA_VERSION = 1;

const SHA256_RE = /^[a-f0-9]{64}$/i;
const VECTOR_QUERY_CACHE = new WeakMap();
const VECTOR_QUERY_CACHE_MAX = 64;

export function invalidateVectorQueryCache(vecDb) {
  if (vecDb && typeof vecDb === 'object') VECTOR_QUERY_CACHE.delete(vecDb);
}

function sha256Hex(buf) {
  return createHash('sha256').update(buf).digest('hex');
}

function failVec(code, message, details) {
  const err = new Error(message);
  err.code = code;
  if (details !== undefined) err.details = details;
  throw err;
}

// ── 路径解析与回退探测 ─────────────────────────────────────────────────────

/**
 * 给定记忆库目录或 meta.sqlite 文件路径，返回同目录 vectors.sqlite 路径。
 */
export function resolveVectorsDbPath(libraryDirOrMetaPath) {
  if (typeof libraryDirOrMetaPath !== 'string' || !libraryDirOrMetaPath.trim()) {
    failVec('VECTORS_PATH_INVALID', 'libraryDirOrMetaPath must be a non-empty string');
  }
  const p = path.resolve(libraryDirOrMetaPath);
  if (/\.sqlite$/i.test(p) || /\.db$/i.test(p)) {
    return path.join(path.dirname(p), VECTORS_DB_FILENAME);
  }
  return path.join(p, VECTORS_DB_FILENAME);
}

/**
 * 从已打开的 metaDb 句柄反推其所在目录下的 vectors.sqlite 路径。
 * 内存库 (:memory:) 或同目录不存在 vectors.sqlite 时返回 null。
 */
export function resolveVectorsDbForMetaDb(metaDb) {
  if (!metaDb || typeof metaDb.prepare !== 'function') return null;
  try {
    const rows = metaDb.prepare('PRAGMA database_list').all();
    const main = rows.find((r) => r.name === 'main') || rows[0];
    const file = main && main.file ? String(main.file).trim() : '';
    if (!file) return null;
    const candidate = path.join(path.dirname(file), VECTORS_DB_FILENAME);
    return fs.existsSync(candidate) && fs.statSync(candidate).isFile() ? candidate : null;
  } catch {
    return null;
  }
}

/**
 * 若 metaDb 同目录存在 vectors.sqlite，则打开并返回其句柄；否则返回 null。
 */
export function openVectorsStoreForMetaDb(metaDb, options = {}) {
  const vecPath = resolveVectorsDbForMetaDb(metaDb);
  if (!vecPath) return null;
  return openVectorsStore(vecPath, options);
}

/**
 * 在向量库中幂等登记模型规格并校验 collision（与 meta.sqlite 同口径）。
 */
export function ensureVectorModelInDb(vecDb, s) {
  ensureVectorsSchema(vecDb);
  vecDb.prepare(
    'INSERT OR IGNORE INTO echo_vector_models (model_key,model_id,model_revision,model_sha256,tokenizer_spec,preprocess_spec,pooling_spec,normalize,dimension,max_seq_length,spec_sha256,created_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)',
  ).run(
    s.modelKey, s.modelId, s.revision, s.modelSha256,
    s.tokenizerSpec, s.preprocessSpec, s.poolingSpec,
    s.normalize ? 1 : 0, s.dimension, s.maxSeqLength, s.specSha256,
    new Date().toISOString(),
  );
  const row = vecDb.prepare('SELECT * FROM echo_vector_models WHERE model_key=?').get(s.modelKey);
  if (
    !row
    || row.model_id !== s.modelId
    || row.model_revision !== s.revision
    || row.model_sha256 !== s.modelSha256
    || row.tokenizer_spec !== s.tokenizerSpec
    || row.preprocess_spec !== s.preprocessSpec
    || row.pooling_spec !== s.poolingSpec
    || row.normalize !== (s.normalize ? 1 : 0)
    || row.dimension !== s.dimension
    || row.max_seq_length !== s.maxSeqLength
    || row.spec_sha256 !== s.specSha256
  ) {
    failVec('ECHO_VECTOR_SPEC_COLLISION', 'stored model spec differs for identical model_key');
  }
  return row;
}

/**
 * 记录某 echo_source_id 写入 vectors.sqlite 时的权威 generation，便于一致性观测。
 */
export function recordVectorsSourceGeneration(vecDb, echoSourceId, generation, now = new Date().toISOString()) {
  if (!vecDb || !echoSourceId || !Number.isFinite(Number(generation))) return;
  vecDb.prepare(
    'INSERT INTO vectors_store_meta (k, v, updated_at) VALUES (?, ?, ?) ON CONFLICT(k) DO UPDATE SET v=excluded.v, updated_at=excluded.updated_at',
  ).run('source_generation:' + String(echoSourceId), String(Number(generation)), now);
}

// ── Schema 初始化 ──────────────────────────────────────────────────────────

export const VECTORS_SCHEMA_SQL = [
  'CREATE TABLE IF NOT EXISTS vectors_store_meta (',
  '  k TEXT PRIMARY KEY,',
  '  v TEXT NOT NULL,',
  '  updated_at TEXT NOT NULL',
  ');',
  '',
  'CREATE TABLE IF NOT EXISTS echo_vector_models (',
  '  model_key TEXT PRIMARY KEY CHECK (length(model_key) = 64),',
  '  model_id TEXT NOT NULL CHECK (length(trim(model_id)) > 0),',
  '  model_revision TEXT NOT NULL CHECK (length(trim(model_revision)) > 0),',
  '  model_sha256 TEXT NOT NULL CHECK (length(model_sha256) = 64),',
  '  tokenizer_spec TEXT NOT NULL CHECK (length(tokenizer_spec) > 0),',
  '  preprocess_spec TEXT NOT NULL CHECK (length(preprocess_spec) > 0),',
  '  pooling_spec TEXT NOT NULL CHECK (length(pooling_spec) > 0),',
  '  normalize INTEGER NOT NULL CHECK (normalize IN (0, 1)),',
  '  dimension INTEGER NOT NULL CHECK (dimension > 0),',
  '  max_seq_length INTEGER NOT NULL CHECK (max_seq_length > 0),',
  '  spec_sha256 TEXT NOT NULL CHECK (length(spec_sha256) = 64),',
  '  created_at TEXT NOT NULL CHECK (length(created_at) > 0),',
  '  UNIQUE (model_id, model_revision, spec_sha256)',
  ');',
  '',
  'CREATE TABLE IF NOT EXISTS echo_word_windows (',
  '  echo_source_id      TEXT NOT NULL,',
  '  word_ord            INTEGER NOT NULL CHECK (word_ord >= 0),',
  '  window_ord          INTEGER NOT NULL CHECK (window_ord >= 0),',
  '  model_key           TEXT NOT NULL,',
  '  char_start          INTEGER NOT NULL CHECK (char_start >= 0),',
  '  char_end            INTEGER NOT NULL CHECK (char_end > char_start),',
  '  window_text_sha256  TEXT NOT NULL CHECK (length(window_text_sha256) = 64),',
  '  source_content_hash TEXT NOT NULL CHECK (length(source_content_hash) = 64),',
  '  vector_dimension    INTEGER NOT NULL CHECK (vector_dimension > 0),',
  '  vector_blob         BLOB NOT NULL,',
  '  vector_sha256       TEXT NOT NULL CHECK (length(vector_sha256) = 64),',
  '  vec_q8              BLOB,',
  '  q8_scale            REAL,',
  '  vec_norm            REAL,',
  '  created_at          TEXT NOT NULL,',
  '  PRIMARY KEY (echo_source_id, word_ord, window_ord, model_key)',
  ');',
  '',
  'CREATE INDEX IF NOT EXISTS idx_vec_windows_model_source',
  '  ON echo_word_windows (model_key, echo_source_id, word_ord, window_ord);',
  '',
  'CREATE TABLE IF NOT EXISTS echo_word_vectors (',
  '  echo_source_id      TEXT NOT NULL,',
  '  word_ord            INTEGER NOT NULL CHECK (word_ord >= 0),',
  '  model_key           TEXT NOT NULL,',
  '  source_content_hash TEXT NOT NULL CHECK (length(source_content_hash) = 64),',
  '  vector_dimension    INTEGER NOT NULL CHECK (vector_dimension > 0),',
  "  vector_blob         BLOB NOT NULL CHECK (typeof(vector_blob) = 'blob' AND length(vector_blob) = vector_dimension * 4),",
  '  vector_sha256       TEXT NOT NULL CHECK (length(vector_sha256) = 64),',
  '  vec_q8              BLOB,',
  '  q8_scale            REAL,',
  '  vec_norm            REAL,',
  '  created_at          TEXT NOT NULL,',
  '  PRIMARY KEY (echo_source_id, word_ord, model_key)',
  ');',
  '',
  'CREATE INDEX IF NOT EXISTS idx_vec_words_model_source',
  '  ON echo_word_vectors (model_key, echo_source_id, word_ord);',
  '',
  'CREATE TABLE IF NOT EXISTS echo_window_state (',
  '  echo_source_id   TEXT NOT NULL,',
  '  model_key        TEXT NOT NULL,',
  '  revision         INTEGER NOT NULL DEFAULT 0 CHECK (revision >= 0),',
  '  rebuild_revision INTEGER NOT NULL DEFAULT 0 CHECK (rebuild_revision >= 0),',
  '  rebuilding       INTEGER NOT NULL DEFAULT 0 CHECK (rebuilding IN (0, 1)),',
  '  PRIMARY KEY (echo_source_id, model_key)',
  ');',
  '',
  'CREATE TABLE IF NOT EXISTS vector_gc_audit (',
  '  audit_id        INTEGER PRIMARY KEY AUTOINCREMENT,',
  '  model_key       TEXT NOT NULL,',
  '  model_id        TEXT,',
  '  granularity     TEXT,',
  '  table_name      TEXT NOT NULL,',
  '  deleted_rows    INTEGER NOT NULL CHECK (deleted_rows >= 0),',
  '  reclaimed_bytes INTEGER NOT NULL DEFAULT 0 CHECK (reclaimed_bytes >= 0),',
  '  reason          TEXT NOT NULL,',
  '  kept_model_keys TEXT NOT NULL,',
  '  executed_at     TEXT NOT NULL',
  ');',
  '',
  'CREATE INDEX IF NOT EXISTS idx_vector_gc_audit_time',
  '  ON vector_gc_audit (executed_at, audit_id);',
].join('\n');

export function ensureVectorsSchema(db) {
  db.exec(VECTORS_SCHEMA_SQL);
  const now = new Date().toISOString();
  db.prepare(
    'INSERT INTO vectors_store_meta (k, v, updated_at) VALUES (?, ?, ?) ON CONFLICT(k) DO UPDATE SET v=excluded.v, updated_at=excluded.updated_at',
  ).run('schema_version', String(VECTORS_STORE_SCHEMA_VERSION), now);
}

/**
 * 打开独立向量分库 vectors.sqlite。
 * readOnly:true 绝不写盘、不建表。
 */
export function openVectorsStore(filePath, options = {}) {
  const readOnly = options.readOnly === true;
  const timeoutMs = typeof options.timeoutMs === 'number' ? options.timeoutMs : 5000;
  const isMemory = filePath === ':memory:';
  if (!readOnly && !isMemory) {
    fs.mkdirSync(path.dirname(path.resolve(filePath)), { recursive: true });
  }
  const db = openDatabase(filePath, { readOnly });
  try {
    configureConnection(db, { readOnly, timeoutMs, memory: isMemory });
    if (!readOnly) ensureVectorsSchema(db);
  } catch (err) {
    try { db.close(); } catch {}
    throw err;
  }
  let closed = false;
  return {
    db,
    path: filePath,
    readOnly,
    get closed() { return closed; },
    close() {
      if (!closed) {
        closed = true;
        db.close();
      }
    },
  };
}

// ── Float32 ↔ BLOB ↔ int8 标量量化 ────────────────────────────────────────

export function toFloat32Array(input, expectedDim) {
  let out;
  if (input instanceof Float32Array) {
    out = input;
  } else if (Buffer.isBuffer(input) || input instanceof Uint8Array) {
    if (input.byteLength % 4 !== 0) {
      failVec('ECHO_VECTOR_CORRUPT', 'vector byteLength is not a multiple of 4', { byteLength: input.byteLength });
    }
    const dim = input.byteLength / 4;
    if ((input.byteOffset & 3) === 0) {
      out = new Float32Array(input.buffer, input.byteOffset, dim);
    } else {
      const copy = new Uint8Array(input.byteLength);
      copy.set(input);
      out = new Float32Array(copy.buffer);
    }
  } else if (Array.isArray(input) || ArrayBuffer.isView(input)) {
    out = new Float32Array(input.length);
    for (let i = 0; i < input.length; i += 1) {
      const v = Number(input[i]);
      if (!Number.isFinite(v)) failVec('ECHO_VECTOR_INVALID', 'vector values must be finite', { index: i });
      out[i] = v;
    }
  } else {
    failVec('ECHO_VECTOR_INVALID', 'vector must be Float32Array, number[], or float32 BLOB');
  }
  if (expectedDim !== undefined && expectedDim !== null && out.length !== expectedDim) {
    failVec('ECHO_VECTOR_DIMENSION_MISMATCH', 'vector dimension mismatch', { expected: expectedDim, actual: out.length });
  }
  return out;
}

export function float32ToBlob(input, expectedDim) {
  const f32 = toFloat32Array(input, expectedDim);
  const out = Buffer.allocUnsafe(f32.length * 4);
  for (let i = 0; i < f32.length; i += 1) {
    const v = f32[i];
    if (!Number.isFinite(v)) failVec('ECHO_VECTOR_INVALID', 'vector values must be finite', { index: i });
    out.writeFloatLE(v, i * 4);
  }
  return out;
}

export function blobToFloat32(blob, expectedDim) {
  if (!(Buffer.isBuffer(blob) || ArrayBuffer.isView(blob))) {
    failVec('ECHO_VECTOR_CORRUPT', 'stored vector blob is not a byte view');
  }
  const u8 = Buffer.isBuffer(blob) ? blob : new Uint8Array(blob.buffer, blob.byteOffset, blob.byteLength);
  if (expectedDim !== undefined && expectedDim !== null && u8.byteLength !== expectedDim * 4) {
    failVec('ECHO_VECTOR_CORRUPT', 'stored vector blob byte length mismatch', { expected: expectedDim * 4, actual: u8.byteLength });
  }
  const dim = u8.byteLength / 4;
  if ((u8.byteOffset & 3) === 0) {
    // 返回副本避免持有 SQLite 页缓冲引用
    const out = new Float32Array(dim);
    out.set(new Float32Array(u8.buffer, u8.byteOffset, dim));
    return out;
  }
  const view = new DataView(u8.buffer, u8.byteOffset, u8.byteLength);
  const out = new Float32Array(dim);
  for (let i = 0; i < dim; i += 1) out[i] = view.getFloat32(i * 4, true);
  return out;
}

/**
 * 对称逐向量 int8 标量量化（Symmetric Per-Vector Scalar Quantization）。
 * 512 维 Float32（2048 B）→ 512 B Int8 + 8 B scale（4× 内存压缩）。
 */
export function quantizeFloat32ToInt8(input, expectedDim) {
  const f32 = toFloat32Array(input, expectedDim);
  const dim = f32.length;
  let maxAbs = 0;
  let normSq = 0;
  for (let i = 0; i < dim; i += 1) {
    const v = f32[i];
    const a = v < 0 ? -v : v;
    if (a > maxAbs) maxAbs = a;
    normSq += v * v;
  }
  const norm = Math.sqrt(normSq);
  const q8 = new Int8Array(dim);
  let scale = 1;
  if (maxAbs > 0) {
    scale = maxAbs / 127;
    const inv = 127 / maxAbs;
    for (let i = 0; i < dim; i += 1) {
      const q = Math.round(f32[i] * inv);
      q8[i] = q > 127 ? 127 : (q < -127 ? -127 : q);
    }
  }
  const q8Buf = Buffer.from(q8.buffer, q8.byteOffset, q8.byteLength);
  return { q8, q8Buf, scale, norm, dimension: dim };
}

export function dequantizeInt8ToFloat32(q8Bytes, scale) {
  const u8 = Buffer.isBuffer(q8Bytes) ? q8Bytes : new Uint8Array(q8Bytes.buffer, q8Bytes.byteOffset, q8Bytes.byteLength);
  const q8 = new Int8Array(u8.buffer, u8.byteOffset, u8.byteLength);
  const out = new Float32Array(q8.length);
  const s = Number(scale) || 0;
  for (let i = 0; i < q8.length; i += 1) out[i] = q8[i] * s;
  return out;
}

// ── 活跃模型识别与废弃模型 GC ──────────────────────────────────────────────

function tableExists(db, name) {
  return db.prepare("SELECT 1 AS x FROM sqlite_master WHERE type='table' AND name=?").get(name) !== undefined;
}

export function parseModelGranularity(preprocessSpec) {
  try {
    const obj = JSON.parse(String(preprocessSpec || '{}'));
    if (obj && typeof obj.granularity === 'string' && obj.granularity.trim()) {
      return obj.granularity.trim();
    }
  } catch { /* 非 JSON 视为词级 */ }
  return 'word';
}

/**
 * 扫描库内全部向量模型与行数，确定活跃模型与可安全淘汰的废弃 model_key。
 * 默认策略：
 *   - 若存在 sentence-window 模型，保留最新（按 created_at DESC，且优先有向量行）的
 *     sentence-window model_key，淘汰其余旧 sentence-window 与废弃词级模型；
 *   - 若不存在 sentence-window 模型，则保留最新（且有行）的词级 model_key，淘汰更旧词级模型；
 *   - 若调用方显式传 activeModelKeys（非空数组），则严格以指定列表为活跃集合。
 */
export function identifyActiveModels(db, options = {}) {
  const hasModels = tableExists(db, 'echo_vector_models');
  const hasWindows = tableExists(db, 'echo_word_windows');
  const hasWords = tableExists(db, 'echo_word_vectors');
  if (!hasModels) {
    return {
      activeModelKeys: [],
      deprecatedModels: [],
      allModels: [],
      totalWindowRows: 0,
      totalWordRows: 0,
    };
  }

  const modelRows = db.prepare(
    'SELECT model_key, model_id, model_revision, dimension, preprocess_spec, created_at FROM echo_vector_models ORDER BY created_at DESC, model_key ASC',
  ).all();
  const dimByModelKey = new Map(modelRows.map((m) => [m.model_key, Number(m.dimension) || 0]));

  const winCounts = new Map();
  if (hasWindows) {
    // 仅按索引聚合 COUNT(*)，避免 SUM(length(vector_blob)) 扫数 GB 表页冻死主线程；
    // vector_blob 字节数严格等于 vector_dimension * 4（由 schema 约束保证）。
    for (const r of db.prepare('SELECT model_key, COUNT(*) AS n FROM echo_word_windows GROUP BY model_key').all()) {
      const rows = Number(r.n);
      let dim = dimByModelKey.get(r.model_key) || 0;
      if (!dim && rows > 0) {
        const sample = db.prepare('SELECT vector_dimension, length(vector_blob) AS blen FROM echo_word_windows WHERE model_key = ? LIMIT 1').get(r.model_key);
        const bytesPerRow = sample ? (Number(sample.blen) || (Number(sample.vector_dimension) || 0) * 4) : 0;
        winCounts.set(r.model_key, { rows, blobBytes: rows * bytesPerRow });
        continue;
      }
      winCounts.set(r.model_key, { rows, blobBytes: rows * dim * 4 });
    }
  }
  const wordCounts = new Map();
  if (hasWords) {
    for (const r of db.prepare('SELECT model_key, COUNT(*) AS n FROM echo_word_vectors GROUP BY model_key').all()) {
      const rows = Number(r.n);
      let dim = dimByModelKey.get(r.model_key) || 0;
      if (!dim && rows > 0) {
        const sample = db.prepare('SELECT vector_dimension, length(vector_blob) AS blen FROM echo_word_vectors WHERE model_key = ? LIMIT 1').get(r.model_key);
        const bytesPerRow = sample ? (Number(sample.blen) || (Number(sample.vector_dimension) || 0) * 4) : 0;
        wordCounts.set(r.model_key, { rows, blobBytes: rows * bytesPerRow });
        continue;
      }
      wordCounts.set(r.model_key, { rows, blobBytes: rows * dim * 4 });
    }
  }

  const allModels = modelRows.map((m) => {
    const gran = parseModelGranularity(m.preprocess_spec);
    const wc = winCounts.get(m.model_key) || { rows: 0, blobBytes: 0 };
    const vc = wordCounts.get(m.model_key) || { rows: 0, blobBytes: 0 };
    // 每行除 vector_blob 外含主键/hash/索引开销约 240B
    const estimatedBytes = wc.blobBytes + vc.blobBytes + (wc.rows + vc.rows) * 240;
    return {
      modelKey: m.model_key,
      modelId: m.model_id,
      modelRevision: m.model_revision,
      dimension: Number(m.dimension),
      granularity: gran,
      preprocessSpec: m.preprocess_spec,
      createdAt: m.created_at,
      windowRows: wc.rows,
      wordRows: vc.rows,
      totalRows: wc.rows + vc.rows,
      blobBytes: wc.blobBytes + vc.blobBytes,
      estimatedBytes,
    };
  });

  // 捕捉孤儿向量（model_key 不在 echo_vector_models 中）
  const knownKeys = new Set(allModels.map((m) => m.modelKey));
  for (const [mk, wc] of winCounts.entries()) {
    if (!knownKeys.has(mk)) {
      allModels.push({
        modelKey: mk, modelId: null, modelRevision: null, dimension: 0,
        granularity: 'orphan-window', preprocessSpec: null, createdAt: '',
        windowRows: wc.rows, wordRows: 0, totalRows: wc.rows,
        blobBytes: wc.blobBytes, estimatedBytes: wc.blobBytes + wc.rows * 240,
      });
      knownKeys.add(mk);
    }
  }
  for (const [mk, vc] of wordCounts.entries()) {
    if (!knownKeys.has(mk)) {
      allModels.push({
        modelKey: mk, modelId: null, modelRevision: null, dimension: 0,
        granularity: 'orphan-word', preprocessSpec: null, createdAt: '',
        windowRows: 0, wordRows: vc.rows, totalRows: vc.rows,
        blobBytes: vc.blobBytes, estimatedBytes: vc.blobBytes + vc.rows * 240,
      });
      knownKeys.add(mk);
    }
  }

  let activeSet;
  if (Array.isArray(options.activeModelKeys) && options.activeModelKeys.length > 0) {
    activeSet = new Set(options.activeModelKeys.map((k) => String(k).trim()).filter(Boolean));
  } else {
    activeSet = new Set();
    const sentenceModels = allModels.filter((m) => m.granularity === 'sentence-window');
    if (sentenceModels.length > 0) {
      // 优先最新且有实际句窗向量的模型；全为空则取最新登记的句窗模型
      const withRows = sentenceModels.filter((m) => m.windowRows > 0);
      const chosen = withRows.length > 0 ? withRows[0] : sentenceModels[0];
      activeSet.add(chosen.modelKey);
    } else {
      const wordModels = allModels.filter((m) => m.granularity === 'word');
      if (wordModels.length > 0) {
        const withRows = wordModels.filter((m) => m.wordRows > 0);
        const chosen = withRows.length > 0 ? withRows[0] : wordModels[0];
        activeSet.add(chosen.modelKey);
      }
    }
  }

  const activeModelKeys = allModels.filter((m) => activeSet.has(m.modelKey)).map((m) => m.modelKey);
  // 若用户显式指定了某个 key，也保留在列表
  for (const k of activeSet) {
    if (!activeModelKeys.includes(k)) activeModelKeys.push(k);
  }

  const deprecatedModels = allModels
    .filter((m) => !activeSet.has(m.modelKey))
    .map((m) => {
      let reason = 'superseded-by-newer-model';
      if (m.granularity === 'word' && allModels.some((x) => activeSet.has(x.modelKey) && x.granularity === 'sentence-window')) {
        reason = 'legacy-word-vectors-superseded-by-sentence-window';
      } else if (m.granularity.startsWith('orphan-')) {
        reason = 'orphan-model-key-missing-from-registry';
      }
      return Object.assign({}, m, { reason });
    });

  const totalWindowRows = allModels.reduce((a, x) => a + x.windowRows, 0);
  const totalWordRows = allModels.reduce((a, x) => a + x.wordRows, 0);

  return {
    activeModelKeys,
    deprecatedModels,
    allModels,
    totalWindowRows,
    totalWordRows,
  };
}

/**
 * 在独立向量分库中写入废弃模型淘汰审计并清理废弃 model_key 的向量行。
 */
export function gcDeprecatedModels(vecDb, options = {}) {
  invalidateVectorQueryCache(vecDb);
  ensureVectorsSchema(vecDb);
  const info = identifyActiveModels(vecDb, { activeModelKeys: options.keepModelKeys });
  const keepSet = new Set(info.activeModelKeys);
  const keepJson = JSON.stringify(info.activeModelKeys);
  const now = options.now || new Date().toISOString();
  const reasonOverride = typeof options.reason === 'string' && options.reason.trim() ? options.reason.trim() : null;

  const auditEntries = [];
  let deletedWindowRows = 0;
  let deletedWordRows = 0;
  let deletedModels = 0;

  vecDb.exec('BEGIN IMMEDIATE');
  try {
    const insAudit = vecDb.prepare([
      'INSERT INTO vector_gc_audit (model_key, model_id, granularity, table_name, deleted_rows, reclaimed_bytes, reason, kept_model_keys, executed_at)',
      'VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)',
    ].join(' '));

    for (const dep of info.deprecatedModels) {
      if (keepSet.has(dep.modelKey)) continue;
      const reason = reasonOverride || dep.reason;
      if (dep.windowRows > 0) {
        const res = vecDb.prepare('DELETE FROM echo_word_windows WHERE model_key=?').run(dep.modelKey);
        const n = Number(res.changes || 0);
        const bytes = dep.windowRows > 0 ? Math.round((dep.estimatedBytes * n) / Math.max(1, dep.totalRows)) : 0;
        deletedWindowRows += n;
        insAudit.run(dep.modelKey, dep.modelId, dep.granularity, 'echo_word_windows', n, bytes, reason, keepJson, now);
        auditEntries.push({ modelKey: dep.modelKey, tableName: 'echo_word_windows', deletedRows: n, reclaimedBytes: bytes, reason });
      }
      if (dep.wordRows > 0) {
        const res = vecDb.prepare('DELETE FROM echo_word_vectors WHERE model_key=?').run(dep.modelKey);
        const n = Number(res.changes || 0);
        const bytes = dep.wordRows > 0 ? Math.round((dep.estimatedBytes * n) / Math.max(1, dep.totalRows)) : 0;
        deletedWordRows += n;
        insAudit.run(dep.modelKey, dep.modelId, dep.granularity, 'echo_word_vectors', n, bytes, reason, keepJson, now);
        auditEntries.push({ modelKey: dep.modelKey, tableName: 'echo_word_vectors', deletedRows: n, reclaimedBytes: bytes, reason });
      }
      vecDb.prepare('DELETE FROM echo_window_state WHERE model_key=?').run(dep.modelKey);
      const delM = vecDb.prepare('DELETE FROM echo_vector_models WHERE model_key=?').run(dep.modelKey);
      if (Number(delM.changes || 0) > 0) {
        deletedModels += 1;
        if (dep.windowRows === 0 && dep.wordRows === 0) {
          insAudit.run(dep.modelKey, dep.modelId, dep.granularity, 'echo_vector_models', 0, 0, reason, keepJson, now);
          auditEntries.push({ modelKey: dep.modelKey, tableName: 'echo_vector_models', deletedRows: 0, reclaimedBytes: 0, reason });
        }
      }
    }
    vecDb.exec('COMMIT');
  } catch (err) {
    try { vecDb.exec('ROLLBACK'); } catch { /* 已回滚 */ }
    throw err;
  }

  return {
    keptModelKeys: info.activeModelKeys,
    deletedWindowRows,
    deletedWordRows,
    deletedModels,
    auditEntries,
  };
}

/**
 * 写入外部淘汰审计记录（供迁移工具在抽离活跃向量并淘汰源库废弃模型时记录）。
 */
export function recordVectorGcAudit(vecDb, entries, keptModelKeys, now = new Date().toISOString()) {
  ensureVectorsSchema(vecDb);
  const keepJson = JSON.stringify(keptModelKeys || []);
  const ins = vecDb.prepare([
    'INSERT INTO vector_gc_audit (model_key, model_id, granularity, table_name, deleted_rows, reclaimed_bytes, reason, kept_model_keys, executed_at)',
    'VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)',
  ].join(' '));
  vecDb.exec('BEGIN IMMEDIATE');
  try {
    for (const e of entries) {
      ins.run(
        String(e.modelKey),
        e.modelId || null,
        e.granularity || null,
        String(e.tableName),
        Number(e.deletedRows || 0),
        Number(e.reclaimedBytes || 0),
        String(e.reason || 'retired-during-tiered-migration'),
        keepJson,
        now,
      );
    }
    vecDb.exec('COMMIT');
  } catch (err) {
    try { vecDb.exec('ROLLBACK'); } catch { /* 已回滚 */ }
    throw err;
  }
}

// ── 批量写入 & 从源 meta.sqlite 流式抽离活跃向量 ──────────────────────────

/**
 * 批量写入句窗向量（同时落盘 Float32 vector_blob 与 512B int8 vec_q8 + q8_scale + vec_norm）。
 */
export function upsertWindowVectors(vecDb, rows, options = {}) {
  invalidateVectorQueryCache(vecDb);
  ensureVectorsSchema(vecDb);
  const withQ8 = options.withQ8 !== false;
  const now = options.now || new Date().toISOString();
  const stmt = vecDb.prepare([
    'INSERT INTO echo_word_windows (',
    '  echo_source_id, word_ord, window_ord, model_key, char_start, char_end,',
    '  window_text_sha256, source_content_hash, vector_dimension, vector_blob, vector_sha256,',
    '  vec_q8, q8_scale, vec_norm, created_at',
    ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
    'ON CONFLICT(echo_source_id, word_ord, window_ord, model_key) DO UPDATE SET',
    '  char_start=excluded.char_start, char_end=excluded.char_end,',
    '  window_text_sha256=excluded.window_text_sha256, source_content_hash=excluded.source_content_hash,',
    '  vector_dimension=excluded.vector_dimension, vector_blob=excluded.vector_blob,',
    '  vector_sha256=excluded.vector_sha256, vec_q8=excluded.vec_q8,',
    '  q8_scale=excluded.q8_scale, vec_norm=excluded.vec_norm, created_at=excluded.created_at',
  ].join(' '));

  const runBatch = () => {
    let written = 0;
    for (const r of rows) {
      const dim = Number(r.vectorDimension || r.vector_dimension);
      const blob = r.vectorBlob || r.vector_blob
        ? Buffer.from((r.vectorBlob || r.vector_blob).buffer, (r.vectorBlob || r.vector_blob).byteOffset, (r.vectorBlob || r.vector_blob).byteLength)
        : float32ToBlob(r.vector, dim);
      const vectorSha = r.vectorSha256 || r.vector_sha256 || sha256Hex(blob);
      let q8Buf = null;
      let q8Scale = null;
      let vecNorm = null;
      if (withQ8) {
        const q = quantizeFloat32ToInt8(blob, dim);
        q8Buf = q.q8Buf;
        q8Scale = q.scale;
        vecNorm = q.norm;
      }
      stmt.run(
        r.echoSourceId || r.echo_source_id,
        Number(r.wordOrd !== undefined ? r.wordOrd : r.word_ord),
        Number(r.windowOrd !== undefined ? r.windowOrd : r.window_ord),
        r.modelKey || r.model_key,
        Number(r.charStart !== undefined ? r.charStart : r.char_start),
        Number(r.charEnd !== undefined ? r.charEnd : r.char_end),
        r.windowTextSha256 || r.window_text_sha256,
        r.sourceContentHash || r.source_content_hash,
        dim,
        blob,
        vectorSha,
        q8Buf,
        q8Scale,
        vecNorm,
        r.createdAt || r.created_at || now,
      );
      written += 1;
    }
    return written;
  };

  if (options.inTransaction) return runBatch();
  vecDb.exec('BEGIN IMMEDIATE');
  try {
    const written = runBatch();
    vecDb.exec('COMMIT');
    return written;
  } catch (err) {
    try { vecDb.exec('ROLLBACK'); } catch { /* 已回滚 */ }
    throw err;
  }
}

/**
 * 批量写入词级向量（同样支持并行 int8 标量量化）。
 */
export function upsertWordVectors(vecDb, rows, options = {}) {
  invalidateVectorQueryCache(vecDb);
  ensureVectorsSchema(vecDb);
  const withQ8 = options.withQ8 !== false;
  const now = options.now || new Date().toISOString();
  const stmt = vecDb.prepare([
    'INSERT INTO echo_word_vectors (',
    '  echo_source_id, word_ord, model_key, source_content_hash,',
    '  vector_dimension, vector_blob, vector_sha256,',
    '  vec_q8, q8_scale, vec_norm, created_at',
    ') VALUES (?,?,?,?,?,?,?,?,?,?,?)',
    'ON CONFLICT(echo_source_id, word_ord, model_key) DO UPDATE SET',
    '  source_content_hash=excluded.source_content_hash,',
    '  vector_dimension=excluded.vector_dimension, vector_blob=excluded.vector_blob,',
    '  vector_sha256=excluded.vector_sha256, vec_q8=excluded.vec_q8,',
    '  q8_scale=excluded.q8_scale, vec_norm=excluded.vec_norm, created_at=excluded.created_at',
  ].join(' '));

  const runBatch = () => {
    let written = 0;
    for (const r of rows) {
      const dim = Number(r.vectorDimension || r.vector_dimension);
      const blob = r.vectorBlob || r.vector_blob
        ? Buffer.from((r.vectorBlob || r.vector_blob).buffer, (r.vectorBlob || r.vector_blob).byteOffset, (r.vectorBlob || r.vector_blob).byteLength)
        : float32ToBlob(r.vector, dim);
      const vectorSha = r.vectorSha256 || r.vector_sha256 || sha256Hex(blob);
      let q8Buf = null;
      let q8Scale = null;
      let vecNorm = null;
      if (withQ8) {
        const q = quantizeFloat32ToInt8(blob, dim);
        q8Buf = q.q8Buf;
        q8Scale = q.scale;
        vecNorm = q.norm;
      }
      stmt.run(
        r.echoSourceId || r.echo_source_id,
        Number(r.wordOrd !== undefined ? r.wordOrd : r.word_ord),
        r.modelKey || r.model_key,
        r.sourceContentHash || r.source_content_hash,
        dim,
        blob,
        vectorSha,
        q8Buf,
        q8Scale,
        vecNorm,
        r.createdAt || r.created_at || now,
      );
      written += 1;
    }
    return written;
  };

  if (options.inTransaction) return runBatch();
  vecDb.exec('BEGIN IMMEDIATE');
  try {
    const written = runBatch();
    vecDb.exec('COMMIT');
    return written;
  } catch (err) {
    try { vecDb.exec('ROLLBACK'); } catch { /* 已回滚 */ }
    throw err;
  }
}

/**
 * 从旧 meta.sqlite 流式抽离活跃 model_key 的全部向量至独立 vectors.sqlite，
 * 并为废弃模型写入 vector_gc_audit 审计记录。
 */
export function copyActiveVectorsFromMetaDb(srcMetaDb, vecDb, options = {}) {
  ensureVectorsSchema(vecDb);
  const now = options.now || new Date().toISOString();
  const batchSize = Math.max(100, Number(options.batchSize) || 2000);
  const withQ8 = options.withQ8 !== false;

  const modelAnalysis = identifyActiveModels(srcMetaDb, { activeModelKeys: options.activeModelKeys });
  const activeKeys = modelAnalysis.activeModelKeys;

  let copiedModels = 0;
  let copiedWindowRows = 0;
  let copiedWordRows = 0;

  if (activeKeys.length > 0 && tableExists(srcMetaDb, 'echo_vector_models')) {
    const ph = activeKeys.map(() => '?').join(',');
    const models = srcMetaDb.prepare('SELECT * FROM echo_vector_models WHERE model_key IN (' + ph + ')').all(...activeKeys);
    const insModel = vecDb.prepare([
      'INSERT OR REPLACE INTO echo_vector_models (',
      '  model_key, model_id, model_revision, model_sha256, tokenizer_spec, preprocess_spec,',
      '  pooling_spec, normalize, dimension, max_seq_length, spec_sha256, created_at',
      ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?)',
    ].join(' '));
    vecDb.exec('BEGIN IMMEDIATE');
    try {
      for (const m of models) {
        insModel.run(
          m.model_key, m.model_id, m.model_revision, m.model_sha256, m.tokenizer_spec, m.preprocess_spec,
          m.pooling_spec, m.normalize, m.dimension, m.max_seq_length, m.spec_sha256, m.created_at,
        );
        copiedModels += 1;
      }
      vecDb.exec('COMMIT');
    } catch (err) {
      try { vecDb.exec('ROLLBACK'); } catch {}
      throw err;
    }

    // 流式复制活跃句窗向量（按 rowid 分批，避免大表 OOM）
    if (tableExists(srcMetaDb, 'echo_word_windows')) {
      const selWin = srcMetaDb.prepare(
        'SELECT rowid AS _rid, echo_source_id, word_ord, window_ord, model_key, char_start, char_end, '
        + 'window_text_sha256, source_content_hash, vector_dimension, vector_blob, vector_sha256, created_at '
        + 'FROM echo_word_windows WHERE rowid > ? AND model_key IN (' + ph + ') ORDER BY rowid LIMIT ?',
      );
      let cursor = -1;
      for (;;) {
        const batch = selWin.all(cursor, ...activeKeys, batchSize);
        if (batch.length === 0) break;
        cursor = Number(batch[batch.length - 1]._rid);
        copiedWindowRows += upsertWindowVectors(vecDb, batch, { withQ8, now });
        if (batch.length < batchSize) break;
      }
    }

    // 流式复制活跃词级向量
    if (tableExists(srcMetaDb, 'echo_word_vectors')) {
      const selWord = srcMetaDb.prepare(
        'SELECT rowid AS _rid, echo_source_id, word_ord, model_key, source_content_hash, '
        + 'vector_dimension, vector_blob, vector_sha256, created_at '
        + 'FROM echo_word_vectors WHERE rowid > ? AND model_key IN (' + ph + ') ORDER BY rowid LIMIT ?',
      );
      let cursor = -1;
      for (;;) {
        const batch = selWord.all(cursor, ...activeKeys, batchSize);
        if (batch.length === 0) break;
        cursor = Number(batch[batch.length - 1]._rid);
        copiedWordRows += upsertWordVectors(vecDb, batch, { withQ8, now });
        if (batch.length < batchSize) break;
      }
    }

    // 复制活跃模型的 echo_window_state
    if (tableExists(srcMetaDb, 'echo_window_state')) {
      const states = srcMetaDb.prepare('SELECT * FROM echo_window_state WHERE model_key IN (' + ph + ')').all(...activeKeys);
      if (states.length > 0) {
        const insState = vecDb.prepare(
          'INSERT OR REPLACE INTO echo_window_state (echo_source_id, model_key, revision, rebuild_revision, rebuilding) VALUES (?,?,?,?,?)',
        );
        vecDb.exec('BEGIN IMMEDIATE');
        try {
          for (const st of states) insState.run(st.echo_source_id, st.model_key, st.revision, st.rebuild_revision, st.rebuilding);
          vecDb.exec('COMMIT');
        } catch (err) {
          try { vecDb.exec('ROLLBACK'); } catch {}
          throw err;
        }
      }
    }
  }

  // 记录所有在迁移中被淘汰的废弃模型审计条目
  const auditEntries = [];
  for (const dep of modelAnalysis.deprecatedModels) {
    if (dep.windowRows > 0) {
      auditEntries.push({
        modelKey: dep.modelKey,
        modelId: dep.modelId,
        granularity: dep.granularity,
        tableName: 'echo_word_windows',
        deletedRows: dep.windowRows,
        reclaimedBytes: dep.totalRows > 0 ? Math.round((dep.estimatedBytes * dep.windowRows) / dep.totalRows) : 0,
        reason: dep.reason,
      });
    }
    if (dep.wordRows > 0) {
      auditEntries.push({
        modelKey: dep.modelKey,
        modelId: dep.modelId,
        granularity: dep.granularity,
        tableName: 'echo_word_vectors',
        deletedRows: dep.wordRows,
        reclaimedBytes: dep.totalRows > 0 ? Math.round((dep.estimatedBytes * dep.wordRows) / dep.totalRows) : 0,
        reason: dep.reason,
      });
    }
    if (dep.windowRows === 0 && dep.wordRows === 0) {
      auditEntries.push({
        modelKey: dep.modelKey,
        modelId: dep.modelId,
        granularity: dep.granularity,
        tableName: 'echo_vector_models',
        deletedRows: 0,
        reclaimedBytes: 0,
        reason: dep.reason,
      });
    }
  }
  if (auditEntries.length > 0) {
    recordVectorGcAudit(vecDb, auditEntries, activeKeys, now);
  }

  vecDb.prepare(
    'INSERT INTO vectors_store_meta (k, v, updated_at) VALUES (?, ?, ?) ON CONFLICT(k) DO UPDATE SET v=excluded.v, updated_at=excluded.updated_at',
  ).run('active_model_keys', JSON.stringify(activeKeys), now);

  return {
    activeModelKeys: activeKeys,
    deprecatedModels: modelAnalysis.deprecatedModels,
    copiedModels,
    copiedWindowRows,
    copiedWordRows,
    gcAuditEntries: auditEntries,
  };
}

// ── 两阶段低内存向量检索（int8 粗排 + Float32 精排）──────────────────────────

function compareCandidatesAsc(a, b) {
  if (a.coarseScore !== b.coarseScore) return a.coarseScore - b.coarseScore;
  return b.rid - a.rid;
}

/**
 * 固定容量最小堆，只保留 Top-K 最高分候选（O(N log K)，内存恒定 O(K)）。
 */
function pushTopK(heap, item, k) {
  if (heap.length < k) {
    heap.push(item);
    let idx = heap.length - 1;
    while (idx > 0) {
      const parent = (idx - 1) >> 1;
      if (compareCandidatesAsc(heap[idx], heap[parent]) < 0) {
        const tmp = heap[idx]; heap[idx] = heap[parent]; heap[parent] = tmp;
        idx = parent;
      } else {
        break;
      }
    }
    return;
  }
  if (compareCandidatesAsc(item, heap[0]) <= 0) return;
  heap[0] = item;
  let idx = 0;
  const len = heap.length;
  for (;;) {
    const left = (idx << 1) + 1;
    const right = left + 1;
    let smallest = idx;
    if (left < len && compareCandidatesAsc(heap[left], heap[smallest]) < 0) smallest = left;
    if (right < len && compareCandidatesAsc(heap[right], heap[smallest]) < 0) smallest = right;
    if (smallest === idx) break;
    const tmp = heap[idx]; heap[idx] = heap[smallest]; heap[smallest] = tmp;
    idx = smallest;
  }
}

function hasColumn(db, tableName, colName) {
  try {
    return db.prepare('PRAGMA table_info(' + tableName + ')').all().some((c) => c.name === colName);
  } catch {
    return false;
  }
}

/**
 * 两阶段低内存向量检索：
 *   Stage 1（粗排）：仅读 512B int8 `vec_q8` + `q8_scale` + `vec_norm`（4× 低内存），
 *                    计算 `scale * dot(queryFloat32, q8) / (qNorm * vecNorm)` 筛出 Top-coarseK；
 *                    若库为旧 schema 尚无 vec_q8 列，自动平滑降级到 vector_blob 保持零漏召回。
 *   Stage 2（精排）：仅对 Top-coarseK 个候选按 rowid 回查精确 2048B Float32 `vector_blob`，
 *                    重算精确 Float32 余弦相似度并取 Top-topK。
 */
export function searchVectorsTwoStage(vecDb, queryFloat32, options = {}) {
  const tStart = process.hrtime.bigint();
  const o = options || {};
  let modelKey = o.modelKey || null;
  if (modelKey !== null && (typeof modelKey !== 'string' || !SHA256_RE.test(modelKey))) {
    failVec('ECHO_VECTOR_MODEL_REQUIRED', 'modelKey must be a 64-char hex string', { modelKey });
  }

  // 未显式传 modelKey 时自动选用当前唯一活跃模型
  if (!modelKey) {
    const active = identifyActiveModels(vecDb);
    if (active.activeModelKeys.length === 0) {
      failVec('ECHO_VECTOR_MODEL_NOT_FOUND', 'no active vector model found in vector store');
    }
    modelKey = active.activeModelKeys[0];
  }

  const model = vecDb.prepare('SELECT * FROM echo_vector_models WHERE model_key=?').get(modelKey);
  if (!model) {
    failVec('ECHO_VECTOR_MODEL_NOT_FOUND', 'vector model spec is not stored', { modelKey });
  }
  const dim = Number(model.dimension);
  const qv = toFloat32Array(queryFloat32, dim);
  let qNormSq = 0;
  for (let i = 0; i < dim; i += 1) qNormSq += qv[i] * qv[i];
  const qNorm = Math.sqrt(qNormSq);

  const topK = Number.isSafeInteger(o.topK) ? Math.max(1, Math.min(500, o.topK))
    : (Number.isSafeInteger(o.limit) ? Math.max(1, Math.min(500, o.limit)) : 10);
  const coarseK = Number.isSafeInteger(o.coarseK) ? Math.max(topK, Math.min(10000, o.coarseK))
    : Math.max(topK * 8, 128);
  const echoSourceId = o.echoSourceId || null;
  const useCache = o.useCache !== false;

  // 决定查 echo_word_windows 还是 echo_word_vectors
  let targetTable = o.table || 'auto';
  if (targetTable === 'windows') targetTable = 'echo_word_windows';
  else if (targetTable === 'words') targetTable = 'echo_word_vectors';
  else if (targetTable === 'auto') {
    const winHas = tableExists(vecDb, 'echo_word_windows')
      && Number(vecDb.prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE model_key=?').get(modelKey).n) > 0;
    const wordHas = tableExists(vecDb, 'echo_word_vectors')
      && Number(vecDb.prepare('SELECT COUNT(*) AS n FROM echo_word_vectors WHERE model_key=?').get(modelKey).n) > 0;
    if (winHas) targetTable = 'echo_word_windows';
    else if (wordHas) targetTable = 'echo_word_vectors';
    else targetTable = parseModelGranularity(model.preprocess_spec) === 'sentence-window' ? 'echo_word_windows' : 'echo_word_vectors';
  }
  if (targetTable !== 'echo_word_windows' && targetTable !== 'echo_word_vectors') {
    failVec('INVALID_INPUT', 'unsupported vector table: ' + targetTable, { table: targetTable });
  }

  if (useCache && vecDb && typeof vecDb === 'object') {
    const lru = VECTOR_QUERY_CACHE.get(vecDb);
    if (lru) {
      const qKey = Buffer.from(qv.buffer, qv.byteOffset, qv.byteLength).toString('base64');
      const cacheKey = `${modelKey}|${targetTable}|${topK}|${coarseK}|${echoSourceId || ''}|${qKey}`;
      if (lru.has(cacheKey)) {
        const hit = lru.get(cacheKey);
        lru.delete(cacheKey);
        lru.set(cacheKey, hit);
        return { ...hit, cacheHit: true };
      }
    }
  }

  const isWindow = targetTable === 'echo_word_windows';
  const hasQ8Col = hasColumn(vecDb, targetTable, 'vec_q8');
  const whereSource = echoSourceId ? ' AND echo_source_id = ?' : '';
  const baseParams = echoSourceId ? [modelKey, echoSourceId] : [modelKey];

  // ── Stage 1: 低内存 int8 粗排 ──────────────────────────────────────────
  const tCoarse0 = process.hrtime.bigint();
  const heap = [];
  let totalScanned = 0;
  let usedInt8Rows = 0;
  let fallbackFloat32Rows = 0;

  if (hasQ8Col) {
    // 只读 vec_q8（512B）和标量，不把 2048B vector_blob 拖进内存！
    const coarseSql = 'SELECT rowid AS rid, vec_q8, q8_scale, vec_norm FROM ' + targetTable
      + ' WHERE model_key = ?' + whereSource;
    const fallbackBlobStmt = vecDb.prepare('SELECT vector_blob FROM ' + targetTable + ' WHERE rowid = ?');
    for (const row of vecDb.prepare(coarseSql).iterate(...baseParams)) {
      totalScanned += 1;
      let coarseScore = 0;
      const rawQ8 = row.vec_q8;
      if (rawQ8 && rawQ8.byteLength === dim && row.q8_scale !== null && row.q8_scale !== undefined) {
        usedInt8Rows += 1;
        if (qNorm > 0) {
          const q8 = new Int8Array(rawQ8.buffer, rawQ8.byteOffset, dim);
          let dotQ = 0;
          for (let i = 0; i < dim; i += 1) dotQ += qv[i] * q8[i];
          const scale = Number(row.q8_scale);
          let vNorm = Number(row.vec_norm);
          if (!Number.isFinite(vNorm) || vNorm <= 0) {
            let sq = 0;
            for (let i = 0; i < dim; i += 1) sq += q8[i] * q8[i];
            vNorm = Math.sqrt(sq) * scale;
          }
          coarseScore = vNorm > 0 ? (dotQ * scale) / (qNorm * vNorm) : 0;
        }
      } else {
        // 兼容未生成 vec_q8 的旧行：单行按需回读 vector_blob，绝不漏召回
        fallbackFloat32Rows += 1;
        const bRow = fallbackBlobStmt.get(Number(row.rid));
        if (bRow && bRow.vector_blob && qNorm > 0) {
          const fv = blobToFloat32(bRow.vector_blob, dim);
          let dot = 0;
          let vnSq = 0;
          for (let i = 0; i < dim; i += 1) {
            dot += qv[i] * fv[i];
            vnSq += fv[i] * fv[i];
          }
          const vNorm = Math.sqrt(vnSq);
          coarseScore = vNorm > 0 ? dot / (qNorm * vNorm) : 0;
        }
      }
      pushTopK(heap, { rid: Number(row.rid), coarseScore }, coarseK);
    }
  } else {
    // 旧版 meta.sqlite 无 vec_q8 列时直接单阶段回退
    const fallbackSql = 'SELECT rowid AS rid, vector_blob FROM ' + targetTable
      + ' WHERE model_key = ?' + whereSource;
    for (const row of vecDb.prepare(fallbackSql).iterate(...baseParams)) {
      totalScanned += 1;
      fallbackFloat32Rows += 1;
      let coarseScore = 0;
      if (row.vector_blob && qNorm > 0) {
        const fv = blobToFloat32(row.vector_blob, dim);
        let dot = 0;
        let vnSq = 0;
        for (let i = 0; i < dim; i += 1) {
          dot += qv[i] * fv[i];
          vnSq += fv[i] * fv[i];
        }
        const vNorm = Math.sqrt(vnSq);
        coarseScore = vNorm > 0 ? dot / (qNorm * vNorm) : 0;
      }
      pushTopK(heap, { rid: Number(row.rid), coarseScore }, coarseK);
    }
  }
  const coarseMs = Number(process.hrtime.bigint() - tCoarse0) / 1e6;

  // ── Stage 2: Float32 精确重排 ──────────────────────────────────────────
  const tRefine0 = process.hrtime.bigint();
  const refined = [];
  if (heap.length > 0) {
    const coarseMap = new Map(heap.map((h) => [h.rid, h.coarseScore]));
    const rids = heap.map((h) => h.rid);
    const cols = isWindow
      ? 'rowid AS rid, echo_source_id, word_ord, window_ord, char_start, char_end, source_content_hash, vector_dimension, vector_blob'
      : 'rowid AS rid, echo_source_id, word_ord, source_content_hash, vector_dimension, vector_blob';
    // 分块 IN 避免超 SQLite SQLITE_MAX_VARIABLE_NUMBER
    const CHUNK = 500;
    for (let i = 0; i < rids.length; i += CHUNK) {
      const slice = rids.slice(i, i + CHUNK);
      const ph = slice.map(() => '?').join(',');
      const rows = vecDb.prepare('SELECT ' + cols + ' FROM ' + targetTable + ' WHERE rowid IN (' + ph + ')').all(...slice);
      for (const r of rows) {
        const fv = blobToFloat32(r.vector_blob, dim);
        let dot = 0;
        let vnSq = 0;
        for (let j = 0; j < dim; j += 1) {
          dot += qv[j] * fv[j];
          vnSq += fv[j] * fv[j];
        }
        const vNorm = Math.sqrt(vnSq);
        const exactScore = (qNorm > 0 && vNorm > 0) ? (dot / (qNorm * vNorm)) : 0;
        refined.push({
          echoSourceId: String(r.echo_source_id),
          wordOrd: Number(r.word_ord),
          windowOrd: isWindow ? Number(r.window_ord) : null,
          charStart: isWindow ? Number(r.char_start) : null,
          charEnd: isWindow ? Number(r.char_end) : null,
          sourceContentHash: String(r.source_content_hash),
          score: exactScore,
          coarseScore: coarseMap.get(Number(r.rid)) ?? exactScore,
        });
      }
    }
  }
  refined.sort((a, b) =>
    (b.score - a.score)
    || a.echoSourceId.localeCompare(b.echoSourceId)
    || (a.wordOrd - b.wordOrd)
    || ((a.windowOrd || 0) - (b.windowOrd || 0)),
  );
  const top = refined.slice(0, topK);
  const refineMs = Number(process.hrtime.bigint() - tRefine0) / 1e6;
  const totalMs = Number(process.hrtime.bigint() - tStart) / 1e6;

  const out = {
    ok: true,
    mode: hasQ8Col && usedInt8Rows > 0 ? 'two-stage-int8-float32' : 'float32-fallback',
    table: targetTable,
    modelKey,
    dimension: dim,
    totalScanned,
    usedInt8Rows,
    fallbackFloat32Rows,
    coarseCandidates: heap.length,
    topK,
    coarseK,
    results: top,
    timings: {
      coarseMs: Number(coarseMs.toFixed(3)),
      refineMs: Number(refineMs.toFixed(3)),
      totalMs: Number(totalMs.toFixed(3)),
    },
  };
  if (useCache && vecDb && typeof vecDb === 'object') {
    let lru = VECTOR_QUERY_CACHE.get(vecDb);
    if (!lru) {
      lru = new Map();
      VECTOR_QUERY_CACHE.set(vecDb, lru);
    }
    const qKey = Buffer.from(qv.buffer, qv.byteOffset, qv.byteLength).toString('base64');
    const cacheKey = `${modelKey}|${targetTable}|${topK}|${coarseK}|${echoSourceId || ''}|${qKey}`;
    if (lru.size >= VECTOR_QUERY_CACHE_MAX) {
      const oldest = lru.keys().next().value;
      if (oldest !== undefined) lru.delete(oldest);
    }
    lru.set(cacheKey, out);
  }
  return out;
}
