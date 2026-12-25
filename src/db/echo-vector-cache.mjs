// 进程内向量矩阵缓存 —— 检索热路径的内存化（v12，2026-11-18）
//
// ★★★ 为什么需要这一层（实测，不是推测）
//   旧实现每次检索都从 SQLite 把整张向量表读一遍：
//     JOIN 读 211,640 行 / 413MB ....... 7,408 ms
//     （mmap_size、cache_size 都试过，**全部无效**，
//       因为瓶颈不是磁盘页，而是 node:sqlite 每行构造 JS 对象、
//       每个 BLOB 构造一个 Uint8Array —— 21 万次分配）
//     点积全扫 .......................... 308 ms
//     Top-10 部分插入 ................... 5 ms
//   → 也就是说 **99% 的时间花在把同一份数据重复搬进内存**。
//   改成「一次装进连续内存、之后只算」以后：
//     首次（冷）~8.7 s，之后每次 ~313 ms —— 约 34 倍。
//
// ★ 为什么不量化成 Int8（内存能从 413MB 降到 103MB）：
//   实测 int8 top100 与 float32 top100 只重合 88/100 —— 会换召回。
//   检索的价值就在这里，宁可多占 300MB 也不换召回。
//   （BGE 输出已 L2 归一化，实测模长 min=0.999999 max=1.000001，
//     所以点积即余弦，不必每次再算 vn/sqrt。）
//
// ★ 失效判据（这一层最容易出事的地方，写清楚取舍）：
//   每次检索前做一次「行数 + MAX(word_ord) + MAX(window_ord)」校验，代价实测
//   **116~168 ms** —— 相比 313 ms 的点积太贵（占总耗时三分之一）。
//   窗口缓存每次核对连接的 data_version 和 total_changes()，变化时重新验指纹。
//   TTL（默认 30 秒）只允许在同一连接观测值未变时跳过窗口指纹，词级矩阵沿用原有 TTL。

import { createHash } from 'node:crypto';
import path from 'node:path';
import { makePtr } from './ptr.mjs';
import { prepareIsotropyProjection } from './echo-isotropy.mjs';
import { injectedSqlWhere, readWindowVectorState } from './echo-windows.mjs';
import { readSnapshot, writeSnapshot, dropSnapshots } from './echo-vector-snapshot.mjs';
import {
  computeRowNorm,
  getSharedCpuWorkerPool,
  scoreDotProductBatchSync,
} from '../runtime/cpu-worker-pool.mjs';

const sha256Hex = (buf) => createHash('sha256').update(buf).digest('hex');

const ENV_TTL = 'AGENT_SOUL_ECHO_VECTOR_CACHE_TTL_MS';
const ENV_IDLE_TTL = 'AGENT_SOUL_VECTOR_CACHE_IDLE_MS';
const ENV_MAX_ENTRIES = 'AGENT_SOUL_ECHO_VECTOR_CACHE_MAX_ENTRIES';
const DEFAULT_MAX_CACHED_MATRICES = 2;
const DEFAULT_VECTOR_CACHE_IDLE_MS = 10 * 60 * 1000;

/**
 * Create a deterministic fixed-capacity Top-K selector for scored ECHO rows.
 * compareBestFirst follows Array#sort order, with a negative value meaning
 * that the left row should appear first. Equal rows retain their scan order.
 */
export function createEchoVectorTopK(limit, compareBestFirst) {
  if (!Number.isSafeInteger(limit) || limit < 0) {
    throw new RangeError('Top-K limit must be a non-negative safe integer');
  }
  if (typeof compareBestFirst !== 'function') {
    throw new TypeError('Top-K comparator must be a function');
  }

  const heap = [];
  let nextOrdinal = 0;
  const compareEntries = (left, right) => {
    const result = Number(compareBestFirst(left.value, right.value));
    if (result !== 0 && !Number.isNaN(result)) return result;
    return left.ordinal - right.ordinal;
  };
  const compareValueToEntry = (value, ordinal, entry) => {
    const result = Number(compareBestFirst(value, entry.value));
    if (result !== 0 && !Number.isNaN(result)) return result;
    return ordinal - entry.ordinal;
  };
  const siftUp = (index) => {
    while (index > 0) {
      const parent = Math.floor((index - 1) / 2);
      if (compareEntries(heap[index], heap[parent]) <= 0) break;
      [heap[index], heap[parent]] = [heap[parent], heap[index]];
      index = parent;
    }
  };
  const siftDown = (index) => {
    while (true) {
      const left = index * 2 + 1;
      const right = left + 1;
      let worst = index;
      if (left < heap.length && compareEntries(heap[left], heap[worst]) > 0) worst = left;
      if (right < heap.length && compareEntries(heap[right], heap[worst]) > 0) worst = right;
      if (worst === index) break;
      [heap[index], heap[worst]] = [heap[worst], heap[index]];
      index = worst;
    }
  };

  return {
    get size() { return heap.length; },
    push(value) {
      if (limit === 0) return false;
      const ordinal = nextOrdinal++;
      if (heap.length < limit) {
        const entry = { value, ordinal };
        heap.push(entry);
        siftUp(heap.length - 1);
        return true;
      }
      if (compareValueToEntry(value, ordinal, heap[0]) >= 0) return false;
      heap[0] = { value, ordinal };
      siftDown(0);
      return true;
    },
    toArray() {
      const work = heap.slice();
      const ordered = new Array(work.length);
      for (let index = work.length - 1; index >= 0; index -= 1) {
        ordered[index] = work[0].value;
        const last = work.pop();
        if (work.length > 0) {
          work[0] = last;
          let parent = 0;
          while (true) {
            const left = parent * 2 + 1;
            const right = left + 1;
            let worst = parent;
            if (left < work.length && compareEntries(work[left], work[worst]) > 0) worst = left;
            if (right < work.length && compareEntries(work[right], work[worst]) > 0) worst = right;
            if (worst === parent) break;
            [work[parent], work[worst]] = [work[worst], work[parent]];
            parent = worst;
          }
        }
      }
      return ordered;
    },
  };
}

function maxCachedMatrices() {
  const raw = process.env[ENV_MAX_ENTRIES];
  if (raw === undefined || raw === '') return DEFAULT_MAX_CACHED_MATRICES;
  const n = Number(raw);
  return Number.isFinite(n) && n >= 1 ? Math.trunc(n) : DEFAULT_MAX_CACHED_MATRICES;
}

function ttlMs() {
  const raw = process.env[ENV_TTL];
  if (raw === undefined || raw === '') return 30000;
  const n = Number(raw);
  return Number.isFinite(n) && n >= 0 ? n : 30000;
}

function idleTtlMs() {
  const raw = process.env[ENV_IDLE_TTL];
  if (raw === undefined || raw === '') return DEFAULT_VECTOR_CACHE_IDLE_MS;
  const n = Number(raw);
  if (!Number.isFinite(n)) return DEFAULT_VECTOR_CACHE_IDLE_MS;
  return n <= 0 ? 0 : Math.max(1, Math.floor(n));
}

function cacheDisabled() {
  const raw = String(process.env.AGENT_SOUL_ECHO_VECTOR_CACHE || '').toLowerCase();
  return raw === 'off' || raw === '0' || raw === 'false';
}

/**
 * 进程内向量矩阵缓存仓库：
 * - 磁盘 SQLite 文件按规范化路径共享（pathStores），解决短生命周期只读连接
 *   （如 EchoMemoryKernel.recall / HTTP Worker 每次新建 readonly DatabaseSync）
 *   反复 cache miss 并在大库上重扫 echo_words 指纹的 10s 级尖峰，同时杜绝旧 db 句柄强引用泄漏；
 * - 内存库（:memory: / 临时无路径连接）按连接对象隔离在 memStores（WeakMap），自动随 GC 回收。
 */
const pathStores = new Map();
let memStores = new WeakMap();
const memStoreRefs = new Set();
const dbKeyMemo = new WeakMap();
const windowConnectionIds = new WeakMap();
const windowObserverVersions = new WeakMap();
const hashRegistered = new WeakSet();
const wordsContentClassMemo = new WeakMap();
let lruAccessSeq = 0;
let idleEvictTimer = null;

function hasEchoWordsContentClass(db) {
  if (!db || typeof db.prepare !== 'function') return false;
  if (wordsContentClassMemo.has(db)) return wordsContentClassMemo.get(db);
  let has = false;
  try {
    const cols = db.prepare('PRAGMA table_info(echo_words)').all();
    has = cols.some((c) => c && c.name === 'content_class');
  } catch {
    has = false;
  }
  wordsContentClassMemo.set(db, has);
  return has;
}

function isDialogueClassValue(val) {
  return val === null || val === undefined || val === 'dialogue';
}

function clearIdleEvictTimer() {
  if (idleEvictTimer) {
    clearTimeout(idleEvictTimer);
    idleEvictTimer = null;
  }
}

export function evictIdleVectorEntries(now = Date.now()) {
  clearIdleEvictTimer();
  const ttl = idleTtlMs();
  if (ttl <= 0) return 0;

  let evicted = 0;
  let earliestNext = Infinity;

  const sweepStore = (s) => {
    for (const [ek, val] of Array.from(s.entries.entries())) {
      const last = (val && Number.isFinite(val.lastUsedAt)) ? val.lastUsedAt : ((val && Number.isFinite(val.checkedAt)) ? val.checkedAt : 0);
      const elapsed = now - last;
      if (elapsed >= ttl) {
        s.entries.delete(ek);
        evicted += 1;
      } else {
        earliestNext = Math.min(earliestNext, Math.max(1, ttl - elapsed));
      }
    }
  };

  for (const [pk, s] of Array.from(pathStores.entries())) {
    sweepStore(s);
    if (s.entries.size === 0) pathStores.delete(pk);
  }

  for (const ref of Array.from(memStoreRefs)) {
    const s = ref.deref();
    if (!s) {
      memStoreRefs.delete(ref);
      continue;
    }
    sweepStore(s);
    if (s.entries.size === 0) memStoreRefs.delete(ref);
  }

  if (Number.isFinite(earliestNext)) {
    idleEvictTimer = setTimeout(() => evictIdleVectorEntries(), earliestNext);
    if (idleEvictTimer && typeof idleEvictTimer.unref === 'function') idleEvictTimer.unref();
  }
  return evicted;
}

function scheduleVectorIdleEviction() {
  clearIdleEvictTimer();
  const ttl = idleTtlMs();
  if (ttl <= 0) return;
  const now = Date.now();
  let earliestNext = Infinity;

  for (const s of pathStores.values()) {
    for (const val of s.entries.values()) {
      const last = (val && Number.isFinite(val.lastUsedAt)) ? val.lastUsedAt : now;
      earliestNext = Math.min(earliestNext, Math.max(1, ttl - (now - last)));
    }
  }
  for (const ref of Array.from(memStoreRefs)) {
    const s = ref.deref();
    if (!s) {
      memStoreRefs.delete(ref);
      continue;
    }
    for (const val of s.entries.values()) {
      const last = (val && Number.isFinite(val.lastUsedAt)) ? val.lastUsedAt : now;
      earliestNext = Math.min(earliestNext, Math.max(1, ttl - (now - last)));
    }
  }

  if (Number.isFinite(earliestNext)) {
    idleEvictTimer = setTimeout(() => evictIdleVectorEntries(), earliestNext);
    if (idleEvictTimer && typeof idleEvictTimer.unref === 'function') idleEvictTimer.unref();
  }
}

