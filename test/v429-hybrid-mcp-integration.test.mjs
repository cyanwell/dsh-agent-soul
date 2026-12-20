import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import { openMetaStore, registerEchoVectorModel, buildSearchText } from '../src/db/index.mjs';
import { putWindowVectors } from '../src/db/echo-windows.mjs';
import { echoHybridSearch, resolveRelationalMode } from '../src/db/echo-hybrid-search.mjs';
import { supersedeLedgerEntry } from '../src/db/ledger-service.mjs';
import {
  callTool,
  TOOLS,
  closeEchoReaders,
  setMcpToolDeps,
} from '../src/adapters/mcp-tools.mjs';
import {
  registerNativePressureReader,
  clearNativePressureReaders,
} from '../src/organs/context.mjs';

const sha256 = (s) => createHash('sha256').update(String(s)).digest('hex');

const BGE_FP = Object.freeze({
  modelId: 'BAAI/bge-small-zh-v1.5',
  modelRevision: 'local-bundled-unpinned',
  transformersVersion: '4.3.2',
  modelSha256: '15b717c382bcb518ba457b93ea6850ede7f4f1cd8937454aa06972366cd19bcc',
  tokenizerSha256: '48cea5d44424912a6fd1ea647bf4fe50b55ab8b1e5879c3275f80e339e8fae26',
  configSha256: 'd4193ead3a810fd694fa8a31d7fc72fbaebc0668b603e398734bf2f6538ff42f',
  dimension: 512,
  dtype: 'q8',
  pooling: 'mean',
  normalized: true,
  queryPrefix: '为这个句子生成表示以用于检索相关文章：',
  documentPrefix: '',
  maxInputChars: 1000,
  truncation: 'slice-code-units-before-tokenization',
});

const QWEN_FP = Object.freeze({
  modelId: 'onnx-community/Qwen3-Embedding-0.6B-ONNX',
  modelRevision: 'local-ondemand-int8',
  transformersVersion: '4.3.2',
  modelSha256: 'a'.repeat(64),
  tokenizerSha256: 'b'.repeat(64),
  configSha256: 'c'.repeat(64),
  dimension: 1024,
  dtype: 'int8',
  pooling: 'last_token',
  normalized: true,
  queryPrefix: 'Instruct: Given a query, retrieve relevant passages\nQuery: ',
  documentPrefix: '',
  maxInputChars: 1500,
  truncation: 'slice-code-units-before-tokenization',
});

function windowSpecFromFp(fp) {
  return {
    modelId: fp.modelId,
    revision: fp.modelRevision,
    modelSha256: fp.modelSha256,
    tokenizerSpec: JSON.stringify({ sha256: fp.tokenizerSha256, configSha256: fp.configSha256 }),
    preprocessSpec: JSON.stringify({
      queryPrefix: fp.queryPrefix,
      documentPrefix: fp.documentPrefix,
      maxInputChars: fp.maxInputChars,
      truncation: fp.truncation,
      granularity: 'sentence-window',
    }),
    poolingSpec: JSON.stringify({ pooling: fp.pooling, dtype: fp.dtype }),
    normalize: fp.normalized,
    dimension: fp.dimension,
    maxSeqLength: fp.maxInputChars,
  };
}

function makeUnitVec(dim, activeIndices, weights = null) {
  const v = new Float32Array(dim);
  activeIndices.forEach((idx, i) => {
    v[idx % dim] = weights ? weights[i] : 1;
  });
  let ss = 0;
  for (let i = 0; i < dim; i += 1) ss += v[i] * v[i];
  const inv = ss > 0 ? 1 / Math.sqrt(ss) : 1;
  for (let i = 0; i < dim; i += 1) v[i] *= inv;
  return v;
}

function createEchoFixture(prefix = 'v429-integ-') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  const dbPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  return { dir, dbPath, store };
}

