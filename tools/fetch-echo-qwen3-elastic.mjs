#!/usr/bin/env node
/**
 * AgentSoul · ECHO-Qwen3-Elastic-Public 官方 GitHub Releases 一键硬件自适应下载工具
 *
 * 用法：
 *   node tools/fetch-echo-qwen3-elastic.mjs [options]
 *
 * 选项：
 *   --tier <auto|tier-mobile-lite|tier-balanced-q4|tier-standard-int8|tier-flagship-fp16>
 *                           指定档位，默认 auto（自动探测本机 CPU/内存/独显选择最优公开档位）
 *   --models-root <dir>     自定义模型根目录（默认自动定位到 <repo>/models）
 *   --data-dir <dir>        AgentSoul 数据目录（未传 models-root 时作为回退与偏好目录）
 *   --manifest <path>       显式指定 elastic_manifest.json 路径
 *   --force                 即使本地已安装也强制重新下载校验
 *   --require-sha256        严格要求所有必填资产都在 manifest 中声明非空 SHA-256
 *   --dry-run               仅打印硬件画像、推荐档位与受控 GitHub Release 下载计划，不发网络请求
 *   --json                  以单行/结构化 JSON 输出最终结果（便于 onboarding 脚本解析）
 *   --help                  显示帮助
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  ELASTIC_EMBEDDER_TIER_ID,
  ELASTIC_SUBTIER_IDS,
  DEFAULT_MODEL_DIR,
  isEmbedderDirReady,
} from './echo-embed.mjs';
import { detectHardwareProfile } from '../src/db/echo-reranker.mjs';
import {
  createEchoEmbedderManager,
  recommendElasticEmbedderTier,
  resolveElasticDownloadPlan,
} from '../src/memory/echo-embedder-manager.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function formatBytes(bytes) {
  const n = Number(bytes) || 0;
  if (n >= 1024 ** 3) return `${(n / (1024 ** 3)).toFixed(2)} GB`;
  if (n >= 1024 ** 2) return `${(n / (1024 ** 2)).toFixed(1)} MB`;
  if (n >= 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${n} B`;
}

export function parseCliArgs(argv = process.argv.slice(2)) {
  const opts = {
    tier: 'auto',
    modelsRoot: null,
    dataDir: null,
    manifestPath: null,
    force: false,
    requireSha256: false,
    dryRun: false,
    json: false,
    help: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if (a === '--help' || a === '-h') opts.help = true;
    else if (a === '--force') opts.force = true;
    else if (a === '--require-sha256') opts.requireSha256 = true;
    else if (a === '--dry-run') opts.dryRun = true;
    else if (a === '--json') opts.json = true;
    else if (a === '--tier' && argv[i + 1]) opts.tier = argv[++i];
    else if (a.startsWith('--tier=')) opts.tier = a.slice('--tier='.length);
    else if (a === '--models-root' && argv[i + 1]) opts.modelsRoot = argv[++i];
    else if (a.startsWith('--models-root=')) opts.modelsRoot = a.slice('--models-root='.length);
    else if (a === '--data-dir' && argv[i + 1]) opts.dataDir = argv[++i];
    else if (a.startsWith('--data-dir=')) opts.dataDir = a.slice('--data-dir='.length);
    else if (a === '--manifest' && argv[i + 1]) opts.manifestPath = argv[++i];
    else if (a.startsWith('--manifest=')) opts.manifestPath = a.slice('--manifest='.length);
    else {
      throw Object.assign(new Error(`未知参数：${a}`), { code: 'INVALID_ARG' });
    }
  }
  return opts;
}

function resolveDefaultModelsRoot(explicitModelsRoot, dataDir) {
  if (explicitModelsRoot && String(explicitModelsRoot).trim()) {
    return path.resolve(String(explicitModelsRoot).trim());
  }
  const repoModels = path.join(REPO_ROOT, 'models');
  if (fs.existsSync(repoModels)) return repoModels;
  if (DEFAULT_MODEL_DIR) return path.dirname(DEFAULT_MODEL_DIR);
  if (dataDir) return path.resolve(String(dataDir), 'models', 'embedder');
  return repoModels;
}

export async function runFetchElasticCli(
  argv = process.argv.slice(2),
  {
    hardwareDetector = detectHardwareProfile,
    fetchFn = globalThis.fetch,
    log = (msg) => process.stdout.write(`${msg}\n`),
  } = {},
) {
  const opts = parseCliArgs(argv);
  if (opts.help) {
    const usage = [
      'ECHO-Qwen3-Elastic-Public GitHub Releases Fetcher',
      'Usage: node tools/fetch-echo-qwen3-elastic.mjs [--tier auto|<subtier>] [--models-root DIR] [--data-dir DIR] [--manifest FILE] [--force] [--require-sha256] [--dry-run] [--json]',
      `Supported subtiers: ${ELASTIC_SUBTIER_IDS.join(', ')}`,
    ].join('\n');
    log(usage);
    return { ok: true, help: true };
  }

  const hardware = await hardwareDetector({ forceRefresh: false });
  const recommendation = recommendElasticEmbedderTier(hardware);
  const selectedSubtier = opts.tier === 'auto' ? recommendation.subtier : opts.tier;
  const modelsRoot = resolveDefaultModelsRoot(opts.modelsRoot, opts.dataDir);
  const dataDir = opts.dataDir ? path.resolve(opts.dataDir) : path.join(modelsRoot, '.elastic-cli-state');

  const plan = resolveElasticDownloadPlan(selectedSubtier, {
    manifestPath: opts.manifestPath,
    modelsRoot,
    dataDir,
    requireSha256: opts.requireSha256,
  });

  const alreadyReady = isEmbedderDirReady(plan.targetDir, ELASTIC_EMBEDDER_TIER_ID, { subtier: plan.subtier });
  const totalApproxBytes = plan.files.reduce((sum, f) => sum + (Number(f.approxBytes) || 0), 0);

  if (opts.dryRun) {
    const summary = {
      ok: true,
      dryRun: true,
      hardware,
      recommendation,
      selectedSubtier: plan.subtier,
      alreadyInstalled: alreadyReady,
      targetDir: plan.targetDir,
      releaseRepo: plan.releaseRepo,
      releaseTag: plan.releaseTag,
      manifestPath: plan.manifestPath,
      totalApproxBytes,
      files: plan.files.map((f) => ({
        localPath: f.localPath,
        url: f.url,
        approxBytes: f.approxBytes,
        expectedSha256: f.expectedSha256,
        required: f.required,
      })),
    };
    if (opts.json) {
      log(JSON.stringify(summary, null, 2));
    } else {
      log(`[ECHO-Qwen3-Elastic] Hardware : ${hardware.summary || recommendation.summary}`);
      log(`[ECHO-Qwen3-Elastic] Selected : ${plan.subtier} (${plan.layers}L · ${plan.dtype} · ${plan.dimension}d · ~${formatBytes(totalApproxBytes)})`);
      log(`[ECHO-Qwen3-Elastic] Reason   : ${opts.tier === 'auto' ? recommendation.reason : 'Explicitly selected via --tier'}`);
      log(`[ECHO-Qwen3-Elastic] Release  : https://github.com/${plan.releaseRepo}/releases/tag/${plan.releaseTag}`);
      log(`[ECHO-Qwen3-Elastic] Target   : ${plan.targetDir} (installed=${alreadyReady})`);
      for (const f of plan.files) {
        log(`  - ${f.localPath} <- ${f.url} (${formatBytes(f.approxBytes)}, sha256=${f.expectedSha256 || 'unpinned'})`);
      }
    }
    return summary;
  }

  const mgr = createEchoEmbedderManager({
    dataDir,
    modelsRoot,
    fetchFn,
    hardwareDetector,
  });

  let progressTimer = null;
  try {
    const startRes = mgr.startInstall({
      tier: ELASTIC_EMBEDDER_TIER_ID,
      subtier: plan.subtier,
      force: opts.force,
      manifestPath: opts.manifestPath,
      requireSha256: opts.requireSha256,
    });

    if (startRes.alreadyInstalled && !opts.force) {
      const result = {
        ok: true,
        alreadyInstalled: true,
        subtier: plan.subtier,
        modelDir: startRes.modelDir || plan.targetDir,
        releaseRepo: plan.releaseRepo,
        releaseTag: plan.releaseTag,
      };
      if (opts.json) log(JSON.stringify(result, null, 2));
      else log(`[ECHO-Qwen3-Elastic] Already installed at ${result.modelDir} (use --force to re-download).`);
      return result;
    }

    if (!opts.json) {
      log(`[ECHO-Qwen3-Elastic] Downloading ${plan.subtier} from github.com/${plan.releaseRepo} (${plan.releaseTag}) -> ${plan.targetDir}`);
      let lastPct = -1;
      progressTimer = setInterval(() => {
        const snap = mgr.getDownloadProgress();
        if (snap.state === 'downloading' && snap.pct !== lastPct) {
          lastPct = snap.pct;
          log(`  [${String(snap.pct).padStart(3)}%] ${snap.currentFile || ''} (${formatBytes(snap.bytesDownloaded)} / ${formatBytes(snap.bytesTotal)})`);
        }
      }, 1500);
      if (typeof progressTimer.unref === 'function') progressTimer.unref();
    }

    const done = await mgr.waitForActiveDownload();
    if (!done || !done.ok) {
      const err = new Error((done && done.error) || 'ECHO-Qwen3-Elastic download failed');
      err.code = (done && done.code) || 'DOWNLOAD_FAILED';
      throw err;
    }

    const verifiedReady = isEmbedderDirReady(plan.targetDir, ELASTIC_EMBEDDER_TIER_ID, { subtier: plan.subtier });
    if (!verifiedReady) {
      const err = new Error(`Downloaded directory failed readiness check: ${plan.targetDir}`);
      err.code = 'POST_INSTALL_VERIFY_FAILED';
      throw err;
    }

    const result = {
      ok: true,
      installed: true,
      subtier: plan.subtier,
      targetDir: plan.targetDir,
      releaseRepo: plan.releaseRepo,
      releaseTag: plan.releaseTag,
      verifiedReady,
      download: done.download,
    };
    if (opts.json) log(JSON.stringify(result, null, 2));
    else log(`[ECHO-Qwen3-Elastic] Installed & verified ${plan.subtier} at ${plan.targetDir} (${formatBytes(done.download?.bytesDownloaded || 0)}).`);
    return result;
  } finally {
    if (progressTimer) clearInterval(progressTimer);
    mgr.close();
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))) {
  runFetchElasticCli().catch((err) => {
    process.stderr.write(`[ECHO-Qwen3-Elastic] ERROR (${err?.code || 'FAILED'}): ${err?.message || err}\n`);
    process.exitCode = 1;
  });
}
