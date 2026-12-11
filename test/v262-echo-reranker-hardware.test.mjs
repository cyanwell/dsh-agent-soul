import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { EventEmitter } from 'node:events';

import {
  detectHardwareProfile,
  resetHardwareProfileCache,
  recommendRerankerTier,
  isAllowedRerankerUrl,
  isAllowedRedirectUrl,
  buildModelFileUrl,
  createRerankerManager,
  inspectTierInstallation,
  createOnnxReranker,
  rerankCandidates,
  sigmoid,
  RERANKER_TIERS,
} from '../src/db/echo-reranker.mjs';
import {
  isRerankerPath,
  handleRerankerHttp,
} from '../src/web/reranker-http.mjs';

function makeTempDir(prefix = 'agentsoul-reranker-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeFakeReq({
  method = 'GET',
  url = '/api/echo/reranker/status',
  headers = {},
  remoteAddress = '127.0.0.1',
  body = null,
} = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.url = url;
  req.headers = headers;
  req.socket = { remoteAddress };
  if (body !== null && body !== undefined) {
    req._parsedBody = body;
  }
  return req;
}

function makeFakeRes() {
  const res = {
    statusCode: 200,
    headers: {},
    bodyChunks: [],
    headersSent: false,
    writableEnded: false,
    writeHead(code, headers) {
      this.statusCode = code;
      this.headers = headers || {};
      this.headersSent = true;
    },
    end(chunk) {
      if (chunk !== undefined && chunk !== null) {
        this.bodyChunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk)));
      }
      this.writableEnded = true;
    },
    json() {
      const text = Buffer.concat(this.bodyChunks).toString('utf8');
      return text ? JSON.parse(text) : null;
    },
    text() {
      return Buffer.concat(this.bodyChunks).toString('utf8');
    },
  };
  return res;
}

function makeChunkedStream(chunks, { delayMs = 0, signal = null } = {}) {
  let idx = 0;
  return new ReadableStream({
    async pull(controller) {
      if (signal && signal.aborted) {
        controller.error(Object.assign(new Error('aborted'), { name: 'AbortError' }));
        return;
      }
      if (idx >= chunks.length) {
        controller.close();
        return;
      }
      if (delayMs > 0) {
        await new Promise((r) => setTimeout(r, delayMs));
      }
      if (signal && signal.aborted) {
        controller.error(Object.assign(new Error('aborted'), { name: 'AbortError' }));
        return;
      }
      controller.enqueue(chunks[idx]);
      idx += 1;
    },
  });
}

// ── 1. 三档硬件推荐纯函数矩阵 ────────────────────────────────────────────────

test('recommendRerankerTier: 4GB+ 独显重点推荐 v2-m3 并标注 GPU 自动回落 CPU', () => {
  const r8g = recommendRerankerTier({
    cpuCores: 6,
    totalRamGb: 16,
    hasDiscreteGpu: true,
    gpuName: 'NVIDIA GeForce RTX 4060',
    gpuVramMb: 8192,
  });
  assert.equal(r8g.recommendedTier, 'v2-m3');
  assert.equal(r8g.executionMode, 'gpu-with-cpu-fallback');
  assert.equal(r8g.modelId, 'BAAI/bge-reranker-v2-m3');
  assert.match(r8g.reason, /RTX 4060/);
  assert.match(r8g.reason, /回落/);

  // 边界值：刚好 4096 MB 独显 + 8 GB 内存也推荐 v2-m3
  const r4g = recommendRerankerTier({
    cpuCores: 4,
    totalRamGb: 8,
    hasDiscreteGpu: true,
    gpuName: 'NVIDIA GeForce GTX 1650',
    gpuVramMb: 4096,
  });
  assert.equal(r4g.recommendedTier, 'v2-m3');
  assert.equal(r4g.executionMode, 'gpu-with-cpu-fallback');
});

