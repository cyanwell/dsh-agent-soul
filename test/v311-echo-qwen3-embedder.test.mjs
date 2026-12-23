import { describe, it, beforeEach, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { EventEmitter } from 'node:events';
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

import {
  EMBEDDER_PROFILES,
  EMBEDDER_TIERS,
  resolveEmbedderModelDir,
  buildEmbedderFingerprint,
  buildVectorSpecFromFingerprint,
  createEchoEmbedder,
} from '../tools/echo-embed.mjs';
import {
  recommendEmbedderTier,
  readEmbedderPreference,
  buildEmbedderFileUrl,
  createEchoEmbedderManager,
  collectTierWindowStats,
} from '../src/memory/echo-embedder-manager.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { classifyEchoWordContent } from '../src/db/echo-content-class.mjs';
import { registerEchoVectorModel } from '../src/db/echo-vectors.mjs';
import { putWindowVectors, windowsOf } from '../src/db/echo-windows.mjs';
import {
  loadWindowMatrix,
  invalidateVectorCache,
  vectorCacheStats,
  clearVectorCacheAll,
} from '../src/db/echo-vector-cache.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';
import {
  classifyHttp,
  HTTP_GET_READ_ROUTES,
  HTTP_WRITE_ROUTES,
} from '../src/security/write-manifest.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WINDOW_VECTORIZE_CLI = path.resolve(HERE, '..', 'tools', 'echo-window-vectorize.mjs');

const sha256 = (s) => createHash('sha256').update(s).digest('hex');

function makeNormalizedVector(dim, hotIndex = 0, secondIndex = null) {
  const arr = new Float32Array(dim);
  if (secondIndex === null) {
    arr[hotIndex % dim] = 1.0;
    return arr;
  }
  arr[hotIndex % dim] = 0.8;
  arr[secondIndex % dim] = 0.6;
  return arr;
}

function writeSyntheticModelDir(dir, tier) {
  const profile = EMBEDDER_PROFILES[tier];
  fs.mkdirSync(path.join(dir, 'onnx'), { recursive: true });
  const onnxBytes = Buffer.from(`synthetic-${tier}-onnx-weights-v311`);
  const tokBytes = Buffer.from(JSON.stringify({ tier, vocab: { a: 1 } }));
  const cfgBytes = Buffer.from(JSON.stringify({ hidden_size: profile.dimension }));
  fs.writeFileSync(path.join(dir, profile.onnxFile), onnxBytes);
  fs.writeFileSync(path.join(dir, 'tokenizer.json'), tokBytes);
  fs.writeFileSync(path.join(dir, 'config.json'), cfgBytes);
  return { onnxBytes, tokBytes, cfgBytes };
}

function seedEchoDb(dbPath, words) {
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  store.ensureReady();
  const now = new Date().toISOString();
  const db = store.db;
  const srcId = 'v311-test-source';
  db.prepare(
    'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
  ).run(
    srcId,
    '/synthetic/v311-corpus',
    'echo-index/1',
    'log',
    1,
    'committed',
    words.length,
    '{}',
    words.length,
    0,
    words.length,
    sha256('v311-src'),
    words.reduce((acc, w) => acc + w.text.length, 0),
    now,
    now,
    'v311-test',
  );
  const ins = db.prepare(
    'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
  );
  for (let i = 0; i < words.length; i += 1) {
    const w = words[i];
    ins.run(
      srcId,
      i,
      i + 1,
      w.t || now,
      w.session || 'sess-v311',
      'ws-test',
      i + 1,
      i,
      'log',
      w.role || 'user',
      'text',
      w.text.length,
      0,
      w.text,
      sha256(w.text),
      classifyEchoWordContent({ text: w.text, role: w.role || 'user' }),
    );
  }
  return { store, db, srcId };
}

function insertWindowVectorsForTier(db, srcId, tier, wordEntries, vecByWordOrd) {
  const fp = buildEmbedderFingerprint({
    tier,
    modelBytes: Buffer.from(`model-bytes-${tier}`),
    tokenizerBytes: Buffer.from(`tok-bytes-${tier}`),
    configBytes: Buffer.from(`cfg-bytes-${tier}`),
    transformersVersion: '4.3.2',
  });
  const spec = buildVectorSpecFromFingerprint(fp, {
    granularity: 'sentence-window',
    targetChars: 192,
    maxChars: 512,
    includeInjected: false,
  });
  const reg = registerEchoVectorModel(db, spec, { preferMetaOnly: true });
  const rows = [];
  for (let i = 0; i < wordEntries.length; i += 1) {
    const vec = vecByWordOrd[i];
    if (!vec) continue;
    const text = wordEntries[i].text;
    const wins = windowsOf(text, { targetChars: 192, maxChars: 512 });
    for (const win of wins) {
      rows.push({
        wordOrd: i,
        windowOrd: win.index,
        charStart: win.start,
        charEnd: win.end,
        text: win.text,
        sourceContentHash: sha256(text),
        vector: vec,
      });
    }
  }
  putWindowVectors(db, srcId, reg.modelKey, fp.dimension, rows, { mode: 'upsert', preferMetaOnly: true });
  return { fp, spec, modelKey: reg.modelKey, written: rows.length };
}

async function invokeHttp(method, urlPath, bodyObj, deps) {
  const req = new EventEmitter();
  req.method = method;
  req.url = urlPath;
  req.headers = { 'content-type': 'application/json' };
  req.destroy = () => {};

  const res = {
    statusCode: 0,
    headers: {},
    body: '',
    headersSent: false,
    writableEnded: false,
    writeHead(code, headers) {
      this.statusCode = code;
      this.headers = headers || {};
      this.headersSent = true;
    },
    end(chunk) {
      if (chunk) this.body += Buffer.isBuffer(chunk) ? chunk.toString('utf8') : String(chunk);
      this.writableEnded = true;
    },
  };

  const p = handleEchoQueryHttp(req, res, deps);
  if (bodyObj !== undefined) {
    queueMicrotask(() => {
      req.emit('data', Buffer.from(JSON.stringify(bodyObj), 'utf8'));
      req.emit('end');
    });
  } else {
    queueMicrotask(() => {
      req.emit('end');
    });
  }
  const handled = await p;
  return {
    handled,
    status: res.statusCode,
    json: res.body ? JSON.parse(res.body) : null,
  };
}

describe('ECHO v3.1.1 Multi-Embedder & Qwen3 Core Architecture', () => {
  let tmpRoot;
  let dataDir;
  let modelsRoot;

  beforeEach(() => {
    tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'agentsoul-v311-embedder-'));
    dataDir = path.join(tmpRoot, 'data');
    modelsRoot = path.join(tmpRoot, 'models');
    fs.mkdirSync(dataDir, { recursive: true });
    fs.mkdirSync(modelsRoot, { recursive: true });
  });

  afterEach(() => {
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  });

  it('defines accurate bge-small-zh and qwen3-0.6b profiles and runs 1024d last_token inference', async () => {
    assert.equal(EMBEDDER_TIERS['bge-small-zh'].dimension, 512);
    assert.equal(EMBEDDER_TIERS['bge-small-zh'].pooling, 'mean');
    assert.equal(EMBEDDER_TIERS['bge-small-zh'].dtype, 'q8');
    assert.equal(EMBEDDER_TIERS['bge-small-zh'].maxInputChars, 1000);

    assert.equal(EMBEDDER_PROFILES['qwen3-0.6b'].modelId, 'onnx-community/Qwen3-Embedding-0.6B-ONNX');
    assert.equal(EMBEDDER_PROFILES['qwen3-0.6b'].dimension, 1024);
    assert.equal(EMBEDDER_PROFILES['qwen3-0.6b'].pooling, 'last_token');
    assert.equal(EMBEDDER_PROFILES['qwen3-0.6b'].dtype, 'int8');
    assert.equal(EMBEDDER_PROFILES['qwen3-0.6b'].maxInputChars, 1500);
    assert.equal(
      EMBEDDER_PROFILES['qwen3-0.6b'].queryPrefix,
      'Instruct: Given a query, retrieve relevant passages\nQuery: ',
    );

    const qwenDir = path.join(modelsRoot, 'qwen3-embedding-0.6b');
    writeSyntheticModelDir(qwenDir, 'qwen3-0.6b');
    const resolved = resolveEmbedderModelDir('qwen3-0.6b', { dataDir, modelsRoot });
    assert.equal(resolved, qwenDir);

    let captured = null;
    const emb = await createEchoEmbedder({
      tier: 'qwen3-0.6b',
      modelDir: qwenDir,
      transformersVersion: '4.3.2',
      pipelineFactory: async ({ dtype, pooling, dimension }) => {
        assert.equal(dtype, 'int8');
        assert.equal(pooling, 'last_token');
        assert.equal(dimension, 1024);
        return async (texts, opts) => {
          captured = { texts, opts };
          const data = new Float32Array(texts.length * 1024);
          for (let i = 0; i < texts.length; i += 1) data[i * 1024 + 7] = 1;
          return { dims: [texts.length, 1024], data };
        };
      },
    });

    assert.equal(emb.tier, 'qwen3-0.6b');
    assert.equal(emb.dimension, 1024);
    assert.equal(emb.modelSpec.dimension, 1024);
    assert.equal(emb.fingerprint.modelId, 'onnx-community/Qwen3-Embedding-0.6B-ONNX');

    const qRes = await emb.embedQueries(['测试旗舰语义检索']);
    assert.equal(captured.texts[0], EMBEDDER_PROFILES['qwen3-0.6b'].queryPrefix + '测试旗舰语义检索');
    assert.deepEqual(captured.opts, { pooling: 'last_token', normalize: true });
    assert.equal(qRes[0].vector.length, 1024);
    assert.equal(qRes[0].vector[7], 1);

    const dRes = await emb.embedDocuments(['文档段落原文']);
    assert.equal(captured.texts[0], '文档段落原文');
    assert.equal(dRes[0].vector.length, 1024);
  });

  it('recommends qwen3-0.6b for 4GB+ discrete GPU or 16GB+ RAM, and bge-small-zh otherwise', () => {
    const gpuRec = recommendEmbedderTier({
      cpuCores: 6,
      totalRamGb: 8,
      hasDiscreteGpu: true,
      gpuVramMb: 4096,
      gpuName: 'Synthetic GPU 4GB',
    });
    assert.equal(gpuRec.recommendedTier, 'qwen3-0.6b');

    const ramRec = recommendEmbedderTier({
      cpuCores: 8,
      totalRamGb: 16,
      hasDiscreteGpu: false,
      gpuVramMb: 0,
    });
    assert.equal(ramRec.recommendedTier, 'qwen3-0.6b');

    const liteRec = recommendEmbedderTier({
      cpuCores: 4,
      totalRamGb: 8,
      hasDiscreteGpu: false,
      gpuVramMb: 512,
    });
    assert.equal(liteRec.recommendedTier, 'bge-small-zh');
  });

  it('downloads qwen3-0.6b from whitelisted mirrors with SSRF redirect guard and atomic persistence', async () => {
    assert.throws(
      () => buildEmbedderFileUrl('qwen3-0.6b', '../escape.onnx'),
      /非法/,
    );

    // 1. SSRF 重定向拦截验证
    const ssrfManager = createEchoEmbedderManager({
      dataDir,
      modelsRoot,
      fetchFn: async () => ({
        status: 302,
        ok: false,
        headers: new Headers({ location: 'https://evil.example.invalid/payload.onnx' }),
      }),
    });
    ssrfManager.startInstall({ tier: 'qwen3-0.6b', useMirror: true });
    const ssrfRes = await ssrfManager.waitForActiveDownload();
    assert.equal(ssrfRes.ok, false);
    assert.match(ssrfRes.error, /白名单|SSRF/);
    assert.equal(ssrfManager.inspectTier('qwen3-0.6b').installed, false);

    // 2. 白名单 + 受控 LFS 302 正常落盘
    const requestedUrls = [];
    const okManager = createEchoEmbedderManager({
      dataDir,
      modelsRoot,
      fetchFn: async (url) => {
        requestedUrls.push(url);
        if (url.endsWith('onnx/model_int8.onnx') && url.startsWith('https://hf-mirror.com/')) {
          return {
            status: 302,
            ok: false,
            headers: new Headers({ location: 'https://cdn-lfs-us-1.hf.co/repos/qwen3/model_int8.onnx' }),
          };
        }
        const payload = Buffer.from(`mock-content-for-${path.basename(url)}`);
        return {
          status: 200,
          ok: true,
          headers: new Headers({ 'content-length': String(payload.length) }),
          arrayBuffer: async () => payload.buffer.slice(payload.byteOffset, payload.byteOffset + payload.byteLength),
        };
      },
    });

    const startOut = okManager.startInstall({ tier: 'qwen3-0.6b', useMirror: true });
    assert.equal(startOut.ok, true);
    assert.equal(startOut.started, true);
    // 单飞防重
    const dupOut = okManager.startInstall({ tier: 'qwen3-0.6b', useMirror: true });
    assert.equal(dupOut.alreadyRunning, true);

    const doneOut = await okManager.waitForActiveDownload();
    assert.equal(doneOut.ok, true);
    assert.equal(doneOut.download.state, 'ready');
    assert.equal(doneOut.download.pct, 100);
    assert.equal(okManager.inspectTier('qwen3-0.6b').installed, true);
    assert.ok(requestedUrls.some((u) => u.startsWith('https://hf-mirror.com/onnx-community/Qwen3-Embedding-0.6B-ONNX/resolve/main/')));
    assert.ok(requestedUrls.some((u) => u.startsWith('https://cdn-lfs-us-1.hf.co/')));
  });

  it('coexists 512d & 1024d with zero overwrite, falls back to 512d before 1024d ready, then hot-switches to 1024d without dimension clash', async () => {
    const dbPath = path.join(tmpRoot, 'meta.sqlite');
    const words = [
      { text: '关于量子态超导相变与拓扑保护的早期实验记录。' },
      { text: '昨晚讨论了星舰热防护瓦在再入大气层时的热辐射特性。' },
      { text: '今天定下了多底座双维度物理隔离共存与零停机切换方案。' },
    ];
    const { store, db, srcId } = seedEchoDb(dbPath, words);

    try {
      // 准备本地模型文件目录
      const bgeDir = path.join(modelsRoot, 'bge-small-zh');
      const qwenDir = path.join(modelsRoot, 'qwen3-embedding-0.6b');
      writeSyntheticModelDir(bgeDir, 'bge-small-zh');
      writeSyntheticModelDir(qwenDir, 'qwen3-0.6b');

      // 先只建 BGE 512d 句窗向量
      const bgeInsert = insertWindowVectorsForTier(db, srcId, 'bge-small-zh', words, [
        makeNormalizedVector(512, 1),
        makeNormalizedVector(512, 2),
        makeNormalizedVector(512, 3),
      ]);
      assert.equal(bgeInsert.written, 3);

      const manager = createEchoEmbedderManager({
        dataDir,
        modelsRoot,
        dbPath,
      });

      // 激活 qwen3-0.6b，此时库里尚未建任何 1024d 向量
      const actBeforeBuild = manager.activateTier({ tier: 'qwen3-0.6b', db });
      assert.equal(actBeforeBuild.ok, true);
      assert.equal(actBeforeBuild.activeTier, 'qwen3-0.6b');
      // 核心铁律：1024d 尚未建出前，effectiveSearchTier 自动透明回落 512d，零停机！
      assert.equal(actBeforeBuild.effectiveSearchTier, 'bge-small-zh');
      assert.equal(manager.getEffectiveSearchTier(db), 'bge-small-zh');
      assert.equal(readEmbedderPreference(dataDir).activeTier, 'qwen3-0.6b');

      const loadedTiers = [];
      const kernel = createEchoMemoryKernel({
        dataDir,
        modelsRoot,
        db,
        embedderManager: manager,
        embedderFactory: async (tier) => {
          loadedTiers.push(tier);
          const profile = EMBEDDER_PROFILES[tier];
          return {
            tier,
            dimension: profile.dimension,
            fingerprint: { modelId: profile.modelId, dimension: profile.dimension },
            embedQueries: async () => [{
              vector: makeNormalizedVector(profile.dimension, tier === 'qwen3-0.6b' ? 20 : 2),
            }],
          };
        },
      });

      // 在 1024d 未建出前做 recall：必须平滑走 512d，不抛维度冲突！
      const recallFallback = await kernel.recall({
        sessionId: 'sess-fallback',
        query: '星舰热防护瓦再入大气层热辐射',
        limit: 3,
      });
      assert.equal(recallFallback.ok, true);
      assert.deepEqual(loadedTiers, ['bge-small-zh']);
      assert.equal(recallFallback.channels.vector.available, true);
      assert.equal(recallFallback.channels.vector.dimension, 512);
      assert.equal(recallFallback.channels.vector.modelKey, bgeInsert.modelKey);

      // 现在写入 Qwen3 1024d 句窗向量（独立 model_key，绝不覆盖旧 512d！）
      const qwenInsert = insertWindowVectorsForTier(db, srcId, 'qwen3-0.6b', words, [
        makeNormalizedVector(1024, 10),
        makeNormalizedVector(1024, 20),
        makeNormalizedVector(1024, 30),
      ]);
      assert.equal(qwenInsert.written, 3);
      assert.notEqual(qwenInsert.modelKey, bgeInsert.modelKey);

      // 校验旧 512d 向量完好无损
      const stats = collectTierWindowStats(db);
      assert.equal(stats.tiers['bge-small-zh'].windowCount, 3);
      assert.equal(stats.tiers['qwen3-0.6b'].windowCount, 3);
      assert.equal(stats.tiers['bge-small-zh'].coveragePct, 100);
      assert.equal(stats.tiers['qwen3-0.6b'].coveragePct, 100);

      // 1024d 已有向量后，getEffectiveSearchTier 立刻升为 qwen3-0.6b
      assert.equal(manager.getEffectiveSearchTier(db), 'qwen3-0.6b');

      // 直接验证 echoHybridSearch 精准维度匹配：1024d 命中 1024d，512d 命中 512d，零维度冲突！
      const h1024 = await echoHybridSearch(db, '星舰热防护瓦', {
        queryVector: makeNormalizedVector(1024, 20),
        limit: 3,
      });
      assert.equal(h1024.channels.vector.available, true);
      assert.equal(h1024.channels.vector.dimension, 1024);
      assert.equal(h1024.channels.vector.modelKey, qwenInsert.modelKey);

      const h512 = await echoHybridSearch(db, '量子态超导相变', {
        queryVector: makeNormalizedVector(512, 1),
        limit: 3,
      });
      assert.equal(h512.channels.vector.available, true);
      assert.equal(h512.channels.vector.dimension, 512);
      assert.equal(h512.channels.vector.modelKey, bgeInsert.modelKey);

      // kernel.recall 热切换生效：下一次检索自动走 qwen3-0.6b (1024d)
      const recallQwen = await kernel.recall({
        sessionId: 'sess-qwen',
        query: '星舰热防护瓦再入大气层热辐射',
        limit: 3,
      });
      assert.equal(recallQwen.ok, true);
      assert.deepEqual(loadedTiers, ['bge-small-zh', 'qwen3-0.6b']);
      assert.equal(recallQwen.channels.vector.dimension, 1024);
      assert.equal(recallQwen.channels.vector.modelKey, qwenInsert.modelKey);

      // 无损切换回退到 bge-small-zh：下一次 recall 立即回落 512d
      const rollbackAct = manager.activateTier({ tier: 'bge-small-zh', db });
      assert.equal(rollbackAct.ok, true);
      assert.equal(rollbackAct.effectiveSearchTier, 'bge-small-zh');

      const recallBack = await kernel.recall({
        sessionId: 'sess-back',
        query: '星舰热防护瓦再入大气层热辐射',
        limit: 3,
      });
      assert.equal(recallBack.ok, true);
      assert.equal(recallBack.channels.vector.dimension, 512);
      assert.equal(recallBack.channels.vector.modelKey, bgeInsert.modelKey);

      kernel.close();
      manager.close();
    } finally {
      store.close();
    }
  });

  it('vectorizes newest words first with --tier=qwen3-0.6b without touching bge-small-zh vectors or injected rows', () => {
    const dbPath = path.join(tmpRoot, 'cli-meta.sqlite');
    const words = [
      { text: '第零条：最早的架构讨论历史记录。' },
      { text: '<system-reminder>这是系统注入提示块，必须跳过不能建句窗向量。</system-reminder>' },
      { text: '第二条：中期性能优化与缓存分层设计。' },
      { text: '第三条：最新的旗舰底座 1024 维向量优先构建测试。' },
    ];
    const { store, db, srcId } = seedEchoDb(dbPath, words);
    // 先预存一套 512d bge-small-zh 向量，确认后续跑 qwen3 绝不覆盖或清空它
    const bgePre = insertWindowVectorsForTier(db, srcId, 'bge-small-zh', words, [
      makeNormalizedVector(512, 0),
      null,
      makeNormalizedVector(512, 2),
      makeNormalizedVector(512, 3),
    ]);
    store.close();

    const qwenDir = path.join(modelsRoot, 'qwen3-embedding-0.6b');
    writeSyntheticModelDir(qwenDir, 'qwen3-0.6b');

    const fakeEmbedMod = [
      'export const DEFAULT_MODEL_DIR = process.env.ECHO_TEST_QWEN_DIR;',
      'export const EMBEDDER_PROFILES = { "qwen3-0.6b": { tier: "qwen3-0.6b", onnxFile: "onnx/model_int8.onnx", dimension: 1024 } };',
      'export function resolveEmbedderModelDir() { return process.env.ECHO_TEST_QWEN_DIR; }',
      `export function buildEmbedderFingerprint() { return { modelId: 'onnx-community/Qwen3-Embedding-0.6B-ONNX', modelRevision: 'local-ondemand-int8', modelSha256: '${'d'.repeat(64)}', tokenizerSha256: '${'e'.repeat(64)}', configSha256: '${'f'.repeat(64)}', queryPrefix: 'Instruct: Given a query, retrieve relevant passages\\nQuery: ', documentPrefix: '', maxInputChars: 1500, truncation: 'slice-code-units-before-tokenization', pooling: 'last_token', dtype: 'int8', normalized: true, dimension: 1024 }; }`,
      'export const buildModelFingerprint = buildEmbedderFingerprint;',
      'export async function createEchoEmbedder() { return { device() { return "mock-dml"; }, async embedDocuments(texts) { return texts.map((_, idx) => { const v = new Float32Array(1024); v[(idx + 5) % 1024] = 1; return { vector: v }; }); } }; }',
      'export const createBgeEmbedder = createEchoEmbedder;',
    ].join('\n');

    const loaderPath = path.join(tmpRoot, 'qwen-cli-loader.mjs');
    const cliUrl = pathToFileURL(WINDOW_VECTORIZE_CLI).href;
    const embedUrl = 'data:text/javascript,' + encodeURIComponent(fakeEmbedMod);
    fs.writeFileSync(
      loaderPath,
      `export async function resolve(specifier, context, nextResolve) {
        if (specifier === './echo-embed.mjs' && context.parentURL === ${JSON.stringify(cliUrl)}) {
          return { url: ${JSON.stringify(embedUrl)}, shortCircuit: true };
        }
        return nextResolve(specifier, context);
      }\n`,
    );

    // 第一轮：--tier=qwen3-0.6b --incremental --newest-first --max-words 2（应优先建 word_ord=3 和 word_ord=2）
    const run1 = spawnSync(
      process.execPath,
      [
        '--experimental-loader', pathToFileURL(loaderPath).href,
        WINDOW_VECTORIZE_CLI,
        '--db', dbPath,
        '--tier=qwen3-0.6b',
        '--incremental',
        '--newest-first',
        '--max-words', '2',
      ],
      {
        cwd: path.resolve(HERE, '..'),
        encoding: 'utf8',
        env: { ...process.env, ECHO_TEST_QWEN_DIR: qwenDir },
      },
    );
    assert.equal(run1.status, 0, `run1 failed: ${run1.stderr}\n${run1.stdout}`);
    const mkMatch = /windowModelKey=([a-f0-9]{64})/.exec(run1.stdout);
    assert.ok(mkMatch, 'must report qwen3 windowModelKey');
    const qwenModelKey = mkMatch[1];
    assert.notEqual(qwenModelKey, bgePre.modelKey);

    const checkStore1 = openMetaStore({ path: dbPath, mode: 'readonly' });
    try {
      const qwenOrds1 = checkStore1.db
        .prepare('SELECT word_ord FROM echo_word_windows WHERE echo_source_id=? AND model_key=? ORDER BY word_ord')
        .all(srcId, qwenModelKey)
        .map((r) => Number(r.word_ord));
      assert.deepEqual(qwenOrds1, [2, 3]);

      // 旧 bge-small-zh 512d 向量完好无损
      const bgeCount = checkStore1.db
        .prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE echo_source_id=? AND model_key=?')
        .get(srcId, bgePre.modelKey).n;
      assert.equal(bgeCount, 3);
    } finally {
      checkStore1.close();
    }

    // 第二轮：再跑 --incremental --newest-first --max-words 2（应跳过已建 3/2、跳过注入行 1、补建 0）
    const run2 = spawnSync(
      process.execPath,
      [
        '--experimental-loader', pathToFileURL(loaderPath).href,
        WINDOW_VECTORIZE_CLI,
        '--db', dbPath,
        '--tier=qwen3-0.6b',
        '--incremental',
        '--newest-first',
        '--max-words', '2',
      ],
      {
        cwd: path.resolve(HERE, '..'),
        encoding: 'utf8',
        env: { ...process.env, ECHO_TEST_QWEN_DIR: qwenDir },
      },
    );
    assert.equal(run2.status, 0, `run2 failed: ${run2.stderr}\n${run2.stdout}`);

    const checkStore2 = openMetaStore({ path: dbPath, mode: 'readonly' });
    try {
      const qwenOrds2 = checkStore2.db
        .prepare('SELECT word_ord FROM echo_word_windows WHERE echo_source_id=? AND model_key=? ORDER BY word_ord')
        .all(srcId, qwenModelKey)
        .map((r) => Number(r.word_ord));
      assert.deepEqual(qwenOrds2, [0, 2, 3]);
    } finally {
      checkStore2.close();
    }
  });

  it('enforces write-manifest & readonly 403 gate and serves full GET/POST /api/echo/embedder/* contract', async () => {
    // 1. write-manifest 契约检查
    assert.ok(HTTP_GET_READ_ROUTES.includes('/api/echo/embedder/status'));
    assert.equal(classifyHttp('GET', '/api/echo/embedder/status').verdict, 'read');
    for (const route of [
      'POST /api/echo/embedder/install',
      'POST /api/echo/embedder/activate',
      'POST /api/echo/embedder/build-windows',
    ]) {
      assert.ok(Object.prototype.hasOwnProperty.call(HTTP_WRITE_ROUTES, route), `missing in HTTP_WRITE_ROUTES: ${route}`);
      const [method, pathname] = route.split(' ');
      assert.equal(classifyHttp(method, pathname).verdict, 'write');
    }

    // 2. 构造 DB + manager（注入 mock hardware + mock fetch + mock spawn）
    const dbPath = path.join(tmpRoot, 'http-meta.sqlite');
    const words = [{ text: '用于测试 HTTP 状态接口的一条真实语料。' }];
    const { store, db, srcId } = seedEchoDb(dbPath, words);
    insertWindowVectorsForTier(db, srcId, 'bge-small-zh', words, [makeNormalizedVector(512, 0)]);
    store.close();

    writeSyntheticModelDir(path.join(modelsRoot, 'bge-small-zh'), 'bge-small-zh');

    const spawnedCommands = [];
    const fakeSpawn = (cmd, args) => {
      spawnedCommands.push({ cmd, args });
      const child = new EventEmitter();
      child.pid = 42424;
      child.stdout = new EventEmitter();
      child.stderr = new EventEmitter();
      child.kill = () => {};
      setTimeout(() => {
        child.stdout.emit('data', Buffer.from('{"wordsScanned":1,"windowsWritten":1,"inDb":1}\n'));
        child.emit('close', 0);
      }, 20);
      return child;
    };

    const mgr = createEchoEmbedderManager({
      dataDir,
      modelsRoot,
      dbPath,
      hardwareDetector: async () => ({
        platform: 'win32',
        arch: 'x64',
        cpuCores: 12,
        totalRamGb: 32,
        hasDiscreteGpu: true,
        gpuName: 'Synthetic RTX 8GB',
        gpuVramMb: 8192,
        gpuVendor: 'nvidia',
        summary: '12 核 CPU · 32 GB 内存 · 8 GB 独显',
      }),
      fetchFn: async (url) => {
        const buf = Buffer.from(`bytes-${path.basename(url)}`);
        return {
          status: 200,
          ok: true,
          headers: new Headers({ 'content-length': String(buf.length) }),
          arrayBuffer: async () => buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength),
        };
      },
      spawnFn: fakeSpawn,
    });

    const baseDeps = {
      dataDir,
      modelsRoot,
      metaDbPath: dbPath,
      embedderManager: mgr,
      auth: { ok: () => true },
      readonly: false,
    };

    // 3. GET /api/echo/embedder/status
    const st1 = await invokeHttp('GET', '/api/echo/embedder/status', undefined, baseDeps);
    assert.equal(st1.handled, true);
    assert.equal(st1.status, 200);
    assert.equal(st1.json.ok, true);
    assert.equal(st1.json.activeTier, 'bge-small-zh');
    assert.equal(st1.json.effectiveSearchTier, 'bge-small-zh');
    assert.equal(st1.json.recommendedTier, 'qwen3-0.6b');
    assert.equal(st1.json.hardware.gpuVramMb, 8192);
    assert.equal(st1.json.tiers.length, 2);
    const bgeTierInfo = st1.json.tiers.find((t) => t.tier === 'bge-small-zh');
    const qwenTierInfo = st1.json.tiers.find((t) => t.tier === 'qwen3-0.6b');
    assert.equal(bgeTierInfo.dimension, 512);
    assert.equal(bgeTierInfo.installed, true);
    assert.equal(bgeTierInfo.active, true);
    assert.equal(bgeTierInfo.bundled, true);
    assert.equal(bgeTierInfo.windowCount, 1);
    assert.equal(qwenTierInfo.dimension, 1024);
    assert.equal(qwenTierInfo.installed, false);
    assert.equal(qwenTierInfo.active, false);
    assert.equal(qwenTierInfo.bundled, false);
    assert.equal(qwenTierInfo.windowCount, 0);

    // 4. 只读 403 门禁检查（全部写路由必须拒 403 SOUL_READONLY，GET 仍放行）
    const roDeps = { ...baseDeps, readonly: true };
    const roStatus = await invokeHttp('GET', '/api/echo/embedder/status', undefined, roDeps);
    assert.equal(roStatus.status, 200);

    for (const [ep, payload] of [
      ['/api/echo/embedder/install', { tier: 'qwen3-0.6b' }],
      ['/api/echo/embedder/activate', { tier: 'bge-small-zh' }],
      ['/api/echo/embedder/build-windows', { tier: 'bge-small-zh' }],
    ]) {
      const roRes = await invokeHttp('POST', ep, payload, roDeps);
      assert.equal(roRes.status, 403, `${ep} must return 403 in readonly mode`);
      assert.equal(roRes.json.code, 'SOUL_READONLY');
    }

    // 5. 未安装时 activate qwen3-0.6b 返回 409 MODEL_NOT_INSTALLED
    const actUninstalled = await invokeHttp('POST', '/api/echo/embedder/activate', { tier: 'qwen3-0.6b' }, baseDeps);
    assert.equal(actUninstalled.status, 409);
    assert.equal(actUninstalled.json.code, 'MODEL_NOT_INSTALLED');

    // 6. POST /api/echo/embedder/install → 等待完成 → activate + startBuild → build-windows
    const instRes = await invokeHttp('POST', '/api/echo/embedder/install', { tier: 'qwen3-0.6b', useMirror: true }, baseDeps);
    assert.equal(instRes.status, 200);
    assert.equal(instRes.json.ok, true);
    assert.equal(instRes.json.tier, 'qwen3-0.6b');
    await mgr.waitForActiveDownload();

    const actRes = await invokeHttp('POST', '/api/echo/embedder/activate', { tier: 'qwen3-0.6b', startBuild: true, maxWords: 500 }, baseDeps);
    assert.equal(actRes.status, 200);
    assert.equal(actRes.json.ok, true);
    assert.equal(actRes.json.activeTier, 'qwen3-0.6b');
    assert.equal(actRes.json.effectiveSearchTier, 'bge-small-zh'); // 1024d 尚未落库时自动安全回落 512d
    assert.equal(actRes.json.buildStarted, true);
    assert.equal(spawnedCommands.length, 1);
    assert.ok(spawnedCommands[0].args.includes('--tier=qwen3-0.6b'));
    assert.ok(spawnedCommands[0].args.includes('--newest-first'));

    // 等待 fake build 完成后再显式调 POST /api/echo/embedder/build-windows
    await new Promise((r) => setTimeout(r, 50));
    const buildRes = await invokeHttp('POST', '/api/echo/embedder/build-windows', { tier: 'qwen3-0.6b', maxWords: 200 }, baseDeps);
    assert.equal(buildRes.status, 200);
    assert.equal(buildRes.json.ok, true);
    assert.equal(buildRes.json.started, true);
    assert.equal(buildRes.json.tier, 'qwen3-0.6b');
    assert.ok(typeof buildRes.json.message === 'string' && buildRes.json.message.length > 0);

    await new Promise((r) => setTimeout(r, 50));
    mgr.close();
  });

  it('reuses path-keyed vector matrix cache across short-lived readonly db handles and invalidates across connections', () => {
    clearVectorCacheAll();
    const dbPath = path.join(tmpRoot, 'shared-cache-meta.sqlite');
    const sampleWords = [
      { text: 'ECHO v3.1.1 路径键复用缓存防止短只读连接反复扫表' },
      { text: 'Qwen3-Embedding-0.6B 1024d 语义检索在 15.6 GB 大库上实现百毫秒热召回' },
    ];
    const { store: rwStore, db: rwDb, srcId: sourceId } = seedEchoDb(dbPath, sampleWords);
    const { modelKey } = insertWindowVectorsForTier(
      rwDb,
      sourceId,
      'qwen3-0.6b',
      sampleWords,
      [makeNormalizedVector(1024, 1), makeNormalizedVector(1024, 2)],
    );

    // 打开两个完全独立的短生命周期只读连接，验证第二次直接命中同一份内存矩阵（零重建、零泄漏）
    const ro1 = openMetaStore({ path: dbPath, mode: 'readonly' });
    const m1 = loadWindowMatrix(ro1.db, sourceId, modelKey);
    ro1.close();

    const ro2 = openMetaStore({ path: dbPath, mode: 'readonly' });
    const m2 = loadWindowMatrix(ro2.db, sourceId, modelKey);
    ro2.close();

    assert.strictEqual(m1, m2, 'second readonly handle on the same dbPath must reuse the cached Float32Array matrix');
    const statsBefore = vectorCacheStats().filter((x) => x.key === `w|${sourceId}|${modelKey}`);
    assert.equal(statsBefore.length, 1, 'path-keyed cache must keep exactly one entry per (dbPath, source, model)');

    // 写连接执行 invalidateVectorCache 必须立刻穿透到共享路径缓存
    const removed = invalidateVectorCache(rwDb, sourceId, modelKey);
    assert.equal(removed, 1);
    const statsAfter = vectorCacheStats().filter((x) => x.key === `w|${sourceId}|${modelKey}`);
    assert.equal(statsAfter.length, 0);

    // 失效后再次只读打开应重新构建新矩阵对象
    const ro3 = openMetaStore({ path: dbPath, mode: 'readonly' });
    const m3 = loadWindowMatrix(ro3.db, sourceId, modelKey);
    ro3.close();
    assert.notStrictEqual(m3, m1, 'after write-side invalidation, readonly handle must rebuild a fresh matrix');

    rwStore.close();
    clearVectorCacheAll();
  });
});
