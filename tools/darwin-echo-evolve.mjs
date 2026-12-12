#!/usr/bin/env node
/**
 * Darwin-ECHO 权重竞争进化 CLI（tools/darwin-echo-evolve.mjs）
 * ============================================================================
 * 在真实的 80 题 ECHO Golden Benchmark 上执行参数基因组进化，支持：
 *   1. 离线纯客观快速进化（零网络、零 token 消耗）：
 *        node tools/darwin-echo-evolve.mjs --generations=12 --population=8 --seed=42 --dry-run
 *   2. 接入真实 LLM 判官双序置换盲评（显式开启才调用）：
 *        node tools/darwin-echo-evolve.mjs --generations=12 --with-llm-judge
 *   3. 原子落盘生效（<dataDir>/echo-genome.json）与一键代际回滚：
 *        node tools/darwin-echo-evolve.mjs --generations=12 --data-dir=./data
 *        node tools/darwin-echo-evolve.mjs --rollback --data-dir=./data
 */

import fs from 'node:fs';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';

import { searchEchoSourceVectors } from '../src/db/index.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import {
  DEFAULT_LLM_JUDGE_MAX_CASES,
  DEFAULT_LLM_JUDGE_MIN_WIN_RATE,
  computeObjectiveFitness,
  createOpenAiCompatibleLlmJudge,
  loadActiveGenome,
  describeDarwinEvaluation,
  rollbackGenome,
  runEvolutionCycle,
} from '../src/db/echo-evolution.mjs';
import {
  loadBenchmarkFixture,
  createDeterministicEmbedder,
  buildBenchmarkEnv,
  resolveBenchmarkEmbedder,
} from './echo-golden-benchmark.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');
const DEFAULT_FIXTURE_PATH = path.join(REPO_ROOT, 'test', 'fixtures', 'echo-golden-benchmark.json');
const DEFAULT_DATA_DIR = path.join(REPO_ROOT, 'data');
const BENCH_SOURCE_ID = 'echo-golden-bench-src';
const BENCH_DIM = 128;

function percentile(values, p) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[idx];
}

function round4(n) {
  return Number(Number(n || 0).toFixed(4));
}

function round3(n) {
  return Number(Number(n || 0).toFixed(3));
}

function avg(arr) {
  return arr.length ? arr.reduce((a, b) => a + b, 0) / arr.length : 0;
}

/**
 * 构建复用同一临时 SQLite 环境的 80 题 Golden Benchmark 高速评估器。
 * 每道题严格调用真实 src/db/echo-hybrid-search.mjs#echoHybridSearch（含真实 FTS5 / mo_ledger / 双时态废止链 / CRAG）。
 */