test('recommendRerankerTier: 无 4GB 独显但 16GB RAM + 8 核以上 CPU 推荐 v2-m3 (CPU 模式)', () => {
  const r = recommendRerankerTier({
    cpuCores: 8,
    totalRamGb: 16,
    hasDiscreteGpu: false,
    gpuName: 'Intel(R) UHD Graphics',
    gpuVramMb: 1024,
  });
  assert.equal(r.recommendedTier, 'v2-m3');
  assert.equal(r.executionMode, 'cpu');
  assert.match(r.reason, /8 核 CPU/);
  assert.match(r.reason, /16 GB/);
});

test('recommendRerankerTier: 无 4GB 独显且内存 >= 8GB（不满足 16GB+8核）推荐 base 轻量省电档', () => {
  const cases = [
    { cpuCores: 4, totalRamGb: 8, hasDiscreteGpu: false, gpuVramMb: 0 },
    { cpuCores: 12, totalRamGb: 12, hasDiscreteGpu: false, gpuVramMb: 0 },
    { cpuCores: 4, totalRamGb: 16, hasDiscreteGpu: false, gpuVramMb: 0 },
    { cpuCores: 6, totalRamGb: 16, hasDiscreteGpu: true, gpuVramMb: 2048, gpuName: 'MX450' },
  ];
  for (const hw of cases) {
    const r = recommendRerankerTier(hw);
    assert.equal(r.recommendedTier, 'base', `expected base for ${JSON.stringify(hw)}`);
    assert.equal(r.executionMode, 'cpu');
    assert.equal(r.modelId, 'BAAI/bge-reranker-base');
  }
});

test('recommendRerankerTier: 内存 < 8GB（无 4GB 独显）推荐 off 极简零下载档', () => {
  const r = recommendRerankerTier({
    cpuCores: 4,
    totalRamGb: 6,
    hasDiscreteGpu: false,
    gpuVramMb: 0,
  });
  assert.equal(r.recommendedTier, 'off');
  assert.equal(r.executionMode, 'p0-only');
  assert.equal(r.modelId, null);
  assert.match(r.reason, /P0/);
});

// ── 2. 硬件探测 mock（nvidia-smi / PowerShell CIM 回落 / 核显 / 脱敏） ───────

test('detectHardwareProfile: Windows 优先解析 nvidia-smi，失败则回落 PowerShell CIM 并过滤核显', async () => {
  resetHardwareProfileCache();
  const fakeOs = {
    platform: () => 'win32',
    arch: () => 'x64',
    cpus: () => new Array(16).fill({ model: 'Fake CPU' }),
    totalmem: () => 32 * 1024 ** 3,
  };

  // Case A: nvidia-smi 成功
  const hwNvidia = await detectHardwareProfile({
    osMod: fakeOs,
    platform: 'win32',
    execFileAsync: async (bin) => {
      if (bin === 'nvidia-smi') {
        return { stdout: 'NVIDIA GeForce RTX 4070 Laptop GPU, 8188\n' };
      }
      throw new Error('should not call powershell when nvidia-smi succeeds');
    },
  });
  assert.equal(hwNvidia.cpuCores, 16);
  assert.equal(hwNvidia.totalRamGb, 32);
  assert.equal(hwNvidia.hasDiscreteGpu, true);
  assert.equal(hwNvidia.gpuVramMb, 8188);
  assert.equal(hwNvidia.probeSource, 'nvidia-smi');
  assert.match(hwNvidia.summary, /16 核 CPU/);
  assert.match(hwNvidia.summary, /32 GB 内存/);
  assert.match(hwNvidia.summary, /8 GB 独显/);

  // Case B: nvidia-smi 失败 -> 回落 PowerShell Win32_VideoController（含 4095MB uint32 截断对齐 4096MB + 跳过核显）
  const hwCim = await detectHardwareProfile({
    osMod: fakeOs,
    platform: 'win32',
    execFileAsync: async (bin) => {
      if (bin === 'nvidia-smi') throw new Error('ENOENT');
      if (bin === 'powershell.exe') {
        return {
          stdout: JSON.stringify([
            { Name: 'Intel(R) UHD Graphics 770', AdapterRAM: 1073741824, AdapterCompatibility: 'Intel' },
            { Name: 'AMD Radeon RX 6600', AdapterRAM: 4293918720, AdapterCompatibility: 'Advanced Micro Devices' },
          ]),
        };
      }
      throw new Error('unexpected bin: ' + bin);
    },
  });
  assert.equal(hwCim.hasDiscreteGpu, true);
  assert.equal(hwCim.gpuName, 'AMD Radeon RX 6600');
  assert.equal(hwCim.gpuVramMb, 4096);
  assert.equal(hwCim.probeSource, 'win32-cim');

  // Case C: 仅核显 -> hasDiscreteGpu === false
  const hwIgpu = await detectHardwareProfile({
    osMod: { ...fakeOs, cpus: () => new Array(4).fill({}), totalmem: () => 8 * 1024 ** 3 },
    platform: 'win32',
    execFileAsync: async (bin) => {
      if (bin === 'nvidia-smi') throw new Error('ENOENT');
      return {
        stdout: JSON.stringify({ Name: 'Intel(R) Iris Xe Graphics', AdapterRAM: 1073741824, AdapterCompatibility: 'Intel' }),
      };
    },
  });
  assert.equal(hwIgpu.hasDiscreteGpu, false);
  assert.equal(recommendRerankerTier(hwIgpu).recommendedTier, 'base');
});

