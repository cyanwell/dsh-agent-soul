// 句子级窗口向量检索 —— 第二套向量层的读面（v12）。
//
// ★ 它与长文本检索（searchEchoSourceVectors）的分工，写在这里免得混：
//   长文本（echo_word_vectors）：一个词一个向量。**问「哪一段在讲这件事」**——
//     召回一片泛泛相关的东西，适合结论提炼、话题归类。
//   窗口（echo_word_windows）：一句话/一小段一个向量。**问「哪一句真的说了这件事」**——
//     召回更锐利，适合快速精确定位，命中后能直接落到原文的字符区间。
//
// ★ 命中要能回原文：本模块只回 char_start/char_end + 门牌，**不回正文**。
//   正文必须走账本那条路（log:/v4log: 指针），否则这里就成了第二份真相。
//
// ★★★ 2026-11-18 性能（实测，不是推测）：
//   旧实现每次检索都从 SQLite 重读整张向量表 —— JOIN 7,408ms + 建 words Map 3,306ms
//   + 点积 775ms + 全排序 274ms ≈ 10.5 秒。**99% 的时间花在重复搬运同一份数据**。
//   （mmap_size / cache_size 都实测无效：瓶颈是 node:sqlite 每行构造 JS 对象、
//     每个 BLOB 构造一个 Uint8Array —— 21 万次分配，不是磁盘。）
//   现在向量矩阵由 echo-vector-cache.mjs 常驻内存：首次 ~8.7s，之后 **~0.3s**。

import { loadWindowMatrix, loadSplitWindowMatrix, projectedWindowMatrix, lookupProjectedWindowVector, assertFreshRows, readEchoAuthority, strictMode } from './echo-vector-cache.mjs';
import { loadActiveIsotropyFrame, prepareIsotropyProjection, computeZScore } from './echo-isotropy.mjs';
import { searchTernaryKernel, isTernaryEnabled } from './echo-ternary-client.mjs';
// 2026-11-27: parallel scoring. Falls back to the serial loop whenever the fast path
// is unavailable, so this import can never make a search fail.
import { parallelScores } from './echo-window-scan-pool.mjs';
import {
  resolveVectorsDbForMetaDb,
  openVectorsStore,
  searchVectorsTwoStage,
} from './vectors-store.mjs';
import { readWindowVectorState } from './echo-windows.mjs';
import { makePtr } from './ptr.mjs';
import {
  listArchiveShards,
  openArchiveShardReadonly,
  resolveLibraryDirFromMetaDb,
} from './archive-shard.mjs';

const MSG = {
  MODEL_REQUIRED: 'modelKey is required',
  MODEL_NOT_FOUND: 'window vector model spec is not stored',
  VECTOR_DIM: 'query vector dimension does not match the stored model',
  STALE: 'stored window vector is stale (source word changed) — rebuild before searching',
  CORRUPT: 'stored window vector blob is corrupt',
  INCOMPLETE: 'selected ECHO source has no window vectors for this model',
};

/**
 * 在常驻矩阵上取 top-limit（返回下标数组，已按口径排好）。
 *
 * ★ 为什么用「部分插入」而不是「全排序再切片」：
 *   21.1 万条构造对象 + 全排序实测 274ms；只要前 10~100 条时绝大多数元素
 *   根本进不了答案。部分插入实测 5ms。
 * ★ 排序口径与旧实现**逐字一致**：score 降序 → ptr 升序 → windowOrd 升序。
 *   相等项插在**后面**，以复现 V8 稳定排序保留的原始（word_ord, window_ord）次序。
 *
 * @param {number} n          候选总数
 * @param {number} limit      要几条
 * @param {Float64Array} scores 每个候选的分数
 * @param {(a:number,b:number)=>number} compareK 负= a 排在 b 前面
 */
const wordsContentClassCache = new WeakMap();

function hasWordsContentClass(db) {
  if (!db || typeof db.prepare !== 'function') return false;
  if (wordsContentClassCache.has(db)) return wordsContentClassCache.get(db);
  let has = false;
  try {
    const cols = db.prepare('PRAGMA table_info(echo_words)').all();
    has = cols.some((c) => c && c.name === 'content_class');
  } catch {
    has = false;
  }
  wordsContentClassCache.set(db, has);
  return has;
}

function attachProjectedRef(res, raw, activeFrame) {
  if (!res || typeof res !== 'object') return res;
  const ref = Object.freeze({
    raw: raw ?? null,
    activeFrame: activeFrame ?? null,
    lookup: (wordOrd, windowOrd) => (raw && activeFrame ? lookupProjectedWindowVector(raw, activeFrame, wordOrd, windowOrd) : null),
  });
  Object.defineProperty(res, '_projectedRef', {
    value: ref,
    enumerable: false,
    configurable: true,
    writable: false,
  });
  return res;
}