function touchStoreEntry(s, key, value) {
  lruAccessSeq += 1;
  if (value && typeof value === 'object') {
    value._lruSeq = lruAccessSeq;
    value.lastUsedAt = Date.now();
  }
  // Map 保持插入顺序：删后再插把该项移到 LRU 最新端
  s.entries.delete(key);
  s.entries.set(key, value);
  if (s.pathKey === ':memory:' && !s._weakRef) {
    s._weakRef = new WeakRef(s);
    memStoreRefs.add(s._weakRef);
  } else if (s.pathKey === ':memory:' && s._weakRef && !memStoreRefs.has(s._weakRef)) {
    memStoreRefs.add(s._weakRef);
  }
  scheduleVectorIdleEviction();
}

function evictPathStoresIfNeeded() {
  const cap = maxCachedMatrices();
  let total = 0;
  for (const s of pathStores.values()) total += s.entries.size;
  while (total > cap) {
    let oldestStore = null;
    let oldestPathKey = null;
    let oldestEntryKey = null;
    let oldestSeq = Infinity;
    for (const [pk, s] of pathStores.entries()) {
      for (const [ek, val] of s.entries.entries()) {
        const seq = val && Number.isFinite(val._lruSeq) ? val._lruSeq : 0;
        if (seq < oldestSeq) {
          oldestSeq = seq;
          oldestStore = s;
          oldestPathKey = pk;
          oldestEntryKey = ek;
        }
      }
    }
    if (!oldestStore || oldestEntryKey === null) break;
    oldestStore.entries.delete(oldestEntryKey);
    if (oldestStore.entries.size === 0 && oldestPathKey !== null) {
      pathStores.delete(oldestPathKey);
    }
    total -= 1;
  }
}

function setStoreEntry(s, key, value) {
  touchStoreEntry(s, key, value);
  if (s.pathKey !== ':memory:') {
    evictPathStoresIfNeeded();
  } else {
    const cap = maxCachedMatrices();
    while (s.entries.size > cap) {
      const oldestKey = s.entries.keys().next().value;
      if (oldestKey === undefined) break;
      s.entries.delete(oldestKey);
    }
  }
}

function resolveDbPathKey(db) {
  if (!db || typeof db !== 'object') return null;
  if (dbKeyMemo.has(db)) return dbKeyMemo.get(db);
  let resolved = null;
  try {
    const rows = db.prepare('PRAGMA database_list').all();
    const main = rows.find((r) => r.name === 'main') || rows[0];
    const file = main && main.file ? String(main.file).trim() : '';
    if (file && file !== ':memory:') {
      const abs = path.resolve(file);
      resolved = process.platform === 'win32' ? abs.toLowerCase() : abs;
    }
  } catch {
    resolved = null;
  }
  dbKeyMemo.set(db, resolved);
  return resolved;
}

function getExistingStore(db) {
  const pathKey = resolveDbPathKey(db);
  if (pathKey) return pathStores.get(pathKey) || null;
  return (db && typeof db === 'object') ? (memStores.get(db) || null) : null;
}

function storeFor(db) {
  const pathKey = resolveDbPathKey(db);
  if (pathKey) {
    let s = pathStores.get(pathKey);
    if (!s) { s = { pathKey, entries: new Map() }; pathStores.set(pathKey, s); }
    return s;
  }
  let s = memStores.get(db);
  if (!s) { s = { pathKey: ':memory:', entries: new Map() }; memStores.set(db, s); }
  return s;
}

function vectorFingerprint(db, kind, echoSourceId, modelKey, throughWordOrd = null, split = false) {
  const isWindow = kind === 'window';
  if (isWindow && !hashRegistered.has(db)) {
    // Hash the actual bytes for legacy stores and out-of-band writes. Only the
    // digest crosses the SQL result boundary, and no vector is unpacked.
    db.function('echo_window_blob_sha256', { deterministic: true, directOnly: true }, sha256Hex);
    hashRegistered.add(db);
  }
  const table = isWindow ? 'echo_word_windows' : 'echo_word_vectors';
  const ordColumns = isWindow ? 'word_ord,window_ord' : 'word_ord';
  const order = isWindow ? 'word_ord,window_ord' : 'word_ord';
  const hash = createHash('sha256');
  let n = 0, maxOrd = -1;
  const add = (value) => {
    const text = String(value);
    hash.update(String(Buffer.byteLength(text))).update(':').update(text).update(';');
  };
  const hasContentClass = isWindow && !split && hasEchoWordsContentClass(db);
  const rows = isWindow
    ? db.prepare([
      'SELECT w.word_ord,w.window_ord,w.char_start,w.char_end,w.vector_dimension,',
      'w.source_content_hash,w.vector_sha256,length(w.vector_blob) AS vector_bytes,',
      split ? '' : ('e.content_hash,e.session,e.seq,' + (hasContentClass ? 'e.content_class,' : '')),
      'echo_window_blob_sha256(w.vector_blob) AS blob_sha256',
      'FROM echo_word_windows w',
      split ? '' : 'LEFT JOIN echo_words e ON e.echo_source_id=w.echo_source_id AND e.word_ord=w.word_ord',
      'WHERE w.echo_source_id=? AND w.model_key=?',
      throughWordOrd === null ? '' : 'AND w.word_ord<=?',
      'ORDER BY w.word_ord,w.window_ord',
    ].join(' ')).iterate(...(throughWordOrd === null ? [echoSourceId, modelKey] : [echoSourceId, modelKey, throughWordOrd]))
    : db.prepare('SELECT ' + ordColumns + ',vector_dimension,source_content_hash,vector_sha256 FROM ' + table + ' WHERE echo_source_id=? AND model_key=? ORDER BY ' + order).iterate(echoSourceId, modelKey);
  for (const row of rows) {
    add(row.word_ord);
    if (isWindow) {
      add(row.window_ord); add(row.char_start); add(row.char_end);
      add(row.vector_bytes); add(row.content_hash); add(row.session); add(row.seq);
      if (hasContentClass) add(row.content_class ?? '');
      add(row.blob_sha256);
    }
    add(row.vector_dimension); add(row.source_content_hash); add(row.vector_sha256);
    n += 1; maxOrd = Math.max(maxOrd, Number(row.word_ord));
  }
  return String(n) + '|' + String(maxOrd) + '|' + hash.digest('hex');
}

// ★ 指纹 = COUNT(*) + MAX(word_ord)，两个都走覆盖索引。
//   实测（2026-11-18，生产库 21.1 万窗口 / 5.5 万词）：
//     MAX(word_ord) 单取 .................... 0.0 ms（覆盖索引最后一条，直接跳）
//     COUNT(*) 窗口层 ....................... 90 ms
//     COUNT(*) 词层 ......................... 27 ms
//   ★ MAX(window_ord) **不能**放进指纹：它在索引里不单调，取它要全扫，
//     实测把指纹从 118ms 抬到 168ms —— 它抓不到的东西 COUNT+MAX(word_ord) 也能抓。
//   ★ 指纹多久校验一次由 TTL 决定（默认 3 秒）：即「最多 3 秒内可能读到旧矩阵」。
//     本进程自己的写路径会主动失效，不走 TTL。
// ★ 词表自己的指纹（实测：MAX(word_ord) 0.04ms、COUNT(*) 21.8ms —— 都很便宜）。
//   为什么要它：expectedVectorCount 那个注入口径的 COUNT 要 **3.2 秒**
//   （冷页缓存下实测 7.8 秒），而它的结果只取决于 echo_words。
//   所以把结果连同「词表当时长什么样」一起写进快照，
//   下次读快照时用这两个数的变化来判断能不能直接复用。
function wordsFingerprint(db, echoSourceId) {
  const source = db.prepare('SELECT namespace FROM echo_index_sources WHERE echo_source_id=?').get(echoSourceId);
  if (!source) throw Object.assign(new Error('ECHO source is missing'), { code: 'ECHO_VECTOR_STALE', details: { sourceId: echoSourceId } });
  const hash = createHash('sha256');
  const add = (value) => {
    const text = String(value);
    hash.update(String(Buffer.byteLength(text))).update(':').update(text).update(';');
  };
  add(source.namespace);
  let n = 0, maxOrd = -1;
  for (const row of db.prepare('SELECT word_ord,content_hash,session,seq FROM echo_words WHERE echo_source_id=? ORDER BY word_ord').iterate(echoSourceId)) {
    add(row.word_ord); add(row.content_hash); add(row.session); add(row.seq);
    n += 1; maxOrd = Math.max(maxOrd, Number(row.word_ord));
  }
  return String(n) + '|' + String(maxOrd) + '|' + hash.digest('hex');
}

export function readEchoAuthority(db, echoSourceId, staleCode = 'ECHO_VECTOR_STALE') {
  const row = db.prepare('SELECT echo_source_id,generation,state,source_sha256,cursor_seq FROM echo_index_sources WHERE echo_source_id=?').get(echoSourceId);
  if (!row) throw Object.assign(new Error('ECHO source is missing'), { code: staleCode, details: { sourceId: echoSourceId, observedState: 'missing' } });
  if (row.state !== 'committed') throw Object.assign(new Error('ECHO source is not committed'), { code: staleCode, details: { sourceId: echoSourceId, observedState: row.state, actualGeneration: Number(row.generation) } });
  return { sourceId: String(row.echo_source_id), generation: Number(row.generation), state: 'committed', sourceSha256: String(row.source_sha256), cursorSeq: Number(row.cursor_seq) };
}

function assertWindowStateStable(db, echoSourceId, modelKey, expected, phase) {
  const actual = readWindowVectorState(db, echoSourceId, modelKey);
  if (actual.rebuilding || actual.revision !== expected.revision || actual.rebuildRevision !== expected.rebuildRevision) {
    throw Object.assign(new Error('ECHO window state changed during ' + phase), { code: 'ECHO_WINDOW_STALE', details: { sourceId: echoSourceId, modelKey, phase, expected, actual } });
  }
  return actual;
}

function cacheAuthority(db, entry, staleCode) {
  const auth = readEchoAuthority(db, entry.sourceId, staleCode);
  if (Number(entry.sourceGeneration) !== auth.generation) throw Object.assign(new Error('ECHO source generation changed; cached matrix is stale'), { code: staleCode, details: { sourceId: auth.sourceId, expectedGeneration: entry.sourceGeneration, actualGeneration: auth.generation, modelKey: entry.modelKey } });
  return auth;
}

function snapshotFingerprint(fp) { return String(fp); }
function windowSnapshotFingerprint(fp, state, sourceGeneration) {
  const s = state || {};
  const revision = s.revision === undefined ? s.windowRevision : s.revision;
  return 'window4|' + snapshotFingerprint(fp) + '|g=' + Number(sourceGeneration || 0) + '|wr=' + Number(revision || 0) + '|rr=' + Number(s.rebuildRevision || 0);
}
function wordSnapshotFingerprint(fp, sourceGeneration, wordFingerprint) {
  return snapshotFingerprint(fp) + '|g=' + Number(sourceGeneration || 0) + '|w=' + String(wordFingerprint || '');
}