function seedEchoSource(db, {
  echoSourceId,
  namespace = 'log',
  sourcePath = null,
  cursorJson = '{}',
  words = [],
}) {
  const now = '2026-12-16T06:00:00.000Z';
  const gen = 1;
  const srcSha = sha256(`src:${echoSourceId}:${words.length}`);
  db.prepare(
    'INSERT INTO echo_index_sources '
    + '(echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json, words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer) '
    + 'VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0, 0, ?, 1024, ?, ?, ?)',
  ).run(
    echoSourceId,
    sourcePath || `/tmp/${echoSourceId}.jsonl`,
    'v4',
    namespace,
    gen,
    'committed',
    words.length,
    cursorJson,
    words.length,
    srcSha,
    now,
    now,
    'test-v429',
  );
  db.prepare(
    'INSERT INTO echo_source_builds '
    + '(echo_source_id, generation, source_sha256, source_bytes, words_count, summaries_count, src_seq_count, cursor_seq, cursor_json, built_at, imported_at, importer) '
    + 'VALUES (?, ?, ?, 1024, ?, 0, 0, ?, ?, ?, ?, ?)',
  ).run(
    echoSourceId,
    gen,
    srcSha,
    words.length,
    words.length,
    cursorJson,
    now,
    now,
    'test-v429',
  );

  const insWord = db.prepare(
    'INSERT INTO echo_words (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class) '
    + 'VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?)',
  );
  const insFts = db.prepare(
    'INSERT INTO echo_words_fts (search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?)',
  );

  const hashes = new Map();
  for (let i = 0; i < words.length; i += 1) {
    const w = words[i];
    const ord = w.wordOrd ?? i;
    const text = String(w.text || '');
    const hash = sha256(`${echoSourceId}:${ord}:${text}`);
    const contentClass = w.contentClass || 'dialogue';
    insWord.run(
      echoSourceId,
      ord,
      ord + 1,
      w.t || '2026-12-16T05:00:00.000Z',
      w.session || 'sess-main',
      w.ws || 'ws-main',
      w.seq ?? (ord + 1),
      ord + 1,
      'main',
      w.role || 'user',
      'message',
      text.length,
      text,
      hash,
      contentClass,
    );
    const built = buildSearchText(text);
    insFts.run(built.searchText, text, echoSourceId, ord, w.session || 'sess-main', w.seq ?? (ord + 1));
    hashes.set(ord, hash);
  }
  return { hashes };
}

function withIsolatedMetaDb(dbPath, fn) {
  const prevMeta = process.env.AGENT_SOUL_META_DB;
  const prevGraph = process.env.SOUL_ECHO_GRAPH;
  process.env.AGENT_SOUL_META_DB = dbPath;
  process.env.SOUL_ECHO_GRAPH = path.join(path.dirname(dbPath), 'echo-graph.db');
  closeEchoReaders();
  return Promise.resolve()
    .then(fn)
    .finally(() => {
      closeEchoReaders();
      setMcpToolDeps({});
      if (prevMeta === undefined) delete process.env.AGENT_SOUL_META_DB;
      else process.env.AGENT_SOUL_META_DB = prevMeta;
      if (prevGraph === undefined) delete process.env.SOUL_ECHO_GRAPH;
      else process.env.SOUL_ECHO_GRAPH = prevGraph;
    });
}

test('1. soul_echo_search(fts) runs via Worker without blocking main thread & forwards soft-OR fallback fields', async (t) => {
  const fx = createEchoFixture('v429-fts-worker-');
  t.after(() => {
    try { fx.store.close(); } catch {}
    fs.rmSync(fx.dir, { recursive: true, force: true });
  });

  seedEchoSource(fx.store.db, {
    echoSourceId: 'src-fts',
    words: [
      { wordOrd: 0, seq: 1, text: '玄武引擎量子共振校准在凌晨完成。' },
      { wordOrd: 1, seq: 2, text: '青龙面板散热风扇温度正常。' },
    ],
  });

  await withIsolatedMetaDb(fx.dbPath, async () => {
    // 精确命中
    const rawExact = await callTool('soul_echo_search', {
      mode: 'fts',
      query: '玄武引擎',
      limit: 10,
      timeoutMs: 3000,
    });
    const exact = JSON.parse(rawExact);
    assert.equal(exact.ok, true);
    assert.equal(exact.timedOut, false);
    assert.equal(typeof exact.matchCountComplete, 'boolean');
    assert.ok(exact.fallback && exact.fallback.used === false);
    assert.equal(exact.results.length, 1);
    assert.match(exact.results[0].snippet, /玄武引擎/);

    // 严格 AND 0 命中触发软 OR 降级
    const rawSoft = await callTool('soul_echo_search', {
      mode: 'fts',
      query: '玄武引擎 不存在的火星词语',
      limit: 10,
    });
    const soft = JSON.parse(rawSoft);
    assert.equal(soft.ok, true);
    assert.equal(soft.timedOut, false);
    assert.ok(soft.fallback && soft.fallback.used === true, 'expected soft-OR fallback to activate');
    assert.ok(soft.results.length >= 1, 'expected soft-OR to recover partial match');
    assert.match(soft.note, /软 OR 降级/);
  });
});

