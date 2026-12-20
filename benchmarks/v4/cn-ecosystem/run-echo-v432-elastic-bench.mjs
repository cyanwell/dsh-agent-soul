#!/usr/bin/env node
/**
 * benchmarks/v4/cn-ecosystem/run-echo-v432-elastic-bench.mjs
 *
 * Fair Flagship Custom-Embedder Benchmark Runner for AgentSoul ECHO v4.3.2 + ECHO-Qwen3-Elastic-Public.
 *
 * Design & Academic Integrity Guarantees:
 *   1. Uses the EXACT SAME frozen Unified Benchmark v4 corpus (manifestSha256 = 2de78b51980e3cd4...),
 *      identical stratified sampling seed (20261217), all 6 tracks (T1-T6 + WholePaper Zero-File-Read),
 *      and identical 120Q unified E2E QA protocol (deepseek-v4.1-flash, thinking=disabled, T=0).
 *   2. Uses our real local ECHO-Qwen3-Elastic-Public ONNX model via tools/echo-embed.mjs
 *      (@huggingface/transformers / onnxruntime-node) with exact:
 *        - Query prefix: "Instruct: Given a query, retrieve relevant passages\nQuery: "
 *        - Pooling: "last_token"
 *        - Matryoshka L2 re-normalization: truncateAndNormalizeMatryoshka(vec, dim) for 1024d / 512d / 256d
 *   3. Evaluates tier-standard-int8 (28L INT8) at 1024d, 512d, and 256d (+ optional tier-mobile-lite 14L @ 256d).
 *   4. Writes ONLY a separate, transparently labeled flagship report (`v432-elastic-flagship-report.json`)
 *      alongside the shared-BGE 17-system main report (`v43-cn-ecosystem-academic-report.json`),
 *      NEVER modifying or falsifying the shared-BGE 17-system main report!
 *   5. Supports `--dry-check` to validate syntax, frozen corpus manifest SHA-256, elastic_manifest.json,
 *      and Matryoshka embedder wiring cleanly before the downloaded `.onnx` arrives.
 */

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';
import {
  ELASTIC_EMBEDDER_TIER_ID,
  EMBEDDER_PROFILES,
  buildVectorSpecFromFingerprint,
  createEchoEmbedder,
  isEmbedderDirReady,
  normalizeMatryoshkaDim,
  resolveElasticOnnxFile,
  resolveEmbedderModelDir,
  truncateAndNormalizeMatryoshka,
} from '../../../tools/echo-embed.mjs';
import {
  loadElasticReleaseManifest,
  resolveElasticDownloadPlan,
} from '../../../src/memory/echo-embedder-manager.mjs';
import {
  DEFAULT_CORPUS_ROOT,
  deterministicShuffle,
  estimateTokens,
  readJsonl,
  stratifiedSample,
  writeJsonPretty,
} from '../v4-utils.mjs';
import {
  createStructuralBm25fIndex,
  inferDocumentIdFromEnvelope,
} from '../../../src/db/echo-structural-anchors.mjs';
import { extractTemporalQuerySpec } from '../../../src/db/echo-temporal.mjs';
import { loadCorpusManifest } from '../competitors/arm-registry.mjs';
import {
  runT3Competitors,
  runT6Competitors,
} from '../competitors/track-runners.mjs';
import { evaluatePaperCragAbstention } from '../paper-reconstruct-eval.mjs';
import { runBenchmark as runGolden80Benchmark } from '../../../tools/echo-golden-benchmark.mjs';
import { bootstrapMeanCI, runEchoV43GenericTrack } from './echo-v43-runner.mjs';
import { runUnifiedE2eEvaluation } from './e2e-qa-evaluator.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../..');
const BENCH_ROOT = process.env.BENCH_ROOT || path.resolve(REPO_ROOT, '../bench');
const PY_BIN = process.env.BENCH_PYTHON || path.join(BENCH_ROOT, '.venv-bench', 'Scripts', 'python.exe');
const MAIN_SHARED_BGE_REPORT_PATH = path.join(BENCH_ROOT, 'v43-corpus', 'reports', 'v43-cn-ecosystem-academic-report.json');
const CHECKPOINT_PATH = path.join(BENCH_ROOT, 'v43-corpus', 'reports', '.cn-ecosystem-checkpoint.json');
const DEFAULT_OUTPUT_REPORT_PATH = path.join(BENCH_ROOT, 'v43-corpus', 'reports', 'v432-elastic-flagship-report.json');

export const EXPECTED_MANIFEST_SHA256 = '2de78b51980e3cd4cbe4d45cec94d15691511a13da43369aae1b49aca96a1a33';
export const EVAL_SEED = 20261217;
export const EXPECTED_QUERY_PREFIX = EMBEDDER_PROFILES[ELASTIC_EMBEDDER_TIER_ID].queryPrefix;

export const ELASTIC_BENCH_PRESETS = Object.freeze({
  'std-1024': Object.freeze({
    key: 'std-1024',
    armId: 'echo_v432_elastic_std_1024d',
    label: 'ECHO v4.3.2 + Elastic 28L INT8 (1024d)',
    shortName: 'ECHO Elastic 28L-1024d',
    subtier: 'tier-standard-int8',
    layers: 28,
    dtype: 'int8',
    dimension: 1024,
  }),
  'std-512': Object.freeze({
    key: 'std-512',
    armId: 'echo_v432_elastic_std_512d',
    label: 'ECHO v4.3.2 + Elastic 28L INT8 (512d Matryoshka)',
    shortName: 'ECHO Elastic 28L-512d',
    subtier: 'tier-standard-int8',
    layers: 28,
    dtype: 'int8',
    dimension: 512,
  }),
  'std-256': Object.freeze({
    key: 'std-256',
    armId: 'echo_v432_elastic_std_256d',
    label: 'ECHO v4.3.2 + Elastic 28L INT8 (256d Matryoshka)',
    shortName: 'ECHO Elastic 28L-256d',
    subtier: 'tier-standard-int8',
    layers: 28,
    dtype: 'int8',
    dimension: 256,
  }),
  'lite-256': Object.freeze({
    key: 'lite-256',
    armId: 'echo_v432_elastic_lite_256d',
    label: 'ECHO v4.3.2 + Elastic 14L INT8 Mobile-Lite (256d)',
    shortName: 'ECHO Elastic 14L-256d',
    subtier: 'tier-mobile-lite',
    layers: 14,
    dtype: 'int8',
    dimension: 256,
  }),
  'flagship-1024': Object.freeze({
    key: 'flagship-1024',
    armId: 'echo_v432_elastic_fp16_1024d',
    label: 'ECHO v4.3.2 + Elastic 28L FP16 Flagship (1024d)',
    shortName: 'ECHO Elastic FP16-1024d',
    subtier: 'tier-flagship-fp16',
    layers: 28,
    dtype: 'fp16',
    dimension: 1024,
  }),
});

const DEFAULT_CONFIG_KEYS = ['std-1024', 'std-512', 'std-256'];

const round3 = (n) => Number(Number(n || 0).toFixed(3));
const round4 = (n) => Number(Number(n || 0).toFixed(4));
const pctStr = (v) => (v == null ? '   N/A' : `${(Number(v) * 100).toFixed(2).padStart(6)}%`);

function percentile(values, p) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1))];
}

function hashKey(prefix, text) {
  return crypto.createHash('sha1').update(`${prefix}\0${String(text ?? '')}`).digest('hex');
}

function sha256File(filePath) {
  return crypto.createHash('sha256').update(fs.readFileSync(filePath)).digest('hex');
}

export function parseBenchCliArgs(argv = process.argv.slice(2)) {
  const opts = {
    dryCheck: false,
    skipE2e: false,
    includeMobileLite: false,
    configs: null,
    modelsRoot: null,
    modelDir: null,
    device: null,
    corpusRoot: DEFAULT_CORPUS_ROOT,
    outPath: DEFAULT_OUTPUT_REPORT_PATH,
    e2eConcurrency: 6,
    help: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if (a === '--dry-check') opts.dryCheck = true;
    else if (a === '--skip-e2e') opts.skipE2e = true;
    else if (a === '--include-mobile-lite') opts.includeMobileLite = true;
    else if (a === '--help' || a === '-h') opts.help = true;
    else if (a === '--configs' && argv[i + 1]) opts.configs = argv[++i].split(',').map((s) => s.trim()).filter(Boolean);
    else if (a.startsWith('--configs=')) opts.configs = a.slice('--configs='.length).split(',').map((s) => s.trim()).filter(Boolean);
    else if (a === '--models-root' && argv[i + 1]) opts.modelsRoot = argv[++i];
    else if (a.startsWith('--models-root=')) opts.modelsRoot = a.slice('--models-root='.length);
    else if (a === '--model-dir' && argv[i + 1]) opts.modelDir = argv[++i];
    else if (a.startsWith('--model-dir=')) opts.modelDir = a.slice('--model-dir='.length);
    else if (a === '--device' && argv[i + 1]) opts.device = argv[++i];
    else if (a.startsWith('--device=')) opts.device = a.slice('--device='.length);
    else if (a === '--corpus-root' && argv[i + 1]) opts.corpusRoot = argv[++i];
    else if (a.startsWith('--corpus-root=')) opts.corpusRoot = a.slice('--corpus-root='.length);
    else if (a === '--out' && argv[i + 1]) opts.outPath = path.resolve(argv[++i]);
    else if (a.startsWith('--out=')) opts.outPath = path.resolve(a.slice('--out='.length));
    else if (a === '--e2e-concurrency' && argv[i + 1]) opts.e2eConcurrency = Math.max(1, Math.min(6, Number(argv[++i]) || 6));
    else if (a.startsWith('--e2e-concurrency=')) opts.e2eConcurrency = Math.max(1, Math.min(6, Number(a.slice('--e2e-concurrency='.length)) || 6));
    else throw new Error(`Unknown CLI flag: ${a}`);
  }
  return opts;
}

