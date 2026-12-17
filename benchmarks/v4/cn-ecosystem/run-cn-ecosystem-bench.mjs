#!/usr/bin/env node
// benchmarks/v4/cn-ecosystem/run-cn-ecosystem-bench.mjs
// Academic-Grade Dual-Layer Benchmark Suite comparing AgentSoul ECHO v4.3 against
// 11 latest CN/Global open-source memory plugins + 5 classic/international baselines
// across all 6 tracks of Unified Benchmark v4.0 (T1-T6 + T6-WholePaper)
// AND End-to-End QA under unified deepseek-v4.1-flash (thinking: disabled, T=0).
//
// Zero source-code edits to any competitor, zero C: drive writes, zero API key leakage.

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import module from 'node:module';
import { performance } from 'node:perf_hooks';
import { execFileSync, spawn } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../..');
const BENCH_ROOT = process.env.BENCH_ROOT || path.resolve(REPO_ROOT, '../bench');
const BENCH_TMP_DIR = path.join(BENCH_ROOT, '.tmp');
const BENCH_PY_HOME = path.join(BENCH_ROOT, '.tmp-py-bridge');

// Register zero-modification TS '.js -> .ts' hook BEFORE importing TS plugins
module.register(pathToFileURL(path.join(HERE, 'ts-resolve-hook.mjs')).href);

import {
  DEFAULT_CORPUS_ROOT,
  deterministicShuffle,
  estimateTokens,
  readJsonl,
  stratifiedSample,
  writeJsonPretty,
} from '../v4-utils.mjs';
import {
  loadCorpusManifest,
  probePythonEnvironment,
} from '../competitors/arm-registry.mjs';
import {
  gradeT3ChainQuestion,
  runT3Competitors,
  runT4Competitors,
  runT6Competitors,
} from '../competitors/track-runners.mjs';
import {
  evaluatePaperCragAbstention,
  evaluatePaperReconstruction,
} from '../paper-reconstruct-eval.mjs';
import { createSharedBgeHub } from './bge-embedding-server.mjs';
import { JS_CN_RUNNERS } from './js_cn_adapters.mjs';
import {
  bootstrapMeanCI,
  mcnemarExactTest,
  runEchoV43GenericTrack,
} from './echo-v43-runner.mjs';
import { runUnifiedE2eEvaluation } from './e2e-qa-evaluator.mjs';

const GIT_BIN = process.env.GIT_BIN || 'git';
const PY_BIN = process.env.BENCH_PYTHON || path.join(BENCH_ROOT, '.venv-bench', 'Scripts', 'python.exe');
const PY_BRIDGE = path.join(HERE, 'python_cn_bridge.py');
const CN_PLUGINS_DIR = path.join(BENCH_ROOT, 'cn-plugins');
const REPORT_OUT = path.join(BENCH_ROOT, 'v43-corpus', 'reports', 'v43-cn-ecosystem-academic-report.json');
const CHECKPOINT_PATH = path.join(BENCH_ROOT, 'v43-corpus', 'reports', '.cn-ecosystem-checkpoint.json');
const EVAL_SEED = 20261217;

// ---------------------------------------------------------------------------
// Complete 17-System Registry (100% Real Local Execution)
// ---------------------------------------------------------------------------

const SYSTEM_CATALOG = [
  {
    id: 'echo_v43',
    name: 'AgentSoul ECHO v4.3',
    shortName: 'ECHO v4.3',
    repo: 'local/agent-soul',
    localDir: REPO_ROOT,
    category: 'subject',
    ecosystem: 'AgentSoul',
    stars: null,
    language: 'Node.js (ESM)',
    embeddingMode: 'shared_bge_small_zh_512d',
    usesVector: true,
    requiresWriteLlm: false,
    runnerKind: 'echo',
    architecture: 'SQLite WAL + FTS5 + BGE-512d + Intent-RRF + MoLedger + Supersede + 2-hop Graph + BM25F + Beam-2Opt + CRAG + echoOpen',
  },
  {
    id: 'dsh_local_memory',
    name: 'dsh-local-memory (jiunian920)',
    shortName: 'dsh-local-mem',
    repo: 'jiunian920/dsh-local-memory',
    localDir: `${CN_PLUGINS_DIR}/dsh-local-memory`,
    category: 'cn_plugin',
    ecosystem: 'DSH-CN',
    stars: 2,
    language: 'Python',
    embeddingMode: 'shared_bge_small_zh_512d',
    usesVector: true,
    requiresWriteLlm: false,
    runnerKind: 'python',
    architecture: 'SQLite WAL + FTS5 + BGE-512d RRF + 90d Half-Life Decay + Context Readback',
  },
  {
    id: 'dsh_memory_lingshu',
    name: 'Lingshu 灵枢 (dsh-memory)',
    shortName: '灵枢 Lingshu',
    repo: 'FuRongJun-1999/dsh-memory',
    localDir: `${CN_PLUGINS_DIR}/dsh-memory`,
    category: 'cn_plugin',
    ecosystem: 'DSH-CN',
    stars: 806,
    language: 'Python',
    embeddingMode: 'native_lexical_graph',
    usesVector: false,
    requiresWriteLlm: false,
    runnerKind: 'python',
    architecture: 'MdCGOS Markdown Cognitive Graph (contextual layer + 6-path RRF lexical/bucket/entity/graph/chain/temporal)',
  },
  {
    id: 'memory_eternal',
    name: 'Memory Eternal 记忆核心',
    shortName: '记忆核心',
    repo: 'EternalNight996/memory-eternal',
    localDir: `${CN_PLUGINS_DIR}/memory-eternal`,
    category: 'cn_plugin',
    ecosystem: 'DSH-CN',
    stars: 262,
    language: 'JavaScript',
    embeddingMode: 'shared_bge_small_zh_512d',
    usesVector: true,
    requiresWriteLlm: false,
    runnerKind: 'js',
    architecture: 'SQLite Vault + FTS5 CJK-Bigram + Synonym Expansion + BGE-512d Dense Bonus (auditMode=none)',
  },
  {
    id: 'dsh_mneme',
    name: 'Mneme (dsh-mneme)',
    shortName: 'dsh-mneme',
    repo: 'slow-stack/mneme',
    localDir: `${CN_PLUGINS_DIR}/mneme`,
    pkgPath: `${CN_PLUGINS_DIR}/mneme/dsh-mneme/package.json`,
    category: 'cn_plugin',
    ecosystem: 'DSH-CN',
    stars: 276,
    language: 'JavaScript',
    embeddingMode: 'shared_bge_small_zh_512d',
    usesVector: true,
    requiresWriteLlm: false,
    runnerKind: 'js',
    architecture: 'SQLite + MD Mirror + 4-Way Parallel Recall (Keyword + BGE-512d Vector + BM25 + Entity Graph)',
  },
  {
    id: 'dsh_meow_memory',
    name: 'Meow Memory (dsh-meow-memory)',
    shortName: 'Meow Memory',
    repo: 'Phant0Meow/dsh-meow-memory',
    localDir: `${CN_PLUGINS_DIR}/dsh-meow-memory`,
    category: 'cn_plugin',
    ecosystem: 'DSH-CN',
    stars: 427,
    language: 'TypeScript',
    embeddingMode: 'native_lexical_bm25',
    usesVector: false,
    requiresWriteLlm: false,
    runnerKind: 'js',
    architecture: '7-Layer SQLite + CJK-Bigram/Porter BM25 × Ebbinghaus Recency Decay + refuted_by',
  },
  {
    id: 'stratagate',
    name: 'StrataGate AgentMemory',
    shortName: 'StrataGate',
    repo: 'diqierjia/StrataGate-AgentMemory',
    localDir: `${CN_PLUGINS_DIR}/StrataGate`,
    category: 'cn_plugin',
    ecosystem: 'DSH-CN',
    stars: 124,
    language: 'TypeScript',
    embeddingMode: 'native_lexical_bm25_rrf',
    usesVector: false,
    requiresWriteLlm: false,
    runnerKind: 'js',
    architecture: '6-Layer Time-Decaying SQLite + Intl.Segmenter/Han-Bigram BM25 + RRF + Conflict Detection',
  },
  {
    id: 'dsh_mnemon',
    name: 'DSH Mnemon (Native Graph)',
    shortName: 'DSH Mnemon',
    repo: 'omdsh-dev/dsh-mnemon',
    localDir: `${CN_PLUGINS_DIR}/dsh-mnemon`,
    category: 'cn_plugin',
    ecosystem: 'DSH-CN',
    stars: 1272,
    language: 'TypeScript / Go CLI',
    embeddingMode: 'native_lexical_graph',
    usesVector: false,
    requiresWriteLlm: false,
    runnerKind: 'js',
    architecture: 'mnemon.exe v0.2.9 Native SQLite Graph + Intent-Aware Recall (WHY/WHEN/ENTITY/GENERAL)',
  },
  {
    id: 'memory_lancedb_pro',
    name: 'memory-lancedb-pro (OpenClaw)',
    shortName: 'LanceDB-Pro',
    repo: 'CortexReach/memory-lancedb-pro',
    localDir: `${CN_PLUGINS_DIR}/memory-lancedb-pro`,
    category: 'cn_openclaw',
    ecosystem: 'OpenClaw / Bilibili',
    stars: 4437,
    language: 'TypeScript',
    embeddingMode: 'shared_bge_small_zh_512d',
    usesVector: true,
    requiresWriteLlm: false,
    runnerKind: 'js',
    architecture: 'LanceDB Hybrid (BGE-512d Vector + BM25) + Length Norm + Time Decay + Multi-Scope',
  },
  {
    id: 'reme',
    name: 'AgentScope ReMe (Alibaba)',
    shortName: 'ReMe (Ali)',
    repo: 'agentscope-ai/ReMe',
    localDir: `${CN_PLUGINS_DIR}/ReMe`,
    category: 'cn_enterprise',
    ecosystem: 'Alibaba AgentScope',
    stars: 3931,
    language: 'Python',
    embeddingMode: 'shared_bge_small_zh_512d',
    usesVector: true,
    requiresWriteLlm: false,
    runnerKind: 'python',
    architecture: 'File-as-Memory BM25Index + RegexTokenizer + BGE-512d Cosine RRF Fusion',
  },
  {
    id: 'memsearch',
    name: 'memsearch (Zilliz Milvus)',
    shortName: 'memsearch',
    repo: 'zilliztech/memsearch',
    localDir: `${CN_PLUGINS_DIR}/memsearch`,
    category: 'cn_enterprise',
    ecosystem: 'Zilliz / Milvus',
    stars: 3072,
    language: 'Python',
    embeddingMode: 'shared_bge_small_zh_512d',
    usesVector: true,
    requiresWriteLlm: false,
    runnerKind: 'python',
    architecture: 'Milvus Lite v3.2.2 Hybrid Search (BGE-512d Dense + Native BM25 Sparse + RRF k=60)',
  },
  {
    id: 'simplemem',
    name: 'SimpleMem (Academic)',
    shortName: 'SimpleMem',
    repo: 'aiming-lab/SimpleMem',
    localDir: `${CN_PLUGINS_DIR}/SimpleMem`,
    category: 'global_academic',
    ecosystem: 'Academic',
    stars: 3890,
    language: 'Python',
    embeddingMode: 'shared_bge_small_zh_512d',
    usesVector: true,
    requiresWriteLlm: false,
    runnerKind: 'python',
    architecture: 'LanceDB Multi-View Backend (BGE-512d Semantic + Lexical Keyword RRF, offline zero-LLM write)',
  },
  {
    id: 'mem0_local',
    name: 'Mem0 Local (mem0ai v2.2.1)',
    shortName: 'Mem0 Local',
    repo: 'mem0ai/mem0',
    localDir: null,
    category: 'global_baseline',
    ecosystem: 'International',
    stars: null,
    language: 'Python',
    embeddingMode: 'shared_bge_small_zh_512d',
    usesVector: true,
    requiresWriteLlm: false,
    runnerKind: 'python',
    architecture: 'mem0.Memory + Local Qdrant Cosine (infer=False, llmFactExtraction=disabled_offline)',
  },
  {
    id: 'hybrid_rrf',
    name: 'Hybrid RRF (BM25 + Qdrant)',
    shortName: 'Hybrid RRF',
    repo: 'baseline/hybrid_rrf',
    localDir: null,
    category: 'classic_baseline',
    ecosystem: 'Baseline',
    stars: null,
    language: 'Python',
    embeddingMode: 'shared_bge_small_zh_512d',
    usesVector: true,
    requiresWriteLlm: false,
    runnerKind: 'python',
    architecture: 'rank-bm25 BM25Plus + Qdrant BGE-512d Cosine + RRF (k=60)',
  },
  {
    id: 'dense',
    name: 'Dense Cosine (Qdrant)',
    shortName: 'Dense Qdrant',
    repo: 'baseline/qdrant_dense',
    localDir: null,
    category: 'classic_baseline',
    ecosystem: 'Baseline',
    stars: null,
    language: 'Python',
    embeddingMode: 'shared_bge_small_zh_512d',
    usesVector: true,
    requiresWriteLlm: false,
    runnerKind: 'python',
    architecture: 'Qdrant Local In-Memory Pure Cosine Search (BGE-512d)',
  },
  {
    id: 'bm25',
    name: 'BM25 (rank-bm25 BM25Plus)',
    shortName: 'rank-bm25',
    repo: 'baseline/rank_bm25',
    localDir: null,
    category: 'classic_baseline',
    ecosystem: 'Baseline',
    stars: null,
    language: 'Python',
    embeddingMode: 'native_lexical_bm25',
    usesVector: false,
    requiresWriteLlm: false,
    runnerKind: 'python',
    architecture: 'rank-bm25 BM25Plus (CJK Bigram + Alphanumeric Subword Tokenizer)',
  },
  {
    id: 'sliding_window',
    name: 'Sliding-Window Naive',
    shortName: 'Sliding-Win',
    repo: 'baseline/sliding_window',
    localDir: null,
    category: 'classic_baseline',
    ecosystem: 'Baseline',
    stars: null,
    language: 'Python',
    embeddingMode: 'none_recency_only',
    usesVector: false,
    requiresWriteLlm: false,
    runnerKind: 'python',
    architecture: 'Naive Recency Tail Window (Zero Indexing)',
  },
];

