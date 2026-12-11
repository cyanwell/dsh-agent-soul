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
import { fileURLToPath } from 'node:url';
import {
  EMBEDDER_PROFILES,
  EMBEDDER_TIER_IDS,
  DEFAULT_EMBEDDER_TIER,
  getEmbedderProfile,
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
  buildWhitelistedHfFileUrl,
  createManagedModelDownloader,
  sanitizeErrorMessage,
} from '../db/model-downloader.mjs';
import { resolveVectorsDbForMetaDb, openVectorsStore } from '../db/vectors-store.mjs';
import { openMetaStore } from '../db/index.mjs';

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
 * 4 GB+ 独显或 16 GB+ 内存推荐旗舰底座 'qwen3-0.6b'，其余推荐内置轻量底座 'bge-small-zh'。
 */
export function recommendEmbedderTier(hw) {
  const h = hw && typeof hw === 'object' ? hw : {};
  const cpuCores = Number.isFinite(Number(h.cpuCores)) ? Math.max(0, Math.floor(Number(h.cpuCores))) : 0;
  const totalRamGb = Number.isFinite(Number(h.totalRamGb)) ? Math.max(0, Number(h.totalRamGb)) : 0;
  const hasDiscreteGpu = Boolean(h.hasDiscreteGpu);
  const gpuVramMb = Number.isFinite(Number(h.gpuVramMb)) ? Math.max(0, Math.round(Number(h.gpuVramMb))) : 0;
  const gpuName = typeof h.gpuName === 'string' && h.gpuName.trim() ? h.gpuName.trim().slice(0, 96) : null;
  const summary = h.summary || formatHardwareSummary({ cpuCores, totalRamGb, hasDiscreteGpu, gpuVramMb, gpuName });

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
  };
}

// ── 偏好持久化（<dataDir>/echo-embedder.json）────────────────────────────────

export function embedderPreferencePath(dataDir) {
  return path.join(path.resolve(String(dataDir || '.')), PREF_FILENAME);
}

export function readEmbedderPreference(dataDir) {
  if (!dataDir) {
    return { activeTier: DEFAULT_EMBEDDER_TIER, updatedAt: null, exists: false };
  }
  const fp = embedderPreferencePath(dataDir);
  try {
    if (!fs.existsSync(fp)) {
      return { activeTier: DEFAULT_EMBEDDER_TIER, updatedAt: null, exists: false };
    }
    const raw = JSON.parse(fs.readFileSync(fp, 'utf8'));
    const tier = raw && EMBEDDER_PROFILES[raw.activeTier] ? raw.activeTier : DEFAULT_EMBEDDER_TIER;
    return {
      activeTier: tier,
      updatedAt: raw && typeof raw.updatedAt === 'string' ? raw.updatedAt : null,
      exists: true,
    };
  } catch {
    return { activeTier: DEFAULT_EMBEDDER_TIER, updatedAt: null, exists: false };
  }
}

export function writeEmbedderPreference(dataDir, activeTier) {
  const profile = getEmbedderProfile(activeTier);
  const fp = embedderPreferencePath(dataDir);
  const payload = {
    activeTier: profile.tier,
    updatedAt: new Date().toISOString(),
  };
  atomicWriteJson(fp, payload);
  return payload;
}

// ── 下载 URL 白名单与重定向安全校验 ──────────────────────────────────────────

export function buildEmbedderFileUrl(tier, remotePath, { useMirror = true } = {}) {
  const profile = getEmbedderProfile(tier);
  if (profile.tier !== 'qwen3-0.6b') {
    throw Object.assign(new Error(`档位 ${profile.tier} 已内置，无需在线下载`), { code: 'TIER_NOT_DOWNLOADABLE' });
  }
  return buildWhitelistedHfFileUrl(profile.modelId, remotePath, { useMirror });
}

// ── 索引快速统计：每个 tier 的句窗向量数量与覆盖率（纯覆盖索引，绝不扫正文）──

function classifyModelRowToTier(row) {
  if (!row) return null;
  const modelId = String(row.model_id || '').toLowerCase();
  const dim = Number(row.dimension || 0);
  if (modelId.includes('qwen3') || dim === 1024) return 'qwen3-0.6b';
  if (modelId.includes('bge-small-zh') || dim === 512) return 'bge-small-zh';
  return null;
}

