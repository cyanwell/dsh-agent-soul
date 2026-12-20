import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { monitorEventLoopDelay, performance } from 'node:perf_hooks';
import { setTimeout as delay } from 'node:timers/promises';
import test from 'node:test';
import { buildSearchText, openMetaStore, registerEchoVectorModel } from '../src/db/index.mjs';
import { createReflexArcEngine } from '../src/db/echo-reflex.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { openVectorsStore } from '../src/db/vectors-store.mjs';
import { putWindowVectors } from '../src/db/echo-windows.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { createEchoEmbedderManager } from '../src/memory/echo-embedder-manager.mjs';
import { EMBEDDER_PROFILES } from '../tools/echo-embed.mjs';

test('写锁持续持有时反射召回及时降级且事件循环延迟小于 200 ms', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wave0-reflex-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  const writer = openMetaStore({ path: dbPath });
  t.after(() => { writer.close(); fs.rmSync(dir, { recursive: true, force: true }); });
  writer.migrate();
  // An exclusive writer in rollback mode blocks new readers deterministically.
  writer.db.exec('PRAGMA journal_mode = DELETE');
  writer.db.prepare(`INSERT INTO mo_ledger (t,type,text,by)
    VALUES (?, 'fact', ?, 'test')`).run('2026-12-12T00:00:00Z', '木槿项目的校对约定是逐段复核。');
  const reader = openMetaStore({ path: dbPath, mode: 'readonly' });
  const engine = createReflexArcEngine({ db: reader.db });
  const query = '木槿项目校对约定';
  const loopDelay = monitorEventLoopDelay({ resolution: 10 });
  try {
    const opts = { enableVector: false, returnAbstainedCandidates: true };
    const direct = await echoHybridSearch(writer.db, query, opts);
    const threaded = await echoHybridSearch(reader.db, query, opts);
    const ptrs = (r) => (r.results.length ? r.results : r.rawCandidates).map((x) => x.ptr).sort();
    assert.ok(ptrs(direct).length > 0);
    assert.deepEqual(ptrs(threaded), ptrs(direct), '同一查询在工作线程内外的门牌应一致');

    const warn = t.mock.method(console, 'warn', () => {});
    loopDelay.enable();
    await delay(30);
    writer.db.exec('BEGIN EXCLUSIVE');
    const started = performance.now();
    try {
      const l1 = await engine.reflexL1(query);
      const l2 = await engine.deepRecallL2(query);
      const elapsedMs = performance.now() - started;
      assert.equal(l1.abstained, true);
      assert.deepEqual(l1.items, []);
      assert.deepEqual(l1.hints, []);
      assert.equal(l1.abstainReason, 'ECHO_QUERY_BUSY');
      assert.equal(l2.abstained, true);
      assert.deepEqual(l2.items, []);
      assert.equal(l2.abstainReason, 'ECHO_QUERY_BUSY');
      assert.ok(elapsedMs < 1000, `两次召回必须在 1000 ms 内降级，实测 ${elapsedMs.toFixed(1)} ms`);
      assert.equal(warn.mock.calls.filter((c) => /ECHO_QUERY_BUSY/.test(c.arguments[0])).length, 2);
      assert.equal(writer.db.isTransaction, true);
      await delay(30);
      const delayMs = loopDelay.max / 1e6;
      assert.ok(delayMs <= 200, `事件循环最大延迟 ${delayMs.toFixed(1)} ms`);
      t.diagnostic(`锁仍持有，L1/L2 空召回合计 ${elapsedMs.toFixed(1)} ms，事件循环最大延迟 ${delayMs.toFixed(1)} ms`);
    } finally {
      writer.db.exec('ROLLBACK');
    }
    assert.deepEqual(ptrs(await echoHybridSearch(reader.db, query, opts)), ptrs(direct), '释放写锁后召回应恢复');
  } finally {
    loopDelay.disable();
    engine.dispose();
    reader.close();
  }
});