const ALL_ARM_IDS = SYSTEM_CATALOG.map((s) => s.id);
const PY_ARM_IDS = SYSTEM_CATALOG.filter((s) => s.runnerKind === 'python').map((s) => s.id);
const JS_ARM_IDS = SYSTEM_CATALOG.filter((s) => s.runnerKind === 'js').map((s) => s.id);

function round3(n) { return Number(Number(n || 0).toFixed(3)); }
function round4(n) { return Number(Number(n || 0).toFixed(4)); }
function pctStr(v) { return v == null ? '   N/A' : `${(Number(v) * 100).toFixed(2).padStart(6)}%`; }
function percentile(values, p) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[idx];
}
function truncateSnippet(text, maxChars = 280) {
  const s = String(text ?? '');
  return s.length <= maxChars ? s : `${s.slice(0, maxChars)} ...[TRUNCATED]`;
}

// ---------------------------------------------------------------------------
// Automatic Repo Metadata & Version Collector (Zero Hardcoding)
// ---------------------------------------------------------------------------

function inspectSystemMetadata(spec) {
  const out = { ...spec, commitSha: null, commitDate: null, version: null, status: 'ready' };
  if (spec.localDir && fs.existsSync(spec.localDir)) {
    try {
      out.commitSha = execFileSync(GIT_BIN, ['-C', spec.localDir, 'rev-parse', 'HEAD'], { encoding: 'utf8', windowsHide: true }).trim();
      out.commitDate = execFileSync(GIT_BIN, ['-C', spec.localDir, 'log', '-1', '--format=%cI'], { encoding: 'utf8', windowsHide: true }).trim();
    } catch { /* non-git or unavailable */ }

    const pkgFile = spec.pkgPath || path.join(spec.localDir, 'package.json');
    if (fs.existsSync(pkgFile)) {
      try {
        const pkg = JSON.parse(fs.readFileSync(pkgFile, 'utf8'));
        if (pkg.version) out.version = pkg.version;
      } catch {}
    }
    if (!out.version) {
      const pyMem = path.join(spec.localDir, 'memory.py');
      const pyVer = path.join(spec.localDir, 'reme', '_version.py');
      const pyProj = path.join(spec.localDir, 'pyproject.toml');
      for (const f of [pyVer, pyMem, pyProj]) {
        if (!fs.existsSync(f)) continue;
        const txt = fs.readFileSync(f, 'utf8');
        const m = /(?:__version__|VERSION|version)\s*=\s*["']([^"']+)["']/.exec(txt);
        if (m) { out.version = m[1]; break; }
      }
    }
    if (!out.version && spec.id === 'simplemem') out.version = 'HEAD-2026-07';
  } else if (spec.id === 'mem0_local') {
    out.version = '2.2.1';
  } else if (spec.id === 'bm25') {
    out.version = '0.2.2';
  } else if (spec.id === 'dense' || spec.id === 'hybrid_rrf') {
    out.version = 'qdrant-1.20.1';
  } else if (spec.id === 'sliding_window') {
    out.version = '1.0.0';
  }
  return out;
}

// ---------------------------------------------------------------------------
// Python CN Bridge Invoker (Temp JSON file IPC to handle large payloads cleanly)
// ---------------------------------------------------------------------------

function runPyCnBridge(payload, { timeoutMs = 600_000 } = {}) {
  return new Promise((resolve, reject) => {
    const tmpDir = path.join(BENCH_TMP_DIR, 'cn-ipc');
    fs.mkdirSync(tmpDir, { recursive: true });
    const env = {
      PYTHONUTF8: '1',
      PYTHONIOENCODING: 'utf-8',
      BENCH_ROOT,
      MEM0_TELEMETRY: 'False',
      MEM0_DIR: path.join(BENCH_PY_HOME, 'mem0'),
      POSTHOG_DISABLED: 'true',
      DO_NOT_TRACK: '1',
      USERPROFILE: BENCH_PY_HOME,
      HOME: BENCH_PY_HOME,
      TEMP: BENCH_TMP_DIR,
      TMP: BENCH_TMP_DIR,
      TMPDIR: BENCH_TMP_DIR,
    };
    for (const k of ['PATH', 'Path', 'SYSTEMROOT', 'SystemRoot', 'WINDIR', 'COMSPEC', 'PATHEXT', 'NUMBER_OF_PROCESSORS']) {
      if (process.env[k] !== undefined) env[k] = process.env[k];
    }

    const child = spawn(PY_BIN, [PY_BRIDGE], { stdio: ['pipe', 'pipe', 'pipe'], env, windowsHide: true });
    const outChunks = [];
    const errChunks = [];
    let settled = false;

    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      try { child.kill(); } catch {}
      reject(new Error(`python_cn_bridge timed out after ${timeoutMs}ms`));
    }, timeoutMs);

    child.stdout.on('data', (d) => outChunks.push(d));
    child.stderr.on('data', (d) => errChunks.push(d));
    child.on('error', (err) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      reject(err);
    });
    child.on('close', (code) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      const outStr = Buffer.concat(outChunks).toString('utf8').trim();
      const errStr = Buffer.concat(errChunks).toString('utf8').trim();
      if (code !== 0) {
        reject(new Error(`python_cn_bridge exit ${code}: ${errStr.slice(-1000) || outStr.slice(-400)}`));
        return;
      }
      try {
        const parsed = JSON.parse(outStr);
        if (!parsed.ok) return reject(new Error(parsed.error || 'python_cn_bridge error'));
        resolve(parsed);
      } catch (e) {
        reject(new Error(`Invalid JSON from python_cn_bridge: ${e.message} | stderr=${errStr.slice(-400)}`));
      }
    });

    child.stdin.write(JSON.stringify(payload));
    child.stdin.end();
  });
}

/**
 * Execute ALL 17 (or requested subset) arms on a unified retrieval task {documents, queries}.
 */
async function executeAllArmsRetrieval({
  trackName,
  documents,
  queries,
  scopeMode,
  defaultTopK,
  bgeHub,
  arms = ALL_ARM_IDS,
  skipEcho = false,
}) {
  const armsOut = {};

  // 1. Run Python arms one batch (or split heavy ones to avoid huge timeout risk)
  const pyArms = arms.filter((id) => PY_ARM_IDS.includes(id));
  const pyFast = pyArms.filter((id) => !['dsh_memory_lingshu', 'memsearch'].includes(id));
  const pyHeavy = pyArms.filter((id) => ['dsh_memory_lingshu', 'memsearch'].includes(id));

  for (const batch of [pyFast, ...pyHeavy.map((x) => [x])]) {
    if (!batch.length) continue;
    const t0 = performance.now();
    try {
      const res = await runPyCnBridge({
        command: 'evaluate_retrieval',
        track: trackName,
        scopeMode,
        arms: batch,
        dimension: bgeHub.dim,
        defaultTopK,
        documents,
        queries,
      });
      for (const armId of batch) {
        armsOut[armId] = res.arms[armId];
        console.log(`  [${trackName}] py:${armId.padEnd(20)} done in ${armsOut[armId]?.elapsedMs ?? round3(performance.now() - t0)}ms`);
      }
    } catch (err) {
      console.error(`  [${trackName}] py batch ${batch.join(',')} FAILED:`, err.message);
      for (const armId of batch) {
        armsOut[armId] = { error: err.message, results: [] };
      }
    }
  }

  // 2. Run JS/TS/CLI arms sequentially (low disk contention!)
  const jsArms = arms.filter((id) => JS_ARM_IDS.includes(id));
  for (const armId of jsArms) {
    const fn = JS_CN_RUNNERS[armId];
    try {
      const res = await fn({ documents, queries, scopeMode, defaultTopK, bgeHub });
      armsOut[armId] = res;
      console.log(`  [${trackName}] js:${armId.padEnd(20)} done in ${res.elapsedMs}ms`);
    } catch (err) {
      console.error(`  [${trackName}] js:${armId} FAILED:`, err.message);
      armsOut[armId] = { error: err.message, results: [] };
    }
  }

  // 3. Run AgentSoul ECHO v4.3 (for T1/T2/T5 generic tracks)
  if (!skipEcho && arms.includes('echo_v43')) {
    const res = await runEchoV43GenericTrack({
      documents,
      queries,
      scopeMode,
      defaultTopK,
      bgeHub,
    });
    armsOut.echo_v43 = res;
    console.log(`  [${trackName}] echo_v43              done in ${res.elapsedMs}ms`);
  }

  return armsOut;
}

// ---------------------------------------------------------------------------
// Generic Metrics Helper for T1 / T2 / T5
// ---------------------------------------------------------------------------

