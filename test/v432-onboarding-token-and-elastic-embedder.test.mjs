import { describe, it, beforeEach, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { EventEmitter } from 'node:events';

import { createAuth, needsAuth } from '../src/web/auth.mjs';
import { handleSetupApi, readSavedSetupSettings } from '../src/web/setup.mjs';
import { injectPage } from '../src/web/server.mjs';
import { apiFetch, apiPost, refreshInjectedToken } from '../src/web/shared/api.js';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';
import {
  ELASTIC_EMBEDDER_TIER_ID,
  ELASTIC_MATRYOSHKA_DIMS,
  ELASTIC_SUBTIER_IDS,
  EMBEDDER_PROFILES,
  EMBEDDER_TIER_IDS,
  truncateAndNormalizeMatryoshka,
  resolveEmbedderModelDir,
  isEmbedderDirReady,
  createEchoEmbedder,
} from '../tools/echo-embed.mjs';
import {
  recommendEmbedderTier,
  recommendElasticEmbedderTier,
  createEchoEmbedderManager,
  readEmbedderPreference,
} from '../src/memory/echo-embedder-manager.mjs';

function makeVec(dim, seed = 1) {
  const arr = new Float32Array(dim);
  let normSq = 0;
  for (let i = 0; i < dim; i += 1) {
    const v = Math.sin((i + 1) * (seed + 0.37)) + 0.25 * Math.cos((i + 3) * (seed + 0.11));
    arr[i] = v;
    normSq += v * v;
  }
  const n = Math.sqrt(normSq);
  for (let i = 0; i < dim; i += 1) arr[i] /= n;
  return arr;
}

function l2Norm(vec) {
  let s = 0;
  for (let i = 0; i < vec.length; i += 1) s += vec[i] * vec[i];
  return Math.sqrt(s);
}

function writeSyntheticElasticDir(dir, { withManifest = true } = {}) {
  fs.mkdirSync(path.join(dir, 'onnx'), { recursive: true });
  fs.writeFileSync(path.join(dir, 'config.json'), JSON.stringify({ model_type: 'qwen3', hidden_size: 1024 }));
  fs.writeFileSync(path.join(dir, 'tokenizer.json'), JSON.stringify({ version: '1.0', model: {} }));
  fs.writeFileSync(path.join(dir, 'onnx', 'model_14l_int8.onnx'), Buffer.from('synthetic-14l-int8-onnx'));
  fs.writeFileSync(path.join(dir, 'onnx', 'model_q4.onnx'), Buffer.from('synthetic-28l-q4-onnx'));
  fs.writeFileSync(path.join(dir, 'onnx', 'model_int8.onnx'), Buffer.from('synthetic-28l-int8-onnx'));
  fs.writeFileSync(path.join(dir, 'onnx', 'model_fp16.onnx'), Buffer.from('synthetic-28l-fp16-onnx'));
  if (withManifest) {
    fs.writeFileSync(
      path.join(dir, 'elastic_manifest.json'),
      JSON.stringify({
        schemaVersion: 1,
        family: 'echo-qwen3-elastic',
        modelId: 'agentsoul/ECHO-Qwen3-Elastic-ONNX',
        pooling: 'last_token',
        matryoshka: true,
        supportedDims: [1024, 512, 256, 128],
        defaultSubtier: 'tier-balanced-q4',
        defaultDim: 512,
        tiers: {
          'tier-mobile-lite': { layers: 14, dtype: 'int8', dimension: 256, onnxFile: 'onnx/model_14l_int8.onnx' },
          'tier-balanced-q4': { layers: 28, dtype: 'q4', dimension: 512, onnxFile: 'onnx/model_q4.onnx' },
          'tier-standard-int8': { layers: 28, dtype: 'int8', dimension: 1024, onnxFile: 'onnx/model_int8.onnx' },
          'tier-flagship-fp16': { layers: 28, dtype: 'fp16', dimension: 1024, onnxFile: 'onnx/model_fp16.onnx' },
        },
      }, null, 2),
    );
  }
}

describe('v4.3.2 Onboarding X-Soul-Token Auth Self-Heal & ECHO-Qwen3-Elastic Embedder', () => {
  let tmpRoot;
  let dataDir;
  let modelsRoot;

  beforeEach(() => {
    tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'agentsoul-v432-onboard-'));
    dataDir = path.join(tmpRoot, 'data');
    modelsRoot = path.join(tmpRoot, 'models');
    fs.mkdirSync(dataDir, { recursive: true });
    fs.mkdirSync(modelsRoot, { recursive: true });
  });

  afterEach(() => {
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  });

  it('creates token on fresh boot, hot-syncs rotated token.txt, and serves setup + embedder HTTP 200', async () => {
    const auth = createAuth({ dataDir });
    const initialToken = auth.token;
    assert.ok(initialToken.length >= 24, 'fresh boot must generate a >=24 char token');
    assert.equal(fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim(), initialToken);

    const mgr = createEchoEmbedderManager({
      dataDir,
      modelsRoot,
      hardwareDetector: async () => ({
        platform: 'win32',
        arch: 'x64',
        cpuCores: 8,
        totalRamGb: 16,
        hasDiscreteGpu: true,
        gpuName: 'Synthetic RTX 6GB',
        gpuVramMb: 6144,
        summary: '8 核 CPU · 16 GB 内存 · 6 GB 独显',
      }),
    });

    const server = http.createServer(async (req, res) => {
      const url = new URL(req.url || '/', 'http://127.0.0.1');
      const p = url.pathname;
      if (p === '/setup' && req.method === 'GET') {
        const html = injectPage(
          '<!doctype html><html><head><title>Setup</title></head><body>ok</body></html>',
          `<script>window.__SOUL_TOKEN=${JSON.stringify(auth.token)};</script>`,
        );
        res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
        res.end(html);
        return;
      }
      if (needsAuth(p, req.method, req) && !auth.ok(req, url)) {
        res.writeHead(401, { 'Content-Type': 'application/json; charset=utf-8' });
        res.end(JSON.stringify({ ok: false, code: 'UNAUTHORIZED', error: 'missing-or-bad-token' }));
        return;
      }
      if (p.startsWith('/api/setup/')) {
        await handleSetupApi(req, res, p, {
          config: { dataDir, llm: {}, sync: {}, soul: {} },
          configRoot: tmpRoot,
          root: tmpRoot,
        });
        return;
      }
      if (p.startsWith('/api/echo/embedder/')) {
        const handled = await handleEchoQueryHttp(req, res, {
          dataDir,
          modelsRoot,
          embedderManager: mgr,
          readonly: false,
          auth,
        });
        if (handled) return;
      }
      res.writeHead(404, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ok: false, error: 'not-found' }));
    });

    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const { port } = server.address();
    const base = `http://127.0.0.1:${port}`;

    // 模拟浏览器 window 环境，测试：
    // 1) 首启 window.__SOUL_TOKEN 为空时，apiPost 自动从同源 /setup 注入页恢复 token 并 200 成功；
    // 2) 磁盘 token.txt 轮换后，持有旧 token 的页面遇到 401 自动刷新并透明重试成功！
    const prevWindow = globalThis.window;
    const prevFetch = globalThis.fetch;
    globalThis.window = { __SOUL_TOKEN: '' };
    globalThis.fetch = (input, init) => {
      const target = typeof input === 'string' && input.startsWith('/') ? base + input : input;
      return prevFetch(target, init);
    };

    try {
      // Case 1: 初始空 token -> 自动从 /setup 拉取内联 token -> POST /api/setup/save 返回 200
      const save1 = await apiPost('/api/setup/save', {
        llm: {
          provider: 'qengine-zhixin',
          protocol: 'openai',
          baseUrl: 'http://127.0.0.1:8000/v1',
          model: 'qengine-zhixin',
          keyless: true,
        },
      });
      assert.equal(save1.ok, true);
      assert.equal(globalThis.window.__SOUL_TOKEN, initialToken);
      const persisted = readSavedSetupSettings(tmpRoot);
      assert.equal(persisted.llm.provider, 'qengine-zhixin');
      assert.equal(persisted.llm.keyless, true);

      // Case 2: 模拟 Core 重启/token 轮换（磁盘写入新 token，且确保 mtime 推进）
      const rotatedToken = 'rotated_soul_token_v432_abcdef1234567890';
      const tokenPath = path.join(dataDir, 'token.txt');
      fs.writeFileSync(tokenPath, rotatedToken, 'utf8');
      const future = new Date(Date.now() + 5000);
      fs.utimesSync(tokenPath, future, future);

      // 此时 window.__SOUL_TOKEN 仍是旧 initialToken；发起 Step 3 向量配置保存，必须自动 401 自愈重试并返回 200！
      assert.equal(globalThis.window.__SOUL_TOKEN, initialToken);
      const actRes = await apiPost('/api/echo/embedder/activate', {
        tier: 'echo-qwen3-elastic',
        elasticSubtier: 'tier-standard-int8',
        dimension: 512,
      });
      assert.equal(actRes.ok, true);
      assert.equal(actRes.elasticSubtier, 'tier-standard-int8');
      assert.equal(actRes.dimension, 512);
      assert.equal(globalThis.window.__SOUL_TOKEN, rotatedToken);

      const pref = readEmbedderPreference(dataDir);
      assert.equal(pref.elasticSubtier, 'tier-standard-int8');
      assert.equal(pref.dimension, 512);

      // Case 3: GET /api/echo/embedder/status 保持 2 档 legacy 兼容 + 返回完整 4 档 elastic
      const stRes = await apiFetch('/api/echo/embedder/status', { method: 'GET' });
      assert.equal(stRes.ok, true);
      assert.equal(stRes.tiers.length, 2);
      assert.equal(stRes.elastic.family, 'echo-qwen3-elastic');
      assert.equal(stRes.elastic.subtiers.length, 4);
      assert.equal(stRes.elastic.recommendedSubtier, 'tier-standard-int8');
      assert.equal(stRes.elastic.selectedSubtier, 'tier-standard-int8');
      assert.equal(stRes.elastic.selectedDimension, 512);
    } finally {
      globalThis.window = prevWindow;
      globalThis.fetch = prevFetch;
      mgr.close();
      await new Promise((resolve) => server.close(resolve));
    }
  });

  it('performs mathematically exact Matryoshka truncation (1024 -> 512/256/128) + L2 re-normalization and elastic inference', async () => {
    const src1024 = makeVec(1024, 3);
    assert.ok(Math.abs(l2Norm(src1024) - 1) < 1e-5);

    for (const dim of ELASTIC_MATRYOSHKA_DIMS) {
      const truncated = truncateAndNormalizeMatryoshka(src1024, dim);
      assert.equal(truncated.length, dim);
      assert.ok(Math.abs(l2Norm(truncated) - 1) < 1e-5, `norm for ${dim}d must be unit`);

      // 验证截断方向与原前 dim 维完全一致（余弦 = 1.0）
      let dot = 0;
      let prefixNormSq = 0;
      for (let i = 0; i < dim; i += 1) {
        dot += truncated[i] * src1024[i];
        prefixNormSq += src1024[i] * src1024[i];
      }
      const cos = dot / Math.sqrt(prefixNormSq);
      assert.ok(Math.abs(cos - 1) < 1e-5, `direction cosine for ${dim}d must be 1.0`);
    }

    assert.throws(() => truncateAndNormalizeMatryoshka(src1024, 300), /Matryoshka/);

    // 测试完整 createEchoEmbedder('echo-qwen3-elastic') + ECHO_QWEN3_ELASTIC_DIR + ECHO_EMBEDDER_DIM
    const elasticDir = path.join(modelsRoot, 'echo-qwen3-elastic');
    writeSyntheticElasticDir(elasticDir, { withManifest: true });
    assert.equal(isEmbedderDirReady(elasticDir, ELASTIC_EMBEDDER_TIER_ID), true);

    const prevElasticDir = process.env.ECHO_QWEN3_ELASTIC_DIR;
    const prevDim = process.env.ECHO_EMBEDDER_DIM;
    process.env.ECHO_QWEN3_ELASTIC_DIR = elasticDir;
    process.env.ECHO_EMBEDDER_DIM = '256';
    try {
      assert.equal(resolveEmbedderModelDir(ELASTIC_EMBEDDER_TIER_ID), elasticDir);

      let capturedPipeArgs = null;
      const emb256 = await createEchoEmbedder({
        tier: ELASTIC_EMBEDDER_TIER_ID,
        elasticSubtier: 'tier-mobile-lite',
        transformersVersion: '4.3.2',
        pipelineFactory: async (meta) => {
          capturedPipeArgs = meta;
          return async (texts, opts) => {
            assert.deepEqual(opts, { pooling: 'last_token', normalize: true });
            const out = new Float32Array(texts.length * 1024);
            for (let i = 0; i < texts.length; i += 1) {
              out.set(makeVec(1024, i + 7), i * 1024);
            }
            return { dims: [texts.length, 1024], data: out };
          };
        },
      });

      assert.equal(emb256.tier, 'echo-qwen3-elastic');
      assert.equal(emb256.elasticSubtier, 'tier-mobile-lite');
      assert.equal(emb256.dimension, 256);
      assert.equal(emb256.modelSpec.dimension, 256);
      assert.equal(capturedPipeArgs.onnxFile, 'onnx/model_14l_int8.onnx');

      const q256 = await emb256.embedQueries(['自适应 256d Matryoshka 查询测试']);
      assert.equal(q256[0].vector.length, 256);
      assert.ok(Math.abs(l2Norm(q256[0].vector) - 1) < 1e-5);

      // 显式 dim=128 覆盖环境变量
      const emb128 = await createEchoEmbedder({
        tier: ELASTIC_EMBEDDER_TIER_ID,
        elasticSubtier: 'tier-balanced-q4',
        dim: 128,
        transformersVersion: '4.3.2',
        pipelineFactory: async () => async (texts) => {
          const out = new Float32Array(texts.length * 1024);
          for (let i = 0; i < texts.length; i += 1) out.set(makeVec(1024, i + 11), i * 1024);
          return { dims: [texts.length, 1024], data: out };
        },
      });
      assert.equal(emb128.dimension, 128);
      const d128 = await emb128.embedDocuments(['128 维轻量语义压缩测试']);
      assert.equal(d128[0].vector.length, 128);
      assert.ok(Math.abs(l2Norm(d128[0].vector) - 1) < 1e-5);
      assert.notEqual(emb256.modelSpec.dimension, emb128.modelSpec.dimension);
    } finally {
      if (prevElasticDir === undefined) delete process.env.ECHO_QWEN3_ELASTIC_DIR;
      else process.env.ECHO_QWEN3_ELASTIC_DIR = prevElasticDir;
      if (prevDim === undefined) delete process.env.ECHO_EMBEDDER_DIM;
      else process.env.ECHO_EMBEDDER_DIM = prevDim;
    }
  });

  it('accurately recommends all 4 hardware-adaptive ECHO-Qwen3-Elastic tiers while keeping legacy recommendEmbedderTier intact', () => {
    assert.deepEqual(EMBEDDER_TIER_IDS, ['bge-small-zh', 'qwen3-0.6b']);
    assert.deepEqual(ELASTIC_SUBTIER_IDS, [
      'tier-mobile-lite',
      'tier-balanced-q4',
      'tier-standard-int8',
      'tier-flagship-fp16',
    ]);
    assert.ok(EMBEDDER_PROFILES['echo-qwen3-elastic']);

    const mobile = recommendElasticEmbedderTier({ cpuCores: 4, totalRamGb: 6, hasDiscreteGpu: false, gpuVramMb: 0 });
    assert.equal(mobile.subtier, 'tier-mobile-lite');
    assert.equal(mobile.dimension, 256);

    const balanced = recommendElasticEmbedderTier({ cpuCores: 8, totalRamGb: 12, hasDiscreteGpu: false, gpuVramMb: 0 });
    assert.equal(balanced.subtier, 'tier-balanced-q4');
    assert.equal(balanced.dimension, 512);

    const standard = recommendElasticEmbedderTier({ cpuCores: 8, totalRamGb: 16, hasDiscreteGpu: false, gpuVramMb: 0 });
    assert.equal(standard.subtier, 'tier-standard-int8');
    assert.equal(standard.dimension, 1024);

    const flagship = recommendElasticEmbedderTier({ cpuCores: 16, totalRamGb: 32, hasDiscreteGpu: true, gpuVramMb: 12288, gpuName: 'RTX 4070 12GB' });
    assert.equal(flagship.subtier, 'tier-flagship-fp16');
    assert.equal(flagship.dimension, 1024);

    // 确认旧 recommendEmbedderTier 100% 兼容且携带 elasticRecommendation
    const legacy = recommendEmbedderTier({ cpuCores: 16, totalRamGb: 32, hasDiscreteGpu: true, gpuVramMb: 12288 });
    assert.equal(legacy.recommendedTier, 'qwen3-0.6b');
    assert.equal(legacy.elasticRecommendation.subtier, 'tier-flagship-fp16');

    // 确认 models/echo-qwen3-elastic/README.md 占位说明与 4 档规范已落盘
    const readmePath = path.resolve(process.cwd(), 'models', 'echo-qwen3-elastic', 'README.md');
    assert.equal(fs.existsSync(readmePath), true);
    const readme = fs.readFileSync(readmePath, 'utf8');
    for (const id of ELASTIC_SUBTIER_IDS) {
      assert.ok(readme.includes(id), `README must document ${id}`);
    }
  });
});