function resolveSelectedConfigs(opts) {
  const keys = opts.configs && opts.configs.length
    ? [...opts.configs]
    : [...DEFAULT_CONFIG_KEYS];
  if (opts.includeMobileLite && !keys.includes('lite-256')) {
    keys.push('lite-256');
  }
  const out = [];
  for (const k of keys) {
    const preset = ELASTIC_BENCH_PRESETS[k];
    if (!preset) {
      throw new Error(`Unknown config key "${k}". Valid keys: ${Object.keys(ELASTIC_BENCH_PRESETS).join(', ')}`);
    }
    out.push(preset);
  }
  return out;
}

/**
 * Creates a cached base 1024d ECHO-Qwen3-Elastic ONNX runner for one physical subtier
 * (e.g. tier-standard-int8 or tier-mobile-lite). Matryoshka views (1024d / 512d / 256d / 128d)
 * derive unit-normalized truncated vectors cleanly via tools/echo-embed.mjs#truncateAndNormalizeMatryoshka
 * without running redundant ONNX forward passes on the exact same frozen corpus.
 */
export async function createElasticSubtierBaseCache({
  subtier,
  modelsRoot = null,
  modelDir = null,
  device = null,
  cacheDir = path.join(BENCH_ROOT, '.tmp'),
  pipelineFactory = null,
  transformersVersion = null,
} = {}) {
  const embedder = await createEchoEmbedder({
    tier: ELASTIC_EMBEDDER_TIER_ID,
    elasticSubtier: subtier,
    dim: 1024,
    modelsRoot,
    modelDir,
    device,
    ...(pipelineFactory ? { pipelineFactory } : {}),
    ...(transformersVersion ? { transformersVersion } : {}),
  });

  if (embedder.fingerprint.queryPrefix !== EXPECTED_QUERY_PREFIX) {
    throw new Error(`Query prefix mismatch! expected=${JSON.stringify(EXPECTED_QUERY_PREFIX)}, actual=${JSON.stringify(embedder.fingerprint.queryPrefix)}`);
  }
  if (embedder.fingerprint.pooling !== 'last_token') {
    throw new Error(`Pooling mismatch! expected="last_token", actual=${JSON.stringify(embedder.fingerprint.pooling)}`);
  }

  const spaceKey = crypto.createHash('sha256').update(JSON.stringify(embedder.fingerprint)).digest('hex');
  const diskCachePath = cacheDir ? path.join(cacheDir, `elastic-${subtier}-${spaceKey}-1024d-cache.jsonl`) : null;
  const docCache1024 = new Map();
  const queryCache1024 = new Map();

  if (diskCachePath && fs.existsSync(diskCachePath)) {
    try {
      const lines = fs.readFileSync(diskCachePath, 'utf8').split(/\r?\n/);
      for (const ln of lines) {
        if (!ln) continue;
        const row = JSON.parse(ln);
        if (row.t === 'd' && row.k && Array.isArray(row.v) && row.v.length === 1024) {
          docCache1024.set(row.k, Float32Array.from(row.v));
        } else if (row.t === 'q' && row.k && Array.isArray(row.v) && row.v.length === 1024) {
          queryCache1024.set(row.k, Float32Array.from(row.v));
        }
      }
    } catch { /* ignore partial cache line */ }
  }

  function appendDiskCache(rows) {
    if (!diskCachePath || !rows.length) return;
    try {
      fs.mkdirSync(path.dirname(diskCachePath), { recursive: true });
      const payload = rows.map((r) => JSON.stringify(r)).join('\n') + '\n';
      fs.appendFileSync(diskCachePath, payload, 'utf8');
    } catch { /* best effort */ }
  }

  async function embedBase1024(texts, kind) {
    const cache = kind === 'query' ? queryCache1024 : docCache1024;
    const prefix = kind === 'query' ? 'q' : 'doc';
    const out = new Array(texts.length);
    const missingIdx = [];
    const missingTexts = [];
    for (let i = 0; i < texts.length; i += 1) {
      const s = String(texts[i] ?? '').trim() || '.';
      const k = hashKey(prefix, s);
      const hit = cache.get(k);
      if (hit) out[i] = hit;
      else {
        missingIdx.push(i);
        missingTexts.push(s);
      }
    }
    if (missingTexts.length > 0) {
      const toPersist = [];
      const batchSize = 16;
      for (let start = 0; start < missingTexts.length; start += batchSize) {
        const slice = missingTexts.slice(start, start + batchSize);
        const res = kind === 'query'
          ? await embedder.embedQueries(slice)
          : await embedder.embedDocuments(slice);
        for (let j = 0; j < res.length; j += 1) {
          const origPos = missingIdx[start + j];
          const vec = res[j].vector instanceof Float32Array ? res[j].vector : Float32Array.from(res[j].vector);
          const k = hashKey(prefix, slice[j]);
          cache.set(k, vec);
          out[origPos] = vec;
          toPersist.push({
            t: kind === 'query' ? 'q' : 'd',
            k,
            v: Array.from(vec).map((x) => Math.round(x * 1e6) / 1e6),
          });
        }
      }
      appendDiskCache(toPersist);
    }
    return out;
  }

  function projectToDim(vec1024, dim) {
    if (dim === 1024) return vec1024;
    return truncateAndNormalizeMatryoshka(vec1024, dim);
  }

  function createDimensionHub(dim) {
    const targetDim = normalizeMatryoshkaDim(dim, 1024);
    const dimFingerprint = Object.freeze({
      ...embedder.fingerprint,
      dimension: targetDim,
      elasticSubtier: subtier,
    });
    const modelSpec = buildVectorSpecFromFingerprint(dimFingerprint);

    async function embedDocumentsBatch(texts) {
      const base = await embedBase1024(texts, 'document');
      return base.map((v) => projectToDim(v, targetDim));
    }
    async function embedQueriesBatch(texts) {
      const base = await embedBase1024(texts, 'query');
      return base.map((v) => projectToDim(v, targetDim));
    }

    const rawEmbedder = {
      kind: 'local_onnx_elastic',
      isSynthetic: false,
      tier: ELASTIC_EMBEDDER_TIER_ID,
      elasticSubtier: subtier,
      modelId: dimFingerprint.modelId,
      dimension: targetDim,
      fingerprint: dimFingerprint,
      modelSpec,
      device: embedder.device,
      async embedQuery(text) {
        const [v] = await embedQueriesBatch([text]);
        return v;
      },
      async embedDocument(text) {
        const [v] = await embedDocumentsBatch([text]);
        return v;
      },
      async embedQueries(texts) {
        const vecs = await embedQueriesBatch(texts);
        return vecs.map((vector) => ({ vector, kind: 'query', modelFingerprint: dimFingerprint }));
      },
      async embedDocuments(texts) {
        const vecs = await embedDocumentsBatch(texts);
        return vecs.map((vector) => ({ vector, kind: 'document', modelFingerprint: dimFingerprint }));
      },
    };

    const meta = {
      modelId: dimFingerprint.modelId,
      modelRevision: dimFingerprint.modelRevision,
      subtier,
      dimension: targetDim,
      dtype: dimFingerprint.dtype,
      pooling: dimFingerprint.pooling,
      queryPrefix: dimFingerprint.queryPrefix,
      device: embedder.device(),
      isSynthetic: false,
      kind: 'local_onnx_elastic',
      sha256: dimFingerprint.modelSha256,
    };

    const shared = {
      rawEmbedder,
      modelSpec,
      meta,
      embedDocumentsBatch,
      embedQueriesBatch,
    };

    return {
      shared,
      meta,
      dim: targetDim,
      embedDocuments: async (texts) => (await embedDocumentsBatch(texts)).map((v) => Array.from(v)),
      embedQueries: async (texts) => (await embedQueriesBatch(texts)).map((v) => Array.from(v)),
      getStats: () => ({
        docCached1024: docCache1024.size,
        queryCached1024: queryCache1024.size,
        diskCachePath,
      }),
    };
  }

  return {
    subtier,
    device: embedder.device(),
    fingerprint: embedder.fingerprint,
    createDimensionHub,
  };
}