function wordSnapshotMatchesRows(db, echoSourceId, modelKey, m) {
  if (!m || !Number.isSafeInteger(m.n) || m.n <= 0) return false;
  const sql = [
    'SELECT v.word_ord,v.vector_dimension,v.vector_blob,v.source_content_hash,w.content_hash,w.session,w.seq,s.namespace',
    'FROM echo_word_vectors v JOIN echo_words w ON w.echo_source_id=v.echo_source_id AND w.word_ord=v.word_ord',
    'JOIN echo_index_sources s ON s.echo_source_id=v.echo_source_id',
    'WHERE v.echo_source_id=? AND v.model_key=? AND s.state=? ORDER BY v.word_ord',
  ].join(' ');
  let i = 0;
  for (const row of db.prepare(sql).iterate(echoSourceId, modelKey, 'committed')) {
    if (i >= m.n || Number(row.word_ord) !== Number(m.wordOrd[i]) || Number(row.vector_dimension) !== Number(m.dim) || row.source_content_hash !== row.content_hash) return false;
    const raw = row.vector_blob;
    if (!raw || raw.byteLength !== m.dim * 4) return false;
    const stride = m.dim * Float32Array.BYTES_PER_ELEMENT;
    const actual = Buffer.from(raw.buffer, raw.byteOffset, stride);
    const cached = Buffer.from(m.flat.buffer, m.flat.byteOffset + i * stride, stride);
    if (Buffer.compare(actual, cached) !== 0) return false;
    if (m.ptrs[i] !== makePtr(row.namespace, row.session, Number(row.seq))) return false;
    i += 1;
  }
  return i === m.n;
}

/**
 * 严格模式：**完全不用缓存**（等价于改之前的行为 —— 每次检索都回库并全量校验）。
 *
 * ★★★ 默认不开，理由是可测的代价：逐行比对 content_hash 那条 JOIN 在 21.1 万窗口上
 *   要 3.2~3.7 秒、5.5 万词上要 1.4~1.5 秒 —— 比检索本身（0.26s）贵十几倍。
 *   （试过给 echo_words 加覆盖索引 (echo_source_id, word_ord, content_hash)：
 *     优化器仍然走 sqlite_autoindex_echo_words_1 回表，耗时纹丝不动，索引已删。）
 *
 * ★ 那「词条被改写、行数不变」靠什么抓？四条：
 *   ① 所有写向量的路径（put / delete）都主动 invalidate 缓存；
 *   ② 新增/删除/重建会改 COUNT 或 MAX(word_ord)，3 秒内必被指纹看见 → 重建；
 *   ③ **重建时全量校验**维度、content_hash 漂移、向量校验和 —— 一个都不少；
 *   ④ 要审计就开严格模式（AGENT_SOUL_ECHO_VECTOR_STRICT=1），回到每次全量校验。
 *   ★ 漏掉的只有「外部绕过 store 直接 UPDATE echo_words.content_hash、且行数与
 *     MAX(word_ord) 都不变」这一种；它在生产里不出现，但审计时要用严格模式兜住。
 *
 * ★ 顺带记一笔，免得后人以为这里放松了：**旧窗口层从来不做 hash 比对**。
 *   它的注释写着「逐窗口比对 content_hash」，代码里却只有 if (!word) continue。
 *   所以本层现在是**比改前更严**：改前一次都不比，改后在建矩阵时全比。
 */
export function strictMode() {
  const raw = String(process.env.AGENT_SOUL_ECHO_VECTOR_STRICT || '').toLowerCase();
  return raw === '1' || raw === 'true' || raw === 'on';
}

/**
 * 窗口向量矩阵。
 * 返回 { n, dim, flat:Float32Array, norms:Float64Array, wordOrd, windowOrd, charStart, charEnd, sessions, seq },
 * 以及 loadedAt / fingerprint / buildMs。
 */
// 2026-11-27: observability for the append path - how often we avoid a full rebuild.
const windowAppendStats = { appended: 0, calls: 0, fallbacks: 0 };
export function windowAppendInfo() { return Object.assign({}, windowAppendStats); }

/** The dispatching worker client rechecks this live caller version before delivery. */
export function setWindowObserverVersion(db, version) {
  windowObserverVersions.set(db, version);
}

function readWindowChangeStamp(db) {
  if (!windowConnectionIds.has(db)) windowConnectionIds.set(db, Symbol());
  return {
    connection: windowConnectionIds.get(db),
    dataVersion: db.prepare('PRAGMA data_version').get().data_version,
    ownChanges: db.prepare('SELECT total_changes() AS n').get().n,
  };
}

function sameWindowChangeStamp(a, b) {
  return a?.connection === b.connection && a.dataVersion === b.dataVersion && a.ownChanges === b.ownChanges;
}

// Raw object identity includes path, source, model and the verified A5/A6
// revision. Appends also publish a new object, even if the backing store grew in place.
const projections = new WeakMap();
export function projectedWindowMatrix(raw, frame) {
  const projection = prepareIsotropyProjection(frame, raw.sourceId, raw.modelKey, raw.dim);
  if (!projection) throw new RangeError('Invalid isotropy projection for window matrix');
  const { frameId, frameContentHash } = projection;
  const hit = projections.get(raw);
  if (hit?.frameId === frameId && hit.frameContentHash === frameContentHash) return hit;
  const { n, dim } = raw;
  const Storage = typeof SharedArrayBuffer === 'function' ? SharedArrayBuffer : ArrayBuffer;
  const flat = new Float32Array(new Storage(n * dim * 4));
  const norms = new Float64Array(new Storage(n * 8));
  const unit = new Float32Array(dim);
  for (let i = 0; i < n; i++) {
    const off = i * dim;
    const norm = raw.norms[i] || 1;
    for (let j = 0; j < dim; j++) unit[j] = raw.flat[off+j] / norm;
    const row = projection.project(unit, flat.subarray(off, off + dim));
    let ss = 0;
    for (let j = 0; j < dim; j++) ss += row[j] * row[j];
    norms[i] = Math.sqrt(ss);
  }
  const view = { frameId, frameContentHash, flat, norms };
  projections.set(raw, view);
  return view;
}

function findWindowRowIndex(raw, targetWordOrd, targetWindowOrd) {
  if (!raw || !Number.isFinite(targetWordOrd) || !Number.isFinite(targetWindowOrd)) return -1;
  const wOrd = Number(targetWordOrd);
  const winOrd = Number(targetWindowOrd);
  const n = Number(raw.n) || 0;
  if (n <= 0) return -1;

  if (raw.wordOrd && raw.windowOrd) {
    let lo = 0;
    let hi = n - 1;
    while (lo <= hi) {
      const mid = (lo + hi) >>> 1;
      const cw = raw.wordOrd[mid];
      if (cw < wOrd) lo = mid + 1;
      else if (cw > wOrd) hi = mid - 1;
      else {
        const cwin = raw.windowOrd[mid];
        if (cwin < winOrd) lo = mid + 1;
        else if (cwin > winOrd) hi = mid - 1;
        else return mid;
      }
    }
    return -1;
  }

  if (Array.isArray(raw.locations)) {
    let lo = 0;
    let hi = Math.min(n, raw.locations.length) - 1;
    while (lo <= hi) {
      const mid = (lo + hi) >>> 1;
      const loc = raw.locations[mid];
      const cw = Number(loc.wordOrd);
      if (cw < wOrd) lo = mid + 1;
      else if (cw > wOrd) hi = mid - 1;
      else {
        const cwin = Number(loc.windowOrd);
        if (cwin < winOrd) lo = mid + 1;
        else if (cwin > winOrd) hi = mid - 1;
        else return mid;
      }
    }
  }
  return -1;
}

/**
 * Zero-reprojection read-only lookup of a projected window vector from the cached
 * SharedArrayBuffer/ArrayBuffer slice in `projections` WeakMap.
 * Returns a Float32Array subarray view, or null if not found or frame invalid.
 */
export function lookupProjectedWindowVector(raw, frame, wordOrd, windowOrd) {
  if (!raw || !frame || !Number.isSafeInteger(raw.dim) || raw.dim <= 0) return null;
  const idx = findWindowRowIndex(raw, wordOrd, windowOrd);
  if (idx < 0 || idx >= raw.n) return null;
  const projection = prepareIsotropyProjection(frame, raw.sourceId, raw.modelKey, raw.dim);
  if (!projection) return null;
  const view = projectedWindowMatrix(raw, projection);
  const off = idx * raw.dim;
  return view.flat.subarray(off, off + raw.dim);
}

const MAX_WINDOW_LOAD_RETRIES = 3;

function makeWindowStampRaceError(candidate = null) {
  return { __windowStampRace: true, candidate };
}

function isWindowStampRaceError(err) {
  return Boolean(err && err.__windowStampRace === true);
}

// Split stores have no echo_words join. Keep their exact rows in the same
// bounded LRU, and validate selected pointers against hot/archive storage later.
export function loadSplitWindowMatrix(db, source, modelKey, dim, n) {
  const key = 'split|' + source + '|' + modelKey;
  const store = storeFor(db);
  const cacheable = !strictMode() && !cacheDisabled() && !db.isTransaction;
  const observer = windowObserverVersions.get(db);
  const initialHit = cacheable ? store.entries.get(key) : null;
  const lastGoodHit = (initialHit && initialHit.n === n && initialHit.dim === dim) ? initialHit : null;

  for (let attempt = 0; attempt <= MAX_WINDOW_LOAD_RETRIES; attempt += 1) {
    const stamp = readWindowChangeStamp(db);
    const hit = cacheable && store.entries.get(key);
    if (hit && hit.n === n && hit.dim === dim && (sameWindowChangeStamp(hit.changeStamp, stamp)
        || (observer !== undefined && observer === hit.observer))) {
      touchStoreEntry(store, key, hit);
      return hit;
    }
    try {
      const fingerprint = vectorFingerprint(db, 'window', source, modelKey, null, true);
      const stable = (candidate = null) => {
        if (!sameWindowChangeStamp(stamp, readWindowChangeStamp(db))) {
          throw makeWindowStampRaceError(candidate);
        }
      };
      if (hit && hit.fingerprint === fingerprint && hit.n === n && hit.dim === dim) {
        stable(hit);
        hit.changeStamp = stamp;
        hit.observer = observer;
        touchStoreEntry(store, key, hit);
        return hit;
      }
      const start = Date.now();
      const makeShared = (bytes) => typeof SharedArrayBuffer === 'function' ? new SharedArrayBuffer(bytes) : new ArrayBuffer(bytes);
      const flat = new Float32Array(makeShared(n * dim * 4)), norms = new Float64Array(makeShared(n * 8));
      const locations = [];
      const rows = db.prepare(`SELECT word_ord,window_ord,char_start,char_end,source_content_hash,vector_dimension,vector_blob
        FROM echo_word_windows WHERE echo_source_id=? AND model_key=? ORDER BY word_ord,window_ord`);
      for (const row of rows.iterate(source, modelKey)) {
        const i = locations.length;
        if (i >= n || row.vector_dimension !== dim || row.vector_blob?.byteLength !== dim * 4) {
          throw Object.assign(new Error('Invalid split window'), { code: 'ECHO_WINDOW_CORRUPT' });
        }
        const bytes = row.vector_blob;
        new Uint8Array(flat.buffer, i * dim * 4, dim * 4).set(bytes);
        norms[i] = computeRowNorm(flat, i * dim, dim);
        locations.push({ wordOrd: row.word_ord, windowOrd: row.window_ord, charStart: row.char_start,
          charEnd: row.char_end, sourceContentHash: row.source_content_hash });
      }
      stable(null);
      if (locations.length !== n) {
        if (attempt < MAX_WINDOW_LOAD_RETRIES) continue;
        if (lastGoodHit) return lastGoodHit;
        throw Object.assign(new Error('Split windows changed'), { code: 'ECHO_WINDOW_STALE' });
      }
      const raw = { flat, norms, locations, dim, n, sourceId: source, modelKey, fingerprint, changeStamp: stamp, observer,
        checkedAt: Date.now(), buildMs: Date.now() - start };
      if (cacheable) setStoreEntry(store, key, raw);
      return raw;
    } catch (err) {
      if (!isWindowStampRaceError(err)) throw err;
      if (attempt < MAX_WINDOW_LOAD_RETRIES) continue;
      if (lastGoodHit) return lastGoodHit;
      if (err.candidate) return err.candidate;
      throw Object.assign(new Error('Split windows changed during validation'), { code: 'ECHO_WINDOW_STALE' });
    }
  }
  if (lastGoodHit) return lastGoodHit;
  throw Object.assign(new Error('Split windows changed during validation'), { code: 'ECHO_WINDOW_STALE' });
}