export async function createGoldenBenchmarkEvaluator(options = {}) {
  const fixturePath = options.fixturePath || DEFAULT_FIXTURE_PATH;
  const { path: absFixturePath, data: fixture } = loadBenchmarkFixture(fixturePath);
  const embedder = options.embedder || createDeterministicEmbedder(BENCH_DIM);
  const env = await buildBenchmarkEnv(fixture, embedder, { keepDb: false });

  // 预计算 80 题确定性向量通道召回列表（只读常量，不随 genome 变化，大幅加速进化循环）
  const cachedVectorHits = new Map();
  async function fetchVectorHits(qText, vecLimit = 40) {
    const qVec = await env.embedder.embedQuery(qText);
    const vecRes = searchEchoSourceVectors(env.db, qVec, {
      modelKey: env.modelKey,
      echoSourceId: BENCH_SOURCE_ID,
      limit: Math.max(20, vecLimit),
      preferMetaOnly: true,
    });
    return (vecRes.results || []).map((hit) => {
      const docId = env.ptrToDocId.get(hit.ptr);
      const doc = docId ? env.docMap.get(docId) : null;
      return {
        echoSourceId: hit.echoSourceId || BENCH_SOURCE_ID,
        wordOrd: doc ? doc.wordOrd : undefined,
        ptr: hit.ptr,
        score: hit.score,
        text: doc ? doc.text : '',
        t: doc ? doc.t : null,
        session: doc ? doc.sessionId : null,
      };
    });
  }

  for (const q of fixture.queries) {
    cachedVectorHits.set(q.id, await fetchVectorHits(q.query, 40));
  }

  async function runSingleQuery(q, genome, { uncachedVector = false, topK = 10 } = {}) {
    const vectorSearchFn = async (qStr, ctx) => {
      if (!uncachedVector && qStr === q.query && cachedVectorHits.has(q.id)) {
        const cap = Math.max(20, Number(ctx?.limit) || 40);
        return cachedVectorHits.get(q.id).slice(0, cap);
      }
      return fetchVectorHits(qStr, Math.max(20, Number(ctx?.limit) || 40));
    };

    const t0 = performance.now();
    const out = await echoHybridSearch(env.db, q.query, {
      limit: topK,
      echoSourceId: BENCH_SOURCE_ID,
      preferMetaOnly: true,
      vectorSearchFn,
      genome,
    });
    const latencyMs = performance.now() - t0;

    const rawItems = Array.isArray(out?.results) ? out.results : [];
    const mapped = [];
    for (const r of rawItems) {
      let docId = null;
      if (r.ptr && env.ptrToDocId.has(r.ptr)) docId = env.ptrToDocId.get(r.ptr);
      else if (r.kind === 'mo_ledger' && r.rowId != null) docId = env.moRowIdToDocId.get(Number(r.rowId)) || null;
      else if (r.wordOrd != null) docId = env.wordOrdToDocId.get(Number(r.wordOrd)) || null;
      if (!docId) continue;
      mapped.push({
        docId,
        score: Number(r.score || 0),
        superseded: Boolean(r.superseded),
        authority: r.authority || null,
        snippet: r.snippet || (env.docMap.get(docId)?.text || ''),
      });
    }

    return {
      abstained: Boolean(out?.abstained),
      abstainReason: out?.abstainReason || null,
      results: mapped.slice(0, topK),
      latencyMs,
    };
  }

  async function evaluateGenome(genome, evalOpts = {}) {
    const topK = Math.max(10, Number(evalOpts.topK) || 10);
    const uncachedVector = Boolean(evalOpts.uncachedVector);
    const perQuery = [];
    const latencies = [];

    for (const q of fixture.queries) {
      const res = await runSingleQuery(q, genome, { uncachedVector, topK });
      latencies.push(res.latencyMs);

      const rankedIds = res.results.map((r) => r.docId);
      const expectedSet = new Set(q.expectedIds || []);
      const staleSet = new Set(q.forbiddenStaleIds || []);
      const isAbstainCase = Boolean(q.shouldAbstain);

      let recallAt5 = null;
      let rrAt10 = null;
      let top1Hit = null;
      let staleSuppressed = null;
      let abstainCorrect = null;
      let falseAbstain = false;

      if (isAbstainCase) {
        abstainCorrect = Boolean(res.abstained) || rankedIds.length === 0;
      } else {
        falseAbstain = Boolean(res.abstained) || rankedIds.length === 0;
        const top5 = rankedIds.slice(0, 5);
        const hitsIn5 = q.expectedIds.filter((id) => top5.includes(id)).length;
        recallAt5 = q.expectedIds.length > 0 ? hitsIn5 / q.expectedIds.length : 0;

        const firstRankIdx = rankedIds.slice(0, 10).findIndex((id) => expectedSet.has(id));
        rrAt10 = firstRankIdx >= 0 ? 1 / (firstRankIdx + 1) : 0;
        top1Hit = rankedIds.length > 0 && expectedSet.has(rankedIds[0]);

        if (q.category === 'stale_fact_override') {
          const expectedIdx = rankedIds.findIndex((id) => expectedSet.has(id));
          const staleIdx = rankedIds.findIndex((id) => staleSet.has(id));
          const top1IsUnmarkedStale = rankedIds.length > 0
            && staleSet.has(rankedIds[0])
            && !res.results[0]?.superseded;
          staleSuppressed = expectedIdx >= 0
            && expectedIdx < 5
            && !top1IsUnmarkedStale
            && (staleIdx === -1 || expectedIdx < staleIdx);
        }
      }

      perQuery.push({
        id: q.id,
        category: q.category,
        query: q.query,
        shouldAbstain: isAbstainCase,
        abstained: res.abstained,
        abstainReason: res.abstainReason,
        topIds: rankedIds.slice(0, 5),
        results: res.results.slice(0, 5),
        recallAt5,
        rrAt10,
        top1Hit,
        staleSuppressed,
        abstainCorrect,
        falseAbstain,
        latencyMs: round3(res.latencyMs),
      });
    }

    const positive = perQuery.filter((x) => !x.shouldAbstain);
    const staleCases = perQuery.filter((x) => x.category === 'stale_fact_override');
    const negationCases = perQuery.filter((x) => x.category === 'negation_constraint');
    const abstainCases = perQuery.filter((x) => x.shouldAbstain);

    const metrics = {
      RecallAt5: round4(avg(positive.map((x) => x.recallAt5))),
      MRRAt10: round4(avg(positive.map((x) => x.rrAt10))),
      StaleFactSuppressionRate: round4(avg(staleCases.map((x) => (x.staleSuppressed ? 1 : 0)))),
      NegationTop1Acc: round4(avg(negationCases.map((x) => (x.top1Hit ? 1 : 0)))),
      AbstainPrecision: round4(avg(abstainCases.map((x) => (x.abstainCorrect ? 1 : 0)))),
      P95LatencyMs: round3(percentile(latencies, 95)),
    };

    const diagnostics = {
      totalQueries: perQuery.length,
      positiveQueries: positive.length,
      abstainQueries: abstainCases.length,
      OverallTop1Acc: round4(avg(positive.map((x) => (x.top1Hit ? 1 : 0)))),
      FalseAbstainRate: round4(avg(positive.map((x) => (x.falseAbstain ? 1 : 0)))),
      AvgLatencyMs: round3(avg(latencies)),
    };

    return {
      metrics,
      diagnostics,
      perQuery,
    };
  }

  /**
   * 优先抽样 baseline 与 champion 出现排序/弃权分歧的题目送给 LLM 判官，最大化盲评信息量。
   */
  function selectJudgeCases({ baseline, champion, maxCases = DEFAULT_LLM_JUDGE_MAX_CASES }) {
    const baseMap = new Map((baseline.rawEval?.perQuery || []).map((r) => [r.id, r]));
    const champMap = new Map((champion.rawEval?.perQuery || []).map((r) => [r.id, r]));

    const differing = [];
    const fallbackPool = [];

    for (const q of fixture.queries) {
      const a = baseMap.get(q.id);
      const b = champMap.get(q.id);
      if (!a || !b) continue;
      const expectedHint = (q.expectedIds || [])
        .map((id) => env.docMap.get(id)?.text || '')
        .filter(Boolean)
        .join(' | ');
      const item = {
        id: q.id,
        category: q.category,
        query: q.query,
        shouldAbstain: Boolean(q.shouldAbstain),
        expectedHint,
        resultsA: { abstained: a.abstained, abstainReason: a.abstainReason, results: a.results },
        resultsB: { abstained: b.abstained, abstainReason: b.abstainReason, results: b.results },
      };

      const sigA = `${a.abstained}|${a.topIds.slice(0, 3).join(',')}`;
      const sigB = `${b.abstained}|${b.topIds.slice(0, 3).join(',')}`;
      if (sigA !== sigB) differing.push(item);
      else fallbackPool.push(item);
    }

    const picked = [...differing];
    if (picked.length < maxCases) {
      for (const item of fallbackPool) {
        if (picked.length >= maxCases) break;
        picked.push(item);
      }
    }
    return picked.slice(0, maxCases);
  }

  return {
    fixturePath: absFixturePath,
    fixture,
    evaluationProvenance: describeDarwinEvaluation(fixture, embedder),
    env,
    evaluateGenome,
    selectJudgeCases,
    cleanup() {
      env.cleanup();
    },
  };
}

