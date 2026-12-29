import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import {
  CorpusMMU,
  DEFAULT_MAX_MEMORY_BYTES,
  DEFAULT_MAX_DISK_BYTES,
  MMU_ERROR_CODES,
} from '../src/vctx/corpus-mmu.mjs';
import { CODES } from '../src/db/errors.mjs';

function makeTmpDir(t, prefix = 'v4-w5-mmu-') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function makeQuantizedPayload(bytes, seed) {
  const buf = Buffer.allocUnsafe(bytes);
  for (let i = 0; i < bytes; i++) {
    buf[i] = (seed * 31 + i * 17) & 0xff;
  }
  return buf;
}

test('MMU 默认硬顶为 128 MiB 内存 / 512 MiB 磁盘，且严格按内存 LRU 换出', (t) => {
  const dir = makeTmpDir(t);
  assert.equal(DEFAULT_MAX_MEMORY_BYTES, 128 * 1024 * 1024);
  assert.equal(DEFAULT_MAX_DISK_BYTES, 512 * 1024 * 1024);

  // 真实 128 MiB 内存硬顶下装入 4 个 40 MiB 语料（160 MiB > 128 MiB），触发内存 LRU 换出
  const mmu = new CorpusMMU({
    cacheDir: path.join(dir, 'rabitq-cache'),
    maxMemoryBytes: DEFAULT_MAX_MEMORY_BYTES,
    maxDiskBytes: DEFAULT_MAX_DISK_BYTES,
  });

  const chunk40MiB = 40 * 1024 * 1024;
  mmu.putIndex('c1', { symbols: { alpha: [1, 5] }, quantizedVectors: makeQuantizedPayload(chunk40MiB, 1), pageCount: 1000 });
  mmu.putIndex('c2', { symbols: { beta: [2, 6] }, quantizedVectors: makeQuantizedPayload(chunk40MiB, 2), pageCount: 1000 });
  mmu.putIndex('c3', { symbols: { gamma: [3, 7] }, quantizedVectors: makeQuantizedPayload(chunk40MiB, 3), pageCount: 1000 });

  // 刷新 c1 为 MRU，确保接下来装入 c4 时最先换出 c2（严格 LRU 顺序！）
  const hotHit = mmu.switchCorpus('c1');
  assert.equal(hotHit.tier, 'hot');
  assert.ok(hotHit.elapsedMs < 10, `hot switch should be < 10ms, got ${hotHit.elapsedMs}ms`);

  const put4 = mmu.putIndex('c4', {
    symbols: { delta: [4, 8] },
    quantizedVectors: makeQuantizedPayload(chunk40MiB, 4),
    pageCount: 1000,
  });

  assert.deepEqual(put4.memoryEvicted, ['c2'], 'c2 should be evicted first as LRU victim');
  assert.equal(mmu.isHot('c2'), false);
  assert.equal(mmu.hasOnDisk('c2'), true);

  const st = mmu.stats();
  assert.ok(st.memoryBytesUsed <= DEFAULT_MAX_MEMORY_BYTES, 'memoryBytesUsed must stay <= 128 MiB');
  assert.equal(st.hotCount, 3);
  assert.equal(st.diskCount, 4);

  // 冷库 c2 从磁盘重载，必须带 SHA-256 校验并在 < 100 ms 内完成
  const coldReload = mmu.switchCorpus('c2');
  assert.equal(coldReload.tier, 'cold');
  assert.ok(coldReload.elapsedMs < 100, `cold reload should be < 100ms, got ${coldReload.elapsedMs}ms`);
  assert.equal(mmu.isHot('c2'), true);
  assert.ok(mmu.stats().memoryBytesUsed <= DEFAULT_MAX_MEMORY_BYTES);

  // 符号查询返回精确 corpus: 门牌
  const symRes = mmu.querySymbol('c2', 'beta');
  assert.equal(symRes.tier, 'hot');
  assert.deepEqual(symRes.ptrs, ['corpus:c2#p=00002', 'corpus:c2#p=00006']);
});

test('simultaneous sync and async reloads keep a single charged, pinned object',async t=>{
 const cacheDir=makeTmpDir(t,'mmu-late-');
 const mmu=new CorpusMMU({cacheDir,maxMemoryBytes:8*1024*1024,maxDiskBytes:16*1024*1024});
 mmu.putIndex('fixture',{pageCount:12,symbols:{item:[2]},quantizedVectors:Buffer.alloc(1024*1024,4)});
 assert.ok(mmu.evictFromMemory('fixture'));
 let release;
 const io=new Promise(r=>{release=r});
 const pending=mmu.loadCorpusAsync('fixture',{readFileFn:async file=>{
   const raw=fs.readFileSync(file);await io;return raw
 }});
 const twin=mmu.loadCorpusAsync('fixture');
 const focus=mmu.acquireLease('fixture');
 release();
 for(const result of await Promise.all([pending,twin])){
   assert.equal(result.entry,focus.entry);
   assert.ok(result.deduped);
   assert.equal(result.entry.refCount,1);
 }
 assert.equal(mmu.stats().memoryBytesUsed,focus.memoryBytes);
 assert.equal(mmu.stats().inFlightCount,0);
 assert.equal(mmu.evictFromMemory('fixture'),false);
 focus.release();assert.equal(mmu.evictFromMemory('fixture'),true);
 assert.equal(mmu.stats().memoryBytesUsed,0);
});
test('a synchronous read error is retryable and an unexpected file length is never mounted',async t=>{
 const cacheDir=makeTmpDir(t,'mmu-interrupt-');
 const mmu=new CorpusMMU({cacheDir,maxMemoryBytes:1024*1024,maxDiskBytes:8*1024*1024});
 mmu.putIndex('fixture',{pageCount:2,quantizedVectors:Buffer.alloc(32768,2)});
 mmu.evictFromMemory('fixture');
 await assert.rejects(mmu.loadCorpusAsync('fixture',{readFileFn(){throw Error('simulated read failure')}}),/simulated/);
 assert.equal(mmu.stats().inFlightCount,0);
 assert.equal((await mmu.loadCorpusAsync('fixture')).tier,'cold');
 assert.ok(mmu.evictFromMemory('fixture'));
 const p=path.join(cacheDir,'fixture.rbqcache');
 const length=fs.statSync(p).size;
 fs.appendFileSync(p,Buffer.alloc(2*1024*1024));
 assert.throws(()=>mmu.switchCorpus('fixture'),{code:MMU_ERROR_CODES.INDEX_CORRUPTED});
 await assert.rejects(mmu.loadCorpusAsync('fixture'),{code:MMU_ERROR_CODES.INDEX_CORRUPTED});
 assert.equal(mmu.stats().memoryBytesUsed,0);
 assert.equal(mmu.stats().inFlightCount,0);
 fs.truncateSync(p,length);
 assert.equal((await mmu.loadCorpusAsync('fixture')).entry.quantizedVectors.length,32768);
});

