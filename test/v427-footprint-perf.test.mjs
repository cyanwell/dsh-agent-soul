import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { openDatabase, configureConnection } from '../src/db/engine.mjs';
import { isDiagProbesEnabled, installLoopStallProbe, installDiagProbes } from '../src/util/core-guard.mjs';
import { installFsWatch } from '../src/util/fs-watch.mjs';
import {
  loadWordMatrix,
  vectorCacheStats,
  clearVectorCache,
  clearVectorCacheAll,
} from '../src/db/echo-vector-cache.mjs';
import { createOnnxReranker } from '../src/db/echo-reranker.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { PAYLOAD_TREES, listPayloadFiles } from '../tools/payload-policy.mjs';
import { shouldSkipModelAsset, copyModelTreeFiltered } from '../tools/make-dist.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

// ── 1. [P0-9] SQLite 全局性能 PRAGMA ────────────────────────────────────────

test('P0-9: configureConnection applies cache_size / temp_store / mmap_size / wal_autocheckpoint safely for RW and RO connections', () => {
  const dir = makeTempDir('as-v427-pragma-');
  const dbPath = path.join(dir, 'test.sqlite');
  let rwDb = null;
  let roDb = null;
  try {
    rwDb = openDatabase(dbPath, { readOnly: false });
    const rwInfo = configureConnection(rwDb, { readOnly: false, timeoutMs: 2500 });
    rwDb.exec('CREATE TABLE IF NOT EXISTS t (id INTEGER PRIMARY KEY, v TEXT)');
    rwDb.exec("INSERT INTO t (v) VALUES ('ok')");

    assert.equal(rwDb.prepare('PRAGMA cache_size').get().cache_size, -16384);
    assert.equal(rwDb.prepare('PRAGMA temp_store').get().temp_store, 2); // 2 = MEMORY
    assert.equal(rwDb.prepare('PRAGMA mmap_size').get().mmap_size, 134217728);
    assert.equal(String(rwDb.prepare('PRAGMA journal_mode').get().journal_mode).toLowerCase(), 'wal');
    assert.equal(rwDb.prepare('PRAGMA wal_autocheckpoint').get().wal_autocheckpoint, 1000);
    assert.equal(rwInfo.cacheSize, -16384);
    assert.equal(rwInfo.tempStore, 2);
    assert.equal(rwInfo.mmapSize, 134217728);
    assert.equal(rwInfo.walAutocheckpoint, 1000);

    // 只读连接同样必须安全配置性能 PRAGMA 且不抛异常
    roDb = openDatabase(dbPath, { readOnly: true });
    const roInfo = configureConnection(roDb, { readOnly: true, timeoutMs: 1000 });
    assert.equal(roInfo.readOnly, true);
    assert.equal(roDb.prepare('PRAGMA cache_size').get().cache_size, -16384);
    assert.equal(roDb.prepare('PRAGMA temp_store').get().temp_store, 2);
    assert.equal(roDb.prepare('PRAGMA mmap_size').get().mmap_size, 134217728);
    assert.equal(roDb.prepare('SELECT v FROM t').get().v, 'ok');
  } finally {
    try { roDb?.close(); } catch {}
    try { rwDb?.close(); } catch {}
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 2. [P0-10] 生产默认关闭 50ms 探针与全局 fs.*Sync 劫持 ──────────────────

test('P0-10: core-guard keeps 50ms probe and fs.*Sync monkey-patch off unless AGENT_SOUL_DIAG_PROBES=1', () => {
  const dir = makeTempDir('as-v427-guard-');
  const origReadFileSync = fs.readFileSync;
  let diagEnabledHandle = null;
  try {
    assert.equal(isDiagProbesEnabled({}), false);
    assert.equal(isDiagProbesEnabled({ AGENT_SOUL_DIAG_PROBES: '0' }), false);
    assert.equal(isDiagProbesEnabled({ AGENT_SOUL_DIAG_PROBES: '1' }), true);

    let spanCalled = 0;
    let fsWatchCalled = 0;
    const offRes = installDiagProbes({
      dataDir: dir,
      env: {},
      phase: 'startup',
      installSpanTimer: () => { spanCalled += 1; return { enabled: true }; },
      installFsWatch: (opts) => { fsWatchCalled += 1; return installFsWatch(opts); },
    });

    assert.equal(offRes.enabled, false);
    assert.equal(offRes.loopProbe.enabled, false);
    assert.equal(offRes.loopProbe.timer, null);
    assert.equal(offRes.spanTimer.enabled, false);
    assert.equal(offRes.fsWatch.enabled, false);
    assert.equal(offRes.fsWatch.installed, false);
    assert.equal(spanCalled, 0);
    assert.equal(fsWatchCalled, 0);
    assert.equal(fs.readFileSync, origReadFileSync, '未开 AGENT_SOUL_DIAG_PROBES=1 时绝不可劫持 fs.readFileSync');

    // 未启用状态下 setPhase 仍应安全可用、不抛异常
    offRes.loopProbe.setPhase('running');
    assert.equal(offRes.loopProbe.state.phase, 'running');

    // installLoopStallProbe 显式走 respectEnv 时同样不装定时器
    const gatedProbe = installLoopStallProbe({
      logFile: path.join(dir, 'loop-stall.log'),
      respectEnv: true,
      env: {},
    });
    assert.equal(gatedProbe.enabled, false);
    assert.equal(gatedProbe.timer, null);

    // 显式开启 AGENT_SOUL_DIAG_PROBES=1 时才真正装探针（此处不真实劫持当前测试进程的 fs，传 mock 回调校验）
    let enabledSpanCalls = 0;
    let enabledFsCalls = 0;
    diagEnabledHandle = installDiagProbes({
      dataDir: dir,
      env: { AGENT_SOUL_DIAG_PROBES: '1' },
      sampleMs: 50,
      installSpanTimer: () => { enabledSpanCalls += 1; return { enabled: true }; },
      installFsWatch: () => { enabledFsCalls += 1; return { installed: true }; },
    });
    assert.equal(diagEnabledHandle.enabled, true);
    assert.equal(diagEnabledHandle.loopProbe.enabled, true);
    assert.ok(diagEnabledHandle.loopProbe.timer, '开启 AGENT_SOUL_DIAG_PROBES=1 时应安装定时器');
    assert.equal(enabledSpanCalls, 1);
    assert.equal(enabledFsCalls, 1);
  } finally {
    if (diagEnabledHandle?.loopProbe?.timer) clearInterval(diagEnabledHandle.loopProbe.timer);
    if (diagEnabledHandle?.loopProbe?.state?.gcObserver) {
      try { diagEnabledHandle.loopProbe.state.gcObserver.disconnect(); } catch {}
    }
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 3. [P1-1a] echo-vector-cache 空闲自动卸载与无缝重建 ────────────────────

function buildMinimalVectorDb(dbPath) {
  const db = openDatabase(dbPath, { readOnly: false });
  configureConnection(db, { readOnly: false });
  db.exec(`
    CREATE TABLE echo_index_sources (
      echo_source_id TEXT PRIMARY KEY,
      namespace TEXT NOT NULL,
      generation INTEGER NOT NULL,
      state TEXT NOT NULL,
      source_sha256 TEXT NOT NULL,
      cursor_seq INTEGER NOT NULL
    );
    CREATE TABLE echo_words (
      echo_source_id TEXT NOT NULL,
      word_ord INTEGER NOT NULL,
      session TEXT NOT NULL,
      seq INTEGER NOT NULL,
      text TEXT NOT NULL,
      content_hash TEXT NOT NULL,
      PRIMARY KEY (echo_source_id, word_ord)
    );
    CREATE TABLE echo_vector_models (
      model_key TEXT PRIMARY KEY,
      dimension INTEGER NOT NULL
    );
    CREATE TABLE echo_word_vectors (
      echo_source_id TEXT NOT NULL,
      model_key TEXT NOT NULL,
      word_ord INTEGER NOT NULL,
      vector_dimension INTEGER NOT NULL,
      vector_blob BLOB NOT NULL,
      vector_sha256 TEXT NOT NULL,
      source_content_hash TEXT NOT NULL,
      PRIMARY KEY (echo_source_id, model_key, word_ord)
    );
  `);
  db.prepare(`INSERT INTO echo_index_sources VALUES (?, ?, ?, ?, ?, ?)`)
    .run('src1', 'v4log', 1, 'committed', 'sha-src1', 1);
  db.prepare(`INSERT INTO echo_vector_models VALUES (?, ?)`).run('m1', 4);

  const vec = new Float32Array([0.5, 0.5, 0.5, 0.5]);
  const blob = Buffer.from(vec.buffer, vec.byteOffset, vec.byteLength);
  const vSha = crypto.createHash('sha256').update(blob).digest('hex');
  db.prepare(`INSERT INTO echo_words VALUES (?, ?, ?, ?, ?, ?)`)
    .run('src1', 1, 'sess-a', 1, 'hello vector cache', 'ch-1');
  db.prepare(`INSERT INTO echo_word_vectors VALUES (?, ?, ?, ?, ?, ?, ?)`)
    .run('src1', 'm1', 1, 4, blob, vSha, 'ch-1');
  return db;
}

test('P1-1: echo-vector-cache evicts cached Float32 matrix after idle TTL and rebuilds cleanly on next query', async () => {
  const dir = makeTempDir('as-v427-veccache-');
  const dbPath = path.join(dir, 'vec.sqlite');
  const prevIdle = process.env.AGENT_SOUL_VECTOR_CACHE_IDLE_MS;
  let db = null;
  try {
    clearVectorCacheAll();
    process.env.AGENT_SOUL_VECTOR_CACHE_IDLE_MS = '60';
    db = buildMinimalVectorDb(dbPath);

    const m1 = loadWordMatrix(db, 'src1', 'm1');
    assert.equal(m1.n, 1);
    assert.equal(m1.dim, 4);
    assert.equal(vectorCacheStats().length, 1);

    // TTL 内立即重查：命中同一矩阵实例
    const m2 = loadWordMatrix(db, 'src1', 'm1');
    assert.equal(m2, m1);

    // 超过空闲 TTL 后应自动驱逐释放矩阵
    await sleep(130);
    assert.equal(vectorCacheStats().length, 0, '超过 idle TTL 后矩阵应已被自动驱逐释放');

    // 再次查询：无缝重建并重新入缓存
    const m3 = loadWordMatrix(db, 'src1', 'm1');
    assert.notEqual(m3, m1);
    assert.equal(m3.n, 1);
    assert.equal(m3.dim, 4);
    assert.equal(vectorCacheStats().length, 1);

    // 手动 clearVectorCache() 仍可用
    clearVectorCache();
    assert.equal(vectorCacheStats().length, 0);
  } finally {
    clearVectorCacheAll();
    if (prevIdle === undefined) delete process.env.AGENT_SOUL_VECTOR_CACHE_IDLE_MS;
    else process.env.AGENT_SOUL_VECTOR_CACHE_IDLE_MS = prevIdle;
    try { db?.close(); } catch {}
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 4. [P1-1b & P1-1c] Reranker 与 EchoKernel 模型空闲自动卸载 ─────────────

test('P1-1: createOnnxReranker releases idle ONNX session after AGENT_SOUL_MODEL_IDLE_MS and reloads on next call', async () => {
  const dir = makeTempDir('as-v427-rerank-idle-');
  const prevIdle = process.env.AGENT_SOUL_MODEL_IDLE_MS;
  let reranker = null;
  try {
    process.env.AGENT_SOUL_MODEL_IDLE_MS = '60';
    const tierDir = path.join(dir, 'models', 'reranker', 'base');
    fs.mkdirSync(tierDir, { recursive: true });
    fs.writeFileSync(path.join(tierDir, 'model_quantized.onnx'), Buffer.from('fake-onnx-model'));
    fs.writeFileSync(path.join(tierDir, 'config.json'), JSON.stringify({ model_type: 'bert' }));
    fs.writeFileSync(path.join(tierDir, 'tokenizer.json'), JSON.stringify({
      model: { vocab: { '[CLS]': 0, '[PAD]': 1, '[SEP]': 2, '[UNK]': 3, hello: 4, world: 5 } },
    }));

    let createCount = 0;
    let releaseCount = 0;
    const mockOrt = {
      Tensor: class MockTensor {
        constructor(type, data, dims) { this.type = type; this.data = data; this.dims = dims; }
      },
      InferenceSession: {
        async create() {
          createCount += 1;
          return {
            inputNames: ['input_ids', 'attention_mask'],
            outputNames: ['logits'],
            async run(feeds) {
              const batch = feeds.input_ids.dims[0];
              const out = new Float32Array(batch);
              for (let i = 0; i < batch; i += 1) out[i] = 1.5 - i * 0.5;
              return { logits: { data: out } };
            },
            async release() { releaseCount += 1; },
          };
        },
      },
    };

    reranker = createOnnxReranker({
      dataDir: dir,
      preferredTier: 'base',
      ortLoader: async () => mockOrt,
      transformersLoader: async () => null,
      platform: 'linux',
    });

    const r1 = await reranker.rerank('hello', ['hello world', 'other']);
    assert.equal(r1.reranked, true);
    assert.equal(createCount, 1);
    assert.equal(releaseCount, 0);
    assert.equal(reranker.isSessionLoaded(), true);

    // 紧接着再查一次：复用已有 session
    const r2 = await reranker.rerank('hello', ['hello world', 'other']);
    assert.equal(r2.reranked, true);
    assert.equal(createCount, 1);

    // 超过空闲 TTL 后自动释放 session
    await sleep(130);
    assert.equal(releaseCount, 1, '空闲超阈值后应自动 release ONNX session');
    assert.equal(reranker.isSessionLoaded(), false);

    // 下次请求无缝重新加载
    const r3 = await reranker.rerank('hello', ['hello world', 'other']);
    assert.equal(r3.reranked, true);
    assert.equal(createCount, 2, '自动释放后下次调用应无缝重建 session');
    assert.equal(reranker.isSessionLoaded(), true);
  } finally {
    await reranker?.dispose?.();
    if (prevIdle === undefined) delete process.env.AGENT_SOUL_MODEL_IDLE_MS;
    else process.env.AGENT_SOUL_MODEL_IDLE_MS = prevIdle;
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('P1-1: EchoMemoryKernel evicts idle cached embedder via AGENT_SOUL_MODEL_IDLE_MS and reloads cleanly', async () => {
  const prevIdle = process.env.AGENT_SOUL_MODEL_IDLE_MS;
  let kernel = null;
  try {
    process.env.AGENT_SOUL_MODEL_IDLE_MS = '60';
    let loadCount = 0;
    let disposeCount = 0;
    const mockEmbedderManager = {
      getEffectiveSearchTier: () => 'qwen3-0.6b',
    };
    kernel = createEchoMemoryKernel({
      readonly: true,
      embedderManager: mockEmbedderManager,
      embedderFactory: async (tier) => {
        loadCount += 1;
        return {
          tier,
          id: loadCount,
          async embedQueries() { return []; },
          async dispose() { disposeCount += 1; },
        };
      },
    });

    const e1 = await kernel.getActiveEmbedder(null);
    const e2 = await kernel.getActiveEmbedder(null);
    assert.equal(loadCount, 1);
    assert.equal(e1, e2);
    assert.equal(disposeCount, 0);

    await sleep(130);
    assert.equal(disposeCount, 1, '空闲超阈值后应自动 dispose 并移除缓存的 embedder');

    const e3 = await kernel.getActiveEmbedder(null);
    assert.equal(loadCount, 2, '卸载后下次查询应无缝重新加载 embedder');
    assert.notEqual(e3, e1);
  } finally {
    kernel?.close?.();
    if (prevIdle === undefined) delete process.env.AGENT_SOUL_MODEL_IDLE_MS;
    else process.env.AGENT_SOUL_MODEL_IDLE_MS = prevIdle;
  }
});

// ── 5. [P0-1 & P0-2] 分发包去重与死肉依赖过滤 ──────────────────────────────

test('P0-1 & P0-2: payload-policy deduplicates wallpapers and make-dist filter drops dead deps while keeping runtime loadable', async () => {
  // P0-1: wallpapers 不再打进 app/<ver>/ 载荷（唯一一份由 make-dist.mjs 复制在安装根目录）
  assert.equal(PAYLOAD_TREES.includes('wallpapers'), false, 'PAYLOAD_TREES 不应再重复包含 wallpapers');
  assert.equal(PAYLOAD_TREES.includes('gsv.cpp'), true, 'PAYLOAD_TREES 应保留 gsv.cpp 以兼容既有契约');
  const payload = listPayloadFiles(REPO_ROOT);
  assert.equal(payload.some((p) => p.startsWith('wallpapers/')), false, 'app/<ver> 清单不应包含重复 wallpapers/');

  // P0-2: 精确过滤规则校验
  const mustSkip = [
    'bge-small-zh/node_modules/@img/sharp-win32-x64/lib/sharp-win32-x64.node',
    'bge-small-zh/node_modules/@img/colour/index.js',
    'bge-small-zh/node_modules/sharp/lib/sharp.js',
    'bge-small-zh/node_modules/@huggingface/transformers/dist/transformers.web.js',
    'bge-small-zh/node_modules/@huggingface/transformers/dist/transformers.js',
    'bge-small-zh/node_modules/@huggingface/transformers/dist/transformers.min.js',
    'bge-small-zh/node_modules/@huggingface/transformers/dist/transformers.node.min.mjs',
    'bge-small-zh/node_modules/@huggingface/transformers/dist/transformers.node.min.cjs',
    'bge-small-zh/node_modules/@huggingface/transformers/dist/ort-wasm-simd-threaded.jsep.mjs',
    'bge-small-zh/node_modules/@huggingface/transformers/types/transformers.d.ts',
    'bge-small-zh/node_modules/onnxruntime-node/dist/index.d.ts',
    'bge-small-zh/node_modules/onnxruntime-node/dist/backend.js.map',
  ];
  for (const rel of mustSkip) {
    assert.equal(shouldSkipModelAsset(rel, false), true, '应跳过死肉文件: ' + rel);
  }

  const mustKeep = [
    'bge-small-zh/onnx/model_quantized.onnx',
    'bge-small-zh/tokenizer.json',
    'bge-small-zh/config.json',
    'bge-small-zh/node_modules/@huggingface/transformers/package.json',
    'bge-small-zh/node_modules/@huggingface/transformers/dist/transformers.node.mjs',
    'bge-small-zh/node_modules/@huggingface/transformers/dist/transformers.node.cjs',
    'bge-small-zh/node_modules/onnxruntime-node/bin/napi-v6/win32/x64/onnxruntime.dll',
    'bge-small-zh/node_modules/onnxruntime-node/bin/napi-v6/win32/x64/DirectML.dll',
    'bge-small-zh/node_modules/onnxruntime-node/bin/napi-v6/win32/x64/dxcompiler.dll',
    'bge-small-zh/node_modules/onnxruntime-node/bin/napi-v6/win32/x64/onnxruntime_binding.node',
  ];
  for (const rel of mustKeep) {
    assert.equal(shouldSkipModelAsset(rel, false), false, '绝不可误删运行时关键文件: ' + rel);
  }

  // 真实拷贝过滤后的 models/bge-small-zh 并验证 CJS require + ESM import 均能成功加载 @huggingface/transformers
  const srcModels = path.join(REPO_ROOT, 'models');
  if (fs.existsSync(path.join(srcModels, 'bge-small-zh', 'node_modules', '@huggingface', 'transformers'))) {
    const tmp = makeTempDir('as-v427-models-dist-');
    try {
      const dstModels = path.join(tmp, 'models');
      const stats = copyModelTreeFiltered(srcModels, dstModels);
      assert.ok(stats.skipped > 0, '应跳过死肉文件');
      assert.ok(stats.savedBytes > 20 * 1024 * 1024, `应至少瘦身 20 MB，实际 ${(stats.savedBytes / 1048576).toFixed(2)} MB`);

      const dstNm = path.join(dstModels, 'bge-small-zh', 'node_modules');
      assert.equal(fs.existsSync(path.join(dstNm, '@img')), false, '@img 应被彻底过滤');
      assert.equal(fs.existsSync(path.join(dstNm, '@huggingface', 'transformers', 'dist', 'transformers.web.js')), false);
      assert.equal(fs.existsSync(path.join(dstNm, '@huggingface', 'transformers', 'dist', 'transformers.node.mjs')), true);
      assert.equal(fs.existsSync(path.join(dstNm, '@huggingface', 'transformers', 'dist', 'transformers.node.cjs')), true);
      assert.equal(fs.existsSync(path.join(dstNm, 'onnxruntime-node', 'bin', 'napi-v6', 'win32', 'x64', 'onnxruntime.dll')), true);
      assert.equal(fs.existsSync(path.join(dstNm, 'onnxruntime-node', 'bin', 'napi-v6', 'win32', 'x64', 'DirectML.dll')), true);

      // 真刀真枪在独立子进程验证过滤后的包能正常 CJS require 与 ESM import @huggingface/transformers（子进程退出后释放 Windows DLL 句柄以便清理）
      const pkgPath = path.join(dstModels, 'bge-small-zh', 'package.json');
      const tfMjsUrl = pathToFileURL(path.join(dstNm, '@huggingface', 'transformers', 'dist', 'transformers.node.mjs')).href;
      const probeScript = [
        `import { createRequire } from 'node:module';`,
        `const req = createRequire(${JSON.stringify(pkgPath)});`,
        `const tfCjs = req('@huggingface/transformers');`,
        `const tfEsm = await import(${JSON.stringify(tfMjsUrl)});`,
        `console.log(JSON.stringify({ cjs: typeof tfCjs.pipeline, esm: typeof tfEsm.pipeline }));`,
      ].join('\n');
      const out = execFileSync(process.execPath, ['--input-type=module', '-e', probeScript], {
        encoding: 'utf8',
        windowsHide: true,
        timeout: 30000,
      }).trim();
      const loaded = JSON.parse(out.split(/\r?\n/).pop());
      assert.equal(loaded.cjs, 'function', '过滤后 CJS require(@huggingface/transformers) 必须可用');
      assert.equal(loaded.esm, 'function', '过滤后 ESM import(transformers.node.mjs) 必须可用');
    } finally {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  }
});