async function assertKernelDegrades(t, kernel, lockedDb, query, label, recallOptions = {}) {
  const warn = t.mock.method(console, 'warn', () => {});
  const loopDelay = monitorEventLoopDelay({ resolution: 10 });
  loopDelay.enable();
  await delay(30);
  lockedDb.exec('BEGIN EXCLUSIVE');
  const started = performance.now();
  try {
    const timer = delay(50).then(() => performance.now() - started);
    const result = await kernel.recall({ query, ...recallOptions });
    const elapsed = performance.now() - started;
    const timerMs = await timer;
    const delayMs = loopDelay.max / 1e6;
    assert.equal(lockedDb.isTransaction, true, '计时和召回期间一直持有写锁');
    assert.ok(timerMs < 200, `50 ms 定时器实测 ${timerMs.toFixed(1)} ms`);
    assert.ok(delayMs < 200, `事件循环最大延迟 ${delayMs.toFixed(1)} ms`);
    assert.ok(elapsed < 200, `降级召回实测 ${elapsed.toFixed(1)} ms`);
    assert.equal(result.ok, true);
    assert.equal(result.stage, 'DEGRADED');
    assert.equal(result.abstained, true);
    assert.equal(result.abstainReason, 'ECHO_QUERY_BUSY');
    assert.deepEqual(result.results, []);
    assert.equal(warn.mock.calls.filter((c) => /ECHO_QUERY_BUSY/.test(c.arguments[0])).length, 1);
    t.diagnostic(`${label}，50 ms 定时器实测 ${timerMs.toFixed(1)} ms，空召回 ${elapsed.toFixed(1)} ms，事件循环最大延迟 ${delayMs.toFixed(1)} ms`);
  } finally {
    lockedDb.exec('ROLLBACK');
    loopDelay.disable();
    warn.mock.restore();
  }
}

function seedRecallWord(db, dir) {
  const query = 'WAVE_FIXTURE 校对约定';
  const content = '木槿项目的 WAVE_FIXTURE 校对约定是逐段复核，每完成一段就与原稿比对一次。';
  const hash = createHash('sha256').update(content).digest('hex');
  const stamp = '2026-12-12T00:00:00Z';
  const source = 'wave-fixture';
  db.prepare(`INSERT INTO echo_index_sources
    (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,
     summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)
    VALUES (?, ?, 'v4', 'log', 1, 'committed', 1, '{}', 1, 0, 1, ?, 100, ?, ?, 'test')
  `).run(source, path.join(dir, 'fixture.jsonl').split(path.sep).join('/'), hash, stamp, stamp);
  const row = db.prepare(`INSERT INTO echo_words
    (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)
    VALUES (?,0,1,?,'wave-fixture','test',1,1,'fixture.jsonl','assistant','message',?,0,?,?,'dialogue')
  `).run(source, stamp, content.length, content, hash);
  db.prepare('INSERT INTO echo_words_fts (rowid,search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?,?)')
    .run(row.lastInsertRowid, buildSearchText(content).searchText, content, source, 0, 'wave-fixture', 1);
  return { source, query, content, hash };
}

test('完整 recall 冷启动遇元数据库独占锁时按时降级，解锁后恢复召回', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wave0-cold-recall-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  const writer = openMetaStore({ path: dbPath });
  const kernel = createEchoMemoryKernel({ resolveMetaPath: () => dbPath });
  t.after(() => { kernel.close(); writer.close(); fs.rmSync(dir, { recursive: true, force: true }); });
  writer.migrate();
  writer.db.exec('PRAGMA journal_mode = DELETE');
  const { query } = seedRecallWord(writer.db, dir);

  await assertKernelDegrades(t, kernel, writer.db, query, '元数据库冷启动');
  const restored = await kernel.recall({ query });
  assert.equal(restored.abstained, false);
  assert.deepEqual(restored.results.map((item) => item.ptr), ['log:wave-fixture#seq=1']);
  await assertKernelDegrades(t, kernel, writer.db, query, '元数据库热启动');
  assert.deepEqual((await kernel.recall({ query })).results.map((item) => item.ptr), ['log:wave-fixture#seq=1']);

  const addLedger = writer.db.prepare("INSERT INTO mo_ledger (t,type,text,by,actor_session,ref) VALUES (?, ?, ?, 'fixture', 'fixture-lead', 'log:wave-fixture#seq=1')");
  addLedger.run('2026-12-12T00:00:00Z', 'lead', '第 1 代测试账本主导');
  const pinned = addLedger.run('2026-12-12T00:00:00Z', 'promise', '必须遵守 PHOTON_LIMIT 配额。').lastInsertRowid;
  const freshKernel = createEchoMemoryKernel({ resolveMetaPath: () => dbPath });
  try {
    const l0 = await freshKernel.recall({ query: 'PHOTON_LIMIT 配额', stage: 'L0' });
    assert.deepEqual(l0.results.map((item) => item.ptr), ['墨:' + pinned], '工作线程构建的 L0 索引可直接命中硬约束');
  } finally { freshKernel.close(); }
});

