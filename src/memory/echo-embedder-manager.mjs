/**
 * AgentSoul v3.1.1 · 多底座 Embedding 升级管理器（EchoEmbedderManager）
 *
 * 设计铁律：
 *   1. 安装包 0 体积增量 —— 出厂仅内置 BGE-small-zh (512d)，旗舰 Qwen3-Embedding-0.6B (1024d · INT8 · 32K)
 *      通过受控白名单按需下载至 <modelsRoot>/qwen3-embedding-0.6b 或 <dataDir>/models/embedder/qwen3-embedding-0.6b。
 *   2. 物理隔离共存 —— 双底座按独立 model_key 存放在 echo_vector_models / echo_word_windows，
 *      绝不覆盖或清空旧 512d 向量，随时支持无损切换回退。
 *   3. 零停机透明回落 —— 当活跃偏好为 qwen3-0.6b 但 1024d 句窗向量尚未建出前，
 *      getEffectiveSearchTier(db) 自动无缝回落到 bge-small-zh (512d)，检索零报错、零中断。
 *   4. 受控安全下载 —— 仅允许 https://hf-mirror.com 与 https://huggingface.co 及受控 LFS 302 后缀，
 *      单飞防重 + 流式进度追踪 + `.tmp -> rename` 原子落盘 + 绝不暴露敏感路径。
 */

import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { tierForWindowModel } from '../db/echo-vector-space.mjs';
import { fileURLToPath } from 'node:url';
import {
  EMBEDDER_PROFILES,
  EMBEDDER_TIER_IDS,
  DEFAULT_EMBEDDER_TIER,
  ELASTIC_EMBEDDER_TIER_ID,
  ELASTIC_MATRYOSHKA_DIMS,
  ELASTIC_SUBTIER_IDS,
  ELASTIC_SUBTIER_PROFILES,
  getEmbedderProfile,
  getElasticSubtierProfile,
  normalizeMatryoshkaDim,
  readElasticManifest,
  resolveElasticManifestPath,
  resolveElasticOnnxFile,
  isEmbedderDirReady,
  resolveEmbedderModelDir,
  resolveEmbedderInstallDir,
} from '../../tools/echo-embed.mjs';
import {
  detectHardwareProfile,
  formatHardwareSummary,
} from '../db/echo-reranker.mjs';
import {
  DEFAULT_MAX_SINGLE_MODEL_FILE_BYTES,
  atomicWriteJson,
  buildWhitelistedGithubReleaseUrl,
  buildWhitelistedHfFileUrl,
  createManagedModelDownloader,
  isAllowedModelUrl,
  normalizeSha256Hex,
  sanitizeErrorMessage,
} from '../db/model-downloader.mjs';
import { resolveVectorsDbForMetaDb, openVectorsStore } from '../db/vectors-store.mjs';
import { openMetaStore, MODEL_ONLY_WINDOW_INDEX_NAME } from '../db/index.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DEFAULT_WINDOW_VECTORIZE_SCRIPT = path.resolve(HERE, '..', '..', 'tools', 'echo-window-vectorize.mjs');

const PREF_FILENAME = 'echo-embedder.json';
const DEFAULT_DOWNLOAD_TIMEOUT_MS = 45 * 60 * 1000;
const MAX_SINGLE_MODEL_FILE_BYTES = DEFAULT_MAX_SINGLE_MODEL_FILE_BYTES;

function unwrapDb(dbOrStore) {
  if (!dbOrStore) return null;
  if (typeof dbOrStore.prepare === 'function') return dbOrStore;
  if (dbOrStore.db && typeof dbOrStore.db.prepare === 'function') return dbOrStore.db;
  return null;
}

function tableExists(db, tableName) {
  if (!db) return false;
  try {
    const row = db
      .prepare("SELECT name FROM sqlite_master WHERE type IN ('table', 'view') AND name = ?")
      .get(tableName);
    return Boolean(row && row.name === tableName);
  } catch {
    return false;
  }
}

// ── 硬件感知推荐（纯函数）────────────────────────────────────────────────────

/**
 * 硬件自适应 ECHO-Qwen3-Elastic 四档推荐（纯函数）：
 *   - tier-flagship-fp16 : 28L · FP16 · 1024d (~1.2 GB)  — ≥ 8 GB 独显，或 ≥ 6 GB 独显且 ≥ 32 GB 内存
 *   - tier-standard-int8 : 28L · INT8 · 1024d (~600 MB)  — ≥ 4 GB 独显 或 ≥ 16 GB 内存
 *   - tier-balanced-q4   : 28L · Q4/INT8 · 512d (~330–600 MB) — 8–15 GB 内存 或 ≥ 2 GB 独显
 *   - tier-mobile-lite   : 14L · INT8 · 256d (~310 MB)   — < 8 GB 内存或超轻薄低配核显设备
 */
export function recommendElasticEmbedderTier(hw) {
  const h = hw && typeof hw === 'object' ? hw : {};
  const cpuCores = Number.isFinite(Number(h.cpuCores)) ? Math.max(0, Math.floor(Number(h.cpuCores))) : 0;
  const totalRamGb = Number.isFinite(Number(h.totalRamGb)) ? Math.max(0, Number(h.totalRamGb)) : 0;
  const hasDiscreteGpu = Boolean(h.hasDiscreteGpu);
  const gpuVramMb = Number.isFinite(Number(h.gpuVramMb)) ? Math.max(0, Math.round(Number(h.gpuVramMb))) : 0;
  const gpuName = typeof h.gpuName === 'string' && h.gpuName.trim() ? h.gpuName.trim().slice(0, 96) : null;
  const summary = h.summary || formatHardwareSummary({ cpuCores, totalRamGb, hasDiscreteGpu, gpuVramMb, gpuName });

  let subtier = 'tier-mobile-lite';
  let executionMode = 'cpu';
  let reason = '';

  if ((hasDiscreteGpu && gpuVramMb >= 8192) || (hasDiscreteGpu && gpuVramMb >= 6144 && totalRamGb >= 32)) {
    subtier = 'tier-flagship-fp16';
    executionMode = 'gpu-with-cpu-fallback';
    const vramGb = Math.round((gpuVramMb / 1024) * 10) / 10;
    const gpuLabel = gpuName ? `${gpuName}（约 ${vramGb} GB 显存）` : `约 ${vramGb} GB 独立显卡`;
    reason = `检测到 ${gpuLabel}，推荐旗舰全精度档（28L · FP16 · 1024 维），充分发挥独显算力获取最高语义保真度。`;
  } else if ((hasDiscreteGpu && gpuVramMb >= 4096) || totalRamGb >= 16) {
    subtier = 'tier-standard-int8';
    executionMode = hasDiscreteGpu && gpuVramMb >= 4096 ? 'gpu-with-cpu-fallback' : 'cpu';
    reason = hasDiscreteGpu && gpuVramMb >= 4096
      ? `检测到独立显卡（约 ${Math.round((gpuVramMb / 1024) * 10) / 10} GB 显存），推荐标准高精度档（28L · INT8 · 1024 维），兼顾高召回精度与流畅速度。`
      : `检测到 ${totalRamGb} GB 大内存，推荐标准高精度档（28L · INT8 · 1024 维），完整 28 层语义精度零妥协。`;
  } else if ((totalRamGb >= 8 && (cpuCores === 0 || cpuCores >= 4 || hasDiscreteGpu)) || (hasDiscreteGpu && gpuVramMb >= 2048)) {
    subtier = 'tier-balanced-q4';
    executionMode = hasDiscreteGpu && gpuVramMb >= 2048 ? 'gpu-with-cpu-fallback' : 'cpu';
    reason = `检测到主流配置（${totalRamGb || '?'} GB 内存），推荐均衡主力档（28L · Q4/INT8 · 512 维），体积减半同时保留接近满维的检索精度。`;
  } else {
    subtier = 'tier-mobile-lite';
    executionMode = 'cpu';
    reason = `检测到轻薄低配设备（内存约 ${totalRamGb || '?'} GB），推荐轻快省电档（14L · INT8 · 256 维 · ~310 MB），极致省内存且响应迅速。`;
  }

  const profile = ELASTIC_SUBTIER_PROFILES[subtier];
  return {
    family: ELASTIC_EMBEDDER_TIER_ID,
    subtier,
    recommendedSubtier: subtier,
    dimension: profile.dimension,
    layers: profile.layers,
    dtype: profile.dtype,
    approxSizeMb: profile.approxSizeMb,
    sizeHint: profile.sizeHint,
    displayName: profile.displayName,
    shortName: profile.shortName,
    executionMode,
    headline: `自适应推荐 · ECHO-Qwen3-Elastic (${profile.shortName})`,
    reason,
    summary,
  };
}