// ── 3. 白名单 URL 与重定向防 SSRF 校验 ───────────────────────────────────────

test('isAllowedRerankerUrl & isAllowedRedirectUrl: 严格放行白名单并拦截恶意/内网/明文 URL', () => {
  assert.equal(isAllowedRerankerUrl('https://hf-mirror.com/onnx-community/bge-reranker-v2-m3-ONNX/resolve/main/onnx/model_quantized.onnx'), true);
  assert.equal(isAllowedRerankerUrl('https://huggingface.co/Xenova/bge-reranker-base/resolve/main/tokenizer.json'), true);

  const blocked = [
    'http://hf-mirror.com/model.onnx',
    'http://huggingface.co/model.onnx',
    'https://evil.com/model.onnx',
    'https://huggingface.co.evil.com/model.onnx',
    'https://hf-mirror.com:8443/model.onnx',
    'https://user:pass@huggingface.co/model.onnx',
    'https://127.0.0.1/model.onnx',
    'http://127.0.0.1:7310/api/config',
    'http://169.254.169.254/latest/meta-data/',
    'file:///C:/Windows/System32/drivers/etc/hosts',
    '',
    'not-a-url',
  ];
  for (const bad of blocked) {
    assert.equal(isAllowedRerankerUrl(bad), false, `should reject ${bad}`);
  }

  // 重定向允许受控 LFS 域名，拦截第三方和内网
  assert.equal(isAllowedRedirectUrl('https://cdn-lfs-us-1.hf.co/repos/abc/model.onnx'), true);
  assert.equal(isAllowedRedirectUrl('https://cas-bridge.xethub.hf.co/file'), true);
  assert.equal(isAllowedRedirectUrl('https://evil.example.com/file'), false);
  assert.equal(isAllowedRedirectUrl('http://127.0.0.1/file'), false);

  const mirrorUrl = buildModelFileUrl('v2-m3', 'tokenizer.json', { useMirror: true });
  assert.ok(mirrorUrl.startsWith('https://hf-mirror.com/'));
  const officialUrl = buildModelFileUrl('base', 'config.json', { useMirror: false });
  assert.ok(officialUrl.startsWith('https://huggingface.co/'));
});

// ── 4. 模拟流式下载 + 进度追踪 + 单飞防重 + 取消 + 卸载闭环 ──────────────────