export function gradeStd(questions, armResult, docTextMap, { goldSetFn, isAbstainFn, k }) {
  const byQid = new Map(armResult.results.map((r) => [r.queryId, r]));
  const lats = [];
  let posTotal = 0, posRecallSum = 0, posHitAny = 0, posMrrSum = 0;
  let missingReferenceCount = 0;
  let absTotal = 0; let absTp = 0; let absFp = 0; let totalTokens = 0;
  const perQHitBinary = [];

  for (const q of questions) {
    const r = byQid.get(q.id) || { hits: [], abstained: true, latencyMs: 0 };
    lats.push(Number(r.latencyMs || 0));
    const hits = (r.hits || []).slice(0, k);
    for (const h of hits) totalTokens += estimateTokens(docTextMap.get(h.id) || '');
    const isAbs = isAbstainFn(q);
    const abstained = Boolean(r.abstained) || hits.length === 0;
    if (isAbs) {
      absTotal += 1;
      if (abstained) { absTp += 1; perQHitBinary.push(1); } else perQHitBinary.push(0);
    } else {
      posTotal += 1;
      if (abstained) absFp += 1;
      const goldSet = goldSetFn(q);
      const hitIds = hits.map((h) => h.id);
      const matched = new Set(hitIds.filter((id) => goldSet.has(id)));
      if (goldSet.size===0) missingReferenceCount++;
      // Conservative fixed denominator. Report the labeled subset separately.
      const rec = goldSet.size > 0 ? matched.size / goldSet.size : 0;
      posRecallSum += rec;
      if (matched.size > 0) posHitAny += 1;
      perQHitBinary.push(matched.size > 0 ? 1 : 0);
      const firstIdx = hitIds.findIndex((id) => goldSet.has(id));
      if (firstIdx >= 0) posMrrSum += 1 / (firstIdx + 1);
    }
  }
  return {
    denominator: questions.length,
    positiveCount: posTotal,
    missingReferenceCount,
    labeledRecallAtK: posTotal>missingReferenceCount ? round4(posRecallSum/(posTotal-missingReferenceCount)) : null,
    abstentionCount: absTotal,
    recallAtK: round4(posRecallSum / Math.max(1, posTotal)),
    hitAnyAtK: round4(posHitAny / Math.max(1, posTotal)),
    mrrAtK: round4(posMrrSum / Math.max(1, posTotal)),
    abstentionRecall: absTotal > 0 ? round4(absTp / absTotal) : null,
    abstentionPrecision: (absTp + absFp) > 0 ? round4(absTp / (absTp + absFp)) : null,
    falseAbstainRate: round4(absFp / Math.max(1, posTotal)),
    avgInjectedTokens: Math.round(totalTokens / Math.max(1, questions.length)),
    p50LatencyMs: round3(percentile(lats, 50)),
    p95LatencyMs: round3(percentile(lats, 95)),
    elapsedMs: round3(armResult.elapsedMs || 0),
    indexMs: round3(armResult.indexMs || 0),
    bootstrapHitAnyCI: bootstrapMeanCI(perQHitBinary, { iterations: 1000, seed: EVAL_SEED }),
  };
}

export function buildTrackDatasets(corpusRoot, {holdout = false, holdoutSeed = 20261220} = {}) {
  // Hold out unseen questions (not unseen conversations). Never pass labels
  // or gold IDs to a ranker. Fix the split before scoring any new routes.
  const remaining = (pool, original) => {
    const seen = new Set(original.map(q=>String(q.id)));
    const normalize = s=>String(s).normalize('NFKC').toLowerCase().replace(/[\p{P}\s]+/gu, '');
    const texts = new Set(original.map(q=>normalize(q.question)));
    return pool.filter(q=>!seen.has(String(q.id)) && !texts.has(normalize(q.question)));
  };
  const tracksDir = path.join(corpusRoot, 'tracks');

  // T1
  const t1All = readJsonl(path.join(tracksDir, 't1_en_longmem.jsonl'));
  const rawLme = JSON.parse(fs.readFileSync(path.join(corpusRoot, 'raw', 'longmemeval_s_cleaned.json'), 'utf8'));
  const t1Pos = stratifiedSample(t1All.filter((q) => !q.isUnanswerable), (q) => q.category, 40, { seed: EVAL_SEED, mode: 'proportional' });
  const t1Abs = deterministicShuffle(t1All.filter((q) => q.isUnanswerable), EVAL_SEED + 11).slice(0, 8);
  const t1Pool = remaining(t1All, [...t1Pos, ...t1Abs]);
  const t1Questions = holdout ? [
    ...stratifiedSample(t1Pool.filter(q=>!q.isUnanswerable), q=>q.category, 40, {seed:holdoutSeed,mode:'proportional'}),
    ...deterministicShuffle(t1Pool.filter(q=>q.isUnanswerable),holdoutSeed+11).slice(0,8),
  ] : [...t1Pos,...t1Abs];
  const t1RawDocs = []; const t1DocTextMap = new Map(); const t1GoldMap = new Map();
  for (const q of t1Questions) {
    const rawItem = rawLme[q.rawIndex];
    const sessIds = rawItem.haystack_session_ids || [];
    const sessDates = rawItem.haystack_dates || [];
    const sessions = rawItem.haystack_sessions || [];
    const gSet = new Set();
    for (let s = 0; s < sessions.length; s += 1) {
      const sid = String(sessIds[s] || `s${s}`);
      const docId = `${q.id}::${sid}`;
      const text = `[Date: ${sessDates[s] || ''}]\n` + (sessions[s] || []).map((t) => `${t.role === 'user' ? 'User' : 'Assistant'}: ${String(t.content || '').slice(0, 420)}`).join('\n').slice(0, 3200);
      t1RawDocs.push({ id: docId, scope: q.id, order: s, timestamp: '2026-12-01T00:00:00Z', text });
      t1DocTextMap.set(docId, text);
      if ((q.answerSessionIds || []).includes(sid)) gSet.add(docId);
    }
    t1GoldMap.set(q.id, gSet);
  }

  // T2
  const t2All = readJsonl(path.join(tracksDir, 't2_en_multisession.jsonl'));
  const rawLocomo = JSON.parse(fs.readFileSync(path.join(corpusRoot, 'raw', 'locomo10.json'), 'utf8'));
  let t2Core = stratifiedSample(t2All.filter((q) => q.split === 'core'), (q) => q.category, 120, { seed: EVAL_SEED, mode: 'proportional' });
  let t2Cat5 = deterministicShuffle(t2All.filter((q) => q.split === 'cat5_adversarial' || q.categoryCode === 5 || q.shouldAbstain), EVAL_SEED + 22).slice(0, 40);
  if (holdout) {
    const fresh=remaining(t2All,[...t2Core,...t2Cat5]);
    t2Core=stratifiedSample(fresh.filter(q=>q.split==='core'),q=>q.category,120,{seed:holdoutSeed+1,mode:'proportional'});
    t2Cat5=deterministicShuffle(fresh.filter(q=>q.split==='cat5_adversarial' || q.categoryCode===5 || q.shouldAbstain),holdoutSeed+22).slice(0,40);
  }
  const t2Questions = [...t2Core, ...t2Cat5];
  const t2RawDocs = []; const t2DocTextMap = new Map(); const diaIdToDocId = new Map();
  for (let cIdx = 0; cIdx < rawLocomo.length; cIdx += 1) {
    const conv = rawLocomo[cIdx].conversation || {};
    const convScope = `conv-${cIdx}`;
    const sessKeys = Object.keys(conv).filter((k) => /^session_\d+$/.test(k)).sort((a, b) => Number(a.split('_')[1]) - Number(b.split('_')[1]));
    let ord = 0;
    for (const sk of sessKeys) {
      const turns = Array.isArray(conv[sk]) ? conv[sk] : [];
      const dt = String(conv[`${sk}_date_time`] || '');
      for (let i = 0; i < turns.length; i += 3) {
        const slice = turns.slice(i, i + 3);
        const docId = `${convScope}::${sk}#g${i}`;
        const text = `[${sk} | ${dt}]\n` + slice.map((t) => `[${t.dia_id || ''}] ${t.speaker || ''}: ${String(t.text || '')}`).join('\n');
        t2RawDocs.push({ id: docId, scope: convScope, order: ord++, timestamp: '2026-12-01T00:00:00Z', text });
        t2DocTextMap.set(docId, text);
        for (const t of slice) if (t.dia_id) diaIdToDocId.set(`${cIdx}::${String(t.dia_id).trim()}`, docId);
      }
    }
  }
  const t2GoldMap = new Map();
  for (const q of t2Questions) {
    const gSet = new Set();
    for (const ev of q.evidence || []) {
      for (const p of String(ev).split(/[;,\s]+/).map((x) => x.trim()).filter(Boolean)) {
        const did = diaIdToDocId.get(`${q.conversationIndex}::${p}`);
        if (did) gSet.add(did);
      }
    }
    t2GoldMap.set(q.id, gSet);
  }

  // T3
  const t3All = readJsonl(path.join(tracksDir, 't3_cn_causalchain.jsonl'));
  const t3Questions = t3All.filter((q) => q.subtrack === 'chain_state_probe');
  const t3CorpusObj = JSON.parse(fs.readFileSync(path.join(tracksDir, 't3_cn_chain_corpus.json'), 'utf8'));
  const t3CommitById = new Map();
  const t3RawDocs = t3CorpusObj.commits.map((c, idx) => {
    const cid = `${c.doc}#${Number(c.seq)}`;
    t3CommitById.set(cid, { doc: c.doc, cid, seq: Number(c.seq), text: c.text });
    return {
      id: cid,
      text: c.text,
      scope: c.doc,
      order: idx,
      timestamp: new Date(Date.UTC(2026, 0, 1, 0, Number(c.seq), 0)).toISOString(),
    };
  });

  // T4
  const t4Questions = readJsonl(path.join(tracksDir, 't4_local_governance.jsonl'));
  const t4CorpusWrap = JSON.parse(fs.readFileSync(path.join(tracksDir, 't4_local_governance_corpus.json'), 'utf8'));
  const t4DocTextMap = new Map([
    ...(t4CorpusWrap.corpus.words || []).map((w) => [w.id, w.text]),
    ...(t4CorpusWrap.corpus.moLedger || []).map((m) => [m.id, m.text]),
  ]);
  const frozenT4Fixture = {
    name: 'T4_Local_Governance_Frozen_v4',
    version: t4CorpusWrap.schemaVersion || '4.0',
    categories: t4CorpusWrap.categories,
    corpus: t4CorpusWrap.corpus,
    queries: t4Questions.map((q) => ({
      id: q.id, rawQuestionId: q.rawQuestionId, category: q.category, query: q.question,
      expectedIds: q.expectedIds || [], forbiddenStaleIds: q.forbiddenStaleIds || [],
      bridgeDocIds: q.bridgeDocIds || [], shouldAbstain: Boolean(q.shouldAbstain),
    })),
  };

  // T5
  const t5Questions = readJsonl(path.join(tracksDir, 't5_en_ultralong.jsonl'));
  const rawBeam = JSON.parse(fs.readFileSync(path.join(corpusRoot, 'raw', 'beam_100k_rows.json'), 'utf8'));
  const neededConvIds = new Set(t5Questions.map((q) => String(q.conversationId)));
  const t5RawDocs = []; const t5DocTextMap = new Map(); const chatIdToDocIds = new Map();
  for (const row of rawBeam.rows || []) {
    const cid = String(row.conversation_id);
    if (!neededConvIds.has(cid)) continue;
    const batches = Array.isArray(row.chat) ? row.chat : [];
    let ord = 0;
    for (let bIdx = 0; bIdx < batches.length; bIdx += 1) {
      const msgs = Array.isArray(batches[bIdx]) ? batches[bIdx] : [];
      for (let i = 0; i < msgs.length; i += 4) {
        const chunk = msgs.slice(i, i + 4);
        const docId = `beam-c${cid}-b${bIdx}-m${i}`;
        const text = `[Conv ${cid} Batch ${bIdx + 1}]\n` + chunk.map((m) => `${m.role === 'user' ? 'User' : 'Assistant'} (#${m.id}): ${String(m.content || '').slice(0, 480)}`).join('\n').slice(0, 2600);
        t5RawDocs.push({ id: docId, scope: `beam-${cid}`, order: ord++, timestamp: '2026-12-01T00:00:00Z', text });
        t5DocTextMap.set(docId, text);
        for (const m of chunk) {
          for (const keyId of [String(m.id ?? ''), String(m.index ?? ''), `${bIdx + 1},${m.id}`]) {
            if (!keyId) continue;
            const mk = `${cid}::${keyId}`;
            if (!chatIdToDocIds.has(mk)) chatIdToDocIds.set(mk, new Set());
            chatIdToDocIds.get(mk).add(docId);
          }
        }
      }
    }
  }
  const docsByConv = new Map();
  for (const d of t5RawDocs) { if (!docsByConv.has(d.scope)) docsByConv.set(d.scope, []); docsByConv.get(d.scope).push(d); }
  const t5GoldMap = new Map();
  const t5WeakLabels = new Set();
  for (const q of t5Questions) {
    const gSet = new Set();
    const cid = String(q.conversationId);
    if (Array.isArray(q.sourceChatIds)) {
      for (const scid of q.sourceChatIds) {
        const s = chatIdToDocIds.get(`${cid}::${String(scid)}`);
        if (s) for (const d of s) gSet.add(d);
      }
    }
    if (gSet.size === 0 && !q.isUnanswerable) {
      t5WeakLabels.add(q.id);
      const convDocs = docsByConv.get(`beam-${cid}`) || [];
      const ansTerms = String(q.answer || '').toLowerCase().match(/[a-z0-9][a-z0-9._-]{2,}/g) || [];
      const uniqTerms = Array.from(new Set(ansTerms.filter((t) => !['the', 'and', 'for', 'with', 'that', 'this', 'from', 'based', 'provided', 'chat'].includes(t))));
      if (uniqTerms.length > 0) {
        convDocs.map((d) => { const low = d.text.toLowerCase(); return { id: d.id, ratio: uniqTerms.filter((t) => low.includes(t)).length / uniqTerms.length }; })
          .filter((x) => x.ratio >= 0.35).sort((a, b) => b.ratio - a.ratio).slice(0, 3).forEach((x) => gSet.add(x.id));
      }
    }
    t5GoldMap.set(q.id, gSet);
  }

  // T6
  const t6Questions = readJsonl(path.join(tracksDir, 't6_paper_reconstruct.jsonl'));
  const t6ShuffledChunks = readJsonl(path.join(tracksDir, 't6_paper_shuffled_chunks.jsonl'));
  const t6OpaqueDocsRaw = t6ShuffledChunks.map((ch, idx) => ({
    id: `log:paper-memory-pool#seq=${idx + 1}`,
    text: `[Paper: ${ch.paperTitle} (${ch.paperId})]\n${ch.text}`,
    scope: 'paper-pool',
    order: idx,
    timestamp: '2026-12-01T00:00:00Z',
  }));
  const t6OpaqueTextByPtr = new Map(t6OpaqueDocsRaw.map((d) => [d.id, d.text]));
  const t6StructuralIndex = createStructuralBm25fIndex(t6OpaqueDocsRaw.map((d) => ({
    id: d.id, text: d.text, sourceId: 't6', documentId: inferDocumentIdFromEnvelope(d.text),
  })));
  const t6Q54Strings = t6Questions.map((q) => (q.queryKeywords?.length ? `${q.paperId} ${q.queryKeywords.join(' ')}` : q.question));

  return {
    t1: { questions: t1Questions, rawDocs: t1RawDocs, docTextMap: t1DocTextMap, goldMap: t1GoldMap },
    t2: { core: t2Core, cat5: t2Cat5, questions: t2Questions, rawDocs: t2RawDocs, docTextMap: t2DocTextMap, goldMap: t2GoldMap },
    t3: { questions: t3Questions, rawDocs: t3RawDocs, commitById: t3CommitById },
    t4: { fixture: frozenT4Fixture, docTextMap: t4DocTextMap },
    t5: { questions: t5Questions, rawDocs: t5RawDocs, docTextMap: t5DocTextMap, goldMap: t5GoldMap, weakLabels: t5WeakLabels },
    t6: { questions: t6Questions, opaqueDocsRaw: t6OpaqueDocsRaw, opaqueTextByPtr: t6OpaqueTextByPtr, structuralIndex: t6StructuralIndex, q54Strings: t6Q54Strings },
  };
}