/**
 * 4 GB+ 独显或 16 GB+ 内存推荐旗舰底座 'qwen3-0.6b'，其余推荐内置轻量底座 'bge-small-zh'。
 * 同时附带四档自适应 elasticRecommendation 供新手向导与高级配置一键选用。
 */
export function recommendEmbedderTier(hw) {
  const h = hw && typeof hw === 'object' ? hw : {};
  const cpuCores = Number.isFinite(Number(h.cpuCores)) ? Math.max(0, Math.floor(Number(h.cpuCores))) : 0;
  const totalRamGb = Number.isFinite(Number(h.totalRamGb)) ? Math.max(0, Number(h.totalRamGb)) : 0;
  const hasDiscreteGpu = Boolean(h.hasDiscreteGpu);
  const gpuVramMb = Number.isFinite(Number(h.gpuVramMb)) ? Math.max(0, Math.round(Number(h.gpuVramMb))) : 0;
  const gpuName = typeof h.gpuName === 'string' && h.gpuName.trim() ? h.gpuName.trim().slice(0, 96) : null;
  const summary = h.summary || formatHardwareSummary({ cpuCores, totalRamGb, hasDiscreteGpu, gpuVramMb, gpuName });
  const elasticRecommendation = recommendElasticEmbedderTier(h);

  if (hasDiscreteGpu && gpuVramMb >= 4096) {
    const vramGb = Math.round((gpuVramMb / 1024) * 10) / 10;
    const gpuLabel = gpuName ? `${gpuName}（约 ${vramGb} GB 显存）` : `约 ${vramGb} GB 独立显卡`;
    return {
      recommendedTier: 'qwen3-0.6b',
      tier: 'qwen3-0.6b',
      modelId: EMBEDDER_PROFILES['qwen3-0.6b'].modelId,
      executionMode: 'gpu-with-cpu-fallback',
      headline: '推荐升级旗舰语义底座 · Qwen3-Embedding-0.6B (1024d · GPU 加速)',
      reason: `检测到本机配有 ${gpuLabel}，可流畅运行旗舰底座 Qwen3-Embedding-0.6B（INT8 · 1024 维 · 32K 上下文），旧 512d 向量完全保留可随时无损回退。`,
      summary,
      elasticRecommendation,
    };
  }

  if (totalRamGb >= 16) {
    return {
      recommendedTier: 'qwen3-0.6b',
      tier: 'qwen3-0.6b',
      modelId: EMBEDDER_PROFILES['qwen3-0.6b'].modelId,
      executionMode: 'cpu',
      headline: '推荐升级旗舰语义底座 · Qwen3-Embedding-0.6B (1024d · 16GB+ 内存)',
      reason: `检测到本机拥有 ${totalRamGb} GB 内存，推荐按需安装旗舰语义底座 Qwen3-Embedding-0.6B（INT8 · 1024 维 · 32K 上下文），后台增量建窗期间自动保持 512d 零停机检索。`,
      summary,
      elasticRecommendation,
    };
  }

  return {
    recommendedTier: 'bge-small-zh',
    tier: 'bge-small-zh',
    modelId: EMBEDDER_PROFILES['bge-small-zh'].modelId,
    executionMode: 'cpu',
    headline: '推荐保持出厂轻量底座 · BGE-small-zh (512d · 零额外下载)',
    reason: `本机未检测到 4 GB+ 独显且内存约 ${totalRamGb || '?'} GB（< 16 GB），保持出厂内置 BGE-small-zh（512 维 · 24 MB）最省内存、响应最快。`,
    summary,
    elasticRecommendation,
  };
}

// ── 偏好持久化（<dataDir>/echo-embedder.json）────────────────────────────────

export function embedderPreferencePath(dataDir) {
  return path.join(path.resolve(String(dataDir || '.')), PREF_FILENAME);
}

export function readEmbedderPreference(dataDir) {
  if (!dataDir) {
    return { activeTier: DEFAULT_EMBEDDER_TIER, elasticSubtier: null, dimension: null, updatedAt: null, exists: false };
  }
  const fp = embedderPreferencePath(dataDir);
  try {
    if (!fs.existsSync(fp)) {
      return { activeTier: DEFAULT_EMBEDDER_TIER, elasticSubtier: null, dimension: null, updatedAt: null, exists: false };
    }
    const raw = JSON.parse(fs.readFileSync(fp, 'utf8'));
    const tier = raw && EMBEDDER_PROFILES[raw.activeTier] ? raw.activeTier : DEFAULT_EMBEDDER_TIER;
    const elasticSubtier = raw && typeof raw.elasticSubtier === 'string' && ELASTIC_SUBTIER_PROFILES[raw.elasticSubtier]
      ? raw.elasticSubtier
      : null;
    const dimension = raw && Number.isInteger(Number(raw.dimension)) && ELASTIC_MATRYOSHKA_DIMS.includes(Number(raw.dimension))
      ? Number(raw.dimension)
      : null;
    return {
      activeTier: tier,
      elasticSubtier,
      dimension,
      updatedAt: raw && typeof raw.updatedAt === 'string' ? raw.updatedAt : null,
      exists: true,
    };
  } catch {
    return { activeTier: DEFAULT_EMBEDDER_TIER, elasticSubtier: null, dimension: null, updatedAt: null, exists: false };
  }
}

export function writeEmbedderPreference(dataDir, activeTier, opts = {}) {
  const profile = getEmbedderProfile(activeTier);
  const existing = readEmbedderPreference(dataDir);
  const fp = embedderPreferencePath(dataDir);
  let elasticSubtier = existing.elasticSubtier || null;
  let dimension = existing.dimension || null;
  if (opts && opts.elasticSubtier !== undefined) {
    elasticSubtier = opts.elasticSubtier ? getElasticSubtierProfile(opts.elasticSubtier).id : null;
  } else if (ELASTIC_SUBTIER_PROFILES[activeTier]) {
    elasticSubtier = activeTier;
  }
  if (opts && opts.dimension !== undefined && opts.dimension !== null) {
    dimension = normalizeMatryoshkaDim(opts.dimension);
  } else if (elasticSubtier && !dimension) {
    dimension = ELASTIC_SUBTIER_PROFILES[elasticSubtier].dimension;
  }
  const payload = {
    activeTier: profile.tier,
    ...(elasticSubtier ? { elasticSubtier } : {}),
    ...(dimension ? { dimension } : {}),
    updatedAt: new Date().toISOString(),
  };
  atomicWriteJson(fp, payload);
  return payload;
}

// ── 下载 URL 白名单与重定向安全校验 ──────────────────────────────────────────

export function buildEmbedderFileUrl(tier, remotePath, { useMirror = true } = {}) {
  const profile = getEmbedderProfile(tier);
  if (profile.tier !== 'qwen3-0.6b') {
    throw Object.assign(new Error(`档位 ${profile.tier} 不可通过 HuggingFace 单档接口下载`), { code: 'TIER_NOT_DOWNLOADABLE' });
  }
  return buildWhitelistedHfFileUrl(profile.modelId, remotePath, { useMirror });
}

