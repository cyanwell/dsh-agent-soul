#!/usr/bin/env node
// Local BGE embedding adapter. It accepts caller-supplied text only and never reads a memory corpus.
import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { getSharedCpuWorkerPool, normalizeVectorsBatchSync } from '../src/runtime/cpu-worker-pool.mjs';

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
const MODEL_ID = 'BAAI/bge-small-zh-v1.5';
const MODEL_REVISION = 'local-bundled-unpinned';
const TRANSFORMERS_VERSION = 'runtime-package-metadata';
const DIM = 512;
const QUERY_PREFIX = '为这个句子生成表示以用于检索相关文章：';

export const DEFAULT_EMBEDDER_TIER = 'bge-small-zh';
export const EMBEDDER_TIER_IDS = Object.freeze(['bge-small-zh', 'qwen3-0.6b']);
export const ELASTIC_EMBEDDER_TIER_ID = 'echo-qwen3-elastic';
export const ELASTIC_MATRYOSHKA_DIMS = Object.freeze([1024, 512, 256, 128]);
export const ELASTIC_SUBTIER_IDS = Object.freeze([
  'tier-mobile-lite',
  'tier-balanced-q4',
  'tier-standard-int8',
  'tier-flagship-fp16',
]);

export const ELASTIC_SUBTIER_PROFILES = Object.freeze({
  'tier-mobile-lite': Object.freeze({
    id: 'tier-mobile-lite',
    displayName: '轻快省电档 · 14L INT8 (256d)',
    shortName: '14L · INT8 · 256d',
    layers: 14,
    dtype: 'int8',
    dimension: 256,
    approxSizeMb: 310,
    sizeHint: '~310 MB',
    onnxCandidates: Object.freeze(['onnx/model_14l_int8.onnx', 'onnx/model_int8.onnx', 'onnx/model_quantized.onnx', 'onnx/model.onnx']),
    recommendedFor: '轻薄本 / 核显 / 内存 < 8 GB',
    tagline: '极速省内存，低配设备也能流畅语义检索',
  }),
  'tier-balanced-q4': Object.freeze({
    id: 'tier-balanced-q4',
    displayName: '均衡主力档 · 28L Q4/INT8 (512d)',
    shortName: '28L · Q4/INT8 · 512d',
    layers: 28,
    dtype: 'q4',
    dimension: 512,
    approxSizeMb: 450,
    sizeHint: '~330–600 MB',
    onnxCandidates: Object.freeze(['onnx/model_q4.onnx', 'onnx/model_q4f16.onnx', 'onnx/model_int8.onnx', 'onnx/model.onnx']),
    recommendedFor: '主流笔记本 / 8–15 GB 内存',
    tagline: '体积与精度兼得，日常办公与编码主力档位',
  }),
  'tier-standard-int8': Object.freeze({
    id: 'tier-standard-int8',
    displayName: '标准高精度 · 28L INT8 (1024d)',
    shortName: '28L · INT8 · 1024d',
    layers: 28,
    dtype: 'int8',
    dimension: 1024,
    approxSizeMb: 600,
    sizeHint: '~600 MB',
    onnxCandidates: Object.freeze(['onnx/model_int8.onnx', 'onnx/model_quantized.onnx', 'onnx/model.onnx']),
    recommendedFor: '16 GB+ 内存 或 4–7 GB 独显',
    tagline: '完整 28 层 + 1024 维满血精度，中高端电脑首选',
  }),
  'tier-flagship-fp16': Object.freeze({
    id: 'tier-flagship-fp16',
    displayName: '旗舰全精度 · 28L FP16 (1024d)',
    shortName: '28L · FP16 · 1024d',
    layers: 28,
    dtype: 'fp16',
    dimension: 1024,
    approxSizeMb: 1200,
    sizeHint: '~1.2 GB',
    onnxCandidates: Object.freeze(['onnx/model_fp16.onnx', 'onnx/model.onnx', 'onnx/model_int8.onnx']),
    recommendedFor: '≥ 8 GB 独立显卡工作站',
    tagline: 'GPU 全精度加速，最高语义保真度',
  }),
});

export const EMBEDDER_PROFILES = Object.freeze({
  'bge-small-zh': Object.freeze({
    tier: 'bge-small-zh',
    modelId: 'BAAI/bge-small-zh-v1.5',
    modelRevision: 'local-bundled-unpinned',
    dirName: 'bge-small-zh',
    onnxFile: 'onnx/model_quantized.onnx',
    dimension: 512,
    dtype: 'q8',
    pooling: 'mean',
    normalized: true,
    queryPrefix: '为这个句子生成表示以用于检索相关文章：',
    documentPrefix: '',
    maxInputChars: 1000,
    truncation: 'slice-code-units-before-tokenization',
    displayName: '轻量内置 · BGE-small-zh (512d)',
    approxSizeMb: 24,
    contextTokens: 512,
    bundled: true,
    requiredFiles: Object.freeze(['onnx/model_quantized.onnx', 'tokenizer.json', 'config.json']),
  }),
  'qwen3-0.6b': Object.freeze({
    tier: 'qwen3-0.6b',
    modelId: 'onnx-community/Qwen3-Embedding-0.6B-ONNX',
    modelRevision: 'local-ondemand-int8',
    dirName: 'qwen3-embedding-0.6b',
    onnxFile: 'onnx/model_int8.onnx',
    dimension: 1024,
    dtype: 'int8',
    pooling: 'last_token',
    normalized: true,
    queryPrefix: 'Instruct: Given a query, retrieve relevant passages\nQuery: ',
    documentPrefix: '',
    maxInputChars: 1500,
    truncation: 'slice-code-units-before-tokenization',
    displayName: '旗舰语义 · Qwen3-Embedding-0.6B (1024d · INT8)',
    approxSizeMb: 615,
    contextTokens: 32768,
    bundled: false,
    requiredFiles: Object.freeze(['onnx/model_int8.onnx', 'tokenizer.json', 'config.json']),
    downloadFiles: Object.freeze([
      Object.freeze({ remotePath: 'config.json', localPath: 'config.json', approxBytes: 4 * 1024, required: true }),
      Object.freeze({ remotePath: 'tokenizer.json', localPath: 'tokenizer.json', approxBytes: 11 * 1024 * 1024, required: true }),
      Object.freeze({ remotePath: 'tokenizer_config.json', localPath: 'tokenizer_config.json', approxBytes: 16 * 1024, required: false }),
      Object.freeze({ remotePath: 'onnx/model_int8.onnx', localPath: 'onnx/model_int8.onnx', approxBytes: 604 * 1024 * 1024, required: true }),
    ]),
  }),
  'echo-qwen3-elastic': Object.freeze({
    tier: 'echo-qwen3-elastic',
    modelId: 'agentsoul/ECHO-Qwen3-Elastic-ONNX',
    modelRevision: 'local-elastic-matryoshka',
    dirName: 'echo-qwen3-elastic',
    onnxFile: 'onnx/model_int8.onnx',
    dimension: 1024,
    supportedDims: ELASTIC_MATRYOSHKA_DIMS,
    matryoshka: true,
    dtype: 'int8',
    pooling: 'last_token',
    normalized: true,
    queryPrefix: 'Instruct: Given a query, retrieve relevant passages\nQuery: ',
    documentPrefix: '',
    maxInputChars: 1500,
    truncation: 'slice-code-units-before-tokenization',
    displayName: '硬件自适应 · ECHO-Qwen3-Elastic (128d–1024d)',
    approxSizeMb: 600,
    contextTokens: 32768,
    bundled: false,
    requiredFiles: Object.freeze(['tokenizer.json', 'config.json']),
    subtiers: ELASTIC_SUBTIER_PROFILES,
  }),
});

export const EMBEDDER_TIERS = EMBEDDER_PROFILES;

export function normalizeMatryoshkaDim(dim, fallback = 1024) {
  if (dim === undefined || dim === null || dim === '') return fallback;
  const n = Number(dim);
  if (Number.isInteger(n) && ELASTIC_MATRYOSHKA_DIMS.includes(n)) return n;
  const err = new Error('不支持的 Matryoshka 维度：' + String(dim) + '（仅支持 1024 / 512 / 256 / 128）');
  err.code = 'INVALID_MATRYOSHKA_DIM';
  throw err;
}

/**
 * Matryoshka 维度截断 + L2 重新归一化：
 * 在 last_token pooling 之后取前 targetDim 维并严格归一化为单位向量（|norm - 1| < 1e-5）。
 */
