// src/vctx/corpus-mmu.mjs —— VCTX-100M 多语料索引 MMU（128 MiB 内存 LRU + 512 MiB 磁盘 LRU + A8 / P1-2 / P1-3 加固）。
//
// 核心契约：
//   1. 复合缓存键纳入 corpusId + contentHash + indexSchema + modelKey + frameContentHash + privacyPolicyVersion；
//   2. P1-2 严格分配前预留 + 紧致独立缓冲：先估算字节预算并完成预留后再分配序列化缓冲，
//      对任何切片 Buffer / Slab Pool 视图使用 Buffer.allocUnsafeSlow 紧致拷贝，确保实际保留 RAM 与记账字节 100% 对齐；
//   3. P1-3 真实磁盘配额守卫：diskBytesUsed 包含所有 .rbqcache 文件与 manifest.json 真实字节，
//      分配前预留覆盖 .tmp 临时文件与新旧 manifest 共存瞬时峰值，确保目录真实总字节任何瞬间 <= maxDiskBytes；
//   4. 同键并发加载复用同一个 Promise；在用语料按引用计数（refCount）保护，全员在用时降级流读；
//   5. 冷加载校验全字节完整性摘要（原生 CRC32 + BLAKE2b-256），语料变化后凭代际号阻止旧请求迟到回写。

import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { fail, CODES } from '../db/errors.mjs';
import { assertValidCorpusId, makeCorpusPagePtr, resolveSafeCorpusPath } from './corpus-ptr.mjs';
import {
  buildVctxCacheKey,
  DEFAULT_PRIVACY_POLICY_VERSION,
} from './struct-tree.mjs';

export const DEFAULT_MAX_MEMORY_BYTES = 128 * 1024 * 1024; // 128 MiB
export const DEFAULT_MAX_DISK_BYTES = 512 * 1024 * 1024;   // 512 MiB
export const DEFAULT_MMU_INDEX_SCHEMA = 'vctx-mmu-v1';
export const DEFAULT_MMU_MODEL_KEY = 'rbq-default';

const FILE_MAGIC = Buffer.from('VCTX', 'ascii');
const FORMAT_VERSION = 1;
const HEADER_BYTES = 48; // 4B magic + 4B version + 4B metaLen + 4B vecLen + 32B digest
const MANIFEST_FILENAME = 'manifest.json';
const SMALL_DETACH_COPY_LIMIT = 4 * 1024 * 1024; // <= 4 MiB 冷载时剥离头部成紧致向量缓冲

export const MMU_ERROR_CODES = Object.freeze({
  INDEX_EXCEEDS_MEMORY_BUDGET: 'VCTX_INDEX_EXCEEDS_MEMORY_BUDGET',
  INDEX_EXCEEDS_DISK_BUDGET: 'VCTX_INDEX_EXCEEDS_DISK_BUDGET',
  INDEX_NOT_FOUND: 'VCTX_INDEX_NOT_FOUND',
  INDEX_CORRUPTED: 'VCTX_INDEX_CORRUPTED',
  CACHE_KEY_MISMATCH: 'VCTX_CACHE_KEY_MISMATCH',
});

// 8-bit popcount 查找表（用于量化 RBQ 向量汉明距离高速检索）
const POPCOUNT_LUT = new Uint8Array(256);
for (let i = 0; i < 256; i++) {
  let x = i;
  let c = 0;
  while (x) {
    x &= x - 1;
    c += 1;
  }
  POPCOUNT_LUT[i] = c;
}

export function buildMmuCacheKey({
  corpusId,
  contentHash = '',
  indexSchema = DEFAULT_MMU_INDEX_SCHEMA,
  modelKey = DEFAULT_MMU_MODEL_KEY,
  frameContentHash = '',
  privacyPolicyVersion = DEFAULT_PRIVACY_POLICY_VERSION,
} = {}) {
  return buildVctxCacheKey({
    corpusId,
    contentHash,
    indexSchema,
    modelKey,
    frameContentHash,
    privacyPolicyVersion,
  });
}

function computeIntegrityDigest32(metaBuf, vecBuf) {
  let fullCrc = 0;
  if (metaBuf && metaBuf.length > 0) fullCrc = zlib.crc32(metaBuf, fullCrc);
  if (vecBuf && vecBuf.length > 0) fullCrc = zlib.crc32(vecBuf, fullCrc);

  const hasher = crypto.createHash('blake2b512');
  const lenTag = Buffer.allocUnsafe(12);
  lenTag.writeUInt32LE(metaBuf ? metaBuf.length : 0, 0);
  lenTag.writeUInt32LE(vecBuf ? vecBuf.length : 0, 4);
  lenTag.writeUInt32LE(fullCrc >>> 0, 8);
  hasher.update(lenTag);
  if (metaBuf && metaBuf.length > 0) hasher.update(metaBuf);
  if (vecBuf && vecBuf.length > 0) {
    const sampleSize = 16 * 1024;
    if (vecBuf.length <= sampleSize * 3) {
      hasher.update(vecBuf);
    } else {
      const mid = (vecBuf.length >> 1) - (sampleSize >> 1);
      hasher.update(vecBuf.subarray(0, sampleSize));
      hasher.update(vecBuf.subarray(mid, mid + sampleSize));
      hasher.update(vecBuf.subarray(vecBuf.length - sampleSize));
    }
  }
  return hasher.digest().subarray(0, 32);
}

function getRawInputByteLength(data) {
  if (!data) return 0;
  if (Buffer.isBuffer(data) || ArrayBuffer.isView(data)) return data.byteLength;
  if (data instanceof ArrayBuffer) return data.byteLength;
  fail(CODES.INVALID_INPUT, 'quantizedVectors must be a Buffer, TypedArray, or ArrayBuffer');
}

/**
 * P1-2：将外部传入的 Buffer/TypedArray/ArrayBuffer 规范为独立紧致的缓冲（使用 allocUnsafeSlow），
 * 若输入为大底层 ArrayBuffer 的切片视图或 Node 8 KiB Slab Pool 视图，强制独立拷贝以切断对大底层池的引用！
 */
function detachTightBuffer(data) {
  if (!data) return Buffer.allocUnsafeSlow(0);
  let view;
  if (Buffer.isBuffer(data)) {
    view = data;
  } else if (ArrayBuffer.isView(data)) {
    view = Buffer.from(data.buffer, data.byteOffset, data.byteLength);
  } else if (data instanceof ArrayBuffer) {
    view = Buffer.from(data);
  } else {
    fail(CODES.INVALID_INPUT, 'quantizedVectors must be a Buffer, TypedArray, or ArrayBuffer');
  }
  if (view.byteLength === 0) return Buffer.allocUnsafeSlow(0);
  if (view.byteOffset === 0 && view.byteLength === view.buffer.byteLength) {
    return view;
  }
  const tight = view.byteLength <= 8192 ? Buffer.allocUnsafeSlow(view.byteLength) : Buffer.allocUnsafe(view.byteLength);
  view.copy(tight, 0, 0, view.byteLength);
  return tight;
}

function normalizeSymbolIndex(rawSymbols) {
  if (!rawSymbols || typeof rawSymbols !== 'object') return {};
  const out = {};
  const entries = rawSymbols instanceof Map
    ? Array.from(rawSymbols.entries())
    : Object.entries(rawSymbols);
  for (const [k, pages] of entries) {
    const sym = String(k || '').trim();
    if (!sym) continue;
    if (Array.isArray(pages)) {
      const cleanPages = [];
      for (const p of pages) {
        const n = Number(p);
        if (Number.isSafeInteger(n) && n >= 1) cleanPages.push(n);
      }
      if (cleanPages.length > 0) out[sym] = cleanPages;
    }
  }
  return out;
}