export function loadElasticReleaseManifest({ manifestPath = null, dataDir = null, modelsRoot = null, modelDir = null } = {}) {
  const fp = manifestPath && String(manifestPath).trim()
    ? path.resolve(String(manifestPath).trim())
    : resolveElasticManifestPath({ dataDir, modelsRoot, modelDir, releaseOnly: true });
  if (!fp || !fs.existsSync(fp)) {
    return { manifest: null, manifestPath: null };
  }
  const raw = JSON.parse(fs.readFileSync(fp, 'utf8').replace(/^\ufeff/, ''));
  if (!raw || typeof raw !== 'object') {
    throw Object.assign(new Error('elastic_manifest.json 格式无效'), { code: 'INVALID_ELASTIC_MANIFEST' });
  }
  return { manifest: raw, manifestPath: fp };
}

/**
 * 解析并校验 ECHO-Qwen3-Elastic 指定子档位的受控 GitHub Release 下载计划：
 *   - 读取 elastic_manifest.json（支持显式传入对象、路径或自动发现）
 *   - 校验所有下载 URL 必须命中受控白名单（官方 GitHub Releases 或 HF 白名单）
 *   - 校验所有文件相对路径无路径遍历，并校验已声明的 SHA-256 格式
 *   - 返回目标安装目录 `<modelsRoot>/echo-qwen3-elastic/<subtier>/` 与受控文件列表
 */
export function resolveElasticDownloadPlan(
  subtier = 'tier-standard-int8',
  {
    manifest = null,
    manifestPath = null,
    dataDir = null,
    modelsRoot = null,
    modelDir = null,
    requireSha256 = false,
  } = {},
) {
  const subProfile = getElasticSubtierProfile(subtier);
  let mf = manifest;
  let resolvedManifestPath = manifestPath ? path.resolve(String(manifestPath)) : null;
  if (!mf) {
    const loaded = loadElasticReleaseManifest({ manifestPath, dataDir, modelsRoot, modelDir });
    mf = loaded.manifest;
    resolvedManifestPath = loaded.manifestPath;
  }
  if (!mf || !mf.tiers || !mf.tiers[subProfile.id]) {
    throw Object.assign(
      new Error(`未在 elastic_manifest.json 中找到档位 ${subProfile.id} 的发布清单`),
      { code: 'ELASTIC_MANIFEST_MISSING' },
    );
  }

  const tierSpec = mf.tiers[subProfile.id];
  const hosting = mf.hosting && typeof mf.hosting === 'object' ? mf.hosting : {};
  const releaseRepo = hosting.repo || 'cyanwell/dsh-agent-soul';
  const releaseTag = hosting.releaseTag || mf.modelRevision || 'echo-qwen3-elastic-v1';

  const mergedByLocalPath = new Map();
  const rawList = [
    ...(Array.isArray(mf.sharedFiles) ? mf.sharedFiles : []),
    ...(Array.isArray(tierSpec.files) ? tierSpec.files : []),
  ];
  for (const item of rawList) {
    if (!item || typeof item !== 'object') continue;
    const localPath = String(item.localPath || '').trim().replace(/^[/\\]+/, '');
    if (!localPath || localPath.includes('..') || localPath.includes('\\') || path.isAbsolute(localPath)) {
      throw Object.assign(new Error(`非法的弹性模型本地路径：${String(item.localPath || '')}`), { code: 'INVALID_PATH' });
    }
    let fileUrl = item.url ? String(item.url).trim() : '';
    if (!fileUrl && item.assetName) {
      fileUrl = buildWhitelistedGithubReleaseUrl(releaseTag, item.assetName, { repo: releaseRepo });
    }
    if (!isAllowedModelUrl(fileUrl)) {
      throw Object.assign(
        new Error(`弹性模型下载地址不在白名单内：${localPath}`),
        { code: 'DISALLOWED_URL' },
      );
    }
    const rawSha = item.expectedSha256 !== undefined ? item.expectedSha256 : item.sha256;
    const expectedSha256 = normalizeSha256Hex(rawSha);
    const required = item.required !== false;
    if (requireSha256 && required && !expectedSha256) {
      throw Object.assign(
        new Error(`弹性模型文件缺少 SHA-256 校验值：${localPath}`),
        { code: 'MISSING_SHA256' },
      );
    }
    mergedByLocalPath.set(localPath, {
      name: item.assetName || path.basename(localPath),
      localPath,
      remotePath: item.assetName || localPath,
      url: fileUrl,
      approxBytes: Number(item.approxBytes) || 0,
      expectedSha256,
      required,
    });
  }

  const files = Array.from(mergedByLocalPath.values());
  if (!files.length) {
    throw Object.assign(
      new Error(`elastic_manifest.json 中档位 ${subProfile.id} 未声明可下载文件`),
      { code: 'ELASTIC_MANIFEST_EMPTY' },
    );
  }

  const targetDir = resolveEmbedderInstallDir(ELASTIC_EMBEDDER_TIER_ID, {
    dataDir,
    modelsRoot,
    subtier: subProfile.id,
  });

  return {
    family: ELASTIC_EMBEDDER_TIER_ID,
    subtier: subProfile.id,
    modelId: mf.modelId || EMBEDDER_PROFILES[ELASTIC_EMBEDDER_TIER_ID].modelId,
    modelRevision: mf.modelRevision || releaseTag,
    releaseRepo,
    releaseTag,
    dimension: Number(tierSpec.dimension) || subProfile.dimension,
    layers: Number(tierSpec.layers) || subProfile.layers,
    dtype: tierSpec.dtype || subProfile.dtype,
    onnxFile: tierSpec.onnxFile || subProfile.onnxCandidates[0],
    approxSizeMb: Number(tierSpec.approxSizeMb) || subProfile.approxSizeMb,
    fallbackTier: tierSpec.fallbackTier || null,
    manifestPath: resolvedManifestPath,
    targetDir,
    files,
  };
}

// ── 索引快速统计：每个 tier 的句窗向量数量与覆盖率（纯覆盖索引，绝不扫正文）──

const WINDOW_TIERS = Object.freeze([...EMBEDDER_TIER_IDS, ELASTIC_EMBEDDER_TIER_ID]);
const WINDOW_STATS_CACHE_TTL_MS = 15_000;
const WINDOW_STATS_CACHE_MAX = 128;
const _windowStatsCache = new Map();
const _memoryDbIds = new WeakMap();
let _nextMemoryDbId = 1;

export function clearWindowStatsCache() {
  _windowStatsCache.clear();
}

function getDbCacheIdentity(db) {
  if (!db || typeof db.prepare !== 'function') return 'none';
  let loc = '';
  try {
    const rows = db.prepare('PRAGMA database_list').all();
    const main = rows.find((r) => r.name === 'main') || rows[0];
    const file = main && main.file ? String(main.file).trim() : '';
    if (file) loc = path.resolve(file);
  } catch { /* ignore */ }
  if (!loc) {
    let memId = _memoryDbIds.get(db);
    if (!memId) {
      memId = _nextMemoryDbId++;
      _memoryDbIds.set(db, memId);
    }
    loc = `:memory:${memId}`;
  }
  let dv = 0;
  let tc = 0;
  try {
    const row = db.prepare('PRAGMA data_version').get();
    dv = Number(row && (row.data_version ?? Object.values(row)[0])) || 0;
  } catch { /* ignore */ }
  try {
    const row = db.prepare('SELECT total_changes() AS c').get();
    tc = Number(row && row.c) || 0;
  } catch { /* ignore */ }
  return `${loc}#dv=${dv}:tc=${tc}`;
}

function readWindowStatsCache(key) {
  const entry = _windowStatsCache.get(key);
  if (!entry) return undefined;
  if (Date.now() - entry.at >= WINDOW_STATS_CACHE_TTL_MS) {
    _windowStatsCache.delete(key);
    return undefined;
  }
  return entry.value;
}