test('2. soul_echo_semantic_search smoothly degrades to window-vector MaxSim+0.15*Top2 aggregation when word vectors are missing', async (t) => {
  const fx = createEchoFixture('v429-sem-fallback-');
  t.after(() => {
    try { fx.store.close(); } catch {}
    fs.rmSync(fx.dir, { recursive: true, force: true });
  });

  const { hashes } = seedEchoSource(fx.store.db, {
    echoSourceId: 'src-dsh',
    words: [
      { wordOrd: 0, seq: 10, text: '第一句关于星轨定位。第二句同样强关联星轨定位。' },
      { wordOrd: 1, seq: 11, text: '只有单句高度接近星轨定位。' },
      { wordOrd: 2, seq: 12, text: '这是被注入的模板上下文。', contentClass: 'injection' },
    ],
  });
  seedEchoSource(fx.store.db, {
    echoSourceId: 'src-empty-all',
    words: [{ wordOrd: 0, seq: 1, text: '没有任何向量的源。' }],
  });

  const winModel = registerEchoVectorModel(fx.store.db, windowSpecFromFp(BGE_FP), { preferMetaOnly: true });
  const qVec = makeUnitVec(512, [0]);
  // word 0 has 2 windows with cos 0.8 and 0.6 -> MaxSim + 0.15*Top2 = 0.8 + 0.09 = 0.89
  // word 1 has 1 window with cos 0.85 -> single window = 0.85
  // so MaxSim+Top2 ranks word 0 (0.89) strictly above word 1 (0.85)!
  const v080 = makeUnitVec(512, [0, 1], [0.8, 0.6]);
  const v060 = makeUnitVec(512, [0, 2], [0.6, 0.8]);
  const v085 = makeUnitVec(512, [0, 3], [0.85, Math.sqrt(1 - 0.85 * 0.85)]);
  const v099 = makeUnitVec(512, [0, 4], [0.99, Math.sqrt(1 - 0.99 * 0.99)]);

  putWindowVectors(fx.store.db, 'src-dsh', winModel.modelKey, 512, [
    { wordOrd: 0, windowOrd: 0, charStart: 0, charEnd: 10, text: '第一句关于星轨定位。', sourceContentHash: hashes.get(0), vector: v080 },
    { wordOrd: 0, windowOrd: 1, charStart: 10, charEnd: 23, text: '第二句同样强关联星轨定位。', sourceContentHash: hashes.get(0), vector: v060 },
    { wordOrd: 1, windowOrd: 0, charStart: 0, charEnd: 13, text: '只有单句高度接近星轨定位。', sourceContentHash: hashes.get(1), vector: v085 },
    { wordOrd: 2, windowOrd: 0, charStart: 0, charEnd: 12, text: '这是被注入的模板上下文。', sourceContentHash: hashes.get(2), vector: v099 },
  ], { preferMetaOnly: true });

  await withIsolatedMetaDb(fx.dbPath, async () => {
    const mockBge = {
      dimension: 512,
      fingerprint: BGE_FP,
      embedQueries: async () => [{ vector: qVec }],
    };
    setMcpToolDeps({
      bgeEmbedder: mockBge,
      embedderForTier: async (tier) => (tier === 'bge-small-zh' ? mockBge : null),
    });

    const raw = await callTool('soul_echo_semantic_search', {
      query: '星轨定位',
      echoSourceId: 'src-dsh',
      limit: 5,
    });
    const res = JSON.parse(raw);
    assert.equal(res.ok, true);
    assert.equal(res.semantic, true);
    assert.equal(res.fallback, 'window-vector-aggregation');
    assert.equal(res.fallbackReason, 'MODEL_UNAVAILABLE');
    assert.equal(res.embedderTier, 'bge-small-zh');
    assert.equal(res.modelKey, winModel.modelKey);
    // 默认过滤 injection，仅返回 word 0 & word 1，且 word 0 (0.89) > word 1 (0.85)
    assert.equal(res.results.length, 2);
    assert.equal(res.results[0].ptr, 'log:sess-main#seq=10');
    assert.ok(Math.abs(res.results[0].score - 0.89) < 1e-4, `expected ~0.89, got ${res.results[0].score}`);
    assert.equal(res.results[1].ptr, 'log:sess-main#seq=11');
    assert.ok(Math.abs(res.results[1].score - 0.85) < 1e-4, `expected ~0.85, got ${res.results[1].score}`);

    // 连句窗向量也没有的源：fail-closed 返回原错，绝不伪造结果
    const rawEmpty = await callTool('soul_echo_semantic_search', {
      query: '星轨定位',
      echoSourceId: 'src-empty-all',
    });
    const emptyRes = JSON.parse(rawEmpty);
    assert.equal(emptyRes.ok, false);
    assert.equal(emptyRes.code, 'MODEL_UNAVAILABLE');
    assert.deepEqual(emptyRes.results, []);
  });
});

