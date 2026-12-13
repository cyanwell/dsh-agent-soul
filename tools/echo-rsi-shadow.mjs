#!/usr/bin/env node
// tools/echo-rsi-shadow.mjs — Read-only offline shadow replay comparison (active vs candidate)
// ============================================================================
// Strictly read-only: NEVER writes to SQLite, NEVER modifies GeneVault pointers,
// and NEVER mutates online state. Runs active and candidate genomes side-by-side
// on the exact same query replay set and emits per-query diffs, P50/P95/P99 latency,
// abstention drift, and a structured regression summary.

import fs from 'node:fs';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { pathToFileURL } from 'node:url';
import {
  DEFAULT_ECHO_GENOME,
  validateAndClampGenome,
} from '../src/db/echo-evolution.mjs';
import { computeGenomeSha256 } from '../src/memory/echo-gene-vault.mjs';

export const SHADOW_REPORT_SCHEMA = 'echo-rsi-shadow-report/1';

function round4(n) {
  return Number(Number(n || 0).toFixed(4));
}

function round3(n) {
  return Number(Number(n || 0).toFixed(3));
}

function percentile(values, p) {
  if (!Array.isArray(values) || values.length === 0) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[idx];
}

function mean(values) {
  if (!Array.isArray(values) || values.length === 0) return 0;
  return values.reduce((acc, v) => acc + v, 0) / values.length;
}

/**
 * Built-in read-only deterministic query evaluator for pre-scored candidate pools.
 * Supports replay items containing `candidates: [{ id, ftsRank, vecRank, ledgerRank, exactMatch, negationMatch, superseded, confidence, lexical }]`.
 */
export function evaluateReplayQueryOffline(genome, queryItem) {
  const g = validateAndClampGenome(genome);
  const intent = queryItem.intent && g.intentWeights[queryItem.intent] ? queryItem.intent : 'balanced';
  const w = g.intentWeights[intent];
  const k = g.rrfK;
  const candidates = Array.isArray(queryItem.candidates) ? queryItem.candidates : [];

  const scored = candidates.map((doc) => {
    const ftsPart = doc.ftsRank > 0 ? w.fts / (k + doc.ftsRank) : 0;
    const vecPart = doc.vecRank > 0 ? w.vector / (k + doc.vecRank) : 0;
    const ledPart = doc.ledgerRank > 0 ? w.ledger / (k + doc.ledgerRank) : 0;
    let score = (ftsPart + vecPart + ledPart) * 60;
    if (doc.exactMatch) score *= (1 + g.exactSymbolBoost * 0.4);
    if (doc.negationMatch) score *= g.negationBoost;
    if (doc.superseded) score *= (1 - g.supersededPenalty);
    const conf = Number.isFinite(Number(doc.confidence)) ? Number(doc.confidence) : Math.min(1, score);
    return {
      id: String(doc.id),
      score: round4(score),
      confidence: round4(conf),
      lexical: Number.isFinite(Number(doc.lexical)) ? Number(doc.lexical) : 0.25,
      superseded: Boolean(doc.superseded),
    };
  });

  scored.sort((a, b) => b.score - a.score || a.id.localeCompare(b.id));
  const top = scored[0] || null;
  const topScore = top ? top.confidence : 0;
  const topLex = top ? top.lexical : 0;

  // CRAG abstention gate
  const abstained = !top
    || topScore < g.cragAbstainConf
    || (topScore < g.cragHighConf && topLex < g.cragMinLexical);

  return {
    abstained,
    topIds: abstained ? [] : scored.slice(0, 5).map((d) => d.id),
    topScore: round4(topScore),
    results: abstained ? [] : scored.slice(0, 5),
  };
}