export function parseCliArgs(argv) {
  const opts = {
    generations: 12,
    population: 8,
    eliteCount: 2,
    seed: 42,
    minGain: 0.25,
    mutationScale: 0.22,
    withLlmJudge: false,
    judgeMaxCases: DEFAULT_LLM_JUDGE_MAX_CASES,
    judgeMinWinRate: DEFAULT_LLM_JUDGE_MIN_WIN_RATE,
    llmUrl: process.env.DARWIN_LLM_BASE_URL || process.env.OPENAI_BASE_URL || '',
    llmApiKey: process.env.DARWIN_LLM_API_KEY || process.env.OPENAI_API_KEY || '',
    llmModel: process.env.DARWIN_LLM_MODEL || '',
    dataDir: process.env.AGENT_SOUL_DATA_DIR || DEFAULT_DATA_DIR,
    fixturePath: DEFAULT_FIXTURE_PATH,
    dryRun: false,
    embedderMode: 'synthetic',
    promoteApproved: false,
    approvalTicketPath: null,
    rollback: false,
    targetGen: null,
    json: false,
    help: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--help' || arg === '-h') opts.help = true;
    else if (arg === '--dry-run') opts.dryRun = true;
    else if (arg === '--promote-approved') opts.promoteApproved = true;
    else if (arg.startsWith('--approval-ticket=')) opts.approvalTicketPath = arg.slice('--approval-ticket='.length);
    else if (arg.startsWith('--embedder=')) opts.embedderMode = arg.slice('--embedder='.length);
    else if (arg.startsWith('--models-root=')) opts.modelsRoot = arg.slice('--models-root='.length);
    else if (arg === '--rollback') opts.rollback = true;
    else if (arg === '--with-llm-judge') opts.withLlmJudge = true;
    else if (arg === '--json') opts.json = true;
    else if (arg.startsWith('--generations=')) opts.generations = Number(arg.slice('--generations='.length));
    else if (arg === '--generations') opts.generations = Number(argv[++i]);
    else if (arg.startsWith('--population=')) opts.population = Number(arg.slice('--population='.length));
    else if (arg === '--population') opts.population = Number(argv[++i]);
    else if (arg.startsWith('--seed=')) opts.seed = Number(arg.slice('--seed='.length));
    else if (arg === '--seed') opts.seed = Number(argv[++i]);
    else if (arg.startsWith('--min-gain=')) opts.minGain = Number(arg.slice('--min-gain='.length));
    else if (arg.startsWith('--mutation-scale=')) opts.mutationScale = Number(arg.slice('--mutation-scale='.length));
    else if (arg.startsWith('--judge-max-cases=')) opts.judgeMaxCases = Number(arg.slice('--judge-max-cases='.length));
    else if (arg.startsWith('--judge-min-win-rate=')) opts.judgeMinWinRate = Number(arg.slice('--judge-min-win-rate='.length));
    else if (arg.startsWith('--llm-url=')) opts.llmUrl = arg.slice('--llm-url='.length);
    else if (arg.startsWith('--llm-model=')) opts.llmModel = arg.slice('--llm-model='.length);
    else if (arg.startsWith('--data-dir=')) opts.dataDir = arg.slice('--data-dir='.length);
    else if (arg === '--data-dir') opts.dataDir = argv[++i];
    else if (arg.startsWith('--fixture=')) opts.fixturePath = arg.slice('--fixture='.length);
    else if (arg.startsWith('--target-gen=')) opts.targetGen = Number(arg.slice('--target-gen='.length));
    else throw new Error(`Unknown CLI option: ${arg}`);
  }
  return opts;
}