export function truncateAndNormalizeMatryoshka(sourceVector, targetDim) {
  if (!sourceVector || typeof sourceVector.length !== 'number' || sourceVector.length === 0) {
    throw new TypeError('sourceVector must be a non-empty typed array or array');
  }
  const dim = normalizeMatryoshkaDim(targetDim, sourceVector.length);
  if (dim > sourceVector.length) {
    const err = new Error(`MATRYOSHKA_DIM_EXCEEDS_SOURCE: requested ${dim} > source ${sourceVector.length}`);
    err.code = 'EMBED_DIMENSION_MISMATCH';
    throw err;
  }
  const out = new Float32Array(dim);
  let normSq = 0;
  for (let i = 0; i < dim; i += 1) {
    const v = Number(sourceVector[i]);
    if (!Number.isFinite(v)) throw new Error('EMBED_NONFINITE');
    out[i] = v;
    normSq += v * v;
  }
  const norm = Math.sqrt(normSq);
  if (!Number.isFinite(norm) || norm <= 1e-12) {
    throw new Error('EMBED_ZERO_NORM');
  }
  for (let i = 0; i < dim; i += 1) {
    out[i] = out[i] / norm;
  }
  return out;
}

/**
 * Batch L2 normalization routed through the bounded CpuWorkerPool for large
 * batches and a zero-extra-allocation TypedArray fast path for small batches.
 */
export async function normalizeVectorsBatch(data, dim, options = {}) {
  const rowCount = options.rowCount !== undefined ? options.rowCount : Math.floor(data.length / dim);
  if (options.syncOnly === true) {
    return normalizeVectorsBatchSync({
      data,
      dim,
      rowCount,
      targetDim: options.targetDim ?? dim,
      checkUnitNorm: Boolean(options.checkUnitNorm),
      unitNormTolerance: options.unitNormTolerance ?? 0.02,
    });
  }
  const pool = options.pool || getSharedCpuWorkerPool();
  return pool.normalizeVectorsBatch({
    data,
    dim,
    rowCount,
    targetDim: options.targetDim ?? dim,
    checkUnitNorm: Boolean(options.checkUnitNorm),
    unitNormTolerance: options.unitNormTolerance ?? 0.02,
    transferInput: Boolean(options.transferInput),
    shardCount: options.shardCount,
    timeoutMs: options.timeoutMs,
    signal: options.signal || null,
    forceWorker: Boolean(options.forceWorker),
  });
}

export function truncateAndNormalizeMatryoshkaBatch(data, sourceDim, targetDim, options = {}) {
  const dim = normalizeMatryoshkaDim(targetDim, sourceDim);
  if (dim > sourceDim) {
    const err = new Error(`MATRYOSHKA_DIM_EXCEEDS_SOURCE: requested ${dim} > source ${sourceDim}`);
    err.code = 'EMBED_DIMENSION_MISMATCH';
    throw err;
  }
  return normalizeVectorsBatch(data, sourceDim, { ...options, targetDim: dim, checkUnitNorm: false });
}

export function getElasticSubtierProfile(subtier = 'tier-balanced-q4') {
  const key = String(subtier || 'tier-balanced-q4').trim();
  const sub = ELASTIC_SUBTIER_PROFILES[key];
  if (!sub) {
    const err = new Error('不支持的 ECHO-Qwen3-Elastic 子档位：' + key);
    err.code = 'UNKNOWN_ELASTIC_SUBTIER';
    throw err;
  }
  return sub;
}

export function readElasticManifest(dir) {
  if (!dir || typeof dir !== 'string') return null;
  const abs = path.resolve(dir);
  const candidates = [
    path.join(abs, 'elastic_manifest.json'),
    path.join(path.dirname(abs), 'elastic_manifest.json'),
  ];
  for (const fp of candidates) {
    try {
      if (!fs.existsSync(fp)) continue;
      const raw = JSON.parse(fs.readFileSync(fp, 'utf8').replace(/^\ufeff/, ''));
      if (raw && typeof raw === 'object') return raw;
    } catch { /* next */ }
  }
  return null;
}

export function resolveElasticManifestPath({ dataDir = null, modelsRoot = null, modelDir = null, releaseOnly = false } = {}) {
  const candidates = [];
  const push = (p) => {
    if (!p || typeof p !== 'string' || !p.trim()) return;
    const abs = path.resolve(p.trim());
    if (!candidates.includes(abs)) candidates.push(abs);
  };
  if (modelDir) {
    push(path.join(String(modelDir), 'elastic_manifest.json'));
    push(path.join(path.dirname(path.resolve(String(modelDir))), 'elastic_manifest.json'));
  }
  // The download catalogue and the model selected for local inference are
  // distinct contracts. A locally trained model need not list public assets.
  if (modelsRoot) push(path.join(String(modelsRoot), 'echo-qwen3-elastic', 'elastic_manifest.json'));
  if (!releaseOnly && process.env.ECHO_QWEN3_ELASTIC_DIR) {
    push(path.join(process.env.ECHO_QWEN3_ELASTIC_DIR, 'elastic_manifest.json'));
    push(path.join(path.dirname(path.resolve(process.env.ECHO_QWEN3_ELASTIC_DIR)), 'elastic_manifest.json'));
  }
  if (!releaseOnly) push(path.join(path.dirname(DEFAULT_MODEL_DIR), 'echo-qwen3-elastic', 'elastic_manifest.json'));
  push(path.resolve(HERE, '..', 'models', 'echo-qwen3-elastic', 'elastic_manifest.json'));
  push(path.resolve(HERE, '..', '..', 'models', 'echo-qwen3-elastic', 'elastic_manifest.json'));
  push(path.resolve(HERE, '..', '..', '..', 'models', 'echo-qwen3-elastic', 'elastic_manifest.json'));
  if (dataDir) push(path.join(String(dataDir), 'models', 'embedder', 'echo-qwen3-elastic', 'elastic_manifest.json'));

  for (const fp of candidates) {
    try {
      if (fs.statSync(fp).isFile()) return fp;
    } catch { /* next */ }
  }
  return null;
}

function resolveElasticOnnxFileInSingleDir(absDir, { subtier = null, manifest = null } = {}) {
  const mf = manifest || readElasticManifest(absDir);
  const candidates = [];
  const push = (rel) => {
    if (!rel || typeof rel !== 'string') return;
    const clean = rel.trim().replace(/^[/\\]+/, '');
    if (clean && !clean.includes('..') && !candidates.includes(clean)) candidates.push(clean);
  };
  if (mf && mf.tiers && subtier && mf.tiers[subtier]) {
    push(mf.tiers[subtier].onnxFile);
    push(mf.tiers[subtier].fallbackOnnxFile);
  }
  if (subtier && ELASTIC_SUBTIER_PROFILES[subtier]) {
    for (const c of ELASTIC_SUBTIER_PROFILES[subtier].onnxCandidates) push(c);
  }
  if (mf && mf.tiers && mf.defaultSubtier && mf.tiers[mf.defaultSubtier]) {
    push(mf.tiers[mf.defaultSubtier].onnxFile);
  }
  for (const fallback of ['onnx/model_int8.onnx', 'onnx/model_q4.onnx', 'onnx/model_14l_int8.onnx', 'onnx/model_fp16.onnx', 'onnx/model_quantized.onnx', 'onnx/model.onnx']) {
    push(fallback);
  }
  for (const rel of candidates) {
    try {
      const st = fs.statSync(path.join(absDir, rel));
      if (st.isFile() && st.size > 0) return rel;
    } catch { /* next */ }
  }
  return null;
}

function isElasticSingleDirReady(absDir, { subtier = null, manifest = null } = {}) {
  const profile = EMBEDDER_PROFILES[ELASTIC_EMBEDDER_TIER_ID];
  for (const rel of profile.requiredFiles) {
    try {
      const st = fs.statSync(path.join(absDir, rel));
      if (!st.isFile() || st.size <= 0) return false;
    } catch {
      return false;
    }
  }
  return Boolean(resolveElasticOnnxFileInSingleDir(absDir, { subtier, manifest }));
}