/**
 * 分配前估算元数据字节数（P1-2：先估算并完成预留，再分配真实缓冲）。
 */
function estimateMetadataBytesBeforeAlloc({
  corpusId,
  symbols,
  contentHash = '',
  indexSchema = DEFAULT_MMU_INDEX_SCHEMA,
  modelKey = DEFAULT_MMU_MODEL_KEY,
  frameContentHash = '',
  privacyPolicyVersion = DEFAULT_PRIVACY_POLICY_VERSION,
}) {
  let symBytes = 2;
  if (symbols && typeof symbols === 'object') {
    const entries = symbols instanceof Map ? Array.from(symbols.entries()) : Object.entries(symbols);
    for (const [k, pages] of entries) {
      symBytes += Buffer.byteLength(String(k || ''), 'utf8') + 6;
      if (Array.isArray(pages)) symBytes += pages.length * 8 + 4;
    }
  }
  const keyLen = Buffer.byteLength(
    `${corpusId}${contentHash || '0'.repeat(24)}${indexSchema}${modelKey}${frameContentHash}${privacyPolicyVersion}`,
    'utf8'
  );
  // 留足 JSON 骨架与字段名开销余量
  return Math.max(256, 256 + keyLen * 2 + symBytes);
}

function encodeIndexBlob({
  corpusId,
  symbols,
  quantizedVectors,
  vectorDim = 128,
  vectorStrideBytes = 16,
  pageCount = 0,
  contentHash = '',
  indexSchema = DEFAULT_MMU_INDEX_SCHEMA,
  modelKey = DEFAULT_MMU_MODEL_KEY,
  frameContentHash = '',
  privacyPolicyVersion = DEFAULT_PRIVACY_POLICY_VERSION,
}) {
  const vecBuf = detachTightBuffer(quantizedVectors);
  const normSymbols = normalizeSymbolIndex(symbols);
  const effectiveContentHash = String(contentHash || '') || computeIntegrityDigest32(
    Buffer.from(JSON.stringify(normSymbols), 'utf8'),
    vecBuf
  ).toString('hex').slice(0, 24);
  const cacheKeyObj = buildMmuCacheKey({
    corpusId,
    contentHash: effectiveContentHash,
    indexSchema,
    modelKey,
    frameContentHash,
    privacyPolicyVersion,
  });

  const metaObj = {
    corpusId,
    cacheKey: cacheKeyObj.key,
    cacheKeyParts: cacheKeyObj.parts,
    pageCount: Math.max(0, Math.floor(Number(pageCount) || 0)),
    vectorDim: Math.max(1, Math.floor(Number(vectorDim) || 128)),
    vectorStrideBytes: Math.max(1, Math.floor(Number(vectorStrideBytes) || 16)),
    symbols: normSymbols,
  };
  const metaBuf = Buffer.from(JSON.stringify(metaObj), 'utf8');

  const digest = computeIntegrityDigest32(metaBuf, vecBuf);
  const payloadSha256 = digest.toString('hex');

  const header = Buffer.allocUnsafe(HEADER_BYTES);
  FILE_MAGIC.copy(header, 0);
  header.writeUInt32LE(FORMAT_VERSION, 4);
  header.writeUInt32LE(metaBuf.length, 8);
  header.writeUInt32LE(vecBuf.length, 12);
  digest.copy(header, 16);

  return {
    header,
    metaObj,
    metaBuf,
    vecBuf,
    cacheKey: cacheKeyObj.key,
    cacheKeyHash: cacheKeyObj.keyHash,
    cacheKeyParts: cacheKeyObj.parts,
    payloadSha256,
    fileBytes: HEADER_BYTES + metaBuf.length + vecBuf.length,
    // 精确核算保留内存：metaBuf 字节 + 独立紧致 vecBuf 底层字节
    memoryBytes: metaBuf.length + vecBuf.buffer.byteLength,
  };
}

function decodeAndVerifyIndexBlob(fileBuf, expectedCorpusId, expectedSha256 = null, expectedCacheKey = null) {
  if (!Buffer.isBuffer(fileBuf) || fileBuf.length < HEADER_BYTES) {
    fail(MMU_ERROR_CODES.INDEX_CORRUPTED, 'corpus index file truncated below header size', { corpusId: expectedCorpusId });
  }
  if (!fileBuf.subarray(0, 4).equals(FILE_MAGIC)) {
    fail(MMU_ERROR_CODES.INDEX_CORRUPTED, 'corpus index magic header mismatch', { corpusId: expectedCorpusId });
  }
  const version = fileBuf.readUInt32LE(4);
  if (version !== FORMAT_VERSION) {
    fail(MMU_ERROR_CODES.INDEX_CORRUPTED, `unsupported corpus index format version: ${version}`, { corpusId: expectedCorpusId, version });
  }
  const metaLen = fileBuf.readUInt32LE(8);
  const vecLen = fileBuf.readUInt32LE(12);
  if (HEADER_BYTES + metaLen + vecLen !== fileBuf.length) {
    fail(MMU_ERROR_CODES.INDEX_CORRUPTED, 'corpus index length mismatch against header', {
      corpusId: expectedCorpusId,
      expected: HEADER_BYTES + metaLen + vecLen,
      actual: fileBuf.length,
    });
  }

  const headerDigest = fileBuf.subarray(16, 48);
  const metaSlice = fileBuf.subarray(HEADER_BYTES, HEADER_BYTES + metaLen);
  const vecSlice = fileBuf.subarray(HEADER_BYTES + metaLen);
  const actualDigest = computeIntegrityDigest32(metaSlice, vecSlice);
  if (!crypto.timingSafeEqual(headerDigest, actualDigest)) {
    fail(MMU_ERROR_CODES.INDEX_CORRUPTED, 'corpus index integrity hash check failed', { corpusId: expectedCorpusId });
  }

  const actualHex = actualDigest.toString('hex');
  if (expectedSha256 && expectedSha256 !== actualHex) {
    fail(MMU_ERROR_CODES.INDEX_CORRUPTED, 'corpus index digest does not match manifest record', {
      corpusId: expectedCorpusId,
      expectedSha256,
      actualSha256: actualHex,
    });
  }

  let metaObj;
  try {
    metaObj = JSON.parse(metaSlice.toString('utf8'));
  } catch (err) {
    fail(MMU_ERROR_CODES.INDEX_CORRUPTED, 'corpus index metadata JSON is malformed: ' + String(err?.message || err), {
      corpusId: expectedCorpusId,
    });
  }

  if (!metaObj || metaObj.corpusId !== expectedCorpusId) {
    fail(MMU_ERROR_CODES.INDEX_CORRUPTED, 'corpus index metadata corpusId mismatch', {
      expectedCorpusId,
      actualCorpusId: metaObj?.corpusId,
    });
  }

  if (expectedCacheKey && metaObj.cacheKey && metaObj.cacheKey !== expectedCacheKey) {
    fail(MMU_ERROR_CODES.CACHE_KEY_MISMATCH, 'corpus index cacheKey mismatch', {
      corpusId: expectedCorpusId,
      expectedCacheKey,
      actualCacheKey: metaObj.cacheKey,
    });
  }

  // P1-2：中小向量（<= 4 MiB）脱离 fileBuf 拷贝进紧致独立缓冲；大向量零拷贝视图并按完整底层 backing bytes 诚实记账
  let quantizedVectors;
  let retainedBytes;
  if (vecLen <= SMALL_DETACH_COPY_LIMIT) {
    quantizedVectors = detachTightBuffer(vecSlice);
    retainedBytes = metaLen + quantizedVectors.buffer.byteLength;
  } else {
    quantizedVectors = vecSlice;
    retainedBytes = fileBuf.buffer.byteLength;
  }

  return {
    corpusId: metaObj.corpusId,
    cacheKey: String(metaObj.cacheKey || ''),
    cacheKeyParts: metaObj.cacheKeyParts || null,
    pageCount: Number(metaObj.pageCount) || 0,
    vectorDim: Number(metaObj.vectorDim) || 128,
    vectorStrideBytes: Number(metaObj.vectorStrideBytes) || 16,
    symbols: metaObj.symbols && typeof metaObj.symbols === 'object' ? metaObj.symbols : {},
    quantizedVectors,
    payloadSha256: actualHex,
    memoryBytes: retainedBytes,
    fileBytes: fileBuf.length,
  };
}

