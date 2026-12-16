// SQLite-backed derived ECHO vector persistence. Embedding inference remains an adapter concern.
import { createHash } from 'node:crypto';
import { makePtr } from './ptr.mjs';
import { injectedSqlWhere, isInjectedText } from './echo-windows.mjs';
import { loadWordMatrix, expectedVectorCount, invalidateVectorCache, assertFreshRows, strictMode, readEchoAuthority, createEchoVectorTopK } from './echo-vector-cache.mjs';
import {
  resolveVectorsDbForMetaDb,
  openVectorsStore,
  openVectorsStoreForMetaDb,
  ensureVectorsSchema,
  ensureVectorModelInDb,
  upsertWordVectors,
  recordVectorsSourceGeneration,
  searchVectorsTwoStage,
} from './vectors-store.mjs';
import {
  listArchiveShards,
  openArchiveShardReadonly,
  resolveLibraryDirFromMetaDb,
} from './archive-shard.mjs';
const fail = (code, message, details) => { const e = new Error(message); e.code = code; if (details) e.details = details; throw e; };
const sha256 = (b) => createHash('sha256').update(b).digest('hex');
const isHash = (v) => typeof v === 'string' && /^[a-f0-9]{64}$/i.test(v);
const canonicalJson = (v) => {
  if (Array.isArray(v)) return '[' + v.map(canonicalJson).join(',') + ']';
  if (v && typeof v === 'object') return '{' + Object.keys(v).sort().map((k) => JSON.stringify(k) + ':' + canonicalJson(v[k])).join(',') + '}';
  return JSON.stringify(v);
};
function normalizeSpec(input) {
  const s = input && typeof input === 'object' ? input : {};
  for (const k of ['modelId','revision','modelSha256','tokenizerSpec','preprocessSpec','poolingSpec']) {
    if (typeof s[k] !== 'string' || !s[k].trim()) fail('ECHO_VECTOR_SPEC_INVALID', k + ' must be a non-empty string');
  }
  if (!isHash(s.modelSha256)) fail('ECHO_VECTOR_SPEC_INVALID', 'modelSha256 must be a SHA-256 hex digest');
  if (!Number.isSafeInteger(s.dimension) || s.dimension <= 0) fail('ECHO_VECTOR_SPEC_INVALID', 'dimension must be a positive safe integer');
  if (!Number.isSafeInteger(s.maxSeqLength) || s.maxSeqLength <= 0) fail('ECHO_VECTOR_SPEC_INVALID', 'maxSeqLength must be a positive safe integer');
  if (typeof s.normalize !== 'boolean') fail('ECHO_VECTOR_SPEC_INVALID', 'normalize must be boolean');
  const normalized = { modelId:s.modelId, revision:s.revision, modelSha256:s.modelSha256.toLowerCase(), tokenizerSpec:s.tokenizerSpec, preprocessSpec:s.preprocessSpec, poolingSpec:s.poolingSpec, normalize:s.normalize, dimension:s.dimension, maxSeqLength:s.maxSeqLength };
  const specSha256 = sha256(Buffer.from(canonicalJson(normalized), 'utf8'));
  return { ...normalized, modelKey:specSha256, specSha256 };
}
function vectorBytes(values, dimension) {
  if (!(Array.isArray(values) || ArrayBuffer.isView(values)) || values.length !== dimension) fail('ECHO_VECTOR_DIMENSION_MISMATCH', 'vector dimension does not match model spec', { expected:dimension, actual:values && values.length });
  const out = Buffer.allocUnsafe(dimension * 4);
  for (let i=0;i<dimension;i+=1) {
    const n = Number(values[i]);
    if (!Number.isFinite(n)) fail('ECHO_VECTOR_INVALID', 'vector values must be finite', { index:i });
    out.writeFloatLE(n, i*4);
  }
  return out;
}
function vectorFromBytes(blob, dimension) {
  if (!(Buffer.isBuffer(blob) || ArrayBuffer.isView(blob)) || blob.byteLength !== dimension * 4) fail('ECHO_VECTOR_CORRUPT', 'stored vector BLOB has an invalid byte length', { expected:dimension*4, actual:blob && blob.length });
  const bytes = Buffer.isBuffer(blob) ? blob : Buffer.from(blob.buffer, blob.byteOffset, blob.byteLength);
  const out = new Float32Array(dimension);
  for (let i=0;i<dimension;i+=1) out[i] = bytes.readFloatLE(i*4);
  return out;
}
function vectorsTableReady(db) {
  const names = new Set(db.prepare("SELECT name FROM sqlite_master WHERE type='table'").all().map((r) => r.name));
  if (!names.has('echo_vector_models') || !names.has('echo_word_vectors')) fail('ECHO_VECTOR_SCHEMA_REQUIRED', 'schema v10 vector tables are required');
}
function ensureModel(db, s) {
  db.prepare('INSERT OR IGNORE INTO echo_vector_models (model_key,model_id,model_revision,model_sha256,tokenizer_spec,preprocess_spec,pooling_spec,normalize,dimension,max_seq_length,spec_sha256,created_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)').run(s.modelKey,s.modelId,s.revision,s.modelSha256,s.tokenizerSpec,s.preprocessSpec,s.poolingSpec,s.normalize?1:0,s.dimension,s.maxSeqLength,s.specSha256,new Date().toISOString());
  const row = db.prepare('SELECT * FROM echo_vector_models WHERE model_key=?').get(s.modelKey);
  if (!row || row.model_id!==s.modelId || row.model_revision!==s.revision || row.model_sha256!==s.modelSha256 || row.tokenizer_spec!==s.tokenizerSpec || row.preprocess_spec!==s.preprocessSpec || row.pooling_spec!==s.poolingSpec || row.normalize!==(s.normalize?1:0) || row.dimension!==s.dimension || row.max_seq_length!==s.maxSeqLength || row.spec_sha256!==s.specSha256) fail('ECHO_VECTOR_SPEC_COLLISION', 'stored model spec differs for identical model_key');
}
const begin = (db) => db.exec('BEGIN IMMEDIATE');
const commit = (db) => db.exec('COMMIT');
const rollback = (db) => { try { db.exec('ROLLBACK'); } catch {} };
export function registerEchoVectorModel(db, modelSpec, options = {}) {
  const s = normalizeSpec(modelSpec);
  const opts = options || {};
  // v2.6.2 统一写路由：若显式传 vectorDb 或同目录存在 vectors.sqlite，优先写入 vectors.sqlite，绝不制造双库分裂
  if (opts.vectorDb) {
    ensureVectorsSchema(opts.vectorDb);
    begin(opts.vectorDb);
    try { ensureVectorModelInDb(opts.vectorDb, s); commit(opts.vectorDb); }
    catch (err) { rollback(opts.vectorDb); throw err; }
    return { modelKey: s.modelKey, modelId: s.modelId, revision: s.revision, dimension: s.dimension, specSha256: s.specSha256, store: 'vectors.sqlite' };
  }
  if (opts.preferMetaOnly !== true) {
    const extStore = openVectorsStoreForMetaDb(db, { readOnly: false });
    if (extStore) {
      try {
        begin(extStore.db);
        try { ensureVectorModelInDb(extStore.db, s); commit(extStore.db); }
        catch (err) { rollback(extStore.db); throw err; }
        return { modelKey: s.modelKey, modelId: s.modelId, revision: s.revision, dimension: s.dimension, specSha256: s.specSha256, store: 'vectors.sqlite' };
      } finally {
        extStore.close();
      }
    }
  }
  vectorsTableReady(db);
  begin(db);
  try { ensureModel(db, s); commit(db); }
  catch (err) { rollback(db); throw err; }
  return { modelKey: s.modelKey, modelId: s.modelId, revision: s.revision, dimension: s.dimension, specSha256: s.specSha256, store: 'meta.sqlite' };
}
/**
 * 按「模型同一性 + 粒度」找已登记的向量模型。返回 null = 没登记过。
 *
 * ★ 为什么需要它（2026-11-18 修）：读端**复现不出**写端的 spec。
 *   窗口模型的 preprocess_spec 里还带着 targetChars / maxChars（切窗参数），
 *   而那是**生成时的一次选择**，不是模型的属性。读端只知道「我要句子窗口」，
 *   不知道当初几字切一刀 —— 拿它做 9 字段精确匹配，永远 0 命中。
 *   （那次的实际症状：soul_echo_window_search 报 ECHO_WINDOW_MODEL_NOT_FOUND，
 *     而库里明明有 20590 行窗口向量。）
 *
 * ★ 所以匹配只认**决定向量可比性的字段**：权重 / 分词器 / 池化 / 归一 / 维度 /
 *   preprocess 里的前缀与截断策略 + granularity。
 *   targetChars / maxChars **不参与** —— 它们变了，向量仍然可比，只是窗口边界不同。
 *
 * ★ granularity 严格比：null 只配 null。长文本模型记 null（spec 里根本没这个键），
 *   窗口模型记 'sentence-window'。这样两套向量永远不会互串。
 *
 * ★ 多个候选（同一个模型用不同切窗参数跑过几次）时取**最新登记**的那个 ——
 *   后建的替代先建的；但把候选数与全部 key 一起回给调用方，不隐瞒有多个。
 */