function writeWindowStatsCache(key, value) {
  if (_windowStatsCache.has(key)) _windowStatsCache.delete(key);
  _windowStatsCache.set(key, { at: Date.now(), value });
  if (_windowStatsCache.size > WINDOW_STATS_CACHE_MAX) {
    const oldest = _windowStatsCache.keys().next().value;
    if (oldest !== undefined) _windowStatsCache.delete(oldest);
  }
}

function cloneTierWindowStats(stats) {
  if (!stats || typeof stats !== 'object') return stats;
  const tiers = {};
  for (const [k, v] of Object.entries(stats.tiers || {})) {
    tiers[k] = { ...v };
  }
  return { totalWords: stats.totalWords, tiers };
}

function hasModelLeadingWindowIndex(db) {
  if (!db || typeof db.prepare !== 'function') return false;
  try {
    const row = db
      .prepare(
        `SELECT name FROM sqlite_master
         WHERE type = 'index'
           AND tbl_name = 'echo_word_windows'
           AND name IN (?, 'idx_vec_windows_model_source')
         LIMIT 1`,
      )
      .get(MODEL_ONLY_WINDOW_INDEX_NAME);
    return Boolean(row && row.name);
  } catch {
    return false;
  }
}

function resolveFallbackWindowSourceIds(targetDb, metaDb = null) {
  const seen = new Set();
  const out = [];
  const addId = (raw) => {
    const s = String(raw || '').trim();
    if (s && !seen.has(s)) {
      seen.add(s);
      out.push(s);
    }
  };
  if (targetDb && tableExists(targetDb, 'echo_window_state')) {
    try {
      const rows = targetDb.prepare('SELECT DISTINCT echo_source_id FROM echo_window_state').all();
      for (const r of rows) addId(r && r.echo_source_id);
    } catch { /* ignore */ }
  }
  if (out.length === 0 && metaDb && metaDb !== targetDb && tableExists(metaDb, 'echo_window_state')) {
    try {
      const rows = metaDb.prepare('SELECT DISTINCT echo_source_id FROM echo_window_state').all();
      for (const r of rows) addId(r && r.echo_source_id);
    } catch { /* ignore */ }
  }
  if (out.length === 0 && metaDb && tableExists(metaDb, 'echo_index_sources')) {
    try {
      const rows = metaDb.prepare('SELECT echo_source_id FROM echo_index_sources').all();
      for (const r of rows) addId(r && r.echo_source_id);
    } catch { /* ignore */ }
  }
  if (out.length === 0 && targetDb && targetDb !== metaDb && tableExists(targetDb, 'echo_index_sources')) {
    try {
      const rows = targetDb.prepare('SELECT echo_source_id FROM echo_index_sources').all();
      for (const r of rows) addId(r && r.echo_source_id);
    } catch { /* ignore */ }
  }
  return out;
}

function collectWindowStatsFromSingleDb(targetDb, committedSourceIds, metaDb = null) {
  const perTier = {
    'bge-small-zh': { windowCount: 0, coveredWords: 0, modelKeys: [] },
    'qwen3-0.6b': { windowCount: 0, coveredWords: 0, modelKeys: [] },
    [ELASTIC_EMBEDDER_TIER_ID]: { windowCount: 0, coveredWords: 0, modelKeys: [] },
  };
  if (!targetDb || !tableExists(targetDb, 'echo_vector_models') || !tableExists(targetDb, 'echo_word_windows')) {
    return perTier;
  }
  let models = [];
  try {
    models = targetDb
      .prepare("SELECT model_key, model_id, dimension FROM echo_vector_models WHERE preprocess_spec LIKE '%sentence-window%' ORDER BY created_at DESC")
      .all();
  } catch {
    return perTier;
  }
  if (!models.length) return perTier;

  const effectiveSourceIds = Array.isArray(committedSourceIds) && committedSourceIds.length > 0
    ? committedSourceIds
    : resolveFallbackWindowSourceIds(targetDb, metaDb);
  const hasSources = effectiveSourceIds.length > 0;
  const canQueryModelOnly = !hasSources && hasModelLeadingWindowIndex(targetDb);

  const countBySourceStmt = hasSources
    ? targetDb.prepare('SELECT COUNT(*) AS n, COUNT(DISTINCT word_ord) AS w FROM echo_word_windows WHERE echo_source_id = ? AND model_key = ?')
    : null;
  const countAllStmt = canQueryModelOnly
    ? targetDb.prepare('SELECT COUNT(*) AS n, COUNT(DISTINCT word_ord) AS w FROM echo_word_windows WHERE model_key = ?')
    : null;
  const fallbackStateStmt = (!hasSources && !canQueryModelOnly && tableExists(targetDb, 'echo_window_state'))
    ? targetDb.prepare('SELECT COUNT(*) AS n FROM echo_window_state WHERE model_key = ? AND (revision > 0 OR rebuild_revision > 0)')
    : null;

  for (const m of models) {
    const tier = tierForWindowModel(m);
    if (!tier || !perTier[tier]) continue;
    const mk = String(m.model_key || '');
    if (!mk) continue;
    perTier[tier].modelKeys.push(mk);
    let winCount = 0;
    let wordCount = 0;
    try {
      if (hasSources) {
        for (const sid of effectiveSourceIds) {
          const r = countBySourceStmt.get(sid, mk);
          winCount += Number(r && r.n) || 0;
          wordCount += Number(r && r.w) || 0;
        }
      } else if (countAllStmt) {
        const r = countAllStmt.get(mk);
        winCount = Number(r && r.n) || 0;
        wordCount = Number(r && r.w) || 0;
      } else if (fallbackStateStmt) {
        // Legacy unmigrated DB without idx_echo_word_windows_model_only: never full-scan echo_word_windows!
        const r = fallbackStateStmt.get(mk);
        winCount = Number(r && r.n) || 0;
        wordCount = winCount;
      }
    } catch { /* ignore */ }
    // 同 tier 若存在多个历史 model_key，取覆盖最大的那个活跃模型统计（避免重复叠加）
    if (winCount > perTier[tier].windowCount) {
      perTier[tier].windowCount = winCount;
      perTier[tier].coveredWords = wordCount;
    }
  }
  return perTier;
}

/**
 * 极速只读查询某 tier 在 meta.sqlite / vectors.sqlite 中是否已有非空句窗向量（O(log N) 点查）。
 */
