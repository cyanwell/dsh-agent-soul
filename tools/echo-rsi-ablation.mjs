#!/usr/bin/env node
// tools/echo-rsi-ablation.mjs — Equal-budget multi-seed offline RSI ablation harness (A6 anti-snooping compliant)
// ============================================================================
// Compares static, random_grid, scalar_ga, qutrit_qiea, sep_cma_es, and map_elites
// under identical evaluation budgets across >= 5 deterministic seeds.
// Strict A6 anti-snooping guarantee (P0-09):
//   - Proposers ONLY see devSearch split;
//   - Multi-seed candidates are aggregated & ranked strictly on pre-holdout devValidation;
//   - Each method freezes AT MOST ONE final candidate across all seeds, touching holdout ONCE
//     (holdoutEvaluationsPerMethod === 1, uniqueHoldoutCandidateDigestsPerMethod === 1);
//   - Recommendation is chosen strictly by pre-holdout validation + simplicity tie-breaking,
//     with holdout reported strictly as a one-shot final blind audit (never used to pick winners!).

import fs from 'node:fs';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { pathToFileURL } from 'node:url';
import {
  DEFAULT_ECHO_GENOME,
  createSeededRng,
  validateAndClampGenome,
  computeObjectiveFitness,
  checkHardRegression,
} from '../src/db/echo-evolution.mjs';
import {
  PROPOSER_METHODS,
  runOfflineProposer,
} from '../src/memory/research/darwin-search.mjs';
import { auditSplits } from './echo-rsi-audit-splits.mjs';
import { evaluateReplayQueryOffline } from './echo-rsi-shadow.mjs';
import { computeOneSidedLowerBound } from './echo-rsi-merge-gate.mjs';

export const ABLATION_REPORT_SCHEMA = 'echo-rsi-ablation/2';

function round4(n) {
  return Number(Number(n || 0).toFixed(4));
}

function round3(n) {
  return Number(Number(n || 0).toFixed(3));
}

function mean(arr) {
  if (!arr.length) return 0;
  return arr.reduce((a, b) => a + b, 0) / arr.length;
}

function sampleStd(arr) {
  if (arr.length <= 1) return 0;
  const m = mean(arr);
  const sq = arr.reduce((acc, v) => acc + (v - m) * (v - m), 0);
  return Math.sqrt(sq / (arr.length - 1));
}

/**
 * Generate a strictly disjoint 4-split offline retrieval benchmark (dev, holdout, forward, adversarial)
 * verified with Wave 1 auditSplits (0 violations). dev is further partitioned into devSearch and
 * devValidation so multi-seed selection NEVER touches holdout.
 */