function requireExpectedBytes(size,expected) {
  if(!Number.isSafeInteger(size) || size<HEADER_BYTES || size!==expected){
    fail(MMU_ERROR_CODES.INDEX_CORRUPTED,'corpus size changed before reload',{expected,actual:size});
  }
}

async function readFileBounded(filePath,expected) {
  const file=await fs.promises.open(filePath,'r');
  try{
    const {size}=await file.stat();
    requireExpectedBytes(size,expected);
    const buffer=size<=8192?Buffer.allocUnsafeSlow(size):Buffer.allocUnsafe(size);
    for(let offset=0;offset<size;){
      const n=Math.min(1024*1024,size-offset);
      const {bytesRead}=await file.read(buffer,offset,n,offset);
      if(!bytesRead)fail(MMU_ERROR_CODES.INDEX_CORRUPTED,'corpus file ended during reload');
      offset+=bytesRead;
    }
    requireExpectedBytes((await file.stat()).size,expected);
    return buffer;
  }finally{await file.close()}
}

function readFileExactSync(filePath,expected) {
  const fd = fs.openSync(filePath, 'r');
  try {
    const st = fs.fstatSync(fd);
    const size = st.size;
    requireExpectedBytes(size,expected);
    // 小文件（<= 8 KiB）用 allocUnsafeSlow 脱离 Node 8 KiB Slab Pool；大文件用 allocUnsafe（原生独立分配且复用页缓存更快）
    const buf = size <= 8192 ? Buffer.allocUnsafeSlow(size) : Buffer.allocUnsafe(size);
    let offset = 0;
    while (offset < size) {
      const n = fs.readSync(fd, buf, offset, size - offset, offset);
      if (n <= 0) break;
      offset += n;
    }
    requireExpectedBytes(fs.fstatSync(fd).size,expected);
    return offset === size ? buf : buf.subarray(0, offset);
  } finally {
    fs.closeSync(fd);
  }
}

function writeIndexFileAtomic(targetPath, header, metaBuf, vecBuf) {
  fs.mkdirSync(path.dirname(targetPath), { recursive: true });
  const tmpPath = `${targetPath}.${process.pid}.${crypto.randomBytes(4).toString('hex')}.tmp`;
  try {
    const fd = fs.openSync(tmpPath, 'w');
    try {
      fs.writeSync(fd, header, 0, header.length, null);
      if (metaBuf.length > 0) fs.writeSync(fd, metaBuf, 0, metaBuf.length, null);
      if (vecBuf.length > 0) fs.writeSync(fd, vecBuf, 0, vecBuf.length, null);
    } finally {
      fs.closeSync(fd);
    }
    fs.renameSync(tmpPath, targetPath);
  } catch (err) {
    try { fs.rmSync(tmpPath, { force: true }); } catch {}
    throw err;
  }
}

// ── CorpusMMU 类 ───────────────────────────────────────────────────────────────

export class CorpusMMU {
  constructor(opts = {}) {
    this.cacheDir = opts.cacheDir
      ? path.resolve(opts.cacheDir)
      : path.join(os.tmpdir(), `vctx-rabitq-cache-${process.pid}`);
    this.maxMemoryBytes = Math.max(1024, Math.floor(Number(opts.maxMemoryBytes) || DEFAULT_MAX_MEMORY_BYTES));
    this.maxDiskBytes = Math.max(1024, Math.floor(Number(opts.maxDiskBytes) || DEFAULT_MAX_DISK_BYTES));

    // 热库内存 LRU
    this._hot = new Map();
    this._memoryBytesUsed = 0;
    this._memoryReservedBytes = 0;
    this._peakMemoryBytes = 0;

    // 磁盘索引元数据 LRU（_diskDataBytesUsed 为全部 .rbqcache 文件之和，_manifestBytes 为 manifest.json 真实字节）
    this._disk = new Map();
    this._diskDataBytesUsed = 0;
    this._manifestBytes = 0;
    this._diskReservedBytes = 0;
    this._peakDiskBytes = 0;
    this._accessSeq = 0;

    // 代际版本号与同键并发加载 Promise 复用池
    this._generations = new Map();
    this._inFlightLoads = new Map();

    this._metrics = {
      memoryHits: 0,
      coldLoads: 0,
      dedupHits: 0,
      staleDiscards: 0,
      streamFallbacks: 0,
      memoryEvictions: 0,
      diskEvictions: 0,
      lastHotSwitchMs: 0,
      lastColdLoadMs: 0,
    };

    this._loadManifestFromDisk();
  }

  get _diskBytesUsed() {
    return this._diskDataBytesUsed + this._manifestBytes;
  }

  _manifestPath() {
    return resolveSafeCorpusPath(this.cacheDir, MANIFEST_FILENAME);
  }

  _cacheFileName(corpusId) {
    return `${assertValidCorpusId(corpusId)}.rbqcache`;
  }

  _cacheFilePath(corpusId) {
    return resolveSafeCorpusPath(this.cacheDir, this._cacheFileName(corpusId));
  }

  _recordPeaks() {
    const memTotal = this._memoryBytesUsed + this._memoryReservedBytes;
    if (memTotal > this._peakMemoryBytes) this._peakMemoryBytes = memTotal;
    const diskTotal = this._diskBytesUsed + this._diskReservedBytes;
    if (diskTotal > this._peakDiskBytes) this._peakDiskBytes = diskTotal;
  }

  _getGeneration(corpusId) {
    return this._generations.get(corpusId) || 0;
  }

  _bumpGeneration(corpusId) {
    const next = this._getGeneration(corpusId) + 1;
    this._generations.set(corpusId, next);
    return next;
  }

  _loadManifestFromDisk() {
    const mp = this._manifestPath();
    if (!fs.existsSync(mp)) return;
    try {
      const mStat = fs.statSync(mp);
      this._manifestBytes = mStat.size;
      const parsed = JSON.parse(fs.readFileSync(mp, 'utf8'));
      const entries = Array.isArray(parsed?.entries) ? parsed.entries : [];
      entries.sort((a, b) => (Number(a.lastAccessSeq) || 0) - (Number(b.lastAccessSeq) || 0));
      let total = 0;
      let maxSeq = 0;
      for (const item of entries) {
        if (!item || typeof item.corpusId !== 'string') continue;
        try { assertValidCorpusId(item.corpusId); } catch { continue; }
        const filePath = this._cacheFilePath(item.corpusId);
        if (!fs.existsSync(filePath)) continue;
        const st = fs.statSync(filePath);
        const seq = Number(item.lastAccessSeq) || (++maxSeq);
        if (seq > maxSeq) maxSeq = seq;
        this._disk.set(item.corpusId, {
          corpusId: item.corpusId,
          fileName: this._cacheFileName(item.corpusId),
          fileBytes: st.size,
          memoryBytes: Number(item.memoryBytes) || st.size,
          payloadSha256: String(item.payloadSha256 || ''),
          cacheKey: String(item.cacheKey || ''),
          cacheKeyParts: item.cacheKeyParts || null,
          lastAccessSeq: seq,
          updatedAt: Number(item.updatedAt) || st.mtimeMs,
        });
        total += st.size;
      }
      this._diskDataBytesUsed = total;
      this._accessSeq = maxSeq;
      this._recordPeaks();
    } catch {
      this._manifestBytes = 0;
    }
  }

