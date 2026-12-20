import { describe, it, beforeEach, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { DEFAULT_CORPUS_ROOT } from '../benchmarks/v4/v4-utils.mjs';

import {
  ALLOWED_GITHUB_REDIRECT_HOSTS,
  ALLOWED_GITHUB_RELEASE_REPOS,
  buildWhitelistedGithubReleaseUrl,
  downloadFileAtomic,
  fetchWithAllowedRedirects,
  isAllowedGithubReleaseUrl,
  isAllowedModelUrl,
  isAllowedRedirectUrl,
} from '../src/db/model-downloader.mjs';
import {
  createEchoEmbedderManager,
  loadElasticReleaseManifest,
  resolveElasticDownloadPlan,
} from '../src/memory/echo-embedder-manager.mjs';
import {
  ELASTIC_EMBEDDER_TIER_ID,
  ELASTIC_SUBTIER_IDS,
  createEchoEmbedder,
  isEmbedderDirReady,
  resolveEmbedderModelDir,
  resolvePipelineOnnxOptions,
} from '../tools/echo-embed.mjs';
import { runFetchElasticCli } from '../tools/fetch-echo-qwen3-elastic.mjs';
import {
  EXPECTED_MANIFEST_SHA256,
  EXPECTED_QUERY_PREFIX,
  createElasticSubtierBaseCache,
} from '../benchmarks/v4/cn-ecosystem/run-echo-v432-elastic-bench.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function sha256Hex(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function makeFakeResponse({ status = 200, headers = {}, body = null } = {}) {
  const headerMap = new Map(Object.entries(headers).map(([k, v]) => [k.toLowerCase(), String(v)]));
  return {
    ok: status >= 200 && status < 300,
    status,
    headers: {
      get: (k) => headerMap.get(String(k).toLowerCase()) ?? null,
    },
    body: body !== null
      ? (async function* () {
        const buf = Buffer.isBuffer(body) ? body : Buffer.from(body);
        yield buf;
      }())
      : null,
    arrayBuffer: async () => {
      const buf = Buffer.isBuffer(body) ? body : Buffer.from(body || '');
      return buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength);
    },
  };
}