function topKIndices(n, limit, scores, compareK, dialogueMask = null) {
  const out = [];
  for (let k = 0; k < n; k += 1) {
    if (dialogueMask && dialogueMask[k] === 0) continue;
    if (out.length === limit) {
      if (compareK(k, out[out.length - 1]) >= 0) continue;
    }
    let lo = 0;
    let hi = out.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (compareK(k, out[mid]) < 0) hi = mid; else lo = mid + 1;
    }
    out.splice(lo, 0, k);
    if (out.length > limit) out.pop();
  }
  return out;
}

function windowTableStats(db, echoSourceId, modelKey) {
  try {
    const has = db.prepare("SELECT 1 AS x FROM sqlite_master WHERE type='table' AND name='echo_word_windows'").get();
    if (!has) return { count: 0, maxOrd: -1 };
    const r = db.prepare('SELECT COUNT(*) AS n, COALESCE(MAX(word_ord), -1) AS m FROM echo_word_windows WHERE echo_source_id=? AND model_key=?').get(echoSourceId, modelKey);
    return { count: Number(r && r.n) || 0, maxOrd: Number(r && r.m) ?? -1 };
  } catch {
    return { count: 0, maxOrd: -1 };
  }
}

function resolveWindowHitPtr(metaDb, libraryDir, namespace, echoSourceId, wordOrd, expectedHash) {
  const hasCC = hasWordsContentClass(metaDb);
  const hot = metaDb.prepare(
    hasCC
      ? 'SELECT session, seq, content_hash, content_class FROM echo_words WHERE echo_source_id=? AND word_ord=?'
      : 'SELECT session, seq, content_hash FROM echo_words WHERE echo_source_id=? AND word_ord=?',
  ).get(echoSourceId, wordOrd);
  if (hot) {
    if (expectedHash && hot.content_hash !== expectedHash) {
      throw Object.assign(new Error(MSG.STALE), { code: 'ECHO_WINDOW_STALE', wordOrd });
    }
    return {
      ptr: makePtr(namespace || 'log', hot.session, Number(hot.seq)),
      tier: 'hot',
      shard: null,
      contentClass: hasCC ? (hot.content_class ?? null) : null,
    };
  }
  if (libraryDir) {
    const shards = listArchiveShards(libraryDir).slice().reverse();
    for (const shard of shards) {
      if (shard.openError) continue;
      const ro = openArchiveShardReadonly(shard.path);
      try {
        const shardHasCC = hasWordsContentClass(ro.db);
        const cold = ro.db.prepare(
          shardHasCC
            ? 'SELECT session, seq, content_hash, content_class FROM echo_words WHERE echo_source_id=? AND word_ord=?'
            : 'SELECT session, seq, content_hash FROM echo_words WHERE echo_source_id=? AND word_ord=?',
        ).get(echoSourceId, wordOrd);
        if (cold) {
          if (expectedHash && cold.content_hash !== expectedHash) {
            throw Object.assign(new Error(MSG.STALE), { code: 'ECHO_WINDOW_STALE', wordOrd, shard: shard.quarter });
          }
          return {
            ptr: makePtr(namespace || 'log', cold.session, Number(cold.seq)),
            tier: 'cold',
            shard: shard.quarter,
            contentClass: shardHasCC ? (cold.content_class ?? null) : null,
          };
        }
      } finally {
        ro.close();
      }
    }
  }
  return null;
}

function resolveFrame(db, options, dim) {
  if (options.useIsotropy === false) return null;
  const { echoSourceId, modelKey, isotropyFrame } = options;
  const frame = isotropyFrame ?? loadActiveIsotropyFrame(db, echoSourceId, modelKey, dim);
  return prepareIsotropyProjection(frame, echoSourceId, modelKey, dim);
}

function geometry(frame) {
  const { frameId, whitenK, whitenEps, noiseMean, noiseStd, inputNormalized, dirNoiseMean, dirNoiseStd } = frame || {};
  return {
    mode: frame ? 'softwhite' : 'raw',
    frameId: frameId ?? null,
    whitenK: whitenK ?? 0,
    whitenEps: whitenEps ?? null,
    noiseMean: noiseMean ?? null,
    noiseStd: noiseStd ?? null,
    inputNormalized: frame ? Boolean(inputNormalized) : false,
    dirNoiseMean: dirNoiseMean ?? null,
    dirNoiseStd: dirNoiseStd ?? null,
  };
}