test('3. soul_echo_window_search auto-falls back from empty primary 1024d tier to covered 512d model & forwards includeNonDialogue', async (t) => {
  const fx = createEchoFixture('v429-win-fallback-');
  t.after(() => {
    try { fx.store.close(); } catch {}
    fs.rmSync(fx.dir, { recursive: true, force: true });
  });

  const { hashes } = seedEchoSource(fx.store.db, {
    echoSourceId: 'dsh',
    words: [
      { wordOrd: 0, seq: 1, text: '正常对话：512维窗救活了 dsh 源。', contentClass: 'dialogue' },
      { wordOrd: 1, seq: 2, text: '系统注入提示词块', contentClass: 'injection' },
    ],
  });

  const model1024 = registerEchoVectorModel(fx.store.db, windowSpecFromFp(QWEN_FP), { preferMetaOnly: true });
  const model512 = registerEchoVectorModel(fx.store.db, windowSpecFromFp(BGE_FP), { preferMetaOnly: true });
  assert.ok(model1024.modelKey && model512.modelKey);

  // dsh 仅写入 512d 窗，1024d 窗为空
  putWindowVectors(fx.store.db, 'dsh', model512.modelKey, 512, [
    { wordOrd: 0, windowOrd: 0, charStart: 0, charEnd: 16, text: '正常对话：512维窗救活了 dsh 源。', sourceContentHash: hashes.get(0), vector: makeUnitVec(512, [5], [0.9]) },
    { wordOrd: 1, windowOrd: 0, charStart: 0, charEnd: 8, text: '系统注入提示词块', sourceContentHash: hashes.get(1), vector: makeUnitVec(512, [5], [1.0]) },
  ], { preferMetaOnly: true });

  // 验证 schema 声明了 includeNonDialogue
  const winSchema = TOOLS.find((x) => x.name === 'soul_echo_window_search');
  assert.ok(winSchema?.inputSchema?.properties?.includeNonDialogue?.type === 'boolean');

  await withIsolatedMetaDb(fx.dbPath, async () => {
    const mockQwen = { dimension: 1024, fingerprint: QWEN_FP, embedQueries: async () => [{ vector: makeUnitVec(1024, [5]) }] };
    const mockBge = { dimension: 512, fingerprint: BGE_FP, embedQueries: async () => [{ vector: makeUnitVec(512, [5]) }] };
    setMcpToolDeps({
      embedderManager: { getEffectiveSearchTier: () => 'qwen3-0.6b' },
      embedderForTier: async (tier) => (tier === 'qwen3-0.6b' ? mockQwen : mockBge),
    });

    // 默认 includeNonDialogue=false：自动从 qwen3-0.6b 回落到 bge-small-zh，且屏蔽 injection 窗
    const rawDefault = await callTool('soul_echo_window_search', {
      query: '救活 dsh',
      echoSourceId: 'dsh',
      limit: 10,
    });
    const resDefault = JSON.parse(rawDefault);
    assert.equal(resDefault.ok, true);
    assert.equal(resDefault.fallbackFromTier, 'qwen3-0.6b');
    assert.equal(resDefault.embedderTier, 'bge-small-zh');
    assert.equal(resDefault.modelKey, model512.modelKey);
    assert.equal(resDefault.results.length, 1);
    assert.equal(resDefault.results[0].ptr, 'log:sess-main#seq=1');

    // includeNonDialogue=true：同时召回 injection 窗
    const rawAll = await callTool('soul_echo_window_search', {
      query: '救活 dsh',
      echoSourceId: 'dsh',
      limit: 10,
      includeNonDialogue: true,
    });
    const resAll = JSON.parse(rawAll);
    assert.equal(resAll.ok, true);
    assert.equal(resAll.results.length, 2);
  });
});

test('4. soul_echo_graph forwards includeNonDialogue & declares schema', async (t) => {
  const fx = createEchoFixture('v429-graph-nondlg-');
  t.after(() => {
    try { fx.store.close(); } catch {}
    fs.rmSync(fx.dir, { recursive: true, force: true });
  });

  seedEchoSource(fx.store.db, {
    echoSourceId: 'src-g',
    words: [
      { wordOrd: 0, seq: 1, text: '天玑图谱验证对话原句。', contentClass: 'dialogue' },
      { wordOrd: 1, seq: 2, text: '天玑图谱验证系统注入段落。', contentClass: 'injection' },
    ],
  });

  const graphSchema = TOOLS.find((x) => x.name === 'soul_echo_graph');
  assert.ok(graphSchema?.inputSchema?.properties?.includeNonDialogue?.type === 'boolean');

  await withIsolatedMetaDb(fx.dbPath, async () => {
    const rawDefault = await callTool('soul_echo_graph', {
      query: '天玑图谱验证',
      echoSourceId: 'src-g',
      limit: 10,
    });
    const resDefault = JSON.parse(rawDefault);
    assert.equal(resDefault.ok, true);
    assert.equal(resDefault.results.length, 1);
    assert.equal(resDefault.results[0].seq, 1);

    const rawInc = await callTool('soul_echo_graph', {
      query: '天玑图谱验证',
      echoSourceId: 'src-g',
      limit: 10,
      includeNonDialogue: true,
    });
    const resInc = JSON.parse(rawInc);
    assert.equal(resInc.ok, true);
    assert.equal(resInc.results.length, 2);
  });
});