function findEchoVectorModelInDb(db, s, wantGrain, want) {
  let rows;
  try {
    rows = db.prepare(
      'SELECT model_key, preprocess_spec, created_at FROM echo_vector_models '
      + 'WHERE model_id=? AND model_revision=? AND model_sha256=? AND tokenizer_spec=? '
      + 'AND pooling_spec=? AND normalize=? AND dimension=? AND max_seq_length=? '
      + 'ORDER BY created_at DESC',
    ).all(s.modelId, s.revision, s.modelSha256, s.tokenizerSpec, s.poolingSpec, s.normalize ? 1 : 0, s.dimension, s.maxSeqLength);
  } catch (err) {
    if (/no such table/i.test(String((err && err.message) || err))) return null;
    throw err;
  }

  const hits = [];
  for (const r of rows) {
    let inner;
    try { inner = JSON.parse(r.preprocess_spec); } catch { continue; }
    const grain = typeof inner.granularity === 'string' ? inner.granularity : null;
    if (grain !== wantGrain) continue;
    if (inner.queryPrefix !== want.queryPrefix) continue;
    if (inner.documentPrefix !== want.documentPrefix) continue;
    if (inner.maxInputChars !== want.maxInputChars) continue;
    if (inner.truncation !== want.truncation) continue;
    hits.push({ modelKey: r.model_key, preprocessSpec: r.preprocess_spec, createdAt: r.created_at });
  }
  if (!hits.length) return null;
  return {
    modelKey: hits[0].modelKey,
    preprocessSpec: hits[0].preprocessSpec,
    createdAt: hits[0].createdAt,
    candidates: hits.length,
    allModelKeys: hits.map((h) => h.modelKey),
  };
}