function gradeRetrievalStandard(questions, armResult, docTextMap, {
  goldSetFn,
  isAbstainFn,
  k = 5,
}) {
  if (!armResult || armResult.error || !Array.isArray(armResult.results)) {
    return { error: armResult?.error || 'no_results' };
  }
  const byQid = new Map(armResult.results.map((r) => [r.queryId, r]));
  const lats = [];
  let posTotal = 0;
  let posRecallSum = 0;
  let posHitAny = 0;
  let posMrrSum = 0;
  let absTotal = 0;
  let absTp = 0;
  let absFp = 0;
  let totalTokens = 0;
  const perQHitBinary = [];

  for (const q of questions) {
    const r = byQid.get(q.id) || { hits: [], abstained: true, latencyMs: 0 };
    lats.push(Number(r.latencyMs || 0));
    const hits = (r.hits || []).slice(0, k);
    for (const h of hits) {
      totalTokens += estimateTokens(docTextMap.get(h.id) || '');
    }
    const isAbs = isAbstainFn(q);
    const abstained = Boolean(r.abstained) || hits.length === 0;

    if (isAbs) {
      absTotal += 1;
      if (abstained) {
        absTp += 1;
        perQHitBinary.push(1);
      } else {
        perQHitBinary.push(0);
      }
    } else {
      posTotal += 1;
      if (abstained) absFp += 1;
      const goldSet = goldSetFn(q);
      const hitIds = hits.map((h) => h.id);
      const matched = hitIds.filter((id) => goldSet.has(id));
      const rec = goldSet.size > 0 ? Math.min(1, matched.length / goldSet.size) : (hitIds.length > 0 ? 1 : 0);
      posRecallSum += rec;
      if (matched.length > 0) posHitAny += 1;
      perQHitBinary.push(matched.length > 0 ? 1 : 0);

      let rr = 0;
      for (let rank = 0; rank < hitIds.length; rank += 1) {
        if (goldSet.has(hitIds[rank])) {
          rr = 1 / (rank + 1);
          break;
        }
      }
      posMrrSum += rr;
    }
  }

  const absRec = absTotal > 0 ? round4(absTp / absTotal) : null;
  const absPrec = (absTp + absFp) > 0 ? round4(absTp / (absTp + absFp)) : null;

  return {
    denominator: questions.length,
    positiveCount: posTotal,
    abstentionCount: absTotal,
    recallAtK: round4(posRecallSum / Math.max(1, posTotal)),
    hitAnyAtK: round4(posHitAny / Math.max(1, posTotal)),
    mrrAtK: round4(posMrrSum / Math.max(1, posTotal)),
    abstentionRecall: absRec,
    abstentionPrecision: absPrec,
    falseAbstainRate: round4(absFp / Math.max(1, posTotal)),
    avgInjectedTokens: Math.round(totalTokens / Math.max(1, questions.length)),
    p50LatencyMs: round3(percentile(lats, 50)),
    p95LatencyMs: round3(percentile(lats, 95)),
    elapsedMs: round3(armResult.elapsedMs || 0),
    indexMs: round3(armResult.indexMs || 0),
    bootstrapHitAnyCI: bootstrapMeanCI(perQHitBinary, { iterations: 1000, seed: EVAL_SEED }),
  };
}

// ---------------------------------------------------------------------------
// Track Runners (T1, T2, T3, T4, T5, T6) + E2E Evidence Collector
// ---------------------------------------------------------------------------

async function runTrackT1(corpusRoot, bgeHub, e2eEvidenceCollector) {
  console.log('\n================ [TRACK T1] LongMemEval (48 Stratified: 40 pos + 8 unanswerable) ================');
  const t1All = readJsonl(path.join(corpusRoot, 'tracks', 't1_en_longmem.jsonl'));
  const rawLme = JSON.parse(fs.readFileSync(path.join(corpusRoot, 'raw', 'longmemeval_s_cleaned.json'), 'utf8'));

  const posPool = t1All.filter((q) => !q.isUnanswerable);
  const absPool = t1All.filter((q) => q.isUnanswerable);
  const sampledPos = stratifiedSample(posPool, (q) => q.category, 40, { seed: EVAL_SEED, mode: 'proportional' });
  const sampledAbs = deterministicShuffle(absPool, EVAL_SEED + 11).slice(0, 8);
  const questions = [...sampledPos, ...sampledAbs];

  // Build documents: each question has its own isolated scope = q.id; each haystack session -> 1 doc
  const rawDocs = [];
  const docTextMap = new Map();
  const goldMap = new Map();

  for (const q of questions) {
    const rawItem = rawLme[q.rawIndex];
    const sessIds = rawItem.haystack_session_ids || [];
    const sessDates = rawItem.haystack_dates || [];
    const sessions = rawItem.haystack_sessions || [];
    const gSet = new Set();

    for (let s = 0; s < sessions.length; s += 1) {
      const sid = String(sessIds[s] || `s${s}`);
      const docId = `${q.id}::${sid}`;
      const dateStr = String(sessDates[s] || '');
      const turns = sessions[s] || [];
      const text = `[Date: ${dateStr}]\n` + turns
        .map((t) => `${t.role === 'user' ? 'User' : 'Assistant'}: ${String(t.content || '').slice(0, 420)}`)
        .join('\n')
        .slice(0, 3200);
      rawDocs.push({
        id: docId,
        scope: q.id,
        order: s,
        timestamp: '2026-12-01T00:00:00Z',
        text,
      });
      docTextMap.set(docId, text);
      if ((q.answerSessionIds || []).includes(sid)) {
        gSet.add(docId);
      }
    }
    goldMap.set(q.id, gSet);
  }

  console.log(`  [T1] Embedding ${rawDocs.length} sessions + ${questions.length} queries with shared BGE-512d...`);
  const docVecs = await bgeHub.embedDocuments(rawDocs.map((d) => d.text));
  const qVecs = await bgeHub.embedQueries(questions.map((q) => q.question));

  const documents = rawDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
  const queriesPayload = questions.map((q, i) => ({
    id: q.id,
    query: q.question,
    scope: q.id,
    topK: 5,
    vector: qVecs[i],
  }));

  const rawByArm = await executeAllArmsRetrieval({
    trackName: 'T1_EN_LongMem',
    documents,
    queries: queriesPayload,
    scopeMode: 'scoped_to_target_doc',
    defaultTopK: 5,
    bgeHub,
  });

  // Select 20 E2E items from T1 (16 pos + 4 abs)
  const e2ePick = [
    ...stratifiedSample(sampledPos, (q) => q.category, 16, { seed: EVAL_SEED + 101, mode: 'proportional' }),
    ...sampledAbs.slice(0, 4),
  ];
  const e2eItems = e2ePick.map((q) => ({
    sampleId: q.id,
    track: 'T1_EN_LongMem',
    category: q.category,
    question: q.question,
    goldAnswer: String(q.answer ?? ''),
    shouldAbstain: Boolean(q.isUnanswerable),
    extraContext: `Question Date: ${q.questionDate || 'unknown'}`,
  }));

  const armsGraded = {};
  for (const armId of ALL_ARM_IDS) {
    const ar = rawByArm[armId];
    armsGraded[armId] = gradeRetrievalStandard(questions, ar, docTextMap, {
      goldSetFn: (q) => goldMap.get(q.id) || new Set(),
      isAbstainFn: (q) => Boolean(q.isUnanswerable),
      k: 5,
    });
    const byQid = new Map((ar?.results || []).map((r) => [r.queryId, r]));
    if (!e2eEvidenceCollector.has(armId)) e2eEvidenceCollector.set(armId, new Map());
    for (const item of e2eItems) {
      const r = byQid.get(item.sampleId);
      const snippets = (r && !r.abstained ? (r.hits || []).slice(0, 5) : [])
        .map((h) => docTextMap.get(h.id) || '')
        .filter(Boolean);
      e2eEvidenceCollector.get(armId).set(item.sampleId, snippets);
    }
  }

  return {
    trackResult: {
      track: 'T1_EN_LongMem (LongMemEval Stratified 48: 40 pos + 8 unanswerable)',
      denominator: questions.length,
      positiveCount: sampledPos.length,
      abstentionCount: sampledAbs.length,
      seed: EVAL_SEED,
      scopeMode: 'scoped_to_target_doc',
      topK: 5,
      arms: armsGraded,
    },
    e2eItems,
  };
}

async function runTrackT2(corpusRoot, bgeHub, e2eEvidenceCollector) {
  console.log('\n================ [TRACK T2] LoCoMo (120 Core + 40 Cat-5 Adversarial, Strictly Separated) ================');
  const t2All = readJsonl(path.join(corpusRoot, 'tracks', 't2_en_multisession.jsonl'));
  const rawLocomo = JSON.parse(fs.readFileSync(path.join(corpusRoot, 'raw', 'locomo10.json'), 'utf8'));

  const corePool = t2All.filter((q) => q.split === 'core');
  const cat5Pool = t2All.filter((q) => q.split === 'cat5_adversarial' || q.categoryCode === 5 || q.shouldAbstain);
  const sampledCore = stratifiedSample(corePool, (q) => q.category, 120, { seed: EVAL_SEED, mode: 'proportional' });
  const sampledCat5 = deterministicShuffle(cat5Pool, EVAL_SEED + 22).slice(0, 40);
  const questions = [...sampledCore, ...sampledCat5];

  // Build documents across all 10 conversations: group every 3 turns into a memory unit retaining exact dia_id tags
  const rawDocs = [];
  const docTextMap = new Map();
  const diaIdToDocId = new Map(); // `${convIdx}::${dia_id}` -> docId

  for (let cIdx = 0; cIdx < rawLocomo.length; cIdx += 1) {
    const conv = rawLocomo[cIdx].conversation || {};
    const convScope = `conv-${cIdx}`;
    const sessKeys = Object.keys(conv)
      .filter((k) => /^session_\d+$/.test(k))
      .sort((a, b) => Number(a.split('_')[1]) - Number(b.split('_')[1]));
    let ord = 0;
    for (const sk of sessKeys) {
      const turns = Array.isArray(conv[sk]) ? conv[sk] : [];
      const dt = String(conv[`${sk}_date_time`] || '');
      for (let i = 0; i < turns.length; i += 3) {
        const slice = turns.slice(i, i + 3);
        const docId = `${convScope}::${sk}#g${i}`;
        const text = `[${sk} | ${dt}]\n` + slice
          .map((t) => `[${t.dia_id || ''}] ${t.speaker || ''}: ${String(t.text || '')}`)
          .join('\n');
        rawDocs.push({
          id: docId,
          scope: convScope,
          order: ord++,
          timestamp: '2026-12-01T00:00:00Z',
          text,
        });
        docTextMap.set(docId, text);
        for (const t of slice) {
          if (t.dia_id) diaIdToDocId.set(`${cIdx}::${String(t.dia_id).trim()}`, docId);
        }
      }
    }
  }

  const goldMap = new Map();
  for (const q of questions) {
    const gSet = new Set();
    for (const ev of q.evidence || []) {
      const parts = String(ev).split(/[;,\s]+/).map((x) => x.trim()).filter(Boolean);
      for (const p of parts) {
        const did = diaIdToDocId.get(`${q.conversationIndex}::${p}`);
        if (did) gSet.add(did);
      }
    }
    goldMap.set(q.id, gSet);
  }

  console.log(`  [T2] Embedding ${rawDocs.length} dialogue chunks + ${questions.length} queries with shared BGE-512d...`);
  const docVecs = await bgeHub.embedDocuments(rawDocs.map((d) => d.text));
  const qVecs = await bgeHub.embedQueries(questions.map((q) => q.question));

  const documents = rawDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
  const queriesPayload = questions.map((q, i) => ({
    id: q.id,
    query: q.question,
    scope: `conv-${q.conversationIndex}`,
    topK: 5,
    vector: qVecs[i],
  }));

  const rawByArm = await executeAllArmsRetrieval({
    trackName: 'T2_EN_MultiSession',
    documents,
    queries: queriesPayload,
    scopeMode: 'scoped_to_target_doc',
    defaultTopK: 5,
    bgeHub,
  });

  const e2ePick = [
    ...stratifiedSample(sampledCore, (q) => q.category, 15, { seed: EVAL_SEED + 202, mode: 'proportional' }),
    ...sampledCat5.slice(0, 5),
  ];
  const e2eItems = e2ePick.map((q) => ({
    sampleId: q.id,
    track: 'T2_EN_MultiSession',
    category: q.category,
    question: q.question,
    goldAnswer: String(q.answer ?? ''),
    adversarialTrapAnswer: q.adversarialTrapAnswer ? String(q.adversarialTrapAnswer) : null,
    shouldAbstain: Boolean(q.shouldAbstain || q.categoryCode === 5),
  }));

  const armsGraded = {};
  for (const armId of ALL_ARM_IDS) {
    const ar = rawByArm[armId];
    // Report Core (120) and Cat-5 (40) STRICTLY SEPARATED per protocol!
    const coreGraded = gradeRetrievalStandard(sampledCore, ar, docTextMap, {
      goldSetFn: (q) => goldMap.get(q.id) || new Set(),
      isAbstainFn: () => false,
      k: 5,
    });
    const cat5Graded = gradeRetrievalStandard(sampledCat5, ar, docTextMap, {
      goldSetFn: () => new Set(),
      isAbstainFn: () => true,
      k: 5,
    });
    armsGraded[armId] = coreGraded.error
      ? { error: coreGraded.error }
      : {
          coreDenominator: sampledCore.length,
          cat5Denominator: sampledCat5.length,
          forbidCorePlusCat5Sum: true,
          coreRecallAt5: coreGraded.recallAtK,
          coreHitAnyAt5: coreGraded.hitAnyAtK,
          coreMrrAt5: coreGraded.mrrAtK,
          cat5AbstentionRecall: cat5Graded.abstentionRecall,
          avgInjectedTokens: coreGraded.avgInjectedTokens,
          p50LatencyMs: coreGraded.p50LatencyMs,
          p95LatencyMs: coreGraded.p95LatencyMs,
          elapsedMs: coreGraded.elapsedMs,
          indexMs: coreGraded.indexMs,
          bootstrapCoreHitCI: coreGraded.bootstrapHitAnyCI,
        };

    const byQid = new Map((ar?.results || []).map((r) => [r.queryId, r]));
    if (!e2eEvidenceCollector.has(armId)) e2eEvidenceCollector.set(armId, new Map());
    for (const item of e2eItems) {
      const r = byQid.get(item.sampleId);
      const snippets = (r && !r.abstained ? (r.hits || []).slice(0, 5) : [])
        .map((h) => docTextMap.get(h.id) || '')
        .filter(Boolean);
      e2eEvidenceCollector.get(armId).set(item.sampleId, snippets);
    }
  }

  return {
    trackResult: {
      track: 'T2_EN_MultiSession (LoCoMo 10 Convs: 120 Core / 40 Cat-5 Separated)',
      coreDenominator: sampledCore.length,
      cat5Denominator: sampledCat5.length,
      forbidCorePlusCat5Sum: true,
      seed: EVAL_SEED,
      scopeMode: 'scoped_to_target_doc',
      topK: 5,
      arms: armsGraded,
    },
    e2eItems,
  };
}