test('5. soul_echo_stats strips bloated cursorJson by default and includes it when includeCursorJson=true', async (t) => {
  const fx = createEchoFixture('v429-stats-cursor-');
  t.after(() => {
    try { fx.store.close(); } catch {}
    fs.rmSync(fx.dir, { recursive: true, force: true });
  });

  const hugeCursor = JSON.stringify({ seq: 1, files: { 'a.jsonl': 'x'.repeat(120_000) } });
  seedEchoSource(fx.store.db, {
    echoSourceId: 'src-huge-cursor',
    cursorJson: hugeCursor,
    words: [{ wordOrd: 0, seq: 1, text: '测试游标裁剪。' }],
  });

  const statsSchema = TOOLS.find((x) => x.name === 'soul_echo_stats');
  assert.ok(statsSchema?.inputSchema?.properties?.includeCursorJson?.type === 'boolean');

  await withIsolatedMetaDb(fx.dbPath, async () => {
    const rawDefault = await callTool('soul_echo_stats', {});
    assert.ok(rawDefault.length < 20_000, `expected stripped payload < 20KB, got ${rawDefault.length}`);
    const parsedDefault = JSON.parse(rawDefault);
    assert.equal(parsedDefault.ok, true);
    assert.equal(parsedDefault.sources[0].cursorJson, undefined);

    const rawFull = await callTool('soul_echo_stats', { includeCursorJson: true });
    assert.ok(rawFull.length > 100_000, `expected full cursorJson payload > 100KB, got ${rawFull.length}`);
    const parsedFull = JSON.parse(rawFull);
    assert.equal(parsedFull.ok, true);
    assert.equal(parsedFull.sources[0].cursorJson, hugeCursor);
  });
});

test('6. soul_context prioritizes nativePressure for native s_* sessions (provider_usage & local_budget_estimate)', async (t) => {
  clearNativePressureReaders();
  t.after(() => clearNativePressureReaders());

  // 6a. provider_usage
  const disposeUsage = registerNativePressureReader((sid) => {
    if (sid !== 's_native_usage_01') return null;
    return {
      engineSnapshot: {
        contextWindow: 200000,
        usage: { inputTokens: 43210, cacheReadTokens: 12000, cacheHitRatio: 0.28 },
        updatedAt: '2026-12-16T06:00:00.000Z',
      },
      budget: { calibratedTotalTokens: 50000, contextWindow: 200000 },
    };
  });
  try {
    const textUsage = await callTool('soul_context', { session: 's_native_usage_01' });
    assert.match(textUsage, /43210 tokens \/ 200000/);
    assert.match(textUsage, /原生引擎实测（provider usage\.inputTokens）/);
  } finally {
    disposeUsage();
  }

  // 6b. local_budget_estimate
  const disposeBudget = registerNativePressureReader((sid) => {
    if (sid !== 's_native_budget_02') return null;
    return {
      engineSnapshot: null,
      budget: { calibratedTotalTokens: 67890, contextWindow: 262144, budgetTokens: 200000 },
    };
  });
  try {
    const textBudget = await callTool('soul_context', { session: 's_native_budget_02' });
    assert.match(textBudget, /67890 tokens \/ 262144/);
    assert.match(textBudget, /原生本地预算校准估算（calibratedTotalTokens）/);
  } finally {
    disposeBudget();
  }
});