function scanProjected(raw, query, frame) {
  const { n, dim } = raw;
  let ss = 0;
  for (let j = 0; j < dim; j++) ss += query[j] * query[j];
  const norm = Math.sqrt(ss) || 1;
  const view = projectedWindowMatrix(raw, frame);
  const projected = frame.project(Float32Array.from(query, x => x / norm));
  const scores = scanMatrix(view, projected, n, dim);
  const diagnostic = i => {
    let dot = 0;
    for (let j = 0; j < dim; j++) dot += query[j] * raw.flat[i * dim + j];
    return { rawScore: raw.norms[i] ? dot / (norm * raw.norms[i]) : 0, zScore: computeZScore(scores[i], frame) };
  };
  return { scores, diagnostic };
}

function searchWindowInExternalVecDb(metaDb, vecDb, queryVector, options) {
  const modelKey = options.modelKey;
  const echoSourceId = options.echoSourceId;
  const authority = readEchoAuthority(metaDb, echoSourceId, 'ECHO_WINDOW_STALE');
  const limit = Math.min(100, Math.max(1, Number(options.limit) || 10));

  const extModel = vecDb.prepare('SELECT * FROM echo_vector_models WHERE model_key=?').get(modelKey);
  if (!extModel) return null;

  const extStats = windowTableStats(vecDb, echoSourceId, modelKey);
  const metaStats = windowTableStats(metaDb, echoSourceId, modelKey);

  // vectors.sqlite 中没有该源的句窗行 → 若 meta.sqlite 有则交给 meta 严格路径
  if (extStats.count === 0) {
    if (metaStats.count > 0) return null;
    throw Object.assign(new Error(MSG.INCOMPLETE), { code: 'ECHO_WINDOW_SOURCE_EMPTY' });
  }

  const dim = Number(extModel.dimension);
  if (!queryVector || queryVector.length !== dim) {
    throw Object.assign(new Error(MSG.VECTOR_DIM), { code: 'ECHO_WINDOW_DIMENSION_MISMATCH' });
  }

  // 半迁移陈旧/滞后检测：
  // 1) vectors.sqlite 正在 rebuild；
  // 2) vectors.sqlite 记录的 source_generation 落后于 meta.sqlite 当前权威 generation；
  // 3) meta.sqlite 持有比 vectors.sqlite 更多或更新的窗口行。
  const extState = readWindowVectorState(vecDb, echoSourceId, modelKey, { vectorDb: vecDb });
  let extGenLags = false;
  try {
    const genRow = vecDb.prepare('SELECT v FROM vectors_store_meta WHERE k=?').get('source_generation:' + String(echoSourceId));
    if (genRow && Number.isFinite(Number(genRow.v)) && Number(genRow.v) < authority.generation) {
      extGenLags = true;
    }
  } catch { /* ignore */ }

  const extLagsBehindMeta = metaStats.count > 0 && (extStats.count < metaStats.count || extStats.maxOrd < metaStats.maxOrd);

  if (extState.rebuilding || extGenLags || extLagsBehindMeta) {
    if (metaStats.count > 0) {
      // 安全回退到 meta.sqlite：meta 路径会对 generation 与每行 content_hash 做严格校验，漂移必抛 ECHO_WINDOW_STALE
      return searchWindowVectorsInMeta(metaDb, queryVector, options, 'meta.sqlite (fallback-from-stale-tiered)');
    }
    if (extState.rebuilding) {
      throw Object.assign(new Error('ECHO window vectors are being rebuilt'), { code: 'ECHO_WINDOW_STALE', details: { sourceId: echoSourceId, modelKey, rebuilding: true } });
    }
    if (extGenLags) {
      throw Object.assign(new Error(MSG.STALE), { code: 'ECHO_WINDOW_STALE', details: { sourceId: echoSourceId, modelKey, actualGeneration: authority.generation } });
    }
  }

  const srcMeta = metaDb.prepare('SELECT namespace FROM echo_index_sources WHERE echo_source_id=?').get(echoSourceId);
  const namespace = (srcMeta && srcMeta.namespace) || 'log';
  const libraryDir = options.libraryDir || resolveLibraryDirFromMetaDb(metaDb);

  const includeNonDialogue = options.includeNonDialogue === true;
  const fetchLimit = includeNonDialogue ? limit : Math.min(300, Math.max(limit * 3, limit));
  const frame = extStats.count >= 32 ? resolveFrame(vecDb, options, dim) : null;
  let twoStage;
  let splitRaw = null;
  if (frame) {
    splitRaw = loadSplitWindowMatrix(vecDb, echoSourceId, modelKey, dim, extStats.count);
    const { scores, diagnostic } = scanProjected(splitRaw, queryVector, frame);
    const picks = topKIndices(splitRaw.n, fetchLimit, scores, (a, b) => scores[b] - scores[a] || a - b);
    twoStage = { mode: 'float32', totalScanned: splitRaw.n,
      results: picks.map(i => ({ ...splitRaw.locations[i], score: scores[i], ...diagnostic(i) })) };
  } else {
    twoStage = searchVectorsTwoStage(vecDb, queryVector, {
      modelKey, table: 'echo_word_windows', echoSourceId, topK: fetchLimit, coarseK: options.coarseK,
    });
  }

  const results = [];
  try {
    for (const r of twoStage.results) {
      const loc = resolveWindowHitPtr(metaDb, libraryDir, namespace, echoSourceId, r.wordOrd, r.sourceContentHash);
      if (!loc) continue;
      if (!includeNonDialogue && loc.contentClass != null && loc.contentClass !== 'dialogue') continue;
      results.push({
        score: r.score,
        rawScore: r.rawScore ?? r.score,
        zScore: r.zScore ?? null,
        ptr: loc.ptr,
        wordOrd: r.wordOrd,
        windowOrd: r.windowOrd,
        charStart: r.charStart,
        charEnd: r.charEnd,
        tier: loc.tier,
        shard: loc.shard,
      });
      if (results.length >= limit) break;
    }
  } catch (err) {
    if (err && err.code === 'ECHO_WINDOW_STALE' && metaStats.count > 0) {
      // vectors.sqlite 停摆在旧代导致 content_hash 失配：仅当 meta.sqlite 严格校验通过时安全回退
      try {
        return searchWindowVectorsInMeta(metaDb, queryVector, options, 'meta.sqlite (fallback-from-stale-tiered)');
      } catch {
        throw err;
      }
    }
    throw err;
  }

  return attachProjectedRef({
    modelKey,
    granularity: 'sentence-window',
    store: 'vectors.sqlite',
    mode: twoStage.mode,
    geometry: geometry(frame),
    scanned: twoStage.totalScanned,
    authority: {
      sourceId: authority.sourceId,
      generation: authority.generation,
      state: authority.state,
      snapshotId: 'window:' + authority.sourceId + ':' + modelKey + ':g' + authority.generation,
    },
    generation: authority.generation,
    state: authority.state,
    results,
  }, splitRaw, frame);
}