export function hasWindowVectorsForTier(dbOrStore, tier, { vectorDb = null, dimension=null, subtier=null } = {}) {
  const metaDb = unwrapDb(dbOrStore);
  if (!metaDb && !vectorDb) return false;
  const profile = getEmbedderProfile(tier);
  const effectiveDim = profile.tier === ELASTIC_EMBEDDER_TIER_ID ? (dimension || profile.dimension) : profile.dimension;

  const probeDbs = [];
  let ownedExt = null;
  try {
    if (vectorDb) {
      probeDbs.push(vectorDb);
    } else if (metaDb) {
      const vecPath = resolveVectorsDbForMetaDb(metaDb);
      if (vecPath) {
        try {
          ownedExt = openVectorsStore(vecPath, { readOnly: true });
          if (ownedExt && ownedExt.db) probeDbs.push(ownedExt.db);
        } catch { /* ignore */ }
      }
    }
    if (metaDb) probeDbs.push(metaDb);

    const cacheKey = [
      'hasVec',
      probeDbs.map(getDbCacheIdentity).join('|'),
      profile.tier,
      String(effectiveDim || ''),
      String(subtier || ''),
    ].join('::');
    const cached = readWindowStatsCache(cacheKey);
    if (cached !== undefined) return cached;

    let sourceIds = [];
    if (metaDb && tableExists(metaDb, 'echo_index_sources')) {
      try {
        sourceIds = metaDb
          .prepare("SELECT echo_source_id FROM echo_index_sources WHERE state = 'committed'")
          .all()
          .map((r) => String(r.echo_source_id))
          .filter(Boolean);
      } catch {
        sourceIds = [];
      }
    }

    let found = false;
    for (const pdb of probeDbs) {
      if (!tableExists(pdb, 'echo_vector_models') || !tableExists(pdb, 'echo_word_windows')) continue;
      let models = [];
      try {
        models = pdb
          .prepare(
            "SELECT model_key, model_id, model_revision, dimension FROM echo_vector_models WHERE dimension = ? AND preprocess_spec LIKE '%sentence-window%' ORDER BY created_at DESC",
          )
          .all(effectiveDim)
          .filter((m) => tierForWindowModel(m) === profile.tier && (profile.tier !== ELASTIC_EMBEDDER_TIER_ID || !subtier
            || String(m.model_revision || '').endsWith(':' + subtier)));
      } catch {
        continue;
      }
      if (!models.length) continue;

      const effectiveSourceIds = sourceIds.length > 0
        ? sourceIds
        : resolveFallbackWindowSourceIds(pdb, metaDb);
      const hasSources = effectiveSourceIds.length > 0;
      const canQueryModelOnly = !hasSources && hasModelLeadingWindowIndex(pdb);
      const bySourceStmt = hasSources
        ? pdb.prepare('SELECT 1 AS x FROM echo_word_windows WHERE echo_source_id = ? AND model_key = ? LIMIT 1')
        : null;
      const byModelOnlyStmt = canQueryModelOnly
        ? pdb.prepare('SELECT 1 AS x FROM echo_word_windows WHERE model_key = ? LIMIT 1')
        : null;
      const byWindowStateStmt = (!hasSources && !canQueryModelOnly && tableExists(pdb, 'echo_window_state'))
        ? pdb.prepare('SELECT 1 AS x FROM echo_window_state WHERE model_key = ? AND (revision > 0 OR rebuild_revision > 0) LIMIT 1')
        : null;

      for (const m of models) {
        const mk = String(m.model_key || '');
        if (!mk) continue;
        try {
          if (bySourceStmt) {
            for (const sid of effectiveSourceIds) {
              if (bySourceStmt.get(sid, mk)) {
                found = true;
                break;
              }
            }
          } else if (byModelOnlyStmt) {
            if (byModelOnlyStmt.get(mk)) found = true;
          } else if (byWindowStateStmt) {
            // Legacy unmigrated DB without idx_echo_word_windows_model_only: check echo_window_state metadata instead of scanning echo_word_windows
            if (byWindowStateStmt.get(mk)) found = true;
          }
        } catch { /* ignore */ }
        if (found) break;
      }
      if (found) break;
    }

    writeWindowStatsCache(cacheKey, found);
    return found;
  } finally {
    if (ownedExt) {
      try { ownedExt.close(); } catch {}
    }
  }
}

export function collectTierWindowStats(dbOrStore, { vectorDb = null } = {}) {
  const metaDb = unwrapDb(dbOrStore);
  const empty = {
    totalWords: 0,
    tiers: {
      'bge-small-zh': { windowCount: 0, coveredWords: 0, coveragePct: 0 },
      'qwen3-0.6b': { windowCount: 0, coveredWords: 0, coveragePct: 0 },
      [ELASTIC_EMBEDDER_TIER_ID]: { windowCount: 0, coveredWords: 0, coveragePct: 0 },
    },
  };
  if (!metaDb && !vectorDb) return empty;

  const probeDbs = [];
  let ownedExt = null;
  try {
    if (vectorDb) {
      probeDbs.push(vectorDb);
    } else if (metaDb) {
      const vecPath = resolveVectorsDbForMetaDb(metaDb);
      if (vecPath) {
        try {
          ownedExt = openVectorsStore(vecPath, { readOnly: true });
          if (ownedExt && ownedExt.db) probeDbs.push(ownedExt.db);
        } catch { /* ignore */ }
      }
    }
    if (metaDb) probeDbs.push(metaDb);

    const cacheKey = `tierStats::${probeDbs.map(getDbCacheIdentity).join('|')}`;
    const cached = readWindowStatsCache(cacheKey);
    if (cached !== undefined) return cloneTierWindowStats(cached);

    let committedSourceIds = [];
    let totalWords = 0;
    if (metaDb && tableExists(metaDb, 'echo_index_sources')) {
      try {
        const rows = metaDb
          .prepare("SELECT echo_source_id, words_count FROM echo_index_sources WHERE state = 'committed'")
          .all();
        for (const r of rows) {
          if (r.echo_source_id) committedSourceIds.push(String(r.echo_source_id));
          totalWords += Number(r.words_count) || 0;
        }
      } catch { /* ignore */ }
    }

    const best = {
      'bge-small-zh': { windowCount: 0, coveredWords: 0 },
      'qwen3-0.6b': { windowCount: 0, coveredWords: 0 },
      [ELASTIC_EMBEDDER_TIER_ID]: { windowCount: 0, coveredWords: 0 },
    };
    for (const pdb of probeDbs) {
      const part = collectWindowStatsFromSingleDb(pdb, committedSourceIds, metaDb);
      for (const tier of WINDOW_TIERS) {
        if (part[tier].windowCount > best[tier].windowCount) {
          best[tier].windowCount = part[tier].windowCount;
          best[tier].coveredWords = part[tier].coveredWords;
        }
      }
    }

    const tiers = {};
    for (const tier of WINDOW_TIERS) {
      const wc = best[tier].windowCount;
      const cw = best[tier].coveredWords;
      let pct = 0;
      if (wc > 0) {
        if (totalWords > 0) {
          pct = Math.min(100, Math.round((cw / totalWords) * 1000) / 10);
          if (pct === 0) pct = 0.1;
        } else {
          pct = 100;
        }
      }
      tiers[tier] = {
        windowCount: wc,
        coveredWords: cw,
        coveragePct: pct,
      };
    }

    const result = { totalWords, tiers };
    writeWindowStatsCache(cacheKey, result);
    return cloneTierWindowStats(result);
  } finally {
    if (ownedExt) {
      try { ownedExt.close(); } catch {}
    }
  }
}

// ── EchoEmbedderManager 主工厂 ───────────────────────────────────────────────