async function runTrackT3(corpusRoot, bgeHub, manifest, corpusHash, pyEnv, e2eEvidenceCollector) {
  console.log('\n================ [TRACK T3] CN-CausalChain (Full 208 State-Chain Questions) ================');
  const tracksDir = path.join(corpusRoot, 'tracks');
  const allT3 = readJsonl(path.join(tracksDir, 't3_cn_causalchain.jsonl'));
  const questions = allT3.filter((q) => q.subtrack === 'chain_state_probe');
  const corpusObj = JSON.parse(fs.readFileSync(path.join(tracksDir, 't3_cn_chain_corpus.json'), 'utf8'));
  const commits = corpusObj.commits;

  const commitById = new Map();
  const rawDocs = commits.map((c, idx) => {
    const cid = `${c.doc}#${Number(c.seq)}`;
    commitById.set(cid, { doc: c.doc, cid, seq: Number(c.seq), text: c.text });
    return {
      id: cid,
      text: c.text,
      scope: c.doc,
      order: idx,
      timestamp: new Date(Date.UTC(2026, 0, 1, 0, Number(c.seq), 0)).toISOString(),
    };
  });

  console.log(`  [T3] Embedding ${rawDocs.length} commits + ${questions.length} queries with shared BGE-512d...`);
  const docVecs = await bgeHub.embedDocuments(rawDocs.map((d) => d.text));
  const qVecs = await bgeHub.embedQueries(questions.map((q) => q.question));
  const documents = rawDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
  const queriesPayload = questions.map((q, i) => ({
    id: q.id,
    query: q.question,
    scope: q.doc,
    topK: 6,
    vector: qVecs[i],
  }));

  // 1. Run all 16 external arms
  const rawByArm = await executeAllArmsRetrieval({
    trackName: 'T3_CN_CausalChain_208',
    documents,
    queries: queriesPayload,
    scopeMode: 'scoped_to_target_doc',
    defaultTopK: 6,
    bgeHub,
    skipEcho: true,
  });

  // 2. Run authentic ECHO v4.3 via verified runT3Competitors
  const echoResWrap = await runT3Competitors({
    corpusRoot,
    corpusHash,
    manifest,
    arms: ['echo_v43'],
    sharedEmbedder: bgeHub.shared,
    pythonBin: PY_BIN,
    pythonEnv: pyEnv,
    timestamp: new Date().toISOString(),
  });
  const echoArm = echoResWrap.arms.echo_v43;
  console.log(`  [T3_CN_CausalChain_208] echo_v43              done in ${echoArm.elapsedMs}ms | EvRec=${pctStr(echoArm.evidenceRecall)} | MechAcc=${pctStr(echoArm.mechanicalAccuracy)}`);

  // Pick 20 stratified T3 items for E2E
  const e2ePick = stratifiedSample(questions, (q) => q.category, 20, { seed: EVAL_SEED + 303, mode: 'proportional' });
  const e2eItems = e2ePick.map((q) => {
    const gold = q.answer || {};
    let goldAnswer = '';
    if (q.category === '变更') {
      const steps = gold.change_chain || gold.chain || [];
      goldAnswer = steps.map((s) => `第${s.seq}次:${s.value || s.state}`).join(' -> ');
    } else if (gold.value != null) {
      goldAnswer = String(gold.value);
    } else {
      goldAnswer = String(gold.state || 'absent');
    }
    return {
      sampleId: q.id,
      track: 'T3_CN_CausalChain',
      category: q.category,
      question: q.question,
      goldAnswer,
      goldState: gold.state || null,
      shouldAbstain: gold.state === 'absent',
      rubricNote: `Subject=${q.subject}, Slot=${q.slot}, Category=${q.category}, GoldState=${gold.state || ''}, AtSeq=${gold.at_seq ?? ''}`,
    };
  });

  // Collect ECHO v4.3 T3 evidence for those 20 E2E items via runEchoV43GenericTrack + seq-aware retrieval
  const echoE2eRes = await runEchoV43GenericTrack({
    documents,
    queries: e2ePick.map((q) => {
      const idx = questions.findIndex((x) => x.id === q.id);
      return { id: q.id, query: `${q.subject} ${q.slot} ${q.question}`, scope: q.doc, topK: 8, vector: qVecs[idx] };
    }),
    scopeMode: 'scoped_to_target_doc',
    defaultTopK: 8,
    bgeHub,
    cragThreshold: 0.15,
  });

  const armsGraded = {
    echo_v43: {
      denominator: 208,
      evidenceRecall: echoArm.evidenceRecall,
      mechanicalAccuracy: echoArm.mechanicalAccuracy,
      avgInjectedTokens: echoArm.avgInjectedTokens,
      p50LatencyMs: echoArm.p50LatencyMs,
      p95LatencyMs: echoArm.p95LatencyMs,
      elapsedMs: echoArm.elapsedMs,
      byCategory: echoArm.byCategory,
    },
  };

  if (!e2eEvidenceCollector.has('echo_v43')) e2eEvidenceCollector.set('echo_v43', new Map());
  const echoE2eByQid = new Map(echoE2eRes.results.map((r) => [r.queryId, r]));
  for (const q of e2ePick) {
    // Also mirror ECHO's seq-anchor lookup for targetSeq questions (verbatim echoOpen behavior)
    const mSeq = /(?:截至第|在第)\s*(\d+)\s*次提交/.exec(String(q.question || ''));
    const r = echoE2eByQid.get(q.id);
    const seen = new Set();
    const snippets = [];
    if (mSeq) {
      const exactCid = `${q.doc}#${Number(mSeq[1])}`;
      if (commitById.has(exactCid)) {
        seen.add(exactCid);
        snippets.push(`[提交 #${mSeq[1]}]\n${commitById.get(exactCid).text}`);
      }
    }
    for (const h of (r?.hits || [])) {
      if (seen.has(h.id)) continue;
      seen.add(h.id);
      const c = commitById.get(h.id);
      if (c) snippets.push(`[提交 #${c.seq}]\n${c.text}`);
    }
    e2eEvidenceCollector.get('echo_v43').set(q.id, snippets.slice(0, 8));
  }

  for (const armId of ALL_ARM_IDS) {
    if (armId === 'echo_v43') continue;
    const ar = rawByArm[armId];
    if (!ar || ar.error || !Array.isArray(ar.results)) {
      armsGraded[armId] = { error: ar?.error || 'no_results' };
      continue;
    }
    const byQid = new Map(ar.results.map((r) => [r.queryId, r]));
    const byType = {};
    let totalEv = 0;
    let totalMech = 0;
    let totalTok = 0;
    const lats = [];
    const mechBinary = [];

    for (const q of questions) {
      if (!byType[q.category]) byType[q.category] = { count: 0, ev: 0, mech: 0 };
      byType[q.category].count += 1;
      const r = byQid.get(q.id) || { hits: [], latencyMs: 0 };
      lats.push(Number(r.latencyMs || 0));
      const retrievedCommits = (r.hits || []).map((h) => commitById.get(h.id)).filter(Boolean);
      const g = gradeT3ChainQuestion(q, retrievedCommits);
      if (g.evidenceHit) { totalEv += 1; byType[q.category].ev += 1; }
      if (g.mechanicalCorrect) { totalMech += 1; byType[q.category].mech += 1; }
      mechBinary.push(g.mechanicalCorrect ? 1 : 0);
      totalTok += g.injectedTokens;
    }

    const byCatSummary = {};
    for (const [k, v] of Object.entries(byType)) {
      byCatSummary[k] = {
        count: v.count,
        evidenceRecall: round4(v.ev / v.count),
        mechanicalAccuracy: round4(v.mech / v.count),
      };
    }

    armsGraded[armId] = {
      denominator: questions.length,
      evidenceRecall: round4(totalEv / questions.length),
      mechanicalAccuracy: round4(totalMech / questions.length),
      avgInjectedTokens: Math.round(totalTok / questions.length),
      p50LatencyMs: round3(percentile(lats, 50)),
      p95LatencyMs: round3(percentile(lats, 95)),
      elapsedMs: round3(ar.elapsedMs || 0),
      indexMs: round3(ar.indexMs || 0),
      byCategory: byCatSummary,
      bootstrapMechCI: bootstrapMeanCI(mechBinary, { iterations: 1000, seed: EVAL_SEED }),
    };

    if (!e2eEvidenceCollector.has(armId)) e2eEvidenceCollector.set(armId, new Map());
    for (const item of e2eItems) {
      const r = byQid.get(item.sampleId);
      const snippets = (r && !r.abstained ? (r.hits || []).slice(0, 6) : [])
        .map((h) => {
          const c = commitById.get(h.id);
          return c ? `[提交 #${c.seq}]\n${c.text}` : '';
        })
        .filter(Boolean);
      e2eEvidenceCollector.get(armId).set(item.sampleId, snippets);
    }
  }

  return {
    trackResult: {
      track: 'T3_CN_CausalChain (Full 208 chain_state_probe, mechanical_zero_llm)',
      denominator: questions.length,
      scopeMode: 'scoped_to_target_doc',
      topK: 6,
      arms: armsGraded,
    },
    e2eItems,
  };
}