export function searchWindowVectors(db, queryVector, options = {}) {
  const modelKey = options.modelKey;
  if (typeof modelKey !== 'string' || !/^[0-9a-f]{64}$/.test(modelKey)) {
    throw Object.assign(new Error(MSG.MODEL_REQUIRED), { code: 'ECHO_WINDOW_MODEL_REQUIRED' });
  }
  const echoSourceId = options.echoSourceId;
  if (!echoSourceId) throw Object.assign(new Error(MSG.INCOMPLETE), { code: 'ECHO_WINDOW_SOURCE_REQUIRED' });

  // v2.6.2 统一读路由：同目录存在 vectors.sqlite（或显式传 vectorDb）且含活跃句窗模型时优先读 vectors.sqlite；
  // 半迁移过渡态中若 vectors.sqlite 滞后/陈旧而 meta.sqlite 持有严格一致的热向量，则安全回退并标注 store。
  if (options.vectorDb) {
    const extRes = searchWindowInExternalVecDb(db, options.vectorDb, queryVector, options);
    if (extRes) return extRes;
  } else if (options.preferMetaOnly !== true) {
    const vecPath = resolveVectorsDbForMetaDb(db);
    if (vecPath) {
      const extStore = openVectorsStore(vecPath, { readOnly: true });
      try {
        const extRes = searchWindowInExternalVecDb(db, extStore.db, queryVector, options);
        if (extRes) return extRes;
      } finally {
        extStore.close();
      }
    }
  }

  return searchWindowVectorsInMeta(db, queryVector, options, 'meta.sqlite');
}