export function findEchoVectorModel(db, modelSpec, options = {}) {
  const s = normalizeSpec(modelSpec);
  const wantGrain = options.granularity === undefined ? null : options.granularity;
  const want = JSON.parse(s.preprocessSpec);

  // v2.0.0：优先检查独立向量分库 vectors.sqlite，未命中再向后兼容回退到 meta.sqlite。
  if (options.vectorDb) {
    const ext = findEchoVectorModelInDb(options.vectorDb, s, wantGrain, want);
    if (ext) return Object.assign(ext, { store: 'vectors.sqlite' });
  } else if (options.preferMetaOnly !== true) {
    const vecPath = resolveVectorsDbForMetaDb(db);
    if (vecPath) {
      const store = openVectorsStore(vecPath, { readOnly: true });
      try {
        const ext = findEchoVectorModelInDb(store.db, s, wantGrain, want);
        if (ext) return Object.assign(ext, { store: 'vectors.sqlite' });
      } finally {
        store.close();
      }
    }
  }

  return findEchoVectorModelInDb(db, s, wantGrain, want);
}

export function putEchoSourceVectors(db, echoSourceId, modelSpec, rows, options) {
  if (typeof echoSourceId !== 'string' || !echoSourceId) fail('ECHO_VECTOR_SOURCE_REQUIRED','echoSourceId is required');
  if (!Array.isArray(rows)) fail('ECHO_VECTOR_ROWS_INVALID','rows must be an array');
  const s = normalizeSpec(modelSpec);
  const opts = options || {};
  const mode = opts.mode === undefined ? 'replace' : opts.mode;
  if (mode!=='replace' && mode!=='upsert') fail('ECHO_VECTOR_MODE_INVALID','mode must be replace|upsert');
  const seen = new Set();
  const prepared = rows.map((r,i) => {
    if (!r || typeof r!=='object' || !Number.isSafeInteger(r.wordOrd) || r.wordOrd<0 || !isHash(r.contentHash)) fail('ECHO_VECTOR_ROW_INVALID','each row requires wordOrd and source contentHash',{index:i});
    if (seen.has(r.wordOrd)) fail('ECHO_VECTOR_DUPLICATE_WORD','duplicate wordOrd in vector batch',{wordOrd:r.wordOrd});
    seen.add(r.wordOrd);
    const blob=vectorBytes(r.vector,s.dimension);
    return { wordOrd:r.wordOrd, contentHash:r.contentHash, blob, vectorSha256:sha256(blob) };
  });

  // 无论写入 vectors.sqlite 还是 meta.sqlite，权威词表校验永远以 meta.sqlite 的 echo_words 为唯一真源
  const verifyAuthoritativeWords = () => {
    const selectWord = db.prepare('SELECT content_hash FROM echo_words WHERE echo_source_id=? AND word_ord=?');
    for (const row of prepared) {
      const word = selectWord.get(echoSourceId, row.wordOrd);
      if (!word) fail('ECHO_VECTOR_WORD_NOT_FOUND', 'vector row has no matching authoritative ECHO word', { echoSourceId, wordOrd: row.wordOrd });
      if (word.content_hash !== row.contentHash) fail('ECHO_VECTOR_STALE', 'source word content hash changed before vector commit', { echoSourceId, wordOrd: row.wordOrd, expected: word.content_hash, actual: row.contentHash });
    }
  };

  // v2.6.2 统一写路由：同目录存在 vectors.sqlite（或显式传 vectorDb）时，统一写入 vectors.sqlite（含 int8 量化），绝不再写回 meta.sqlite 造成双库分裂
  const writeToExternalVectorsDb = (vecDb) => {
    verifyAuthoritativeWords();
    let srcGen = null;
    try {
      const srcRow = db.prepare('SELECT generation FROM echo_index_sources WHERE echo_source_id=?').get(echoSourceId);
      if (srcRow && Number.isFinite(Number(srcRow.generation))) srcGen = Number(srcRow.generation);
    } catch { /* ignore */ }
    ensureVectorsSchema(vecDb);
    const now = new Date().toISOString();
    begin(vecDb);
    try {
      ensureVectorModelInDb(vecDb, s);
      if (mode === 'replace') vecDb.prepare('DELETE FROM echo_word_vectors WHERE echo_source_id=? AND model_key=?').run(echoSourceId, s.modelKey);
      if (prepared.length > 0) {
        upsertWordVectors(vecDb, prepared.map((row) => ({
          echoSourceId,
          wordOrd: row.wordOrd,
          modelKey: s.modelKey,
          sourceContentHash: row.contentHash,
          vectorDimension: s.dimension,
          vectorBlob: row.blob,
          vectorSha256: row.vectorSha256,
          createdAt: now,
        })), { inTransaction: true, withQ8: true, now });
      }
      if (srcGen !== null) recordVectorsSourceGeneration(vecDb, echoSourceId, srcGen, now);
      commit(vecDb);
      invalidateVectorCache(db, echoSourceId, s.modelKey);
    } catch (err) {
      rollback(vecDb);
      throw err;
    }
    return { echoSourceId, modelKey: s.modelKey, rows: prepared.length, mode, store: 'vectors.sqlite' };
  };

  if (opts.vectorDb) {
    return writeToExternalVectorsDb(opts.vectorDb);
  }
  if (opts.preferMetaOnly !== true) {
    const extStore = openVectorsStoreForMetaDb(db, { readOnly: false });
    if (extStore) {
      try {
        return writeToExternalVectorsDb(extStore.db);
      } finally {
        extStore.close();
      }
    }
  }

  vectorsTableReady(db);
  begin(db);
  try {
    ensureModel(db,s);
    verifyAuthoritativeWords();
    if (mode==='replace') db.prepare('DELETE FROM echo_word_vectors WHERE echo_source_id=? AND model_key=?').run(echoSourceId,s.modelKey);
    const insert=db.prepare('INSERT INTO echo_word_vectors (echo_source_id,word_ord,model_key,source_content_hash,vector_dimension,vector_blob,vector_sha256,created_at) VALUES (?,?,?,?,?,?,?,?) ON CONFLICT(echo_source_id,word_ord,model_key) DO UPDATE SET source_content_hash=excluded.source_content_hash,vector_dimension=excluded.vector_dimension,vector_blob=excluded.vector_blob,vector_sha256=excluded.vector_sha256,created_at=excluded.created_at');
    const now=new Date().toISOString();
    for (const row of prepared) insert.run(echoSourceId,row.wordOrd,s.modelKey,row.contentHash,s.dimension,row.blob,row.vectorSha256,now);
    commit(db);
    // ★ 同进程写完立刻失效，否则会读到旧矩阵。
    invalidateVectorCache(db, echoSourceId, s.modelKey);
  } catch(err) { rollback(db); throw err; }
  return { echoSourceId, modelKey:s.modelKey, rows:prepared.length, mode, store: 'meta.sqlite' };
}
export function deleteEchoSourceVectors(db, echoSourceId, modelKey, options = {}) {
  if (typeof echoSourceId!=='string' || !echoSourceId) fail('ECHO_VECTOR_SOURCE_REQUIRED','echoSourceId is required');
  const opts = options || {};
  let externalDeleted = 0;
  const deleteInVecDb = (vecDb) => {
    begin(vecDb);
    try {
      const result = modelKey === undefined
        ? vecDb.prepare('DELETE FROM echo_word_vectors WHERE echo_source_id=?').run(echoSourceId)
        : vecDb.prepare('DELETE FROM echo_word_vectors WHERE echo_source_id=? AND model_key=?').run(echoSourceId, modelKey);
      commit(vecDb);
      return Number(result.changes || 0);
    } catch (err) {
      rollback(vecDb);
      throw err;
    }
  };
  if (opts.vectorDb) {
    externalDeleted = deleteInVecDb(opts.vectorDb);
    invalidateVectorCache(db, echoSourceId);
    return externalDeleted;
  }
  if (opts.preferMetaOnly !== true) {
    const extStore = openVectorsStoreForMetaDb(db, { readOnly: false });
    if (extStore) {
      try {
        externalDeleted = deleteInVecDb(extStore.db);
      } finally {
        extStore.close();
      }
    }
  }
  const hasMetaTables = db.prepare("SELECT COUNT(*) AS n FROM sqlite_master WHERE type='table' AND name IN ('echo_vector_models','echo_word_vectors')").get().n === 2;
  if (!hasMetaTables) {
    invalidateVectorCache(db, echoSourceId);
    return externalDeleted;
  }
  vectorsTableReady(db);
  begin(db);
  try {
    const result = modelKey === undefined
      ? db.prepare('DELETE FROM echo_word_vectors WHERE echo_source_id=?').run(echoSourceId)
      : db.prepare('DELETE FROM echo_word_vectors WHERE echo_source_id=? AND model_key=?').run(echoSourceId,modelKey);
    db.prepare('DELETE FROM echo_vector_models WHERE NOT EXISTS (SELECT 1 FROM echo_word_vectors WHERE echo_word_vectors.model_key=echo_vector_models.model_key)').run();
    commit(db);
    // ★ 删完立刻失效（不传 modelKey = 该源所有维度都清），否则同进程还会读到旧矩阵。
    invalidateVectorCache(db, echoSourceId);
    return externalDeleted + Number(result.changes || 0);
  } catch (err) { rollback(db); throw err; }
}
function resolveWordPtrForVectorHit(metaDb, libraryDir, sourceNamespaces, echoSourceId, wordOrd, expectedHash) {
  const ns = sourceNamespaces.get(echoSourceId);
  const hot = metaDb.prepare('SELECT session, seq, content_hash FROM echo_words WHERE echo_source_id=? AND word_ord=?').get(echoSourceId, wordOrd);
  if (hot) {
    if (expectedHash && hot.content_hash !== expectedHash) {
      fail('ECHO_VECTOR_STALE', 'stored vector source content hash differs from current ECHO word', { echoSourceId, wordOrd });
    }
    return { ptr: makePtr(ns || 'log', hot.session, Number(hot.seq)), tier: 'hot', shard: null };
  }
  if (libraryDir) {
    const shards = listArchiveShards(libraryDir).slice().reverse();
    for (const shard of shards) {
      if (shard.openError) continue;
      const ro = openArchiveShardReadonly(shard.path);
      try {
        const cold = ro.db.prepare('SELECT session, seq, content_hash FROM echo_words WHERE echo_source_id=? AND word_ord=?').get(echoSourceId, wordOrd);
        if (cold) {
          if (expectedHash && cold.content_hash !== expectedHash) {
            fail('ECHO_VECTOR_STALE', 'stored vector source content hash differs from archived ECHO word', { echoSourceId, wordOrd, shard: shard.quarter });
          }
          return { ptr: makePtr(ns || 'log', cold.session, Number(cold.seq)), tier: 'cold', shard: shard.quarter };
        }
      } finally {
        ro.close();
      }
    }
  }
  return null;
}