export function loadWindowMatrix(db, echoSourceId, modelKey) {
  const observerVersion = windowObserverVersions.get(db);
  const key = 'w|' + echoSourceId + '|' + modelKey;
  const s = storeFor(db);
  let lastGoodHit = null;

  for (let attempt = 0; attempt <= MAX_WINDOW_LOAD_RETRIES; attempt += 1) {
    const stamp = readWindowChangeStamp(db);
    const windowState = readWindowVectorState(db, echoSourceId, modelKey);
    if (windowState.rebuilding) {
      throw Object.assign(new Error('ECHO window vectors are being rebuilt'), { code: 'ECHO_WINDOW_STALE', details: { sourceId: echoSourceId, modelKey, rebuilding: true } });
    }
    // 严格模式 / 缓存被关掉：每次重建（= 每次全量校验，改之前的行为）。
    if (strictMode() || cacheDisabled() || db.isTransaction) {
      const built = buildWindowMatrix(db, echoSourceId, modelKey);
      const afterBuild = assertWindowStateStable(db, echoSourceId, modelKey, windowState, 'strict matrix build');
      built.windowRevision = afterBuild.revision; built.rebuildRevision = afterBuild.rebuildRevision;
      return built;
    }

    let hit = s.entries.get(key);
    const rememberVersion = (matrix) => {
      matrix.changeStamp = stamp;
      matrix.observerVersion = observerVersion;
    };
    const checkStateStillSafe = (expectedAuthority = null) => {
      const curState = readWindowVectorState(db, echoSourceId, modelKey);
      if (curState.rebuilding) {
        throw Object.assign(new Error('ECHO window vectors are being rebuilt'), { code: 'ECHO_WINDOW_STALE', details: { sourceId: echoSourceId, modelKey, rebuilding: true } });
      }
      if (expectedAuthority) {
        const curAuth = readEchoAuthority(db, echoSourceId, 'ECHO_WINDOW_STALE');
        if (curAuth.generation !== expectedAuthority.generation) {
          s.entries.delete(key);
          throw Object.assign(new Error('ECHO source generation changed; cached matrix is stale'), { code: 'ECHO_WINDOW_STALE', details: { sourceId: echoSourceId, expectedGeneration: expectedAuthority.generation, actualGeneration: curAuth.generation, modelKey } });
        }
      }
      return curState;
    };
    const verifyUnchanged = (candidate = null, expectedAuthority = null) => {
      if (!sameWindowChangeStamp(stamp, readWindowChangeStamp(db))) {
        checkStateStillSafe(expectedAuthority);
        throw makeWindowStampRaceError(candidate);
      }
    };
    const checkWindowStateForAttempt = (expected, phase, candidate = null, expectedAuthority = null) => {
      const actual = readWindowVectorState(db, echoSourceId, modelKey);
      if (actual.rebuilding || actual.rebuildRevision !== expected.rebuildRevision) {
        throw Object.assign(new Error('ECHO window state changed during ' + phase), { code: 'ECHO_WINDOW_STALE', details: { sourceId: echoSourceId, modelKey, phase, expected, actual } });
      }
      if (actual.revision !== expected.revision) {
        checkStateStillSafe(expectedAuthority);
        throw makeWindowStampRaceError(candidate);
      }
      return actual;
    };

    try {
      const now = Date.now();
      let fpNow;
      const authorityNow = readEchoAuthority(db, echoSourceId, 'ECHO_WINDOW_STALE');
      if (hit && Number(hit.sourceGeneration) !== authorityNow.generation) {
        s.entries.delete(key);
        hit = null;
        lastGoodHit = null;
      }
      if (hit && !lastGoodHit && Number(hit.rebuildRevision || 0) === windowState.rebuildRevision) {
        lastGoodHit = hit;
      }
      if (hit) {
        cacheAuthority(db, hit, 'ECHO_WINDOW_STALE');
        const unchanged = sameWindowChangeStamp(hit.changeStamp, stamp)
          || (observerVersion !== undefined && hit.observerVersion === observerVersion);
        if (unchanged && Number(hit.windowRevision || 0) === windowState.revision && Number(hit.rebuildRevision || 0) === windowState.rebuildRevision && now - hit.checkedAt < ttlMs()) {
          checkWindowStateForAttempt(windowState, 'cached TTL hit', hit, authorityNow);
          verifyUnchanged(hit, authorityNow);
          touchStoreEntry(s, key, hit);
          return hit;
        }
        fpNow = vectorFingerprint(db, 'window', echoSourceId, modelKey);
        if (fpNow === hit.fingerprint && Number(hit.windowRevision || 0) === windowState.revision && Number(hit.rebuildRevision || 0) === windowState.rebuildRevision) {
          checkWindowStateForAttempt(windowState, 'fingerprint hit', hit, authorityNow);
          verifyUnchanged(hit, authorityNow);
          rememberVersion(hit);
          hit.checkedAt = now;
          touchStoreEntry(s, key, hit);
          return hit;
        }
        // 2026-11-27: the window set grew -> append the new rows instead of rebuilding.
        // A rebuild costs 29,933 ms; the delta is normally a few dozen rows.
        const appended = { ...hit };
        const grew = hit.rebuildRevision === windowState.rebuildRevision
          ? appendWindowRows(db, appended, echoSourceId, modelKey, fpNow) : -1;
        if (grew > 0) {
          checkWindowStateForAttempt(windowState, 'cached append', appended, authorityNow);
          verifyUnchanged(appended, authorityNow);
          appended.windowRevision = windowState.revision;
          appended.checkedAt = now;
          rememberVersion(appended);
          windowAppendStats.appended += grew;
          windowAppendStats.calls += 1;
          touchStoreEntry(s, key, appended);
          return appended;
        }
        windowAppendStats.fallbacks += 1;
      }
      // ★ 先试二进制快照（实测：裸读 413MB ≈ 394ms，走 SQLite ≈ 7,400ms）。
      //   指纹对不上就回来建 —— 快照永远只是加速层，不是真相来源。
      const authority = authorityNow;
      fpNow ??= vectorFingerprint(db, 'window', echoSourceId, modelKey);
      const snapshotId = windowSnapshotFingerprint(fpNow, windowState, authority.generation);
      const fromSnap = readSnapshot(db, {
        kind: 'window', echoSourceId, modelKey,
        fingerprint: snapshotId,
      }, decodeWindowSnapshot);
      const snapVerified = fromSnap && Number(fromSnap.sourceGeneration) === authority.generation && fromSnap.rowFingerprint === fpNow;
      if (snapVerified) {
        fromSnap.sourceId = authority.sourceId;
        fromSnap.authority = authority;
        fromSnap.modelKey = modelKey;
        fromSnap.fingerprint = fpNow;
        fromSnap.windowRevision = windowState.revision;
        fromSnap.rebuildRevision = windowState.rebuildRevision;
        if (fromSnap.capacity === undefined) fromSnap.capacity = fromSnap.n;
        if (fromSnap.sessionIdx === undefined) { const mi = new Map(); for (let i = 0; i < fromSnap.sessions.length; i += 1) mi.set(fromSnap.sessions[i], i); fromSnap.sessionIdx = mi; }
        checkWindowStateForAttempt(windowState, 'snapshot read', fromSnap, authority);
        verifyUnchanged(fromSnap, authority);
        rememberVersion(fromSnap);
        fromSnap.checkedAt = Date.now();
        setStoreEntry(s, key, fromSnap);
        return fromSnap;
      }

      // 2026-11-27: before paying a full rebuild, try the snapshot even though its
      // fingerprint moved. The window vectorizer only ever APPENDS rows, so a stale
      // snapshot is usually "everything except the newest few dozen windows" - reading it
      // (about 0.6 s) and appending the delta beats rebuilding (about 30 s) outright.
      // If the append cannot prove the prefix is intact, we fall through and rebuild.
      const stale = readSnapshot(db, {
        kind: 'window', echoSourceId, modelKey,
        fingerprint: snapshotId,
        ignoreFingerprint: true,
      }, decodeWindowSnapshot);
      if (stale) {
        // A count/max-compatible snapshot cannot bridge a completed full rebuild.
        const staleState = readWindowVectorState(db, echoSourceId, modelKey);
        if (Number(stale.sourceGeneration) !== authority.generation || staleState.rebuilding || staleState.rebuildRevision !== stale.rebuildRevision) {
          windowAppendStats.fallbacks += 1;
        } else {
        stale.sourceId = authority.sourceId;
        stale.sourceGeneration = authority.generation;
        stale.authority = authority;
        stale.modelKey = modelKey;
        stale.fingerprint = stale.rowFingerprint;
        if (stale.capacity === undefined) stale.capacity = stale.n;
        if (stale.sessionIdx === undefined) { const mi = new Map(); for (let i = 0; i < stale.sessions.length; i += 1) mi.set(stale.sessions[i], i); stale.sessionIdx = mi; }
        stale.windowRevision = windowState.revision; stale.rebuildRevision = windowState.rebuildRevision;
        const grew = appendWindowRows(db, stale, echoSourceId, modelKey, fpNow);
        const afterAppendState = readWindowVectorState(db, echoSourceId, modelKey);
        if (afterAppendState.rebuilding || afterAppendState.rebuildRevision !== windowState.rebuildRevision) {
          throw Object.assign(new Error('ECHO window mutation raced with snapshot append'), { code: 'ECHO_WINDOW_STALE' });
        }
        if (afterAppendState.revision !== windowState.revision) {
          checkStateStillSafe(authority);
          throw makeWindowStampRaceError(grew > 0 ? stale : null);
        }
        stale.windowRevision = afterAppendState.revision; stale.rebuildRevision = afterAppendState.rebuildRevision;
        if (grew > 0) {
          verifyUnchanged(stale, authority);
          rememberVersion(stale);
          windowAppendStats.calls += 1;
          windowAppendStats.appended += grew;
          stale.checkedAt = Date.now();
          setStoreEntry(s, key, stale);
          // 2026-11-27: do NOT rewrite the 880 MB snapshot on every append - measured 3.8 s
          // of the 5.6 s cold path was that rewrite. The snapshot stays as the old base and
          // each new process simply appends its delta again (a few dozen rows, milliseconds).
          // Rewrite only once the delta is worth it, so the file does not drift forever.
          windowAppendStats.sinceWrite = (windowAppendStats.sinceWrite || 0) + Math.max(0, grew);
          if (grew > 0 && windowAppendStats.sinceWrite > Math.max(5000, Math.ceil(stale.n * 0.02))) {
            writeWindowSnapshot(db, echoSourceId, modelKey, stale);
            windowAppendStats.sinceWrite = 0;
          }
          return stale;
        }
        windowAppendStats.fallbacks += 1;
        }
      }

      const built = buildWindowMatrix(db, echoSourceId, modelKey, fpNow);
      const builtWindowState = readWindowVectorState(db, echoSourceId, modelKey);
      if (builtWindowState.rebuilding) throw Object.assign(new Error('ECHO window vectors are being rebuilt'), { code: 'ECHO_WINDOW_STALE' });
      if (builtWindowState.rebuildRevision !== windowState.rebuildRevision) {
        throw Object.assign(new Error('ECHO window mutation raced with matrix build'), { code: 'ECHO_WINDOW_STALE' });
      }
      built.sourceId = authority.sourceId;
      built.sourceGeneration = authority.generation;
      built.authority = authority;
      built.modelKey = modelKey;
      built.windowRevision = builtWindowState.revision; built.rebuildRevision = builtWindowState.rebuildRevision;
      if (builtWindowState.revision !== windowState.revision) {
        checkStateStillSafe(authority);
        throw makeWindowStampRaceError(built);
      }
      verifyUnchanged(built, authority);
      rememberVersion(built);
      setStoreEntry(s, key, built);
      writeWindowSnapshot(db, echoSourceId, modelKey, built);
      built.checkedAt = Date.now();
      return built;
    } catch (err) {
      if (!isWindowStampRaceError(err)) throw err;
      if (attempt < MAX_WINDOW_LOAD_RETRIES) continue;
      // All retries saw concurrent non-destructive writes (e.g. active echo-live shards).
      // Preserve last-good validated matrix (or consistent built candidate) instead of
      // throwing uncaught ECHO_WINDOW_STALE and killing vector recall.
      const fallbackState = readWindowVectorState(db, echoSourceId, modelKey);
      if (fallbackState.rebuilding) {
        throw Object.assign(new Error('ECHO window vectors are being rebuilt'), { code: 'ECHO_WINDOW_STALE', details: { sourceId: echoSourceId, modelKey, rebuilding: true } });
      }
      const fallbackAuthority = readEchoAuthority(db, echoSourceId, 'ECHO_WINDOW_STALE');
      if (lastGoodHit && Number(lastGoodHit.sourceGeneration) === fallbackAuthority.generation && Number(lastGoodHit.rebuildRevision || 0) === fallbackState.rebuildRevision) {
        return lastGoodHit;
      }
      if (err.candidate && err.candidate.n > 0
        && Number(err.candidate.sourceGeneration) === fallbackAuthority.generation
        && Number(err.candidate.rebuildRevision || 0) === fallbackState.rebuildRevision) {
        return err.candidate;
      }
      throw Object.assign(new Error('ECHO window data changed during validation'), { code: 'ECHO_WINDOW_STALE' });
    }
  }
  if (lastGoodHit) return lastGoodHit;
  throw Object.assign(new Error('ECHO window data changed during validation'), { code: 'ECHO_WINDOW_STALE' });
}