function searchWindowVectorsInMeta(db, queryVector, options = {}, storeLabel = 'meta.sqlite') {
  const modelKey = options.modelKey;
  const model = db.prepare('SELECT * FROM echo_vector_models WHERE model_key=?').get(modelKey);
  if (!model) throw Object.assign(new Error(MSG.MODEL_NOT_FOUND), { code: 'ECHO_WINDOW_MODEL_NOT_FOUND' });

  const q = queryVector;
  const dim = Number(model.dimension);
  if (!q || q.length !== dim) throw Object.assign(new Error(MSG.VECTOR_DIM), { code: 'ECHO_WINDOW_DIMENSION_MISMATCH' });

  const echoSourceId = options.echoSourceId;
  if (!echoSourceId) throw Object.assign(new Error(MSG.INCOMPLETE), { code: 'ECHO_WINDOW_SOURCE_REQUIRED' });
  const authority = readEchoAuthority(db, echoSourceId, 'ECHO_WINDOW_STALE');

  const limit = Math.min(100, Math.max(1, Number(options.limit) || 10));

  // ★ 一次取到常驻矩阵（首次构建，之后命中缓存）。
  //   陈旧/损坏检测在构建时做，错误码与旧实现一致（ECHO_WINDOW_STALE / CORRUPT / SOURCE_EMPTY）。
  const m = loadWindowMatrix(db, echoSourceId, modelKey);

  const { n, wordOrd, windowOrd, charStart, charEnd, sessions, sessionIds, seqs } = m;
  const frame = n >= 32 ? resolveFrame(db, options, dim) : null;
  const { scores, diagnostic } = frame ? scanProjected(m, q, frame)
    : { scores: scanMatrix(m, q, n, dim) };

  // 指针字符串只在需要比较或入选时生成（相等分数很罕见）。
  const ptrCache = new Map();
  const ptrOf = (k) => {
    let p = ptrCache.get(k);
    if (p === undefined) { p = 'log:' + sessions[sessionIds[k]] + '#seq=' + seqs[k]; ptrCache.set(k, p); }
    return p;
  };
  const compareK = (k1, k2) => {
    const d = scores[k2] - scores[k1];
    if (d !== 0) return d < 0 ? -1 : 1;
    const pc = ptrOf(k1).localeCompare(ptrOf(k2));
    if (pc !== 0) return pc;
    return windowOrd[k1] - windowOrd[k2];
  };

  const includeNonDialogue = options.includeNonDialogue === true;
  const dialogueMask = includeNonDialogue ? null : (m.isDialogue || null);
  const picked = topKIndices(n, limit, scores, compareK, dialogueMask);

  // ★ 交付前校验「入选这几条」的词条没变（实测 8.15ms，走索引点查）。
  //   全量校验在构建矩阵时做过；这里补的是「矩阵装好之后、词条被改」那段窗口。
  assertFreshRows(db, 'window', echoSourceId, modelKey, picked.map((k) => wordOrd[k]));

  const results = picked.map((k) => ({
    score: scores[k],
    ...(diagnostic ? diagnostic(k) : { rawScore: scores[k], zScore: null }),
    ptr: ptrOf(k),
    wordOrd: wordOrd[k],
    windowOrd: windowOrd[k],
    charStart: charStart[k],
    charEnd: charEnd[k],
  }));

  return attachProjectedRef({
    modelKey,
    granularity: 'sentence-window',
    geometry: geometry(frame),
    store: storeLabel,
    scanned: n,
    authority: {
      sourceId: authority.sourceId,
      generation: authority.generation,
      state: authority.state,
      snapshotId: 'window:' + authority.sourceId + ':' + modelKey + ':g' + authority.generation,
    },
    generation: authority.generation,
    state: authority.state,
    results,
  }, m, frame);
}

function scanMatrix({ flat, norms }, q, n, dim) {
  let qn = 0;
  for (let i = 0; i < dim; i += 1) qn += q[i] * q[i];
  const qnorm = Math.sqrt(qn) || 1;

  // 分数：与旧实现同一累加顺序（i 从 0 到 dim-1，float64 累加），
  // 模长在建缓存时算好 —— 所以分数与旧口径**逐位相同**。
  // ★ 2026-11-27：并行打分。每个 worker 跑的算式与下面这段**一模一样**（同样的
  //   累加顺序、同样的除法），所以分数逐位相同；不同的只是谁算哪几行。
  //   拿不到共享矩阵 / worker 起不来 / 超时 → 一律回落到串行，绝不改变结果。
  const parallel = parallelScores(flat, norms, n, dim, q);
  const scores = parallel || new Float64Array(n);
  if (!parallel) {
    for (let k = 0; k < n; k += 1) {
      const off = k * dim;
      let dot = 0;
      for (let i = 0; i < dim; i += 1) dot += q[i] * flat[off + i];
      const vnorm = norms[k];
      scores[k] = vnorm === 0 ? 0 : dot / (qnorm * vnorm);
    }
  }

  return scores;
}