function scoreQueryOutcome(queryItem, outcome) {
  const expectedIds = Array.isArray(queryItem.expectedIds) ? queryItem.expectedIds.map(String) : [];
  const staleIds = new Set(Array.isArray(queryItem.staleIds) ? queryItem.staleIds.map(String) : []);
  const shouldAbstain = Boolean(queryItem.shouldAbstain);
  const topIds = Array.isArray(outcome?.topIds) ? outcome.topIds.map(String) : [];
  const abstained = Boolean(outcome?.abstained);

  if (shouldAbstain) {
    return {
      passed: abstained,
      recallAt5: abstained ? 1 : 0,
      top1Hit: abstained ? 1 : 0,
      falseAbstain: false,
      staleLeaked: false,
    };
  }

  const expectedSet = new Set(expectedIds);
  const hitsIn5 = topIds.slice(0, 5).filter((id) => expectedSet.has(id)).length;
  const recallAt5 = expectedSet.size > 0 ? hitsIn5 / expectedSet.size : (abstained ? 0 : 1);
  const top1Hit = topIds.length > 0 && expectedSet.has(topIds[0]) ? 1 : 0;
  const staleLeaked = topIds.length > 0 && staleIds.has(topIds[0]);
  const passed = !abstained && recallAt5 > 0 && !staleLeaked;

  return {
    passed,
    recallAt5: round4(recallAt5),
    top1Hit,
    falseAbstain: abstained,
    staleLeaked,
  };
}

/**
 * Run read-only offline shadow replay comparing activeGenome vs candidateGenome.
 */
