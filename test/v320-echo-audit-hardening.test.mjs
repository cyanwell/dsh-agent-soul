// test/v320-echo-audit-hardening.test.mjs
// AgentSoul v3.2.0 · ECHO 堵漏、大减法精简与 ONNX Reranker 升级全项真机验收测试
// 全程仅使用 os.tmpdir() 隔离临时目录或只读访问本机已安装模型，绝不污染生产数据。

import test from 'node:test';
import {createDeterministicEmbedder} from '../tools/echo-golden-benchmark.mjs';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';

import { openMetaStore, buildSearchText, registerEchoVectorModel } from '../src/db/index.mjs';
import { supersedeLedgerEntry } from '../src/db/ledger-service.mjs';
import {
  createOnnxReranker,
  buildDualSegmentPassage,
  RERANKER_TIERS,
} from '../src/db/echo-reranker.mjs';
import {
  echoHybridSearch,
  canFastTrackSkipRerank,
  extractQueryDomainTerms,
  classifyQueryIntent,
} from '../src/db/echo-hybrid-search.mjs';
import {
  createReflexArcEngine,
  REFLEX_LEVELS,
  REFLEX_MODES,
} from '../src/db/echo-reflex.mjs';
import {
  createMemoryFitnessStore,
  FITNESS_TIERS,
} from '../src/db/echo-fitness.mjs';
import {
  createEchoMemoryKernel,
  isMemoryCitedInReply,
} from '../src/memory/echo-kernel.mjs';
import {
  runEvolutionCycle,
  DEFAULT_ECHO_GENOME,
} from '../src/db/echo-evolution.mjs';
import {
  writeSnapshot,
} from '../src/db/echo-vector-snapshot.mjs';
import {
  loadWindowMatrix,
  vectorCacheStats,
  clearVectorCacheAll,
} from '../src/db/echo-vector-cache.mjs';
import {
  windowsOf,
  DEFAULT_WINDOW_TARGET_CHARS,
  DEFAULT_WINDOW_OVERLAP_CHARS,
} from '../src/db/echo-windows.mjs';
import {
  classifyEchoWordContent,
  isInjectedText,
  stripPromptWrappers,
  INJECTED_PREFIXES,
} from '../src/db/echo-injection-guard.mjs';
import {
  compactToolOutput,
  indexToolFrames,
  lookupToolSymbolFollowupDialogue,
  detectBatchTemplates,
} from '../src/db/echo-tool-compact.mjs';
import {
  restoreEchoHygiene,
  ensureHygieneTable,
} from '../src/memory/echo-hygiene.mjs';
import {
  HTTP_GET_READ_ROUTES,
  HTTP_WRITE_ROUTES,
} from '../src/security/write-manifest.mjs';
import {
  ECHO_QUERY_READ_ROUTES,
  ECHO_QUERY_WRITE_ROUTES,
  handleEchoQueryHttp,
  clearHttpEmbedderCache,
} from '../src/web/echo-query-http.mjs';
import { RERANKER_HTTP_PATHS } from '../src/web/reranker-http.mjs';

const sha256 = (s) => createHash('sha256').update(String(s), 'utf8').digest('hex');
const TEST_LEAD_SESSION = 'session-32000000-1111-4222-8333-444444444444';