export function resolveElasticOnnxFile(dir, { subtier = null, manifest = null } = {}) {
  const abs = path.resolve(String(dir || '.'));
  const mf = manifest || readElasticManifest(abs);
  if (subtier && ELASTIC_SUBTIER_PROFILES[subtier]) {
    const subDir = path.join(abs, subtier);
    const subHit = resolveElasticOnnxFileInSingleDir(subDir, { subtier, manifest: mf });
    if (subHit) return `${subtier}/${subHit}`.replace(/\\/g, '/');
  }
  const direct = resolveElasticOnnxFileInSingleDir(abs, { subtier, manifest: mf });
  if (direct) return direct;
  if (!subtier) {
    const order = [];
    if (mf && mf.defaultSubtier && ELASTIC_SUBTIER_PROFILES[mf.defaultSubtier]) order.push(mf.defaultSubtier);
    for (const id of ELASTIC_SUBTIER_IDS) {
      if (!order.includes(id)) order.push(id);
    }
    for (const st of order) {
      const subHit = resolveElasticOnnxFileInSingleDir(path.join(abs, st), { subtier: st, manifest: mf });
      if (subHit) return `${st}/${subHit}`.replace(/\\/g, '/');
    }
  }
  return null;
}

export function resolvePipelineOnnxOptions(onnxRelPath, fallbackDtype = 'int8') {
  const base = path.basename(String(onnxRelPath || 'model.onnx'), '.onnx');
  if (base === 'model_int8') return { dtype: 'int8', model_file_name: 'model' };
  if (base === 'model_fp16') return { dtype: 'fp16', model_file_name: 'model' };
  if (base === 'model_q4') return { dtype: 'q4', model_file_name: 'model' };
  if (base === 'model_q4f16') return { dtype: 'q4f16', model_file_name: 'model' };
  if (base === 'model_quantized') return { dtype: 'q8', model_file_name: 'model' };
  if (base === 'model') return { dtype: 'fp32', model_file_name: 'model' };
  return { dtype: 'fp32', model_file_name: base || fallbackDtype };
}

export function getEmbedderProfile(tier = DEFAULT_EMBEDDER_TIER) {
  const key = String(tier || DEFAULT_EMBEDDER_TIER).trim();
  if (ELASTIC_SUBTIER_PROFILES[key]) {
    return EMBEDDER_PROFILES[ELASTIC_EMBEDDER_TIER_ID];
  }
  const profile = EMBEDDER_PROFILES[key];
  if (!profile) {
    const err = new Error('不支持的 Embedding 档位：' + key);
    err.code = 'UNKNOWN_EMBEDDER_TIER';
    throw err;
  }
  return profile;
}
// ★★ 2026-11-17（开发者：「向量层，包括向量模型也要嵌入程序，不然用户安装也是没有的」）：
//   模型随程序走，**不再指向某个开发仓库**。候选顺序（先到先用）：
//     ① 调用方显式给 modelDir / 环境变量 ECHO_BGE_MODEL_DIR（部署者可覆盖）
//     ② <程序根>/models/bge-small-zh —— 随程序分发的那份（相对路径，可移植）
//   旧默认 '<DshHome>-tools/dsh-agent-soul/...' 是开发机死路径，一律不再作为默认值。
//
// ★★★ 2026-11-18 修：注释说「<程序根>/models」，实现却只往上走一层。
//   这个文件在 <根>/app/<版本>/tools/ 下，所以 '../models' 解析成
//   <根>/app/<版本>/models —— **差了一层**。而 make-dist 把模型装在 <根>/models。
//   症状是「文件明明在包里，一调就说没有」：
//     Error: ENOENT ... \app\1.0.65\models\bge-small-zh\onnx\model_quantized.onnx
//   这个错一直没暴露，是因为本机开发时模型在仓库根的 models/ 下，恰好被别的路径命中了。
//   现在按「由近到远」列全候选，并且**按 onnx 文件是否存在**来选，不靠猜层级：
//     ① 调用方 / 环境变量
//     ② <根>/app/<版本>/models   （跟版本走的放法，某些部署可能这么装）
//     ③ <根>/models              （当前发布包的放法：模型跨版本共享，不按版本复制一份）
const HERE = path.dirname(fileURLToPath(import.meta.url));   // …/app/<版本>/tools
function modelDirCandidates() {
  // 明写三层，比用 repeat 拼路径好读，也不会因为 '.' 的个数算错而静默跑到别处。
  return [
    path.resolve(HERE, '..', 'models', 'bge-small-zh'),          // ① <根>/app/<版本>/models（跟版本走）
    path.resolve(HERE, '..', '..', 'models', 'bge-small-zh'),    // ② <根>/app/models（中间层，历史可能）
    path.resolve(HERE, '..', '..', '..', 'models', 'bge-small-zh'), // ③ <根>/models ← 当前发布包就是这里
  ];
}
function pickModelDir() {
  const cands = modelDirCandidates();
  for (const d of cands) {
    try { if (fs.existsSync(path.join(d, 'onnx', 'model_quantized.onnx'))) return d; } catch { /* 换下一个 */ }
  }
  // 都不在就回最后一个（<根>/models），错误信息里会显示最可能的那个路径。
  return cands[cands.length - 1];
}
const DEFAULT_MODEL_DIR = pickModelDir();
/**
 * ★ 2026-11-20：把这个解析结果**导出**。
 *   起因：echo-vectorize-production.mjs 自己拼了一条 path.dirname(import.meta.url)/../models，
 *   在开发树里碰巧对了（<RepoRoot>/tools/../models），可一旦跟着载荷部署到
 *   <根>/app/1.0.67/tools/../models —— 那一层**没有模型**（包把模型放在 <根>/models）。
 *   症状会是「开发能跑、装完说没有」。这里的三候选解析本来就是为此写的，让调用方共用同一份。
 */
export { DEFAULT_MODEL_DIR };

export function isEmbedderDirReady(dir, tier = DEFAULT_EMBEDDER_TIER, opts = {}) {
  if (!dir || typeof dir !== 'string') return false;
  const profile = getEmbedderProfile(tier);
  const abs = path.resolve(dir);
  if (profile.tier === ELASTIC_EMBEDDER_TIER_ID) {
    const subtier = opts && opts.subtier ? opts.subtier : (ELASTIC_SUBTIER_PROFILES[tier] ? tier : null);
    const mf = readElasticManifest(abs);
    if (subtier && ELASTIC_SUBTIER_PROFILES[subtier]) {
      const subDir = path.join(abs, subtier);
      if (isElasticSingleDirReady(subDir, { subtier, manifest: mf })) return true;
      if (isElasticSingleDirReady(abs, { subtier, manifest: mf })) return true;
      return false;
    }
    if (isElasticSingleDirReady(abs, { subtier: null, manifest: mf })) return true;
    for (const st of ELASTIC_SUBTIER_IDS) {
      if (isElasticSingleDirReady(path.join(abs, st), { subtier: st, manifest: mf })) return true;
    }
    return false;
  }
  for (const rel of profile.requiredFiles) {
    try {
      const st = fs.statSync(path.join(abs, rel));
      if (!st.isFile() || st.size <= 0) return false;
    } catch {
      return false;
    }
  }
  return true;
}

export function resolveEmbedderInstallDir(tier = DEFAULT_EMBEDDER_TIER, { dataDir = null, modelsRoot = null, subtier = null } = {}) {
  const profile = getEmbedderProfile(tier);
  let baseDir;
  if (modelsRoot && String(modelsRoot).trim()) {
    baseDir = path.resolve(String(modelsRoot).trim(), profile.dirName);
  } else if (dataDir && String(dataDir).trim()) {
    baseDir = path.resolve(String(dataDir).trim(), 'models', 'embedder', profile.dirName);
  } else {
    baseDir = path.resolve(path.dirname(DEFAULT_MODEL_DIR), profile.dirName);
  }
  if (profile.tier === ELASTIC_EMBEDDER_TIER_ID) {
    const effectiveSubtier = subtier || (ELASTIC_SUBTIER_PROFILES[tier] ? tier : null);
    if (effectiveSubtier) {
      const cleanSub = getElasticSubtierProfile(effectiveSubtier).id;
      return path.join(baseDir, cleanSub);
    }
  }
  return baseDir;
}

