#!/usr/bin/env node
// benchmarks/decathlon/eval-decathlon-3000.mjs
// Deterministic, ZERO-LLM, ZERO-API-KEY evaluation & verification runner for the
// expanded Memory Decathlon (3,000 frozen v4.0 questions + 90 S1 + Whole-Paper E2E).
//
// Strictly read-only against <CORPUS_ROOT>: copies only the small T3/T4/T6 track
// files (~0.7 MB) into an isolated temp workspace under os.tmpdir() so the frozen
// corpus directory is never modified (no .sandbox created inside <CORPUS_ROOT>).
//
// Runs live deterministic checks on:
//   1. Corpus manifest SHA-256 verification (all 6 tracks)
//   2. Decathlon 3,000 classification conservation (0 dropped, 0 duplicated, Cat-5 segregated)
//   3. S1 "回声湾" frozen seal & score check (76.53, 66/90, paper 98.0638/100)
//   4. T3 CN-CausalChain (208Q mechanical zero-LLM: BM25 vs ECHO)
//   5. T4 Local Governance (Golden 80Q deterministic: legacy dense vectors vs ECHO hybrid)
//   6. T6 Paper-Reconstruct (54Q structured zero-LLM: BM25 vs ECHO)
//   7. T6 Whole-Paper Zero-File-Read + 4 stress permutations (8 permission-isolated runs)
//   8. Verified catalog/reference distributions for T1 (500), T2 (1,540+446), T3 Novel (92), T5 (80)
//      — explicitly labeled catalog_distribution / reference_measured_report, NEVER fabricated!

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import {
  DEFAULT_CORPUS_ROOT,
  CORPUS_PLACEHOLDER,
  BANNED_TOKENS,
  FORBIDDEN_PATH_PATTERNS,
  compileDecathlon3000,
} from './compile-decathlon-3000.mjs';
import { grade } from './score.mjs';
import { checkSeals, replay } from './replay.mjs';
import { runPaperStress } from './paper.mjs';
import { runT3ChainBaseline, runT6Structured54Baseline } from '../v4/run-v4-baselines.mjs';
import { runBenchmark as runGolden80Benchmark } from '../../tools/echo-golden-benchmark.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));

function readJsonl(filePath) {
  return fs
    .readFileSync(filePath, 'utf8')
    .trim()
    .split(/\r?\n/u)
    .map(JSON.parse);
}

function sha256Text(text) {
  return createHash('sha256').update(text, 'utf8').digest('hex');
}

function assertCleanOutput(text) {
  const lower = text.toLowerCase();
  for (const tok of BANNED_TOKENS) {
    if (lower.includes(tok.toLowerCase())) {
      throw new Error(`Privacy redline violation: banned token "${tok}" in eval output.`);
    }
  }
  for (const pat of FORBIDDEN_PATH_PATTERNS) {
    const m = pat.exec(text);
    if (m) throw new Error(`Privacy redline violation: forbidden path/secret "${m[0]}" in eval output.`);
  }
}

function stageReadOnlyTracks(corpusRoot, tempRoot) {
  const srcTracks = path.join(corpusRoot, 'tracks');
  const dstTracks = path.join(tempRoot, 'tracks');
  fs.mkdirSync(dstTracks, { recursive: true });
  const files = [
    't3_cn_causalchain.jsonl',
    't3_cn_chain_corpus.json',
    't4_local_governance.jsonl',
    't4_local_governance_corpus.json',
    't6_paper_reconstruct.jsonl',
    't6_paper_shuffled_chunks.jsonl',
    't6_paper_primary_gold.jsonl',
  ];
  for (const name of files) {
    fs.copyFileSync(path.join(srcTracks, name), path.join(dstTracks, name));
  }
  return tempRoot;
}

function createEvalTempRoot() {
  const sysTmp = os.tmpdir();
  // paper-reconstruct-eval.mjs enforces non-C: sandbox path on Windows
  const isWinC = /^[Cc]:[\\/]/.test(sysTmp);
  const base = isWinC && !/^[Cc]:[\\/]/.test(HERE) ? path.join(HERE, '.sandbox-tmp') : sysTmp;
  fs.mkdirSync(base, { recursive: true });
  return {
    tempRoot: fs.mkdtempSync(path.join(base, 'ags-decathlon-3000-')),
    cleanupBase: base !== sysTmp ? base : null,
  };
}