const pct = (v) => `${(Number(v || 0) * 100).toFixed(2).padStart(6)}%`;
const pp = (d) => `${d >= 0 ? '+' : ''}${(Number(d || 0) * 100).toFixed(2)}pp`;

export function formatEvolutionReport(res) {
  const lines = [];
  const b = res.baseline.metrics;
  const c = res.champion.metrics;
  lines.push('============================================================================');
  lines.push(`Darwin-ECHO Weight Competition Evolution (seed=${res.seed}, gens=${res.generations}, pop=${res.populationSize})`);
  lines.push(`Mode: ${res.dryRun ? 'DRY-RUN (no disk write)' : 'PROPOSAL (active genome requires approval)'} | Evals: ${res.totalEvaluations} (cacheHits=${res.cacheHits})`);
  lines.push('============================================================================');
  lines.push('Objective Golden Benchmark (80 queries):');
  lines.push('  Metric                     | Baseline | Champion | Delta');
  lines.push('  ---------------------------+----------+----------+-----------');
  lines.push(`  Objective Fitness [0-100]  | ${String(res.baseline.objectiveScore.toFixed(2)).padStart(8)} | ${String(res.champion.objectiveScore.toFixed(2)).padStart(8)} | ${(res.objectiveDelta >= 0 ? '+' : '') + res.objectiveDelta.toFixed(2)}`);
  lines.push(`  Recall@5                   | ${pct(b.RecallAt5)}  | ${pct(c.RecallAt5)}  | ${pp(c.RecallAt5 - b.RecallAt5)}`);
  lines.push(`  MRR@10                     | ${pct(b.MRRAt10)}  | ${pct(c.MRRAt10)}  | ${pp(c.MRRAt10 - b.MRRAt10)}`);
  lines.push(`  StaleFactSuppressionRate   | ${pct(b.StaleFactSuppressionRate)}  | ${pct(c.StaleFactSuppressionRate)}  | ${pp(c.StaleFactSuppressionRate - b.StaleFactSuppressionRate)}`);
  lines.push(`  NegationTop1Acc            | ${pct(b.NegationTop1Acc)}  | ${pct(c.NegationTop1Acc)}  | ${pp(c.NegationTop1Acc - b.NegationTop1Acc)}`);
  lines.push(`  AbstainPrecision           | ${pct(b.AbstainPrecision)}  | ${pct(c.AbstainPrecision)}  | ${pp(c.AbstainPrecision - b.AbstainPrecision)}`);
  lines.push(`  FalseAbstainRate (penalty) | ${pct(b.FalseAbstainRate)}  | ${pct(c.FalseAbstainRate)}  | ${pp(c.FalseAbstainRate - b.FalseAbstainRate)}`);
  lines.push(`  P95LatencyMs               | ${String(b.P95LatencyMs + 'ms').padStart(8)} | ${String(c.P95LatencyMs + 'ms').padStart(8)} | ${(c.P95LatencyMs - b.P95LatencyMs >= 0 ? '+' : '') + (c.P95LatencyMs - b.P95LatencyMs).toFixed(3)}ms`);

  if (res.verifiedEndToEnd) {
    const vb = res.verifiedEndToEnd.baseline;
    const vc = res.verifiedEndToEnd.champion;
    lines.push('');
    lines.push(`Uncached End-to-End Verification: baseline=${vb.objectiveScore.toFixed(2)} (P95=${vb.metrics.P95LatencyMs}ms) -> champion=${vc.objectiveScore.toFixed(2)} (P95=${vc.metrics.P95LatencyMs}ms, delta=${(vc.objectiveScore - vb.objectiveScore >= 0 ? '+' : '') + (vc.objectiveScore - vb.objectiveScore).toFixed(2)})`);
  }

  lines.push('');
  lines.push('Dual-Gate Decision:');
  lines.push(`  Gate 1 (Objective + No Hard Regression): ${res.gates.objective.passed ? 'PASS' : 'REJECT'} (delta=${res.objectiveDelta >= 0 ? '+' : ''}${res.objectiveDelta}, minGain=${res.minGain})`);
  if (res.gates.llmJudge.enabled) {
    lines.push(`  Gate 2 (LLM Pairwise Blind Judge)      : ${res.gates.llmJudge.passed ? 'PASS' : 'REJECT'} | ${res.gates.llmJudge.summary}`);
  } else {
    lines.push('  Gate 2 (LLM Pairwise Blind Judge)      : OFF (pass --with-llm-judge to enable)');
  }
  if (res.proposal) lines.push(`  Proposal: ${res.proposal.path}`);
  lines.push(`  Final Promotion                        : ${res.promoted ? 'PROMOTED' : `REJECTED (${res.rejectReason})`}`);
  if (res.persisted) {
    lines.push(`  Persisted File                         : ${res.persisted.path} (gen=${res.persisted.generation}, history=${res.persisted.historyLength})`);
  }

  if (res.diffs && res.diffs.length > 0) {
    lines.push('');
    lines.push(`Genome Diffs (${res.diffs.length} changed genes):`);
    for (const d of res.diffs) {
      lines.push(`  - ${d.field.padEnd(32)}: ${d.before} -> ${d.after} (${d.delta >= 0 ? '+' : ''}${d.delta})`);
    }
  }
  lines.push('============================================================================');
  return lines.join('\n');
}