function collectWindowStatsFromSingleDb(targetDb, committedSourceIds) {
  const perTier = {
    'bge-small-zh': { windowCount: 0, coveredWords: 0, modelKeys: [] },
    'qwen3-0.6b': { windowCount: 0, coveredWords: 0, modelKeys: [] },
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

  const hasSources = Array.isArray(committedSourceIds) && committedSourceIds.length > 0;
  const countBySourceStmt = hasSources
    ? targetDb.prepare('SELECT COUNT(*) AS n, COUNT(DISTINCT word_ord) AS w FROM echo_word_windows WHERE echo_source_id = ? AND model_key = ?')
    : null;
  const countAllStmt = !hasSources
    ? targetDb.prepare('SELECT COUNT(*) AS n, COUNT(DISTINCT word_ord) AS w FROM echo_word_windows WHERE model_key = ?')
    : null;

  for (const m of models) {
    const tier = classifyModelRowToTier(m);
    if (!tier || !perTier[tier]) continue;
    const mk = String(m.model_key || '');
    if (!mk) continue;
    perTier[tier].modelKeys.push(mk);
    let winCount = 0;
    let wordCount = 0;
    try {
      if (hasSources) {
        for (const sid of committedSourceIds) {
          const r = countBySourceStmt.get(sid, mk);
          winCount += Number(r && r.n) || 0;
          wordCount += Number(r && r.w) || 0;
        }
      } else {
        const r = countAllStmt.get(mk);
        winCount = Number(r && r.n) || 0;
        wordCount = Number(r && r.w) || 0;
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
export function hasWindowVectorsForTier(dbOrStore, tier, { vectorDb = null } = {}) {
  const metaDb = unwrapDb(dbOrStore);
  if (!metaDb && !vectorDb) return false;
  const profile = getEmbedderProfile(tier);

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

    for (const pdb of probeDbs) {
      if (!tableExists(pdb, 'echo_vector_models') || !tableExists(pdb, 'echo_word_windows')) continue;
      let models = [];
      try {
        models = pdb
          .prepare(
            "SELECT model_key FROM echo_vector_models WHERE dimension = ? AND preprocess_spec LIKE '%sentence-window%' ORDER BY created_at DESC",
          )
          .all(profile.dimension);
      } catch {
        continue;
      }
      for (const m of models) {
        const mk = String(m.model_key || '');
        if (!mk) continue;
        try {
          if (sourceIds.length > 0) {
            const stmt = pdb.prepare('SELECT 1 AS x FROM echo_word_windows WHERE echo_source_id = ? AND model_key = ? LIMIT 1');
            for (const sid of sourceIds) {
              if (stmt.get(sid, mk)) return true;
            }
          } else {
            const hit = pdb.prepare('SELECT 1 AS x FROM echo_word_windows WHERE model_key = ? LIMIT 1').get(mk);
            if (hit) return true;
          }
        } catch { /* ignore */ }
      }
    }
    return false;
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
    },
  };
  if (!metaDb && !vectorDb) return empty;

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

    const best = {
      'bge-small-zh': { windowCount: 0, coveredWords: 0 },
      'qwen3-0.6b': { windowCount: 0, coveredWords: 0 },
    };
    for (const pdb of probeDbs) {
      const part = collectWindowStatsFromSingleDb(pdb, committedSourceIds);
      for (const tier of EMBEDDER_TIER_IDS) {
        if (part[tier].windowCount > best[tier].windowCount) {
          best[tier].windowCount = part[tier].windowCount;
          best[tier].coveredWords = part[tier].coveredWords;
        }
      }
    }

    const tiers = {};
    for (const tier of EMBEDDER_TIER_IDS) {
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

    return { totalWords, tiers };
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

  function inspectTier(tier) {
    const profile = getEmbedderProfile(tier);
    const resolvedDir = resolveEmbedderModelDir(profile.tier, {
      dataDir: resolvedDataDir,
      modelsRoot: resolvedModelsRoot,
    });
    const installed = Boolean(resolvedDir && isEmbedderDirReady(resolvedDir, profile.tier));
    return {
      tier: profile.tier,
      installed,
      bundled: Boolean(profile.bundled),
      modelDir: installed ? resolvedDir : null,
      installTargetDir: resolveEmbedderInstallDir(profile.tier, {
        dataDir: resolvedDataDir,
        modelsRoot: resolvedModelsRoot,
      }),
    };
  }

  function getActiveTier() {
    return readEmbedderPreference(resolvedDataDir).activeTier;
  }

  /**
   * 决定当下检索实际生效的底座：
   *   - 仅当 activeTier === 'qwen3-0.6b'、已安装、且 meta.sqlite/vectors.sqlite 存在该底座非空句窗向量时返回 'qwen3-0.6b'；
   *   - 其余任意情况（未安装 / 1024d 向量尚未建出 / db 不可用）一律安全透明回落 'bge-small-zh'，零停机、零报错！
   */
  function getEffectiveSearchTier(dbOrStore = null, opts = {}) {
    const activeTier = getActiveTier();
    if (activeTier !== 'qwen3-0.6b') return 'bge-small-zh';
    const inst = inspectTier('qwen3-0.6b');
    if (!inst.installed) return 'bge-small-zh';

    const directDb = unwrapDb(dbOrStore);
    if (directDb) {
      try {
        return hasWindowVectorsForTier(directDb, 'qwen3-0.6b', opts) ? 'qwen3-0.6b' : 'bge-small-zh';
      } catch {
        return 'bge-small-zh';
      }
    }

    const p = resolveCurrentDbPath(opts && opts.dbPath);
    if (!p || !fs.existsSync(p)) return 'bge-small-zh';
    let st = null;
    try {
      st = openMetaStore({ path: p, mode: 'readonly' });
      return hasWindowVectorsForTier(st.db, 'qwen3-0.6b', opts) ? 'qwen3-0.6b' : 'bge-small-zh';
    } catch {
      return 'bge-small-zh';
    } finally {
      if (st) { try { st.close(); } catch {} }
    }
  }

  function startInstall({ tier = 'qwen3-0.6b', useMirror = true, force = false } = {}) {
    const profile = getEmbedderProfile(tier);
    if (profile.tier !== 'qwen3-0.6b') {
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
    const inst = inspectTier(targetTier);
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
    const inst = inspectTier(profile.tier);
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

    writeEmbedderPreference(resolvedDataDir, profile.tier);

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

    return {
      ok: true,
      activeTier,
      effectiveSearchTier,
      recommendedTier: recommendation.recommendedTier,
      recommendation,
      hardware,
      tiers,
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
    getEffectiveSearchTier,
    inspectTier,
    getStatus,
    startInstall,
    cancelDownload,
    waitForActiveDownload: () => downloader.waitForActive(),
    activateTier,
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
  embedderPreferencePath,
  readEmbedderPreference,
  writeEmbedderPreference,
  buildEmbedderFileUrl,
  hasWindowVectorsForTier,
  collectTierWindowStats,
  createEchoEmbedderManager,
  getDefaultEmbedderManager,
};