test('createRerankerManager: 流式下载、单飞防重、原子落盘、取消与卸载完整闭环', async () => {
  const dataDir = makeTempDir();
  try {
    const seenUrls = [];
    const mockFetch = async (url, init = {}) => {
      seenUrls.push(url);
      // 验证 302 到合法 HF LFS 重定向也能正确处理
      if (url.endsWith('/config.json') && !url.includes('cdn-lfs.hf.co')) {
        return {
          ok: false,
          status: 302,
          headers: new Headers({ location: 'https://cdn-lfs.hf.co/mock/config.json' }),
        };
      }
      const payload = url.endsWith('tokenizer.json')
        ? Buffer.from(JSON.stringify({ model: { vocab: { '<s>': 0, '<pad>': 1, '</s>': 2, '<unk>': 3, hello: 4 } } }))
        : (url.endsWith('config.json')
          ? Buffer.from(JSON.stringify({ model_type: 'xlm-roberta' }))
          : Buffer.alloc(12 * 1024, 0x5a));
      const mid = Math.max(1, Math.floor(payload.length / 2));
      const chunks = [payload.subarray(0, mid), payload.subarray(mid)];
      return {
        ok: true,
        status: 200,
        headers: new Headers({ 'content-length': String(payload.length) }),
        body: makeChunkedStream(chunks, { delayMs: 8, signal: init.signal }),
      };
    };

    const mgr = createRerankerManager({
      dataDir,
      fetchFn: mockFetch,
      hardwareDetector: async () => ({
        platform: 'win32',
        arch: 'x64',
        cpuCores: 16,
        totalRamGb: 32,
        hasDiscreteGpu: true,
        gpuName: 'RTX 4060',
        gpuVramMb: 8192,
        summary: '16 核 CPU · 32 GB 内存 · 8 GB 独显',
      }),
    });

    // 初始未安装
    assert.equal(inspectTierInstallation(dataDir, 'v2-m3').installed, false);

    // 启动流式下载
    const started = mgr.startInstall({ tier: 'v2-m3', useMirror: true });
    assert.equal(started.ok, true);
    assert.equal(started.accepted, true);
    assert.equal(started.download.state, 'downloading');

    // 单飞防重：下载进行中再次触发必须拒绝
    const dup = mgr.startInstall({ tier: 'base', useMirror: true });
    assert.equal(dup.ok, false);
    assert.equal(dup.busy, true);
    assert.equal(dup.code, 'DOWNLOAD_IN_PROGRESS');

    const finalRes = await started.promise;
    assert.equal(finalRes.ok, true);
    assert.equal(finalRes.download.state, 'ready');
    assert.equal(finalRes.download.pct, 100);
    assert.equal(finalRes.download.filesCompleted, RERANKER_TIERS['v2-m3'].files.length);
    assert.ok(finalRes.download.bytesDownloaded > 12 * 1024);
    assert.ok(seenUrls.some((u) => u.startsWith('https://hf-mirror.com/')));

    // 验证文件完整落盘且无 .tmp-* 残留
    const inst = inspectTierInstallation(dataDir, 'v2-m3');
    assert.equal(inst.installed, true);
    assert.equal(inst.missingFiles.length, 0);
    const tierDir = path.join(dataDir, 'models', 'reranker', 'v2-m3');
    const entries = fs.readdirSync(tierDir);
    assert.equal(entries.some((f) => f.includes('.tmp-')), false);
    assert.ok(entries.includes('manifest.json'));

    // 卸载闭环
    const removed = await mgr.uninstall('v2-m3');
    assert.equal(removed.ok, true);
    assert.equal(removed.removed, true);
    assert.equal(inspectTierInstallation(dataDir, 'v2-m3').installed, false);

    // 验证重定向到非白名单域名会被直接拦截
    const evilMgr = createRerankerManager({
      dataDir,
      fetchFn: async () => ({
        ok: false,
        status: 302,
        headers: new Headers({ location: 'https://attacker.example.com/payload.onnx' }),
      }),
    });
    const evilStart = evilMgr.startInstall({ tier: 'base', useMirror: true });
    const evilDone = await evilStart.promise;
    assert.equal(evilDone.ok, false);
    assert.equal(evilDone.code, 'DISALLOWED_REDIRECT');
    assert.equal(inspectTierInstallation(dataDir, 'base').installed, false);

    // 验证中途取消下载并清理 .tmp-* 残留
    const slowMgr = createRerankerManager({
      dataDir,
      fetchFn: async (_url, init = {}) => ({
        ok: true,
        status: 200,
        headers: new Headers({ 'content-length': '4096' }),
        body: makeChunkedStream(
          [Buffer.alloc(1024, 1), Buffer.alloc(1024, 2), Buffer.alloc(1024, 3), Buffer.alloc(1024, 4)],
          { delayMs: 40, signal: init.signal },
        ),
      }),
    });
    const slowStart = slowMgr.startInstall({ tier: 'base', useMirror: true });
    await new Promise((r) => setTimeout(r, 25));
    const cancelled = slowMgr.cancelDownload();
    assert.equal(cancelled.ok, true);
    assert.equal(cancelled.cancelled, true);
    const slowDone = await slowStart.promise;
    assert.equal(slowDone.ok, false);
    assert.equal(slowDone.cancelled, true);
    assert.equal(slowMgr.getProgress().state, 'cancelled');
    const baseDir = path.join(dataDir, 'models', 'reranker', 'base');
    if (fs.existsSync(baseDir)) {
      assert.equal(fs.readdirSync(baseDir).some((f) => f.includes('.tmp-')), false);
    }
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

// ── 5. 未安装透明直通降级 + ONNX GPU 自动回落 CPU + Sigmoid 校准 ──────────────

test('rerankCandidates: 未安装时毫秒级透明直通返回原序；已安装且 GPU OOM 时无缝回落 CPU', async () => {
  const dataDir = makeTempDir();
  try {
    const candidates = [
      { id: 'c1', text: '无关的杂项说明' },
      { id: 'c2', text: '精确命中 bge-reranker-v2-m3 架构设计' },
      { id: 'c3', text: '部分相关的背景信息' },
    ];

    // A: 模型未安装 -> 透明直通，绝不报错
    const passthrough = await rerankCandidates('架构设计', candidates, { dataDir });
    assert.equal(passthrough.ok, true);
    assert.equal(passthrough.reranked, false);
    assert.equal(passthrough.reason, 'model-not-installed');
    assert.deepEqual(passthrough.items.map((x) => x.id), ['c1', 'c2', 'c3']);

    // B: 写入模拟已安装模型文件 + 注入 mock onnxruntime-node（dml 抛 OOM -> 自动回落 cpu）
    const tierDir = path.join(dataDir, 'models', 'reranker', 'v2-m3');
    fs.mkdirSync(tierDir, { recursive: true });
    fs.writeFileSync(path.join(tierDir, 'model_quantized.onnx'), Buffer.from('FAKE_ONNX'));
    fs.writeFileSync(path.join(tierDir, 'config.json'), JSON.stringify({ model_type: 'xlm-roberta' }));
    fs.writeFileSync(
      path.join(tierDir, 'tokenizer.json'),
      JSON.stringify({
        model: {
          vocab: { '<s>': 0, '<pad>': 1, '</s>': 2, '<unk>': 3, 架: 10, 构: 11, 设: 12, 计: 13 },
        },
      }),
    );

    const triedProviders = [];
    const mockOrt = {
      Tensor: class MockTensor {
        constructor(type, data, dims) {
          this.type = type;
          this.data = data;
          this.dims = dims;
        }
      },
      InferenceSession: {
        async create(_modelPath, opts = {}) {
          const ep = (opts.executionProviders && opts.executionProviders[0]) || 'cpu';
          triedProviders.push(ep);
          if (ep === 'dml') {
            return {
              inputNames: ['input_ids', 'attention_mask'],
              outputNames: ['logits'],
              async run() {
                throw new Error('DML_OUT_OF_MEMORY: GPU显存不足');
              },
            };
          }
          return {
            inputNames: ['input_ids', 'attention_mask'],
            outputNames: ['logits'],
            async run() {
              // 对应 c1(-2.0), c2(+3.2), c3(+0.5)
              return { logits: { data: new Float32Array([-2.0, 3.2, 0.5]) } };
            },
          };
        },
      },
    };

    const reranker = createOnnxReranker({
      dataDir,
      preferredTier: 'v2-m3',
      platform: 'win32',
      ortLoader: async () => mockOrt,
    });
    const res = await reranker.rerank('架构设计', candidates);
    await reranker.dispose();

    assert.equal(res.ok, true);
    assert.equal(res.reranked, true);
    assert.equal(res.tier, 'v2-m3');
    assert.equal(res.provider, 'cpu');
    assert.equal(res.fallbackFrom, 'dml');
    assert.deepEqual(triedProviders, ['dml', 'cpu']);
    assert.deepEqual(res.items.map((x) => x.id), ['c2', 'c3', 'c1']);
    assert.ok(res.items[0].rerankScore > 0.95);
    assert.ok(res.items[2].rerankScore < 0.2);
    assert.equal(Math.abs(sigmoid(0) - 0.5) < 1e-9, true);
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

// ── 6. HTTP 路由：本机回环、鉴权、只读保护与完整接口闭环 ─────────────────────

test('handleRerankerHttp: 路径识别、脱敏状态查询、回环与鉴权保护、安装/卸载闭环', async () => {
  assert.equal(isRerankerPath('/api/echo/reranker/status'), true);
  assert.equal(isRerankerPath('/api/echo/reranker/install'), true);
  assert.equal(isRerankerPath('/api/echo/reranker/cancel'), true);
  assert.equal(isRerankerPath('/api/echo/reranker/uninstall'), true);
  assert.equal(isRerankerPath('/api/echo/search'), false);

  const dataDir = makeTempDir();
  const VALID_TOKEN = 'test-soul-token-1234567890';
  const auth = {
    ok(req) {
      return req.headers && req.headers['x-soul-token'] === VALID_TOKEN;
    },
  };
  const manager = createRerankerManager({
    dataDir,
    hardwareDetector: async () => ({
      platform: 'win32',
      arch: 'x64',
      cpuCores: 12,
      totalRamGb: 16,
      hasDiscreteGpu: false,
      gpuName: 'Intel(R) UHD Graphics',
      gpuVramMb: 1024,
      probeSource: 'win32-cim',
      summary: '12 核 CPU · 16 GB 内存 · 集成显卡',
    }),
    fetchFn: async () => ({
      ok: true,
      status: 200,
      headers: new Headers({ 'content-length': '64' }),
      body: makeChunkedStream([Buffer.alloc(64, 0x41)]),
    }),
  });

  try {
    // 1) GET /status：只读脱敏，不暴露 dataDir / 用户盘符路径
    {
      const req = makeFakeReq({ method: 'GET', url: '/api/echo/reranker/status' });
      const res = makeFakeRes();
      const handled = await handleRerankerHttp(req, res, { dataDir, auth, manager });
      assert.equal(handled, true);
      assert.equal(res.statusCode, 200);
      const body = res.json();
      assert.equal(body.ok, true);
      assert.equal(body.recommendation.recommendedTier, 'v2-m3');
      assert.equal(body.tiers.length, 3);
      assert.equal(res.text().includes(dataDir), false, 'status 响应绝不能泄漏本机绝对路径');
    }

    // 2) POST /install 非本机回环 -> 403 LOOPBACK_ONLY
    {
      const req = makeFakeReq({
        method: 'POST',
        url: '/api/echo/reranker/install',
        remoteAddress: '192.168.1.88',
        headers: { 'x-soul-token': VALID_TOKEN },
        body: { tier: 'base', useMirror: true },
      });
      const res = makeFakeRes();
      await handleRerankerHttp(req, res, { dataDir, auth, manager });
      assert.equal(res.statusCode, 403);
      assert.equal(res.json().code, 'LOOPBACK_ONLY');
    }

    // 3) POST /install 缺少 token -> 401 AUTH_REQUIRED
    {
      const req = makeFakeReq({
        method: 'POST',
        url: '/api/echo/reranker/install',
        remoteAddress: '127.0.0.1',
        headers: {},
        body: { tier: 'base', useMirror: true },
      });
      const res = makeFakeRes();
      await handleRerankerHttp(req, res, { dataDir, auth, manager });
      assert.equal(res.statusCode, 401);
      assert.equal(res.json().code, 'AUTH_REQUIRED');
    }

    // 4) POST /install 只读模式 -> 403 SOUL_READONLY
    {
      const req = makeFakeReq({
        method: 'POST',
        url: '/api/echo/reranker/install',
        remoteAddress: '127.0.0.1',
        headers: { 'x-soul-token': VALID_TOKEN },
        body: { tier: 'base', useMirror: true },
      });
      const res = makeFakeRes();
      await handleRerankerHttp(req, res, { dataDir, auth, manager, readonly: true });
      assert.equal(res.statusCode, 403);
      assert.equal(res.json().code, 'SOUL_READONLY');
    }

    // 5) POST /install 试图覆盖下载 URL -> 400 DISALLOWED_URL_OVERRIDE
    {
      const req = makeFakeReq({
        method: 'POST',
        url: '/api/echo/reranker/install',
        remoteAddress: '127.0.0.1',
        headers: { 'x-soul-token': VALID_TOKEN },
        body: { tier: 'base', url: 'https://evil.com/x.onnx' },
      });
      const res = makeFakeRes();
      await handleRerankerHttp(req, res, { dataDir, auth, manager, readonly: false });
      assert.equal(res.statusCode, 400);
      assert.equal(res.json().code, 'DISALLOWED_URL_OVERRIDE');
    }

    // 6) 合法回环 + 鉴权 POST /install -> 202 并完成模拟落盘，再 POST /uninstall 清理
    {
      const req = makeFakeReq({
        method: 'POST',
        url: '/api/echo/reranker/install',
        remoteAddress: '::ffff:127.0.0.1',
        headers: { 'x-soul-token': VALID_TOKEN },
        body: { tier: 'base', useMirror: true },
      });
      const res = makeFakeRes();
      await handleRerankerHttp(req, res, { dataDir, auth, manager, readonly: false });
      assert.equal(res.statusCode, 202);
      assert.equal(res.json().accepted, true);

      const inflight = manager.waitForActiveDownload();
      if (inflight) await inflight;

      const stReq = makeFakeReq({ method: 'GET', url: '/api/echo/reranker/status' });
      const stRes = makeFakeRes();
      await handleRerankerHttp(stReq, stRes, { dataDir, auth, manager, readonly: false });
      assert.equal(stRes.json().activeInstalledTier, 'base');

      // 卸载
      const unReq = makeFakeReq({
        method: 'POST',
        url: '/api/echo/reranker/uninstall',
        remoteAddress: '127.0.0.1',
        headers: { 'x-soul-token': VALID_TOKEN },
        body: { tier: 'base' },
      });
      const unRes = makeFakeRes();
      await handleRerankerHttp(unReq, unRes, { dataDir, auth, manager, readonly: false });
      assert.equal(unRes.statusCode, 200);
      assert.equal(unRes.json().removed, true);
      assert.deepEqual(unRes.json().installedTiers, []);
    }

    // 7) POST /cancel 无 token 也必须拦截 401
    {
      const req = makeFakeReq({
        method: 'POST',
        url: '/api/echo/reranker/cancel',
        remoteAddress: '127.0.0.1',
        headers: {},
      });
      const res = makeFakeRes();
      await handleRerankerHttp(req, res, { dataDir, auth, manager, readonly: false });
      assert.equal(res.statusCode, 401);
    }
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});