function searchViaExternalVectorsStore(metaDb, vecDb, queryVector, o) {
  const requestedAuthority = o.echoSourceId ? readEchoAuthority(metaDb, o.echoSourceId, 'ECHO_VECTOR_STALE') : null;
  const limit = Number.isSafeInteger(o.limit) ? Math.max(1, Math.min(100, o.limit)) : 10;
  const committedSources = metaDb.prepare(
    "SELECT echo_source_id, namespace FROM echo_index_sources WHERE state='committed' AND (? IS NULL OR echo_source_id=?) ORDER BY echo_source_id",
  ).all(o.echoSourceId || null, o.echoSourceId || null);
  if (o.echoSourceId && committedSources.length !== 1) {
    fail('ECHO_VECTOR_SOURCE_INCOMPLETE', 'selected ECHO source is missing or not committed', { echoSourceId: o.echoSourceId });
  }
  const sourceNamespaces = new Map(committedSources.map((s) => [s.echo_source_id, s.namespace]));

  const twoStage = searchVectorsTwoStage(vecDb, queryVector, {
    modelKey: o.modelKey,
    table: o.table || 'auto',
    echoSourceId: o.echoSourceId || null,
    topK: limit,
    coarseK: o.coarseK,
  });

  const libraryDir = o.libraryDir || resolveLibraryDirFromMetaDb(metaDb);
  const mappedResults = [];
  for (const r of twoStage.results) {
    if (!sourceNamespaces.has(r.echoSourceId)) continue;
    const loc = resolveWordPtrForVectorHit(metaDb, libraryDir, sourceNamespaces, r.echoSourceId, r.wordOrd, r.sourceContentHash);
    if (!loc) continue;
    mappedResults.push({
      echoSourceId: r.echoSourceId,
      ptr: loc.ptr,
      score: r.score,
      wordOrd: r.wordOrd,
      windowOrd: r.windowOrd,
      charStart: r.charStart,
      charEnd: r.charEnd,
      tier: loc.tier,
      shard: loc.shard,
    });
  }

  const authorities = new Map();
  for (const s of committedSources) authorities.set(s.echo_source_id, readEchoAuthority(metaDb, s.echo_source_id, 'ECHO_VECTOR_STALE'));
  const authority = requestedAuthority || (committedSources.length === 1 ? authorities.get(committedSources[0].echo_source_id) : null);
  const snapshotId = authority ? 'vector:' + authority.sourceId + ':' + o.modelKey + ':g' + authority.generation : null;
  return {
    modelKey: o.modelKey,
    store: 'vectors.sqlite',
    mode: twoStage.mode,
    table: twoStage.table,
    authority: authority ? { sourceId: authority.sourceId, generation: authority.generation, state: authority.state, snapshotId } : null,
    generation: authority ? authority.generation : undefined,
    state: authority ? authority.state : undefined,
    authorities: Array.from(authorities.values()).map((a) => ({
      sourceId: a.sourceId,
      generation: a.generation,
      state: a.state,
      snapshotId: 'vector:' + a.sourceId + ':' + o.modelKey + ':g' + a.generation,
    })),
    results: mappedResults,
  };
}