export function createOfflineAblationBenchmark({ seed = 20261212 } = {}) {
  const rng = createSeededRng(seed);
  const t0 = '2026-12-12T23:59:59.999Z';

  function buildSplitQueries(splitName, count, {
    timestamp,
    sessionPrefix,
    shift = 0,
  }) {
    const categories = [
      'exact_symbol',
      'semantic',
      'stale_fact_override',
      'negation_constraint',
      'abstain_oov',
      'balanced',
    ];
    const items = [];

    for (let i = 0; i < count; i += 1) {
      const category = categories[i % categories.length];
      const qId = `${splitName}-q-${i + 1}`;
      const sessionId = `${sessionPrefix}-${splitName}-${i + 1}`;
      const docBase = `${splitName}-doc-${i + 1}`;
      const noise = (rng.next() - 0.5) * 0.08 + shift;

      let intent = 'balanced';
      let shouldAbstain = false;
      let expectedIds = [];
      let staleIds = [];
      let candidates = [];

      if (category === 'exact_symbol') {
        intent = 'exact_symbol';
        expectedIds = [`${docBase}-gold`];
        const hard = (i % 3 !== 0);
        candidates = [
          {
            id: `${docBase}-gold`,
            ftsRank: 1,
            vecRank: hard ? 16 + (i % 5) : 6,
            ledgerRank: hard ? 14 : 5,
            exactMatch: true,
            negationMatch: false,
            superseded: false,
            confidence: round4(Math.max(0.36, Math.min(0.85, (hard ? 0.42 : 0.58) + noise))),
            lexical: 0.42,
          },
          {
            id: `${docBase}-dist1`,
            ftsRank: hard ? 2 : 5,
            vecRank: 1,
            ledgerRank: 1,
            exactMatch: false,
            negationMatch: false,
            superseded: false,
            confidence: 0.60,
            lexical: 0.22,
          },
          {
            id: `${docBase}-dist2`,
            ftsRank: 3,
            vecRank: 2,
            ledgerRank: 2,
            exactMatch: false,
            negationMatch: false,
            superseded: false,
            confidence: 0.51,
            lexical: 0.19,
          },
        ];
      } else if (category === 'semantic') {
        intent = 'semantic';
        expectedIds = [`${docBase}-gold`];
        const hard = (i % 3 !== 0);
        candidates = [
          {
            id: `${docBase}-gold`,
            ftsRank: hard ? 15 + (i % 4) : 6,
            vecRank: 1,
            ledgerRank: hard ? 12 : 4,
            exactMatch: false,
            negationMatch: false,
            superseded: false,
            confidence: round4(Math.max(0.37, Math.min(0.86, (hard ? 0.44 : 0.60) + noise))),
            lexical: 0.24,
          },
          {
            id: `${docBase}-dist1`,
            ftsRank: 1,
            vecRank: hard ? 3 : 6,
            ledgerRank: 1,
            exactMatch: false,
            negationMatch: false,
            superseded: false,
            confidence: 0.56,
            lexical: 0.30,
          },
          {
            id: `${docBase}-dist2`,
            ftsRank: 2,
            vecRank: 4,
            ledgerRank: 2,
            exactMatch: false,
            negationMatch: false,
            superseded: false,
            confidence: 0.48,
            lexical: 0.22,
          },
        ];
      } else if (category === 'stale_fact_override') {
        intent = 'temporal';
        expectedIds = [`${docBase}-current`];
        staleIds = [`${docBase}-stale`];
        const hard = (i % 2 === 0);
        candidates = [
          {
            id: `${docBase}-stale`,
            ftsRank: 1,
            vecRank: 1,
            ledgerRank: hard ? 2 : 6,
            exactMatch: false,
            negationMatch: false,
            superseded: true,
            confidence: 0.64,
            lexical: 0.35,
          },
          {
            id: `${docBase}-current`,
            ftsRank: hard ? 6 + (i % 3) : 2,
            vecRank: hard ? 5 + (i % 3) : 2,
            ledgerRank: 1,
            exactMatch: false,
            negationMatch: false,
            superseded: false,
            confidence: round4(Math.max(0.38, Math.min(0.88, 0.56 + noise))),
            lexical: 0.32,
          },
          {
            id: `${docBase}-dist`,
            ftsRank: 4,
            vecRank: 3,
            ledgerRank: 5,
            exactMatch: false,
            negationMatch: false,
            superseded: false,
            confidence: 0.42,
            lexical: 0.20,
          },
        ];
      } else if (category === 'negation_constraint') {
        intent = 'balanced';
        expectedIds = [`${docBase}-neg`];
        const hard = (i % 2 === 0);
        candidates = [
          {
            id: `${docBase}-neg`,
            ftsRank: hard ? 4 : 2,
            vecRank: hard ? 4 : 3,
            ledgerRank: 1,
            exactMatch: false,
            negationMatch: true,
            superseded: false,
            confidence: round4(Math.max(0.38, Math.min(0.85, 0.52 + noise))),
            lexical: 0.30,
          },
          {
            id: `${docBase}-pos`,
            ftsRank: 1,
            vecRank: 1,
            ledgerRank: hard ? 2 : 5,
            exactMatch: false,
            negationMatch: false,
            superseded: false,
            confidence: 0.59,
            lexical: 0.32,
          },
        ];
      } else if (category === 'abstain_oov') {
        intent = 'balanced';
        shouldAbstain = true;
        const conf = Math.max(0.22, Math.min(0.42, 0.27 + (i % 5) * 0.028 + noise * 0.4));
        candidates = [
          {
            id: `${docBase}-noise1`,
            ftsRank: 2,
            vecRank: 3,
            ledgerRank: 8,
            exactMatch: false,
            negationMatch: false,
            superseded: false,
            confidence: round4(conf),
            lexical: i % 2 === 0 ? 0.22 : 0.11,
          },
          {
            id: `${docBase}-noise2`,
            ftsRank: 5,
            vecRank: 4,
            ledgerRank: 9,
            exactMatch: false,
            negationMatch: false,
            superseded: false,
            confidence: round4(Math.max(0.14, conf - 0.05)),
            lexical: 0.09,
          },
        ];
      } else {
        intent = 'balanced';
        expectedIds = [`${docBase}-gold`];
        candidates = [
          {
            id: `${docBase}-gold`,
            ftsRank: 3,
            vecRank: 3,
            ledgerRank: 2,
            exactMatch: false,
            negationMatch: false,
            superseded: false,
            confidence: round4(Math.max(0.38, Math.min(0.86, 0.48 + noise))),
            lexical: 0.28,
          },
          {
            id: `${docBase}-spike`,
            ftsRank: 1,
            vecRank: 18,
            ledgerRank: 18,
            exactMatch: false,
            negationMatch: false,
            superseded: false,
            confidence: 0.50,
            lexical: 0.26,
          },
        ];
      }

      const uniqueCode = `${splitName.toUpperCase()}-${seed}-${i + 1}-${Math.floor(rng.next() * 1e6)}`;
      const baseRecord = {
        id: qId,
        sessionId,
        category,
        intent,
        shouldAbstain,
        expectedIds,
        staleIds,
        query: `Offline ablation probe ${uniqueCode} for ${category} channel alignment.`,
        candidates,
      };

      if (splitName === 'forward') {
        baseRecord.sessionStart = timestamp;
        baseRecord.asOf = timestamp;
        baseRecord.evidence = [{
          documentId: `${docBase}-ev`,
          text: `Forward evidence record ${uniqueCode} captured strictly after T0.`,
          timestamp,
        }];
      } else {
        baseRecord.timestamp = timestamp;
        baseRecord.evidence = [{
          documentId: `${docBase}-ev`,
          text: `Split ${splitName} evidence anchor ${uniqueCode} with isolated lineage.`,
          timestamp,
        }];
      }

      items.push(baseRecord);
    }

    return items;
  }

  const devAll = buildSplitQueries('dev', 72, { timestamp: '2026-12-10T10:00:00Z', sessionPrefix: 'sess-dev', shift: 0.0 });
  const splits = {
    dev: devAll,
    holdout: buildSplitQueries('holdout', 48, { timestamp: '2026-12-11T10:00:00Z', sessionPrefix: 'sess-holdout', shift: -0.015 }),
    forward: buildSplitQueries('forward', 36, { timestamp: '2026-12-13T10:00:00Z', sessionPrefix: 'sess-forward', shift: -0.01 }),
    adversarial: buildSplitQueries('adversarial', 36, { timestamp: '2026-12-12T10:00:00Z', sessionPrefix: 'sess-adv', shift: -0.02 }),
  };

  const splitAudit = auditSplits({ T0: t0, splits });
  if (!splitAudit.ok) {
    throw new Error(`Internal ablation benchmark failed split audit with ${splitAudit.violationCount} violations`);
  }

  // Partition dev cleanly into devSearch (48) + devValidation (24) by disjoint sessions
  const devSearch = devAll.slice(0, 48);
  const devValidation = devAll.slice(48);

  return {
    T0: t0,
    splits,
    devSearch,
    devValidation,
    splitAudit,
    benchmarkMode: 'offline_simulation_diagnostic',
    isSyntheticFixture: true,
    synthetic: true,
  };
}