export async function runDarwinCli(opts, {
  createEvaluator = createGoldenBenchmarkEvaluator, resolveEmbedder = resolveBenchmarkEmbedder, verifyApprovalTicket,
} = {}) {
  if (opts.rollback) {
    const rb = rollbackGenome(opts.dataDir, {
      verifyApprovalTicket,
      ...(Number.isInteger(opts.targetGen) ? { targetGeneration: opts.targetGen } : {}),
    });
    return { action: 'rollback', ...rb };
  }

  if (opts.promoteApproved && !opts.approvalTicketPath) throw new Error('--promote-approved requires --approval-ticket=<path>');
  const approvalTicket = opts.promoteApproved ? JSON.parse(fs.readFileSync(opts.approvalTicketPath, 'utf8')) : null;
  let llmJudgeFn = null;
  if (opts.withLlmJudge) {
    if (!opts.llmUrl || !opts.llmApiKey || !opts.llmModel) {
      throw new Error(
        'Missing LLM judge config for --with-llm-judge. Set DARWIN_LLM_BASE_URL, DARWIN_LLM_API_KEY, and DARWIN_LLM_MODEL (or --llm-url / --llm-model).',
      );
    }
    llmJudgeFn = createOpenAiCompatibleLlmJudge({
      baseUrl: opts.llmUrl,
      apiKey: opts.llmApiKey,
      model: opts.llmModel,
    });
  }

  const embedder = await resolveEmbedder({ embedderMode: opts.embedderMode || 'synthetic', modelsRoot: opts.modelsRoot });
  const evaluator = await createEvaluator({ fixturePath: opts.fixturePath, embedder });
  try {
    const activeLoaded = loadActiveGenome(opts.dataDir);
    const result = await runEvolutionCycle({
      evaluateGenomeFn: (g) => evaluator.evaluateGenome(g, { uncachedVector: false }),
      baselineGenome: activeLoaded.genome,
      generations: opts.generations,
      populationSize: opts.population,
      eliteCount: opts.eliteCount,
      mutationScale: opts.mutationScale,
      seed: opts.seed,
      minGain: opts.minGain,
      llmJudgeFn,
      selectJudgeCasesFn: evaluator.selectJudgeCases,
      llmJudgeMaxCases: opts.judgeMaxCases,
      llmJudgeMinWinRate: opts.judgeMinWinRate,
      dataDir: opts.dataDir,
      dryRun: opts.dryRun,
      promoteApproved: opts.promoteApproved,
      approvalTicket,
      verifyApprovalTicket,
      evaluationProvenance: evaluator.evaluationProvenance,
    });

    // 无向量缓存的端到端真实复测（核验 P95LatencyMs 与各项指标零水分）
    const e2eBase = await evaluator.evaluateGenome(result.baseline.genome, { uncachedVector: true });
    const e2eChamp = await evaluator.evaluateGenome(result.champion.genome, { uncachedVector: true });
    const baseFit = computeObjectiveFitness(e2eBase);
    const champFit = computeObjectiveFitness(e2eChamp);

    return {
      action: 'evolve',
      ...result,
      verifiedEndToEnd: {
        baseline: { objectiveScore: baseFit.score, metrics: baseFit.rawMetrics },
        champion: { objectiveScore: champFit.score, metrics: champFit.rawMetrics },
      },
    };
  } finally {
    evaluator.cleanup();
  }
}