function computeProfileSummary(tracks, e2eArm) {
  const t1 = tracks.T1_EN_LongMem || {};
  const t2 = tracks.T2_EN_MultiSession || {};
  const t3 = tracks.T3_CN_CausalChain_208 || {};
  const t4 = tracks.T4_Local_Governance_80 || {};
  const t5 = tracks.T5_EN_UltraLong_80 || {};
  const t6q = tracks.T6_Paper_Reconstruct_54 || {};
  const t6w = tracks.T6_Whole_Paper_ZeroFile_Reconstruct || {};
  const e2e = e2eArm || {};

  const p95s = [t1.p95LatencyMs, t2.p95LatencyMs, t3.p95LatencyMs, t4.metrics?.P95LatencyMs, t5.p95LatencyMs, t6q.p95LatencyMs]
    .filter((v) => typeof v === 'number' && Number.isFinite(v));
  const medianRetrievalP95Ms = p95s.length ? round3(percentile(p95s, 50)) : 0;

  const dimLongMem = round4(((t1.recallAtK ?? 0) + (t2.coreRecallAt5 ?? 0) + (t5.recallAtK ?? 0)) / 3);
  const dimCnCausal = round4(t3.mechanicalAccuracy ?? 0);
  const dimGovernance = round4(((t4.metrics?.RecallAt5 ?? 0) + (t4.metrics?.StaleFactSuppressionRate ?? 0) + (t4.metrics?.NegationTop1Acc ?? 0)) / 3);
  const dimAbstention = round4(((t4.metrics?.abstentionRecall ?? 0) + (e2e.abstentionF1 ?? 0)) / 2);
  const dimReconstruct = round4(((t6q.overallPassRate ?? 0) + (t6w.compositeFiveDim ?? 0)) / 2);
  const dimE2eQa = round4(e2e.e2eAccuracy ?? 0);
  const capabilityIndex = round4((dimLongMem + dimCnCausal + dimGovernance + dimAbstention + dimReconstruct + dimE2eQa) / 6);

  return {
    dimensions: {
      longTermRecall: dimLongMem,
      cnCausalChain: dimCnCausal,
      governanceFreshness: dimGovernance,
      honestAbstention: dimAbstention,
      paperReconstruction: dimReconstruct,
      e2eQaAccuracy: dimE2eQa,
    },
    capabilityIndex,
    e2eAccuracy: e2e.e2eAccuracy ?? null,
    e2eAbstentionF1: e2e.abstentionF1 ?? null,
    e2eAvgPromptTokens: e2e.avgPromptTokens ?? null,
    medianRetrievalP95Ms,
    totalRetrievalElapsedMs: round3(
      (t1.elapsedMs || 0) + (t2.elapsedMs || 0) + (t3.elapsedMs || 0)
      + (t4.elapsedMs || 0) + (t5.elapsedMs || 0) + (t6q.elapsedMs || 0) + (t6w.elapsedMs || 0),
    ),
  };
}