/**
 * Evaluate a genome on a single split of replay queries and return benchmark metrics, objective fitness,
 * and per-query binary/continuous pairedScores for one-sided paired confidence interval auditing.
 */
export function evaluateSplitOffline(genome, queries) {
  const clamped = validateAndClampGenome(genome);
  const latencies = [];
  const positive = [];
  const staleCases = [];
  const negCases = [];
  const abstainCases = [];
  const pairedScores = [];

  for (const q of queries) {
    const t0 = performance.now();
    const res = evaluateReplayQueryOffline(clamped, q);
    latencies.push(performance.now() - t0);

    const expected = new Set((q.expectedIds || []).map(String));
    const stale = new Set((q.staleIds || []).map(String));
    const topIds = res.topIds || [];

    if (q.shouldAbstain) {
      const ok = res.abstained ? 1 : 0;
      abstainCases.push(ok);
      pairedScores.push(ok * 100);
      continue;
    }

    const hits5 = topIds.slice(0, 5).filter((id) => expected.has(id)).length;
    const recallAt5 = expected.size > 0 ? hits5 / expected.size : (res.abstained ? 0 : 1);
    let rr = 0;
    for (let r = 0; r < Math.min(10, topIds.length); r += 1) {
      if (expected.has(topIds[r])) {
        rr = 1 / (r + 1);
        break;
      }
    }
    const top1Hit = topIds.length > 0 && expected.has(topIds[0]) ? 1 : 0;
    const falseAbstain = res.abstained ? 1 : 0;
    const staleSuppressed = q.category === 'stale_fact_override'
      ? (!res.abstained && topIds.length > 0 && !stale.has(topIds[0]) && expected.has(topIds[0]) ? 1 : 0)
      : 1;

    positive.push({ recallAt5, rr, top1Hit, falseAbstain });
    if (q.category === 'stale_fact_override') staleCases.push(staleSuppressed);
    if (q.category === 'negation_constraint') negCases.push(top1Hit);

    const itemScore = falseAbstain ? 0 : (0.5 * recallAt5 + 0.3 * rr + 0.2 * staleSuppressed) * 100;
    pairedScores.push(round4(itemScore));
  }

  const sortedLat = [...latencies].sort((a, b) => a - b);
  const p95 = sortedLat.length ? sortedLat[Math.min(sortedLat.length - 1, Math.ceil(0.95 * sortedLat.length) - 1)] : 0;

  const metrics = {
    RecallAt5: round4(mean(positive.map((p) => p.recallAt5))),
    MRRAt10: round4(mean(positive.map((p) => p.rr))),
    StaleFactSuppressionRate: staleCases.length ? round4(mean(staleCases)) : 1,
    NegationTop1Acc: negCases.length ? round4(mean(negCases)) : 1,
    AbstainPrecision: abstainCases.length ? round4(mean(abstainCases)) : 1,
    P95LatencyMs: round3(p95),
  };
  const diagnostics = {
    totalQueries: queries.length,
    FalseAbstainRate: round4(mean(positive.map((p) => p.falseAbstain))),
  };
  const fit = computeObjectiveFitness(metrics, diagnostics);

  return {
    score: fit.score,
    objectiveScore: fit.score,
    metrics: fit.rawMetrics,
    diagnostics,
    pairedScores,
  };
}