function isDirectRun() {
  if (!process.argv[1]) return false;
  const self = fileURLToPath(import.meta.url);
  const norm = (p) => {
    let r = p;
    try { r = fs.realpathSync.native(p); } catch { r = path.resolve(p); }
    return process.platform === 'win32' ? r.toLowerCase() : r;
  };
  return norm(process.argv[1]) === norm(self);
}

if (isDirectRun()) {
  try {
    const opts = parseCliArgs(process.argv.slice(2));
    if (opts.help) {
      console.log([
        'Usage: node tools/darwin-echo-evolve.mjs [options]',
        '  --generations=12          Evolution generations (default 12)',
        '  --population=8            Population size per generation (default 8)',
        '  --seed=42                 Deterministic PRNG seed (default 42)',
        '  --min-gain=0.25           Minimum objective score gain to promote',
        '  --with-llm-judge          Enable pairwise swap-checked LLM blind judge',
        '  --judge-max-cases=8       Max blind-judge cases (hard cap 20)',
        '  --data-dir=<dir>          Directory for echo-genome.json (default ./data)',
        '  --embedder=real|auto|synthetic   Default synthetic (proposal only)',
        '  --promote-approved --approval-ticket=<path>    Candidate-bound HMAC-SHA256 release ticket',
        '  --dry-run                 Evaluate without writing a proposal or active genome',
        '  --rollback                Roll back echo-genome.json to previous generation',
        '  --json                    Print JSON output',
      ].join('\n'));
      process.exit(0);
    }
    const out = await runDarwinCli(opts);
    if ((opts.promoteApproved && !out.promoted) || (opts.rollback && !out.ok)) process.exitCode = 1;
    if (opts.json) {
      process.stdout.write(JSON.stringify(out, null, 2) + '\n');
    } else if (out.action === 'rollback') {
      console.log(out.ok
        ? `[darwin-echo] Rolled back generation ${out.rolledBackFrom} -> ${out.generation} (${out.path})`
        : `[darwin-echo] Rollback skipped: ${out.reason} (${out.path})`);
    } else {
      console.log(formatEvolutionReport(out));
    }
  } catch (err) {
    console.error(`[darwin-echo-evolve] fatal: ${err?.stack || err}`);
    process.exit(1);
  }
}