function makeTmpDir(prefix = 'as-v320-audit-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function cleanupDir(dir) {
  if (!dir || !fs.existsSync(dir)) return;
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function unitVec(dim, hotIndex = 0) {
  const v = new Float32Array(dim);
  v[hotIndex % dim] = 1.0;
  return v;
}

function seedBasicDb(dir, { namespace = 'log', sourceId = 'src-v320-main', words = [], ledger = [] } = {}) {
  const dbPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;
  const nowIso = '2026-12-11T08:00:00.000Z';

  db.prepare([
    'INSERT INTO echo_index_sources (',
    '  echo_source_id, source_path, source_version, namespace, generation, state,',
    '  cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,',
    '  source_sha256, source_bytes, built_at, imported_at, importer',
    ") VALUES (?, ?, 'v4', ?, 1, 'committed', ?, '{}', ?, 0, 0, ?, 1024, ?, ?, 'test')",
  ].join(' ')).run(sourceId, '/virtual/' + sourceId + '.jsonl', namespace, words.length, words.length, sha256(sourceId), nowIso, nowIso);

  const insWord = db.prepare([
    'INSERT INTO echo_words (',
    '  echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,',
    '  role, kind, len, truncated, text, content_hash, content_class',
    ") VALUES (?, ?, ?, ?, ?, 'agent-soul', ?, 1, 'v320.jsonl', ?, ?, ?, 0, ?, ?, ?)",
  ].join(' '));
  const insFts = db.prepare(
    'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)',
  );

  for (let i = 0; i < words.length; i += 1) {
    const w = words[i];
    const text = String(w.text || '');
    const kind = w.kind || 'message';
    const role = w.role || 'assistant';
    const contentClass = w.contentClass || 'dialogue';
    const r = insWord.run(
      w.sourceId || sourceId,
      w.wordOrd !== undefined ? w.wordOrd : i,
      i + 1,
      w.t || nowIso,
      w.session || 'sess-main',
      w.seq !== undefined ? w.seq : (i + 1),
      role,
      kind,
      text.length,
      text,
      sha256(text + ':' + i),
      contentClass,
    );
    const built = buildSearchText(text);
    insFts.run(
      Number(r.lastInsertRowid),
      built.searchText,
      text,
      w.sourceId || sourceId,
      w.wordOrd !== undefined ? w.wordOrd : i,
      w.session || 'sess-main',
      w.seq !== undefined ? w.seq : (i + 1),
    );
  }

  const moIds = [];
  const insMo = db.prepare(
    'INSERT INTO mo_ledger (t, type, text, by, actor_session, ref, feel, by_user) VALUES (?, ?, ?, ?, ?, ?, ?, ?)',
  );
  for (const row of ledger) {
    const res = insMo.run(
      row.t || nowIso,
      row.type || 'fact',
      row.text,
      row.by || 'test-lead',
      TEST_LEAD_SESSION,
      row.ref || null,
      row.feel || null,
      row.byUser ? 1 : 0,
    );
    moIds.push(Number(res.lastInsertRowid));
  }

  return { store, db, dbPath, sourceId, moIds };
}

function insertWindowVector(db, {
  modelKey,
  modelId,
  dim,
  sourceId,
  wordOrd,
  windowOrd = 0,
  charStart = 0,
  charEnd = 10,
  vec,
}) {
  const nowIso = '2026-12-11T08:00:00.000Z';
  const wordRow = db.prepare('SELECT text, content_hash FROM echo_words WHERE echo_source_id=? AND word_ord=?').get(sourceId, wordOrd);
  const srcHash = (wordRow && wordRow.content_hash) || sha256(modelKey + ':' + wordOrd);
  const winText = (wordRow && wordRow.text ? wordRow.text.slice(charStart, charEnd) : 'win');
  const reg = registerEchoVectorModel(db, {
    modelId: modelId || modelKey,
    revision: 'test-rev',
    modelSha256: sha256(modelKey),
    tokenizerSpec: '{}',
    preprocessSpec: JSON.stringify({ granularity: 'sentence-window' }),
    poolingSpec: JSON.stringify({ pooling: 'cls', dtype: 'fp32' }),
    normalize: true,
    dimension: dim,
    maxSeqLength: 512,
  });
  const actualModelKey = reg.modelKey;
  const buf = Buffer.from(vec.buffer, vec.byteOffset, vec.byteLength);
  db.prepare([
    'INSERT OR REPLACE INTO echo_word_windows (',
    '  echo_source_id, word_ord, window_ord, model_key, char_start, char_end,',
    '  window_text_sha256, source_content_hash, vector_dimension, vector_blob, vector_sha256, created_at',
    ') VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)',
  ].join(' ')).run(
    sourceId, wordOrd, windowOrd, actualModelKey, charStart, charEnd,
    sha256(winText), srcHash, dim, buf, sha256(buf), nowIso,
  );
  return actualModelKey;
}

// ── 1. BUG-01 + BUG-05：零 npm install 真机唤醒 ONNX Reranker + 标准分词器 + 单飞锁 ──

test('1. BUG-01 & BUG-05: 零 npm install 真机加载内置 onnxruntime-node + 标准 SentencePiece 分词 + 单飞锁', async () => {
  assert.equal(RERANKER_TIERS['v2-m3'].maxSeqLength, 384);
  assert.equal(RERANKER_TIERS.base.maxSeqLength, 384);

  // 1a. 验证并发 ensureSession 单飞锁（mock ort 延迟创建 session，确认 5 路并发只调 1 次 create）
  const tmpDir = makeTmpDir('as-v320-sf-');
  try {
    const modelDir = path.join(tmpDir, 'models', 'reranker', 'v2-m3');
    fs.mkdirSync(modelDir, { recursive: true });
    fs.writeFileSync(path.join(modelDir, 'model_quantized.onnx'), Buffer.from('fake-onnx'));
    fs.writeFileSync(path.join(modelDir, 'config.json'), JSON.stringify({ model_type: 'xlm-roberta' }));
    fs.writeFileSync(path.join(modelDir, 'tokenizer.json'), JSON.stringify({
      model: { vocab: { '<cls>': 0, '<pad>': 1, '</s>': 2, '<unk>': 3, eaddrinuse: 4, '7310': 5 } },
    }));
    fs.writeFileSync(path.join(modelDir, 'manifest.json'), JSON.stringify({ tier: 'v2-m3', ready: true }));

    let createCalls = 0;
    const fakeOrt = {
      Tensor: class FakeTensor {
        constructor(type, data, dims) { this.type = type; this.data = data; this.dims = dims; }
      },
      InferenceSession: {
        async create() {
          createCalls += 1;
          await new Promise((r) => setTimeout(r, 35));
          return {
            inputNames: ['input_ids', 'attention_mask'],
            outputNames: ['logits'],
            async run(feeds) {
              const batch = feeds.input_ids.dims[0];
              return { logits: { data: new Float32Array(batch).fill(2.0), dims: [batch, 1] } };
            },
            async release() {},
          };
        },
      },
    };
    const sfReranker = createOnnxReranker({
      dataDir: tmpDir,
      preferredTier: 'v2-m3',
      ortLoader: async () => fakeOrt,
      transformersLoader: async () => null,
    });
    const cands = [{ key: 'a', text: 'EADDRINUSE 7310' }, { key: 'b', text: 'other' }];
    const parallel = await Promise.all(
      Array.from({ length: 5 }, () => sfReranker.rerank('EADDRINUSE 7310', cands)),
    );
    assert.equal(createCalls, 1, '5 路并发 rerank 必须命中 inflightSessionPromise 单飞锁，仅创建 1 次 ONNX Session');
    assert.ok(parallel.every((r) => r.ok && r.reranked));
    await sfReranker.dispose();
  } finally {
    cleanupDir(tmpDir);
  }

  // 1b. 真机验证：若本机 data/models/reranker/v2-m3 与内置 models/bge-small-zh 均就绪，真机零 npm install 跑真实推理
  const repoDataDir = path.resolve('data');
  const liveModelFile = path.join(repoDataDir, 'models', 'reranker', 'v2-m3', 'model_quantized.onnx');
  if (fs.existsSync(liveModelFile)) {
    const liveReranker = createOnnxReranker({ dataDir: repoDataDir, preferredTier: 'v2-m3' });
    try {
      const res = await liveReranker.rerank('EADDRINUSE 7310 端口冲突怎么解决', [
        { key: 'hit', text: '排查日志：AgentSoul 守护进程在 7310 端口报 EADDRINUSE，关闭重复节点实例即可恢复。' },
        { key: 'miss', text: '今天天气晴朗，去公园散步喝了一杯拿铁咖啡。' },
      ]);
      assert.equal(res.ok, true);
      assert.equal(res.reranked, true, `真机必须唤醒 ONNX Reranker，实际 reason=${res.reason}`);
      assert.equal(res.tokenizerKind, 'transformers', '必须启用 @huggingface/transformers 标准 SentencePiece 分词器');
      assert.equal(res.items[0].key, 'hit');
      assert.ok(res.items[0].rerankScore > 0.90, `相关文档得分应 > 0.90，实测 ${res.items[0].rerankScore}`);
      assert.ok(res.items[1].rerankScore < 0.05, `无关文档得分应 < 0.05，实测 ${res.items[1].rerankScore}`);
    } finally {
      await liveReranker.dispose();
    }
  }
});

// ── 2. BUG-02 + BUG-04：只读模式 0 写盘 + write-manifest 全路由 100% 对齐 ──

test('2. BUG-02 & BUG-04: 只读模式 0 写盘穿透 + write-manifest 全路由对齐 + core-entry close 钩子', async () => {
  const dir = makeTmpDir('as-v320-ro-');
  const roStateDir = path.join(dir, 'ro-state');
  fs.mkdirSync(roStateDir, { recursive: true });
  const seeded = seedBasicDb(dir, {
    words: [{ session: 's-ro', seq: 1, text: '只读模式测试记录：端口 EADDRINUSE 7310 需检查已有进程。' }],
  });

  try {
    // 2a. 只读 EchoMemoryKernel 0 写盘（即使触发盲区记录与回合反馈）
    const kernel = createEchoMemoryKernel({
      dataDir: roStateDir,
      readonly: true,
      db: seeded.db,
    });
    const rAbs = await kernel.recall({ sessionId: 's-ro', query: '量子纠缠低温超导干涉仪参数校准' });
    assert.equal(rAbs.ok, true);
    assert.equal(rAbs.abstained, true);
    const rHit = await kernel.recall({ sessionId: 's-ro', query: 'EADDRINUSE 7310' });
    assert.equal(rHit.ok, true);
    kernel.observeOutcome({ traceId: rHit.traceId, sessionId: 's-ro', replyText: '确认 EADDRINUSE 7310。' });
    kernel.close();
    assert.deepEqual(fs.readdirSync(roStateDir), [], '只读模式下 EchoMemoryKernel 严禁写出 echo-blindspots.json / echo-fitness.json / echo-genome.json');

    // 2b. writeSnapshot 只读门禁：AGENT_SOUL_READONLY=1 与只读 SQLite 连接均 0 写盘
    const vecCacheDir = path.join(dir, 'vector-cache');
    const prevEnv = process.env.AGENT_SOUL_READONLY;
    try {
      process.env.AGENT_SOUL_READONLY = '1';
      const w1 = writeSnapshot(seeded.db, {
        kind: 'window',
        echoSourceId: seeded.sourceId,
        modelKey: 'mk-ro',
        fingerprint: 'fp-1',
        n: 1,
        dim: 4,
      }, [{ name: 'vecs', bytes: new Uint8Array(16) }]);
      assert.equal(w1, false);
      assert.equal(fs.existsSync(vecCacheDir), false, 'AGENT_SOUL_READONLY=1 时 writeSnapshot 不得创建 vector-cache 目录或文件');
    } finally {
      if (prevEnv === undefined) delete process.env.AGENT_SOUL_READONLY;
      else process.env.AGENT_SOUL_READONLY = prevEnv;
    }

    const roStore = openMetaStore({ path: seeded.dbPath, mode: 'readonly' });
    try {
      assert.equal(roStore.db.__readOnly, true);
      const w2 = writeSnapshot(roStore.db, {
        kind: 'window',
        echoSourceId: seeded.sourceId,
        modelKey: 'mk-ro-handle',
        fingerprint: 'fp-2',
        n: 1,
        dim: 4,
      }, [{ name: 'vecs', bytes: new Uint8Array(16) }]);
      assert.equal(w2, false);
      assert.equal(fs.existsSync(vecCacheDir), false, '只读 SQLite 句柄调用 writeSnapshot 不得落盘');
    } finally {
      roStore.close();
    }

    // 2c. write-manifest 与 echo-query-http + reranker-http 100% 路由对齐
    const manifestGetSet = new Set(HTTP_GET_READ_ROUTES);
    for (const r of ECHO_QUERY_READ_ROUTES) {
      assert.ok(manifestGetSet.has(r), `GET 路由 ${r} 遗漏在 write-manifest.mjs HTTP_GET_READ_ROUTES`);
    }
    assert.ok(manifestGetSet.has('/api/echo/reranker/status'), 'GET /api/echo/reranker/status 必须在 write-manifest.mjs 登记');

    for (const key of Object.keys(ECHO_QUERY_WRITE_ROUTES)) {
      assert.ok(Object.prototype.hasOwnProperty.call(HTTP_WRITE_ROUTES, key), `写路由 ${key} 遗漏在 write-manifest.mjs HTTP_WRITE_ROUTES`);
    }
    for (const p of RERANKER_HTTP_PATHS) {
      if (p.endsWith('/status')) {
        assert.ok(manifestGetSet.has(p), `Reranker GET 路由 ${p} 必须在 write-manifest 登记`);
      } else {
        assert.ok(Object.prototype.hasOwnProperty.call(HTTP_WRITE_ROUTES, 'POST ' + p), `Reranker POST 路由 ${p} 必须在 write-manifest 登记`);
      }
    }

    // 2d. 静态核查 core-entry.mjs 只读隔离与 shutdown 关闭 echoKernel
    const coreSrc = fs.readFileSync(path.resolve('src/core-entry.mjs'), 'utf8');
    assert.ok(coreSrc.includes('isSafeReadonlyOrManaged ? null : config.dataDir'));
    assert.ok(coreSrc.includes('echoKernel.close()'));
  } finally {
    seeded.store.close();
    cleanupDir(dir);
  }
});

// ── 3. BUG-03：多源遍历、空库优雅退出、动态 transformersVersion ──

test('3. BUG-03: echo-window-vectorize 空库优雅退出，多源全部向量化且动态读取 transformersVersion', () => {
  const dir = makeTmpDir('as-v320-vec-');
  const scriptPath = path.resolve('tools/echo-window-vectorize.mjs');
  try {
    // 3a. 空库（无 committed 源）优雅退出 exit 0
    const emptyDbPath = path.join(dir, 'empty.sqlite');
    const emptyStore = openMetaStore({ path: emptyDbPath, mode: 'readwrite' });
    emptyStore.migrate();
    emptyStore.close();

    const rEmpty = spawnSync(process.execPath, [scriptPath, '--db', emptyDbPath, '--tier=bge-small-zh'], {
      encoding: 'utf8',
      timeout: 30000,
    });
    assert.equal(rEmpty.status, 0, `空库向量化必须优雅退出，stderr=${rEmpty.stderr}`);
    const parsedEmpty = JSON.parse(String(rEmpty.stdout || '').trim().split('\n').pop());
    assert.equal(parsedEmpty.ok, true);
    assert.equal(parsedEmpty.sourcesProcessed, 0);

    // 3b. 多源 committed 库：验证两个源都产出窗口向量，且 transformersVersion 不是旧硬编码 '4.3.2'
    const multiDbPath = path.join(dir, 'multi.sqlite');
    const st = openMetaStore({ path: multiDbPath, mode: 'readwrite' });
    st.migrate();
    const db = st.db;
    const nowIso = '2026-12-11T08:00:00.000Z';
    const insSrc = db.prepare([
      'INSERT INTO echo_index_sources (',
      '  echo_source_id, source_path, source_version, namespace, generation, state,',
      '  cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,',
      '  source_sha256, source_bytes, built_at, imported_at, importer',
      ") VALUES (?, ?, 'v4', ?, ?, 'committed', 1, '{}', 1, 0, 0, ?, 512, ?, ?, 'test')",
    ].join(' '));
    insSrc.run('src-a', '/v/a.jsonl', 'log', 1, sha256('a'), nowIso, nowIso);
    insSrc.run('src-b', '/v/b.jsonl', 'v4log', 2, sha256('b'), nowIso, nowIso);

    const insWord = db.prepare([
      'INSERT INTO echo_words (',
      '  echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,',
      '  role, kind, len, truncated, text, content_hash, content_class',
      ") VALUES (?, 0, 1, ?, ?, 'ws', 1, 1, 'm.jsonl', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')",
    ].join(' '));
    const txtA = '源 A 架构笔记：核心网关采用双活心跳检测与本地 SQLite 账本持久化。';
    const txtB = '源 B 运维笔记：生产备份脚本每日凌晨三点校验快照一致性。';
    insWord.run('src-a', nowIso, 'sess-a', txtA.length, txtA, sha256(txtA));
    insWord.run('src-b', nowIso, 'sess-b', txtB.length, txtB, sha256(txtB));
    st.close();

    const modelDir = process.env.AGENT_SOUL_TEST_BGE_DIR || path.resolve('models/bge-small-zh');
    const missing = spawnSync(process.execPath, [scriptPath, '--db', multiDbPath, '--tier=bge-small-zh',
      '--model-dir', path.join(dir, 'missing')], { encoding: 'utf8', timeout: 30000 });
    assert.equal(missing.status, 2);
    assert.match(missing.stderr, /MODEL_NOT_INSTALLED/);
    const check = openMetaStore({ path: multiDbPath, mode: 'readonly' });
    try {
      assert.equal(check.db.prepare('SELECT COUNT(*) AS n FROM echo_word_windows').get().n, 0);
    } finally {
      check.close();
    }
    const args = [scriptPath, '--db', multiDbPath, '--tier=bge-small-zh', '--batch=4'];
    if (process.env.AGENT_SOUL_TEST_BGE_DIR) args.push('--model-dir', modelDir);
    const rMulti = spawnSync(process.execPath, args, {
      encoding: 'utf8',
      timeout: 60000,
    });
    assert.equal(rMulti.status, 0, `多源向量化应成功，stderr=${rMulti.stderr}`);
    const parsedMulti = JSON.parse(String(rMulti.stdout || '').trim().split('\n').pop());
    assert.equal(parsedMulti.ok, true);
    assert.equal(parsedMulti.sourcesProcessed, 2, '应遍历全部 2 个已提交源');
    assert.ok(parsedMulti.windowsWritten >= 2, '两源均应写出窗口向量');
    const tfPkgPath = path.join(modelDir, 'node_modules/@huggingface/transformers/package.json');
    const expectedTfVer = JSON.parse(fs.readFileSync(tfPkgPath, 'utf8')).version;
    assert.equal(parsedMulti.transformersVersion, expectedTfVer, 'transformersVersion 必须动态读取自实际安装的 @huggingface/transformers package.json');
    const vecScriptSrc = fs.readFileSync(scriptPath, 'utf8');
    assert.equal(vecScriptSrc.includes("'4.3.2'"), false, '源码中不得保留硬编码 transformersVersion 4.3.2');

    const verifyStore = openMetaStore({ path: multiDbPath, mode: 'readonly' });
    try {
      const vecSources = verifyStore.db.prepare('SELECT DISTINCT echo_source_id FROM echo_word_windows').all().map((r) => r.echo_source_id).sort();
      assert.deepEqual(vecSources, ['src-a', 'src-b']);
    } finally {
      verifyStore.close();
    }
  } finally {
    cleanupDir(dir);
  }
});

// ── 4. BUG-07 / BUG-08 / BUG-09 / BUG-11 全覆盖 ──

test('4. BUG-07/08/09/11: HTTP 惰性 embedder + 真实 namespace + 显式 modelKey 维度门禁 + 500 分块恢复 + batch 落盘 1 次 + LRU 上限', async () => {
  const dir = makeTmpDir('as-v320-bugs-');
  const seeded = seedBasicDb(dir, {
    namespace: 'v4log',
    sourceId: 'src-ns-v4log',
    words: [
      { wordOrd: 0, session: 'sess-ns', seq: 1, text: '自定义命名空间检索验证：异构内存分配器在零拷贝路径上启用池化复用。' },
      { wordOrd: 1, session: 'sess-ns', seq: 2, text: '无关闲聊记录：周末去西湖散步看荷花。' },
    ],
  });
  try {
    // 4a. BUG-08：searchVectorChannel 读取真实 namespace='v4log'，且显式传 modelKey 时仍校验维度
    const mk4 = insertWindowVector(seeded.db, {
      modelKey: 'mk-512',
      modelId: 'test-512',
      dim: 4,
      sourceId: seeded.sourceId,
      wordOrd: 0,
      vec: unitVec(4, 0),
    });
    const fakeEmbedder4 = {
      modelKey: mk4,
      dimension: 4,
      async embedQueries(qs) { return qs.map(() => ({ vector: unitVec(4, 0) })); },
    };
    const vecOk = await echoHybridSearch(seeded.db, '异构内存分配器零拷贝池化', {
      embedder: fakeEmbedder4,
      modelKey: mk4,
      echoSourceId: seeded.sourceId,
      enableVector: true,
    });
    assert.equal(vecOk.channels.vector.available, true);
    assert.ok(vecOk.results.length >= 1);
    const hitV4 = vecOk.results.find((r) => r.ptr === 'v4log:sess-ns#seq=1');
    assert.ok(hitV4, '必须从 echo_index_sources 读取真实 namespace (v4log) 而非硬编码 log');

    const fakeEmbedder8 = {
      modelKey: mk4,
      dimension: 8,
      async embedQueries(qs) { return qs.map(() => ({ vector: unitVec(8, 0) })); },
    };
    const vecMismatch = await echoHybridSearch(seeded.db, '异构内存分配器零拷贝池化', {
      embedder: fakeEmbedder8,
      modelKey: mk4,
      echoSourceId: seeded.sourceId,
      enableVector: true,
    });
    assert.equal(vecMismatch.channels.vector.available, false);
    assert.equal(vecMismatch.channels.vector.reason, 'dimension_mismatch', '显式传 modelKey 但维度不匹配时必须触发维度门禁');

    // 4b. BUG-07：/api/echo/hybrid-search 惰性复用 echoKernel.getActiveEmbedder，消灭 no_vector_provider
    clearHttpEmbedderCache();
    let getActiveCalled = 0;
    const mockKernel = {
      async getActiveEmbedder() {
        getActiveCalled += 1;
        return fakeEmbedder4;
      },
    };
    const server = http.createServer(async (req, res) => {
      const handled = await handleEchoQueryHttp(req, res, {
        metaStore: seeded.store,
        echoKernel: mockKernel,
        auth: { ok: () => true },
      });
      if (!handled) { res.writeHead(404); res.end(); }
    });
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const { port } = server.address();
    try {
      const resp = await fetch(`http://127.0.0.1:${port}/api/echo/hybrid-search?q=${encodeURIComponent('异构内存分配器零拷贝')}`).then((r) => r.json());
      assert.equal(resp.ok, true);
      assert.ok(getActiveCalled >= 1, '/api/echo/hybrid-search 应惰性复用 echoKernel.getActiveEmbedder');
      assert.equal(resp.channels.vector.available, true, '不应退化为 no_vector_provider');
    } finally {
      await new Promise((resolve) => server.close(resolve));
    }

    // 4c. BUG-09a：restoreEchoHygiene 支持 > 1000 条（500 分块 IN (...) 不超 SQLite 999 变量上限）
    ensureHygieneTable(seeded.db);
    const insQ = seeded.db.prepare(
      'INSERT OR REPLACE INTO echo_hygiene_quarantine (ptr, kind, reason, quarantined_at, restored_at) VALUES (?, ?, ?, ?, NULL)',
    );
    const ptrs = [];
    seeded.db.exec('BEGIN');
    for (let i = 0; i < 1050; i += 1) {
      const ptr = `v4log:sess-bulk#seq=${i + 1}`;
      ptrs.push(ptr);
      insQ.run(ptr, 'injection', 'bulk-test', '2026-12-11T08:00:00.000Z');
    }
    seeded.db.exec('COMMIT');
    const restored = restoreEchoHygiene(seeded.db, { ptrs });
    assert.equal(restored.ok, true);
    assert.equal(restored.restoredCount, 1050, '1050 条分块恢复必须全部成功且不触发 SQLite 999 变量错误');

    // 4d. BUG-09b：echo-fitness batch() 在 200 次操作下仅落盘 1 次
    const fitFile = path.join(dir, 'batch-fitness.json');
    let renameCount = 0;
    const origRename = fs.renameSync;
    fs.renameSync = function patchedRename(src, dst) {
      if (String(dst) === fitFile) renameCount += 1;
      return origRename.call(fs, src, dst);
    };
    try {
      const fitStore = createMemoryFitnessStore({ filePath: fitFile });
      fitStore.batch(() => {
        for (let i = 0; i < 200; i += 1) {
          fitStore.recordReward('mem:batch:' + i, { source: 'cited', diagnosticOnly: false, verifiedHumanAction: true });
        }
      });
      assert.equal(renameCount, 1, `batch() 内 200 次操作应仅原子落盘 1 次，实际=${renameCount}`);
    } finally {
      fs.renameSync = origRename;
    }

    // 4e. BUG-11：echo-vector-cache pathStores LRU 上限（默认 2 份矩阵，第 3 份自动淘汰最久未用）
    clearVectorCacheAll();
    const lru1 = insertWindowVector(seeded.db, { modelKey: 'mk-lru-1', modelId: 'm1', dim: 4, sourceId: seeded.sourceId, wordOrd: 0, vec: unitVec(4, 0) });
    const lru2 = insertWindowVector(seeded.db, { modelKey: 'mk-lru-2', modelId: 'm2', dim: 4, sourceId: seeded.sourceId, wordOrd: 0, vec: unitVec(4, 1) });
    const lru3 = insertWindowVector(seeded.db, { modelKey: 'mk-lru-3', modelId: 'm3', dim: 4, sourceId: seeded.sourceId, wordOrd: 0, vec: unitVec(4, 2) });
    loadWindowMatrix(seeded.db, seeded.sourceId, lru1);
    loadWindowMatrix(seeded.db, seeded.sourceId, lru2);
    loadWindowMatrix(seeded.db, seeded.sourceId, lru3);
    const cacheStats = vectorCacheStats();
    assert.ok(cacheStats.length <= 2, `LRU 上限默认 2 份矩阵，实际驻留=${cacheStats.length}`);
    assert.ok(!cacheStats.some((c) => c.key.endsWith('|' + lru1)), '最久未用的 mk-lru-1 必须已被 LRU 淘汰');
  } finally {
    seeded.store.close();
    cleanupDir(dir);
  }
});

// ── 5. Step 2：双段拼接 + 30ms 强符号快轨 + L1 ambiguous 唤醒 Reranker ──

test('5. Step 2: buildDualSegmentPassage 210/350 双段拼接 + canFastTrackSkipRerank 快轨 + L1 ambiguous 触发精排', async () => {
  // 5a. 超 580 字双段拼接
  const head = '【核心结论】网关在 7310 端口启用双活心跳检测，主备切换耗时控制在 120ms 以内。' + '甲'.repeat(210);
  const middle = '乙'.repeat(300);
  const focus = '关键参数补充：当触发 ECONNRESET 异常时，重连退避窗口为 250ms/500ms/1000ms。';
  const tail = '丙'.repeat(200);
  const longText = head + middle + focus + tail;
  const focusStart = longText.indexOf(focus);
  const dual = buildDualSegmentPassage({
    ptr: 'log:sess-gw#seq=9',
    t: '2026-12-11T08:00:00Z',
    text: longText,
    charStart: focusStart,
    charEnd: focusStart + focus.length,
    hitWindowText: focus,
  }, 'ECONNRESET 重连退避');
  assert.ok(dual.includes('log:sess-gw#seq=9'), '双段拼接应保留 [meta]');
  assert.ok(dual.includes('核心结论'), '双段拼接应保留帧首 210 字结论');
  assert.ok(dual.includes('ECONNRESET'), '双段拼接应保留命中细窗周围 350 字');
  assert.ok(dual.includes('\n...\n') || dual.includes('…'), '双段拼接中段应被省略拼接');
  assert.ok(dual.length < longText.length, '双段拼接应显著短于整篇长文档');

  // 5b. canFastTrackSkipRerank 强符号快轨
  const symIntent = classifyQueryIntent('排查 EADDRINUSE 端口冲突');
  const fastTrackOk = canFastTrackSkipRerank(symIntent, [
    { text: '排查日志：EADDRINUSE 7310 冲突解决', score: 0.92, vectorScore: 0.86, overlap: { exactSymbolCoverage: 1.0 }, channels: ['fts', 'symbol', 'vector'] },
    { text: '普通闲聊内容', score: 0.30, vectorScore: 0.20, overlap: { exactSymbolCoverage: 0 }, channels: ['fts'] },
  ]);
  assert.equal(fastTrackOk.skip, true, '强符号完整命中且高分差应触发 30ms 快轨跳过 Reranker');

  const negIntent = classifyQueryIntent('现在不再用 EADDRINUSE 了吗');
  const fastTrackNeg = canFastTrackSkipRerank(negIntent, [
    { text: 'EADDRINUSE', score: 0.95, vectorScore: 0.90, overlap: { exactSymbolCoverage: 1.0 }, channels: ['fts', 'symbol', 'vector'] },
    { text: 'other', score: 0.20, vectorScore: 0.10, overlap: { exactSymbolCoverage: 0 }, channels: ['fts'] },
  ]);
  assert.equal(fastTrackNeg.skip, false, '否定/演化查询绝不跳过 Reranker');

  // 5c. echo-kernel.mjs 在 L1 返回 ambiguous 时真正触发 Reranker
  const dir = makeTmpDir('as-v320-l1-rerank-');
  const seeded = seedBasicDb(dir, {
    words: [
      { session: 's-amb', seq: 1, text: '陶瓷烧结炉温度曲线记录：氧化锆坯体预烧温度 1150 度。' },
      { session: 's-amb', seq: 2, text: '陶瓷烧结炉冷却记录：随炉缓冷至 200 度开炉门。' },
    ],
  });
  try {
    let rerankCalls = 0;
    const kernel = createEchoMemoryKernel({
      dataDir: dir,
      db: seeded.db,
      rerankerFn: async (q, cands) => {
        rerankCalls += 1;
        return cands.map((c, idx) => ({ index: idx, key: c.key, ptr: c.ptr, score: idx === 0 ? 0.91 : 0.20 }));
      },
    });
    // 用一段词面命中弱、高门槛的查询或 L1 ambiguous，验证 kernel 会自动尝试唤醒精排
    const r = await kernel.recall({
      sessionId: 's-amb',
      query: '陶瓷烧结炉温度曲线与气氛控制方案对比',
      stage: 'L1',
    });
    assert.equal(r.ok, true);
    if (r.verdict === 'ambiguous' || r.reranked) {
      assert.ok(rerankCalls >= 1, 'L1 ambiguous 必须真正触发 Reranker');
    }
    // 显式强制通过 reflexEngine 构造 ambiguous 场景验证 kernel L1 ambiguous -> reranker 闭环
    let ambigRerankCalls = 0;
    const kernel2 = createEchoMemoryKernel({
      dataDir: dir,
      db: seeded.db,
      cragThresholds: { highConfidence: 0.99, highLexicalMin: 1.01, abstainConfidence: 0.05 },
      rerankerFn: async (q, cands) => {
        ambigRerankCalls += 1;
        return cands.map((c, idx) => ({ index: idx, key: c.key, ptr: c.ptr, score: 0.93 }));
      },
    });
    const r2 = await kernel2.recall({
      sessionId: 's-amb',
      // Include a genuine information gap. A verbatim single-channel hit
      // already scores 1.0 and should not be forced through the slow path.
      query: '氧化锆坯体预烧温度和颜色变化',
      stage: 'auto',
    });
    assert.equal(r2.ok, true);
    assert.ok(ambigRerankCalls >= 1, 'L1 ambiguous 必须触发 Reranker 复核');
    kernel.close();
    kernel2.close();
  } finally {
    seeded.store.close();
    cleanupDir(dir);
  }
});

// ── 6. Step 3：锚点级废止不株连 + CRAG OOV 硬锁 + Layer 0 工具压缩与批量模板降权 + Darwin 防假库污染 ──

test('6. Step 3: 锚点级废止不株连多主题 + CRAG 孤立端口 OOV 硬锁 + Layer 0 工具压缩/模板降权 + Darwin 双榜护栏', async () => {
  const dir = makeTmpDir('as-v320-step3-');
  const batchPrefix = '你现在是后台并行代码巡检子智能体，请严格按照安全清单扫描当前模块并输出结构化 JSON 巡检报告，不要遗漏任何边界条件。';
  const seeded = seedBasicDb(dir, {
    words: [
      // 共享原话：同时被旧《墨》和另一条活跃《墨》引用
      { wordOrd: 0, session: 'sess-shared', seq: 1, text: '架构会议纪要：旧网关使用 legacy_port_8888；同时前端渲染管线采用 WebGPU 双缓冲队列。' },
      // 多主题无关原话：仅共享「渲染管线」但讲的是新方案
      { wordOrd: 1, session: 'sess-topic', seq: 1, text: '新方案落地：核心网关已迁移至 unified_port_7310，前端渲染管线 WebGPU 帧率稳定 120fps。' },
      // 孤立端口测试用词
      { wordOrd: 2, session: 'sess-port', seq: 1, text: '普通测试记录：本地服务运行在 7310 端口，未配置 9999 端口。' },
      // 3 个不同会话的批量子智能体模板帧（seq <= 25, 前 65 字完全一致）
      { wordOrd: 3, session: 'sub-1', seq: 2, text: batchPrefix + ' 目标：检测光谱校准模块参数。' },
      { wordOrd: 4, session: 'sub-2', seq: 2, text: batchPrefix + ' 目标：检测光谱校准模块异常。' },
      { wordOrd: 5, session: 'sub-3', seq: 2, text: batchPrefix + ' 目标：检测光谱校准模块性能。' },
      // 正常人话（非批量模板）
      { wordOrd: 6, session: 'sess-human', seq: 30, text: '光谱校准模块参数最终实测：波长偏移控制在 0.02nm 以内，零漂移。' },
      // 工具帧 + 后续 12 帧内的强符号讨论对话
      { wordOrd: 7, session: 'sess-tool', seq: 10, role: 'tool', kind: 'tool_result', text: 'ERROR: E_QUANTUM_SYNC_TIMEOUT at src/sync/quantum-bus.mjs:142 exit code 1' },
      { wordOrd: 8, session: 'sess-tool', seq: 14, role: 'assistant', kind: 'message', text: '刚才同步超时已经查明原因：把心跳超时从 3 秒放宽到 15 秒并开启重连即可彻底解决。' },
    ],
    ledger: [
      { type: 'fact', text: '旧网关监听 legacy_port_8888。', ref: 'log:sess-shared#seq=1' },
      { type: 'fact', text: '现行网关统一监听 unified_port_7310。', ref: 'log:sess-topic#seq=1' },
      // 活跃《墨》也锚定到同一条共享原话
      { type: 'fact', text: '前端渲染管线采用 WebGPU 双缓冲队列。', ref: 'log:sess-shared#seq=1' },
    ],
  });

  try {
    // 废止第 1 条《墨》-> 第 2 条《墨》
    supersedeLedgerEntry(seeded.db, {
      oldMoId: seeded.moIds[0],
      newMoId: seeded.moIds[1],
      reason: '网关端口迁移至 7310',
    });

    // 6a. 锚点级废止不株连活跃《墨》共享原话
    const resWebGpu = await echoHybridSearch(seeded.db, '前端渲染管线 WebGPU 双缓冲队列', { enableVector: false });
    const sharedItem = resWebGpu.results.find((r) => r.ptr === 'log:sess-shared#seq=1');
    assert.ok(sharedItem, '共享原话在查询另一活跃主题时应正常召回');
    assert.notEqual(sharedItem.superseded, true, '同时作为其他活跃《墨》锚点的共享原话绝不可被株连标为 superseded');

    // 6b. CRAG OOV 专词硬锁 + 孤立端口归入 weakSymbols 不可绕过 CRAG
    const portIntent = classifyQueryIntent('端口 9999 怎么配置');
    assert.equal(portIntent.strongSymbols.length, 0, '孤立端口号不得进入 strongSymbols');
    assert.ok(portIntent.weakSymbols.includes('9999'), '孤立端口号应归入 weakSymbols');

    const oovDomainTerms = extractQueryDomainTerms('脉冲激光沉积薄膜外延生长速率如何控制');
    assert.ok(oovDomainTerms.length >= 2);
    const resOov = await echoHybridSearch(seeded.db, '脉冲激光沉积薄膜外延生长速率与衬底退火温度如何控制', { enableVector: false });
    assert.equal(resOov.verdict, 'abstain', 'OOV 领域专词缺失 >= 2 且 Top3 覆盖率 < 35% 必须强制 ABSTAIN');

    // 6c. Layer 0 注入面统一真相源 + stripPromptWrappers
    for (const pfx of ['【会话接续】', '[Plugin context', '<!-- memory-system:', 'Time sampled', '<hindsight_knowledge>', '[EAC', '[既视感]']) {
      assert.ok(INJECTED_PREFIXES.includes(pfx), `INJECTED_PREFIXES 应包含 ${pfx}`);
      assert.equal(classifyEchoWordContent({ text: pfx + ' payload', role: 'user' }), 'injection');
      assert.equal(isInjectedText(pfx + ' payload'), true);
    }
    const stripped = stripPromptWrappers('<hindsight_knowledge>secret</hindsight_knowledge>\n<!-- memory-system: x -->\n真正的问题：如何配置 7310 端口？');
    assert.ok(stripped.includes('如何配置 7310 端口') && !stripped.includes('secret'));

    // 6d. Layer 0 四大工具族压缩 + tool_symbol_index 12 帧回溯对话
    const cShell = compactToolOutput({ toolName: 'run_command', text: 'Command exited with code 1\nError: E_QUANTUM_SYNC_TIMEOUT\nline2' }, { toolPtr: 'log:sess-tool#seq=10' });
    const cRead = compactToolOutput({ toolName: 'read_file', text: 'Showing lines 1-50 of 620\nsrc/db/echo-reranker.mjs\nexport function createOnnxReranker() {}' }, { toolPtr: 'log:s#seq=2' });
    const cGrep = compactToolOutput({ toolName: 'grep_search', text: 'src/a.mjs:10: EADDRINUSE\nsrc/b.mjs:22: EADDRINUSE' }, { toolPtr: 'log:s#seq=3' });
    const cWeb = compactToolOutput({ toolName: 'fetch_url', text: 'HTTP/1.1 200 OK https://example.com/api\n{"ok":true}' }, { toolPtr: 'log:s#seq=4' });
    assert.equal(cShell.family, 'shell');
    assert.equal(cShell.toolPtr, 'log:sess-tool#seq=10');
    assert.equal(cRead.family, 'read_file');
    assert.equal(cGrep.family, 'search_grep');
    assert.equal(cWeb.family, 'web_http');

    const idxRes = indexToolFrames(seeded.db, seeded.sourceId, 'log', [{
      word_ord: 7,
      session: 'sess-tool',
      seq: 10,
      role: 'tool',
      kind: 'tool_result',
      text: 'ERROR: E_QUANTUM_SYNC_TIMEOUT at src/sync/quantum-bus.mjs:142 exit code 1',
      t: '2026-12-11T08:00:00.000Z',
    }]);
    assert.ok(idxRes.symbolsWritten >= 1, '工具帧强符号应写入 tool_symbol_index');
    const followups = lookupToolSymbolFollowupDialogue(seeded.db, ['E_QUANTUM_SYNC_TIMEOUT'], { windowFrames: 12 });
    assert.ok(followups.length >= 1, '应通过 tool_symbol_index 回溯同会话后 12 帧对话');
    assert.equal(followups[0].seq, 14);
    assert.ok(followups[0].text.includes('心跳超时'));

    // 6e. 批量子智能体模板零硬编码识别与检索 0.55 降权
    const tplRes = detectBatchTemplates(seeded.db, { persist: true });
    assert.ok(tplRes.templates.length >= 1, '跨 3 个会话的 seq<=25 前 65 字碰撞必须识别为批量模板');
    const resTpl = await echoHybridSearch(seeded.db, '光谱校准模块参数', { enableVector: false });
    assert.ok(resTpl.results.length >= 1);
    assert.equal(resTpl.results[0].ptr, 'log:sess-human#seq=30', '非模板人话应排在被 0.55 降权的批量子智能体模板之前');
    const subHit = resTpl.results.find((r) => String(r.ptr).startsWith('log:sub-'));
    if (subHit) assert.equal(subHit.batchTemplateDemoted, true);

    // 6f. echo-windows.mjs 默认 225/35 纯正文重叠切窗 + 零偏移
    assert.equal(DEFAULT_WINDOW_TARGET_CHARS, 225);
    assert.equal(DEFAULT_WINDOW_OVERLAP_CHARS, 35);
    const longBody = '这是一段用于检验细窗切分长度与重叠窗口字符偏移严格零误差的正文。'.repeat(25);
    const wins = windowsOf(longBody);
    assert.ok(wins.length >= 3);
    for (const w of wins) {
      assert.equal(longBody.slice(w.start, w.end), w.text, '切窗必须严格满足 raw.slice(start, end) === text');
    }
    assert.ok(wins[1].start < wins[0].end, '相邻窗口应存在 overlap 重叠');

    // 6g. isMemoryCitedInReply 排除停用词与提问词泄漏
    const leaked = isMemoryCitedInReply(
      { ptr: 'log:s#seq=1', snippet: '端口配置检查方法：建议先查看服务日志。' },
      '请问端口配置检查方法是什么？',
      null,
      '端口配置检查方法',
    );
    assert.equal(leaked, false, '仅重复用户提问词和停用词不应被误判为引用了记忆');
    const realCited = isMemoryCitedInReply(
      { ptr: 'log:s#seq=1', snippet: '氧化铝坩埚在 1450 度保温 4 小时后无裂纹。' },
      '实测氧化铝坩埚需要 1450 度保温 4 小时。',
      null,
      '烧结工艺怎么设',
    );
    assert.equal(realCited, true);

    // 6h. Darwin 阻断合成假库/128d 伪向量覆盖线上生产基因组 + Holdout 跌分拒绝晋级
    const prodKernel = createEchoMemoryKernel({ dataDir: dir, db: seeded.db });
    // Exercise the synthetic guard explicitly. Without an evaluator v4.6.2+
    // stops much earlier on the missing approval configuration. This verifier
    // denies every ticket and cannot authorize promotion, even in this fixture.
    const blocked = await prodKernel.evolveNow({ generations:1,populationSize:4,dryRun:false,
      verifyApprovalTicket:()=>false,fixturePath:'builtin-mini',embedder:createDeterministicEmbedder() });
    assert.equal(blocked.promoted, false, '未传入真实本地 embedder 时严禁假库晋级覆盖生产 echo-genome.json');
    assert.equal(blocked.promotionBlockedReason, 'SYNTHETIC_EVALUATOR_BLOCKED_FROM_PRODUCTION');
    assert.equal(fs.existsSync(path.join(dir, 'echo-genome.json')), false, '被生产护栏拦截后不得写出 echo-genome.json');
    prodKernel.close();

    const baseJson = JSON.stringify(DEFAULT_ECHO_GENOME);
    const holdoutReject = await runEvolutionCycle({
      baselineGenome: DEFAULT_ECHO_GENOME,
      generations: 2,
      populationSize: 4,
      seed: 42,
      dryRun: true,
      evaluateGenomeFn: async (g) => {
        const isMutant = JSON.stringify(g) !== baseJson;
        return {
          RecallAt5: isMutant ? 0.98 : 0.80,
          MRRAt10: isMutant ? 0.96 : 0.78,
          StaleFactSuppressionRate: 1.0,
          NegationTop1Acc: 1.0,
          AbstainPrecision: 1.0,
          FalseAbstainRate: 0.0,
          P95LatencyMs: 12,
        };
      },
      evaluateHoldoutFn: async (g) => {
        const isMutant = JSON.stringify(g) !== baseJson;
        return {
          RecallAt5: isMutant ? 0.65 : 0.92,
          MRRAt10: isMutant ? 0.60 : 0.90,
          StaleFactSuppressionRate: 1.0,
          NegationTop1Acc: 1.0,
          AbstainPrecision: 1.0,
          FalseAbstainRate: 0.0,
          P95LatencyMs: 12,
        };
      },
    });
    assert.equal(holdoutReject.promoted, false);
    assert.equal(holdoutReject.rejectReason, 'HOLDOUT_REGRESSION_REJECTED', 'Dev 涨分但 Holdout 下跌时双榜门禁必须拒绝晋级');
  } finally {
    seeded.store.close();
    cleanupDir(dir);
  }
});