export function resolveEmbedderModelDir(tier = DEFAULT_EMBEDDER_TIER, { dataDir = null, modelsRoot = null, modelDir = null, subtier = null } = {}) {
  const profile = getEmbedderProfile(tier);
  const candidates = [];
  const push = (p) => {
    if (!p || typeof p !== 'string' || !p.trim()) return;
    const abs = path.resolve(p.trim());
    if (!candidates.includes(abs)) candidates.push(abs);
  };

  if (profile.tier === 'bge-small-zh') {
    push(modelDir);
    push(process.env.ECHO_BGE_MODEL_DIR);
    if (modelsRoot) push(path.join(String(modelsRoot), profile.dirName));
    for (const c of modelDirCandidates()) push(c);
    if (dataDir) push(path.join(String(dataDir), 'models', 'embedder', profile.dirName));
    for (const cand of candidates) {
      if (isEmbedderDirReady(cand, 'bge-small-zh')) return cand;
    }
    return DEFAULT_MODEL_DIR;
  }

  if (profile.tier === ELASTIC_EMBEDDER_TIER_ID) {
    const effectiveSubtier = subtier || (ELASTIC_SUBTIER_PROFILES[tier] ? tier : null);
    push(modelDir);
    // A just-installed public tier must win over an unrelated process default.
    // A caller explicitly supplying modelDir still selects its local model.
    if (modelsRoot) push(path.join(String(modelsRoot), profile.dirName));
    push(process.env.ECHO_QWEN3_ELASTIC_DIR);
    push(path.join(path.dirname(DEFAULT_MODEL_DIR), profile.dirName));
    push(path.resolve(HERE, '..', 'models', profile.dirName));
    push(path.resolve(HERE, '..', '..', 'models', profile.dirName));
    push(path.resolve(HERE, '..', '..', '..', 'models', profile.dirName));
    if (dataDir) push(path.join(String(dataDir), 'models', 'embedder', profile.dirName));
    for (const cand of candidates) {
      const mf = readElasticManifest(cand);
      if (effectiveSubtier && ELASTIC_SUBTIER_PROFILES[effectiveSubtier]) {
        const subDir = path.join(cand, effectiveSubtier);
        if (isElasticSingleDirReady(subDir, { subtier: effectiveSubtier, manifest: mf })) return subDir;
        if (isElasticSingleDirReady(cand, { subtier: effectiveSubtier, manifest: mf })) return cand;
      } else {
        if (isElasticSingleDirReady(cand, { subtier: null, manifest: mf })) return cand;
        const order = [];
        if (mf && mf.defaultSubtier && ELASTIC_SUBTIER_PROFILES[mf.defaultSubtier]) order.push(mf.defaultSubtier);
        for (const st of ELASTIC_SUBTIER_IDS) {
          if (!order.includes(st)) order.push(st);
        }
        for (const st of order) {
          const subDir = path.join(cand, st);
          if (isElasticSingleDirReady(subDir, { subtier: st, manifest: mf })) return subDir;
        }
      }
    }
    return null;
  }

  // qwen3-0.6b 按优先级探测：显式 → 环境变量 → modelsRoot → <installRoot>/models → <dataDir>/models/embedder
  push(modelDir);
  push(process.env.ECHO_QWEN3_MODEL_DIR);
  if (modelsRoot) push(path.join(String(modelsRoot), profile.dirName));
  push(path.join(path.dirname(DEFAULT_MODEL_DIR), profile.dirName));
  push(path.resolve(HERE, '..', 'models', profile.dirName));
  push(path.resolve(HERE, '..', '..', 'models', profile.dirName));
  push(path.resolve(HERE, '..', '..', '..', 'models', profile.dirName));
  if (dataDir) push(path.join(String(dataDir), 'models', 'embedder', profile.dirName));

  for (const cand of candidates) {
    if (isEmbedderDirReady(cand, profile.tier)) return cand;
  }
  return null;
}

export function buildEmbedderFingerprint({
  tier = DEFAULT_EMBEDDER_TIER,
  modelDir,
  modelBytes,
  tokenizerBytes,
  configBytes,
  transformersVersion = TRANSFORMERS_VERSION,
  dimension = null,
  dtype = null,
  modelId = null,
  modelRevision = null,
  queryPrefix = null,
  elasticSubtier = null,
}) {
  const profile = getEmbedderProfile(tier);
  const resolvedDim = dimension !== null && dimension !== undefined
    ? normalizeMatryoshkaDim(dimension, profile.dimension)
    : profile.dimension;
  const resolvedDtype = dtype || profile.dtype;
  return Object.freeze({
    modelId: modelId || profile.modelId,
    modelRevision: modelRevision || (elasticSubtier ? `${profile.modelRevision}:${elasticSubtier}` : profile.modelRevision),
    transformersVersion,
    modelSha256: sha256(modelBytes),
    tokenizerSha256: sha256(tokenizerBytes),
    configSha256: sha256(configBytes),
    dimension: resolvedDim,
    dtype: resolvedDtype,
    pooling: profile.pooling,
    normalized: profile.normalized,
    queryPrefix: queryPrefix !== null && queryPrefix !== undefined ? queryPrefix : profile.queryPrefix,
    documentPrefix: profile.documentPrefix,
    maxInputChars: profile.maxInputChars,
    truncation: profile.truncation,
    ...(elasticSubtier ? { elasticSubtier } : {}),
  });
}

export function buildVectorSpecFromFingerprint(fp, opts = {}) {
  const pre = {
    queryPrefix: fp.queryPrefix,
    documentPrefix: fp.documentPrefix,
    maxInputChars: fp.maxInputChars,
    truncation: fp.truncation,
  };
  if (opts && opts.granularity) pre.granularity = opts.granularity;
  if (opts && Number.isFinite(Number(opts.targetChars))) pre.targetChars = Number(opts.targetChars);
  if (opts && Number.isFinite(Number(opts.maxChars))) pre.maxChars = Number(opts.maxChars);
  if (opts && typeof opts.includeInjected === 'boolean') pre.includeInjected = opts.includeInjected;
  return {
    modelId: fp.modelId,
    revision: fp.modelRevision,
    modelSha256: fp.modelSha256,
    tokenizerSpec: JSON.stringify({ sha256: fp.tokenizerSha256, configSha256: fp.configSha256 }),
    preprocessSpec: JSON.stringify(pre),
    poolingSpec: JSON.stringify({ pooling: fp.pooling, dtype: fp.dtype }),
    normalize: fp.normalized,
    dimension: fp.dimension,
    maxSeqLength: fp.maxInputChars,
  };
}

export function buildModelFingerprint({ modelDir, modelBytes, tokenizerBytes, configBytes, transformersVersion = TRANSFORMERS_VERSION }) {
  return buildEmbedderFingerprint({
    tier: 'bge-small-zh',
    modelDir,
    modelBytes,
    tokenizerBytes,
    configBytes,
    transformersVersion,
  });
}

function assertFingerprint(actual, expected) {
  if (!expected || typeof expected !== 'object') throw new TypeError('expectedModelFingerprint is required');
  for (const key of ['modelId','modelRevision','transformersVersion','modelSha256','tokenizerSha256','configSha256','dimension','dtype','pooling','normalized','queryPrefix','documentPrefix','maxInputChars','truncation']) {
    if (actual[key] !== expected[key]) throw new Error('MODEL_FINGERPRINT_MISMATCH:' + key);
  }
}

function isOnnxPlatformBindingError(err, platform, arch) {
  const msg = String((err && err.message) || err || '');
  const code = String((err && err.code) || '');
  if (/onnxruntime_binding\.node/i.test(msg)) return true;
  if (/bin[\\/]+napi-v\d+[\\/]/i.test(msg)) return true;
  if (/onnxruntime-node/i.test(msg) && (/cannot find module|err_dlopen_failed|dlopen|unsupported|incompatible|not a valid win32/i.test(msg) || code === 'MODULE_NOT_FOUND' || code === 'ERR_DLOPEN_FAILED')) return true;
  if (code === 'ERR_DLOPEN_FAILED' && /onnx/i.test(msg)) return true;
  if ((platform !== 'win32' || arch !== 'x64') && /onnx|napi-v\d+|dlopen|wrong elf class|mach-o|glibc_/i.test(msg)) return true;
  return false;
}

/**
 * 将晦涩的 ONNX Runtime 原生绑定缺失/跨平台加载异常转换为人可读错误（code = MODEL_PLATFORM_UNSUPPORTED）。
 * 若不属于平台绑定问题则原样返回原错误。
 */
export function classifyOnnxLoadError(err, env = {}) {
  const platform = String(env.platform || process.platform);
  const arch = String(env.arch || process.arch);
  if (!isOnnxPlatformBindingError(err, platform, arch)) return err;
  const wrapped = new Error(
    '当前运行环境（' + platform + '/' + arch + '）缺少对应平台的 ONNX Runtime 原生绑定（onnxruntime_binding.node）。' +
    '当前便携包内置仅携带 win32/x64 原生绑定；非该平台建议切换使用 ECHO FTS 全文检索或图记忆检索，或在模型目录补齐对应平台的 onnxruntime-node 绑定。'
  );
  wrapped.code = 'MODEL_PLATFORM_UNSUPPORTED';
  wrapped.platform = platform;
  wrapped.arch = arch;
  wrapped.cause = err;
  return wrapped;
}