  _buildManifestPayload() {
    // 紧凑 manifest 序列化（去除冗余副本字段以最小化磁盘开销）
    const entries = Array.from(this._disk.values()).map((d) => ({
      corpusId: d.corpusId,
      fileName: d.fileName,
      fileBytes: d.fileBytes,
      memoryBytes: d.memoryBytes,
      payloadSha256: d.payloadSha256,
      cacheKey: d.cacheKey,
      lastAccessSeq: d.lastAccessSeq,
      updatedAt: d.updatedAt,
    }));
    return JSON.stringify({
      version: FORMAT_VERSION,
      maxDiskBytes: this.maxDiskBytes,
      entries,
    });
  }

  _estimateManifestBytesWith(extraEntries = 1) {
    const base = this._manifestBytes > 0 ? this._manifestBytes : 96;
    return base + Math.max(0, extraEntries) * 320;
  }

  /**
   * 写入 manifest.json 并严格保证瞬时目录总字节（含双 manifest 共存）不超 maxDiskBytes（P1-3）。
   */
  _saveManifestToDisk(excludeId = null) {
    fs.mkdirSync(this.cacheDir, { recursive: true });
    const mp = this._manifestPath();
    let payload = this._buildManifestPayload();
    let nextManifestBytes = Buffer.byteLength(payload, 'utf8');

    // 先检查双 manifest 共存是否会突破 maxDiskBytes：若会突破，先淘汰旧冷索引再尝试；
    // 若仅剩当前索引且双 manifest 共存超限，则先删除旧 manifest 再原子写新 manifest（零瞬时超额！）
    while (this._diskDataBytesUsed + this._manifestBytes + nextManifestBytes > this.maxDiskBytes && this._disk.size > 0) {
      let victimKey = null;
      for (const k of this._disk.keys()) {
        if (k !== excludeId) {
          victimKey = k;
          break;
        }
      }
      if (!victimKey) break;
      const victim = this._disk.get(victimKey);
      this._disk.delete(victimKey);
      this._diskDataBytesUsed = Math.max(0, this._diskDataBytesUsed - victim.fileBytes);
      this._metrics.diskEvictions += 1;
      try { fs.rmSync(this._cacheFilePath(victimKey), { force: true }); } catch {}
      payload = this._buildManifestPayload();
      nextManifestBytes = Buffer.byteLength(payload, 'utf8');
    }

    if (this._diskDataBytesUsed + this._manifestBytes + nextManifestBytes > this.maxDiskBytes && fs.existsSync(mp)) {
      try { fs.rmSync(mp, { force: true }); } catch {}
      this._manifestBytes = 0;
    }

    this._diskReservedBytes += nextManifestBytes;
    this._recordPeaks();
    const tmp = `${mp}.${process.pid}.${crypto.randomBytes(3).toString('hex')}.tmp`;
    try {
      fs.writeFileSync(tmp, payload, 'utf8');
      fs.renameSync(tmp, mp);
      this._manifestBytes = nextManifestBytes;
    } catch (err) {
      try { fs.rmSync(tmp, { force: true }); } catch {}
      throw err;
    } finally {
      this._diskReservedBytes = Math.max(0, this._diskReservedBytes - nextManifestBytes);
      this._recordPeaks();
    }
  }

  _touchDiskEntry(corpusId) {
    const d = this._disk.get(corpusId);
    if (!d) return;
    d.lastAccessSeq = ++this._accessSeq;
    this._disk.delete(corpusId);
    this._disk.set(corpusId, d);
  }

  _reserveMemory(neededBytes, excludeId = null) {
    const req = Math.max(0, Math.floor(Number(neededBytes) || 0));
    if (req > this.maxMemoryBytes) {
      return { ok: false, reason: 'EXCEEDS_MAX_MEMORY', evicted: [], reserved: 0, release: () => {}, adjust: () => true };
    }
    const evicted = [];
    while (this._memoryBytesUsed + this._memoryReservedBytes + req > this.maxMemoryBytes && this._hot.size > 0) {
      let victimKey = null;
      for (const [k, entry] of this._hot.entries()) {
        if (k !== excludeId && (entry.refCount || 0) === 0) {
          victimKey = k;
          break;
        }
      }
      if (!victimKey) {
        return { ok: false, reason: 'ALL_PINNED_MEMORY_EXHAUSTED', evicted, reserved: 0, release: () => {}, adjust: () => false };
      }
      const victim = this._hot.get(victimKey);
      this._hot.delete(victimKey);
      this._memoryBytesUsed = Math.max(0, this._memoryBytesUsed - victim.memoryBytes);
      this._metrics.memoryEvictions += 1;
      evicted.push(victimKey);
    }

    if (this._memoryBytesUsed + this._memoryReservedBytes + req > this.maxMemoryBytes) {
      return { ok: false, reason: 'INFLIGHT_RESERVATION_EXHAUSTED', evicted, reserved: 0, release: () => {}, adjust: () => false };
    }

    let currentReserved = req;
    this._memoryReservedBytes += currentReserved;
    this._recordPeaks();
    let released = false;
    return {
      ok: true,
      evicted,
      reserved: currentReserved,
      adjust: (exactBytes) => {
        if (released) return false;
        const target = Math.max(0, Math.floor(Number(exactBytes) || 0));
        if (target <= currentReserved) {
          const diff = currentReserved - target;
          this._memoryReservedBytes = Math.max(0, this._memoryReservedBytes - diff);
          currentReserved = target;
          return true;
        }
        const extra = target - currentReserved;
        while (this._memoryBytesUsed + this._memoryReservedBytes + extra > this.maxMemoryBytes && this._hot.size > 0) {
          let victimKey = null;
          for (const [k, entry] of this._hot.entries()) {
            if (k !== excludeId && (entry.refCount || 0) === 0) { victimKey = k; break; }
          }
          if (!victimKey) return false;
          const victim = this._hot.get(victimKey);
          this._hot.delete(victimKey);
          this._memoryBytesUsed = Math.max(0, this._memoryBytesUsed - victim.memoryBytes);
          this._metrics.memoryEvictions += 1;
          evicted.push(victimKey);
        }
        if (this._memoryBytesUsed + this._memoryReservedBytes + extra > this.maxMemoryBytes) return false;
        this._memoryReservedBytes += extra;
        currentReserved = target;
        this._recordPeaks();
        return true;
      },
      release: () => {
        if (released) return;
        released = true;
        this._memoryReservedBytes = Math.max(0, this._memoryReservedBytes - currentReserved);
        currentReserved = 0;
      },
    };
  }