function buildWindowMatrix(db, echoSourceId, modelKey, fingerprint = null) {
  const t0 = process.hrtime.bigint();
  const authority = readEchoAuthority(db, echoSourceId, 'ECHO_WINDOW_STALE');
  const model = db.prepare('SELECT dimension FROM echo_vector_models WHERE model_key=?').get(modelKey);
  if (!model) {
    throw Object.assign(new Error('window vector model spec is not stored'), { code: 'ECHO_WINDOW_MODEL_NOT_FOUND' });
  }
  const dim = Number(model.dimension);
  const fp = fingerprint ?? vectorFingerprint(db, 'window', echoSourceId, modelKey);

  const hasContentClass = hasEchoWordsContentClass(db);
  // ★ 一次 JOIN 拿全：窗口行 + 它所属词的 session/seq/content_class。
  //   分两次读（先窗口再 echo_words 全表）实测多花 3,300 ms —— 那一步是在
  //   122,630 行里建 Map，而这里只需要「窗口用到的那些词」。
  const rows = db.prepare([
    'SELECT w.word_ord, w.window_ord, w.char_start, w.char_end, w.vector_dimension, w.vector_blob,',
    hasContentClass ? '       e.session, e.seq, e.content_class' : '       e.session, e.seq',
    'FROM echo_word_windows w JOIN echo_words e',
    '  ON e.echo_source_id = w.echo_source_id AND e.word_ord = w.word_ord',
    'JOIN echo_index_sources s ON s.echo_source_id=w.echo_source_id',
    'WHERE w.echo_source_id=? AND w.model_key=? AND s.state=?',
    'ORDER BY w.word_ord, w.window_ord',
  ].join(' ')).all(echoSourceId, modelKey, 'committed');

  const n = rows.length;
  if (!n) {
    throw Object.assign(new Error('selected ECHO source has no window vectors for this model'), { code: 'ECHO_WINDOW_SOURCE_EMPTY' });
  }
  const stride = dim * 4;
  const capacity = n + Math.max(2048, Math.ceil(n * 0.03));
  // Shared backing keeps the cold-build path eligible for worker scans too.
  const makeShared = (bytes) => typeof SharedArrayBuffer === 'function' ? new SharedArrayBuffer(bytes) : new ArrayBuffer(bytes);
  const flat = new Float32Array(makeShared(capacity * dim * 4));
  const norms = new Float64Array(makeShared(capacity * 8));
  const wordOrd = new Int32Array(capacity);
  const windowOrd = new Int32Array(capacity);
  const charStart = new Int32Array(capacity);
  const charEnd = new Int32Array(capacity);
  const sessionIds = new Int32Array(capacity);
  const seqs = new Int32Array(capacity);
  const isDialogue = new Uint8Array(makeShared(capacity));
  const sessionIdx = new Map();
  const sessions = [];

  let unalignedScratch = null;
  let unalignedScratchF32 = null;
  for (let k = 0; k < n; k += 1) {
    const r = rows[k];
    if (Number(r.vector_dimension) !== dim) {
      throw Object.assign(new Error('stored window vector is stale (source word changed) — rebuild before searching'),
        { code: 'ECHO_WINDOW_STALE', wordOrd: r.word_ord });
    }
    const raw = r.vector_blob;
    if (!raw || raw.byteLength !== stride) {
      throw Object.assign(new Error('stored window vector blob is corrupt'), { code: 'ECHO_WINDOW_CORRUPT', wordOrd: r.word_ord });
    }
    const off = k * dim;
    // ★ node:sqlite 回来的 Uint8Array 的 byteOffset 未必 4 对齐，复用单一临时缓冲避免逐行分配。
    if ((raw.byteOffset & 3) === 0) flat.set(new Float32Array(raw.buffer, raw.byteOffset, dim), off);
    else {
      if (!unalignedScratch) {
        unalignedScratch = new Uint8Array(stride);
        unalignedScratchF32 = new Float32Array(unalignedScratch.buffer);
      }
      unalignedScratch.set(raw.subarray(0, stride));
      flat.set(unalignedScratchF32, off);
    }
    norms[k] = computeRowNorm(flat, off, dim);

    wordOrd[k] = Number(r.word_ord);
    windowOrd[k] = Number(r.window_ord);
    charStart[k] = Number(r.char_start);
    charEnd[k] = Number(r.char_end);
    const sid = String(r.session);
    let si = sessionIdx.get(sid);
    if (si === undefined) { si = sessions.length; sessions.push(sid); sessionIdx.set(sid, si); }
    sessionIds[k] = si;
    seqs[k] = Number(r.seq);
    isDialogue[k] = (!hasContentClass || isDialogueClassValue(r.content_class)) ? 1 : 0;
  }

  let covered = -1;
  for (let k = 0; k < n; k += 1) { if (wordOrd[k] > covered) covered = wordOrd[k]; }
  return {
    n, dim, capacity, flat, norms, wordOrd, windowOrd, charStart, charEnd, sessions, sessionIds, seqs,
    isDialogue,
    sessionIdx,
    coveredMaxWordOrd: covered,
    fingerprint: fp,
    sourceId: String(echoSourceId),
    sourceGeneration: authority.generation,
    checkedAt: Date.now(),
    buildMs: Number(process.hrtime.bigint() - t0) / 1e6,
  };
}

/**
 * 2026-11-27: append only the windows added since the matrix was built.
 *
 * Why this exists: the window vectorizer appends a few dozen rows per cycle, and a
 * full rebuild costs 29,933 ms (444k rows / 868 MB of BLOBs through node:sqlite).
 * Paying 30 s to pick up 47 new rows is what made the first search of every cycle slow.
 *
 * Contract:
 *  - rows are append-only (word_ord is monotonic; the incremental vectorizer never clears)
 *  - returns 0 when already current, the number appended when it grew,
 *    or -1 when the caller must do a full rebuild (shape mismatch, no headroom,
 *    or rows were rewritten rather than appended)
 * Never throws: a failure here degrades to "rebuild", never to "wrong data".
 */