export async function runShadowComparison({
  queries = [],
  activeGenome = DEFAULT_ECHO_GENOME,
  candidateGenome = DEFAULT_ECHO_GENOME,
  evaluateQueryFn = null,
  maxP99Ratio = 1.10,
  maxAbstainDrift = 0.05,
  maxRegressions = 0,
} = {}) {
  if (!Array.isArray(queries)) {
    throw new TypeError('runShadowComparison requires queries array');
  }

  const active = Object.freeze(validateAndClampGenome(activeGenome));
  const candidate = Object.freeze(validateAndClampGenome(candidateGenome));
  const evalFn = typeof evaluateQueryFn === 'function' ? evaluateQueryFn : evaluateReplayQueryOffline;

  const activeLatencies = [];
  const candidateLatencies = [];
  const perQueryDiffs = [];
  const regressions = [];
  const improvements = [];

  let activeAbstains = 0;
  let candidateAbstains = 0;
  let flippedToAbstain = 0;
  let flippedToAnswer = 0;
  let sameCount = 0;
  let changedNeutralCount = 0;

  let activePassSum = 0;
  let candPassSum = 0;
  let activeRecallSum = 0;
  let candRecallSum = 0;
  let activeFalseAbstainSum = 0;
  let candFalseAbstainSum = 0;

  for (let i = 0; i < queries.length; i += 1) {
    const q = queries[i];
    const queryId = String(q.id || `q-${i + 1}`);

    // Interleave order deterministically by index parity to reduce CPU warm-up skew
    let activeRes;
    let candRes;
    let activeMs;
    let candMs;

    if (i % 2 === 0) {
      const t0 = performance.now();
      activeRes = await evalFn(active, q);
      activeMs = performance.now() - t0;

      const t1 = performance.now();
      candRes = await evalFn(candidate, q);
      candMs = performance.now() - t1;
    } else {
      const t1 = performance.now();
      candRes = await evalFn(candidate, q);
      candMs = performance.now() - t1;

      const t0 = performance.now();
      activeRes = await evalFn(active, q);
      activeMs = performance.now() - t0;
    }

    activeLatencies.push(activeMs);
    candidateLatencies.push(candMs);

    const aAbstain = Boolean(activeRes?.abstained);
    const cAbstain = Boolean(candRes?.abstained);
    if (aAbstain) activeAbstains += 1;
    if (cAbstain) candidateAbstains += 1;
    if (!aAbstain && cAbstain) flippedToAbstain += 1;
    if (aAbstain && !cAbstain) flippedToAnswer += 1;

    const aScore = scoreQueryOutcome(q, activeRes);
    const cScore = scoreQueryOutcome(q, candRes);
    activePassSum += aScore.passed ? 1 : 0;
    candPassSum += cScore.passed ? 1 : 0;
    activeRecallSum += aScore.recallAt5;
    candRecallSum += cScore.recallAt5;
    activeFalseAbstainSum += aScore.falseAbstain ? 1 : 0;
    candFalseAbstainSum += cScore.falseAbstain ? 1 : 0;

    const aTop = Array.isArray(activeRes?.topIds) ? activeRes.topIds : [];
    const cTop = Array.isArray(candRes?.topIds) ? candRes.topIds : [];
    const outputIdentical = aAbstain === cAbstain && aTop.join(',') === cTop.join(',');

    let status = 'same';
    if (!outputIdentical) {
      const regressed = (aScore.passed && !cScore.passed)
        || (cScore.recallAt5 < aScore.recallAt5 - 1e-9)
        || (!aScore.staleLeaked && cScore.staleLeaked)
        || (!aScore.falseAbstain && cScore.falseAbstain);
      const improved = (!aScore.passed && cScore.passed)
        || (cScore.recallAt5 > aScore.recallAt5 + 1e-9)
        || (aScore.staleLeaked && !cScore.staleLeaked)
        || (aScore.falseAbstain && !cScore.falseAbstain);

      if (regressed && !improved) {
        status = 'regressed';
      } else if (improved && !regressed) {
        status = 'improved';
      } else {
        status = 'changed';
      }
    }

    const diffRow = {
      queryId,
      category: q.category || 'general',
      shouldAbstain: Boolean(q.shouldAbstain),
      status,
      activeAbstained: aAbstain,
      candidateAbstained: cAbstain,
      activeTopIds: aTop.slice(0, 5),
      candidateTopIds: cTop.slice(0, 5),
      activeRecallAt5: aScore.recallAt5,
      candidateRecallAt5: cScore.recallAt5,
      activePassed: aScore.passed,
      candidatePassed: cScore.passed,
      activeLatencyMs: round3(activeMs),
      candidateLatencyMs: round3(candMs),
    };

    perQueryDiffs.push(diffRow);
    if (status === 'same') sameCount += 1;
    else if (status === 'improved') improvements.push(diffRow);
    else if (status === 'regressed') regressions.push(diffRow);
    else changedNeutralCount += 1;
  }

  const n = queries.length || 1;
  const activeRate = round4(activeAbstains / n);
  const candidateRate = round4(candidateAbstains / n);
  const abstainDrift = round4(candidateRate - activeRate);

  const activeP50 = round3(percentile(activeLatencies, 50));
  const activeP95 = round3(percentile(activeLatencies, 95));
  const activeP99 = round3(percentile(activeLatencies, 99));
  const candP50 = round3(percentile(candidateLatencies, 50));
  const candP95 = round3(percentile(candidateLatencies, 95));
  const candP99 = round3(percentile(candidateLatencies, 99));
  const p99Ratio = activeP99 > 0.05 ? round4(candP99 / activeP99) : 1;

  const activePassRate = round4(activePassSum / n);
  const candPassRate = round4(candPassSum / n);
  const activeRecall = round4(activeRecallSum / n);
  const candRecall = round4(candRecallSum / n);

  const p99ExceededCap = activeP99 > 1.0 && p99Ratio > maxP99Ratio;
  const abstainDriftExceeded = Math.abs(abstainDrift) > maxAbstainDrift + 1e-9;
  const regressionsExceeded = regressions.length > maxRegressions;

  return {
    schema: SHADOW_REPORT_SCHEMA,
    readOnly: true,
    generatedAt: new Date().toISOString(),
    queryCount: queries.length,
    activeGenomeSha256: computeGenomeSha256(active),
    candidateGenomeSha256: computeGenomeSha256(candidate),
    latency: {
      active: { p50Ms: activeP50, p95Ms: activeP95, p99Ms: activeP99, meanMs: round3(mean(activeLatencies)) },
      candidate: { p50Ms: candP50, p95Ms: candP95, p99Ms: candP99, meanMs: round3(mean(candidateLatencies)) },
      p99DeltaMs: round3(candP99 - activeP99),
      p99Ratio,
    },
    abstention: {
      activeRate,
      candidateRate,
      drift: abstainDrift,
      flippedToAbstain,
      flippedToAnswer,
    },
    metrics: {
      active: {
        passRate: activePassRate,
        meanRecallAt5: activeRecall,
        falseAbstainRate: round4(activeFalseAbstainSum / n),
      },
      candidate: {
        passRate: candPassRate,
        meanRecallAt5: candRecall,
        falseAbstainRate: round4(candFalseAbstainSum / n),
      },
      delta: {
        passRate: round4(candPassRate - activePassRate),
        meanRecallAt5: round4(candRecall - activeRecall),
        falseAbstainRate: round4((candFalseAbstainSum - activeFalseAbstainSum) / n),
      },
    },
    regressionSummary: {
      totalDiffs: queries.length - sameCount,
      sameCount,
      improvedCount: improvements.length,
      regressedCount: regressions.length,
      changedNeutralCount,
      p99ExceededCap,
      abstainDriftExceeded,
      passed: !regressionsExceeded && !p99ExceededCap && !abstainDriftExceeded,
    },
    regressions,
    improvements,
    perQueryDiffs,
  };
}