function hasMetaWordVectors(metaDb, modelKey, echoSourceId = null) {
  try {
    const hasTable = metaDb.prepare("SELECT 1 AS x FROM sqlite_master WHERE type='table' AND name='echo_word_vectors'").get();
    if (!hasTable) return { count: 0, maxOrd: -1 };
    const row = echoSourceId
      ? metaDb.prepare('SELECT COUNT(*) AS n, COALESCE(MAX(word_ord), -1) AS m FROM echo_word_vectors WHERE model_key=? AND echo_source_id=?').get(modelKey, echoSourceId)
      : metaDb.prepare('SELECT COUNT(*) AS n, COALESCE(MAX(word_ord), -1) AS m FROM echo_word_vectors WHERE model_key=?').get(modelKey);
    return { count: Number(row && row.n) || 0, maxOrd: Number(row && row.m) ?? -1 };
  } catch {
    return { count: 0, maxOrd: -1 };
  }
}

function getExtWordVectorsStats(vecDb, modelKey, echoSourceId = null) {
  try {
    const hasTable = vecDb.prepare("SELECT 1 AS x FROM sqlite_master WHERE type='table' AND name='echo_word_vectors'").get();
    if (!hasTable) return { count: 0, maxOrd: -1 };
    const row = echoSourceId
      ? vecDb.prepare('SELECT COUNT(*) AS n, COALESCE(MAX(word_ord), -1) AS m FROM echo_word_vectors WHERE model_key=? AND echo_source_id=?').get(modelKey, echoSourceId)
      : vecDb.prepare('SELECT COUNT(*) AS n, COALESCE(MAX(word_ord), -1) AS m FROM echo_word_vectors WHERE model_key=?').get(modelKey);
    return { count: Number(row && row.n) || 0, maxOrd: Number(row && row.m) ?? -1 };
  } catch {
    return { count: 0, maxOrd: -1 };
  }
}