test('7. echoHybridSearch per-source 512d fallback rescues dsh without breaking dimension gate, and relationalMode off/shadow/on preserves evidenceScore & structuredClone', async (t) => {
  const fx = createEchoFixture('v429-hybrid-total-');
  t.after(() => {
    try { fx.store.close(); } catch {}
    fs.rmSync(fx.dir, { recursive: true, force: true });
  });

  const { hashes: h1024 } = seedEchoSource(fx.store.db, {
    echoSourceId: 'src-1024',
    namespace: 'v4log',
    words: [
      { wordOrd: 0, seq: 1, text: '北极星调度器现已切到 9090 端口。', contentClass: 'dialogue' },
      { wordOrd: 1, seq: 2, text: '北极星调度器系统注入块。', contentClass: 'injection' },
    ],
  });
  const { hashes: h512 } = seedEchoSource(fx.store.db, {
    echoSourceId: 'dsh',
    namespace: 'log',
    words: [
      { wordOrd: 0, seq: 10, text: '昔日 DSH 记忆里记录着北极星调度器的旧约定。', contentClass: 'dialogue' },
    ],
  });

  const m1024 = registerEchoVectorModel(fx.store.db, windowSpecFromFp(QWEN_FP), { preferMetaOnly: true });
  const m512 = registerEchoVectorModel(fx.store.db, windowSpecFromFp(BGE_FP), { preferMetaOnly: true });

  putWindowVectors(fx.store.db, 'src-1024', m1024.modelKey, 1024, [
    { wordOrd: 0, windowOrd: 0, charStart: 0, charEnd: 18, text: '北极星调度器现已切到 9090 端口。', sourceContentHash: h1024.get(0), vector: makeUnitVec(1024, [7], [1.0]) },
    { wordOrd: 1, windowOrd: 0, charStart: 0, charEnd: 12, text: '北极星调度器系统注入块。', sourceContentHash: h1024.get(1), vector: makeUnitVec(1024, [7], [1.0]) },
  ], { preferMetaOnly: true });
  putWindowVectors(fx.store.db, 'dsh', m512.modelKey, 512, [
    { wordOrd: 0, windowOrd: 0, charStart: 0, charEnd: 22, text: '昔日 DSH 记忆里记录着北极星调度器的旧约定。', sourceContentHash: h512.get(0), vector: makeUnitVec(512, [7], [1.0]) },
  ], { preferMetaOnly: true });

  const emb1024 = {
    dimension: 1024,
    fingerprint: QWEN_FP,
    embedQueries: async () => [{ vector: makeUnitVec(1024, [7]) }],
  };
  let fallbackEmbedCalls = 0;
  const emb512 = {
    dimension: 512,
    fingerprint: BGE_FP,
    embedQueries: async () => {
      fallbackEmbedCalls += 1;
      return [{ vector: makeUnitVec(512, [7]) }];
    },
  };

  // 7a. 未提供跨维 fallback embedder：严守维度门禁，dsh 留在 skippedEmptySources
  const strictRes = await echoHybridSearch(fx.store.db, '北极星调度器', {
    embedder: emb1024,
    preferMetaOnly: true,
    disableTernary: true,
  });
  assert.deepEqual(strictRes.channels.vector.coveredSources, ['src-1024']);
  assert.deepEqual(strictRes.channels.vector.skippedEmptySources, ['dsh']);
  assert.equal(strictRes.relationalRerank, undefined, 'default relationalMode=off must not attach relationalRerank');

  // 7b. 提供 resolveEmbedderForModel：dsh 512d 源被救活，且 512d query 只编码 1 次
  const rescuedRes = await echoHybridSearch(fx.store.db, '北极星调度器', {
    embedder: emb1024,
    resolveEmbedderForModel: async (meta) => (meta.dimension === 512 ? emb512 : null),
    preferMetaOnly: true,
    disableTernary: true,
  });
  assert.equal(fallbackEmbedCalls, 1);
  assert.deepEqual(rescuedRes.channels.vector.coveredSources.sort(), ['dsh', 'src-1024']);
  assert.deepEqual(rescuedRes.channels.vector.skippedEmptySources, []);
  assert.equal(rescuedRes.channels.vector.fallbackSources.length, 1);
  assert.equal(rescuedRes.channels.vector.fallbackSources[0].echoSourceId, 'dsh');
  const dshHit = rescuedRes.results.find((r) => r.echoSourceId === 'dsh');
  assert.ok(dshHit, 'expected rescued dsh hit in hybrid results');
  assert.equal(dshHit.fallbackFromModelKey, m1024.modelKey);
  assert.doesNotThrow(() => structuredClone(rescuedRes), 'hybrid payload must be 100% structuredClone-safe');

  // 7b-worker. P0-1 回归：offload: true + resolveEmbedderForModel 必须经 Worker 执行，跨维 512d 经 embedFallback RPC 成功
  let workerFallbackCalls = 0;
  const emb512Worker = {
    dimension: 512,
    fingerprint: BGE_FP,
    embedQueries: async () => {
      workerFallbackCalls += 1;
      return [{ vector: makeUnitVec(512, [7]) }];
    },
  };
  const workerRescued = await echoHybridSearch(fx.store.db, '北极星调度器', {
    offload: true,
    embedder: emb1024,
    resolveEmbedderForModel: async (meta) => (meta.dimension === 512 ? emb512Worker : null),
    preferMetaOnly: true,
    disableTernary: true,
  });
  assert.equal(workerRescued.stageTimings?.workerFallback, false, '带 resolveEmbedderForModel 的 offload 查询必须在 Worker 内运行');
  assert.equal(workerFallbackCalls, 1, '跨维 512d 回落必须经主线程 embedFallback RPC 仅编码 1 次');
  assert.deepEqual(workerRescued.channels.vector.coveredSources.sort(), ['dsh', 'src-1024']);
  assert.deepEqual(workerRescued.channels.vector.skippedEmptySources, []);
  assert.equal(workerRescued.channels.vector.fallbackSources.length, 1);
  assert.equal(workerRescued.channels.vector.fallbackSources[0].echoSourceId, 'dsh');
  assert.ok(workerRescued.results.some((r) => r.echoSourceId === 'dsh'), 'Worker 跨维回落结果应命中 dsh');

  // 7c. relationalMode: 'off' | 'shadow' | 'on' 验证 + evidenceScore/score 不被覆盖 + structuredClone 100% 通过
  assert.equal(resolveRelationalMode({}), 'off');
  assert.equal(resolveRelationalMode({ relationalMode: 'shadow' }), 'shadow');
  assert.equal(resolveRelationalMode({ enableSelfDrivingRelational: true }), 'on');

  const sid = '00000000-0000-4000-8000-000000000429';
  const oldMo = fx.store.appendLedger({
    type: 'fact',
    text: '北极星调度器旧版本使用 8080 端口。',
    t: '2025-01-01T00:00:00.000Z',
    byUser: false,
  }, { sessionId: sid });
  const newMo = fx.store.appendLedger({
    type: 'fact',
    text: '北极星调度器新版本改为 9090 端口。',
    t: '2026-12-16T00:00:00.000Z',
    ref: `墨:${oldMo.rowId}`,
    byUser: false,
  }, { sessionId: sid });
  supersedeLedgerEntry(fx.store.db, {
    oldMoId: oldMo.rowId,
    newMoId: newMo.rowId,
    reason: '端口升级',
    validUntil: '2026-12-16T00:00:00.000Z',
  });

  const qVec4 = new Float32Array([1, 0, 0, 0]);
  const vSupport = new Float32Array([0.98, 0.199, 0, 0]);
  const vDirect = new Float32Array([0.99, 0.141, 0, 0]);
  const injectedVecFn = async () => ({
    results: [
      { ptr: 'v4log:sess-main#seq=1', echoSourceId: 'src-1024', wordOrd: 0, windowOrd: 0, score: 0.90, vector: vDirect },
      { ptr: 'log:sess-main#seq=10', echoSourceId: 'dsh', wordOrd: 0, windowOrd: 0, score: 0.78, vector: vSupport },
    ],
  });

  const offOut = await echoHybridSearch(fx.store.db, '北极星调度器 9090', {
    queryVector: qVec4,
    vectorSearchFn: injectedVecFn,
    relationalMode: 'off',
  });
  const shadowOut = await echoHybridSearch(fx.store.db, '北极星调度器 9090', {
    queryVector: qVec4,
    vectorSearchFn: injectedVecFn,
    relationalMode: 'shadow',
  });
  const onOut = await echoHybridSearch(fx.store.db, '北极星调度器 9090', {
    queryVector: qVec4,
    vectorSearchFn: injectedVecFn,
    relationalMode: 'on',
  });

  assert.equal(offOut.relationalRerank, undefined);
  assert.equal(shadowOut.relationalRerank.mode, 'shadow');
  assert.equal(shadowOut.relationalRerank.applied, false);
  assert.ok(shadowOut.relationalRerank.vectorizedCount >= 2);
  assert.deepEqual(
    shadowOut.results.map((r) => r.key),
    offOut.results.map((r) => r.key),
    'shadow mode must NEVER mutate candidate ordering',
  );

  assert.equal(onOut.relationalRerank.mode, 'on');
  assert.equal(onOut.relationalRerank.applied, true);
  assert.ok(onOut.relationalRerank.vectorizedCount >= 2);
  assert.ok(onOut.relationalRerank.hops >= 1);
  assert.ok(onOut.relationalRerank.rho < 1);

  const offScoreByKey = new Map(offOut.results.map((r) => [r.key, r.score]));
  for (const item of onOut.results) {
    assert.ok(item.retrievalRole === 'direct' || item.retrievalRole === 'relational_support');
    assert.ok(item.relationalProvenance && typeof item.relationalProvenance === 'object');
    assert.equal(typeof item.rankScore, 'number');
    if (offScoreByKey.has(item.key)) {
      assert.equal(item.score, offScoreByKey.get(item.key), 'on mode must NEVER overwrite original item.score');
      assert.equal(item.evidenceScore, offScoreByKey.get(item.key), 'on mode must NEVER pollute evidenceScore');
    }
  }
  assert.doesNotThrow(() => structuredClone(shadowOut), 'shadow payload must pass structuredClone');
  assert.doesNotThrow(() => structuredClone(onOut), 'on payload must pass structuredClone');

  // 7d. 通过 MCP soul_echo_search(mode: 'hybrid') 验证 512d 回落 + relationalMode 透传
  await withIsolatedMetaDb(fx.dbPath, async () => {
    setMcpToolDeps({
      embedderManager: { getEffectiveSearchTier: () => 'qwen3-0.6b' },
      embedderForTier: async (tier) => (tier === 'qwen3-0.6b' ? emb1024 : emb512),
    });
    const rawMcpHybrid = await callTool('soul_echo_search', {
      mode: 'hybrid',
      query: '北极星调度器',
      relationalMode: 'shadow',
    });
    const mcpHybrid = JSON.parse(rawMcpHybrid);
    assert.equal(mcpHybrid.ok, true);
    assert.equal(mcpHybrid.mode, 'hybrid');
    assert.deepEqual(mcpHybrid.channels.vector.coveredSources.sort(), ['dsh', 'src-1024']);
    assert.equal(mcpHybrid.relationalRerank.mode, 'shadow');
  });
});