test('完整 recall 自动选择分库模型时遇锁降级，解锁后加载 1024 维模型并恢复门牌', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wave0-model-recall-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  const vectorPath = path.join(dir, 'vectors.sqlite');
  const meta = openMetaStore({ path: dbPath });
  const vec = openVectorsStore(vectorPath);
  const modelLoads = [];
  const tier = 'qwen3-0.6b';
  const profile = EMBEDDER_PROFILES[tier];
  const modelsRoot = path.join(dir, 'models');
  const dataDir = path.join(dir, 'data');
  const modelDir = path.join(modelsRoot, profile.dirName);
  fs.mkdirSync(path.dirname(path.join(modelDir, profile.onnxFile)), { recursive: true });
  fs.mkdirSync(dataDir, { recursive: true });
  fs.writeFileSync(path.join(modelDir, profile.onnxFile), 'synthetic fixture weights');
  fs.writeFileSync(path.join(modelDir, 'tokenizer.json'), '{}');
  fs.writeFileSync(path.join(modelDir, 'config.json'), JSON.stringify({ hidden_size: profile.dimension }));
  const manager = createEchoEmbedderManager({ dataDir, modelsRoot, dbPath });
  const vector = new Float32Array(profile.dimension);
  vector[0] = 1;
  const kernel = createEchoMemoryKernel({
    resolveMetaPath: () => dbPath,
    embedderManager: manager,
    embedderFactory: async (selectedTier) => {
      modelLoads.push(selectedTier);
      return { tier: selectedTier, dimension: profile.dimension, modelId: profile.modelId, embedQueries: async () => [{ vector }] };
    },
  });
  t.after(() => { kernel.close(); vec.close(); meta.close(); fs.rmSync(dir, { recursive: true, force: true }); });
  meta.migrate();
  vec.db.exec('PRAGMA journal_mode = DELETE');
  const { source, query, content, hash } = seedRecallWord(meta.db, dir);
  const { modelKey } = registerEchoVectorModel(meta.db, {
    modelId: profile.modelId, revision: 'fixture', modelSha256: hash, dimension: profile.dimension,
    maxSeqLength: 512, tokenizerSpec: '{}', preprocessSpec: '{"granularity":"sentence-window"}',
    poolingSpec: '{}', normalize: true,
  }, { vectorDb: vec.db });
  assert.equal(putWindowVectors(meta.db, source, modelKey, profile.dimension, [
    { wordOrd: 0, windowOrd: 0, charStart: 0, charEnd: content.length, text: content, sourceContentHash: hash, vector },
  ], { vectorDb: vec.db }).written, 1);
  assert.equal(manager.activateTier({ tier, db: meta.db }).effectiveSearchTier, tier);
  const selectTier = t.mock.method(manager, 'getEffectiveSearchTier');
  const explicitReader = openVectorsStore(vectorPath, { readOnly: true, timeoutMs: 5000 });
  try {
    await assertKernelDegrades(t, kernel, vec.db, query, '自动发现的向量分库');
    await assertKernelDegrades(t, kernel, vec.db, query, '调用方传入的向量分库', { vectorDb: explicitReader.db });
    assert.equal(explicitReader.db.prepare('PRAGMA busy_timeout').get().timeout, 5000);
    assert.equal(selectTier.mock.callCount(), 0, '锁冲突不会进入自动模型探测或误触发模型回落');
    assert.deepEqual(modelLoads, []);

    const clear = await kernel.recall({query});
    assert.equal(clear.abstained,false);
    assert.equal(clear.channels.vector.role,'off');
    assert.deepEqual(modelLoads,[],'a complete typed match must not cold-load an ONNX model');
    // This test exercises the vector DB. Explicitly request the full vector path
    // since exact identifiers can now be satisfied by FTS alone.
    const restored = await kernel.recall({ query, evidenceRoute:'hybrid' });
    assert.equal(restored.abstained, false);
    assert.deepEqual(restored.results.map((item) => item.ptr), ['log:wave-fixture#seq=1']);
    assert.equal(restored.channels.vector.dimension, 1024);
    assert.equal(restored.channels.vector.modelKey, modelKey);
    assert.ok(restored.channels.vector.count > 0);
    assert.equal(selectTier.mock.callCount(), 2);
    assert.deepEqual(modelLoads, [tier]);
    t.diagnostic('解锁后自动选择 Qwen3 1024 维分库模型，向量命中且门牌恢复');
  } finally {
    explicitReader.close();
  }
});