function searchViaExternalWithSafeFallback(metaDb, vecDb, queryVector, o) {
  // 半迁移滞后检测（仅针对词级向量场景；若外部明确指定 table='windows' 则直接走外部）
  const wantTable = o.table || 'auto';
  const metaStats = wantTable === 'windows' || wantTable === 'echo_word_windows'
    ? { count: 0, maxOrd: -1 }
    : hasMetaWordVectors(metaDb, o.modelKey, o.echoSourceId || null);
  const extStats = wantTable === 'windows' || wantTable === 'echo_word_windows'
    ? { count: 0, maxOrd: -1 }
    : getExtWordVectorsStats(vecDb, o.modelKey, o.echoSourceId || null);
  const extLagsBehindMeta = metaStats.count > 0 && (extStats.count < metaStats.count || extStats.maxOrd < metaStats.maxOrd);

  // 检查 vectors.sqlite 记录的 source_generation 是否落后于 meta.sqlite 当前权威 generation
  let extGenLags = false;
  if (metaStats.count > 0 && o.echoSourceId) {
    try {
      const auth = readEchoAuthority(metaDb, o.echoSourceId, 'ECHO_VECTOR_STALE');
      const genRow = vecDb.prepare('SELECT v FROM vectors_store_meta WHERE k=?').get('source_generation:' + String(o.echoSourceId));
      if (genRow && Number.isFinite(Number(genRow.v)) && Number(genRow.v) < auth.generation) {
        extGenLags = true;
      }
    } catch { /* ignore */ }
  }

  if (extLagsBehindMeta || extGenLags) {
    // 尝试安全回退到 meta.sqlite：meta 路径会对 generation、覆盖完整性与每行 content_hash 做全量严格校验
    try {
      return searchEchoSourceVectorsInMeta(metaDb, queryVector, o, 'meta.sqlite (fallback-from-stale-tiered)');
    } catch (metaErr) {
      // meta 侧同样漂移/不完整时，绝不静默返回过旧数据，抛出严格错误
      if (extGenLags || (metaErr && metaErr.code === 'ECHO_VECTOR_STALE')) {
        throw metaErr;
      }
    }
  }

  try {
    return searchViaExternalVectorsStore(metaDb, vecDb, queryVector, o);
  } catch (extErr) {
    if (extErr && extErr.code === 'ECHO_VECTOR_STALE' && metaStats.count > 0) {
      // vectors.sqlite 停摆在旧代导致 content_hash 失配：仅当 meta.sqlite 持有与当前权威 generation + content_hash 逐条严格一致的热向量时才安全回退
      try {
        return searchEchoSourceVectorsInMeta(metaDb, queryVector, o, 'meta.sqlite (fallback-from-stale-tiered)');
      } catch {
        throw extErr;
      }
    }
    throw extErr;
  }
}

export function searchEchoSourceVectors(db, queryVector, options) {
  const o = options || {};
  if (typeof o.modelKey !== 'string' || !isHash(o.modelKey)) fail('ECHO_VECTOR_MODEL_REQUIRED', 'modelKey is required');

  // v2.0.0 + v2.6.2：若存在独立向量分库 vectors.sqlite（或显式传入 vectorDb）且含目标模型，优先走两阶段低内存检索；
  // 若处于半迁移过渡态且 vectors.sqlite 滞后/陈旧，仅在 meta.sqlite 逐条严格校验通过时安全回退。
  if (o.vectorDb) {
    const extModel = o.vectorDb.prepare('SELECT 1 AS x FROM echo_vector_models WHERE model_key=?').get(o.modelKey);
    if (extModel) return searchViaExternalWithSafeFallback(db, o.vectorDb, queryVector, o);
  } else if (o.preferMetaOnly !== true) {
    const vecPath = resolveVectorsDbForMetaDb(db);
    if (vecPath) {
      const extStore = openVectorsStore(vecPath, { readOnly: true });
      try {
        const extModel = extStore.db.prepare('SELECT 1 AS x FROM echo_vector_models WHERE model_key=?').get(o.modelKey);
        if (extModel) return searchViaExternalWithSafeFallback(db, extStore.db, queryVector, o);
      } finally {
        extStore.close();
      }
    }
  }

  return searchEchoSourceVectorsInMeta(db, queryVector, o, 'meta.sqlite');
}