export function createEchoEmbedderManager({
  dataDir,
  modelsRoot = null,
  dbPath = null,
  resolveDbPath = null,
  fetchFn = globalThis.fetch,
  hardwareDetector = detectHardwareProfile,
  spawnFn = spawn,
  nodePath = process.execPath,
  windowVectorizeScriptPath = DEFAULT_WINDOW_VECTORIZE_SCRIPT,
  downloadTimeoutMs = DEFAULT_DOWNLOAD_TIMEOUT_MS,
  maxSingleFileBytes = MAX_SINGLE_MODEL_FILE_BYTES,
} = {}) {
  const resolvedDataDir = path.resolve(String(dataDir || '.'));
  const resolvedModelsRoot = modelsRoot ? path.resolve(String(modelsRoot)) : null;

  const downloader = createManagedModelDownloader({
    fetchFn,
    downloadTimeoutMs,
    maxSingleFileBytes,
    userAgent: 'AgentSoul-Embedder-Downloader/3.2.0',
    tierField: 'tier',
  });
  let activeBuildChild = null;

  const buildJob = {
    state: 'idle', // 'idle' | 'running' | 'completed' | 'failed'
    tier: null,
    pid: null,
    newestFirst: true,
    maxWords: 0,
    wordsScanned: 0,
    windowsWritten: 0,
    inDb: null,
    startedAt: null,
    finishedAt: null,
    exitCode: null,
    error: null,
    lastLine: null,
  };

  function snapshotDownload() {
    return downloader.snapshot();
  }

  function snapshotBuildJob() {
    return { ...buildJob };
  }

  function resolveCurrentDbPath(explicitDbPath = null) {
    if (explicitDbPath && String(explicitDbPath).trim()) return path.resolve(String(explicitDbPath).trim());
    if (typeof resolveDbPath === 'function') {
      try {
        const p = resolveDbPath();
        if (p && String(p).trim()) return path.resolve(String(p).trim());
      } catch { /* ignore */ }
    }
    if (dbPath && String(dbPath).trim()) return path.resolve(String(dbPath).trim());
    return null;
  }

  function inspectTier(tier, { subtier = null } = {}) {
    const profile = getEmbedderProfile(tier);
    const effectiveSubtier = subtier || (ELASTIC_SUBTIER_PROFILES[tier] ? tier : null);
    const resolvedDir = resolveEmbedderModelDir(profile.tier, {
      dataDir: resolvedDataDir,
      modelsRoot: resolvedModelsRoot,
      subtier: effectiveSubtier,
    });
    const installed = Boolean(resolvedDir && isEmbedderDirReady(resolvedDir, profile.tier, { subtier: effectiveSubtier }));
    let manifest = null;
    if (profile.tier === ELASTIC_EMBEDDER_TIER_ID) {
      manifest = installed
        ? readElasticManifest(resolvedDir)
        : loadElasticReleaseManifest({ dataDir: resolvedDataDir, modelsRoot: resolvedModelsRoot }).manifest;
    }
    const onnxFile = installed && profile.tier === ELASTIC_EMBEDDER_TIER_ID
      ? resolveElasticOnnxFile(resolvedDir, { subtier: effectiveSubtier, manifest })
      : profile.onnxFile;
    return {
      tier: profile.tier,
      ...(effectiveSubtier ? { subtier: effectiveSubtier } : {}),
      installed,
      bundled: Boolean(profile.bundled),
      modelDir: installed ? resolvedDir : null,
      installTargetDir: resolveEmbedderInstallDir(profile.tier, {
        dataDir: resolvedDataDir,
        modelsRoot: resolvedModelsRoot,
        ...(effectiveSubtier ? { subtier: effectiveSubtier } : {}),
      }),
      ...(profile.tier === ELASTIC_EMBEDDER_TIER_ID ? { manifest, onnxFile } : {}),
    };
  }

  function getSearchOptions(tier) {
    if (tier !== ELASTIC_EMBEDDER_TIER_ID && !ELASTIC_SUBTIER_PROFILES[tier]) return {};
    const pref = readEmbedderPreference(resolvedDataDir);
    const subtier = ELASTIC_SUBTIER_PROFILES[tier] ? tier : pref.elasticSubtier;
    const dimension = pref.dimension || ELASTIC_SUBTIER_PROFILES[subtier]?.dimension || null;
    return {...(subtier ? {subtier} : {}), ...(dimension ? {dimension} : {})};
  }

  function getActiveTier() {
    return readEmbedderPreference(resolvedDataDir).activeTier;
  }

  function configureElastic({ subtier, dimension = null, activate = false, db = null, dbPath: overrideDbPath = null } = {}) {
    const subProfile = getElasticSubtierProfile(subtier);
    const resolvedDim = dimension !== null && dimension !== undefined
      ? normalizeMatryoshkaDim(dimension, subProfile.dimension)
      : subProfile.dimension;
    const inst = inspectTier(ELASTIC_EMBEDDER_TIER_ID, { subtier: subProfile.id });
    const nextActiveTier = activate && inst.installed ? ELASTIC_EMBEDDER_TIER_ID : getActiveTier();
    const saved = writeEmbedderPreference(resolvedDataDir, nextActiveTier, {
      elasticSubtier: subProfile.id,
      dimension: resolvedDim,
    });
    return {
      ok: true,
      configured: true,
      activeTier: saved.activeTier,
      effectiveSearchTier: getEffectiveSearchTier(db, { dbPath: overrideDbPath }),
      elasticSubtier: saved.elasticSubtier,
      dimension: saved.dimension,
      installed: inst.installed,
      modelDir: inst.modelDir,
    };
  }

  /**
   * 决定当下检索实际生效的底座：
   *   - 仅当 activeTier === 'qwen3-0.6b' 或 'echo-qwen3-elastic'、已安装、且 meta.sqlite/vectors.sqlite 存在该底座非空句窗向量时返回对应底座；
   *   - 其余任意情况（未安装 / 向量尚未建出 / db 不可用）一律安全透明回落 'bge-small-zh'，零停机、零报错！
   */
  function getEffectiveSearchTier(dbOrStore = null, opts = {}) {
    const activeTier = getActiveTier();
    if (activeTier !== 'qwen3-0.6b' && activeTier !== ELASTIC_EMBEDDER_TIER_ID) return 'bge-small-zh';
    const spec = getSearchOptions(activeTier);
    const inst = inspectTier(activeTier,spec);
    if (!inst.installed) return 'bge-small-zh';

    const directDb = unwrapDb(dbOrStore);
    if (directDb) {
      try {
        return hasWindowVectorsForTier(directDb, activeTier, {...opts,...spec}) ? activeTier : 'bge-small-zh';
      } catch {
        return 'bge-small-zh';
      }
    }

    const p = resolveCurrentDbPath(opts && opts.dbPath);
    if (!p || !fs.existsSync(p)) return 'bge-small-zh';
    let st = null;
    try {
      st = openMetaStore({ path: p, mode: 'readonly' });
      return hasWindowVectorsForTier(st.db, activeTier, {...opts,...spec}) ? activeTier : 'bge-small-zh';
    } catch {
      return 'bge-small-zh';
    } finally {
      if (st) { try { st.close(); } catch {} }
    }
  }

  function startInstall({
    tier = 'qwen3-0.6b',
    subtier = null,
    elasticSubtier = null,
    useMirror = true,
    force = false,
    manifest = null,
    manifestPath = null,
    requireSha256 = false,
  } = {}) {
    const profile = getEmbedderProfile(tier);
    if (profile.tier === 'bge-small-zh') {
      return {
        ok: true,
        alreadyInstalled: true,
        tier: profile.tier,
        download: snapshotDownload(),
      };
    }

    if (downloader.isDownloading()) {
      return {
        ok: true,
        alreadyRunning: true,
        tier: downloader.getActiveTier(),
        download: snapshotDownload(),
      };
    }

    if (profile.tier === ELASTIC_EMBEDDER_TIER_ID) {
      const pref = readEmbedderPreference(resolvedDataDir);
      const rawSubtier = subtier
        || elasticSubtier
        || (ELASTIC_SUBTIER_PROFILES[tier] ? tier : null)
        || pref.elasticSubtier
        || 'tier-standard-int8';
      const subProfile = getElasticSubtierProfile(rawSubtier);
      const existing = inspectTier(ELASTIC_EMBEDDER_TIER_ID, { subtier: subProfile.id });
      if (existing.installed && !force) {
        downloader.markReady(subProfile.id);
        return {
          ok: true,
          alreadyInstalled: true,
          tier: ELASTIC_EMBEDDER_TIER_ID,
          subtier: subProfile.id,
          modelDir: existing.modelDir,
          download: snapshotDownload(),
        };
      }

      const plan = resolveElasticDownloadPlan(subProfile.id, {
        manifest,
        manifestPath,
        dataDir: resolvedDataDir,
        modelsRoot: resolvedModelsRoot,
        requireSha256: Boolean(requireSha256),
      });

      downloader.startBatch({
        tier: subProfile.id,
        targetDir: plan.targetDir,
        files: plan.files,
        useMirror: false,
        buildUrl: (f) => f.url,
        buildManifest: (fileRecords) => {
          const downloadedMeta = {};
          for (const r of fileRecords) {
            downloadedMeta[r.localPath] = {
              bytes: r.bytes,
              sha256: r.sha256,
              verifiedSha256: Boolean(r.verifiedSha256),
              url: r.url,
            };
          }
          return {
            tier: ELASTIC_EMBEDDER_TIER_ID,
            subtier: subProfile.id,
            modelId: plan.modelId,
            modelRevision: plan.modelRevision,
            releaseRepo: plan.releaseRepo,
            releaseTag: plan.releaseTag,
            layers: plan.layers,
            dimension: plan.dimension,
            dtype: plan.dtype,
            onnxFile: plan.onnxFile,
            installedAt: new Date().toISOString(),
            files: downloadedMeta,
          };
        },
        cancelMessage: '下载已取消',
      });

      return {
        ok: true,
        started: true,
        tier: ELASTIC_EMBEDDER_TIER_ID,
        subtier: subProfile.id,
        targetDir: plan.targetDir,
        releaseRepo: plan.releaseRepo,
        releaseTag: plan.releaseTag,
        download: snapshotDownload(),
      };
    }

    const existing = inspectTier(profile.tier);
    if (existing.installed && !force) {
      downloader.markReady(profile.tier);
      return {
        ok: true,
        alreadyInstalled: true,
        tier: profile.tier,
        download: snapshotDownload(),
      };
    }

    const targetDir = resolveEmbedderInstallDir(profile.tier, {
      dataDir: resolvedDataDir,
      modelsRoot: resolvedModelsRoot,
    });
    const files = profile.downloadFiles || [];

    downloader.startBatch({
      tier: profile.tier,
      targetDir,
      files,
      useMirror: Boolean(useMirror),
      buildUrl: (f) => buildEmbedderFileUrl(profile.tier, f.remotePath, { useMirror: Boolean(useMirror) }),
      buildManifest: (fileRecords) => {
        const downloadedMeta = {};
        for (const r of fileRecords) {
          downloadedMeta[r.localPath] = { bytes: r.bytes, sha256: r.sha256 };
        }
        return {
          tier: profile.tier,
          modelId: profile.modelId,
          dimension: profile.dimension,
          dtype: profile.dtype,
          useMirror: Boolean(useMirror),
          installedAt: new Date().toISOString(),
          files: downloadedMeta,
        };
      },
      cancelMessage: '下载已取消',
    });

    return {
      ok: true,
      started: true,
      tier: profile.tier,
      download: snapshotDownload(),
    };
  }

  function cancelDownload() {
    const res = downloader.cancel();
    return { ok: true, cancelled: Boolean(res.cancelled), download: snapshotDownload() };
  }

  function startWindowBuild({
    tier = null,
    dbPath: overrideDbPath = null,
    maxWords = 0,
    newestFirst = true,
  } = {}) {
    const targetTier = getEmbedderProfile(tier || getActiveTier()).tier;
    const spec = getSearchOptions(tier || targetTier);
    const inst = inspectTier(targetTier, spec);
    if (!inst.installed) {
      return {
        ok: false,
        started: false,
        code: 'MODEL_NOT_INSTALLED',
        tier: targetTier,
        message: `向量底座 ${targetTier} 尚未安装，请先下载安装后再构建句窗向量`,
        buildJob: snapshotBuildJob(),
      };
    }

    if (buildJob.state === 'running' && activeBuildChild) {
      return {
        ok: true,
        started: false,
        alreadyRunning: true,
        tier: buildJob.tier,
        message: `底座 ${buildJob.tier} 的句窗向量构建任务正在后台运行中`,
        buildJob: snapshotBuildJob(),
      };
    }

    const resolvedDb = resolveCurrentDbPath(overrideDbPath);
    if (!resolvedDb || !fs.existsSync(resolvedDb)) {
      return {
        ok: false,
        started: false,
        code: 'ECHO_INDEX_MISSING',
        tier: targetTier,
        message: 'ECHO 索引库（meta.sqlite）尚未建立，无法启动句窗向量构建',
        buildJob: snapshotBuildJob(),
      };
    }

    const cliArgs = [
      windowVectorizeScriptPath,
      '--yes-production',
      '--incremental',
      '--tier=' + targetTier,
    ];
    if (spec.subtier) cliArgs.push('--subtier='+spec.subtier);
    if (spec.dimension) cliArgs.push('--dimension='+spec.dimension);
    if (inst.modelDir) cliArgs.push('--model-dir='+inst.modelDir);
    if (newestFirst !== false) cliArgs.push('--newest-first');
    const cleanMaxWords = Number.isFinite(Number(maxWords)) && Number(maxWords) > 0 ? Math.floor(Number(maxWords)) : 0;
    if (cleanMaxWords > 0) cliArgs.push('--max-words', String(cleanMaxWords));
    cliArgs.push('--db', resolvedDb);

    const env = {
      ...process.env,
      AGENT_SOUL_DATA: resolvedDataDir,
      ECHO_EMBED_TIER: targetTier,
    };
    if (targetTier === 'qwen3-0.6b' && inst.modelDir) {
      env.ECHO_QWEN3_MODEL_DIR = inst.modelDir;
    } else if (targetTier === ELASTIC_EMBEDDER_TIER_ID && inst.modelDir) {
      env.ECHO_QWEN3_ELASTIC_DIR = inst.modelDir;
    }

    let child;
    try {
      child = spawnFn(nodePath, cliArgs, {
        windowsHide: true,
        stdio: ['ignore', 'pipe', 'pipe'],
        env,
      });
    } catch (err) {
      buildJob.state = 'failed';
      buildJob.tier = targetTier;
      buildJob.finishedAt = new Date().toISOString();
      buildJob.error = sanitizeErrorMessage(err);
      return {
        ok: false,
        started: false,
        code: 'WINDOW_BUILD_SPAWN_FAILED',
        tier: targetTier,
        message: buildJob.error,
        buildJob: snapshotBuildJob(),
      };
    }

    activeBuildChild = child;
    buildJob.state = 'running';
    buildJob.tier = targetTier;
    buildJob.pid = child && Number.isInteger(child.pid) ? child.pid : null;
    buildJob.newestFirst = newestFirst !== false;
    buildJob.maxWords = cleanMaxWords;
    buildJob.wordsScanned = 0;
    buildJob.windowsWritten = 0;
    buildJob.inDb = null;
    buildJob.startedAt = new Date().toISOString();
    buildJob.finishedAt = null;
    buildJob.exitCode = null;
    buildJob.error = null;
    buildJob.lastLine = null;

    let outBuf = '';
    let errBuf = '';
    if (child.stdout && typeof child.stdout.on === 'function') {
      child.stdout.on('data', (chunk) => {
        const text = chunk.toString('utf8');
        outBuf = (outBuf + text).slice(-65536);
        const lines = text.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
        for (const line of lines) {
          buildJob.lastLine = line.slice(0, 200);
          const m = /words=(\d+)\s+windows=(\d+)/.exec(line);
          if (m) {
            buildJob.wordsScanned = Number(m[1]) || buildJob.wordsScanned;
            buildJob.windowsWritten = Number(m[2]) || buildJob.windowsWritten;
          }
          if (line.startsWith('{') && line.endsWith('}')) {
            try {
              const summary = JSON.parse(line);
              if (Number.isFinite(Number(summary.wordsScanned))) buildJob.wordsScanned = Number(summary.wordsScanned);
              if (Number.isFinite(Number(summary.windowsWritten))) buildJob.windowsWritten = Number(summary.windowsWritten);
              if (Number.isFinite(Number(summary.inDb))) buildJob.inDb = Number(summary.inDb);
            } catch { /* ignore */ }
          }
        }
      });
    }
    if (child.stderr && typeof child.stderr.on === 'function') {
      child.stderr.on('data', (chunk) => {
        errBuf = (errBuf + chunk.toString('utf8')).slice(-8192);
      });
    }
    const finalizeBuild = (code, err) => {
      if (activeBuildChild === child) activeBuildChild = null;
      buildJob.pid = null;
      buildJob.exitCode = typeof code === 'number' ? code : (err ? 1 : 0);
      buildJob.finishedAt = new Date().toISOString();
      if (err || (typeof code === 'number' && code !== 0)) {
        buildJob.state = 'failed';
        buildJob.error = sanitizeErrorMessage(err || errBuf.trim() || `exit code ${code}`);
      } else {
        buildJob.state = 'completed';
        buildJob.error = null;
      }
    };
    if (typeof child.on === 'function') {
      child.on('error', (err) => finalizeBuild(1, err));
      child.on('close', (code) => finalizeBuild(code, null));
    }

    return {
      ok: true,
      started: true,
      tier: targetTier,
      message: `已在后台启动 ${targetTier} 句窗向量构建（优先最新对话）`,
      buildJob: snapshotBuildJob(),
    };
  }

  function activateTier({
    tier,
    startBuild = false,
    db = null,
    dbPath: overrideDbPath = null,
    maxWords = 0,
    newestFirst = true,
  } = {}) {
    const profile = getEmbedderProfile(tier);
    const spec = getSearchOptions(tier);
    const inst = inspectTier(profile.tier,spec);
    if (!inst.installed) {
      return {
        ok: false,
        code: 'MODEL_NOT_INSTALLED',
        error: `底座 ${profile.tier} 尚未安装，无法激活`,
        activeTier: getActiveTier(),
        effectiveSearchTier: getEffectiveSearchTier(db, { dbPath: overrideDbPath }),
        buildStarted: false,
      };
    }

    writeEmbedderPreference(resolvedDataDir, profile.tier, {...(spec.subtier ? {elasticSubtier:spec.subtier} : {}),dimension:spec.dimension});

    let buildStarted = false;
    let buildResult = null;
    if (startBuild) {
      buildResult = startWindowBuild({
        tier: profile.tier,
        dbPath: overrideDbPath,
        maxWords,
        newestFirst,
      });
      buildStarted = Boolean(buildResult && buildResult.started);
    }

    const effectiveSearchTier = getEffectiveSearchTier(db, { dbPath: overrideDbPath });
    return {
      ok: true,
      activeTier: profile.tier,
      effectiveSearchTier,
      buildStarted,
      ...(buildResult ? { buildJob: buildResult.buildJob } : {}),
    };
  }

  async function getStatus({ db = null, dbPath: overrideDbPath = null, vectorDb = null, forceRefreshHardware = false } = {}) {
    const hardware = await hardwareDetector({ forceRefresh: Boolean(forceRefreshHardware) });
    const recommendation = recommendEmbedderTier(hardware);
    const activeTier = getActiveTier();

    let ownedStore = null;
    let metaDb = unwrapDb(db);
    if (!metaDb) {
      const p = resolveCurrentDbPath(overrideDbPath);
      if (p && fs.existsSync(p)) {
        try {
          ownedStore = openMetaStore({ path: p, mode: 'readonly' });
          metaDb = ownedStore.db;
        } catch {
          metaDb = null;
        }
      }
    }

    let stats;
    let effectiveSearchTier;
    try {
      stats = collectTierWindowStats(metaDb, { vectorDb });
      effectiveSearchTier = getEffectiveSearchTier(metaDb, { vectorDb, dbPath: overrideDbPath });
    } finally {
      if (ownedStore) {
        try { ownedStore.close(); } catch {}
      }
    }

    const tiers = EMBEDDER_TIER_IDS.map((t) => {
      const profile = EMBEDDER_PROFILES[t];
      const inst = inspectTier(t);
      const st = (stats && stats.tiers && stats.tiers[t]) || { windowCount: 0, coveragePct: 0 };
      return {
        tier: profile.tier,
        modelId: profile.modelId,
        displayName: profile.displayName,
        dimension: profile.dimension,
        approxSizeMb: profile.approxSizeMb,
        installed: inst.installed,
        active: activeTier === profile.tier,
        bundled: Boolean(profile.bundled),
        windowCount: st.windowCount,
        coveragePct: st.coveragePct,
      };
    });

    const pref = readEmbedderPreference(resolvedDataDir);
    const elasticRec = recommendation.elasticRecommendation || recommendElasticEmbedderTier(hardware);
    const selectedElasticSubtier = pref.elasticSubtier || elasticRec.subtier;
    const selectedElasticDim = pref.dimension || (ELASTIC_SUBTIER_PROFILES[selectedElasticSubtier] && ELASTIC_SUBTIER_PROFILES[selectedElasticSubtier].dimension) || elasticRec.dimension;
    const elasticInst = inspectTier(ELASTIC_EMBEDDER_TIER_ID, { subtier: selectedElasticSubtier });
    const elasticSubtiers = ELASTIC_SUBTIER_IDS.map((id) => {
      const sp = ELASTIC_SUBTIER_PROFILES[id];
      const subInst = inspectTier(ELASTIC_EMBEDDER_TIER_ID, { subtier: id });
      return {
        id: sp.id,
        displayName: sp.displayName,
        shortName: sp.shortName,
        layers: sp.layers,
        dtype: sp.dtype,
        dimension: sp.dimension,
        approxSizeMb: sp.approxSizeMb,
        sizeHint: sp.sizeHint,
        recommendedFor: sp.recommendedFor,
        tagline: sp.tagline,
        recommended: elasticRec.subtier === id,
        selected: selectedElasticSubtier === id,
        installed: subInst.installed,
      };
    });

    return {
      ok: true,
      activeTier,
      effectiveSearchTier,
      recommendedTier: recommendation.recommendedTier,
      recommendation,
      hardware,
      tiers,
      elastic: {
        family: ELASTIC_EMBEDDER_TIER_ID,
        displayName: EMBEDDER_PROFILES[ELASTIC_EMBEDDER_TIER_ID].displayName,
        installed: elasticInst.installed,
        active: activeTier === ELASTIC_EMBEDDER_TIER_ID,
        selectedSubtier: selectedElasticSubtier,
        selectedDimension: selectedElasticDim,
        windowCount: stats?.tiers?.[ELASTIC_EMBEDDER_TIER_ID]?.windowCount ?? 0,
        coveragePct: stats?.tiers?.[ELASTIC_EMBEDDER_TIER_ID]?.coveragePct ?? 0,
        recommendedSubtier: elasticRec.subtier,
        recommendedDimension: elasticRec.dimension,
        recommendation: elasticRec,
        modelDir: elasticInst.modelDir,
        installTargetDir: elasticInst.installTargetDir,
        manifest: elasticInst.manifest || null,
        supportedDims: [...ELASTIC_MATRYOSHKA_DIMS],
        subtiers: elasticSubtiers,
      },
      download: snapshotDownload(),
      buildJob: snapshotBuildJob(),
    };
  }

  function close() {
    downloader.cancel();
    if (activeBuildChild && typeof activeBuildChild.kill === 'function') {
      try { activeBuildChild.kill(); } catch {}
      activeBuildChild = null;
    }
  }

  return {
    dataDir: resolvedDataDir,
    modelsRoot: resolvedModelsRoot,
    getActiveTier,
    getSearchOptions,
    getEffectiveSearchTier,
    inspectTier,
    getStatus,
    startInstall,
    cancelDownload,
    waitForActiveDownload: () => downloader.waitForActive(),
    activateTier,
    configureElastic,
    startWindowBuild,
    getDownloadProgress: snapshotDownload,
    getBuildJob: snapshotBuildJob,
    close,
  };
}

const _managersByDataDir = new Map();

export function getDefaultEmbedderManager(dataDir, opts = {}) {
  const key = path.resolve(String(dataDir || '.'));
  if (!opts.fresh && _managersByDataDir.has(key)) {
    return _managersByDataDir.get(key);
  }
  const mgr = createEchoEmbedderManager({ dataDir: key, ...opts });
  if (!opts.fresh) _managersByDataDir.set(key, mgr);
  return mgr;
}

export default {
  recommendEmbedderTier,
  recommendElasticEmbedderTier,
  embedderPreferencePath,
  readEmbedderPreference,
  writeEmbedderPreference,
  buildEmbedderFileUrl,
  loadElasticReleaseManifest,
  resolveElasticDownloadPlan,
  hasWindowVectorsForTier,
  collectTierWindowStats,
  clearWindowStatsCache,
  createEchoEmbedderManager,
  getDefaultEmbedderManager,
};