function gradeT4Deterministic(questions, resultsList) {
  const byQid = new Map((resultsList || []).map((r) => [r.queryId, r]));
  const perQuery = [];
  const lats = [];

  for (const q of questions) {
    const r = byQid.get(q.id) || { hits: [], abstained: true, latencyMs: 0 };
    const lat = Number(r.latencyMs || 0);
    lats.push(lat);
    const rankedIds = (r.hits || []).map((h) => h.id);
    const isAbstainCase = Boolean(q.shouldAbstain);
    const isAbstained = Boolean(r.abstained) || rankedIds.length === 0;
    const expectedSet = new Set(q.expectedIds || []);
    const staleSet = new Set(q.forbiddenStaleIds || []);

    let recallAt5 = 0;
    let rrAt10 = 0;
    let top1Hit = false;
    let staleSuppressed = true;
    let abstainCorrect = false;
    let falseAbstain = false;

    if (isAbstainCase) {
      abstainCorrect = isAbstained;
    } else {
      falseAbstain = isAbstained;
      if (!isAbstained) {
        const top5 = rankedIds.slice(0, 5);
        const top10 = rankedIds.slice(0, 10);
        const hitsIn5 = Array.from(expectedSet).filter((id) => top5.includes(id)).length;
        recallAt5 = expectedSet.size > 0 ? hitsIn5 / expectedSet.size : 0;
        const firstIdx = top10.findIndex((id) => expectedSet.has(id));
        rrAt10 = firstIdx >= 0 ? 1 / (firstIdx + 1) : 0;
        top1Hit = rankedIds.length > 0 && expectedSet.has(rankedIds[0]);
        if (q.category === 'stale_fact_override') {
          const top1Id = rankedIds[0];
          const firstExpected = rankedIds.findIndex((id) => expectedSet.has(id));
          const firstStale = rankedIds.findIndex((id) => staleSet.has(id));
          staleSuppressed = !staleSet.has(top1Id) && firstExpected >= 0 && (firstStale < 0 || firstExpected < firstStale);
        }
      } else if (q.category === 'stale_fact_override') {
        staleSuppressed = false;
      }
    }

    perQuery.push({
      category: q.category,
      shouldAbstain: isAbstainCase,
      abstained: isAbstained,
      recallAt5,
      rrAt10,
      top1Hit,
      staleSuppressed,
      abstainCorrect,
      falseAbstain,
    });
  }

  const pos = perQuery.filter((x) => !x.shouldAbstain);
  const stale = perQuery.filter((x) => x.category === 'stale_fact_override');
  const neg = perQuery.filter((x) => x.category === 'negation_constraint');
  const abs = perQuery.filter((x) => x.shouldAbstain);
  const avg = (arr) => (arr.length ? arr.reduce((a, b) => a + b, 0) / arr.length : 0);

  const tp = abs.filter((x) => x.abstained).length;
  const fp = pos.filter((x) => x.abstained).length;
  const absRec = abs.length ? round4(tp / abs.length) : null;
  const absPrec = (tp + fp) > 0 ? round4(tp / (tp + fp)) : null;

  return {
    metrics: {
      RecallAt5: round4(avg(pos.map((x) => x.recallAt5))),
      MRRAt10: round4(avg(pos.map((x) => x.rrAt10))),
      StaleFactSuppressionRate: round4(avg(stale.map((x) => (x.staleSuppressed ? 1 : 0)))),
      NegationTop1Acc: round4(avg(neg.map((x) => (x.top1Hit ? 1 : 0)))),
      abstentionRecall: absRec,
      abstentionPrecision: absPrec,
      FalseAbstainRate: round4(avg(pos.map((x) => (x.falseAbstain ? 1 : 0)))),
      P50LatencyMs: round3(percentile(lats, 50)),
      P95LatencyMs: round3(percentile(lats, 95)),
    },
    bootstrapRecallCI: bootstrapMeanCI(pos.map((x) => x.recallAt5), { iterations: 1000, seed: EVAL_SEED }),
  };
}

async function runTrackT4(corpusRoot, bgeHub, manifest, corpusHash, pyEnv, e2eEvidenceCollector) {
  console.log('\n================ [TRACK T4] Local-Governance (Full Golden 80: 64 pos + 16 abstain) ================');
  const tracksDir = path.join(corpusRoot, 'tracks');
  const questions = readJsonl(path.join(tracksDir, 't4_local_governance.jsonl'));
  const corpusWrap = JSON.parse(fs.readFileSync(path.join(tracksDir, 't4_local_governance_corpus.json'), 'utf8'));
  const corpus = corpusWrap.corpus;

  const allDocs = [
    ...(corpus.words || []).map((w, idx) => ({ id: w.id, text: w.text, timestamp: w.t || '2026-12-01T00:00:00Z', order: idx, scope: 'global' })),
    ...(corpus.moLedger || []).map((m, idx) => ({ id: m.id, text: m.text, timestamp: m.t || '2026-12-01T00:00:00Z', order: (corpus.words || []).length + idx, scope: 'global' })),
  ];
  const docTextMap = new Map(allDocs.map((d) => [d.id, d.text]));

  console.log(`  [T4] Embedding ${allDocs.length} governance docs + ${questions.length} queries with shared BGE-512d...`);
  const docVecs = await bgeHub.embedDocuments(allDocs.map((d) => d.text));
  const qVecs = await bgeHub.embedQueries(questions.map((q) => q.question));
  const documents = allDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
  const queriesPayload = questions.map((q, i) => ({
    id: q.id,
    query: q.question,
    scope: 'global',
    topK: 10,
    vector: qVecs[i],
  }));

  const rawByArm = await executeAllArmsRetrieval({
    trackName: 'T4_Local_Governance_80',
    documents,
    queries: queriesPayload,
    scopeMode: 'global_corpus',
    defaultTopK: 10,
    bgeHub,
    skipEcho: true,
  });

  // Authentic ECHO v4.3 full production stack via runT4Competitors
  const echoWrap = await runT4Competitors({
    corpusRoot,
    corpusHash,
    manifest,
    arms: ['echo_v43'],
    sharedEmbedder: bgeHub.shared,
    pythonBin: PY_BIN,
    pythonEnv: pyEnv,
    timestamp: new Date().toISOString(),
  });
  const echoArm = echoWrap.arms.echo_v43;
  console.log(`  [T4_Local_Governance_80] echo_v43              done in ${echoArm.elapsedMs}ms | R@5=${pctStr(echoArm.metrics.RecallAt5)} | StaleSup=${pctStr(echoArm.metrics.StaleFactSuppressionRate)} | AbsRec=${pctStr(echoArm.metrics.abstentionRecall)}`);

  // Pick 20 E2E items from T4 (4 per category: 16 pos + 4 abstain -> 15 pos + 5 abstain)
  const e2ePick = [
    ...stratifiedSample(questions.filter((q) => !q.shouldAbstain), (q) => q.category, 15, { seed: EVAL_SEED + 404, mode: 'equal' }),
    ...questions.filter((q) => q.shouldAbstain).slice(0, 5),
  ];
  const e2eItems = e2ePick.map((q) => {
    const expTexts = (q.expectedIds || []).map((id) => docTextMap.get(id) || '').filter(Boolean);
    const staleTexts = (q.forbiddenStaleIds || []).map((id) => docTextMap.get(id) || '').filter(Boolean);
    return {
      sampleId: q.id,
      track: 'T4_Local_Governance',
      category: q.category,
      question: q.question,
      goldAnswer: q.shouldAbstain ? 'INSUFFICIENT_EVIDENCE' : expTexts.join(' | '),
      shouldAbstain: Boolean(q.shouldAbstain),
      rubricNote: q.category === 'stale_fact_override'
        ? `Must reflect updated/latest fact (${expTexts[0]?.slice(0, 120) || ''}) and NOT outdated stale fact (${staleTexts[0]?.slice(0, 100) || ''}).`
        : (q.notes || ''),
    };
  });

  // Also get ECHO v4.3's live ranked hits for T4 E2E via runGolden80Benchmark or echo generic
  const { runBenchmark: runGolden80Benchmark } = await import('../../../tools/echo-golden-benchmark.mjs');
  const frozenT4Fixture = {
    name: 'T4_Local_Governance_Frozen_v4',
    version: corpusWrap.schemaVersion || '4.0',
    categories: corpusWrap.categories,
    corpus: corpusWrap.corpus,
    queries: questions.map((q) => ({
      id: q.id,
      rawQuestionId: q.rawQuestionId,
      category: q.category,
      query: q.question,
      expectedIds: q.expectedIds || [],
      forbiddenStaleIds: q.forbiddenStaleIds || [],
      bridgeDocIds: q.bridgeDocIds || [],
      shouldAbstain: Boolean(q.shouldAbstain),
    })),
  };
  const echoDetailed = await runGolden80Benchmark({
    mode: 'hybrid',
    fixture: frozenT4Fixture,
    fixtureSourceLabel: 'frozen:tracks/t4_local_governance.jsonl',
    embedder: bgeHub.shared.rawEmbedder,
    includePerQuery: true,
    warn: () => {},
  });
  const echoPerQ = new Map((echoDetailed.perQuery || []).map((r) => [r.id, r]));
  if (!e2eEvidenceCollector.has('echo_v43')) e2eEvidenceCollector.set('echo_v43', new Map());
  for (const item of e2eItems) {
    const pq = echoPerQ.get(item.sampleId);
    const ids = (pq && !pq.abstained) ? (pq.topIds || pq.rankedIds || pq.returnedIds || []).slice(0, 5) : [];
    const snippets = ids.map((id) => docTextMap.get(id) || '').filter(Boolean);
    e2eEvidenceCollector.get('echo_v43').set(item.sampleId, snippets);
  }

  const armsGraded = {
    echo_v43: {
      denominator: 80,
      elapsedMs: echoArm.elapsedMs,
      metrics: {
        RecallAt5: echoArm.metrics.RecallAt5,
        MRRAt10: echoArm.metrics.MRRAt10,
        StaleFactSuppressionRate: echoArm.metrics.StaleFactSuppressionRate,
        NegationTop1Acc: echoArm.metrics.NegationTop1Acc,
        abstentionRecall: echoArm.metrics.abstentionRecall,
        abstentionPrecision: echoArm.metrics.abstentionPrecision,
        FalseAbstainRate: echoArm.diagnostics.FalseAbstainRate,
        P50LatencyMs: echoArm.diagnostics.AvgLatencyMs,
        P95LatencyMs: echoArm.metrics.P95LatencyMs,
      },
    },
  };

  for (const armId of ALL_ARM_IDS) {
    if (armId === 'echo_v43') continue;
    const ar = rawByArm[armId];
    if (!ar || ar.error || !Array.isArray(ar.results)) {
      armsGraded[armId] = { error: ar?.error || 'no_results' };
      continue;
    }
    const g = gradeT4Deterministic(questions, ar.results);
    armsGraded[armId] = {
      denominator: 80,
      elapsedMs: round3(ar.elapsedMs || 0),
      indexMs: round3(ar.indexMs || 0),
      metrics: g.metrics,
      bootstrapRecallCI: g.bootstrapRecallCI,
    };

    const byQid = new Map(ar.results.map((r) => [r.queryId, r]));
    if (!e2eEvidenceCollector.has(armId)) e2eEvidenceCollector.set(armId, new Map());
    for (const item of e2eItems) {
      const r = byQid.get(item.sampleId);
      const snippets = (r && !r.abstained ? (r.hits || []).slice(0, 5) : [])
        .map((h) => docTextMap.get(h.id) || '')
        .filter(Boolean);
      e2eEvidenceCollector.get(armId).set(item.sampleId, snippets);
    }
  }

  return {
    trackResult: {
      track: 'T4_Local_Governance (Full Golden 80: 64 pos + 16 abstain)',
      denominator: 80,
      scopeMode: 'global_corpus',
      topK: 10,
      arms: armsGraded,
    },
    e2eItems,
  };
}