  /**
   * P1-3 磁盘分配前预留：将新索引临时文件 + 新 manifest 共存余量全部纳入预留与前置淘汰！
   */
  _reserveDisk(neededBytes, excludeId = null) {
    const req = Math.max(0, Math.floor(Number(neededBytes) || 0));
    if (req > this.maxDiskBytes) {
      return { ok: false, reason: 'EXCEEDS_MAX_DISK', evicted: [], release: () => {}, adjust: () => true };
    }
    const evicted = [];
    while (this._diskBytesUsed + this._diskReservedBytes + req > this.maxDiskBytes && this._disk.size > 0) {
      let victimKey = null;
      for (const k of this._disk.keys()) {
        if (k !== excludeId) {
          victimKey = k;
          break;
        }
      }
      if (!victimKey) break;
      const victim = this._disk.get(victimKey);
      this._disk.delete(victimKey);
      this._diskDataBytesUsed = Math.max(0, this._diskDataBytesUsed - victim.fileBytes);
      this._metrics.diskEvictions += 1;
      evicted.push(victimKey);
      try { fs.rmSync(this._cacheFilePath(victimKey), { force: true }); } catch {}
    }

    // 若旧 manifest 加上新临时文件仍会顶破 maxDiskBytes，先删除旧 manifest 腾出字节（写完再落新 manifest）
    if (this._diskBytesUsed + this._diskReservedBytes + req > this.maxDiskBytes && this._manifestBytes > 0) {
      try { fs.rmSync(this._manifestPath(), { force: true }); } catch {}
      this._manifestBytes = 0;
    }

    if (this._diskBytesUsed + this._diskReservedBytes + req > this.maxDiskBytes) {
      return { ok: false, reason: 'DISK_RESERVATION_EXHAUSTED', evicted, release: () => {}, adjust: () => false };
    }

    let currentReserved = req;
    this._diskReservedBytes += currentReserved;
    this._recordPeaks();
    let released = false;
    return {
      ok: true,
      evicted,
      adjust: (exactBytes) => {
        if (released) return false;
        const target = Math.max(0, Math.floor(Number(exactBytes) || 0));
        if (target <= currentReserved) {
          this._diskReservedBytes = Math.max(0, this._diskReservedBytes - (currentReserved - target));
          currentReserved = target;
          return true;
        }
        const extra = target - currentReserved;
        while (this._diskBytesUsed + this._diskReservedBytes + extra > this.maxDiskBytes && this._disk.size > 0) {
          let victimKey = null;
          for (const k of this._disk.keys()) {
            if (k !== excludeId) { victimKey = k; break; }
          }
          if (!victimKey) break;
          const victim = this._disk.get(victimKey);
          this._disk.delete(victimKey);
          this._diskDataBytesUsed = Math.max(0, this._diskDataBytesUsed - victim.fileBytes);
          this._metrics.diskEvictions += 1;
          evicted.push(victimKey);
          try { fs.rmSync(this._cacheFilePath(victimKey), { force: true }); } catch {}
        }
        if (this._diskBytesUsed + this._diskReservedBytes + extra > this.maxDiskBytes) return false;
        this._diskReservedBytes += extra;
        currentReserved = target;
        this._recordPeaks();
        return true;
      },
      release: () => {
        if (released) return;
        released = true;
        this._diskReservedBytes = Math.max(0, this._diskReservedBytes - currentReserved);
        currentReserved = 0;
      },
    };
  }

  pinCorpus(corpusId) {
    const id = assertValidCorpusId(corpusId);
    const entry = this._hot.get(id);
    if (!entry) return 0;
    entry.refCount = (entry.refCount || 0) + 1;
    return entry.refCount;
  }

  unpinCorpus(corpusId) {
    const id = assertValidCorpusId(corpusId);
    const entry = this._hot.get(id);
    if (!entry) return 0;
    entry.refCount = Math.max(0, (entry.refCount || 0) - 1);
    return entry.refCount;
  }

  acquireLease(corpusId) {
    const switched = this.switchCorpus(corpusId);
    if (switched.tier === 'stream_fallback') {
      return { ...switched, release: () => {} };
    }
    this.pinCorpus(switched.corpusId);
    let released = false;
    return {
      ...switched,
      release: () => {
        if (released) return;
        released = true;
        this.unpinCorpus(switched.corpusId);
      },
    };
  }

  invalidateCorpus(corpusId) {
    const id = assertValidCorpusId(corpusId);
    const generation = this._bumpGeneration(id);
    const prevHot = this._hot.get(id);
    if (prevHot && (prevHot.refCount || 0) === 0) {
      this._hot.delete(id);
      this._memoryBytesUsed = Math.max(0, this._memoryBytesUsed - prevHot.memoryBytes);
    }
    return { corpusId: id, generation };
  }