function resolveDbFilePath(db) {
  if (!db || typeof db.prepare !== 'function') return null;
  try {
    const rows = db.prepare('PRAGMA database_list').all();
    const main = rows.find((r) => r.name === 'main') || rows[0];
    const file = main && main.file ? String(main.file).trim() : '';
    if (!file || file === ':memory:') return null;
    return file;
  } catch {
    return null;
  }
}

function hydrateMetaWindowHits(metaDb, libraryDir, echoSourceId, modelKey, rawHits, limit, includeNonDialogue = false) {
  const srcMeta = metaDb.prepare('SELECT namespace FROM echo_index_sources WHERE echo_source_id=?').get(echoSourceId);
  const namespace = (srcMeta && srcMeta.namespace) || 'log';
  const uniqueOrds = Array.from(new Set(rawHits.map((r) => Number(r.wordOrd)).filter((n) => Number.isFinite(n))));
  // 严格交付前校验：任何一条入选词条 content_hash 漂移立即抛 ECHO_WINDOW_STALE
  assertFreshRows(metaDb, 'window', echoSourceId, modelKey, uniqueOrds);

  const hasCC = hasWordsContentClass(metaDb);
  const wordMap = new Map();
  if (uniqueOrds.length > 0) {
    const ph = uniqueOrds.map(() => '?').join(',');
    const rows = metaDb.prepare(
      (hasCC
        ? 'SELECT word_ord, session, seq, content_class FROM echo_words WHERE echo_source_id=? AND word_ord IN ('
        : 'SELECT word_ord, session, seq FROM echo_words WHERE echo_source_id=? AND word_ord IN (') + ph + ')',
    ).all(echoSourceId, ...uniqueOrds);
    for (const r of rows) {
      wordMap.set(Number(r.word_ord), {
        ptr: makePtr(namespace, r.session, Number(r.seq)),
        tier: 'hot',
        shard: null,
        contentClass: hasCC ? (r.content_class ?? null) : null,
      });
    }
  }

  const out = [];
  for (const r of rawHits) {
    const wordOrd = Number(r.wordOrd);
    let loc = wordMap.get(wordOrd);
    if (!loc) {
      loc = resolveWindowHitPtr(metaDb, libraryDir, namespace, echoSourceId, wordOrd, null);
    }
    if (!loc) continue;
    if (!includeNonDialogue && loc.contentClass != null && loc.contentClass !== 'dialogue') continue;
    out.push({
      score: Number(r.score),
      ptr: loc.ptr,
      wordOrd,
      windowOrd: Number(r.windowOrd),
      charStart: Number(r.charStart),
      charEnd: Number(r.charEnd),
    });
  }

  out.sort((a, b) => {
    if (b.score !== a.score) return b.score - a.score;
    const pc = String(a.ptr).localeCompare(String(b.ptr));
    if (pc !== 0) return pc;
    return a.windowOrd - b.windowOrd;
  });
  return out.slice(0, limit);
}

function hydrateExternalVecWindowHits(metaDb, vecDb, libraryDir, echoSourceId, modelKey, rawHits, limit, includeNonDialogue = false) {
  const srcMeta = metaDb.prepare('SELECT namespace FROM echo_index_sources WHERE echo_source_id=?').get(echoSourceId);
  const namespace = (srcMeta && srcMeta.namespace) || 'log';
  const hashStmt = vecDb.prepare(
    'SELECT source_content_hash FROM echo_word_windows WHERE echo_source_id=? AND word_ord=? AND window_ord=? AND model_key=?',
  );
  const out = [];
  for (const r of rawHits) {
    const wordOrd = Number(r.wordOrd);
    const windowOrd = Number(r.windowOrd);
    const rowMeta = hashStmt.get(echoSourceId, wordOrd, windowOrd, modelKey);
    const expectedHash = rowMeta ? rowMeta.source_content_hash : null;
    const loc = resolveWindowHitPtr(metaDb, libraryDir, namespace, echoSourceId, wordOrd, expectedHash);
    if (!loc) continue;
    if (!includeNonDialogue && loc.contentClass != null && loc.contentClass !== 'dialogue') continue;
    out.push({
      score: Number(r.score),
      ptr: loc.ptr,
      wordOrd,
      windowOrd,
      charStart: Number(r.charStart),
      charEnd: Number(r.charEnd),
      tier: loc.tier,
      shard: loc.shard,
    });
  }
  out.sort((a, b) => {
    if (b.score !== a.score) return b.score - a.score;
    const pc = String(a.ptr).localeCompare(String(b.ptr));
    if (pc !== 0) return pc;
    return a.windowOrd - b.windowOrd;
  });
  return out.slice(0, limit);
}