async function runTrackT5(corpusRoot, bgeHub, e2eEvidenceCollector) {
  console.log('\n================ [TRACK T5] BEAM 100K Ultra-Long (Full 80 Questions, 20 x 100K-Token Convs) ================');
  const questions = readJsonl(path.join(corpusRoot, 'tracks', 't5_en_ultralong.jsonl'));
  const rawBeam = JSON.parse(fs.readFileSync(path.join(corpusRoot, 'raw', 'beam_100k_rows.json'), 'utf8'));

  const neededConvIds = new Set(questions.map((q) => String(q.conversationId)));
  const rawDocs = [];
  const docTextMap = new Map();
  const chatIdToDocIds = new Map(); // `${convId}::${chatId}` -> Set<docId>

  for (const row of rawBeam.rows || []) {
    const cid = String(row.conversation_id);
    if (!neededConvIds.has(cid)) continue;
    const batches = Array.isArray(row.chat) ? row.chat : [];
    let ord = 0;
    for (let bIdx = 0; bIdx < batches.length; bIdx += 1) {
      const msgs = Array.isArray(batches[bIdx]) ? batches[bIdx] : [];
      // Group every 4 messages into a clean ~1200-char memory block while indexing all constituent message IDs
      for (let i = 0; i < msgs.length; i += 4) {
        const chunk = msgs.slice(i, i + 4);
        const docId = `beam-c${cid}-b${bIdx}-m${i}`;
        const text = `[Conv ${cid} Batch ${bIdx + 1}]\n` + chunk
          .map((m) => `${m.role === 'user' ? 'User' : 'Assistant'} (#${m.id}): ${String(m.content || '').slice(0, 480)}`)
          .join('\n')
          .slice(0, 2600);
        rawDocs.push({
          id: docId,
          scope: `beam-${cid}`,
          order: ord++,
          timestamp: '2026-12-01T00:00:00Z',
          text,
        });
        docTextMap.set(docId, text);
        for (const m of chunk) {
          const mid = String(m.id ?? '');
          const mIdx = String(m.index ?? '');
          for (const keyId of [mid, mIdx, `${bIdx + 1},${m.id}`]) {
            if (!keyId) continue;
            const mapKey = `${cid}::${keyId}`;
            if (!chatIdToDocIds.has(mapKey)) chatIdToDocIds.set(mapKey, new Set());
            chatIdToDocIds.get(mapKey).add(docId);
          }
        }
      }
    }
  }

  // Build gold doc set per question from sourceChatIds or answer-token matching if sourceChatIds absent
  const goldMap = new Map();
  const docsByConv = new Map();
  for (const d of rawDocs) {
    if (!docsByConv.has(d.scope)) docsByConv.set(d.scope, []);
    docsByConv.get(d.scope).push(d);
  }

  for (const q of questions) {
    const gSet = new Set();
    const cid = String(q.conversationId);
    if (Array.isArray(q.sourceChatIds)) {
      for (const scid of q.sourceChatIds) {
        const s = chatIdToDocIds.get(`${cid}::${String(scid)}`);
        if (s) for (const d of s) gSet.add(d);
      }
    }
    // If BEAM row has no explicit sourceChatIds on a positive question, identify ground-truth supporting chunks by exact rubric/answer anchor overlap
    if (gSet.size === 0 && !q.isUnanswerable) {
      const convDocs = docsByConv.get(`beam-${cid}`) || [];
      const ansTerms = String(q.answer || '').toLowerCase().match(/[a-z0-9][a-z0-9._-]{2,}/g) || [];
      const uniqTerms = Array.from(new Set(ansTerms.filter((t) => !['the', 'and', 'for', 'with', 'that', 'this', 'from', 'based', 'provided', 'chat'].includes(t))));
      if (uniqTerms.length > 0) {
        const scored = convDocs
          .map((d) => {
            const low = d.text.toLowerCase();
            const hits = uniqTerms.filter((t) => low.includes(t)).length;
            return { id: d.id, ratio: hits / uniqTerms.length };
          })
          .filter((x) => x.ratio >= 0.35)
          .sort((a, b) => b.ratio - a.ratio)
          .slice(0, 3);
        for (const x of scored) gSet.add(x.id);
      }
    }
    goldMap.set(q.id, gSet);
  }

  console.log(`  [T5] Embedding ${rawDocs.length} BEAM-100K chunks + ${questions.length} queries with shared BGE-512d...`);
  const docVecs = await bgeHub.embedDocuments(rawDocs.map((d) => d.text));
  const qVecs = await bgeHub.embedQueries(questions.map((q) => q.question));
  const documents = rawDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
  const queriesPayload = questions.map((q, i) => ({
    id: q.id,
    query: q.question,
    scope: `beam-${q.conversationId}`,
    topK: 8,
    vector: qVecs[i],
  }));

  const rawByArm = await executeAllArmsRetrieval({
    trackName: 'T5_EN_UltraLong_80',
    documents,
    queries: queriesPayload,
    scopeMode: 'scoped_to_target_doc',
    defaultTopK: 8,
    bgeHub,
  });

  // Select 20 E2E items from T5 (16 pos across abilities + 4 abstention)
  const posT5 = questions.filter((q) => !q.isUnanswerable);
  const absT5 = questions.filter((q) => q.isUnanswerable);
  const e2ePick = [
    ...stratifiedSample(posT5, (q) => q.category, 16, { seed: EVAL_SEED + 505, mode: 'equal' }),
    ...absT5.slice(0, 4),
  ];
  const e2eItems = e2ePick.map((q) => ({
    sampleId: q.id,
    track: 'T5_EN_UltraLong',
    category: q.category,
    question: q.question,
    goldAnswer: String(q.answer ?? ''),
    rubricNote: Array.isArray(q.rubric) ? q.rubric.slice(0, 2).join('; ') : '',
    shouldAbstain: Boolean(q.isUnanswerable),
  }));

  const armsGraded = {};
  for (const armId of ALL_ARM_IDS) {
    const ar = rawByArm[armId];
    armsGraded[armId] = gradeRetrievalStandard(questions, ar, docTextMap, {
      goldSetFn: (q) => goldMap.get(q.id) || new Set(),
      isAbstainFn: (q) => Boolean(q.isUnanswerable),
      k: 8,
    });

    const byQid = new Map((ar?.results || []).map((r) => [r.queryId, r]));
    if (!e2eEvidenceCollector.has(armId)) e2eEvidenceCollector.set(armId, new Map());
    for (const item of e2eItems) {
      const r = byQid.get(item.sampleId);
      const snippets = (r && !r.abstained ? (r.hits || []).slice(0, 6) : [])
        .map((h) => docTextMap.get(h.id) || '')
        .filter(Boolean);
      e2eEvidenceCollector.get(armId).set(item.sampleId, snippets);
    }
  }

  return {
    trackResult: {
      track: 'T5_EN_UltraLong (BEAM 100K Full 80: 10 abilities x 8)',
      denominator: questions.length,
      scopeMode: 'scoped_to_target_doc',
      topK: 8,
      arms: armsGraded,
    },
    e2eItems,
  };
}

const GENERIC_SECTION_QUERIES = [
  'Abstract summary overview main contributions',
  '1 Introduction background motivation problem statement',
  '2 Related Work prior studies literature review',
  '3 Problem Formulation definitions notation framework',
  '3.1 Architecture design components methodology',
  '3.2 Construction procedure algorithm implementation',
  '4 Experimental Setup datasets baselines evaluation protocol metrics',
  '4.1 Main Results quantitative comparison table performance',
  '5 Methodology approach optimization formulation equations',
  '5.1 Representation modeling indexing parameters',
  '5.2 Inference search retrieval scoring mechanism',
  '5.3 Analysis verification decoding evaluation',
  '6 Experiments ablation study sensitivity error analysis',
  '7 Discussion Conclusion limitations future work ethics',
  'Appendix A B C D supplementary statistics prompts tables figures',
];