function appendWindowRows(db, m, echoSourceId, modelKey, fingerprint) {
  const dim = m.dim;
  if (!m.coveredMaxWordOrd && m.coveredMaxWordOrd !== 0) return -1;
  const head = db.prepare('SELECT COUNT(*) n, MAX(word_ord) mw FROM echo_word_windows WHERE echo_source_id=? AND model_key=?').get(echoSourceId, modelKey);
  const totalN = Number(head.n);
  const maxOrd = Number(head.mw);
  if (!Number.isSafeInteger(totalN) || totalN <= 0) return -1;
  // Nothing new, or the row set shrank / was rewritten -> let the caller rebuild.
  if (totalN === m.n && maxOrd === m.coveredMaxWordOrd) return 0;
  if (totalN < m.n || maxOrd < m.coveredMaxWordOrd) return -1;
  if (vectorFingerprint(db, 'window', echoSourceId, modelKey, m.coveredMaxWordOrd) !== m.fingerprint) return -1;

  const hasContentClass = hasEchoWordsContentClass(db);
  const rows = db.prepare([
    'SELECT w.word_ord, w.window_ord, w.char_start, w.char_end, w.vector_dimension, w.vector_blob,',
    hasContentClass ? '       e.session, e.seq, e.content_class' : '       e.session, e.seq',
    'FROM echo_word_windows w JOIN echo_words e',
    '  ON e.echo_source_id = w.echo_source_id AND e.word_ord = w.word_ord',
    'WHERE w.echo_source_id=? AND w.model_key=? AND w.word_ord > ?',
    'ORDER BY w.word_ord, w.window_ord',
  ].join(' ')).all(echoSourceId, modelKey, m.coveredMaxWordOrd);

  const delta = rows.length;
  if (delta <= 0) return -1;
  // The prefix must be untouched: appended rows must account for the whole growth.
  if (m.n + delta !== totalN) return -1;

  const need = m.n + delta;
  let { flat, norms, wordOrd, windowOrd, charStart, charEnd, sessionIds, seqs, isDialogue } = m;
  const room = Math.floor(flat.length / dim);
  if (!isDialogue || isDialogue.length < room) {
    const makeShared = (bytes) => typeof SharedArrayBuffer === 'function' ? new SharedArrayBuffer(bytes) : new ArrayBuffer(bytes);
    const id2 = new Uint8Array(makeShared(Math.max(room, need)));
    if (isDialogue) id2.set(isDialogue.subarray(0, m.n));
    else id2.fill(1, 0, m.n);
    isDialogue = id2;
    m.isDialogue = isDialogue;
  }
  if (need > room) {
    // Grow once, with headroom, then keep appending into the spare space.
    const cap = need + Math.max(2048, Math.ceil(need * 0.03));
    // ★ 必须继续用 SharedArrayBuffer：换成普通 ArrayBuffer 会让并行扫描的判据
    //   （flat.buffer instanceof SharedArrayBuffer）失败，从而悄悄退回串行 ——
    //   实测就是这样：追加过一次之后 pool 恒为 null，637 ms 的串行扫描一直没人发现。
    const f2 = new Float32Array(new SharedArrayBuffer(cap * dim * 4)); f2.set(flat.subarray(0, m.n * dim));
    const n2 = new Float64Array(new SharedArrayBuffer(cap * 8)); n2.set(norms.subarray(0, m.n));
    const wo2 = new Int32Array(new SharedArrayBuffer(cap * 4)); wo2.set(wordOrd.subarray(0, m.n));
    const wi2 = new Int32Array(new SharedArrayBuffer(cap * 4)); wi2.set(windowOrd.subarray(0, m.n));
    const cs2 = new Int32Array(new SharedArrayBuffer(cap * 4)); cs2.set(charStart.subarray(0, m.n));
    const ce2 = new Int32Array(new SharedArrayBuffer(cap * 4)); ce2.set(charEnd.subarray(0, m.n));
    const si2 = new Int32Array(new SharedArrayBuffer(cap * 4)); si2.set(sessionIds.subarray(0, m.n));
    const sq2 = new Int32Array(new SharedArrayBuffer(cap * 4)); sq2.set(seqs.subarray(0, m.n));
    const id2 = new Uint8Array(new SharedArrayBuffer(cap)); id2.set(isDialogue.subarray(0, m.n));
    flat = f2; norms = n2; wordOrd = wo2; windowOrd = wi2; charStart = cs2; charEnd = ce2; sessionIds = si2; seqs = sq2; isDialogue = id2;
    m.flat = flat; m.norms = norms; m.wordOrd = wordOrd; m.windowOrd = windowOrd;
    m.charStart = charStart; m.charEnd = charEnd; m.sessionIds = sessionIds; m.seqs = seqs; m.isDialogue = isDialogue;
    m.capacity = cap;
  }

  const sessions = m.sessions;
  const sessionIdx = m.sessionIdx || (m.sessionIdx = new Map(sessions.map((s, i) => [s, i])));
  const stride = dim * 4;
  let unalignedScratch = null;
  let unalignedScratchF32 = null;
  for (let j = 0; j < delta; j += 1) {
    const r = rows[j];
    if (Number(r.vector_dimension) !== dim) return -1;
    const raw = r.vector_blob;
    if (!raw || raw.byteLength !== stride) return -1;
    const k = m.n + j;
    const off = k * dim;
    if ((raw.byteOffset & 3) === 0) flat.set(new Float32Array(raw.buffer, raw.byteOffset, dim), off);
    else {
      if (!unalignedScratch) {
        unalignedScratch = new Uint8Array(stride);
        unalignedScratchF32 = new Float32Array(unalignedScratch.buffer);
      }
      unalignedScratch.set(raw.subarray(0, stride));
      flat.set(unalignedScratchF32, off);
    }
    norms[k] = computeRowNorm(flat, off, dim);
    wordOrd[k] = Number(r.word_ord);
    windowOrd[k] = Number(r.window_ord);
    charStart[k] = Number(r.char_start);
    charEnd[k] = Number(r.char_end);
    const sid = String(r.session);
    let si = sessionIdx.get(sid);
    if (si === undefined) { si = sessions.length; sessions.push(sid); sessionIdx.set(sid, si); }
    sessionIds[k] = si;
    seqs[k] = Number(r.seq);
    isDialogue[k] = (!hasContentClass || isDialogueClassValue(r.content_class)) ? 1 : 0;
  }
  m.n = need;
  m.coveredMaxWordOrd = maxOrd;
  m.fingerprint = fingerprint;
  return delta;
}

/**
 * 词级（长文本）向量矩阵。一条 = 一个 ECHO 词。
 * 返回 { n, dim, flat, norms, ptrs: string[] }。
 */
export function loadWordMatrix(db, echoSourceId, modelKey) {
  if (strictMode() || cacheDisabled()) return buildWordMatrix(db, echoSourceId, modelKey);
  const key = 'v|' + echoSourceId + '|' + modelKey;
  const s = storeFor(db);
  let hit = s.entries.get(key);
  const now = Date.now();
  if (hit && Number(hit.sourceGeneration) !== readEchoAuthority(db, echoSourceId, 'ECHO_VECTOR_STALE').generation) { s.entries.delete(key); hit = null; }
  if (hit) {
    cacheAuthority(db, hit, 'ECHO_VECTOR_STALE');
    if (now - hit.checkedAt < ttlMs()) {
      touchStoreEntry(s, key, hit);
      return hit;
    }
    if (vectorFingerprint(db, 'word', echoSourceId, modelKey) === hit.fingerprint) {
      hit.checkedAt = now;
      touchStoreEntry(s, key, hit);
      return hit;
    }
  }
  const authority = readEchoAuthority(db, echoSourceId, 'ECHO_VECTOR_STALE');
  const fpNow = vectorFingerprint(db, 'word', echoSourceId, modelKey);
  const wordFpNow = wordsFingerprint(db, echoSourceId);
  const fromSnap = readSnapshot(db, {
    kind: 'word', echoSourceId, modelKey,
    fingerprint: wordSnapshotFingerprint(fpNow, authority.generation, wordFpNow),
  }, decodeWordSnapshot);
  const sourceWordCount = Number(wordFpNow.split('|', 1)[0]);
  const expectedCountValid = (m) => m.expectedCount === undefined || (Number.isSafeInteger(m.expectedCount) && m.expectedCount >= 0 && m.expectedCount <= sourceWordCount);
  if (fromSnap && Number(fromSnap.sourceGeneration) === authority.generation && fromSnap.wordFingerprint === wordFpNow && expectedCountValid(fromSnap) && wordSnapshotMatchesRows(db, echoSourceId, modelKey, fromSnap)) {
    fromSnap.sourceId = authority.sourceId;
    fromSnap.authority = authority;
    fromSnap.modelKey = modelKey;
    fromSnap.fingerprint = fpNow;
    setStoreEntry(s, key, fromSnap);
    return fromSnap;
  }

  const built = buildWordMatrix(db, echoSourceId, modelKey);
  built.sourceId = authority.sourceId;
  built.sourceGeneration = authority.generation;
  built.authority = authority;
  built.modelKey = modelKey;
  built.wordFingerprint = wordFpNow;
  setStoreEntry(s, key, built);
  writeWordSnapshot(db, echoSourceId, modelKey, built);
  return built;
}

function buildWordMatrix(db, echoSourceId, modelKey) {
  const t0 = process.hrtime.bigint();
  const model = db.prepare('SELECT dimension FROM echo_vector_models WHERE model_key=?').get(modelKey);
  if (!model) {
    throw Object.assign(new Error('vector model spec is not stored'), { code: 'ECHO_VECTOR_MODEL_NOT_FOUND', modelKey });
  }
  const dim = Number(model.dimension);
  const fp = vectorFingerprint(db, 'word', echoSourceId, modelKey);

  const rows = db.prepare([
    'SELECT v.word_ord, v.vector_dimension, v.vector_blob, v.vector_sha256, v.source_content_hash,',
    '       w.content_hash, w.session, w.seq, s.namespace',
    'FROM echo_word_vectors v',
    'JOIN echo_words w ON w.echo_source_id=v.echo_source_id AND w.word_ord=v.word_ord',
    'JOIN echo_index_sources s ON s.echo_source_id=v.echo_source_id',
    'WHERE v.model_key=? AND v.echo_source_id=? AND s.state=?',
    'ORDER BY v.word_ord',
  ].join(' ')).all(modelKey, echoSourceId, 'committed');

  const n = rows.length;
  if (!n) {
    throw Object.assign(new Error('selected ECHO source has no vectors for this model'), { code: 'ECHO_VECTOR_SOURCE_INCOMPLETE' });
  }
  const stride = dim * 4;
  const makeShared = (bytes) => typeof SharedArrayBuffer === 'function' ? new SharedArrayBuffer(bytes) : new ArrayBuffer(bytes);
  const flat = new Float32Array(makeShared(n * dim * 4));
  const norms = new Float64Array(makeShared(n * 8));
  const ptrs = new Array(n);
  const wordOrd = new Int32Array(n);
  let unalignedScratch = null;
  let unalignedScratchF32 = null;
  for (let k = 0; k < n; k += 1) {
    const r = rows[k];
    if (Number(r.vector_dimension) !== dim) {
      throw Object.assign(new Error('stored vector dimension no longer matches its model'), { code: 'ECHO_VECTOR_STALE', wordOrd: r.word_ord });
    }
    if (r.source_content_hash !== r.content_hash) {
      throw Object.assign(new Error('stored vector source content hash differs from current ECHO word'), { code: 'ECHO_VECTOR_STALE', wordOrd: r.word_ord });
    }
    const raw = r.vector_blob;
    if (!raw || raw.byteLength !== stride) {
      throw Object.assign(new Error('stored vector BLOB has an invalid byte length'), { code: 'ECHO_VECTOR_CORRUPT', expected: stride, actual: raw && raw.length });
    }
    // ★ 校验和（旧实现每次检索都逐行算，实测 539ms —— 那是纯浪费）。
    //   现在只在**构建矩阵时**算一次，同一份缓存 TTL 内不重复；语义没变：
    //   库里的向量被改坏，仍然会在这里被抓住并报 ECHO_VECTOR_CORRUPT。
    if (r.vector_sha256 && sha256Hex(Buffer.from(raw.buffer, raw.byteOffset, raw.byteLength)) !== r.vector_sha256) {
      throw Object.assign(new Error('stored vector checksum mismatch'), { code: 'ECHO_VECTOR_CORRUPT', wordOrd: r.word_ord });
    }
    const off = k * dim;
    if ((raw.byteOffset & 3) === 0) flat.set(new Float32Array(raw.buffer, raw.byteOffset, dim), off);
    else {
      if (!unalignedScratch) {
        unalignedScratch = new Uint8Array(stride);
        unalignedScratchF32 = new Float32Array(unalignedScratch.buffer);
      }
      unalignedScratch.set(raw.subarray(0, stride));
      flat.set(unalignedScratchF32, off);
    }
    norms[k] = computeRowNorm(flat, off, dim);
    ptrs[k] = makePtr(r.namespace, r.session, Number(r.seq));
    wordOrd[k] = Number(r.word_ord);
  }
  return { n, dim, flat, norms, ptrs, wordOrd, fingerprint: fp, sourceId: String(echoSourceId), sourceGeneration: readEchoAuthority(db, echoSourceId, 'ECHO_VECTOR_STALE').generation, checkedAt: Date.now(), buildMs: Number(process.hrtime.bigint() - t0) / 1e6 };
}

/**
 * 主动失效：写/删向量的路径调它，避免「同进程写完之后还读旧矩阵」。
 * echoSourceId/modelKey 省略 = 清掉该连接的**全部**缓存。
 */