test('MMU 磁盘 LRU 配额严格淘汰最旧冷库并物理删除对应缓存文件', (t) => {
  const dir = makeTmpDir(t);
  const cacheDir = path.join(dir, 'disk-lru');
  // 设磁盘配额 3 MiB、内存配额 2 MiB，连续写入 5 个 1 MiB 语料（模拟超过 512 MiB 配额行为）
  const mmu = new CorpusMMU({
    cacheDir,
    maxMemoryBytes: 2 * 1024 * 1024,
    maxDiskBytes: 3 * 1024 * 1024,
  });

  const payload = 980 * 1024; // ~0.96 MiB，3 个放得下，第 4/5 个触发磁盘 LRU 淘汰
  for (let i = 1; i <= 3; i++) {
    mmu.putIndex(`d${i}`, { symbols: { s: [i] }, quantizedVectors: makeQuantizedPayload(payload, i), pageCount: 100 });
  }
  // 访问 d1 刷新其磁盘 LRU 时间戳，使 d2 成为最旧受害者
  mmu.switchCorpus('d1');

  const put4 = mmu.putIndex('d4', { symbols: { s: [4] }, quantizedVectors: makeQuantizedPayload(payload, 4), pageCount: 100 });
  assert.deepEqual(put4.diskEvicted, ['d2']);
  assert.equal(mmu.hasOnDisk('d2'), false);
  assert.equal(fs.existsSync(path.join(cacheDir, 'd2.rbqcache')), false, 'evicted disk file must be removed');
  assert.ok(mmu.stats().diskBytesUsed <= 3 * 1024 * 1024);

  const put5 = mmu.putIndex('d5', { symbols: { s: [5] }, quantizedVectors: makeQuantizedPayload(payload, 5), pageCount: 100 });
  assert.ok(put5.diskEvicted.includes('d3'));
  assert.ok(mmu.stats().diskBytesUsed <= 3 * 1024 * 1024);
  assert.equal(mmu.stats().diskCount, 3);

  // 超单库预算时明确报错拒收
  assert.throws(
    () => mmu.putIndex('too_big', { quantizedVectors: Buffer.alloc(3 * 1024 * 1024) }),
    (err) => err.code === MMU_ERROR_CODES.INDEX_EXCEEDS_MEMORY_BUDGET
  );
});

test('MMU 完整性 SHA-256 校验、量化检索与路径穿越防护', (t) => {
  const dir = makeTmpDir(t);
  const cacheDir = path.join(dir, 'integrity');
  const mmu = new CorpusMMU({
    cacheDir,
    maxMemoryBytes: 4 * 1024 * 1024,
    maxDiskBytes: 16 * 1024 * 1024,
  });

  // 构造 4 个 16-byte RBQ 量化向量（第 3 页全 0xff，其余全 0x00）
  const vecs = Buffer.alloc(4 * 16, 0x00);
  vecs.fill(0xff, 2 * 16, 3 * 16);
  mmu.putIndex('rbq_demo', {
    symbols: { targetFn: [3] },
    quantizedVectors: vecs,
    vectorDim: 128,
    vectorStrideBytes: 16,
    pageCount: 4,
  });

  const qRes = mmu.searchQuantized('rbq_demo', Buffer.alloc(16, 0xff), { topK: 2 });
  assert.equal(qRes.hits[0].ptr, 'corpus:rbq_demo#p=00003');
  assert.equal(qRes.hits[0].score, 1);

  // 主动换出内存后校验磁盘完整性通过
  assert.equal(mmu.evictFromMemory('rbq_demo'), true);
  assert.equal(mmu.verifyDiskIntegrity('rbq_demo').ok, true);

  // 篡改磁盘缓存的 1 个 payload 字节，冷重载必须 fail-closed 抛出 VCTX_INDEX_CORRUPTED
  const cacheFile = path.join(cacheDir, 'rbq_demo.rbqcache');
  const raw = fs.readFileSync(cacheFile);
  raw[raw.length - 1] ^= 0x01;
  fs.writeFileSync(cacheFile, raw);

  assert.throws(
    () => mmu.switchCorpus('rbq_demo'),
    (err) => err.code === MMU_ERROR_CODES.INDEX_CORRUPTED
  );

  // corpusId 路径穿越防护
  assert.throws(
    () => mmu.putIndex('../escape', { quantizedVectors: Buffer.alloc(16) }),
    (err) => err.code === CODES.PTR_MALFORMED
  );
  assert.throws(
    () => mmu.switchCorpus('..\\escape'),
    (err) => err.code === CODES.PTR_MALFORMED
  );
});