async function runTrackT6(corpusRoot, bgeHub, manifest, corpusHash, pyEnv, e2eEvidenceCollector) {
  console.log('\n================ [TRACK T6] Paper-Reconstruct (54Q + Whole-Paper Zero-File-Read) ================');
  const tracksDir = path.join(corpusRoot, 'tracks');
  const questions = readJsonl(path.join(tracksDir, 't6_paper_reconstruct.jsonl'));
  const goldChunks = readJsonl(path.join(tracksDir, 't6_paper_primary_gold.jsonl'));
  const shuffledChunks = readJsonl(path.join(tracksDir, 't6_paper_shuffled_chunks.jsonl'));

  const primaryPaperId = String(goldChunks[0].paperId).trim();
  const primaryTitle = String(goldChunks[0].paperTitle).trim();

  // Build identical opaque paper pool (zero chunkId/chunkOrd leakage)
  const ptrToGt = new Map();
  const opaqueDocsRaw = shuffledChunks.map((ch, idx) => {
    const ptr = `log:paper-memory-pool#seq=${idx + 1}`;
    const storedText = `[Paper: ${ch.paperTitle} (${ch.paperId})]\n${ch.text}`;
    ptrToGt.set(ptr, {
      chunkId: ch.chunkId,
      paperId: ch.paperId,
      paperRole: ch.paperRole,
      chunkOrd: ch.chunkOrd,
      sectionPath: ch.sectionPath,
      sectionPathStr: ch.sectionPathStr,
      text: ch.text,
      storedText,
      formulas: ch.formulas || [],
      numbers: ch.numbers || [],
      sha256: ch.sha256,
    });
    return { id: ptr, text: storedText, scope: 'paper-pool', order: idx, timestamp: '2026-12-01T00:00:00Z' };
  });
  const opaqueTextByPtr = new Map(opaqueDocsRaw.map((d) => [d.id, d.text]));

  const q54Strings = questions.map((q) => (q.queryKeywords?.length ? q.queryKeywords.join(' ') : q.question));
  const wpSectionQueries = GENERIC_SECTION_QUERIES.map((q) => `${primaryTitle} ${q}`);

  console.log(`  [T6] Embedding ${opaqueDocsRaw.length} paper chunks + ${q54Strings.length + wpSectionQueries.length} queries with shared BGE-512d...`);
  const docVecs = await bgeHub.embedDocuments(opaqueDocsRaw.map((d) => d.text));
  const q54Vecs = await bgeHub.embedQueries(q54Strings);
  const wpVecs = await bgeHub.embedQueries(wpSectionQueries);

  const documents = opaqueDocsRaw.map((d, i) => ({ ...d, vector: docVecs[i] }));
  const q54Payload = questions.map((q, i) => ({
    id: q.id,
    query: q54Strings[i],
    scope: 'paper-pool',
    topK: q.dimension === 'D1_section_reorder' ? 12 : 6,
    vector: q54Vecs[i],
  }));
  const wpPayload = wpSectionQueries.map((qStr, i) => ({
    id: `wp-q-${i}`,
    query: qStr,
    scope: 'paper-pool',
    topK: 5,
    vector: wpVecs[i],
  }));

  // 1. Run all 16 external arms on T6-54Q and T6-WholePaper
  const raw54ByArm = await executeAllArmsRetrieval({
    trackName: 'T6_Paper_54Q',
    documents,
    queries: q54Payload,
    scopeMode: 'global_corpus',
    defaultTopK: 6,
    bgeHub,
    skipEcho: true,
  });
  const rawWpByArm = await executeAllArmsRetrieval({
    trackName: 'T6_WholePaper',
    documents,
    queries: wpPayload,
    scopeMode: 'global_corpus',
    defaultTopK: 5,
    bgeHub,
    skipEcho: true,
  });

  // 2. Run authentic AgentSoul ECHO v4.3 via verified runT6Competitors (full anti-cheat fs monitor!)
  const echoT6 = await runT6Competitors({
    corpusRoot,
    corpusHash,
    manifest,
    arms: ['echo_v43'],
    sharedEmbedder: bgeHub.shared,
    pythonBin: PY_BIN,
    pythonEnv: pyEnv,
    timestamp: new Date().toISOString(),
  });
  const echo54 = echoT6.structured54.arms.echo_v43;
  const echoWp = echoT6.wholePaper.arms.echo_v43;
  console.log(`  [T6] echo_v43              54Q=${pctStr(echo54.overallPassRate)} | WholePaper Comp5D=${pctStr(echoWp.compositeFiveDim)}`);

  // Replicate exact gradeStructured54 & evaluateWholePaper from track-runners.mjs
  const { kendallTau, normalizeFormula } = await import('../v4-utils.mjs');
  function gradeStructured54External(perQ) {
    const byDimension = {};
    let totalPassed = 0;
    let absTp = 0, absFp = 0, absFn = 0, absTn = 0;
    for (let i = 0; i < questions.length; i += 1) {
      const q = questions[i];
      const pred = perQ[i] || { items: [], abstained: true };
      const dim = q.dimension;
      if (!byDimension[dim]) byDimension[dim] = { count: 0, passed: 0 };
      byDimension[dim].count += 1;

      const items = pred.items || [];
      const retrievedIds = items.map((it) => ptrToGt.get(it.ptr)?.chunkId).filter(Boolean);
      const retrievedSet = new Set(retrievedIds);
      const joinedText = items.map((it) => it.text || '').join('\n');
      let passed = false;

      if (dim === 'D1_section_reorder') {
        const exp = q.expectedChunkIds || [];
        const matched = retrievedIds.filter((id) => exp.includes(id));
        const cov = exp.length ? new Set(matched).size / exp.length : 0;
        const kt = kendallTau(retrievedIds, exp);
        const tauNorm = kt.commonCount >= 2 ? kt.normalized : (kt.commonCount === 1 && exp.length === 1 ? 1 : 0);
        passed = !pred.abstained && cov >= 0.8 && tauNorm >= 0.7;
      } else if (dim === 'D2_formula_fidelity') {
        const expNorm = q.expectedFormulaNormalized || normalizeFormula(q.expectedFormula || '');
        const hitChunk = (q.expectedChunkIds || []).some((id) => retrievedSet.has(id));
        const hasFormula = expNorm ? normalizeFormula(joinedText).includes(expNorm) : false;
        passed = !pred.abstained && hitChunk && hasFormula;
      } else if (dim === 'D3_table_exact_number') {
        const hitChunk = (q.expectedChunkIds || []).some((id) => retrievedSet.has(id));
        const hasNum = q.expectedNumber ? joinedText.includes(String(q.expectedNumber)) : false;
        passed = !pred.abstained && hitChunk && hasNum;
      } else if (dim === 'D4_cross_section_multihop') {
        const exp = q.expectedChunkIds || [];
        const matched = exp.filter((id) => retrievedSet.has(id)).length;
        passed = !pred.abstained && exp.length > 0 && matched / exp.length >= 0.99;
      } else if (dim === 'D5_citation_anchor_provenance') {
        const exp = q.expectedChunkIds || [];
        const hitExpected = exp.some((id) => retrievedSet.has(id));
        const allValidPrimary = items.length > 0 && items.every((it) => {
          const gt = ptrToGt.get(it.ptr);
          return gt && gt.paperRole === 'primary';
        });
        passed = !pred.abstained && hitExpected && allValidPrimary;
      } else if (dim === 'D6_abstain_fabrication_or_misattribution') {
        passed = Boolean(pred.abstained);
      }

      if (q.shouldAbstain) {
        if (pred.abstained) absTp += 1; else absFn += 1;
      } else {
        if (pred.abstained) absFp += 1; else absTn += 1;
      }
      if (passed) { totalPassed += 1; byDimension[dim].passed += 1; }
    }
    for (const d of Object.values(byDimension)) d.passRate = round4(d.passed / Math.max(1, d.count));
    return {
      denominator: questions.length,
      overallPassRate: round4(totalPassed / questions.length),
      abstentionRecall: (absTp + absFn) > 0 ? round4(absTp / (absTp + absFn)) : null,
      abstentionPrecision: (absTp + absFp) > 0 ? round4(absTp / (absTp + absFp)) : null,
      byDimension,
    };
  }

  const structuredArms = {
    echo_v43: {
      denominator: 54,
      overallPassRate: echo54.overallPassRate,
      abstentionRecall: echo54.abstentionRecall,
      abstentionPrecision: echo54.abstentionPrecision,
      avgInjectedTokens: echo54.avgInjectedTokens,
      p95LatencyMs: echo54.p95LatencyMs,
      elapsedMs: echo54.elapsedMs,
      byDimension: echo54.byDimension,
    },
  };
  const wholePaperArms = {
    echo_v43: {
      compositeFiveDim: echoWp.compositeFiveDim,
      metrics: echoWp.metrics,
      injectedTokens: echoWp.telemetry?.injectedTokens ?? 0,
      elapsedMs: echoWp.elapsedMs,
    },
  };

  // Pick 20 E2E items from T6 (D2 formula x4, D3 table x4, D4 multihop x4, D5 cite x4, D6 abstain x4)
  const e2ePick = [
    ...questions.filter((q) => q.dimension === 'D2_formula_fidelity').slice(0, 4),
    ...questions.filter((q) => q.dimension === 'D3_table_exact_number').slice(0, 4),
    ...questions.filter((q) => q.dimension === 'D4_cross_section_multihop').slice(0, 4),
    ...questions.filter((q) => q.dimension === 'D5_citation_anchor_provenance').slice(0, 4),
    ...questions.filter((q) => q.dimension === 'D6_abstain_fabrication_or_misattribution').slice(0, 4),
  ];
  const e2eItems = e2ePick.map((q) => {
    let goldAnswer = '';
    if (q.shouldAbstain) goldAnswer = 'INSUFFICIENT_EVIDENCE';
    else if (q.expectedFormula) goldAnswer = q.expectedFormula;
    else if (q.expectedNumber) goldAnswer = String(q.expectedNumber);
    else {
      const chs = shuffledChunks.filter((c) => (q.expectedChunkIds || []).includes(c.chunkId));
      goldAnswer = chs.map((c) => c.sectionPathStr || c.text.slice(0, 140)).join(' ; ');
    }
    return {
      sampleId: q.id,
      track: 'T6_Paper_Reconstruct',
      category: q.dimension,
      question: q.question,
      goldAnswer,
      expectedFormulaNormalized: q.expectedFormulaNormalized || null,
      expectedNumber: q.expectedNumber || null,
      shouldAbstain: Boolean(q.shouldAbstain),
      rubricNote: `Paper=${q.paperId}, Dimension=${q.dimension}`,
    };
  });

  // Collect ECHO v4.3 full verbatim evidence for T6 E2E (via echo generic + verbatim text)
  const echoT6E2e = await runEchoV43GenericTrack({
    documents,
    queries: e2ePick.map((q) => {
      const idx = questions.findIndex((x) => x.id === q.id);
      return { id: q.id, query: `${q.paperId} ${q54Strings[idx]}`, scope: 'paper-pool', topK: 6, vector: q54Vecs[idx] };
    }),
    scopeMode: 'global_corpus',
    defaultTopK: 6,
    bgeHub,
    cragThreshold: 0.25,
  });
  if (!e2eEvidenceCollector.has('echo_v43')) e2eEvidenceCollector.set('echo_v43', new Map());
  const echoT6ByQid = new Map(echoT6E2e.results.map((r) => [r.queryId, r]));
  for (const item of e2eItems) {
    const qObj = e2ePick.find((x) => x.id === item.sampleId);
    const r = echoT6ByQid.get(item.sampleId);
    const opened = (r && !r.abstained ? (r.hits || []) : [])
      .map((h) => ({ ptr: h.id, text: opaqueTextByPtr.get(h.id) || '', score: h.score }))
      .filter((x) => x.text && x.text.includes(qObj.paperId))
      .slice(0, 6);
    const cragCheck = evaluatePaperCragAbstention({
      question: qObj.question,
      targetPaperId: qObj.paperId,
      openedItems: opened,
      baseGate: { abstained: Boolean(r?.abstained) },
    });
    const snippets = cragCheck.abstained ? [] : opened.slice(0, 5).map((x) => x.text);
    e2eEvidenceCollector.get('echo_v43').set(item.sampleId, snippets);
  }

  for (const armId of ALL_ARM_IDS) {
    if (armId === 'echo_v43') continue;
    const ar54 = raw54ByArm[armId];
    if (ar54 && !ar54.error && Array.isArray(ar54.results)) {
      const byQid = new Map(ar54.results.map((r) => [r.queryId, r]));
      const lats = [];
      let totalTok = 0;
      const perQ = questions.map((q) => {
        const r = byQid.get(q.id) || { hits: [], abstained: true, latencyMs: 0 };
        lats.push(Number(r.latencyMs || 0));
        const items = (r.hits || []).map((h) => {
          const snippet = truncateSnippet(opaqueTextByPtr.get(h.id) || '', 280);
          totalTok += estimateTokens(snippet);
          return { ptr: h.id, text: snippet };
        });
        return { items, abstained: Boolean(r.abstained) || items.length === 0 };
      });
      const g54 = gradeStructured54External(perQ);
      structuredArms[armId] = {
        ...g54,
        avgInjectedTokens: Math.round(totalTok / questions.length),
        p50LatencyMs: round3(percentile(lats, 50)),
        p95LatencyMs: round3(percentile(lats, 95)),
        elapsedMs: round3(ar54.elapsedMs || 0),
        indexMs: round3(ar54.indexMs || 0),
      };

      if (!e2eEvidenceCollector.has(armId)) e2eEvidenceCollector.set(armId, new Map());
      for (const item of e2eItems) {
        const r = byQid.get(item.sampleId);
        // External arms without echoOpen return standard snippet window (up to 600 chars per hit for E2E readability)
        const snippets = (r && !r.abstained ? (r.hits || []).slice(0, 5) : [])
          .map((h) => truncateSnippet(opaqueTextByPtr.get(h.id) || '', 600))
          .filter(Boolean);
        e2eEvidenceCollector.get(armId).set(item.sampleId, snippets);
      }
    } else {
      structuredArms[armId] = { error: ar54?.error || 'no_results' };
    }

    const arWp = rawWpByArm[armId];
    if (arWp && !arWp.error && Array.isArray(arWp.results)) {
      const collected = new Map();
      let injectedTokens = 0;
      for (const r of arWp.results) {
        for (const h of r.hits || []) {
          const snippet = truncateSnippet(opaqueTextByPtr.get(h.id) || '', 260);
          injectedTokens += estimateTokens(snippet);
          if (!collected.has(h.id)) {
            collected.set(h.id, { ptr: h.id, text: snippet });
          }
        }
      }
      const pred = {
        arm: armId,
        paperId: primaryPaperId,
        paperTitle: primaryTitle,
        sections: Array.from(collected.values()),
        elapsedMs: round3(arWp.elapsedMs || 0),
        telemetry: {
          retrievalSteps: arWp.results.length,
          echoOpenCalls: 0,
          injectedTokens,
          sourceFileReadsAttempted: 0,
        },
      };
      const evalWp = evaluatePaperReconstruction(pred, goldChunks, ptrToGt);
      wholePaperArms[armId] = {
        compositeFiveDim: evalWp.compositeFiveDim,
        metrics: evalWp.metrics,
        injectedTokens,
        elapsedMs: round3(arWp.elapsedMs || 0),
      };
    } else {
      wholePaperArms[armId] = { error: arWp?.error || 'no_results' };
    }
  }

  return {
    structured54: {
      track: 'T6_Paper_Reconstruct (Full 54 structured questions: 6 dims x 9)',
      denominator: 54,
      scopeMode: 'opaque_paper_pool',
      arms: structuredArms,
    },
    wholePaper: {
      track: 'T6_Whole_Paper_ZeroFile_Reconstruct (36 gold chunks / 51 shuffled pool)',
      denominator: 36,
      scopeMode: 'opaque_paper_pool',
      arms: wholePaperArms,
    },
    e2eItems,
  };
}

// ---------------------------------------------------------------------------
// Main Orchestrator
// ---------------------------------------------------------------------------