/**
 * 异步句窗向量检索热路径（ECHO-T0 加速通道）：
 *   - 绝不改变同步 `searchWindowVectors()` 签名与契约；
 *   - 仅在异步热路径（echo-hybrid-search / mcp-tools）调用；
 *   - `strictMode()` 或 `AGENT_SOUL_ECHO_TERNARY=off` 或 `:memory:` 库自动旁路；
 *   - Rust Kernel 离线 / 超时(>50ms) / 预热中(warming) / 断路器开启 → 零 stderr 瞬间无感回落同步 `searchWindowVectors`；
 *   - 命中 Rust Top-K 后强制执行 `assertFreshRows` / `source_content_hash` 校验，100% 守住 `ECHO_WINDOW_STALE` fail-closed 契约。
 */
export async function searchWindowVectorsAsync(db, queryVector, options = {}) {
  const modelKey = options.modelKey;
  if (typeof modelKey !== 'string' || !/^[0-9a-f]{64}$/.test(modelKey)) {
    throw Object.assign(new Error(MSG.MODEL_REQUIRED), { code: 'ECHO_WINDOW_MODEL_REQUIRED' });
  }
  const echoSourceId = options.echoSourceId;
  if (!echoSourceId) throw Object.assign(new Error(MSG.INCOMPLETE), { code: 'ECHO_WINDOW_SOURCE_REQUIRED' });

  // strictMode / 灰度关 / 显式禁用 → 直接走同步严格路径
  if (strictMode() || !isTernaryEnabled() || options.disableTernary === true) {
    return searchWindowVectors(db, queryVector, options);
  }

  const dbPath = resolveDbFilePath(db);
  if (!dbPath) {
    return searchWindowVectors(db, queryVector, options);
  }

  const limit = Math.min(100, Math.max(1, Number(options.limit) || 10));
  const authority = readEchoAuthority(db, echoSourceId, 'ECHO_WINDOW_STALE');
  const libraryDir = options.libraryDir || resolveLibraryDirFromMetaDb(db);

  // 解析目标向量存储（兼容 meta.sqlite 单库与 vectors.sqlite 分库）
  let vecDbPath = null;
  let ownedExtStore = null;
  let activeVecDb = null;
  let dim = 0;
  let winState = null;
  let useExternal = false;

  try {
    if (options.vectorDb) {
      activeVecDb = options.vectorDb;
      vecDbPath = resolveDbFilePath(options.vectorDb);
    } else if (options.preferMetaOnly !== true) {
      const resolvedVecPath = resolveVectorsDbForMetaDb(db);
      if (resolvedVecPath) {
        ownedExtStore = openVectorsStore(resolvedVecPath, { readOnly: true });
        activeVecDb = ownedExtStore.db;
        vecDbPath = resolvedVecPath;
      }
    }

    if (activeVecDb && vecDbPath) {
      const extModel = activeVecDb.prepare('SELECT * FROM echo_vector_models WHERE model_key=?').get(modelKey);
      if (extModel) {
        const extStats = windowTableStats(activeVecDb, echoSourceId, modelKey);
        const metaStats = windowTableStats(db, echoSourceId, modelKey);
        if (extStats.count === 0) {
          if (metaStats.count === 0) {
            throw Object.assign(new Error(MSG.INCOMPLETE), { code: 'ECHO_WINDOW_SOURCE_EMPTY' });
          }
        } else {
          const extState = readWindowVectorState(activeVecDb, echoSourceId, modelKey, { vectorDb: activeVecDb });
          let extGenLags = false;
          try {
            const genRow = activeVecDb.prepare('SELECT v FROM vectors_store_meta WHERE k=?').get('source_generation:' + String(echoSourceId));
            if (genRow && Number.isFinite(Number(genRow.v)) && Number(genRow.v) < authority.generation) {
              extGenLags = true;
            }
          } catch { /* ignore */ }
          const extLagsBehindMeta = metaStats.count > 0 && (extStats.count < metaStats.count || extStats.maxOrd < metaStats.maxOrd);
          if (!extState.rebuilding && !extGenLags && !extLagsBehindMeta) {
            useExternal = true;
            dim = Number(extModel.dimension);
            winState = extState;
          } else if (metaStats.count === 0) {
            if (extState.rebuilding) {
              throw Object.assign(new Error('ECHO window vectors are being rebuilt'), { code: 'ECHO_WINDOW_STALE', details: { sourceId: echoSourceId, modelKey, rebuilding: true } });
            }
            if (extGenLags) {
              throw Object.assign(new Error(MSG.STALE), { code: 'ECHO_WINDOW_STALE', details: { sourceId: echoSourceId, modelKey, actualGeneration: authority.generation } });
            }
          }
        }
      }
    }

    if (!useExternal) {
      const model = db.prepare('SELECT * FROM echo_vector_models WHERE model_key=?').get(modelKey);
      if (!model) throw Object.assign(new Error(MSG.MODEL_NOT_FOUND), { code: 'ECHO_WINDOW_MODEL_NOT_FOUND' });
      dim = Number(model.dimension);
      winState = readWindowVectorState(db, echoSourceId, modelKey, { preferMetaOnly: true });
      if (winState.rebuilding) {
        throw Object.assign(new Error('ECHO window vectors are being rebuilt'), { code: 'ECHO_WINDOW_STALE', details: { sourceId: echoSourceId, modelKey, rebuilding: true } });
      }
    }

    if (!queryVector || queryVector.length !== dim) {
      throw Object.assign(new Error(MSG.VECTOR_DIM), { code: 'ECHO_WINDOW_DIMENSION_MISMATCH' });
    }

    // 仅支持 64 维对齐向量走位切片三进制内核（其余维度静默回落同步版）
    // The native coarse index is raw. Select the exact float path before dispatch.
    if (dim < 64 || dim % 64 !== 0 || resolveFrame(useExternal ? activeVecDb : db, options, dim)) {
      return searchWindowVectors(db, queryVector, options);
    }

    const includeNonDialogue = options.includeNonDialogue === true;
    const ternaryLimit = includeNonDialogue ? limit : Math.min(300, limit * 3);

    const ternaryRes = await searchTernaryKernel(
      {
        dbPath,
        vecDbPath: useExternal ? vecDbPath : null,
        libraryDir,
        echoSourceId,
        modelKey,
        dim,
        limit: ternaryLimit,
        sourceGeneration: authority.generation,
        revision: winState.revision,
        rebuildRevision: winState.rebuildRevision,
      },
      queryVector,
      {
        kernelEndpoint: options.kernelEndpoint || null,
        timeoutMs: options.ternaryTimeoutMs,
      },
    );

    if (ternaryRes && ternaryRes.ok === true && ternaryRes.ready === true && Array.isArray(ternaryRes.results)) {
      const results = useExternal
        ? hydrateExternalVecWindowHits(db, activeVecDb, libraryDir, echoSourceId, modelKey, ternaryRes.results, limit, includeNonDialogue)
        : hydrateMetaWindowHits(db, libraryDir, echoSourceId, modelKey, ternaryRes.results, limit, includeNonDialogue);

      // 交付前二次复核权威代次与重建状态，杜绝并发重建窗口漂移
      const afterAuth = readEchoAuthority(db, echoSourceId, 'ECHO_WINDOW_STALE');
      const afterState = useExternal
        ? readWindowVectorState(activeVecDb, echoSourceId, modelKey, { vectorDb: activeVecDb })
        : readWindowVectorState(db, echoSourceId, modelKey, { preferMetaOnly: true });
      if (
        afterAuth.generation !== authority.generation
        || afterState.rebuilding
        || afterState.rebuildRevision !== winState.rebuildRevision
      ) {
        throw Object.assign(new Error('ECHO window state changed during ternary search'), {
          code: 'ECHO_WINDOW_STALE',
        });
      }

      return {
        modelKey,
        granularity: 'sentence-window',
        store: useExternal ? 'vectors.sqlite (ternary-t0)' : 'meta.sqlite (ternary-t0)',
        mode: 'ternary-t0',
        geometry: geometry(null),
        scanned: Number(ternaryRes.scanned) || 0,
        ternary: {
          simdTier: ternaryRes.simdTier || null,
          stage0Ms: ternaryRes.stage0Ms ?? null,
          stage1Ms: ternaryRes.stage1Ms ?? null,
          totalMs: ternaryRes.totalMs ?? null,
          oversampledM: ternaryRes.oversampledM ?? null,
          deltaScanned: ternaryRes.deltaScanned ?? 0,
        },
        authority: {
          sourceId: authority.sourceId,
          generation: authority.generation,
          state: authority.state,
          snapshotId: 'window:' + authority.sourceId + ':' + modelKey + ':g' + authority.generation,
        },
        generation: authority.generation,
        state: authority.state,
        results: results.map(hit => ({ ...hit, rawScore: hit.score, zScore: null })),
      };
    }
  } finally {
    if (ownedExtStore) {
      try { ownedExtStore.close(); } catch { /* ignore */ }
    }
  }

  // Kernel 离线 / 超时 / warming / 断路器开 → 零报错、零 stderr 无感回落同步版
  return searchWindowVectors(db, queryVector, options);
}