export async function shadowCli(args, { stdout = process.stdout } = {}) {
  try {
    if (args.includes('--help')) {
      stdout.write(JSON.stringify({
        usage: 'node tools/echo-rsi-shadow.mjs --queries=<file> [--active=<file>] [--candidate=<file>] [--out=<file>]',
      }) + '\n');
      return 0;
    }

    const opts = {};
    for (let i = 0; i < args.length; i += 1) {
      const m = /^--([a-z0-9-]+)(?:=(.*))?$/.exec(args[i]);
      if (!m) throw new Error(`Invalid argument: ${args[i]}`);
      const key = m[1];
      const val = m[2] ?? args[++i];
      if (!val || val.startsWith('--')) throw new Error(`Missing value for --${key}`);
      opts[key] = val;
    }

    const readJson = (fp) => JSON.parse(fs.readFileSync(path.resolve(fp), 'utf8').replace(/^\uFEFF/, ''));
    if (!opts.queries) throw new Error('--queries=<file> is required');

    const rawQueries = readJson(opts.queries);
    const queries = Array.isArray(rawQueries) ? rawQueries : (rawQueries.queries || []);
    const activeGenome = opts.active ? readJson(opts.active) : DEFAULT_ECHO_GENOME;
    const candidateGenome = opts.candidate ? readJson(opts.candidate) : DEFAULT_ECHO_GENOME;

    const report = await runShadowComparison({
      queries,
      activeGenome: activeGenome.genomeParams || activeGenome.genome || activeGenome,
      candidateGenome: candidateGenome.genomeParams || candidateGenome.genome || candidateGenome,
    });

    const jsonText = JSON.stringify(report, null, 2) + '\n';
    if (opts.out) {
      fs.mkdirSync(path.dirname(path.resolve(opts.out)), { recursive: true });
      fs.writeFileSync(path.resolve(opts.out), jsonText, 'utf8');
    }
    stdout.write(jsonText);
    return report.regressionSummary.passed ? 0 : 1;
  } catch (err) {
    stdout.write(JSON.stringify({ schema: SHADOW_REPORT_SCHEMA, ok: false, error: err.message }) + '\n');
    return 2;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  shadowCli(process.argv.slice(2)).then((code) => { process.exitCode = code; });
}