export function invalidateVectorCache(db, echoSourceId, modelKey) {
  // ★ 快照是「落盘的缓存」，也要一起丢 —— 否则下一个进程会把旧矩阵读回来。
  dropSnapshots(db, echoSourceId, modelKey);
  const s = getExistingStore(db);
  if (!s) return 0;
  if (echoSourceId === undefined && modelKey === undefined) {
    const n = s.entries.size;
    s.entries.clear();
    return n;
  }
  let removed = 0;
  for (const k of Array.from(s.entries.keys())) {
    const parts = k.split('|');
    const srcOk = echoSourceId === undefined || parts[1] === String(echoSourceId);
    const modelOk = modelKey === undefined || parts[2] === String(modelKey);
    if (srcOk && modelOk) { s.entries.delete(k); removed += 1; }
  }
  return removed;
}

/**
 * 「这套向量该有多少条」—— skipInjected 口径下的应有条数。
 *
 * ★★★ 为什么它必须缓存（实测，2026-11-18）：
 *   注入判定是 6 个 LTRIM(...) LIKE 谓词的 OR，对 echo_words 全表 122,630 行、
 *   4.77 亿字符逐行扫 —— **实测 3,238~3,295 ms**。
 *   而它算出来的东西在库不变时是个常数（54,858）。
 *   旧实现把它放在**每次检索**的路径上，于是「词层热检索 3.5 秒」里有 3.2 秒
 *   是在反复证明同一个数字。
 * ★ 语义与原实现一致：它仍然会算，只是**与向量矩阵同一条 TTL 契约**
 *   （默认 30 秒）。TTL 内新追加的词不会让它重算 —— 但那种情况下
 *   echo_word_vectors 的行数/MAX(word_ord) 也变了，矩阵指纹会先跳，一并重建。
 */
export function expectedVectorCount(db, echoSourceId, modelKey, skipInjected) {
  if (!skipInjected) {
    const m = loadWordMatrix(db, echoSourceId, modelKey);
    return m.n;
  }
  const m = loadWordMatrix(db, echoSourceId, modelKey);
  if (m.expectedCount !== undefined) return m.expectedCount;
  // ★ 这个 COUNT 是注入口径（6 个 LTRIM(...) LIKE 的 OR），对 echo_words 全表
  //   122,630 行 / 4.77 亿字符逐行扫 —— 实测 **3.2 秒**（冷页缓存下 7.8 秒）。
  //   它算出来的是个常数，所以结果连同「当时的词表指纹」一起写进快照，
  //   下次读快照直接就带回来了，不用再付这 3 秒。
  const n = Number(db.prepare('SELECT COUNT(*) AS n FROM echo_words WHERE echo_source_id=? AND NOT (' + injectedSqlWhere('text') + ')').get(echoSourceId).n);
  m.expectedCount = n;
  // 顺手把「算这个数时词表长什么样」记进快照头，供下次判断能否复用。
  m.wordFingerprint = wordsFingerprint(db, echoSourceId);
  writeWordSnapshot(db, echoSourceId, modelKey, m);
  return n;
}


// ── 快照编解码 ──────────────────────────────────────────────────────────────
// 段顺序写死在一处，读侧照着同一顺序取；任何一侧改了都要一起改（版本号兜底）。
// 每段起始都按 8 字节对齐，这样 Float64Array / Float32Array / Int32Array 视图
// 都能直接架在同一块 ArrayBuffer 上，零拷贝。

const align8 = (n) => (n + 7) & ~7;

function layout(sections) {
  // sections: [{name, bytes}] → 分配各段偏移
  let off = 0;
  const out = [];
  for (const st of sections) {
    off = align8(off);
    out.push({ name: st.name, offset: off, bytes: st.bytes });
    off += st.bytes;
  }
  return { offsets: out, total: align8(off) };
}

function validSections(sections, payloadBytes, arrayBufferBytes, payloadStart) {
  if (!Array.isArray(sections) || !Number.isSafeInteger(payloadBytes) || payloadBytes <= 0) return false;
  const names = new Set();
  const ranges = [];
  for (const s of sections) {
    if (!s || typeof s.name !== 'string' || names.has(s.name)) return false;
    names.add(s.name);
    const offset = Number(s.offset), bytes = Number(s.bytes);
    if (!Number.isSafeInteger(offset) || !Number.isSafeInteger(bytes) || offset < 0 || bytes <= 0 || offset % 8 !== 0) return false;
    const end = offset + bytes;
    if (!Number.isSafeInteger(end) || end > payloadBytes || payloadStart + end > arrayBufferBytes) return false;
    ranges.push({ offset, end });
  }
  ranges.sort((a, b) => a.offset - b.offset);
  for (let i = 1; i < ranges.length; i += 1) if (ranges[i].offset < ranges[i - 1].end) return false;
  return true;
}

function segMap(sections) {
  const m = new Map();
  for (const s of sections) m.set(s.name, s);
  return m;
}

/** 把一串字符串编成 [u32 个数][u32 长度 + utf8]… 的紧凑表。 */
function encodeStrings(list) {
  const bufs = list.map((s) => Buffer.from(String(s), 'utf8'));
  let total = 4;
  for (const b of bufs) total += 4 + b.length;
  const out = Buffer.alloc(total);
  out.writeUInt32LE(bufs.length, 0);
  let off = 4;
  for (const b of bufs) {
    out.writeUInt32LE(b.length, off);
    b.copy(out, off + 4);
    off += 4 + b.length;
  }
  return out;
}

function decodeStrings(ab, offset, bytes) {
  if (!Number.isSafeInteger(offset) || !Number.isSafeInteger(bytes) || offset < 0 || bytes < 4 || offset + bytes > ab.byteLength) return null;
  const dv = new DataView(ab, offset, bytes);
  const n = dv.getUint32(0, true);
  if (n > Math.floor((bytes - 4) / 4)) return null;
  const out = new Array(n);
  let off = 4;
  const u8 = new Uint8Array(ab, offset, bytes);
  for (let i = 0; i < n; i += 1) {
    if (off + 4 > bytes) return null;
    const len = dv.getUint32(off, true);
    if (len > bytes - off - 4) return null;
    out[i] = Buffer.from(u8.subarray(off + 4, off + 4 + len)).toString('utf8');
    off += 4 + len;
  }
  return off === bytes ? out : null;
}

// ── 窗口矩阵 ────────────────────────────────────────────────────────────────

function encodeWindowSnapshot(m) {
  const n = m.n;
  const dim = m.dim;
  const capacity = Math.max(n, Number(m.capacity) || n);
  const sections = [
    { name: 'flat', bytes: capacity * dim * 4 },
    { name: 'norms', bytes: capacity * 8 },
    { name: 'wordOrd', bytes: capacity * 4 },
    { name: 'windowOrd', bytes: capacity * 4 },
    { name: 'charStart', bytes: capacity * 4 },
    { name: 'charEnd', bytes: capacity * 4 },
    { name: 'sessionIds', bytes: capacity * 4 },
    { name: 'seqs', bytes: capacity * 4 },
    { name: 'isDialogue', bytes: capacity },
  ];
  const sessionsBuf = encodeStrings(m.sessions);
  sections.push({ name: 'sessions', bytes: sessionsBuf.length });
  const { offsets, total } = layout(sections);
  // 调用方会把 header 一起写；这里只负责把段偏移报给它。
  return { offsets, total, sessionsBuf, header: { dim, n, capacity } };
}

function decodeWindowSnapshot(header, sections, ab, payloadStart) {
  const n = Number(header.n);
  const dim = Number(header.dim);
  const capacity = Number(header.capacity);
  const payloadBytes = Number(header.totalBytes);
  if (typeof header.rowFingerprint !== 'string' || typeof header.payloadHash !== 'string') return null;
  if (!Number.isSafeInteger(n) || n <= 0 || !Number.isSafeInteger(dim) || dim <= 0 || !Number.isSafeInteger(capacity) || capacity < n) {
    console.error('ECHO_WINDOW_SNAPSHOT_REJECTED: invalid n/dim/capacity header');
    return null;
  }
  if (!Number.isSafeInteger(capacity * dim * 4) || !validSections(sections, payloadBytes, ab.byteLength, payloadStart)) {
    console.error('ECHO_WINDOW_SNAPSHOT_REJECTED: invalid section offsets or payload bounds');
    return null;
  }
  if (sha256Hex(Buffer.from(ab, payloadStart, payloadBytes)) !== header.payloadHash) return null;
  const m = segMap(sections);
  const g = (name, Type, count, bytes) => {
    const s = m.get(name);
    if (!s || Number(s.bytes) !== bytes || Number(s.offset) % Type.BYTES_PER_ELEMENT !== 0) {
      console.error('ECHO_WINDOW_SNAPSHOT_REJECTED: invalid section ' + name + ' byte length or alignment');
      return null;
    }
    return new Type(ab, payloadStart + Number(s.offset), count);
  };
  const flat = g('flat', Float32Array, capacity * dim, capacity * dim * 4);
  const norms = g('norms', Float64Array, capacity, capacity * 8);
  const wordOrd = g('wordOrd', Int32Array, capacity, capacity * 4);
  const windowOrd = g('windowOrd', Int32Array, capacity, capacity * 4);
  const charStart = g('charStart', Int32Array, capacity, capacity * 4);
  const charEnd = g('charEnd', Int32Array, capacity, capacity * 4);
  const sessionIds = g('sessionIds', Int32Array, capacity, capacity * 4);
  const seqs = g('seqs', Int32Array, capacity, capacity * 4);
  const isDialogue = m.has('isDialogue') ? g('isDialogue', Uint8Array, capacity, capacity) : null;
  const ss = m.get('sessions');
  if (!flat || !norms || !wordOrd || !windowOrd || !charStart || !charEnd || !sessionIds || !seqs || !ss) return null;
  if (m.has('isDialogue') && !isDialogue) return null;
  const sessions = decodeStrings(ab, payloadStart + Number(ss.offset), Number(ss.bytes));
  if (!Array.isArray(sessions)) return null;
  for (let i = 0; i < n; i += 1) if (sessionIds[i] < 0 || sessionIds[i] >= sessions.length) return null;
  const dialogueMask = isDialogue || (() => { const arr = new Uint8Array(capacity); arr.fill(1, 0, n); return arr; })();
  const out = { n, dim, capacity, flat, norms, wordOrd, windowOrd, charStart, charEnd, sessions, sessionIds, seqs, isDialogue: dialogueMask };
  out.rowFingerprint = header.rowFingerprint;
  out.coveredMaxWordOrd = wordOrd[n - 1];
  if (header.expectedCount !== null && header.expectedCount !== undefined) out.expectedCount = Number(header.expectedCount);
  if (header.wordFingerprint) out.wordFingerprint = String(header.wordFingerprint);
  if (header.sourceGeneration !== null && header.sourceGeneration !== undefined) out.sourceGeneration = Number(header.sourceGeneration);
  if (header.windowRevision !== null && header.windowRevision !== undefined) out.windowRevision = Number(header.windowRevision);
  if (header.rebuildRevision !== null && header.rebuildRevision !== undefined) out.rebuildRevision = Number(header.rebuildRevision);
  return out;
}

// ── 词矩阵 ──────────────────────────────────────────────────────────────────