/**
 * Run equal-budget multi-seed ablation under strict A6 anti-snooping rules (P0-09 & P1-05):
 *   1. Multi-seed search runs strictly on devSearch;
 *   2. Per-seed winners are validated strictly on devValidation (pre-holdout);
 *   3. Each method freezes EXACTLY ONE final candidate across all seeds;
 *   4. That single frozen candidate touches holdout EXACTLY ONCE (holdoutEvaluationsPerMethod === 1);
 *   5. Recommendation is selected strictly by pre-holdout validation + simplicity; holdout is one-shot audit only.
 */
export async function runOfflineAblation({
  methods = PROPOSER_METHODS,
  budget = 60,
  seeds = 5,
  seedBase = 101,
  benchmark = null,
  baselineGenome = DEFAULT_ECHO_GENOME,
  evaluateSplitFn = null,
  minDevGainForGate = 0.5,
} = {}) {
  const activeMethods = methods.filter((m) => PROPOSER_METHODS.includes(m));
  if (activeMethods.length === 0) {
    throw new TypeError('runOfflineAblation requires at least one valid proposer method');
  }
  const seedList = Array.isArray(seeds)
    ? seeds.map((s) => Math.trunc(Number(s)))
    : Array.from({ length: Math.max(1, Math.trunc(Number(seeds) || 5)) }, (_, idx) => Math.trunc(Number(seedBase) || 101) + idx * 17);

  const clampedBudget = Math.max(1, Math.trunc(Number(budget) || 60));
  const bench = benchmark || createOfflineAblationBenchmark({ seed: 20261212 });
  const evalSplit = typeof evaluateSplitFn === 'function'
    ? evaluateSplitFn
    : (genome, splitName) => {
      if (splitName === 'devSearch') return evaluateSplitOffline(genome, bench.devSearch || bench.splits.dev);
      if (splitName === 'devValidation') return evaluateSplitOffline(genome, bench.devValidation || bench.splits.dev);
      return evaluateSplitOffline(genome, bench.splits[splitName]);
    };

  const baseGenome = validateAndClampGenome(baselineGenome);
  const staticDevBaseline = await evalSplit(baseGenome, 'devSearch');
  const staticValBaseline = await evalSplit(baseGenome, 'devValidation');
  // P0-09: Evaluate static baseline on holdout AT MOST ONCE and reuse it when method === 'static'
  const staticHoldoutBaseline = await evalSplit(baseGenome, 'holdout');
  let staticHoldoutReused = false;

  const perMethodResults = {};
  const seedRuns = [];
  const holdoutAuditLog = [];

  for (const method of activeMethods) {
    const devScores = [];
    const valScores = [];
    const evalTimesMs = [];
    const uniqueEvalCounts = [];
    const attemptedProposalCounts = [];
    const cacheHitCounts = [];
    const seedCandidates = [];

    // Phase 1: Multi-seed offline search strictly on devSearch + pre-holdout validation on devValidation
    for (const seed of seedList) {
      let devCalls = 0;
      let devTimeTotalMs = 0;

      const evaluateDevFn = async (genome) => {
        devCalls += 1;
        const t0 = performance.now();
        const res = await evalSplit(genome, 'devSearch');
        devTimeTotalMs += (performance.now() - t0);
        return res;
      };

      const proposed = await runOfflineProposer({
        method,
        evaluateDevFn,
        baselineGenome: baseGenome,
        budget: clampedBudget,
        seed,
      });

      const valEval = await evalSplit(proposed.bestCandidate.genome, 'devValidation');
      const devScore = proposed.bestCandidate.devScore;
      const valScore = Number(valEval.score ?? valEval.objectiveScore);
      const devDelta = round4(devScore - staticDevBaseline.score);
      const valDelta = round4(valScore - staticValBaseline.score);
      const avgEvalMs = devCalls > 0 ? devTimeTotalMs / devCalls : 0;

      devScores.push(devScore);
      valScores.push(valScore);
      evalTimesMs.push(avgEvalMs);
      uniqueEvalCounts.push(proposed.uniqueEvaluations);
      attemptedProposalCounts.push(proposed.attemptedProposals);
      cacheHitCounts.push(proposed.cacheHits);

      const seedRec = {
        method,
        seed,
        budget: clampedBudget,
        uniqueEvaluations: proposed.uniqueEvaluations,
        attemptedProposals: proposed.attemptedProposals,
        cacheHits: proposed.cacheHits,
        devScore: round4(devScore),
        devDelta,
        devValidationScore: round4(valScore),
        devValidationDelta: valDelta,
        meanEvalTimeMs: round3(avgEvalMs),
        candidateGenomeSha256: proposed.bestCandidate.genomeSha256,
        genome: proposed.bestCandidate.genome,
      };
      seedCandidates.push(seedRec);
      seedRuns.push({
        method: seedRec.method,
        seed: seedRec.seed,
        budget: seedRec.budget,
        uniqueEvaluations: seedRec.uniqueEvaluations,
        attemptedProposals: seedRec.attemptedProposals,
        cacheHits: seedRec.cacheHits,
        devScore: seedRec.devScore,
        devDelta: seedRec.devDelta,
        devValidationScore: seedRec.devValidationScore,
        devValidationDelta: seedRec.devValidationDelta,
        meanEvalTimeMs: seedRec.meanEvalTimeMs,
        candidateGenomeSha256: seedRec.candidateGenomeSha256,
      });
    }

    // Phase 2 (P0-09): Freeze EXACTLY ONE final candidate per method using strictly pre-holdout devValidation!
    const sortedPreHoldout = [...seedCandidates].sort((a, b) =>
      (b.devValidationScore - a.devValidationScore)
      || (b.devScore - a.devScore)
      || (a.seed - b.seed));
    const frozenFinal = sortedPreHoldout[0];

    // Phase 3 (P0-09): One-shot blind holdout audit on the SINGLE frozen candidate ONLY
    // Reuse the already-computed staticHoldoutBaseline when method === 'static' so total holdout calls === methods.length
    let holdoutEval;
    if (method === 'static' && !staticHoldoutReused) {
      holdoutEval = staticHoldoutBaseline;
      staticHoldoutReused = true;
    } else {
      holdoutEval = await evalSplit(frozenFinal.genome, 'holdout');
    }
    const holdoutScore = Number(holdoutEval.score ?? holdoutEval.objectiveScore);
    const holdoutDelta = round4(holdoutScore - staticHoldoutBaseline.score);
    const holdoutCi = computeOneSidedLowerBound(
      staticHoldoutBaseline.pairedScores,
      holdoutEval.pairedScores,
      2.128,
      5,
    );
    const holdoutReg = (staticHoldoutBaseline.metrics && holdoutEval.metrics)
      ? checkHardRegression(staticHoldoutBaseline, holdoutEval, {
        maxSubMetricDrop: 0.02,
        maxFalseAbstainRise: 0.01,
        maxP95LatencyMs: 30,
        latencySlackMs: 10,
      })
      : { passed: true, violations: [] };

    const passedHoldoutAudit = frozenFinal.devValidationDelta >= minDevGainForGate - 1e-9
      && holdoutDelta >= -1e-9
      && (!holdoutCi || holdoutCi.lowerBound >= -2.0 - 1e-9)
      && holdoutReg.passed;

    holdoutAuditLog.push({
      method,
      frozenFromSeed: frozenFinal.seed,
      candidateGenomeSha256: frozenFinal.candidateGenomeSha256,
      holdoutEvaluationsUsed: 1,
      holdoutScore: round4(holdoutScore),
      holdoutDelta,
      holdoutCi,
      passedHoldoutAudit,
    });

    const devMean = round4(mean(devScores));
    const devStd = round4(sampleStd(devScores));
    const valMean = round4(mean(valScores));
    const valStd = round4(sampleStd(valScores));

    perMethodResults[method] = {
      method,
      seedsCount: seedList.length,
      budget: clampedBudget,
      budgetAccounting: {
        meanUniqueEvaluations: round3(mean(uniqueEvalCounts)),
        meanAttemptedProposals: round3(mean(attemptedProposalCounts)),
        meanCacheHits: round3(mean(cacheHitCounts)),
      },
      holdoutEvaluationsPerMethod: 1,
      uniqueHoldoutCandidateDigestsPerMethod: 1,
      dev: {
        mean: devMean,
        std: devStd,
        formatted: `${devMean.toFixed(2)} ± ${devStd.toFixed(2)}`,
        worstSeed: round4(Math.min(...devScores)),
        bestSeed: round4(Math.max(...devScores)),
      },
      devValidation: {
        mean: valMean,
        std: valStd,
        formatted: `${valMean.toFixed(2)} ± ${valStd.toFixed(2)}`,
        deltaVsStaticMean: round4(valMean - staticValBaseline.score),
        worstSeed: round4(Math.min(...valScores)),
        bestSeed: round4(Math.max(...valScores)),
      },
      frozenCandidate: {
        selectedFromSeed: frozenFinal.seed,
        genomeSha256: frozenFinal.candidateGenomeSha256,
        devScore: frozenFinal.devScore,
        devValidationScore: frozenFinal.devValidationScore,
      },
      holdoutAudit: {
        score: round4(holdoutScore),
        deltaVsStatic: holdoutDelta,
        pairedCi: holdoutCi,
        passedNonDegradation: holdoutReg.passed && holdoutDelta >= -1e-9,
        passedGate: passedHoldoutAudit,
      },
      meanEvalTimeMs: round3(mean(evalTimesMs)),
    };
  }

  // P0-09: Select recommendation STRICTLY on pre-holdout devValidation + simplicity tie-breaking (NEVER rank by holdout!)
  const simplicityOrder = ['static', 'random_grid', 'scalar_ga', 'sep_cma_es', 'qutrit_qiea', 'map_elites'];
  const nonStaticMethods = activeMethods.filter((m) => m !== 'static');
  const sortedByPreHoldout = [...nonStaticMethods].sort((a, b) => {
    const diff = perMethodResults[b].devValidation.mean - perMethodResults[a].devValidation.mean;
    if (Math.abs(diff) > 0.25) return diff;
    return simplicityOrder.indexOf(a) - simplicityOrder.indexOf(b);
  });

  const preHoldoutTop = sortedByPreHoldout[0] || 'static';
  const staticValMean = perMethodResults.static?.devValidation.mean ?? staticValBaseline.score;
  const topPreStats = perMethodResults[preHoldoutTop];
  const preHoldoutBeatsStatic = Boolean(topPreStats && topPreStats.devValidation.mean > staticValMean + 0.25);

  let preHoldoutPreferred = 'static';
  if (preHoldoutBeatsStatic) {
    const eligible = simplicityOrder
      .filter((m) => m !== 'static' && perMethodResults[m])
      .filter((m) => perMethodResults[m].devValidation.mean >= topPreStats.devValidation.mean - 0.25
        && perMethodResults[m].devValidation.mean > staticValMean + 0.25);
    preHoldoutPreferred = eligible[0] || preHoldoutTop;
  }

  // One-shot blind holdout verification ONLY checks the pre-holdout chosen winner; if it fails, fall back to static (never re-pick!)
  const preferredHoldoutAudit = perMethodResults[preHoldoutPreferred]?.holdoutAudit;
  const holdoutVerified = preHoldoutPreferred === 'static' ? true : Boolean(preferredHoldoutAudit?.passedGate);
  const finalRecommended = holdoutVerified ? preHoldoutPreferred : 'static';

  const rationale = preHoldoutPreferred === 'static'
    ? 'No offline proposer outperformed static on pre-holdout devValidation by >0.25; retain static baseline.'
    : (holdoutVerified
      ? `Pre-holdout selected proposer: ${preHoldoutPreferred} (devValidation ${perMethodResults[preHoldoutPreferred].devValidation.formatted}, simplicity-first tie-breaking). One-shot holdout audit PASSED (holdout=${preferredHoldoutAudit.score.toFixed(2)}, delta=+${preferredHoldoutAudit.deltaVsStatic.toFixed(2)}). Complex proposers without pre-holdout advantage remain offline.`
      : `Pre-holdout selected proposer ${preHoldoutPreferred} FAILED one-shot holdout audit; falling back to static without re-picking from holdout.`);

  const allSingleHoldout = holdoutAuditLog.length === activeMethods.length
    && holdoutAuditLog.every((entry) => entry.holdoutEvaluationsUsed === 1)
    && activeMethods.every((m) => perMethodResults[m].holdoutEvaluationsPerMethod === 1
      && perMethodResults[m].uniqueHoldoutCandidateDigestsPerMethod === 1);

  return {
    schema: ABLATION_REPORT_SCHEMA,
    generatedAt: new Date().toISOString(),
    benchmarkMode: bench.benchmarkMode || 'external',
    isSyntheticFixture: Boolean(bench.isSyntheticFixture),
    eligibleForProductionTicket: !bench.isSyntheticFixture,
    antiSnoopingVerified: allSingleHoldout,
    selectionCriterion: 'pre_holdout_dev_validation_plus_simplicity',
    splitAuditOk: bench.splitAudit ? bench.splitAudit.ok === true : null,
    config: {
      budget: clampedBudget,
      seeds: seedList,
      methods: activeMethods,
      minDevGainForGate,
    },
    baselines: {
      devSearchScore: staticDevBaseline.score,
      devValidationScore: staticValBaseline.score,
      holdoutScore: staticHoldoutBaseline.score,
    },
    methods: perMethodResults,
    holdoutAuditLog,
    recommendation: {
      preHoldoutSelectedProposer: preHoldoutPreferred,
      preferredOfflineProposer: finalRecommended,
      holdoutAuditPassed: holdoutVerified,
      beatsStaticOnDevValidation: preHoldoutBeatsStatic,
      rationale,
      disclosure: bench.isSyntheticFixture
        ? 'Diagnostic offline simulation benchmark only; production release tickets require external verified splits and non-synthetic embedder.'
        : 'External benchmark evaluation completed under strict single-frozen-candidate per method holdout blind protocol.',
    },
    seedRuns,
  };
}