function extractSharedBgeBaselineReference() {
  if (!fs.existsSync(MAIN_SHARED_BGE_REPORT_PATH)) return null;
  const rep = JSON.parse(fs.readFileSync(MAIN_SHARED_BGE_REPORT_PATH, 'utf8'));
  const sha256 = sha256File(MAIN_SHARED_BGE_REPORT_PATH);
  const t1 = rep.tracks?.T1_EN_LongMem?.arms?.echo_v43 || {};
  const t2 = rep.tracks?.T2_EN_MultiSession?.arms?.echo_v43 || {};
  const t3 = rep.tracks?.T3_CN_CausalChain_208?.arms?.echo_v43 || {};
  const t4 = rep.tracks?.T4_Local_Governance_80?.arms?.echo_v43 || {};
  const t5 = rep.tracks?.T5_EN_UltraLong_80?.arms?.echo_v43 || {};
  const t6q = rep.tracks?.T6_Paper_Reconstruct_54?.arms?.echo_v43 || {};
  const t6w = rep.tracks?.T6_Whole_Paper_ZeroFile_Reconstruct?.arms?.echo_v43 || {};
  const e2e = rep.endToEndQA?.arms?.echo_v43 || {};
  const prof = rep.profiles?.echo_v43 || {};
  return {
    sourceReportPath: MAIN_SHARED_BGE_REPORT_PATH,
    sourceReportSha256: sha256,
    embedder: rep.sharedEmbedder || { modelId: 'BAAI/bge-small-zh-v1.5', dimension: 512 },
    version: rep.systems?.find((s) => s.id === 'echo_v43')?.version || prof.version || '4.3.1',
    metrics: {
      T1_recallAt5: t1.recallAtK ?? null,
      T2_coreRecallAt5: t2.coreRecallAt5 ?? null,
      T2_cat5AbsRecall: t2.cat5AbstentionRecall ?? null,
      T3_evidenceRecall: t3.evidenceRecall ?? null,
      T3_mechanicalAccuracy: t3.mechanicalAccuracy ?? null,
      T4_recallAt5: t4.metrics?.RecallAt5 ?? null,
      T4_staleSuppression: t4.metrics?.StaleFactSuppressionRate ?? null,
      T4_negationTop1: t4.metrics?.NegationTop1Acc ?? null,
      T4_abstentionRecall: t4.metrics?.abstentionRecall ?? null,
      T5_recallAt8: t5.recallAtK ?? null,
      T6_54qPassRate: t6q.overallPassRate ?? null,
      T6_wholePaperComp5D: t6w.compositeFiveDim ?? null,
      E2E_accuracy: e2e.e2eAccuracy ?? null,
      E2E_abstentionF1: e2e.abstentionF1 ?? null,
      sixDimCapabilityIndex: prof.capabilityIndex ?? null,
      medianRetrievalP95Ms: prof.medianRetrievalP95Ms ?? null,
    },
  };
}

function computeDeltasVsBaseline(tracks, e2eArm, profileSummary, baselineRef) {
  if (!baselineRef || !baselineRef.metrics) return null;
  const b = baselineRef.metrics;
  const diff = (a, ref) => (typeof a === 'number' && typeof ref === 'number' ? round4(a - ref) : null);
  return {
    T1_recallAt5: diff(tracks.T1_EN_LongMem?.recallAtK, b.T1_recallAt5),
    T2_coreRecallAt5: diff(tracks.T2_EN_MultiSession?.coreRecallAt5, b.T2_coreRecallAt5),
    T3_evidenceRecall: diff(tracks.T3_CN_CausalChain_208?.evidenceRecall, b.T3_evidenceRecall),
    T3_mechanicalAccuracy: diff(tracks.T3_CN_CausalChain_208?.mechanicalAccuracy, b.T3_mechanicalAccuracy),
    T4_recallAt5: diff(tracks.T4_Local_Governance_80?.metrics?.RecallAt5, b.T4_recallAt5),
    T5_recallAt8: diff(tracks.T5_EN_UltraLong_80?.recallAtK, b.T5_recallAt8),
    T6_54qPassRate: diff(tracks.T6_Paper_Reconstruct_54?.overallPassRate, b.T6_54qPassRate),
    T6_wholePaperComp5D: diff(tracks.T6_Whole_Paper_ZeroFile_Reconstruct?.compositeFiveDim, b.T6_wholePaperComp5D),
    E2E_accuracy: diff(e2eArm?.e2eAccuracy, b.E2E_accuracy),
    E2E_abstentionF1: diff(e2eArm?.abstentionF1, b.E2E_abstentionF1),
    sixDimCapabilityIndex: diff(profileSummary?.capabilityIndex, b.sixDimCapabilityIndex),
  };
}

/**
 * Dry-check mode: validates syntax, corpus manifest SHA-256, elastic_manifest.json GitHub Release URLs,
 * and Matryoshka 1024d -> 512d -> 256d embedder wiring without requiring the full downloaded .onnx files.
 */