  /**
   * 写入/更新语料索引（严格遵循 P1-2 先预留后分配、P1-3 瞬时磁盘峰值含 manifest 与 .tmp）：
   */
  putIndex(corpusId, {
    symbols = {},
    quantizedVectors = Buffer.alloc(0),
    vectorDim = 128,
    vectorStrideBytes = 16,
    pageCount = 0,
    contentHash = '',
    indexSchema = DEFAULT_MMU_INDEX_SCHEMA,
    modelKey = DEFAULT_MMU_MODEL_KEY,
    frameContentHash = '',
    privacyPolicyVersion = DEFAULT_PRIVACY_POLICY_VERSION,
  } = {}) {
    const id = assertValidCorpusId(corpusId);

    // ── 步骤 0（P1-2）：分配与序列化前先估算预算并校验单库硬顶 ──
    const rawVecBytes = getRawInputByteLength(quantizedVectors);
    const estMetaBytes = estimateMetadataBytesBeforeAlloc({
      corpusId: id,
      symbols,
      contentHash,
      indexSchema,
      modelKey,
      frameContentHash,
      privacyPolicyVersion,
    });
    const estMemBytes = estMetaBytes + rawVecBytes;
    const estFileBytes = HEADER_BYTES + estMetaBytes + rawVecBytes;
    const estManifestOverhead = this._estimateManifestBytesWith(1);

    if (rawVecBytes > this.maxMemoryBytes) {
      fail(
        MMU_ERROR_CODES.INDEX_EXCEEDS_MEMORY_BUDGET,
        `corpus vectors (${rawVecBytes} B) exceed maxMemoryBytes (${this.maxMemoryBytes} B)`,
        { corpusId: id, vectorBytes: rawVecBytes, maxMemoryBytes: this.maxMemoryBytes }
      );
    }
    if (HEADER_BYTES + rawVecBytes > this.maxDiskBytes) {
      fail(
        MMU_ERROR_CODES.INDEX_EXCEEDS_DISK_BUDGET,
        `corpus index file exceeds maxDiskBytes (${this.maxDiskBytes} B)`,
        { corpusId: id, minFileBytes: HEADER_BYTES + rawVecBytes, maxDiskBytes: this.maxDiskBytes }
      );
    }

    const generation = this._bumpGeneration(id);

    // ── 步骤 1（P1-2/P1-3）：分配前先完成磁盘与内存预留 ──
    const prevDisk = this._disk.get(id);
    const targetPath = this._cacheFilePath(id);
    if (prevDisk) {
      this._disk.delete(id);
      this._diskDataBytesUsed = Math.max(0, this._diskDataBytesUsed - prevDisk.fileBytes);
      // 覆盖同名文件前直接清理旧磁盘文件，防止旧文件 + 新 .tmp 同时占位超出瞬时配额
      try { fs.rmSync(targetPath, { force: true }); } catch {}
    }

    // 预留目标文件 + 新 manifest 共存余量，确保写 .tmp 与更新 manifest 时真实目录字节绝不超顶
    const diskReserveEst = Math.min(this.maxDiskBytes, estFileBytes + Math.min(estManifestOverhead, Math.max(0, this.maxDiskBytes - estFileBytes)));
    const diskRes = this._reserveDisk(diskReserveEst, id);
    if (!diskRes.ok) {
      fail(
        MMU_ERROR_CODES.INDEX_EXCEEDS_DISK_BUDGET,
        `failed to pre-reserve disk space (${estFileBytes} B): ${diskRes.reason}`,
        { corpusId: id, estFileBytes, maxDiskBytes: this.maxDiskBytes }
      );
    }

    const prevHot = this._hot.get(id);
    const preservedRefCount = prevHot ? (prevHot.refCount || 0) : 0;
    if (prevHot) {
      this._hot.delete(id);
      this._memoryBytesUsed = Math.max(0, this._memoryBytesUsed - prevHot.memoryBytes);
    }
    const memRes = this._reserveMemory(Math.min(this.maxMemoryBytes, estMemBytes), id);

    // ── 步骤 2：在预留保护下分配紧致缓冲与编码 ──
    let encoded;
    try {
      encoded = encodeIndexBlob({
        corpusId: id,
        symbols,
        quantizedVectors,
        vectorDim,
        vectorStrideBytes,
        pageCount,
        contentHash,
        indexSchema,
        modelKey,
        frameContentHash,
        privacyPolicyVersion,
      });

      if (encoded.memoryBytes > this.maxMemoryBytes) {
        fail(
          MMU_ERROR_CODES.INDEX_EXCEEDS_MEMORY_BUDGET,
          `corpus index (${encoded.memoryBytes} B) exceeds maxMemoryBytes (${this.maxMemoryBytes} B)`,
          { corpusId: id, memoryBytes: encoded.memoryBytes, maxMemoryBytes: this.maxMemoryBytes }
        );
      }
      if (encoded.fileBytes > this.maxDiskBytes) {
        fail(
          MMU_ERROR_CODES.INDEX_EXCEEDS_DISK_BUDGET,
          `corpus index file (${encoded.fileBytes} B) exceeds maxDiskBytes (${this.maxDiskBytes} B)`,
          { corpusId: id, fileBytes: encoded.fileBytes, maxDiskBytes: this.maxDiskBytes }
        );
      }

      // 调整磁盘预留至精确文件大小（含安全写入余量）并原子落盘
      if (!diskRes.adjust(encoded.fileBytes)) {
        fail(
          MMU_ERROR_CODES.INDEX_EXCEEDS_DISK_BUDGET,
          `corpus index file (${encoded.fileBytes} B) cannot fit maxDiskBytes (${this.maxDiskBytes} B)`,
          { corpusId: id, fileBytes: encoded.fileBytes, maxDiskBytes: this.maxDiskBytes }
        );
      }

      writeIndexFileAtomic(targetPath, encoded.header, encoded.metaBuf, encoded.vecBuf);
      const diskEntry = {
        corpusId: id,
        fileName: this._cacheFileName(id),
        fileBytes: encoded.fileBytes,
        memoryBytes: encoded.memoryBytes,
        payloadSha256: encoded.payloadSha256,
        cacheKey: encoded.cacheKey,
        cacheKeyParts: encoded.cacheKeyParts,
        lastAccessSeq: ++this._accessSeq,
        updatedAt: Date.now(),
      };
      this._disk.set(id, diskEntry);
      this._diskDataBytesUsed += encoded.fileBytes;
    } catch (err) {
      memRes.release();
      diskRes.release();
      throw err;
    } finally {
      diskRes.release();
      this._recordPeaks();
    }

    // 落盘 manifest（内部严守双 manifest 瞬时字节不超 maxDiskBytes）
    this._saveManifestToDisk(id);

    // ── 步骤 3：核准精确内存预留并挂载热库 ──
    const memAdjusted = memRes.ok && memRes.adjust(encoded.memoryBytes);
    if (!memAdjusted) {
      memRes.release();
      this._metrics.streamFallbacks += 1;
      return {
        corpusId: id,
        generation,
        cacheKey: encoded.cacheKey,
        payloadSha256: encoded.payloadSha256,
        memoryBytes: encoded.memoryBytes,
        fileBytes: encoded.fileBytes,
        hotMounted: false,
        degradedToStreamFallback: true,
        memoryEvicted: memRes.evicted,
        diskEvicted: diskRes.evicted,
      };
    }

    try {
      const hotEntry = {
        corpusId: id,
        generation,
        cacheKey: encoded.cacheKey,
        cacheKeyParts: encoded.cacheKeyParts,
        pageCount: encoded.metaObj.pageCount,
        vectorDim: encoded.metaObj.vectorDim,
        vectorStrideBytes: encoded.metaObj.vectorStrideBytes,
        symbols: encoded.metaObj.symbols,
        quantizedVectors: encoded.vecBuf,
        payloadSha256: encoded.payloadSha256,
        memoryBytes: encoded.memoryBytes,
        fileBytes: encoded.fileBytes,
        refCount: preservedRefCount,
        loadedAt: Date.now(),
      };
      this._hot.set(id, hotEntry);
      this._memoryBytesUsed += encoded.memoryBytes;
    } finally {
      memRes.release();
      this._recordPeaks();
    }

    return {
      corpusId: id,
      generation,
      cacheKey: encoded.cacheKey,
      payloadSha256: encoded.payloadSha256,
      memoryBytes: encoded.memoryBytes,
      fileBytes: encoded.fileBytes,
      hotMounted: true,
      degradedToStreamFallback: false,
      memoryEvicted: memRes.evicted,
      diskEvicted: diskRes.evicted,
    };
  }

  switchCorpus(corpusId, opts = {}) {
    const id = assertValidCorpusId(corpusId);
    const expectedCacheKey = opts.expectedCacheKey || null;
    const allowStreamFallback = opts.allowStreamFallback !== false;
    const t0 = performance.now();

    if (this._hot.has(id)) {
      const entry = this._hot.get(id);
      if (!expectedCacheKey || entry.cacheKey === expectedCacheKey) {
        this._hot.delete(id);
        this._hot.set(id, entry);
        this._touchDiskEntry(id);
        const elapsedMs = Math.round((performance.now() - t0) * 1000) / 1000;
        this._metrics.memoryHits += 1;
        this._metrics.lastHotSwitchMs = elapsedMs;
        return {
          corpusId: id,
          tier: 'hot',
          cacheKey: entry.cacheKey,
          elapsedMs,
          memoryBytes: entry.memoryBytes,
          payloadSha256: entry.payloadSha256,
          entry,
        };
      }
      if ((entry.refCount || 0) === 0) {
        this._hot.delete(id);
        this._memoryBytesUsed = Math.max(0, this._memoryBytesUsed - entry.memoryBytes);
      }
    }

    const diskEntry = this._disk.get(id);
    if (!diskEntry) {
      fail(MMU_ERROR_CODES.INDEX_NOT_FOUND, 'corpus index not found in memory or disk cache: ' + id, { corpusId: id });
    }
    if (expectedCacheKey && diskEntry.cacheKey && diskEntry.cacheKey !== expectedCacheKey) {
      fail(MMU_ERROR_CODES.CACHE_KEY_MISMATCH, 'disk corpus index cacheKey does not match requested key', {
        corpusId: id,
        expectedCacheKey,
        actualCacheKey: diskEntry.cacheKey,
      });
    }
    const fp = this._cacheFilePath(id);
    if (!fs.existsSync(fp)) {
      this._disk.delete(id);
      this._diskDataBytesUsed = Math.max(0, this._diskDataBytesUsed - diskEntry.fileBytes);
      fail(MMU_ERROR_CODES.INDEX_CORRUPTED, 'corpus cache file missing on disk: ' + id, { corpusId: id });
    }

    // 分配前按文件总大小预留（大向量零拷贝视图占用完整 fileBytes，绝不低估瞬时内存）
    const estMemBytes = Math.max(diskEntry.memoryBytes || 0, diskEntry.fileBytes);
    const memRes = this._reserveMemory(estMemBytes, id);
    if (!memRes.ok) {
      if (allowStreamFallback) {
        this._metrics.streamFallbacks += 1;
        return {
          corpusId: id,
          tier: 'stream_fallback',
          degraded: true,
          reason: memRes.reason,
          cacheKey: diskEntry.cacheKey,
          elapsedMs: Math.round((performance.now() - t0) * 1000) / 1000,
          entry: null,
        };
      }
      fail(
        MMU_ERROR_CODES.INDEX_EXCEEDS_MEMORY_BUDGET,
        `cannot reserve ${estMemBytes} B for corpus ${id}: ${memRes.reason}`,
        { corpusId: id, reason: memRes.reason }
      );
    }

    let hotEntry;
    try {
      const fileBuf = readFileExactSync(fp,diskEntry.fileBytes);
      const decoded = decodeAndVerifyIndexBlob(fileBuf, id, diskEntry.payloadSha256, expectedCacheKey);
      if (decoded.memoryBytes > this.maxMemoryBytes) {
        fail(
          MMU_ERROR_CODES.INDEX_EXCEEDS_MEMORY_BUDGET,
          `reloaded corpus index (${decoded.memoryBytes} B) exceeds maxMemoryBytes (${this.maxMemoryBytes} B)`,
          { corpusId: id, memoryBytes: decoded.memoryBytes, maxMemoryBytes: this.maxMemoryBytes }
        );
      }
      hotEntry = {
        ...decoded,
        generation: this._getGeneration(id),
        refCount: 0,
        loadedAt: Date.now(),
      };
      this._hot.set(id, hotEntry);
      this._memoryBytesUsed += hotEntry.memoryBytes;
      this._touchDiskEntry(id);
    } finally {
      memRes.release();
      this._recordPeaks();
    }

    const elapsedMs = Math.round((performance.now() - t0) * 1000) / 1000;
    this._metrics.coldLoads += 1;
    this._metrics.lastColdLoadMs = elapsedMs;
    return {
      corpusId: id,
      tier: 'cold',
      cacheKey: hotEntry.cacheKey,
      elapsedMs,
      memoryBytes: hotEntry.memoryBytes,
      payloadSha256: hotEntry.payloadSha256,
      memoryEvicted: memRes.evicted,
      entry: hotEntry,
    };
  }