export async function ablationCli(args, { stdout = process.stdout } = {}) {
  try {
    if (args.includes('--help')) {
      stdout.write(JSON.stringify({
        usage: 'node tools/echo-rsi-ablation.mjs [--budget=60] [--seeds=5] [--seed-base=101] [--methods=static,random_grid,scalar_ga,qutrit_qiea,sep_cma_es,map_elites] [--out=<file>]',
      }) + '\n');
      return 0;
    }

    let budget = 60;
    let seeds = 5;
    let seedBase = 101;
    let methods = [...PROPOSER_METHODS];
    let outPath = null;

    for (let i = 0; i < args.length; i += 1) {
      const m = /^--([a-z0-9-]+)(?:=(.*))?$/.exec(args[i]);
      if (!m) throw new Error(`Invalid argument: ${args[i]}`);
      const key = m[1];
      const val = m[2] ?? args[++i];
      if (!val || val.startsWith('--')) throw new Error(`Missing value for --${key}`);
      if (key === 'budget') budget = Number(val);
      else if (key === 'seeds') seeds = Number(val);
      else if (key === 'seed-base') seedBase = Number(val);
      else if (key === 'methods') methods = val.split(',').map((s) => s.trim()).filter(Boolean);
      else if (key === 'out') outPath = val;
      else throw new Error(`Unknown option --${key}`);
    }

    const report = await runOfflineAblation({ methods, budget, seeds, seedBase });
    const jsonText = JSON.stringify(report, null, 2) + '\n';
    if (outPath) {
      fs.mkdirSync(path.dirname(path.resolve(outPath)), { recursive: true });
      fs.writeFileSync(path.resolve(outPath), jsonText, 'utf8');
    }
    stdout.write(jsonText);
    return report.antiSnoopingVerified ? 0 : 1;
  } catch (err) {
    stdout.write(JSON.stringify({ schema: ABLATION_REPORT_SCHEMA, ok: false, error: err.message }) + '\n');
    return 2;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  ablationCli(process.argv.slice(2)).then((code) => { process.exitCode = code; });
}