export async function runDecathlon3000Eval({
  corpusRoot = DEFAULT_CORPUS_ROOT,
  withReplay = false,
  requireReal = false,
  withStress = true,
  verbose = false,
} = {}) {
  const log = (msg) => {
    if (verbose) process.stderr.write(`[eval-decathlon-3000] ${msg}\n`);
  };
  const root = path.resolve(corpusRoot);
  log('Compiling & verifying corpus manifest SHA-256...');
  const compiled = compileDecathlon3000({ corpusRoot: root });

  // Verify S1 frozen seals & optionally full 150-turn SQLite replay
  const sealCheck = checkSeals();
  const s1Grade = grade(path.join(HERE, 'records/luna-s1.jsonl'));
  assert.equal(s1Grade.total, 76.53);
  assert.equal(s1Grade.hit, 66);
  assert.equal(s1Grade.tracks[9].score, 98.0638);
  const s1Replay = withReplay ? await replay() : null;

  const { tempRoot, cleanupBase } = createEvalTempRoot();
  try {
    const stagedCorpus = stageReadOnlyTracks(root, path.join(tempRoot, 'corpus'));
    const stressWork = path.join(tempRoot, 'paper-stress');

    // 1. T3 CN-CausalChain 208 (mechanical zero-LLM)
    log('Running T3 CN-CausalChain 208...');
    const t3 = runT3ChainBaseline({ corpusRoot: stagedCorpus });
    assert.equal(t3.arms.agentsoul_echo.denominator, 208);

    // 2. T4 Local Governance Golden 80 (deterministic zero-LLM)
    log('Running T4 Local Governance Golden 80...');
    const stagedTracks = path.join(stagedCorpus, 'tracks');
    const t4Questions = readJsonl(path.join(stagedTracks, 't4_local_governance.jsonl'));
    const t4CorpusWrap = JSON.parse(
      fs.readFileSync(path.join(stagedTracks, 't4_local_governance_corpus.json'), 'utf8')
    );
    const frozenT4Fixture = {
      name: 'T4_Local_Governance_Frozen_v4',
      version: t4CorpusWrap.schemaVersion || '4.0',
      categories: t4CorpusWrap.categories,
      corpus: t4CorpusWrap.corpus,
      queries: t4Questions.map((q) => ({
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
    const t4Raw = await runGolden80Benchmark({
      mode: 'compare',
      embedderMode: requireReal ? 'real' : 'auto',
      fixture: frozenT4Fixture,
      fixtureSourceLabel: 'frozen:tracks/t4_local_governance.jsonl',
    });
    assert.equal(t4Questions.length, 80);

    // 3. T6 Paper-Reconstruct 54 structured questions (zero-LLM)
    log('Running T6 Paper-Reconstruct 54...');
    const t6 = runT6Structured54Baseline({ corpusRoot: stagedCorpus });
    assert.equal(t6.arms.agentsoul_echo.denominator, 54);

    // 4. T6 Whole-Paper Zero-File-Read + 4 stress permutations (8 isolated runs)
    let stressSummary = null;
    if (withStress) {
      log('Running T6 Whole-Paper 4 stress permutations (8 isolated runs)...');
      const stress = runPaperStress(stagedCorpus, stressWork);
      assert.equal(stress.pairs.length, 4);
      for (const pair of stress.pairs) {
        assert.equal(pair.full.guard.permissionDenied, true);
        assert.equal(pair.full.guard.readAttempts, 0);
        assert.equal(pair.full.guard.negativeControl, 1);
        assert.equal(pair.masked.guard.permissionDenied, true);
        assert.equal(pair.masked.guard.readAttempts, 0);
        assert.equal(pair.masked.guard.negativeControl, 1);
        assert.equal(pair.full.counts.contaminatedSections, 0);
        assert.equal(pair.masked.counts.contaminatedSections, 0);
      }
      stressSummary = {
        protocol: stress.protocol,
        countsTowardSeason: false,
        status: 'measured_zero_llm_live',
        pairCount: stress.pairs.length,
        allGuardsPassed: true,
        totalSourceReadAttempts: 0,
        pairs: stress.pairs.map((p) => ({
          permutation: p.permutation,
          orderDigest: p.orderDigest,
          fullScore: Number((p.full.score * 100).toFixed(4)),
          fullRecalled: p.full.counts.fullVerbatimPrimaryChunks,
          goldChunks: p.full.counts.goldChunks,
          maskedPrimary: p.masked.maskedPrimary,
          maskedRecalled: p.masked.counts.fullVerbatimPrimaryChunks,
          maskedScore: Number((p.masked.score * 100).toFixed(4)),
          maskedFormulaAndNumberFidelity: Number((p.masked.metrics.formulaAndNumberFidelity * 100).toFixed(2)),
          contaminatedFull: p.full.counts.contaminatedSections,
          contaminatedMasked: p.masked.counts.contaminatedSections,
          readAttemptsFull: p.full.guard.readAttempts,
          readAttemptsMasked: p.masked.guard.readAttempts,
        })),
      };
    }

    const result = {
      schemaVersion: 'agentsoul-decathlon-3000-eval/1.1',
      corpusRootPlaceholder: CORPUS_PLACEHOLDER,
      manifestSha256: compiled.manifestSha256,
      forbidCrossTrackArithmeticMean: true,
      forbidLocomoCorePlusCat5Sum: true,
      conservation: compiled.totals,
      season1Frozen: {
        status: 'frozen_verified_zero_llm',
        total: s1Grade.total,
        hit: s1Grade.hit,
        probes: s1Grade.probes,
        paperScore: s1Grade.tracks[9].score,
        driftFiles: sealCheck.drift,
        replay: s1Replay
          ? {
              turns: s1Replay.turns,
              sameBase: s1Replay.sameBase,
              sameSupplement: s1Replay.sameSupplement,
              samePrompt: s1Replay.samePrompt,
              changed: s1Replay.changed,
            }
          : null,
      },
      measuredZeroLlmTracks: {
        T3_CN_CausalChain_208: {
          status: 'measured_zero_llm_live',
          denominator: 208,
          protocol: 'mechanical_zero_llm',
          bm25: {
            evidenceRecall: t3.arms.bm25_only.evidenceRecall,
            mechanicalAccuracy: t3.arms.bm25_only.mechanicalAccuracy,
            avgInjectedTokens: t3.arms.bm25_only.avgInjectedTokens,
          },
          echo: {
            evidenceRecall: t3.arms.agentsoul_echo.evidenceRecall,
            mechanicalAccuracy: t3.arms.agentsoul_echo.mechanicalAccuracy,
            avgInjectedTokens: t3.arms.agentsoul_echo.avgInjectedTokens,
          },
        },
        T4_Local_Governance_80: {
          status: 'measured_zero_llm_live',
          denominator: 80,
          protocol: '5_categories_x_16_deterministic_compare',
          // Historical reports used the wrong label. Do not rewrite frozen files.
          embedding: {
            model: t4Raw.embedder,
            type: t4Raw.embedderModel.kind,
            dimension: t4Raw.embedderModel.dimension,
            modelSha256: t4Raw.embedderModel.sha256,
          },
          legacyDense: {
            RecallAt5: t4Raw.legacy.metrics.RecallAt5,
            MRRAt10: t4Raw.legacy.metrics.MRRAt10,
            StaleFactSuppressionRate: t4Raw.legacy.metrics.StaleFactSuppressionRate,
            NegationTop1Acc: t4Raw.legacy.metrics.NegationTop1Acc,
            abstentionRecall: t4Raw.legacy.metrics.abstentionRecall,
            abstentionPrecision: t4Raw.legacy.metrics.abstentionPrecision,
          },
          echoHybrid: {
            RecallAt5: t4Raw.hybrid.metrics.RecallAt5,
            MRRAt10: t4Raw.hybrid.metrics.MRRAt10,
            StaleFactSuppressionRate: t4Raw.hybrid.metrics.StaleFactSuppressionRate,
            NegationTop1Acc: t4Raw.hybrid.metrics.NegationTop1Acc,
            abstentionRecall: t4Raw.hybrid.metrics.abstentionRecall,
            abstentionPrecision: t4Raw.hybrid.metrics.abstentionPrecision,
          },
        },
        T6_Paper_Reconstruct_54: {
          status: 'measured_zero_llm_live',
          denominator: 54,
          protocol: 'D1_to_D6_deterministic_zero_llm',
          bm25: {
            overallPassRate: t6.arms.bm25_only.overallPassRate,
            abstentionRecall: t6.arms.bm25_only.abstentionRecall,
            abstentionPrecision: t6.arms.bm25_only.abstentionPrecision,
          },
          echo: {
            overallPassRate: t6.arms.agentsoul_echo.overallPassRate,
            abstentionRecall: t6.arms.agentsoul_echo.abstentionRecall,
            abstentionPrecision: t6.arms.agentsoul_echo.abstentionPrecision,
          },
        },
        T6_WholePaper_Stress_4Perm: stressSummary,
      },
      catalogOnlyDistributions: {
        disclosure: 'T1 (500Q), T2 Core (1,540Q), T2 Cat-5 Segregated (446Q), T3 Novel (92Q), and T5 (80Q) require external embedder/LLM evaluation; their full counts and SHA-256 provenance are verified live from the frozen corpus and marked catalog_distribution (no fabricated scores).',
        T1_EN_LongMem: compiled.trackDistributions.T1,
        T2_EN_MultiSession: compiled.trackDistributions.T2,
        T3_Novel_92: {
          status: 'catalog_distribution',
          totalQuestions: 92,
          note: 'Subtrack novel_causal_main within T3 (300 - 208 chain_state_probe = 92)',
        },
        T5_EN_UltraLong: compiled.trackDistributions.T5,
      },
      referenceReports: compiled.referenceReports,
    };

    const jsonText = JSON.stringify(result, null, 2) + '\n';
    assertCleanOutput(jsonText);
    return result;
  } finally {
    fs.rmSync(tempRoot, { recursive: true, force: true, maxRetries: 4, retryDelay: 150 });
    if (cleanupBase && fs.existsSync(cleanupBase) && fs.readdirSync(cleanupBase).length === 0) {
      try { fs.rmdirSync(cleanupBase); } catch {}
    }
  }
}

function parseArgs(argv) {
  const opts = {
    corpusRoot: DEFAULT_CORPUS_ROOT,
    withReplay: false,
    withStress: true,
    outPath: null,
    embedIntoSummary: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === '--corpus' && argv[i + 1]) opts.corpusRoot = argv[++i];
    else if (argv[i] === '--out' && argv[i + 1]) opts.outPath = path.resolve(argv[++i]);
    else if (argv[i] === '--require-real') opts.requireReal = true;
    else if (argv[i] === '--replay') opts.withReplay = true;
    else if (argv[i] === '--no-stress') opts.withStress = false;
    else if (argv[i] === '--embed-summary') opts.embedIntoSummary = true;
  }
  return opts;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const opts = parseArgs(process.argv.slice(2));
  const result = await runDecathlon3000Eval({
    corpusRoot: opts.corpusRoot,
    withReplay: opts.withReplay,
    requireReal: Boolean(opts.requireReal || opts.embedIntoSummary),
    withStress: opts.withStress,
    verbose: true,
  });

  if (opts.outPath) {
    fs.mkdirSync(path.dirname(opts.outPath), { recursive: true });
    fs.writeFileSync(opts.outPath, JSON.stringify(result, null, 2) + '\n', 'utf8');
  }

  if (opts.embedIntoSummary) {
    const summaryPath = path.join(HERE, 'decathlon-3000-summary.json');
    const summary = JSON.parse(fs.readFileSync(summaryPath, 'utf8'));
    summary.zeroLlmEval = {
      status: 'measured_zero_llm_live',
      note: 'Deterministic zero-LLM verification output (volatile wall-clock timings excluded for byte-identical reproducibility).',
      measuredZeroLlmTracks: result.measuredZeroLlmTracks,
      catalogOnlyDistributions: {
        disclosure: result.catalogOnlyDistributions.disclosure,
      },
    };
    const nextText = JSON.stringify(summary, null, 2) + '\n';
    assertCleanOutput(nextText);
    fs.writeFileSync(summaryPath, nextText, 'utf8');
    console.log('Embedded deterministic zeroLlmEval into decathlon-3000-summary.json SHA-256:', sha256Text(nextText));
  }

  console.log(JSON.stringify({
    ok: true,
    s1: { total: result.season1Frozen.total, hit: result.season1Frozen.hit, paper: result.season1Frozen.paperScore, replayChanged: result.season1Frozen.replay?.changed ?? null },
    T3_208: result.measuredZeroLlmTracks.T3_CN_CausalChain_208,
    T4_80: result.measuredZeroLlmTracks.T4_Local_Governance_80,
    T6_54: result.measuredZeroLlmTracks.T6_Paper_Reconstruct_54,
    T6_stress_pairs: result.measuredZeroLlmTracks.T6_WholePaper_Stress_4Perm?.pairCount ?? 0,
    T6_stress_allGuardsPassed: result.measuredZeroLlmTracks.T6_WholePaper_Stress_4Perm?.allGuardsPassed ?? null,
  }, null, 2));
}