export async function createBgeEmbedder(options = {}) {
  const runtimePlatform = String(options.platform || process.platform);
  const runtimeArch = String(options.arch || process.arch);
  const modelDir = path.resolve(options.modelDir || process.env.ECHO_BGE_MODEL_DIR || DEFAULT_MODEL_DIR);
  const expected = options.expectedModelFingerprint;
  const modelPath = path.join(modelDir, 'onnx', 'model_quantized.onnx');
  const tokenizerPath = path.join(modelDir, 'tokenizer.json');
  const configPath = path.join(modelDir, 'config.json');
  const fileReader = options.readModelFile || ((p) => fs.readFileSync(p));
  const [modelBytes, tokenizerBytes, configBytes] = [modelPath, tokenizerPath, configPath].map((p) => fileReader(p));
  const { createRequire } = await import('node:module');
  const require = createRequire(path.join(modelDir, 'package.json'));
  let transformersVersion = options.transformersVersion || null;
  if (options.pipelineFactory && transformersVersion) {
    // Deterministic tests inject a fake runtime and an explicit version.
  } else {
    const transformersEntry = options.transformersEntry || require.resolve('@huggingface/transformers');
    let packageDir = path.dirname(transformersEntry);
    while (path.basename(packageDir) !== 'transformers') { const parent = path.dirname(packageDir); if (parent === packageDir) throw new Error('TRANSFORMERS_PACKAGE_ROOT_NOT_FOUND'); packageDir = parent; }
    transformersVersion = JSON.parse(fileReader(path.join(packageDir, 'package.json')).toString('utf8')).version;
  }
  const actual = buildModelFingerprint({ modelDir, modelBytes, tokenizerBytes, configBytes, transformersVersion });
  assertFingerprint(actual, expected);

  // ★★★ 2026-11-18 03:00 重测并改默认（开发者：「向量模型完完全全可以跑在GPU上呀」）：
  //   device 决定用哪个执行后端。判据：**Windows 默认 GPU（DirectML），起不来才退回 CPU；非 Windows 默认 CPU**。
  //   · 'dml'  = DirectML（Windows 上任意 DX12 显卡，本机 RTX 2070 Max-Q）
  //   · 'cuda' = 需要 CUDA 版 onnxruntime（本机装的是普通版，不走这条）
  //   · 'cpu'  = 兜底（无显卡 / 驱动异常 / 非 Windows / 显式指定）
  //
  //   ── 测法（要复现就照这个抄，别只看结论）─────────────────────────
  //   24 条真实长文本（从 echo_words 取 length(text)>=900，各截到 1000 字），
  //   dtype q8，pooling mean，normalize true，batch=8，先跑一批预热不计时，
  //   生产向量化任务全部停掉，同一台机器前后紧挨着测。
  //   探针脚本：<RepoRoot>/_bench_embed.mjs（一次性，不入包）
  //
  //   ┌────────┬────────┬────────┬──────┐
  //   │ device │ ms/条  │ 条/秒  │ 相对 │
  //   ├────────┼────────┼────────┼──────┤
  //   │ cpu    │ 339.3  │  2.95  │  1×  │
  //   │ dml    │  53.0  │ 18.87  │ 6.4× │
  //   └────────┴────────┴────────┴──────┘
  //   **结论：这台机器上 GPU 快 6.4 倍。**
  //
  //   ★★★ 这里原本写着「CPU 更快，GPU 全面落后」，还附了一张 256 条 /
  //   117.8ms 的表 —— 那是**错的**（合 0.46ms/条，比这台机器物理上能做到的
  //   快了两个数量级；来源不明，多半是把短文本或缓存命中当成长文本记的）。
  //   我照它把默认值定成了 cpu，于是拿 3% 的算力去跑 26.6 万条向量。
  //   **教训不是「我算错了」，是「实测」两个字本身不构成证据** —— 要看测法：
  //   条数、文本长度、batch、有没有预热、有没有别的任务在抢 CPU，
  //   缺一样，数字就不可比。
  //
  //   ── 设备差异会不会污染向量？实测（同 8 条文本，cpu / dml 各算一次）──
  //     余弦 0.99938 ~ 0.99955，最大分量差 5.45e-3。
  //   ⇒ 这是浮点累积顺序的噪声，**不是语义差异**，不改变检索排序。
  //   ⇒ 所以 device **不写进 model_key / preprocessSpec**：读写两侧不必锁死同一块
  //     显卡，换台机器或换块卡仍然读同一批向量。真正决定向量身份的是
  //     模型 + tokenizer + 预处理 + 池化 + 归一化 —— 那些已经在 spec 里锁死了。
  //   ⇒ 反过来的边界也要说清：哪天换成 fp32、换模型或改预处理，
  //     modelSha256 / preprocessSpec 会变，**那才是必须重新向量化的分界**。
  const defaultDevice = runtimePlatform === 'win32' ? 'dml' : 'cpu';
  const wantDevice = options.device || process.env.ECHO_EMBED_DEVICE || defaultDevice;
  let deviceNote = '';
  const makePipeline = options.pipelineFactory || (async () => {
    let transformersMod;
    try {
      transformersMod = require('@huggingface/transformers');
    } catch (err) {
      throw classifyOnnxLoadError(err, { platform: runtimePlatform, arch: runtimeArch });
    }
    const { pipeline, env } = transformersMod;
    env.allowRemoteModels = false;
    env.allowLocalModels = true;
    env.localModelPath = modelDir;
    env.useBrowserCache = false;
    const build = (dev) => pipeline('feature-extraction', modelDir, { dtype: 'q8', device: dev });
    if (wantDevice === 'cpu') {
      deviceNote = runtimePlatform === 'win32' ? 'cpu(显式指定)' : 'cpu(' + runtimePlatform + '/' + runtimeArch + ')';
      try {
        return await build('cpu');
      } catch (err) {
        throw classifyOnnxLoadError(err, { platform: runtimePlatform, arch: runtimeArch });
      }
    }
    try {
      const pipe = await build(wantDevice);
      deviceNote = wantDevice;
      return pipe;
    } catch (err) {
      const classified = classifyOnnxLoadError(err, { platform: runtimePlatform, arch: runtimeArch });
      if (classified !== err && classified.code === 'MODEL_PLATFORM_UNSUPPORTED') throw classified;
      // ★ 退回 CPU 必须是**响亮的**：静默退回 = 用户以为在用显卡，实际在跑 CPU。
      deviceNote = 'cpu(回退：' + wantDevice + ' 起不来 —— ' + String((err && err.message) || err).slice(0, 120) + ')';
      try {
        return await build('cpu');
      } catch (cpuErr) {
        throw classifyOnnxLoadError(cpuErr, { platform: runtimePlatform, arch: runtimeArch });
      }
    }
  });
  let pipe;
  try {
    pipe = await makePipeline({ modelDir, dtype: 'q8', fingerprint: actual });
  } catch (err) {
    throw classifyOnnxLoadError(err, { platform: runtimePlatform, arch: runtimeArch });
  }
  let disposed = false;
  let disposePromise = null;
  function dispose() {
    if (disposePromise) return disposePromise;
    disposed = true;
    const current = pipe;
    pipe = null;
    disposePromise = (async () => {
      if (!current) return;
      if (typeof current.dispose === 'function') {
        await current.dispose();
      } else if (typeof current.release === 'function') {
        await current.release();
      } else {
        if (current.model && typeof current.model.dispose === 'function') {
          await current.model.dispose();
        }
        const sessions = current.model && current.model.sessions;
        if (sessions && typeof sessions === 'object') {
          for (const sess of Object.values(sessions)) {
            if (sess && typeof sess.release === 'function') await sess.release();
            else if (sess && typeof sess.dispose === 'function') await sess.dispose();
          }
        }
      }
    })();
    return disposePromise;
  }
  // 后端如实上报（调用方可据此判断「到底有没有在用显卡」）。

  const configuredMaxBatchSize = Number.isInteger(options.maxBatchSize) && options.maxBatchSize > 0
    ? options.maxBatchSize
    : 0;

  async function embedSingleBatch(batchTexts, kind) {
    const prepared = batchTexts.map((text) => {
      const cut = text.length > actual.maxInputChars ? text.slice(0, actual.maxInputChars) : text;
      return kind === 'query' ? QUERY_PREFIX + cut : cut;
    });
    const out = await pipe(prepared, { pooling: 'mean', normalize: true });
    const dim = out.dims[out.dims.length - 1];
    if (dim !== DIM || out.data.length !== batchTexts.length * DIM) throw new Error('EMBED_DIMENSION_MISMATCH');
    const results = new Array(batchTexts.length);
    const usePool = ArrayBuffer.isView(out.data) && batchTexts.length * DIM >= 128 * 1024;
    if (usePool) {
      const flat = await getSharedCpuWorkerPool().normalizeVectorsBatch({
        data: out.data,
        dim: DIM,
        rowCount: batchTexts.length,
        targetDim: DIM,
        checkUnitNorm: true,
        unitNormTolerance: 0.02,
      });
      for (let i = 0; i < batchTexts.length; i += 1) {
        results[i] = {
          vector: flat.subarray(i * DIM, (i + 1) * DIM),
          kind,
          modelFingerprint: actual,
          inputSha256: sha256(Buffer.from(prepared[i], 'utf8')),
        };
      }
      return results;
    }
    const isF32 = out.data instanceof Float32Array;
    for (let i = 0; i < batchTexts.length; i += 1) {
      const off = i * DIM;
      const vector = new Float32Array(DIM);
      if (isF32) vector.set(out.data.subarray(off, off + DIM));
      else {
        for (let j = 0; j < DIM; j += 1) vector[j] = out.data[off + j];
      }
      let normSq = 0;
      for (let j = 0; j < DIM; j += 1) {
        const v = vector[j];
        if (!Number.isFinite(v)) throw new Error('EMBED_NONFINITE');
        normSq += v * v;
      }
      if (Math.abs(Math.sqrt(normSq) - 1) > 0.02) throw new Error('EMBED_NOT_NORMALIZED');
      results[i] = { vector, kind, modelFingerprint: actual, inputSha256: sha256(Buffer.from(prepared[i], 'utf8')) };
    }
    return results;
  }

  async function embed(texts, kind) {
    if (disposed || !pipe) throw new Error('EMBEDDER_DISPOSED');
    if (!Array.isArray(texts) || texts.length === 0 || texts.some((x) => typeof x !== 'string' || !x.trim())) throw new TypeError('texts must be a non-empty array of non-blank strings');
    if (kind !== 'query' && kind !== 'document') throw new TypeError("kind must be 'query' or 'document'");
    if (!configuredMaxBatchSize || texts.length <= configuredMaxBatchSize) {
      return embedSingleBatch(texts, kind);
    }
    const all = new Array(texts.length);
    for (let start = 0; start < texts.length; start += configuredMaxBatchSize) {
      if (disposed || !pipe) throw new Error('EMBEDDER_DISPOSED');
      const chunk = texts.slice(start, start + configuredMaxBatchSize);
      const part = await embedSingleBatch(chunk, kind);
      for (let i = 0; i < part.length; i += 1) all[start + i] = part[i];
    }
    return all;
  }
  // ★ device 上报：调用方（向量化脚本 / MCP 工具）据此判断「到底在不在用显卡」。
  //   不报的话，GPU 悄悄回退到 CPU 也会显示一切正常 —— 那是假绿。
  return Object.freeze({
    fingerprint: actual,
    device: () => deviceNote || wantDevice,
    embedQueries: (texts) => embed(texts, 'query'),
    embedDocuments: (texts) => embed(texts, 'document'),
    dispose,
    release: dispose,
  });
}