describe('v4.3.2 GitHub Release Elastic Downloader & Benchmark v4 Flagship Runner', () => {
  let tmpRoot;
  let dataDir;
  let modelsRoot;

  beforeEach(() => {
    tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'agentsoul-v432-gh-elastic-'));
    dataDir = path.join(tmpRoot, 'data');
    modelsRoot = path.join(tmpRoot, 'models');
    fs.mkdirSync(dataDir, { recursive: true });
    fs.mkdirSync(modelsRoot, { recursive: true });
  });

  afterEach(() => {
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  });

  it('allows official cyanwell/dsh-agent-soul GitHub Release URLs & CDN redirects while blocking arbitrary hosts, http://, and private IPs', async () => {
    assert.deepEqual(ALLOWED_GITHUB_RELEASE_REPOS, ['cyanwell/dsh-agent-soul']);
    assert.deepEqual(ALLOWED_GITHUB_REDIRECT_HOSTS, [
      'objects.githubusercontent.com',
      'release-assets.githubusercontent.com',
    ]);

    const ghUrl = buildWhitelistedGithubReleaseUrl('echo-qwen3-elastic-v1', 'echo-qwen3-elastic-28l-int8.onnx');
    assert.equal(
      ghUrl,
      'https://github.com/cyanwell/dsh-agent-soul/releases/download/echo-qwen3-elastic-v1/echo-qwen3-elastic-28l-int8.onnx',
    );
    assert.equal(isAllowedGithubReleaseUrl(ghUrl), true);
    assert.equal(isAllowedModelUrl(ghUrl), true);

    // Existing HF whitelist stays 100% compatible
    assert.equal(isAllowedModelUrl('https://hf-mirror.com/onnx-community/Qwen3-Embedding-0.6B-ONNX/resolve/main/onnx/model_int8.onnx'), true);
    assert.equal(isAllowedModelUrl('https://huggingface.co/onnx-community/Qwen3-Embedding-0.6B-ONNX/resolve/main/config.json'), true);

    // GitHub CDN redirect hosts are allowed ONLY as redirects, NOT as initial model entry URLs
    const objectsCdn = 'https://objects.githubusercontent.com/github-production-release-asset-2e65be/12345/abc?X-Amz-Signature=deadbeef';
    const releaseAssetsCdn = 'https://release-assets.githubusercontent.com/github-production-release-asset-2e65be/12345/def?sig=1';
    assert.equal(isAllowedModelUrl(objectsCdn), false);
    assert.equal(isAllowedModelUrl(releaseAssetsCdn), false);
    assert.equal(isAllowedRedirectUrl(objectsCdn), true);
    assert.equal(isAllowedRedirectUrl(releaseAssetsCdn), true);

    // Blocked initial URLs & redirect targets
    const blockedInitial = [
      'http://github.com/cyanwell/dsh-agent-soul/releases/download/v1/model.onnx',
      'https://github.com/other-user/other-repo/releases/download/v1/model.onnx',
      'https://github.com/cyanwell/dsh-agent-soul/raw/main/model.onnx',
      'https://github.com/cyanwell/dsh-agent-soul/releases/download/v1/../../etc/passwd',
      'https://github.com/cyanwell/dsh-agent-soul/releases/download/v1/%2e%2e/secret',
      'https://user:pass@github.com/cyanwell/dsh-agent-soul/releases/download/v1/model.onnx',
      'https://github.com:8443/cyanwell/dsh-agent-soul/releases/download/v1/model.onnx',
      'https://evil.example.com/model.onnx',
      'https://github.com.evil.example.com/cyanwell/dsh-agent-soul/releases/download/v1/model.onnx',
      'https://127.0.0.1/model.onnx',
      'http://127.0.0.1:7310/api/config',
      'https://10.0.0.1/model.onnx',
      'https://172.16.0.5/model.onnx',
      'https://192.168.1.10/model.onnx',
      'https://169.254.169.254/latest/meta-data/',
      'https://[::1]/model.onnx',
      'https://[::ffff:127.0.0.1]/model.onnx',
      'https://localhost/model.onnx',
    ];
    for (const bad of blockedInitial) {
      assert.equal(isAllowedModelUrl(bad), false, `initial URL must be rejected: ${bad}`);
    }

    const blockedRedirects = [
      'http://objects.githubusercontent.com/asset.onnx',
      'http://release-assets.githubusercontent.com/asset.onnx',
      'https://objects.githubusercontent.com:8443/asset.onnx',
      'https://user:pass@objects.githubusercontent.com/asset.onnx',
      'https://evil-objects.githubusercontent.com/asset.onnx',
      'https://raw.githubusercontent.com/cyanwell/dsh-agent-soul/main/a.onnx',
      'https://evil.example.com/asset.onnx',
      'https://127.0.0.1/asset.onnx',
      'https://169.254.169.254/latest/meta-data/',
    ];
    for (const bad of blockedRedirects) {
      assert.equal(isAllowedRedirectUrl(bad), false, `redirect URL must be rejected: ${bad}`);
    }

    // Verify 302 redirect flow sends ZERO credential headers and follows official CDN safely
    const seenRequests = [];
    const okFetch = async (url, init) => {
      seenRequests.push({ url, headers: init?.headers || {} });
      if (url === ghUrl) {
        return makeFakeResponse({ status: 302, headers: { location: releaseAssetsCdn } });
      }
      if (url === releaseAssetsCdn) {
        return makeFakeResponse({ status: 200, headers: { 'content-length': '5' }, body: Buffer.from('hello') });
      }
      return makeFakeResponse({ status: 404 });
    };
    const { response, finalUrl } = await fetchWithAllowedRedirects(ghUrl, { fetchFn: okFetch });
    assert.equal(response.status, 200);
    assert.equal(finalUrl, releaseAssetsCdn);
    assert.equal(seenRequests.length, 2);
    for (const req of seenRequests) {
      const headerKeys = Object.keys(req.headers).map((k) => k.toLowerCase());
      assert.equal(headerKeys.includes('authorization'), false, 'must never attach Authorization header');
      assert.equal(headerKeys.includes('cookie'), false, 'must never attach Cookie header');
    }

    // Verify malicious 302 redirect to private IP is blocked with DISALLOWED_REDIRECT
    await assert.rejects(
      () => fetchWithAllowedRedirects(ghUrl, {
        fetchFn: async () => makeFakeResponse({ status: 302, headers: { location: 'http://127.0.0.1:7310/secret' } }),
      }),
      (err) => err && err.code === 'DISALLOWED_REDIRECT',
    );

    // Verify SHA-256 verification before atomic rename
    const goodBytes = Buffer.from('verified-elastic-onnx-payload');
    const goodSha = sha256Hex(goodBytes);
    const destOk = path.join(tmpRoot, 'ok.onnx');
    const dlRes = await downloadFileAtomic(ghUrl, destOk, {
      expectedSha256: goodSha,
      fetchFn: async (url) => (
        url === ghUrl
          ? makeFakeResponse({ status: 302, headers: { location: objectsCdn } })
          : makeFakeResponse({ status: 200, headers: { 'content-length': String(goodBytes.length) }, body: goodBytes })
      ),
    });
    assert.equal(dlRes.sha256, goodSha);
    assert.equal(dlRes.verifiedSha256, true);
    assert.equal(fs.existsSync(destOk), true);

    const destBad = path.join(tmpRoot, 'bad.onnx');
    await assert.rejects(
      () => downloadFileAtomic(ghUrl, destBad, {
        expectedSha256: '0'.repeat(64),
        fetchFn: async () => makeFakeResponse({ status: 200, body: goodBytes }),
      }),
      (err) => err && err.code === 'SHA256_MISMATCH',
    );
    assert.equal(fs.existsSync(destBad), false, 'mismatched file must NEVER be atomically renamed into destination');
    const leftoverTmps = fs.readdirSync(tmpRoot).filter((n) => n.includes('.tmp-'));
    assert.equal(leftoverTmps.length, 0, 'temp file must be cleaned up on SHA-256 mismatch');
  });

  it('resolves elastic_manifest.json GitHub Release URLs, downloads with SHA-256 verification into <modelsRoot>/echo-qwen3-elastic/<tier>/, and rejects SHA-256 mismatch', async () => {
    // 1. Validate shipped models/echo-qwen3-elastic/elastic_manifest.json for all 4 tiers
    const loaded = loadElasticReleaseManifest({ modelsRoot: path.join(REPO_ROOT, 'models') });
    assert.ok(loaded.manifest, 'shipped elastic_manifest.json must exist');
    for (const subtier of ELASTIC_SUBTIER_IDS) {
      const plan = resolveElasticDownloadPlan(subtier, { manifest: loaded.manifest, modelsRoot });
      assert.equal(plan.releaseRepo, 'cyanwell/dsh-agent-soul');
      assert.equal(plan.targetDir, path.join(modelsRoot, 'echo-qwen3-elastic', subtier));
      assert.ok(plan.files.length >= 3);
      for (const f of plan.files) {
        assert.equal(isAllowedGithubReleaseUrl(f.url), true, `manifest URL must be official GitHub Release: ${f.url}`);
      }
    }

    // 2. Reject untrusted URL inside custom manifest & reject missing SHA-256 when requireSha256=true
    const badManifest = {
      schemaVersion: 2,
      family: 'echo-qwen3-elastic',
      tiers: {
        'tier-standard-int8': {
          files: [{ localPath: 'onnx/model_int8.onnx', url: 'https://evil.example.com/model_int8.onnx', required: true }],
        },
      },
    };
    assert.throws(
      () => resolveElasticDownloadPlan('tier-standard-int8', { manifest: badManifest, modelsRoot }),
      (err) => err && err.code === 'DISALLOWED_URL',
    );
    // Shipped manifest now carries verified 64-hex SHA-256 for every tier & file
    for (const subtier of ELASTIC_SUBTIER_IDS) {
      const strictPlan = resolveElasticDownloadPlan(subtier, { manifest: loaded.manifest, modelsRoot, requireSha256: true });
      assert.ok(strictPlan.files.every((f) => /^[a-f0-9]{64}$/.test(String(f.expectedSha256 || ''))), `${subtier} must have valid 64-hex SHA-256`);
    }
    const missingShaManifest = {
      schemaVersion: 2,
      family: 'echo-qwen3-elastic',
      tiers: {
        'tier-standard-int8': {
          files: [{ localPath: 'onnx/model_int8.onnx', url: 'https://github.com/cyanwell/dsh-agent-soul/releases/download/echo-qwen3-elastic-v1/echo-qwen3-elastic-28l-int8.onnx', sha256: null, required: true }],
        },
      },
    };
    assert.throws(
      () => resolveElasticDownloadPlan('tier-standard-int8', { manifest: missingShaManifest, modelsRoot, requireSha256: true }),
      (err) => err && err.code === 'MISSING_SHA256',
    );

    // 3. Full GitHub Release -> 302 CDN -> SHA-256 verified atomic install into <modelsRoot>/echo-qwen3-elastic/tier-standard-int8/
    const payloads = {
      'echo-qwen3-elastic-tokenizer.json': Buffer.from(JSON.stringify({ version: '1.0', model: {} })),
      'echo-qwen3-elastic-28l-config.json': Buffer.from(JSON.stringify({ model_type: 'qwen3', hidden_size: 1024, num_hidden_layers: 28 })),
      'echo-qwen3-elastic-28l-int8.onnx': Buffer.from('synthetic-verified-28l-int8-onnx-bytes'),
    };
    const verifiedManifest = {
      schemaVersion: 2,
      family: 'echo-qwen3-elastic',
      modelId: 'cyanwell/ECHO-Qwen3-Elastic-Public',
      modelRevision: 'echo-qwen3-elastic-v1',
      hosting: { repo: 'cyanwell/dsh-agent-soul', releaseTag: 'echo-qwen3-elastic-v1' },
      sharedFiles: [
        {
          localPath: 'tokenizer.json',
          assetName: 'echo-qwen3-elastic-tokenizer.json',
          sha256: sha256Hex(payloads['echo-qwen3-elastic-tokenizer.json']),
          approxBytes: payloads['echo-qwen3-elastic-tokenizer.json'].length,
          required: true,
        },
      ],
      tiers: {
        'tier-standard-int8': {
          layers: 28,
          dtype: 'int8',
          dimension: 1024,
          onnxFile: 'onnx/model_int8.onnx',
          files: [
            {
              localPath: 'config.json',
              assetName: 'echo-qwen3-elastic-28l-config.json',
              sha256: sha256Hex(payloads['echo-qwen3-elastic-28l-config.json']),
              approxBytes: payloads['echo-qwen3-elastic-28l-config.json'].length,
              required: true,
            },
            {
              localPath: 'onnx/model_int8.onnx',
              assetName: 'echo-qwen3-elastic-28l-int8.onnx',
              sha256: sha256Hex(payloads['echo-qwen3-elastic-28l-int8.onnx']),
              approxBytes: payloads['echo-qwen3-elastic-28l-int8.onnx'].length,
              required: true,
            },
          ],
        },
      },
    };

    const mockGithubFetch = async (url) => {
      for (const [assetName, buf] of Object.entries(payloads)) {
        const ghUrl = buildWhitelistedGithubReleaseUrl('echo-qwen3-elastic-v1', assetName);
        const cdnUrl = `https://objects.githubusercontent.com/release-assets/${assetName}`;
        if (url === ghUrl) return makeFakeResponse({ status: 302, headers: { location: cdnUrl } });
        if (url === cdnUrl) return makeFakeResponse({ status: 200, headers: { 'content-length': String(buf.length) }, body: buf });
      }
      return makeFakeResponse({ status: 404 });
    };

    const mgr = createEchoEmbedderManager({ dataDir, modelsRoot, fetchFn: mockGithubFetch });
    try {
      const started = mgr.startInstall({
        tier: ELASTIC_EMBEDDER_TIER_ID,
        subtier: 'tier-standard-int8',
        manifest: verifiedManifest,
        requireSha256: true,
        force: true,
      });
      assert.equal(started.ok, true);
      assert.equal(started.started, true);
      assert.equal(started.subtier, 'tier-standard-int8');
      assert.equal(started.targetDir, path.join(modelsRoot, 'echo-qwen3-elastic', 'tier-standard-int8'));

      const done = await mgr.waitForActiveDownload();
      assert.equal(done.ok, true);
      assert.equal(done.download.state, 'ready');

      const expectedDir = path.join(modelsRoot, 'echo-qwen3-elastic', 'tier-standard-int8');
      assert.equal(isEmbedderDirReady(expectedDir, ELASTIC_EMBEDDER_TIER_ID, { subtier: 'tier-standard-int8' }), true);
      assert.equal(
        resolveEmbedderModelDir(ELASTIC_EMBEDDER_TIER_ID, { modelsRoot, subtier: 'tier-standard-int8' }),
        expectedDir,
      );
      const inst = mgr.inspectTier(ELASTIC_EMBEDDER_TIER_ID, { subtier: 'tier-standard-int8' });
      assert.equal(inst.installed, true);
      assert.equal(inst.modelDir, expectedDir);
      assert.equal(inst.onnxFile, 'onnx/model_int8.onnx');

      // 4. Reject tampered payload with SHA-256 mismatch and leave tier-mobile-lite clean
      const tamperedManifest = {
        ...verifiedManifest,
        tiers: {
          'tier-mobile-lite': {
            layers: 14,
            dtype: 'int8',
            dimension: 256,
            onnxFile: 'onnx/model_14l_int8.onnx',
            files: [
              {
                localPath: 'config.json',
                assetName: 'echo-qwen3-elastic-28l-config.json',
                sha256: sha256Hex(payloads['echo-qwen3-elastic-28l-config.json']),
                required: true,
              },
              {
                localPath: 'onnx/model_14l_int8.onnx',
                assetName: 'echo-qwen3-elastic-28l-int8.onnx',
                sha256: 'f'.repeat(64), // intentionally wrong SHA-256
                required: true,
              },
            ],
          },
        },
      };
      mgr.startInstall({
        tier: 'tier-mobile-lite',
        manifest: tamperedManifest,
        requireSha256: true,
        force: true,
      });
      const failed = await mgr.waitForActiveDownload();
      assert.equal(failed.ok, false);
      assert.equal(failed.code, 'SHA256_MISMATCH');
      const mobileDir = path.join(modelsRoot, 'echo-qwen3-elastic', 'tier-mobile-lite');
      assert.equal(fs.existsSync(path.join(mobileDir, 'onnx', 'model_14l_int8.onnx')), false);
      assert.equal(isEmbedderDirReady(mobileDir, ELASTIC_EMBEDDER_TIER_ID, { subtier: 'tier-mobile-lite' }), false);

      // 5. Verify pipeline ONNX option resolver handles custom 14L filename accurately
      assert.deepEqual(resolvePipelineOnnxOptions('onnx/model_14l_int8.onnx'), { dtype: 'fp32', model_file_name: 'model_14l_int8' });
      assert.deepEqual(resolvePipelineOnnxOptions('onnx/model_int8.onnx'), { dtype: 'int8', model_file_name: 'model' });
      assert.deepEqual(resolvePipelineOnnxOptions('onnx/model_fp16.onnx'), { dtype: 'fp16', model_file_name: 'model' });

      // 6. Verify CLI helper (--dry-run + real mock download)
      const cliManifestPath = path.join(tmpRoot, 'cli-elastic-manifest.json');
      fs.writeFileSync(cliManifestPath, JSON.stringify(verifiedManifest, null, 2));
      const cliModelsRoot = path.join(tmpRoot, 'cli-models');
      const logs = [];
      const dryRes = await runFetchElasticCli(
        ['--tier', 'auto', '--models-root', cliModelsRoot, '--manifest', cliManifestPath, '--dry-run', '--json'],
        {
          hardwareDetector: async () => ({ cpuCores: 8, totalRamGb: 16, hasDiscreteGpu: false, gpuVramMb: 0, summary: '8C 16GB' }),
          log: (m) => logs.push(m),
        },
      );
      assert.equal(dryRes.ok, true);
      assert.equal(dryRes.dryRun, true);
      assert.equal(dryRes.selectedSubtier, 'tier-standard-int8');

      const dlCliRes = await runFetchElasticCli(
        ['--tier', 'auto', '--models-root', cliModelsRoot, '--manifest', cliManifestPath, '--require-sha256', '--force', '--json'],
        {
          hardwareDetector: async () => ({ cpuCores: 8, totalRamGb: 16, hasDiscreteGpu: false, gpuVramMb: 0, summary: '8C 16GB' }),
          fetchFn: mockGithubFetch,
          log: () => {},
        },
      );
      assert.equal(dlCliRes.ok, true);
      assert.equal(dlCliRes.installed, true);
      assert.equal(dlCliRes.verifiedReady, true);
      assert.equal(dlCliRes.targetDir, path.join(cliModelsRoot, 'echo-qwen3-elastic', 'tier-standard-int8'));
    } finally {
      mgr.close();
    }
  });

  it('verifies the pinned corpus during the elastic dry check', t => {
    const manifestPath = path.join(DEFAULT_CORPUS_ROOT, 'manifest.v4.json');
    const benchScript = path.join(REPO_ROOT, 'benchmarks', 'v4', 'cn-ecosystem', 'run-echo-v432-elastic-bench.mjs');
    const res = spawnSync(process.execPath, [benchScript, '--dry-check'], {
      cwd: REPO_ROOT,
      encoding: 'utf8',
    });
    if (process.env.AGENT_SOUL_PUBLIC_CHECKOUT === '1' && !fs.existsSync(manifestPath)) {
      assert.equal(res.status,1);
      assert.match(res.stderr,/Frozen benchmark manifest missing/);
      return t.skip('The frozen 3,000-question corpus is external to the public checkout');
    }
    assert.equal(res.status, 0, `dry-check failed:\nSTDOUT:\n${res.stdout}\nSTDERR:\n${res.stderr}`);
    assert.ok(res.stdout.includes(EXPECTED_MANIFEST_SHA256), 'dry-check must verify frozen manifestSha256');
    assert.ok(res.stdout.includes('"matryoshkaWiringVerified": true'), 'dry-check must verify Matryoshka wiring');

  });

  it('verifies Matryoshka hub equivalence independently of benchmark files', async () => {
    // Also verify createElasticSubtierBaseCache Matryoshka projections match independent createEchoEmbedder({ dim })
    const synthDir = path.join(modelsRoot, 'echo-qwen3-elastic', 'tier-standard-int8');
    fs.mkdirSync(path.join(synthDir, 'onnx'), { recursive: true });
    fs.writeFileSync(path.join(synthDir, 'config.json'), JSON.stringify({ model_type: 'qwen3', hidden_size: 1024 }));
    fs.writeFileSync(path.join(synthDir, 'tokenizer.json'), JSON.stringify({ version: '1.0', model: {} }));
    fs.writeFileSync(path.join(synthDir, 'onnx', 'model_int8.onnx'), Buffer.from('synthetic-bench-onnx'));

    const deterministicPipeFactory = async () => async (texts, pipeOpts) => {
      assert.deepEqual(pipeOpts, { pooling: 'last_token', normalize: true });
      const out = new Float32Array(texts.length * 1024);
      for (let i = 0; i < texts.length; i += 1) {
        let normSq = 0;
        const h = crypto.createHash('sha256').update(texts[i]).digest();
        for (let j = 0; j < 1024; j += 1) {
          const v = Math.sin((j + 1) * (h[j % 32] / 255 + 0.21)) + 0.15 * Math.cos((j + 7) * 0.37);
          out[i * 1024 + j] = v;
          normSq += v * v;
        }
        const n = Math.sqrt(normSq);
        for (let j = 0; j < 1024; j += 1) out[i * 1024 + j] /= n;
      }
      return { dims: [texts.length, 1024], data: out };
    };

    const baseCache = await createElasticSubtierBaseCache({
      subtier: 'tier-standard-int8',
      modelsRoot,
      cacheDir: null,
      pipelineFactory: deterministicPipeFactory,
      transformersVersion: '4.3.2',
    });

    for (const dim of [1024, 512, 256]) {
      const hub = baseCache.createDimensionHub(dim);
      const direct = await createEchoEmbedder({
        tier: ELASTIC_EMBEDDER_TIER_ID,
        elasticSubtier: 'tier-standard-int8',
        dim,
        modelsRoot,
        pipelineFactory: deterministicPipeFactory,
        transformersVersion: '4.3.2',
      });
      const qText = 'ECHO v4.3.2 Matryoshka benchmark query equivalence check';
      const [hubVec] = await hub.shared.embedQueriesBatch([qText]);
      const [{ vector: directVec }] = await direct.embedQueries([qText]);
      assert.equal(hubVec.length, dim);
      assert.equal(directVec.length, dim);
      assert.equal(direct.fingerprint.queryPrefix, EXPECTED_QUERY_PREFIX);
      let dot = 0;
      for (let i = 0; i < dim; i += 1) dot += hubVec[i] * directVec[i];
      assert.ok(Math.abs(dot - 1) < 1e-5, `Matryoshka ${dim}d hub projection must match direct embedder (dot=${dot})`);
    }
  });
});