function searchEchoSourceVectorsInMeta(db, queryVector, o, storeLabel = 'meta.sqlite') {

  vectorsTableReady(db);
  const requestedAuthority = o.echoSourceId ? readEchoAuthority(db, o.echoSourceId, 'ECHO_VECTOR_STALE') : null;
  const model=db.prepare('SELECT * FROM echo_vector_models WHERE model_key=?').get(o.modelKey);
  if (!model) fail('ECHO_VECTOR_MODEL_NOT_FOUND','vector model spec is not stored',{modelKey:o.modelKey});
  const q=vectorBytes(queryVector,model.dimension);
  const limit=Number.isSafeInteger(o.limit)?Math.max(1,Math.min(100,o.limit)):10;
  const selectedSources=db.prepare([
    'SELECT s.echo_source_id,s.namespace,s.words_count,COUNT(v.word_ord) AS vector_count',
    'FROM echo_index_sources s LEFT JOIN echo_word_vectors v ON v.echo_source_id=s.echo_source_id AND v.model_key=?',
    "WHERE s.state='committed' AND (? IS NULL OR s.echo_source_id=?)",
    'GROUP BY s.echo_source_id,s.namespace,s.words_count ORDER BY s.echo_source_id'
  ].join(' ')).all(o.modelKey,o.echoSourceId||null,o.echoSourceId||null);
  if (o.echoSourceId && selectedSources.length!==1) fail('ECHO_VECTOR_SOURCE_INCOMPLETE','selected ECHO source is missing or not committed',{echoSourceId:o.echoSourceId});
  // ★★★ 2026-11-18：完整性判据必须认**这一套向量的覆盖口径**，不能一律拿全部词数硬套。
  //   起因（实测）：ECHO 里 67,509/122,630 行是**注入块**（system-reminder / runtime context /
  //   Instructions from），占 90.5% 字符。给它们建长文本向量毫无意义（同一段模板建几万份），
  //   所以建向量时**有意跳过**。这时「该有多少向量」就不是 words_count；
  //   一律拿 words_count 比，这套向量就**永远判不完整、永远检索不了**（实测撞到）。
  //   ★ 判据该问的是「有没有静默少命中」：按 spec 声明的覆盖口径算出该有的数，再比。
  const skipInjected = /skipInjected[":\s]*true/.test(String(model.preprocess_spec || ''));
  let anyOverCovered = false;
  for(const source of selectedSources) {
    // ★★★ 2026-11-18 修：注入口径的应有条数**不再每次检索重算**。
    //   那段谓词是 6 个 LTRIM(...) LIKE 的 OR，对 echo_words 全表 122,630 行 /
    //   4.77 亿字符逐行扫 —— 实测 **3,238~3,295 ms**，而它算出来的是个常数。
    //   旧实现把它放在每次检索的路径上，「词层热检索 3.5 秒」里有 3.2 秒是在
    //   反复证明同一个 54,858。
    //   ★ 现在它与向量矩阵共用同一条 TTL（默认 30 秒）：判据没放松，
    //     只是同一份不变的数据不再每秒重算一遍。
    //   ★ 谓词仍从 echo-windows.mjs 的唯一真源生成 —— 那个「抄漏 [MNEMON /
    //     ⛬ 压缩索引导致 expected 55,121 vs 54,858、向量跑完也永远报不完整」
    //     的坑不会再回来。
    // ★ v4.2.9：skipInjected 过滤口径持续收严时，历史已建向量可能多于当前 expected；
    //   仅当 actual < expected 才视为缺失拒绝，actual > expected 允许检索并在结果水合阶段过滤非 dialogue 行。
    const expected = skipInjected
      ? expectedVectorCount(db, source.echo_source_id, o.modelKey, true)
      : source.words_count;
    const isIncomplete = skipInjected
      ? source.vector_count < expected
      : expected !== source.vector_count;
    if (isIncomplete) fail('ECHO_VECTOR_SOURCE_INCOMPLETE','selected ECHO source does not have a complete vector set',{echoSourceId:source.echo_source_id,expected,actual:source.vector_count,modelKey:o.modelKey,skipInjected});
    if (skipInjected && source.vector_count > expected) anyOverCovered = true;
  }

  // ★★★ 2026-11-18 性能：向量本体与元数据改由 echo-vector-cache.mjs 常驻内存。
  //   旧实现每次检索都重读 107MB BLOB、逐行算 sha256（539ms）、逐行 readFloatLE（1.12 亿次），
  //   再加上 JOIN 122,630 行 echo_words —— 合计 10.4 秒，其中 99% 是重复搬运。
  //   ★ 完整性/陈旧/校验和三件事一个都没省，只是把它们挪到**矩阵构建时做一次**：
  //     - 维度不符 → ECHO_VECTOR_STALE（构建时逐行查，与旧口径同序同码）
  //     - source_content_hash 与 content_hash 不符 → ECHO_VECTOR_STALE
  //     - vector_sha256 校验和不符 → ECHO_VECTOR_CORRUPT
  //   代价说明白：这些校验在缓存 TTL（默认 30 秒）内不重复做。
  //   要「每次都校验」，把 AGENT_SOUL_ECHO_VECTOR_CACHE_TTL_MS 设成 0。
  // ★ 查询向量在这里**解析一次**成 Float32Array。
  //   第一版我把它留在内层循环里（q.readFloatLE(i*4)），实测 54,858 行 × 512 次
  //   = 2,800 万次 readFloatLE，热检索仍是 3,918ms —— 换了个地方重复同样的错。
  const dim=model.dimension;
  const qv=new Float32Array(dim);
  let qn=0;
  for(let i=0;i<dim;i+=1){ const x=q.readFloatLE(i*4); qv[i]=x; qn+=x*x; }
  const qnorm=Math.sqrt(qn)||1;

  const compareScored=(a,b)=>b.score-a.score||a.echoSourceId.localeCompare(b.echoSourceId)||a.ptr.localeCompare(b.ptr);
  const fetchLimit = anyOverCovered ? Math.min(200, Math.max(limit * 4, limit + 20)) : limit;
  const topK=createEchoVectorTopK(fetchLimit,compareScored);
  for(const source of selectedSources){
    const m=loadWordMatrix(db,source.echo_source_id,o.modelKey);
    const {n,flat,norms,ptrs,wordOrd:wordOrdArr}=m;
    for(let k=0;k<n;k+=1){
      const off=k*dim;
      let dot=0;
      for(let i=0;i<dim;i+=1) dot+=qv[i]*flat[off+i];
      const vnorm=norms[k];
      topK.push({echoSourceId:source.echo_source_id,ptr:ptrs[k],score:vnorm===0?0:dot/(qnorm*vnorm),wordOrd:wordOrdArr[k]});
    }
  }
  let top=topK.toArray();
  if (anyOverCovered && top.length > 0) {
    const hasContentClass = (() => {
      try { return db.prepare('PRAGMA table_info(echo_words)').all().some((c) => c.name === 'content_class'); }
      catch { return false; }
    })();
    const bySource = new Map();
    for (const r of top) {
      const a = bySource.get(r.echoSourceId);
      if (a) a.push(r.wordOrd); else bySource.set(r.echoSourceId, [r.wordOrd]);
    }
    const wordMeta = new Map();
    const selCols = hasContentClass ? 'word_ord, content_class, substr(text, 1, 256) AS text_head' : 'word_ord, substr(text, 1, 256) AS text_head';
    for (const [src, ords] of bySource) {
      const uniq = Array.from(new Set(ords));
      const ph = uniq.map(() => '?').join(',');
      const rows = db.prepare('SELECT ' + selCols + ' FROM echo_words WHERE echo_source_id=? AND word_ord IN (' + ph + ')').all(src, ...uniq);
      for (const w of rows) wordMeta.set(src + '\u0000' + Number(w.word_ord), w);
    }
    top = top.filter((r) => {
      const meta = wordMeta.get(r.echoSourceId + '\u0000' + Number(r.wordOrd));
      if (!meta) return true;
      if (hasContentClass && meta.content_class && meta.content_class !== 'dialogue') return false;
      if (meta.text_head && isInjectedText(meta.text_head)) return false;
      return true;
    }).slice(0, limit);
  }
  // ★ 交付前校验「入选这几条」的词条没变（实测 0.62ms）。见 assertFreshRows 的注释。
  if(!strictMode()) {
    const bySource=new Map();
    for(const r of top){ const a=bySource.get(r.echoSourceId); if(a) a.push(r.wordOrd); else bySource.set(r.echoSourceId,[r.wordOrd]); }
    for(const [src,ords] of bySource) assertFreshRows(db,'word',src,o.modelKey,ords);
  }
  const authorities = new Map();
  for (const source of selectedSources) authorities.set(source.echo_source_id, readEchoAuthority(db, source.echo_source_id, 'ECHO_VECTOR_STALE'));
  const authority = requestedAuthority || (selectedSources.length === 1 ? authorities.get(selectedSources[0].echo_source_id) : null);
  const snapshotId = authority ? 'vector:' + authority.sourceId + ':' + o.modelKey + ':g' + authority.generation : null;
  return { modelKey:o.modelKey, store: storeLabel, authority: authority ? { sourceId:authority.sourceId, generation:authority.generation, state:authority.state, snapshotId } : null, generation: authority ? authority.generation : undefined, state: authority ? authority.state : undefined, authorities: Array.from(authorities.values()).map((a) => ({ sourceId:a.sourceId, generation:a.generation, state:a.state, snapshotId:'vector:' + a.sourceId + ':' + o.modelKey + ':g' + a.generation })), results:top.map((r)=>({echoSourceId:r.echoSourceId,ptr:r.ptr,score:r.score})) };
}