async function resolveTransformersRuntime({ runtimeModelDir, modelDir, transformersEntry, transformersVersion, pipelineFactory, fileReader }) {
  const { createRequire } = await import('node:module');
  const candidatePkgDirs = [];
  if (runtimeModelDir) candidatePkgDirs.push(path.resolve(runtimeModelDir));
  if (DEFAULT_MODEL_DIR) candidatePkgDirs.push(path.resolve(DEFAULT_MODEL_DIR));
  if (modelDir) candidatePkgDirs.push(path.resolve(modelDir));

  let chosenPkgDir = candidatePkgDirs[0] || path.resolve(modelDir || DEFAULT_MODEL_DIR);
  for (const dir of candidatePkgDirs) {
    if (fs.existsSync(path.join(dir, 'package.json'))) {
      chosenPkgDir = dir;
      break;
    }
  }
  const req = createRequire(path.join(chosenPkgDir, 'package.json'));

  let resolvedVersion = transformersVersion || null;
  if (pipelineFactory && resolvedVersion) {
    return { require: req, transformersVersion: resolvedVersion };
  }
  let entry = transformersEntry || null;
  if (!entry) {
    let lastErr = null;
    for (const dir of candidatePkgDirs) {
      try {
        const tryReq = createRequire(path.join(dir, 'package.json'));
        entry = tryReq.resolve('@huggingface/transformers');
        return {
          require: tryReq,
          transformersVersion: (() => {
            if (resolvedVersion) return resolvedVersion;
            let packageDir = path.dirname(entry);
            while (path.basename(packageDir) !== 'transformers') {
              const parent = path.dirname(packageDir);
              if (parent === packageDir) throw new Error('TRANSFORMERS_PACKAGE_ROOT_NOT_FOUND');
              packageDir = parent;
            }
            return JSON.parse(fileReader(path.join(packageDir, 'package.json')).toString('utf8')).version;
          })(),
        };
      } catch (e) {
        lastErr = e;
      }
    }
    throw lastErr || new Error('TRANSFORMERS_PACKAGE_NOT_FOUND');
  }
  if (!resolvedVersion) {
    let packageDir = path.dirname(entry);
    while (path.basename(packageDir) !== 'transformers') {
      const parent = path.dirname(packageDir);
      if (parent === packageDir) throw new Error('TRANSFORMERS_PACKAGE_ROOT_NOT_FOUND');
      packageDir = parent;
    }
    resolvedVersion = JSON.parse(fileReader(path.join(packageDir, 'package.json')).toString('utf8')).version;
  }
  return { require: req, transformersVersion: resolvedVersion };
}

export function loadOrComputeEmbedderFingerprint({
  tier = DEFAULT_EMBEDDER_TIER,
  modelDir,
  transformersVersion = TRANSFORMERS_VERSION,
  readModelFile = null,
  useCache = true,
  onnxFile = null,
  dimension = null,
  dtype = null,
  modelId = null,
  modelRevision = null,
  queryPrefix = null,
  elasticSubtier = null,
}) {
  const profile = getEmbedderProfile(tier);
  const absDir = path.resolve(modelDir);
  const resolvedOnnxRel = onnxFile || (profile.tier === ELASTIC_EMBEDDER_TIER_ID ? (resolveElasticOnnxFile(absDir, { subtier: elasticSubtier }) || profile.onnxFile) : profile.onnxFile);
  const onnxPath = path.join(absDir, resolvedOnnxRel);
  const tokenizerPath = path.join(absDir, 'tokenizer.json');
  const configPath = path.join(absDir, 'config.json');
  const resolvedDim = dimension !== null && dimension !== undefined
    ? normalizeMatryoshkaDim(dimension, profile.dimension)
    : profile.dimension;
  const resolvedDtype = dtype || profile.dtype;

  const canCache = useCache && !readModelFile;
  const cacheKey = JSON.stringify([profile.tier, elasticSubtier, resolvedOnnxRel, resolvedDim,
    resolvedDtype, modelId ?? profile.modelId, modelRevision ?? profile.modelRevision,
    queryPrefix ?? profile.queryPrefix, profile.documentPrefix, profile.pooling, profile.normalized,
    profile.maxInputChars, profile.truncation]);
  const cacheFile = path.join(absDir, '.embedder-fingerprint-cache.json');
  let fpInputs = null;
  if (canCache) {
    try {
      fpInputs = [resolvedOnnxRel, 'tokenizer.json', 'config.json'].map((rel) => {
        const st = fs.statSync(path.join(absDir, rel));
        return rel + ':' + st.size + ':' + st.mtimeMs;
      }).join('|');
      const cached = JSON.parse(fs.readFileSync(cacheFile, 'utf8'));
      if (cached && cached.cacheKey === cacheKey && cached.tier === profile.tier && cached.inputs === fpInputs && cached.transformersVersion === transformersVersion && cached.fp) {
        return Object.freeze(cached.fp);
      }
    } catch { /* cache miss */ }
  }

  const fileReader = readModelFile || ((p) => fs.readFileSync(p));
  const modelBytes = fileReader(onnxPath);
  const tokenizerBytes = fileReader(tokenizerPath);
  const configBytes = fileReader(configPath);
  const fp = buildEmbedderFingerprint({
    tier: profile.tier,
    modelDir: absDir,
    modelBytes,
    tokenizerBytes,
    configBytes,
    transformersVersion,
    dimension: resolvedDim,
    dtype: resolvedDtype,
    modelId,
    modelRevision,
    queryPrefix,
    elasticSubtier,
  });

  if (canCache && fpInputs) {
    try {
      fs.writeFileSync(cacheFile, JSON.stringify({ cacheKey, tier: profile.tier, inputs: fpInputs, transformersVersion, fp }), 'utf8');
    } catch { /* cache write is best-effort */ }
  }
  return fp;
}