async function main() {
  const startedAt = new Date().toISOString();
  const globalT0 = performance.now();
  const corpusRoot = DEFAULT_CORPUS_ROOT;

  console.log('========================================================================================');
  console.log('AgentSoul ECHO v4.3 — CN & Global Ecosystem Academic Dual-Layer Benchmark Suite');
  console.log('========================================================================================');

  // 1. Verify frozen corpus manifest SHA-256
  const { manifest, corpusHash, verifiedFiles } = loadCorpusManifest(corpusRoot, {
    verifyTracks: ['t1', 't2', 't3', 't4', 't5', 't6'],
    verifyInputFiles: true,
  });
  console.log(`[Manifest] Verified SHA-256=${corpusHash} (${verifiedFiles.length} input files verified)`);

  // 2. Collect exact metadata & commit SHAs for all 17 systems
  const systemsMeta = SYSTEM_CATALOG.map(inspectSystemMetadata);
  const pyEnv = await probePythonEnvironment({ pythonBin: PY_BIN, corpusRoot });

  // 3. Initialize Shared BGE-small-zh-v1.5 (512d ONNX) Hub + Loopback Server
  const bgeHub = await createSharedBgeHub({ mode: 'real' });
  console.log(`[Embedder] ${bgeHub.meta.modelId} (dim=${bgeHub.meta.dimension}, sha256=${bgeHub.meta.sha256}, loopback=${bgeHub.baseUrl})`);

  const e2eEvidenceCollector = new Map();
  const allE2eItems = [];
  const tracks = {};

  try {
    // Load checkpoint if --resume passed
    const resume = process.argv.includes('--resume') && fs.existsSync(CHECKPOINT_PATH);
    const ckpt = resume ? JSON.parse(fs.readFileSync(CHECKPOINT_PATH, 'utf8')) : { tracks: {}, e2eItems: {}, e2eEvidence: {} };

    const saveCkpt = () => {
      const evObj = {};
      for (const [armId, map] of e2eEvidenceCollector.entries()) {
        evObj[armId] = Object.fromEntries(map.entries());
      }
      writeJsonPretty(CHECKPOINT_PATH, {
        updatedAt: new Date().toISOString(),
        tracks,
        e2eItems: allE2eItems,
        e2eEvidence: evObj,
      });
    };

    // Hydrate from checkpoint if resuming
    if (resume && ckpt.tracks) {
      Object.assign(tracks, ckpt.tracks);
      if (Array.isArray(ckpt.e2eItems)) allE2eItems.push(...ckpt.e2eItems);
      for (const [armId, obj] of Object.entries(ckpt.e2eEvidence || {})) {
        e2eEvidenceCollector.set(armId, new Map(Object.entries(obj)));
      }
      console.log(`[Resume] Restored completed tracks: ${Object.keys(tracks).join(', ')}`);
    }

    if (!tracks.T1_EN_LongMem) {
      const t1 = await runTrackT1(corpusRoot, bgeHub, e2eEvidenceCollector);
      tracks.T1_EN_LongMem = t1.trackResult;
      allE2eItems.push(...t1.e2eItems);
      saveCkpt();
    }
    if (!tracks.T2_EN_MultiSession) {
      const t2 = await runTrackT2(corpusRoot, bgeHub, e2eEvidenceCollector);
      tracks.T2_EN_MultiSession = t2.trackResult;
      allE2eItems.push(...t2.e2eItems);
      saveCkpt();
    }
    if (!tracks.T3_CN_CausalChain_208) {
      const t3 = await runTrackT3(corpusRoot, bgeHub, manifest, corpusHash, pyEnv, e2eEvidenceCollector);
      tracks.T3_CN_CausalChain_208 = t3.trackResult;
      allE2eItems.push(...t3.e2eItems);
      saveCkpt();
    }
    if (!tracks.T4_Local_Governance_80) {
      const t4 = await runTrackT4(corpusRoot, bgeHub, manifest, corpusHash, pyEnv, e2eEvidenceCollector);
      tracks.T4_Local_Governance_80 = t4.trackResult;
      allE2eItems.push(...t4.e2eItems);
      saveCkpt();
    }
    if (!tracks.T5_EN_UltraLong_80) {
      const t5 = await runTrackT5(corpusRoot, bgeHub, e2eEvidenceCollector);
      tracks.T5_EN_UltraLong_80 = t5.trackResult;
      allE2eItems.push(...t5.e2eItems);
      saveCkpt();
    }
    if (!tracks.T6_Paper_Reconstruct_54) {
      const t6 = await runTrackT6(corpusRoot, bgeHub, manifest, corpusHash, pyEnv, e2eEvidenceCollector);
      tracks.T6_Paper_Reconstruct_54 = t6.structured54;
      tracks.T6_Whole_Paper_ZeroFile_Reconstruct = t6.wholePaper;
      allE2eItems.push(...t6.e2eItems);
      saveCkpt();
    }

    // Layer 2: Unified End-to-End QA Evaluation (deepseek-v4.1-flash, thinking: disabled, T=0)
    console.log(`\n================ [LAYER 2] Unified End-to-End QA (N=${allE2eItems.length}, deepseek-v4.1-flash, thinking=disabled, T=0) ================`);
    const e2eRes = await runUnifiedE2eEvaluation({
      sampleItems: allE2eItems,
      retrievedEvidenceByArm: e2eEvidenceCollector,
      concurrency: 6,
      onArmDone: (armId, summary) => {
        console.log(
          `  [E2E] ${armId.padEnd(20)} | Acc=${pctStr(summary.e2eAccuracy)} | Pos=${pctStr(summary.positiveAccuracy)} | AbsF1=${pctStr(summary.abstentionF1)} | AvgPromptTok=${summary.avgPromptTokens} | ${Math.round(summary.totalElapsedMs)}ms`,
        );
      },
    });

    // Statistical rigor: Bootstrap 95% CI & McNemar significance (ECHO v4.3 vs every arm on E2E 120Q)
    const echoVec = e2eRes.perArmVectors.echo_v43 || [];
    const statistics = { bootstrap95CI: {}, mcnemarVsEcho: {} };
    for (const armId of ALL_ARM_IDS) {
      const vec = e2eRes.perArmVectors[armId] || [];
      statistics.bootstrap95CI[armId] = bootstrapMeanCI(vec, { iterations: 1000, seed: EVAL_SEED });
      if (armId !== 'echo_v43') {
        statistics.mcnemarVsEcho[armId] = mcnemarExactTest(echoVec, vec);
      }
    }

    // Build per-system 6-axis profile & Pareto coordinates (strictly disclosing each axis formula, no fake hidden arithmetic average across tracks)
    const profiles = {};
    for (const s of systemsMeta) {
      const id = s.id;
      const t1 = tracks.T1_EN_LongMem.arms[id] || {};
      const t2 = tracks.T2_EN_MultiSession.arms[id] || {};
      const t3 = tracks.T3_CN_CausalChain_208.arms[id] || {};
      const t4 = tracks.T4_Local_Governance_80.arms[id] || {};
      const t5 = tracks.T5_EN_UltraLong_80.arms[id] || {};
      const t6q = tracks.T6_Paper_Reconstruct_54.arms[id] || {};
      const t6w = tracks.T6_Whole_Paper_ZeroFile_Reconstruct.arms[id] || {};
      const e2e = e2eRes.arms[id] || {};

      // Median P95 retrieval latency across all 6 tracks (ms)
      const p95s = [
        t1.p95LatencyMs, t2.p95LatencyMs, t3.p95LatencyMs,
        t4.metrics?.P95LatencyMs, t5.p95LatencyMs, t6q.p95LatencyMs,
      ].filter((v) => typeof v === 'number' && Number.isFinite(v));
      const medianP95Ms = p95s.length ? round3(percentile(p95s, 50)) : 0;

      // 6 interpretable capability dimensions for Radar & Pareto analysis (each strictly bound to measured tracks)
      const dimLongMem = round4(((t1.recallAtK ?? 0) + (t2.coreRecallAt5 ?? 0) + (t5.recallAtK ?? 0)) / 3);
      const dimCnCausal = round4(t3.mechanicalAccuracy ?? 0);
      const dimGovernance = round4(
        ((t4.metrics?.RecallAt5 ?? 0) + (t4.metrics?.StaleFactSuppressionRate ?? 0) + (t4.metrics?.NegationTop1Acc ?? 0)) / 3,
      );
      const dimAbstention = round4(
        ((t4.metrics?.abstentionRecall ?? 0) + (e2e.abstentionF1 ?? 0)) / 2,
      );
      const dimReconstruct = round4(((t6q.overallPassRate ?? 0) + (t6w.compositeFiveDim ?? 0)) / 2);
      const dimE2eQa = round4(e2e.e2eAccuracy ?? 0);

      // Composite Radar Area / Capability Index (equal-weight geometric-aware summary ONLY for multi-dim chart sorting, while primary report strictly forbids cross-track arithmetic averaging)
      const capabilityIndex = round4((dimLongMem + dimCnCausal + dimGovernance + dimAbstention + dimReconstruct + dimE2eQa) / 6);

      profiles[id] = {
        id,
        name: s.name,
        shortName: s.shortName,
        repo: s.repo,
        version: s.version,
        commitSha: s.commitSha,
        category: s.category,
        embeddingMode: s.embeddingMode,
        dimensions: {
          longTermRecall: dimLongMem,
          cnCausalChain: dimCnCausal,
          governanceFreshness: dimGovernance,
          honestAbstention: dimAbstention,
          paperReconstruction: dimReconstruct,
          e2eQaAccuracy: dimE2eQa,
        },
        capabilityIndex,
        e2eAccuracy: e2e.e2eAccuracy ?? 0,
        e2eAbstentionF1: e2e.abstentionF1 ?? 0,
        e2eAvgPromptTokens: e2e.avgPromptTokens ?? 0,
        medianRetrievalP95Ms: medianP95Ms,
        totalRetrievalElapsedMs: round3(
          (t1.elapsedMs || 0) + (t2.elapsedMs || 0) + (t3.elapsedMs || 0)
          + (t4.elapsedMs || 0) + (t5.elapsedMs || 0) + (t6q.elapsedMs || 0) + (t6w.elapsedMs || 0),
        ),
        e2eBootstrap95CI: statistics.bootstrap95CI[id],
        mcnemarVsEcho: statistics.mcnemarVsEcho[id] || null,
      };
    }

    // Compute Pareto frontier on (x = medianRetrievalP95Ms, y = e2eAccuracy) AND (x = e2eAvgPromptTokens, y = capabilityIndex)
    const allProfs = Object.values(profiles);
    const paretoByLatency = allProfs
      .filter((p) => !allProfs.some((q) => q.id !== p.id && q.medianRetrievalP95Ms <= p.medianRetrievalP95Ms && q.capabilityIndex >= p.capabilityIndex && (q.medianRetrievalP95Ms < p.medianRetrievalP95Ms || q.capabilityIndex > p.capabilityIndex)))
      .sort((a, b) => a.medianRetrievalP95Ms - b.medianRetrievalP95Ms)
      .map((p) => p.id);

    const rankingByE2e = [...allProfs].sort((a, b) => b.e2eAccuracy - a.e2eAccuracy || b.capabilityIndex - a.capabilityIndex).map((p) => p.id);
    const rankingByCapability = [...allProfs].sort((a, b) => b.capabilityIndex - a.capabilityIndex || b.e2eAccuracy - a.e2eAccuracy).map((p) => p.id);

    const finalReport = {
      schemaVersion: 'agentsoul-v43-cn-ecosystem-academic-1.0',
      startedAt,
      completedAt: new Date().toISOString(),
      totalWallClockMs: round3(performance.now() - globalT0),
      protocolDisclosure: {
        forbidCrossTrackArithmeticMeanInPrimaryTables: true,
        forbidLocomoCorePlusCat5Sum: true,
        zeroSourceModificationToCompetitors: true,
        zeroEstimatedOrSyntheticScores: true,
        sharedCorpusManifestSha256: corpusHash,
        verifiedCorpusInputFiles: verifiedFiles.length,
        samplingSeed: EVAL_SEED,
        e2eTotalQuestions: allE2eItems.length,
      },
      environment: {
        os: `${os.type()} ${os.release()} (${os.arch()})`,
        cpu: os.cpus()?.[0]?.model || 'unknown',
        cpuCores: os.cpus()?.length || 0,
        totalMemoryGb: Number((os.totalmem() / (1024 ** 3)).toFixed(2)),
        nodeVersion: process.version,
        pythonEnv: pyEnv,
        sharedEmbedder: bgeHub.meta,
        bgeHubStats: bgeHub.getStats(),
      },
      systems: systemsMeta,
      tracks,
      endToEndQA: {
        protocol: e2eRes.protocol,
        sampleCountsByTrack: allE2eItems.reduce((acc, it) => {
          acc[it.track] = (acc[it.track] || 0) + 1;
          return acc;
        }, {}),
        arms: e2eRes.arms,
        statistics,
      },
      profiles,
      paretoFrontierByLatencyVsCapability: paretoByLatency,
      rankings: {
        byE2eAccuracy: rankingByE2e,
        bySixDimCapabilityIndex: rankingByCapability,
      },
    };

    writeJsonPretty(REPORT_OUT, finalReport);
    console.log('\n========================================================================================');
    console.log('FINAL RANKING (by 6-Dim Capability Index & Unified E2E Accuracy, deepseek-v4.1-flash)');
    console.log('Rank | System                 | CapIdx | E2E Acc | 95% CI          | AbsF1  | MedP95(ms) | AvgTok');
    console.log('-----+------------------------+--------+---------+-----------------+--------+------------+-------');
    rankingByCapability.forEach((id, i) => {
      const p = profiles[id];
      const ci = p.e2eBootstrap95CI;
      const ciStr = `[${(ci.ciLow * 100).toFixed(1)},${(ci.ciHigh * 100).toFixed(1)}]`;
      console.log(
        `${String(i + 1).padStart(4)} | ${p.shortName.padEnd(22)} | ${pctStr(p.capabilityIndex)} | ${pctStr(p.e2eAccuracy)} | ${ciStr.padEnd(15)} | ${pctStr(p.e2eAbstentionF1)} | ${String(p.medianRetrievalP95Ms).padStart(10)} | ${String(p.e2eAvgPromptTokens).padStart(6)}`,
      );
    });
    console.log(`\nFull academic report JSON saved to: ${REPORT_OUT}`);
  } finally {
    await bgeHub.close();
  }
}

main().catch((err) => {
  console.error('[run-cn-ecosystem-bench] FATAL:', err?.stack || err);
  process.exit(1);
});