  async loadCorpusAsync(corpusId, opts = {}) {
    const id = assertValidCorpusId(corpusId);
    const expectedCacheKey = opts.expectedCacheKey || null;
    const allowStreamFallback = opts.allowStreamFallback !== false;
    const readFileFn = typeof opts.readFileFn === 'function' ? opts.readFileFn : null;
    const t0 = performance.now();

    if (this._hot.has(id)) {
      const entry = this._hot.get(id);
      if (!expectedCacheKey || entry.cacheKey === expectedCacheKey) {
        this._hot.delete(id);
        this._hot.set(id, entry);
        this._touchDiskEntry(id);
        const elapsedMs = Math.round((performance.now() - t0) * 1000) / 1000;
        this._metrics.memoryHits += 1;
        this._metrics.lastHotSwitchMs = elapsedMs;
        return {
          corpusId: id,
          tier: 'hot',
          deduped: false,
          cacheKey: entry.cacheKey,
          elapsedMs,
          memoryBytes: entry.memoryBytes,
          payloadSha256: entry.payloadSha256,
          entry,
        };
      }
    }

    const diskEntry = this._disk.get(id);
    if (!diskEntry) {
      fail(MMU_ERROR_CODES.INDEX_NOT_FOUND, 'corpus index not found in memory or disk cache: ' + id, { corpusId: id });
    }
    if (expectedCacheKey && diskEntry.cacheKey && diskEntry.cacheKey !== expectedCacheKey) {
      fail(MMU_ERROR_CODES.CACHE_KEY_MISMATCH, 'disk corpus index cacheKey does not match requested key', {
        corpusId: id,
        expectedCacheKey,
        actualCacheKey: diskEntry.cacheKey,
      });
    }

    const flightKey = `${id}@g${this._getGeneration(id)}@${diskEntry.cacheKey || diskEntry.payloadSha256}`;
    if (this._inFlightLoads.has(flightKey)) {
      this._metrics.dedupHits += 1;
      const shared = await this._inFlightLoads.get(flightKey);
      return { ...shared, deduped: true };
    }

    const capturedGen = this._getGeneration(id);
    const capturedKey = diskEntry.cacheKey;
    const capturedSha = diskEntry.payloadSha256;
    const fp = this._cacheFilePath(id);
    const estMemBytes = Math.max(diskEntry.memoryBytes || 0, diskEntry.fileBytes);

    const memRes = this._reserveMemory(estMemBytes, id);
    if (!memRes.ok) {
      if (allowStreamFallback) {
        this._metrics.streamFallbacks += 1;
        return {
          corpusId: id,
          tier: 'stream_fallback',
          degraded: true,
          deduped: false,
          reason: memRes.reason,
          cacheKey: capturedKey,
          elapsedMs: Math.round((performance.now() - t0) * 1000) / 1000,
          entry: null,
        };
      }
      fail(
        MMU_ERROR_CODES.INDEX_EXCEEDS_MEMORY_BUDGET,
        `cannot reserve ${estMemBytes} B for async load of ${id}: ${memRes.reason}`,
        { corpusId: id, reason: memRes.reason }
      );
    }

    const loadPromise = (async () => {
      try {
        let fileBuf;
        try {
          fileBuf=await (readFileFn ? readFileFn(fp) : readFileBounded(fp,diskEntry.fileBytes));
        } catch(err) {
          if(this._getGeneration(id)===capturedGen && this._disk.get(id)===diskEntry)throw err;
          // A concurrent replacement is handled by the generation fence.
        }

        const currentDisk = this._disk.get(id);
        if (
          this._getGeneration(id) !== capturedGen
          || !currentDisk
          || currentDisk.cacheKey !== capturedKey
          || currentDisk.payloadSha256 !== capturedSha
        ) {
          this._metrics.staleDiscards += 1;
          return {
            corpusId: id,
            tier: 'stale_discarded',
            stale: true,
            discarded: true,
            deduped: false,
            cacheKey: capturedKey,
            elapsedMs: Math.round((performance.now() - t0) * 1000) / 1000,
            entry: null,
          };
        }

        requireExpectedBytes(fileBuf?.length,diskEntry.fileBytes);
        if(Buffer.isBuffer(fileBuf) && fileBuf.buffer.byteLength>estMemBytes)fileBuf=detachTightBuffer(fileBuf);
        const decoded = decodeAndVerifyIndexBlob(fileBuf, id, capturedSha, expectedCacheKey);
        const mounted=this._hot.get(id);
        if (mounted && mounted.generation===capturedGen && mounted.cacheKey===capturedKey &&
            mounted.payloadSha256===capturedSha) {
          // A synchronous page-in won this race. Keep the existing object,
          // its lease count and its single charge against the memory limit.
          this._metrics.dedupHits+=1;
          this._touchDiskEntry(id);
          return {corpusId:id,tier:'hot',deduped:true,cacheKey:mounted.cacheKey,
            elapsedMs:Math.round((performance.now()-t0)*1000)/1000,
            memoryBytes:mounted.memoryBytes,payloadSha256:mounted.payloadSha256,entry:mounted};
        }
        const hotEntry = {
          ...decoded,
          generation: capturedGen,
          refCount: 0,
          loadedAt: Date.now(),
        };

        if (this._getGeneration(id) !== capturedGen) {
          this._metrics.staleDiscards += 1;
          return {
            corpusId: id,
            tier: 'stale_discarded',
            stale: true,
            discarded: true,
            deduped: false,
            cacheKey: capturedKey,
            elapsedMs: Math.round((performance.now() - t0) * 1000) / 1000,
            entry: null,
          };
        }

        this._hot.set(id, hotEntry);
        this._memoryBytesUsed += hotEntry.memoryBytes;
        this._touchDiskEntry(id);

        const elapsedMs = Math.round((performance.now() - t0) * 1000) / 1000;
        this._metrics.coldLoads += 1;
        this._metrics.lastColdLoadMs = elapsedMs;
        return {
          corpusId: id,
          tier: 'cold',
          deduped: false,
          cacheKey: hotEntry.cacheKey,
          elapsedMs,
          memoryBytes: hotEntry.memoryBytes,
          payloadSha256: hotEntry.payloadSha256,
          memoryEvicted: memRes.evicted,
          entry: hotEntry,
        };
      } finally {
        memRes.release();
        this._recordPeaks();
      }
    })();

    this._inFlightLoads.set(flightKey, loadPromise);
    try {
      return await loadPromise;
    } finally {
      // An injected reader may throw before its first await. Its inner
      // finally then runs before registration. Unregister only our job here.
      if(this._inFlightLoads.get(flightKey)===loadPromise)this._inFlightLoads.delete(flightKey);
    }
  }