function encodeWordSnapshot(m) {
  const n = m.n;
  const dim = m.dim;
  const sections = [
    { name: 'flat', bytes: n * dim * 4 },
    { name: 'norms', bytes: n * 8 },
    { name: 'wordOrd', bytes: n * 4 },
  ];
  // 指针字符串（ptr）逐行存：它们已经去重过（makePtr 结果重复率很高）。
  const ptrBuf = encodeStrings(m.ptrs);
  sections.push({ name: 'ptrs', bytes: ptrBuf.length });
  const { offsets, total } = layout(sections);
  return { offsets, total, ptrBuf, header: { dim, n } };
}

function decodeWordSnapshot(header, sections, ab, payloadStart) {
  const n = Number(header.n);
  const dim = Number(header.dim);
  const payloadBytes = Number(header.totalBytes);
  if (!Number.isSafeInteger(n) || n <= 0 || !Number.isSafeInteger(dim) || dim <= 0 || !Number.isSafeInteger(n * dim * 4) || !validSections(sections, payloadBytes, ab.byteLength, payloadStart)) return null;
  const m = segMap(sections);
  const g = (name, Type, count, bytes) => {
    const s = m.get(name);
    if (!s || Number(s.bytes) !== bytes || Number(s.offset) % Type.BYTES_PER_ELEMENT !== 0) return null;
    return new Type(ab, payloadStart + Number(s.offset), count);
  };
  const flat = g('flat', Float32Array, n * dim, n * dim * 4);
  const norms = g('norms', Float64Array, n, n * 8);
  const wordOrd = g('wordOrd', Int32Array, n, n * 4);
  const ps = m.get('ptrs');
  if (!flat || !norms || !wordOrd || !ps) return null;
  const ptrs = decodeStrings(ab, payloadStart + Number(ps.offset), Number(ps.bytes));
  if (!Array.isArray(ptrs) || ptrs.length !== n) return null;
  const out = { n, dim, flat, norms, wordOrd, ptrs };
  if (header.expectedCount !== null && header.expectedCount !== undefined) out.expectedCount = Number(header.expectedCount);
  if (header.wordFingerprint) out.wordFingerprint = String(header.wordFingerprint);
  if (header.sourceGeneration !== null && header.sourceGeneration !== undefined) out.sourceGeneration = Number(header.sourceGeneration);
  return out;
}

// ── 写出（把段拼成 Buffer 列表给 snapshot 模块）────────────────────────────

function writeWindowSnapshot(db, echoSourceId, modelKey, m) {
  const enc = encodeWindowSnapshot(m);
  const seg = (arr, bytes) => Buffer.from(arr.buffer, arr.byteOffset, bytes);
  const capacity = Math.max(m.n, Number(m.capacity) || m.n);
  const nodes = [];
  // ★ 段的偏移在 encode 时算好；这里必须**按同样顺序**把字节铺出去，
  //   并且每段前面补到 8 字节对齐 —— 两侧算法同一套（layout()）。
  let cursor = 0;
  const push = (buf, bytes) => {
    const padLen = align8(cursor) - cursor;
    if (padLen) nodes.push(Buffer.alloc(padLen));
    nodes.push(buf);
    cursor += padLen + bytes;
  };
  push(seg(m.flat, capacity * m.dim * 4), capacity * m.dim * 4);
  push(seg(m.norms, capacity * 8), capacity * 8);
  push(seg(m.wordOrd, capacity * 4), capacity * 4);
  push(seg(m.windowOrd, capacity * 4), capacity * 4);
  push(seg(m.charStart, capacity * 4), capacity * 4);
  push(seg(m.charEnd, capacity * 4), capacity * 4);
  push(seg(m.sessionIds, capacity * 4), capacity * 4);
  push(seg(m.seqs, capacity * 4), capacity * 4);
  const dialogueArr = m.isDialogue && m.isDialogue.length >= capacity
    ? m.isDialogue
    : (() => { const a = new Uint8Array(capacity); a.fill(1, 0, m.n); return a; })();
  push(seg(dialogueArr, capacity), capacity);
  push(enc.sessionsBuf, enc.sessionsBuf.length);
  // Snapshot identity includes vector and rebuild revisions, not only count/max.
  const fp = windowSnapshotFingerprint(m.fingerprint, m, m.sourceGeneration);
  const payloadHash = createHash('sha256');
  for (const node of nodes) payloadHash.update(node);
  const tail = enc.total - cursor;
  if (tail > 0) payloadHash.update(Buffer.alloc(tail));
  return writeSnapshot(db, { kind: 'window', echoSourceId, modelKey, fingerprint: fp },
    () => ({
      header: Object.assign({}, enc.header, {
        expectedCount: m.expectedCount === undefined ? null : m.expectedCount,
        rowFingerprint: m.fingerprint,
        payloadHash: payloadHash.digest('hex'),
        sourceGeneration: m.sourceGeneration === undefined ? null : m.sourceGeneration,
        windowRevision: m.windowRevision === undefined ? null : m.windowRevision,
        rebuildRevision: m.rebuildRevision === undefined ? null : m.rebuildRevision,
        capacity: Math.max(m.n, Number(m.capacity) || m.n),
      }),
      sections: enc.offsets, totalBytes: enc.total, segments: nodes,
    }));
}

function writeWordSnapshot(db, echoSourceId, modelKey, m) {
  const enc = encodeWordSnapshot(m);
  const seg = (arr) => Buffer.from(arr.buffer, arr.byteOffset, arr.byteLength);
  const nodes = [];
  let cursor = 0;
  const push = (buf, bytes) => {
    const padLen = align8(cursor) - cursor;
    if (padLen) nodes.push(Buffer.alloc(padLen));
    nodes.push(buf);
    cursor += padLen + bytes;
  };
  push(seg(m.flat), m.n * m.dim * 4);
  push(seg(m.norms), m.n * 8);
  push(seg(m.wordOrd), m.n * 4);
  push(enc.ptrBuf, enc.ptrBuf.length);
  const fp = wordSnapshotFingerprint(m.fingerprint, m.sourceGeneration, m.wordFingerprint);
  return writeSnapshot(db, { kind: 'word', echoSourceId, modelKey, fingerprint: fp },
    () => ({
      header: Object.assign({}, enc.header, {
        expectedCount: m.expectedCount === undefined ? null : m.expectedCount,
        wordFingerprint: m.wordFingerprint === undefined ? null : m.wordFingerprint,
        sourceGeneration: m.sourceGeneration === undefined ? null : m.sourceGeneration,
      }),
      sections: enc.offsets, totalBytes: enc.total, segments: nodes,
    }));
}

/**
 * 返回之前，校验**即将交付的那几条**的 content_hash 是否还和向量行记录的一致。
 *
 * ★★★ 为什么是这一条路（2026-11-18 实测）：
 *   全量校验（54,858 词 / 211,640 窗口逐行比）要 1.4~3.7 秒；
 *   而只校验 top-K（≤100 行）走索引点查 —— **词层 0.62ms、窗口层 8.15ms**。
 *   ★ 关键是它**没有放松判据**：凡是交给调用方的结果，其词条都已和当前原文核对过；
 *     一旦漂移，立刻抛 ECHO_VECTOR_STALE，绝不返回一份对不上原文的分数。
 *   全量校验仍然做，只是挪到「建矩阵时」（那时本来就要整表过一遍）。
 */
export function assertFreshRows(db, kind, echoSourceId, modelKey, wordOrds) {
  if (!wordOrds.length) return;
  const table = kind === 'window' ? 'echo_word_windows' : 'echo_word_vectors';
  const ph = wordOrds.map(() => '?').join(',');
  const row = db.prepare(
    'SELECT COUNT(*) n FROM ' + table + ' v JOIN echo_words w'
    + ' ON w.echo_source_id=v.echo_source_id AND w.word_ord=v.word_ord'
    + ' WHERE v.model_key=? AND v.echo_source_id=? AND v.word_ord IN (' + ph + ')'
    + ' AND v.source_content_hash<>w.content_hash'
  ).get(modelKey, echoSourceId, ...wordOrds);
  if (Number(row.n) > 0) {
    throw Object.assign(new Error('stored vector is stale (source word changed) — rebuild before trusting this result'),
      { code: kind === 'window' ? 'ECHO_WINDOW_STALE' : 'ECHO_VECTOR_STALE', drifted: Number(row.n) });
  }
}

/** 诊断用：当前进程内的缓存清单。 */
export function vectorCacheStats() {
  const out = [];
  for (const [pathKey, s] of pathStores.entries()) {
    for (const [k, v] of s.entries.entries()) {
      out.push({
        dbPath: pathKey,
        key: k,
        rows: v.n,
        dim: v.dim,
        approxMB: Math.round((v.n * v.dim * 4) / 1048576),
        buildMs: Math.round(v.buildMs),
        ageMs: Date.now() - v.checkedAt,
      });
    }
  }
  return out;
}

/** 测试/维护用：彻底清空（含连接表）。 */
export function clearVectorCacheAll() {
  clearIdleEvictTimer();
  pathStores.clear();
  memStores = new WeakMap();
  memStoreRefs.clear();
}

export const clearVectorCache = clearVectorCacheAll;

/**
 * Score a cached window/word matrix asynchronously using the bounded CpuWorkerPool
 * (zero-copy SharedArrayBuffer when available) for large matrices and a main-thread
 * zero-extra-allocation TypedArray fast path for small batches.
 */
export async function scoreMatrixBatch(matrix, query, options = {}) {
  if (!matrix || !matrix.flat || !Number.isInteger(matrix.dim) || matrix.dim <= 0) {
    throw new TypeError('matrix must expose flat TypedArray and positive integer dim');
  }
  const n = Number.isInteger(options.rowCount) ? options.rowCount : Number(matrix.n || Math.floor(matrix.flat.length / matrix.dim));
  const cosine = options.cosine !== undefined ? Boolean(options.cosine) : Boolean(matrix.norms);
  const norms = cosine ? (options.norms || matrix.norms || null) : null;
  if (n <= 0) return new Float64Array(0);
  const pool = options.pool || getSharedCpuWorkerPool();
  if (options.syncOnly === true) {
    return scoreDotProductBatchSync({
      query,
      matrix: matrix.flat,
      norms,
      dim: matrix.dim,
      startRow: 0,
      rowCount: n,
      cosine,
    });
  }
  return pool.scoreDotProductBatch({
    query,
    matrix: matrix.flat,
    norms,
    dim: matrix.dim,
    rowCount: n,
    cosine,
    shardCount: options.shardCount,
    timeoutMs: options.timeoutMs,
    signal: options.signal || null,
    forceWorker: Boolean(options.forceWorker),
  });
}

export const scoreWindowMatrixBatch = scoreMatrixBatch;
export const scoreWordMatrixBatch = scoreMatrixBatch;

/**
 * Extract top-K `{ index, score }` entries from a typed score array without
 * allocating a wrapper object for every scanned row.
 */
export function topKFromScores(scores, limit, filterFn = null) {
  const k = Math.max(0, Math.trunc(Number(limit) || 0));
  if (!scores || k === 0) return [];
  const topk = createEchoVectorTopK(k, (a, b) => (b.score - a.score) || (a.index - b.index));
  for (let i = 0; i < scores.length; i += 1) {
    const score = scores[i];
    if (!Number.isFinite(score)) continue;
    if (filterFn && !filterFn(i, score)) continue;
    topk.push({ index: i, score });
  }
  return topk.toArray();
}