// The indexer and reader must resolve the same variant before either one
// opens an ONNX session. A no-op incremental build needs only its fingerprint.
export function resolveQwenEncoder(options = {}) {
  const profile = getEmbedderProfile(options.tier || 'qwen3-0.6b');
  const isElastic = profile.tier === ELASTIC_EMBEDDER_TIER_ID;
  const requestedRawTier = String(options.tier || DEFAULT_EMBEDDER_TIER).trim();
  const explicitSubtier = options.elasticSubtier || options.subtier || (ELASTIC_SUBTIER_PROFILES[requestedRawTier] ? requestedRawTier : null);

  let resolvedDir = options.modelDir
    ? path.resolve(options.modelDir)
    : resolveEmbedderModelDir(profile.tier, {
        dataDir: options.dataDir,
        modelsRoot: options.modelsRoot,
        subtier: explicitSubtier,
      });
  if (!resolvedDir || !isEmbedderDirReady(resolvedDir, profile.tier, { subtier: explicitSubtier })) {
    const err = new Error((isElastic ? '弹性向量底座尚未安装：' : '旗舰向量底座尚未安装：') + profile.modelId);
    err.code = 'MODEL_NOT_INSTALLED';
    err.tier = profile.tier;
    throw err;
  }

  const manifest = isElastic ? readElasticManifest(resolvedDir) : null;
  const elasticSubtier = isElastic
    ? (explicitSubtier || (ELASTIC_SUBTIER_PROFILES[path.basename(resolvedDir)] ? path.basename(resolvedDir) : null) || (manifest && manifest.defaultSubtier) || 'tier-standard-int8')
    : null;
  if (isElastic && elasticSubtier && ELASTIC_SUBTIER_PROFILES[elasticSubtier]) {
    const nestedTierDir = path.join(resolvedDir, elasticSubtier);
    if (isElasticSingleDirReady(nestedTierDir, { subtier: elasticSubtier, manifest })) {
      resolvedDir = nestedTierDir;
    }
  }
  const subProfile = elasticSubtier && ELASTIC_SUBTIER_PROFILES[elasticSubtier]
    ? ELASTIC_SUBTIER_PROFILES[elasticSubtier]
    : null;
  const manifestTier = (manifest && manifest.tiers && elasticSubtier && manifest.tiers[elasticSubtier]) || null;

  const envDimRaw = isElastic ? process.env.ECHO_EMBEDDER_DIM : null;
  const rawRequestedDim = options.dim !== undefined && options.dim !== null
    ? options.dim
    : (options.dimension !== undefined && options.dimension !== null
      ? options.dimension
      : (envDimRaw && String(envDimRaw).trim()
        ? Number(String(envDimRaw).trim())
        : (manifestTier && manifestTier.dimension)
          || (subProfile && subProfile.dimension)
          || (manifest && manifest.defaultDim)
          || profile.dimension));
  const dimExpected = isElastic || options.dim !== undefined || options.dimension !== undefined
    ? normalizeMatryoshkaDim(rawRequestedDim, profile.dimension)
    : profile.dimension;

  const resolvedOnnxRel = isElastic
    ? (resolveElasticOnnxFile(resolvedDir, { subtier: elasticSubtier, manifest }) || profile.onnxFile)
    : profile.onnxFile;
  const resolvedDtype = (manifestTier && manifestTier.dtype) || (subProfile && subProfile.dtype) || profile.dtype;
  const resolvedModelId = (manifest && manifest.modelId) || profile.modelId;
  const resolvedQueryPrefix = (manifest && typeof manifest.queryPrefix === 'string') ? manifest.queryPrefix : profile.queryPrefix;
  return { isElastic, resolvedDir, elasticSubtier, dimExpected, resolvedOnnxRel, resolvedDtype, resolvedModelId, resolvedQueryPrefix };
}

/**
 * 统一多底座本地 Embedding 工厂：
 *   - tier = 'bge-small-zh'：委托现有 BGE-small-zh (512d) 实现，100% 兼容；
 *   - tier = 'qwen3-0.6b'：复用 bge-small-zh 下的 @huggingface/transformers，零重复装 node_modules，
 *     以 INT8 + last_token pooling + L2 normalize 输出 1024 维向量，Windows DirectML GPU 优先自动回落 CPU。
 */