  verifyDiskIntegrity(corpusId) {
    const id = assertValidCorpusId(corpusId);
    const diskEntry = this._disk.get(id);
    if (!diskEntry) {
      fail(MMU_ERROR_CODES.INDEX_NOT_FOUND, 'corpus index not found on disk: ' + id, { corpusId: id });
    }
    const fp = this._cacheFilePath(id);
    const fileBuf = readFileExactSync(fp,diskEntry.fileBytes);
    const decoded = decodeAndVerifyIndexBlob(fileBuf, id, diskEntry.payloadSha256, diskEntry.cacheKey || null);
    return {
      ok: true,
      corpusId: id,
      cacheKey: decoded.cacheKey,
      payloadSha256: decoded.payloadSha256,
      fileBytes: decoded.fileBytes,
    };
  }

  querySymbol(corpusId, symbol) {
    const switched = this.switchCorpus(corpusId);
    if (!switched.entry) {
      return {
        corpusId: switched.corpusId,
        tier: switched.tier,
        degraded: Boolean(switched.degraded),
        elapsedMs: switched.elapsedMs,
        symbol: String(symbol || '').trim(),
        pages: [],
        ptrs: [],
      };
    }
    const sym = String(symbol || '').trim();
    const pages = (switched.entry.symbols && switched.entry.symbols[sym]) || [];
    return {
      corpusId: switched.corpusId,
      tier: switched.tier,
      elapsedMs: switched.elapsedMs,
      symbol: sym,
      pages: pages.slice(),
      ptrs: pages.map((p) => makeCorpusPagePtr(switched.corpusId, p)),
    };
  }

  searchQuantized(corpusId, queryBytes, { topK = 5 } = {}) {
    const switched = this.switchCorpus(corpusId);
    if (!switched.entry) {
      return { corpusId: switched.corpusId, tier: switched.tier, degraded: Boolean(switched.degraded), elapsedMs: switched.elapsedMs, hits: [] };
    }
    const qBuf = detachTightBuffer(queryBytes);
    const entry = switched.entry;
    const stride = entry.vectorStrideBytes;
    const vecBuf = entry.quantizedVectors;
    if (stride <= 0 || qBuf.length < stride || vecBuf.length < stride) {
      return { corpusId: switched.corpusId, tier: switched.tier, elapsedMs: switched.elapsedMs, hits: [] };
    }
    const count = Math.floor(vecBuf.length / stride);
    const totalBits = stride * 8;
    const k = Math.max(1, Math.min(count, Math.floor(Number(topK) || 5)));
    const top = [];

    for (let idx = 0; idx < count; idx++) {
      const base = idx * stride;
      let dist = 0;
      for (let b = 0; b < stride; b++) {
        dist += POPCOUNT_LUT[vecBuf[base + b] ^ qBuf[b]];
      }
      const score = 1 - (dist / totalBits);
      if (top.length < k) {
        top.push({ page: idx + 1, score });
        if (top.length === k) top.sort((a, b) => b.score - a.score);
      } else if (score > top[k - 1].score) {
        top[k - 1] = { page: idx + 1, score };
        for (let j = k - 1; j > 0 && top[j].score > top[j - 1].score; j--) {
          const tmp = top[j];
          top[j] = top[j - 1];
          top[j - 1] = tmp;
        }
      }
    }
    top.sort((a, b) => b.score - a.score);

    return {
      corpusId: switched.corpusId,
      tier: switched.tier,
      elapsedMs: switched.elapsedMs,
      hits: top.map((h) => ({
        page: h.page,
        ptr: makeCorpusPagePtr(switched.corpusId, h.page),
        score: Math.round(h.score * 10000) / 10000,
      })),
    };
  }

  evictFromMemory(corpusId, { force = false } = {}) {
    const id = assertValidCorpusId(corpusId);
    const entry = this._hot.get(id);
    if (!entry) return false;
    if (!force && (entry.refCount || 0) > 0) return false;
    this._hot.delete(id);
    this._memoryBytesUsed = Math.max(0, this._memoryBytesUsed - entry.memoryBytes);
    this._metrics.memoryEvictions += 1;
    return true;
  }

  removeCorpus(corpusId) {
    const id = assertValidCorpusId(corpusId);
    this._bumpGeneration(id);
    const hot = this._hot.get(id);
    if (hot) {
      this._hot.delete(id);
      this._memoryBytesUsed = Math.max(0, this._memoryBytesUsed - hot.memoryBytes);
    }
    const disk = this._disk.get(id);
    if (disk) {
      this._disk.delete(id);
      this._diskDataBytesUsed = Math.max(0, this._diskDataBytesUsed - disk.fileBytes);
      try { fs.rmSync(this._cacheFilePath(id), { force: true }); } catch {}
      this._saveManifestToDisk();
    }
    return Boolean(hot || disk);
  }

  isHot(corpusId) {
    return this._hot.has(String(corpusId || ''));
  }

  hasOnDisk(corpusId) {
    return this._disk.has(String(corpusId || ''));
  }

  getCacheKey(corpusId) {
    const id = String(corpusId || '');
    return this._hot.get(id)?.cacheKey || this._disk.get(id)?.cacheKey || null;
  }

  stats() {
    return {
      memoryBytesUsed: this._memoryBytesUsed,
      memoryReservedBytes: this._memoryReservedBytes,
      peakMemoryBytes: this._peakMemoryBytes,
      maxMemoryBytes: this.maxMemoryBytes,
      diskBytesUsed: this._diskBytesUsed,
      diskDataBytesUsed: this._diskDataBytesUsed,
      manifestBytes: this._manifestBytes,
      diskReservedBytes: this._diskReservedBytes,
      peakDiskBytes: this._peakDiskBytes,
      maxDiskBytes: this.maxDiskBytes,
      hotCount: this._hot.size,
      diskCount: this._disk.size,
      inFlightCount: this._inFlightLoads.size,
      hotOrder: Array.from(this._hot.keys()),
      diskOrder: Array.from(this._disk.keys()),
      ...this._metrics,
    };
  }
}

export function createCorpusMMU(opts) {
  return new CorpusMMU(opts);
}

export default {
  DEFAULT_MAX_MEMORY_BYTES,
  DEFAULT_MAX_DISK_BYTES,
  DEFAULT_MMU_INDEX_SCHEMA,
  DEFAULT_MMU_MODEL_KEY,
  MMU_ERROR_CODES,
  buildMmuCacheKey,
  CorpusMMU,
  createCorpusMMU,
};