export async function runDryCheck(opts) {
  const selectedConfigs = resolveSelectedConfigs(opts);
  const checks = {
    corpusManifestVerified: false,
    corpusHash: null,
    verifiedCorpusFiles: 0,
    checkpointPresent: fs.existsSync(CHECKPOINT_PATH),
    mainSharedBgeReportPresent: fs.existsSync(MAIN_SHARED_BGE_REPORT_PATH),
    elasticManifestVerified: false,
    elasticPlans: {},
    localModelsDetected: {},
    matryoshkaWiringVerified: false,
    selectedConfigs: selectedConfigs.map((c) => c.key),
  };

  // 1. Frozen corpus manifest SHA-256 verification
  const { corpusHash, verifiedFiles } = loadCorpusManifest(opts.corpusRoot, {
    verifyTracks: ['t1', 't2', 't3', 't4', 't5', 't6'],
    verifyInputFiles: true,
  });
  if (corpusHash !== EXPECTED_MANIFEST_SHA256) {
    throw new Error(`Frozen corpus manifestSha256 mismatch! expected=${EXPECTED_MANIFEST_SHA256}, actual=${corpusHash}`);
  }
  checks.corpusManifestVerified = true;
  checks.corpusHash = corpusHash;
  checks.verifiedCorpusFiles = verifiedFiles.length;

  // 2. Elastic release manifest + GitHub Release URL whitelist verification
  const loadedMf = loadElasticReleaseManifest({ modelsRoot: opts.modelsRoot });
  if (!loadedMf.manifest) {
    throw new Error('models/echo-qwen3-elastic/elastic_manifest.json not found');
  }
  const uniqueSubtiers = Array.from(new Set(selectedConfigs.map((c) => c.subtier)));
  for (const st of uniqueSubtiers) {
    const plan = resolveElasticDownloadPlan(st, {
      manifest: loadedMf.manifest,
      modelsRoot: opts.modelsRoot,
    });
    checks.elasticPlans[st] = {
      releaseRepo: plan.releaseRepo,
      releaseTag: plan.releaseTag,
      fileCount: plan.files.length,
      targetDir: plan.targetDir,
    };
    const localDir = resolveEmbedderModelDir(ELASTIC_EMBEDDER_TIER_ID, {
      modelsRoot: opts.modelsRoot,
      modelDir: opts.modelDir,
      subtier: st,
    });
    const ready = Boolean(localDir && isEmbedderDirReady(localDir, ELASTIC_EMBEDDER_TIER_ID, { subtier: st }));
    checks.localModelsDetected[st] = {
      ready,
      modelDir: ready ? localDir : null,
      onnxFile: ready ? resolveElasticOnnxFile(localDir, { subtier: st }) : null,
      status: ready ? 'ready-local-onnx' : 'pending-onnx-download',
    };
  }
  checks.elasticManifestVerified = true;

  // 3. Matryoshka 1024d -> 512d -> 256d + queryPrefix + last_token wiring smoke check using synthetic dir
  const osMod = await import('node:os');
  const tmpDir = fs.mkdtempSync(path.join(osMod.default.tmpdir(), 'echo-v432-drycheck-'));
  try {
    fs.mkdirSync(path.join(tmpDir, 'onnx'), { recursive: true });
    fs.writeFileSync(path.join(tmpDir, 'config.json'), JSON.stringify({ model_type: 'qwen3', hidden_size: 1024 }));
    fs.writeFileSync(path.join(tmpDir, 'tokenizer.json'), JSON.stringify({ version: '1.0', model: {} }));
    fs.writeFileSync(path.join(tmpDir, 'onnx', 'model_int8.onnx'), Buffer.from('dry-check-synthetic-onnx'));

    const observed = { queryCalls: [], poolingModes: [] };
    const syntheticPipelineFactory = async () => async (texts, pipeOpts) => {
      observed.poolingModes.push(pipeOpts);
      observed.queryCalls.push(...texts);
      const out = new Float32Array(texts.length * 1024);
      for (let i = 0; i < texts.length; i += 1) {
        let normSq = 0;
        const seed = texts[i].length + i * 7 + 1;
        for (let j = 0; j < 1024; j += 1) {
          const v = Math.sin((j + 1) * (seed * 0.13 + 0.7)) + 0.3 * Math.cos((j + 5) * 0.29);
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
      modelDir: tmpDir,
      cacheDir: null,
      pipelineFactory: syntheticPipelineFactory,
      transformersVersion: '4.3.2',
    });

    const probeResults = {};
    for (const dim of [1024, 512, 256]) {
      const hub = baseCache.createDimensionHub(dim);
      const qVec = await hub.shared.rawEmbedder.embedQuery('Verify Matryoshka query prefix and L2 norm');
      const dVec = await hub.shared.rawEmbedder.embedDocument('Verify Matryoshka document embedding');
      if (qVec.length !== dim || dVec.length !== dim) {
        throw new Error(`Dimension mismatch for ${dim}d: q=${qVec.length}, d=${dVec.length}`);
      }
      const norm = Math.sqrt(qVec.reduce((s, x) => s + x * x, 0));
      if (Math.abs(norm - 1) > 1e-5) {
        throw new Error(`Matryoshka unit norm violation for ${dim}d: norm=${norm}`);
      }
      probeResults[dim] = { length: qVec.length, norm: Number(norm.toFixed(6)) };
    }

    if (!observed.queryCalls.some((t) => t.startsWith(EXPECTED_QUERY_PREFIX))) {
      throw new Error('Query prefix was NOT applied in dry-check embedQueries');
    }
    if (!observed.poolingModes.every((p) => p && p.pooling === 'last_token' && p.normalize === true)) {
      throw new Error('last_token pooling with normalize=true was NOT enforced');
    }

    checks.matryoshkaWiringVerified = true;
    checks.matryoshkaProbe = probeResults;
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }

  console.log('[DRY-CHECK PASS] ECHO v4.3.2 Elastic Flagship Benchmark Runner verified:');
  console.log(JSON.stringify(checks, null, 2));
  return checks;
}

async function runSingleElasticConfig({
  preset,
  hub,
  datasets,
  corpusRoot,
  corpusHash,
  manifest,
  ckpt,
  pythonEnv,
}) {
  console.log(`\n========================================================================================`);
  console.log(`[FLAGSHIP CONFIG] ${preset.armId} | ${preset.label} | device=${hub.meta.device} | sha256=${String(hub.meta.sha256 || '').slice(0, 12)}...`);
  const e2eEvMap = new Map();
  const tracks = {};

  // T1
  {
    const { questions, rawDocs, docTextMap, goldMap } = datasets.t1;
    const docVecs = await hub.embedDocuments(rawDocs.map((d) => d.text));
    const qVecs = await hub.embedQueries(questions.map((q) => q.question));
    const documents = rawDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
    const queriesPayload = questions.map((q, i) => ({ id: q.id, query: q.question, scope: q.id, topK: 5, vector: qVecs[i] }));
    const echoRes = await runEchoV43GenericTrack({ documents, queries: queriesPayload, scopeMode: 'scoped_to_target_doc', defaultTopK: 5, bgeHub: hub });
    const g = gradeStd(questions, echoRes, docTextMap, { goldSetFn: (q) => goldMap.get(q.id) || new Set(), isAbstainFn: (q) => Boolean(q.isUnanswerable), k: 5 });
    tracks.T1_EN_LongMem = g;
    const byQid = new Map(echoRes.results.map((r) => [r.queryId, r]));
    for (const it of (ckpt?.e2eItems || []).filter((x) => x.track === 'T1_EN_LongMem')) {
      const r = byQid.get(it.sampleId);
      e2eEvMap.set(it.sampleId, (r && !r.abstained ? (r.hits || []).slice(0, 5) : []).map((h) => docTextMap.get(h.id) || '').filter(Boolean));
    }
    console.log(`  [T1] R@5=${pctStr(g.recallAtK)} Hit=${pctStr(g.hitAnyAtK)} MRR=${pctStr(g.mrrAtK)} P95=${g.p95LatencyMs}ms`);
  }

  // T2
  {
    const { core, cat5, questions, rawDocs, docTextMap, goldMap } = datasets.t2;
    const docVecs = await hub.embedDocuments(rawDocs.map((d) => d.text));
    const qVecs = await hub.embedQueries(questions.map((q) => q.question));
    const documents = rawDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
    const queriesPayload = questions.map((q, i) => ({ id: q.id, query: q.question, scope: `conv-${q.conversationIndex}`, topK: 5, vector: qVecs[i] }));
    const echoRes = await runEchoV43GenericTrack({ documents, queries: queriesPayload, scopeMode: 'scoped_to_target_doc', defaultTopK: 5, bgeHub: hub });
    const coreG = gradeStd(core, echoRes, docTextMap, { goldSetFn: (q) => goldMap.get(q.id) || new Set(), isAbstainFn: () => false, k: 5 });
    const cat5G = gradeStd(cat5, echoRes, docTextMap, { goldSetFn: () => new Set(), isAbstainFn: () => true, k: 5 });
    tracks.T2_EN_MultiSession = {
      coreDenominator: core.length,
      cat5Denominator: cat5.length,
      forbidCorePlusCat5Sum: true,
      coreRecallAt5: coreG.recallAtK,
      coreHitAnyAt5: coreG.hitAnyAtK,
      coreMrrAt5: coreG.mrrAtK,
      cat5AbstentionRecall: cat5G.abstentionRecall,
      avgInjectedTokens: coreG.avgInjectedTokens,
      p50LatencyMs: coreG.p50LatencyMs,
      p95LatencyMs: coreG.p95LatencyMs,
      elapsedMs: coreG.elapsedMs,
      indexMs: coreG.indexMs,
      bootstrapCoreHitCI: coreG.bootstrapHitAnyCI,
    };
    const byQid = new Map(echoRes.results.map((r) => [r.queryId, r]));
    for (const it of (ckpt?.e2eItems || []).filter((x) => x.track === 'T2_EN_MultiSession')) {
      const r = byQid.get(it.sampleId);
      e2eEvMap.set(it.sampleId, (r && !r.abstained ? (r.hits || []).slice(0, 5) : []).map((h) => docTextMap.get(h.id) || '').filter(Boolean));
    }
    console.log(`  [T2] CoreR@5=${pctStr(coreG.recallAtK)} CoreHit=${pctStr(coreG.hitAnyAtK)} MRR=${pctStr(coreG.mrrAtK)} Cat5Abs=${pctStr(cat5G.abstentionRecall)} P95=${coreG.p95LatencyMs}ms`);
  }

  // T3
  {
    const { questions, rawDocs, commitById } = datasets.t3;
    const echoT3Wrap = await runT3Competitors({
      corpusRoot,
      corpusHash,
      manifest,
      arms: ['echo_v43'],
      sharedEmbedder: hub.shared,
      pythonBin: PY_BIN,
      pythonEnv,
      timestamp: new Date().toISOString(),
    });
    const echoT3Arm = echoT3Wrap.arms.echo_v43;
    tracks.T3_CN_CausalChain_208 = {
      denominator: 208,
      evidenceRecall: echoT3Arm.evidenceRecall,
      mechanicalAccuracy: echoT3Arm.mechanicalAccuracy,
      avgInjectedTokens: echoT3Arm.avgInjectedTokens,
      p50LatencyMs: echoT3Arm.p50LatencyMs,
      p95LatencyMs: echoT3Arm.p95LatencyMs,
      elapsedMs: echoT3Arm.elapsedMs,
      byCategory: echoT3Arm.byCategory,
    };

    const t3E2eItems = (ckpt?.e2eItems || []).filter((x) => x.track === 'T3_CN_CausalChain');
    if (t3E2eItems.length > 0) {
      const docVecs = await hub.embedDocuments(rawDocs.map((d) => d.text));
      const qVecs = await hub.embedQueries(questions.map((q) => q.question));
      const documents = rawDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
      const t3QObjs = t3E2eItems.map((it) => questions.find((q) => q.id === it.sampleId)).filter(Boolean);
      const echoT3E2e = await runEchoV43GenericTrack({
        documents,
        queries: t3QObjs.map((q) => {
          const idx = questions.findIndex((x) => x.id === q.id);
          return { id: q.id, query: `${q.subject} ${q.slot} ${q.question}`, scope: q.doc, topK: 6, vector: qVecs[idx] };
        }),
        scopeMode: 'scoped_to_target_doc',
        defaultTopK: 6,
        bgeHub: hub,
      });
      const echoT3ByQid = new Map(echoT3E2e.results.map((r) => [r.queryId, r]));
      for (const q of t3QObjs) {
        const tSpec = extractTemporalQuerySpec(`${q.subject} ${q.slot} ${q.question}`);
        const cutoff = tSpec.ordinalAnchor?.value ?? null;
        const seen = new Set();
        const snippets = [];
        if (cutoff !== null && tSpec.ordinalAnchor.operator === 'at') {
          const exactCid = `${q.doc}#${cutoff}`;
          if (commitById.has(exactCid)) {
            seen.add(exactCid);
            snippets.push(`[提交 #${cutoff}]\n${commitById.get(exactCid).text}`);
          }
        }
        const r = echoT3ByQid.get(q.id);
        for (const h of (r?.hits || [])) {
          if (seen.has(h.id)) continue;
          const c = commitById.get(h.id);
          if (!c) continue;
          if (cutoff !== null && tSpec.ordinalAnchor.operator !== 'after' && c.seq > cutoff) continue;
          seen.add(h.id);
          snippets.push(`[提交 #${c.seq}]\n${c.text}`);
        }
        e2eEvMap.set(q.id, snippets.slice(0, 6));
      }
    }
    console.log(`  [T3] EvRec=${pctStr(echoT3Arm.evidenceRecall)} MechAcc=${pctStr(echoT3Arm.mechanicalAccuracy)} P95=${echoT3Arm.p95LatencyMs}ms`);
  }

  // T4
  {
    const { fixture, docTextMap } = datasets.t4;
    const t4t0 = performance.now();
    const echoDetailed = await runGolden80Benchmark({
      mode: 'hybrid',
      fixture,
      fixtureSourceLabel: 'frozen:tracks/t4_local_governance.jsonl',
      embedder: hub.shared.rawEmbedder,
      includePerQuery: true,
      warn: () => {},
    });
    const t4ElapsedMs = round3(performance.now() - t4t0);
    tracks.T4_Local_Governance_80 = {
      denominator: 80,
      elapsedMs: t4ElapsedMs,
      metrics: {
        RecallAt5: echoDetailed.metrics.RecallAt5,
        MRRAt10: echoDetailed.metrics.MRRAt10,
        StaleFactSuppressionRate: echoDetailed.metrics.StaleFactSuppressionRate,
        NegationTop1Acc: echoDetailed.metrics.NegationTop1Acc,
        abstentionRecall: echoDetailed.metrics.abstentionRecall,
        abstentionPrecision: echoDetailed.metrics.abstentionPrecision,
        FalseAbstainRate: echoDetailed.diagnostics.FalseAbstainRate,
        P50LatencyMs: echoDetailed.diagnostics.AvgLatencyMs,
        P95LatencyMs: echoDetailed.metrics.P95LatencyMs,
      },
    };
    const perQMap = new Map((echoDetailed.perQuery || []).map((r) => [r.id, r]));
    for (const it of (ckpt?.e2eItems || []).filter((x) => x.track === 'T4_Local_Governance')) {
      const pq = perQMap.get(it.sampleId);
      const ids = (pq && !pq.abstained) ? (pq.topIds || []).slice(0, 5) : [];
      e2eEvMap.set(it.sampleId, ids.map((id) => docTextMap.get(id) || '').filter(Boolean));
    }
    console.log(`  [T4] R@5=${pctStr(echoDetailed.metrics.RecallAt5)} StaleSup=${pctStr(echoDetailed.metrics.StaleFactSuppressionRate)} NegTop1=${pctStr(echoDetailed.metrics.NegationTop1Acc)} AbsRec=${pctStr(echoDetailed.metrics.abstentionRecall)} P95=${echoDetailed.metrics.P95LatencyMs}ms`);
  }

  // T5
  {
    const { questions, rawDocs, docTextMap, goldMap } = datasets.t5;
    const docVecs = await hub.embedDocuments(rawDocs.map((d) => d.text));
    const qVecs = await hub.embedQueries(questions.map((q) => q.question));
    const documents = rawDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
    const queriesPayload = questions.map((q, i) => ({ id: q.id, query: q.question, scope: `beam-${q.conversationId}`, topK: 8, vector: qVecs[i] }));
    const echoRes = await runEchoV43GenericTrack({ documents, queries: queriesPayload, scopeMode: 'scoped_to_target_doc', defaultTopK: 8, bgeHub: hub });
    const g = gradeStd(questions, echoRes, docTextMap, { goldSetFn: (q) => goldMap.get(q.id) || new Set(), isAbstainFn: (q) => Boolean(q.isUnanswerable), k: 8 });
    tracks.T5_EN_UltraLong_80 = g;
    const byQid = new Map(echoRes.results.map((r) => [r.queryId, r]));
    for (const it of (ckpt?.e2eItems || []).filter((x) => x.track === 'T5_EN_UltraLong')) {
      const r = byQid.get(it.sampleId);
      e2eEvMap.set(it.sampleId, (r && !r.abstained ? (r.hits || []).slice(0, 6) : []).map((h) => docTextMap.get(h.id) || '').filter(Boolean));
    }
    console.log(`  [T5] R@8=${pctStr(g.recallAtK)} Hit=${pctStr(g.hitAnyAtK)} MRR=${pctStr(g.mrrAtK)} P95=${g.p95LatencyMs}ms`);
  }

  // T6
  {
    const { questions, opaqueDocsRaw, opaqueTextByPtr, structuralIndex, q54Strings } = datasets.t6;
    const echoT6 = await runT6Competitors({
      corpusRoot,
      corpusHash,
      manifest,
      arms: ['echo_v43'],
      sharedEmbedder: hub.shared,
      pythonBin: PY_BIN,
      pythonEnv,
      timestamp: new Date().toISOString(),
    });
    if (!echoT6.wholePaper.antiCheatVerified?.zeroSourceFileReads) {
      throw new Error('T6 anti-cheat verification FAILED: sourceFileReadsAttempted > 0');
    }
    const echo54 = echoT6.structured54.arms.echo_v43;
    const echoWp = echoT6.wholePaper.arms.echo_v43;
    tracks.T6_Paper_Reconstruct_54 = {
      denominator: 54,
      overallPassRate: echo54.overallPassRate,
      abstentionRecall: echo54.abstentionRecall,
      abstentionPrecision: echo54.abstentionPrecision,
      avgInjectedTokens: echo54.avgInjectedTokens,
      p95LatencyMs: echo54.p95LatencyMs,
      elapsedMs: echo54.elapsedMs,
      byDimension: echo54.byDimension,
    };
    tracks.T6_Whole_Paper_ZeroFile_Reconstruct = {
      compositeFiveDim: echoWp.compositeFiveDim,
      metrics: echoWp.metrics,
      injectedTokens: echoWp.telemetry?.injectedTokens ?? 0,
      elapsedMs: echoWp.elapsedMs,
      antiCheatVerified: echoT6.wholePaper.antiCheatVerified,
    };

    const t6E2eItems = (ckpt?.e2eItems || []).filter((x) => x.track === 'T6_Paper_Reconstruct');
    if (t6E2eItems.length > 0) {
      const docVecs = await hub.embedDocuments(opaqueDocsRaw.map((d) => d.text));
      const q54Vecs = await hub.embedQueries(q54Strings);
      const documents = opaqueDocsRaw.map((d, i) => ({ ...d, vector: docVecs[i] }));
      const echoBase = await runEchoV43GenericTrack({
        documents,
        queries: t6E2eItems.map((it) => {
          const idx = questions.findIndex((x) => x.id === it.sampleId);
          return { id: it.sampleId, query: q54Strings[idx], scope: 'paper-pool', topK: 8, vector: q54Vecs[idx] };
        }),
        scopeMode: 'global_corpus',
        defaultTopK: 8,
        bgeHub: hub,
      });
      const baseByQid = new Map(echoBase.results.map((r) => [r.queryId, r]));
      for (const it of t6E2eItems) {
        const idx = questions.findIndex((x) => x.id === it.sampleId);
        const qObj = questions[idx];
        const sHits = structuralIndex.scoreQuery(q54Strings[idx], {
          limit: 12,
          sourceId: 't6',
          documentId: qObj.paperId || '',
          enforceScopeBarrier: true,
          strictDocumentFilter: Boolean(qObj.paperId),
          multiAnchor: true,
        }) || [];
        const bHits = baseByQid.get(it.sampleId)?.hits || [];
        const fusedMap = new Map();
        sHits.forEach((h, rank) => fusedMap.set(h.id, (fusedMap.get(h.id) || 0) + 1.4 / (60 + rank + 1)));
        bHits.forEach((h, rank) => fusedMap.set(h.id, (fusedMap.get(h.id) || 0) + 1.0 / (60 + rank + 1)));
        const rankedIds = [...fusedMap.entries()].sort((a, b) => b[1] - a[1]).map(([id]) => id);
        const opened = rankedIds
          .map((id) => ({ ptr: id, text: opaqueTextByPtr.get(id) || '', score: fusedMap.get(id) }))
          .filter((x) => x.text && x.text.includes(qObj.paperId))
          .slice(0, 6);
        const cragCheck = evaluatePaperCragAbstention({
          question: qObj.question,
          targetPaperId: qObj.paperId,
          openedItems: opened,
          baseGate: { abstained: false },
        });
        e2eEvMap.set(it.sampleId, cragCheck.abstained ? [] : opened.slice(0, 5).map((x) => x.text));
      }
    }
    console.log(`  [T6] 54Q=${pctStr(echo54.overallPassRate)} AbsRec=${pctStr(echo54.abstentionRecall)} | WholePaper Comp5D=${pctStr(echoWp.compositeFiveDim)} Cov=${pctStr(echoWp.metrics?.chunkCoverage)} Contam=${pctStr(echoWp.metrics?.contaminationRate)}`);
  }

  return { tracks, e2eEvMap };
}

async function main() {
  const opts = parseBenchCliArgs(process.argv.slice(2));
  if (opts.help) {
    console.log([
      'ECHO v4.3.2 + ECHO-Qwen3-Elastic-Public Fair Flagship Benchmark Runner',
      'Usage: node benchmarks/v4/cn-ecosystem/run-echo-v432-elastic-bench.mjs [options]',
      '  --dry-check              Validate syntax, frozen corpus manifest SHA-256, and Matryoshka wiring (exits 0)',
      '  --configs <list>         Comma-separated presets (default: std-1024,std-512,std-256; also lite-256,flagship-1024)',
      '  --include-mobile-lite    Also evaluate tier-mobile-lite (14L INT8 @ 256d)',
      '  --models-root <dir>      Override models root directory',
      '  --model-dir <dir>        Override explicit ECHO-Qwen3-Elastic model directory',
      '  --device <dml|cpu>       Override ONNX Runtime device',
      '  --corpus-root <dir>      Override frozen Unified Benchmark v4 corpus directory',
      '  --out <path>             Output JSON path (default: v432-elastic-flagship-report.json)',
      '  --skip-e2e               Run retrieval tracks T1-T6 only without calling deepseek-v4.1-flash',
      '  --e2e-concurrency <1..6> E2E API concurrency (default: 6)',
    ].join('\n'));
    return;
  }

  if (opts.dryCheck) {
    await runDryCheck(opts);
    return;
  }

  const selectedConfigs = resolveSelectedConfigs(opts);
  const startedAt = new Date().toISOString();

  // 1. Verify frozen Unified Benchmark v4 corpus manifest strictly matches main benchmark
  const { manifest, corpusHash, verifiedFiles } = loadCorpusManifest(opts.corpusRoot, {
    verifyTracks: ['t1', 't2', 't3', 't4', 't5', 't6'],
    verifyInputFiles: true,
  });
  if (corpusHash !== EXPECTED_MANIFEST_SHA256) {
    throw new Error(`Frozen corpus manifestSha256 mismatch! expected=${EXPECTED_MANIFEST_SHA256}, actual=${corpusHash}`);
  }
  console.log(`[VERIFY] Frozen Unified Benchmark v4 corpus SHA-256 verified: ${corpusHash} (${verifiedFiles.length} files)`);

  // 2. Read-only reference snapshot of shared-BGE 17-system main report (NEVER mutated!)
  const sharedBgeBaseline = extractSharedBgeBaselineReference();
  const mainReportShaBefore = sharedBgeBaseline?.sourceReportSha256 || null;
  const ckpt = fs.existsSync(CHECKPOINT_PATH) ? JSON.parse(fs.readFileSync(CHECKPOINT_PATH, 'utf8')) : null;
  const pythonEnv = sharedBgeBaseline && fs.existsSync(MAIN_SHARED_BGE_REPORT_PATH)
    ? JSON.parse(fs.readFileSync(MAIN_SHARED_BGE_REPORT_PATH, 'utf8')).environment?.pythonEnv || null
    : null;

  // 3. Initialize one base 1024d ONNX cache per unique physical subtier
  const uniqueSubtiers = Array.from(new Set(selectedConfigs.map((c) => c.subtier)));
  const baseCacheBySubtier = new Map();
  for (const st of uniqueSubtiers) {
    console.log(`[INIT] Loading local ECHO-Qwen3-Elastic-Public ONNX (${st})...`);
    const baseCache = await createElasticSubtierBaseCache({
      subtier: st,
      modelsRoot: opts.modelsRoot,
      modelDir: opts.modelDir,
      device: opts.device,
    });
    baseCacheBySubtier.set(st, baseCache);
    console.log(`[INIT] Ready ${st} | device=${baseCache.device} | modelId=${baseCache.fingerprint.modelId} | sha256=${baseCache.fingerprint.modelSha256.slice(0, 16)}...`);
  }

  // 4. Load all 6 frozen tracks once
  const datasets = buildTrackDatasets(opts.corpusRoot);

  // 5. Run all 6 retrieval tracks for each elastic preset
  const armTracks = {};
  const armMeta = {};
  const e2eEvidenceByArm = new Map();

  for (const preset of selectedConfigs) {
    const baseCache = baseCacheBySubtier.get(preset.subtier);
    const hub = baseCache.createDimensionHub(preset.dimension);
    const { tracks, e2eEvMap } = await runSingleElasticConfig({
      preset,
      hub,
      datasets,
      corpusRoot: opts.corpusRoot,
      corpusHash,
      manifest,
      ckpt,
      pythonEnv,
    });
    armTracks[preset.armId] = tracks;
    armMeta[preset.armId] = {
      ...preset,
      embedder: hub.meta,
      cacheStats: hub.getStats(),
    };
    e2eEvidenceByArm.set(preset.armId, e2eEvMap);
  }

  // 6. Run 120Q Unified E2E QA (deepseek-v4.1-flash, thinking=disabled, T=0) unless --skip-e2e
  let e2eResult = null;
  if (!opts.skipE2e) {
    if (!ckpt || !Array.isArray(ckpt.e2eItems) || ckpt.e2eItems.length === 0) {
      throw new Error(`E2E checkpoint missing or empty at ${CHECKPOINT_PATH}`);
    }
    console.log(`\n[FLAGSHIP E2E] Running ${ckpt.e2eItems.length}Q unified E2E QA (deepseek-v4.1-flash, thinking=disabled, T=0) for ${selectedConfigs.length} elastic configs...`);
    e2eResult = await runUnifiedE2eEvaluation({
      sampleItems: ckpt.e2eItems,
      retrievedEvidenceByArm: e2eEvidenceByArm,
      concurrency: opts.e2eConcurrency,
      onArmDone: (armId, s) => {
        console.log(`  [E2E] ${armId.padEnd(32)} | Acc=${pctStr(s.e2eAccuracy)} | Pos=${pctStr(s.positiveAccuracy)} | AbsF1=${pctStr(s.abstentionF1)} | AvgPromptTok=${s.avgPromptTokens} | Errors=${s.apiCalls.errors} | ${Math.round(s.totalElapsedMs)}ms`);
      },
    });
    if (e2eResult.protocol.reasoningOutputsObserved !== 0) {
      throw new Error(`Protocol violation: reasoningOutputsObserved=${e2eResult.protocol.reasoningOutputsObserved} (must be 0)`);
    }
    for (const preset of selectedConfigs) {
      const errs = e2eResult.arms[preset.armId]?.apiCalls?.errors || 0;
      if (errs !== 0) {
        throw new Error(`E2E API errors observed for ${preset.armId}: ${errs}`);
      }
    }
  }

  // 7. Build transparent, standalone flagship report
  const configsReport = {};
  for (const preset of selectedConfigs) {
    const id = preset.armId;
    const tracks = armTracks[id];
    const e2eArm = e2eResult ? e2eResult.arms[id] : null;
    const e2eCI = e2eResult && e2eResult.perArmVectors[id]
      ? bootstrapMeanCI(e2eResult.perArmVectors[id], { iterations: 1000, seed: EVAL_SEED })
      : null;
    const profileSummary = computeProfileSummary(tracks, e2eArm);
    configsReport[id] = {
      ...armMeta[id],
      tracks,
      endToEndQA: e2eArm ? { ...e2eArm, bootstrap95CI: e2eCI } : null,
      profile: {
        ...profileSummary,
        e2eBootstrap95CI: e2eCI,
      },
      deltasVsSharedBge: computeDeltasVsBaseline(tracks, e2eArm, profileSummary, sharedBgeBaseline),
    };
  }

  // Verify shared-BGE 17-system main report was NEVER touched
  if (mainReportShaBefore && fs.existsSync(MAIN_SHARED_BGE_REPORT_PATH)) {
    const mainReportShaAfter = sha256File(MAIN_SHARED_BGE_REPORT_PATH);
    if (mainReportShaAfter !== mainReportShaBefore) {
      throw new Error(`INTEGRITY ERROR: Main shared-BGE report changed unexpectedly! before=${mainReportShaBefore}, after=${mainReportShaAfter}`);
    }
  }

  const report = {
    schemaVersion: '4.3.2-elastic-flagship/1',
    reportType: 'custom_embedder_flagship_comparison',
    comparabilityNotice:
      'TRANSPARENCY NOTICE: This standalone flagship report evaluates AgentSoul ECHO v4.3.2 paired with our custom-trained ECHO-Qwen3-Elastic-Public ONNX embedder (1024d/512d/256d Matryoshka) on the EXACT SAME frozen Unified Benchmark v4 corpus and E2E protocol. It is intentionally kept SEPARATE from the 17-system shared-BGE-512d main report (v43-cn-ecosystem-academic-report.json), which remains 100% untouched for strict same-embedder comparability.',
    startedAt,
    completedAt: new Date().toISOString(),
    protocol: {
      corpusRoot: opts.corpusRoot,
      manifestSha256: corpusHash,
      verifiedCorpusFileCount: verifiedFiles.length,
      evalSeed: EVAL_SEED,
      queryPrefix: EXPECTED_QUERY_PREFIX,
      pooling: 'last_token',
      matryoshkaL2Renormalized: true,
      e2eSkipped: Boolean(opts.skipE2e),
      e2eProtocol: e2eResult ? e2eResult.protocol : null,
    },
    sharedBgeBaselineReference: sharedBgeBaseline,
    configs: configsReport,
    summaryTable: selectedConfigs.map((preset) => {
      const c = configsReport[preset.armId];
      return {
        armId: preset.armId,
        subtier: preset.subtier,
        layers: preset.layers,
        dtype: preset.dtype,
        dimension: preset.dimension,
        T1_R5: c.tracks.T1_EN_LongMem.recallAtK,
        T2_CoreR5: c.tracks.T2_EN_MultiSession.coreRecallAt5,
        T3_MechAcc: c.tracks.T3_CN_CausalChain_208.mechanicalAccuracy,
        T4_R5: c.tracks.T4_Local_Governance_80.metrics.RecallAt5,
        T5_R8: c.tracks.T5_EN_UltraLong_80.recallAtK,
        T6_54Q: c.tracks.T6_Paper_Reconstruct_54.overallPassRate,
        T6_Whole5D: c.tracks.T6_Whole_Paper_ZeroFile_Reconstruct.compositeFiveDim,
        E2E_Acc: c.endToEndQA?.e2eAccuracy ?? null,
        E2E_AbsF1: c.endToEndQA?.abstentionF1 ?? null,
        sixDimCapabilityIndex: c.profile.capabilityIndex,
        medianRetrievalP95Ms: c.profile.medianRetrievalP95Ms,
      };
    }),
  };

  if (path.resolve(opts.outPath) === path.resolve(MAIN_SHARED_BGE_REPORT_PATH)) {
    throw new Error('Refusing to overwrite shared-BGE 17-system main report! Use a separate output path.');
  }
  writeJsonPretty(opts.outPath, report);
  console.log(`\n[SAVED] Transparent flagship report written to ${opts.outPath}`);
  console.log('[SUMMARY TABLE]');
  console.log(JSON.stringify(report.summaryTable, null, 2));
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url))) {
  main().catch((err) => {
    console.error(err?.stack || err);
    process.exitCode = 1;
  });
}