export async function createEchoEmbedder(options = {}) {
  const profile = getEmbedderProfile(options.tier || DEFAULT_EMBEDDER_TIER);
  const runtimePlatform = String(options.platform || process.platform);
  const runtimeArch = String(options.arch || process.arch);

  if (profile.tier === 'bge-small-zh') {
    const resolvedDir = path.resolve(
      options.modelDir || resolveEmbedderModelDir('bge-small-zh', { dataDir: options.dataDir, modelsRoot: options.modelsRoot }) || DEFAULT_MODEL_DIR,
    );
    let expectedFp = options.expectedModelFingerprint || null;
    if (!expectedFp) {
      const fileReader = options.readModelFile || ((p) => fs.readFileSync(p));
      const rt = await resolveTransformersRuntime({
        runtimeModelDir: options.runtimeModelDir || resolvedDir,
        modelDir: resolvedDir,
        transformersEntry: options.transformersEntry,
        transformersVersion: options.transformersVersion,
        pipelineFactory: options.pipelineFactory,
        fileReader,
      });
      expectedFp = loadOrComputeEmbedderFingerprint({
        tier: 'bge-small-zh',
        modelDir: resolvedDir,
        transformersVersion: rt.transformersVersion,
        readModelFile: options.readModelFile || null,
        useCache: options.useFingerprintCache !== false,
      });
    }
    const bge = await createBgeEmbedder({
      ...options,
      modelDir: resolvedDir,
      expectedModelFingerprint: expectedFp,
    });
    const modelSpec = buildVectorSpecFromFingerprint(bge.fingerprint);
    return Object.freeze({
      tier: 'bge-small-zh',
      dimension: profile.dimension,
      fingerprint: bge.fingerprint,
      modelSpec,
      device: bge.device,
      embedQueries: bge.embedQueries,
      embedDocuments: bge.embedDocuments,
      dispose: bge.dispose,
      release: bge.release,
    });
  }

  // qwen3-0.6b & echo-qwen3-elastic (last_token + 可选 Matryoshka 1024/512/256/128 截断与 L2 重归一化)
  const { isElastic, resolvedDir, elasticSubtier, dimExpected, resolvedOnnxRel, resolvedDtype, resolvedModelId, resolvedQueryPrefix } = resolveQwenEncoder(options);

  const fileReader = options.readModelFile || ((p) => fs.readFileSync(p));
  const runtimeDir = path.resolve(options.runtimeModelDir || DEFAULT_MODEL_DIR);
  const rt = await resolveTransformersRuntime({
    runtimeModelDir: runtimeDir,
    modelDir: resolvedDir,
    transformersEntry: options.transformersEntry,
    transformersVersion: options.transformersVersion,
    pipelineFactory: options.pipelineFactory,
    fileReader,
  });

  const actual = loadOrComputeEmbedderFingerprint({
    tier: profile.tier,
    modelDir: resolvedDir,
    transformersVersion: rt.transformersVersion,
    readModelFile: options.readModelFile || null,
    useCache: options.useFingerprintCache !== false,
    onnxFile: resolvedOnnxRel,
    dimension: dimExpected,
    dtype: resolvedDtype,
    modelId: resolvedModelId,
    queryPrefix: resolvedQueryPrefix,
    elasticSubtier,
  });
  if (options.expectedModelFingerprint) {
    assertFingerprint(actual, options.expectedModelFingerprint);
  }

  const defaultDevice = runtimePlatform === 'win32' ? 'dml' : 'cpu';
  const wantDevice = options.device || process.env.ECHO_EMBED_DEVICE || defaultDevice;
  let deviceNote = '';

  const makePipeline = options.pipelineFactory || (async () => {
    let transformersMod;
    try {
      transformersMod = rt.require('@huggingface/transformers');
    } catch (err) {
      throw classifyOnnxLoadError(err, { platform: runtimePlatform, arch: runtimeArch });
    }
    const { pipeline, env } = transformersMod;
    env.allowRemoteModels = false;
    env.allowLocalModels = true;
    env.localModelPath = path.dirname(resolvedDir);
    env.useBrowserCache = false;
    const modelName = path.basename(resolvedDir);
    const pipeOnnxOpts = isElastic
      ? resolvePipelineOnnxOptions(resolvedOnnxRel, resolvedDtype)
      : { dtype: resolvedDtype };
    const build = (dev) => pipeline('feature-extraction', modelName, {
      ...pipeOnnxOpts,
      device: dev,
      local_files_only: true,
    });
    if (wantDevice === 'cpu') {
      deviceNote = runtimePlatform === 'win32' ? 'cpu(显式指定)' : 'cpu(' + runtimePlatform + '/' + runtimeArch + ')';
      try {
        return await build('cpu');
      } catch (err) {
        throw classifyOnnxLoadError(err, { platform: runtimePlatform, arch: runtimeArch });
      }
    }
    try {
      const pipe = await build(wantDevice);
      deviceNote = wantDevice;
      return pipe;
    } catch (err) {
      const classified = classifyOnnxLoadError(err, { platform: runtimePlatform, arch: runtimeArch });
      if (classified !== err && classified.code === 'MODEL_PLATFORM_UNSUPPORTED') throw classified;
      deviceNote = 'cpu(回退：' + wantDevice + ' 起不来 —— ' + String((err && err.message) || err).slice(0, 120) + ')';
      try {
        return await build('cpu');
      } catch (cpuErr) {
        throw classifyOnnxLoadError(cpuErr, { platform: runtimePlatform, arch: runtimeArch });
      }
    }
  });

  let pipe;
  try {
    pipe = await makePipeline({
      tier: profile.tier,
      elasticSubtier,
      modelDir: resolvedDir,
      runtimeModelDir: runtimeDir,
      onnxFile: resolvedOnnxRel,
      dtype: resolvedDtype,
      pooling: profile.pooling,
      dimension: dimExpected,
      fingerprint: actual,
    });
  } catch (err) {
    throw classifyOnnxLoadError(err, { platform: runtimePlatform, arch: runtimeArch });
  }
  let disposed = false;
  let disposePromise = null;
  function dispose() {
    if (disposePromise) return disposePromise;
    disposed = true;
    const current = pipe;
    pipe = null;
    disposePromise = (async () => {
      if (!current) return;
      if (typeof current.dispose === 'function') {
        await current.dispose();
      } else if (typeof current.release === 'function') {
        await current.release();
      } else {
        if (current.model && typeof current.model.dispose === 'function') {
          await current.model.dispose();
        }
        const sessions = current.model && current.model.sessions;
        if (sessions && typeof sessions === 'object') {
          for (const sess of Object.values(sessions)) {
            if (sess && typeof sess.release === 'function') await sess.release();
            else if (sess && typeof sess.dispose === 'function') await sess.dispose();
          }
        }
      }
    })();
    return disposePromise;
  }

  const configuredMaxBatchSize = Number.isInteger(options.maxBatchSize) && options.maxBatchSize > 0
    ? options.maxBatchSize
    : 0;

  async function embedSingleBatch(batchTexts, kind) {
    const prepared = batchTexts.map((text) => {
      const cut = text.length > actual.maxInputChars ? text.slice(0, actual.maxInputChars) : text;
      return kind === 'query' ? resolvedQueryPrefix + cut : cut;
    });
    const out = await pipe(prepared, { pooling: profile.pooling, normalize: true });
    const rawDim = out.dims[out.dims.length - 1];
    if (!Number.isInteger(rawDim) || rawDim < dimExpected || out.data.length !== batchTexts.length * rawDim) {
      throw new Error('EMBED_DIMENSION_MISMATCH');
    }
    const needsMatryoshkaTrunc = rawDim > dimExpected;
    const usePool = ArrayBuffer.isView(out.data) && batchTexts.length * rawDim >= 128 * 1024;
    const results = new Array(batchTexts.length);
    if (usePool) {
      const flat = await getSharedCpuWorkerPool().normalizeVectorsBatch({
        data: out.data,
        dim: rawDim,
        rowCount: batchTexts.length,
        targetDim: dimExpected,
        checkUnitNorm: !needsMatryoshkaTrunc,
        unitNormTolerance: 0.02,
      });
      for (let i = 0; i < batchTexts.length; i += 1) {
        results[i] = {
          vector: flat.subarray(i * dimExpected, (i + 1) * dimExpected),
          kind,
          modelFingerprint: actual,
          inputSha256: sha256(Buffer.from(prepared[i], 'utf8')),
        };
      }
      return results;
    }
    const isF32 = out.data instanceof Float32Array;
    for (let i = 0; i < batchTexts.length; i += 1) {
      const off = i * rawDim;
      let vector;
      if (needsMatryoshkaTrunc) {
        vector = truncateAndNormalizeMatryoshka(out.data.subarray(off, off + rawDim), dimExpected);
      } else {
        vector = new Float32Array(dimExpected);
        if (isF32) vector.set(out.data.subarray(off, off + dimExpected));
        else {
          for (let j = 0; j < dimExpected; j += 1) vector[j] = out.data[off + j];
        }
        let normSq = 0;
        for (let j = 0; j < dimExpected; j += 1) {
          const v = vector[j];
          if (!Number.isFinite(v)) throw new Error('EMBED_NONFINITE');
          normSq += v * v;
        }
        if (Math.abs(Math.sqrt(normSq) - 1) > 0.02) throw new Error('EMBED_NOT_NORMALIZED');
      }
      results[i] = {
        vector,
        kind,
        modelFingerprint: actual,
        inputSha256: sha256(Buffer.from(prepared[i], 'utf8')),
      };
    }
    return results;
  }

  async function embed(texts, kind) {
    if (disposed || !pipe) {
      throw new Error('EMBEDDER_DISPOSED');
    }
    if (!Array.isArray(texts) || texts.length === 0 || texts.some((x) => typeof x !== 'string' || !x.trim())) {
      throw new TypeError('texts must be a non-empty array of non-blank strings');
    }
    if (kind !== 'query' && kind !== 'document') {
      throw new TypeError("kind must be 'query' or 'document'");
    }
    if (!configuredMaxBatchSize || texts.length <= configuredMaxBatchSize) {
      return embedSingleBatch(texts, kind);
    }
    const all = new Array(texts.length);
    for (let start = 0; start < texts.length; start += configuredMaxBatchSize) {
      if (disposed || !pipe) throw new Error('EMBEDDER_DISPOSED');
      const chunk = texts.slice(start, start + configuredMaxBatchSize);
      const part = await embedSingleBatch(chunk, kind);
      for (let i = 0; i < part.length; i += 1) all[start + i] = part[i];
    }
    return all;
  }

  const modelSpec = buildVectorSpecFromFingerprint(actual);
  return Object.freeze({
    tier: profile.tier,
    ...(elasticSubtier ? { elasticSubtier } : {}),
    dimension: dimExpected,
    fingerprint: actual,
    modelSpec,
    device: () => deviceNote || wantDevice,
    embedQueries: (texts) => embed(texts, 'query'),
    embedDocuments: (texts) => embed(texts, 'document'),
    dispose,
    release: dispose,
  });
}

async function main() {
  const args = process.argv.slice(2);
  const get = (flag) => { const i = args.indexOf(flag); return i < 0 ? null : args[i + 1]; };
  const kind = get('--kind');
  const modelDir = get('--model-dir') || process.env.ECHO_BGE_MODEL_DIR || DEFAULT_MODEL_DIR;
  const expectedPath = get('--expected-fingerprint');
  if (!['query','document'].includes(kind) || !expectedPath) throw new Error('usage: echo JSON_ARRAY | node echo-embed.mjs --kind query|document --model-dir DIR --expected-fingerprint FILE');
  const expected = JSON.parse(fs.readFileSync(expectedPath, 'utf8'));
  let input = '';
  for await (const chunk of process.stdin) input += chunk;
  const texts = JSON.parse(input);
  const embedder = await createBgeEmbedder({ modelDir, expectedModelFingerprint: expected });
  try {
    const results = kind === 'query' ? await embedder.embedQueries(texts) : await embedder.embedDocuments(texts);
    process.stdout.write(JSON.stringify({ fingerprint: embedder.fingerprint, results: results.map((x) => ({ vector: Array.from(x.vector), kind: x.kind, inputSha256: x.inputSha256 })) }) + '\n');
  } finally {
    await embedder.dispose();
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))) {
  main().catch((error) => { process.stderr.write(String(error && error.stack || error) + '\n'); process.exitCode = 1; });
}