test('4.3.3 same dimension cannot authorize another prefix, pooling method or encoder, including worker fallbacks', async t=>{
  const fx = createEchoFixture('echo-space-same-shape-');
  t.after(()=>{fx.store.close();fs.rmSync(fx.dir,{recursive:true,force:true});});
  const db=fx.store.db;
  const fingerprints = [BGE_FP, {...BGE_FP, queryPrefix:'Retrieve: '}, {...BGE_FP,pooling:'cls'}];
  const keys=[];
  for (const [i,fp] of fingerprints.entries()) {
    const sid='island-'+i;
    const text='北方灯塔的海浪声记录来自第'+i+'次夜间观察。';
    const {hashes}=seedEchoSource(db,{echoSourceId:sid,namespace:'v4log',words:[{wordOrd:0,seq:10+i,text,contentClass:'dialogue'}]});
    const m=registerEchoVectorModel(db,windowSpecFromFp(fp),{preferMetaOnly:true});
    keys.push(m.modelKey);
    putWindowVectors(db,sid,m.modelKey,512,[{wordOrd:0,windowOrd:0,charStart:0,charEnd:text.length,text,
      sourceContentHash:hashes.get(0),vector:makeUnitVec(512,[i+1])}],{preferMetaOnly:true});
  }
  const query='北方灯塔 海浪声';
  const settings={disableTernary:true,preferMetaOnly:true,evidenceRoute:'hybrid'};
  const calls=[];
  const encoder=i=>({dimension:512, fingerprint:fingerprints[i],embedQueries:async()=>{
    calls.push(i);return [{vector:makeUnitVec(512,[i+1])}];
  }});
  const anonymous=await echoHybridSearch(db,query,{...settings,queryVector:makeUnitVec(512,[1])});
  assert.equal(anonymous.channels.vector.reason,'vector_space_mismatch');
  assert.ok(anonymous.channels.fts.count>=1);
  for (const offload of [false,true]) {
    const opts={...settings,offload,embedder:encoder(0)};
    calls.length=0;
    const direct=await echoHybridSearch(db,query,opts);
    assert.deepEqual(direct.channels.vector.coveredSources,['island-0']);
    assert.deepEqual(calls,[0]);
    const badKey=await echoHybridSearch(db,query,{...opts,modelKey:keys[1]});
    assert.equal(badKey.channels.vector.reason,'vector_space_mismatch');
    assert.deepEqual(calls,[0]);
    const badProvider=await echoHybridSearch(db,query,{...opts,resolveEmbedderForModel:()=>encoder(0)});
    assert.deepEqual(badProvider.channels.vector.coveredSources,['island-0']);
    assert.deepEqual(calls,[0,0]);
    calls.length=0;
    const good=await echoHybridSearch(db,query,{...opts,
      fallbackEmbedders:new Map([[512,encoder(0)],[keys[1],encoder(1)],[keys[2],encoder(2)]])});
    assert.deepEqual(good.channels.vector.coveredSources.sort(),['island-0','island-1','island-2']);
    assert.deepEqual(calls.sort(),[0,1,2]);
    assert.equal(good.channels.vector.role,'proposal');
    assert.equal(good.channels.vector.spaceCount,3);
    assert.equal(good.results.some(x=>x.channels?.includes('vector')),false);
    if(offload)assert.equal(good.stageTimings.workerFallback,false);
  }
});
