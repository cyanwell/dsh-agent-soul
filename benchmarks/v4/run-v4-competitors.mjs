#!/usr/bin/env node
// benchmarks/v4/run-v4-competitors.mjs
// Same-Ruler Open-Source Competitor Benchmark Runner for AgentSoul Unified Benchmark v4.0.
// Evaluates open-source memory & retrieval competitors (rank-bm25, qdrant-client Dense,
// Hybrid RRF, mem0ai Local, Sliding-Window Naive) side-by-side against live AgentSoul ECHO v4.3
// on the exact same frozen corpora, exact same shared embeddings, exact same context budgets,
// and exact same grading functions.
//
// Usage:
//   node benchmarks/v4/run-v4-competitors.mjs
//   node benchmarks/v4/run-v4-competitors.mjs --tracks=t3,t4,t6 --arms=bm25,dense,hybrid_rrf,mem0_local,sliding_window,echo_v43 --out=...
//   node benchmarks/v4/run-v4-competitors.mjs --embedder=auto|real|deterministic [--json]

import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  DEFAULT_CORPUS_ROOT,
  writeJsonPretty,
} from './v4-utils.mjs';
import {
  COMPETITOR_ARMS,
  PYTHON_ARM_IDS,
  loadCorpusManifest,
  parseArmsOption,
  parseTracksOption,
  probePythonEnvironment,
  verifyCompetitorReportInvariants,
} from './competitors/arm-registry.mjs';
import {
  createSharedBenchEmbedder,
  runT3Competitors,
  runT4Competitors,
  runT6Competitors,
} from './competitors/track-runners.mjs';

export function parseCompetitorCliArgs(argv) {
  const opts = {
    corpusRoot: DEFAULT_CORPUS_ROOT,
    tracks: ['t3', 't4', 't6'],
    arms: null, // null -> DEFAULT_ARMS
    outPath: null,
    embedderMode: 'auto',
    pythonBin: null,
    json: false,
    help: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--help' || arg === '-h') opts.help = true;
    else if (arg === '--json') opts.json = true;
    else if (arg.startsWith('--corpus-root=')) opts.corpusRoot = arg.slice('--corpus-root='.length);
    else if (arg === '--corpus-root') opts.corpusRoot = argv[++i];
    else if (arg.startsWith('--tracks=')) opts.tracks = parseTracksOption(arg.slice('--tracks='.length));
    else if (arg === '--tracks') opts.tracks = parseTracksOption(argv[++i]);
    else if (arg.startsWith('--arms=')) opts.arms = parseArmsOption(arg.slice('--arms='.length));
    else if (arg === '--arms') opts.arms = parseArmsOption(argv[++i]);
    else if (arg.startsWith('--out=')) opts.outPath = arg.slice('--out='.length);
    else if (arg === '--out') opts.outPath = argv[++i];
    else if (arg.startsWith('--embedder=')) opts.embedderMode = arg.slice('--embedder='.length);
    else if (arg === '--embedder') opts.embedderMode = argv[++i];
    else if (arg.startsWith('--python=')) opts.pythonBin = arg.slice('--python='.length);
    else if (arg === '--python') opts.pythonBin = argv[++i];
    else throw new Error(`Unknown CLI option: ${arg}`);
  }

  opts.arms = parseArmsOption(opts.arms);
  if (!opts.outPath) {
    opts.outPath = path.join(opts.corpusRoot, 'reports', 'v4-competitors-offline.json');
  }
  return opts;
}

/**
 * Run same-ruler open-source competitor comparison across selected offline tracks.
 */
export async function runV4CompetitorsBenchmark({
  corpusRoot = DEFAULT_CORPUS_ROOT,
  tracks = ['t3', 't4', 't6'],
  arms = null,
  embedderMode = 'auto',
  pythonBin = null,
  outPath = null,
  sharedEmbedder = null,
} = {}) {
  const selectedTracks = parseTracksOption(tracks);
  const selectedArms = parseArmsOption(arms);
  const executedAt = new Date().toISOString();

  // P1-13: Strictly verify manifest SHA-256 AND every actual input file SHA-256 before executing any arm
  const { manifest, corpusHash, verifiedFiles } = loadCorpusManifest(corpusRoot, {
    verifyTracks: selectedTracks,
    verifyInputFiles: true,
  });

  const needsPython = selectedArms.some((id) => PYTHON_ARM_IDS.includes(id));
  const pythonEnv = needsPython
    ? await probePythonEnvironment({ pythonBin, corpusRoot })
    : null;

  const embedder = sharedEmbedder || await createSharedBenchEmbedder({ mode: embedderMode });
  const embedderMeta = embedder.meta;

  const trackResults = {};
  const ctx = {
    corpusRoot,
    corpusHash,
    manifest,
    arms: selectedArms,
    sharedEmbedder: embedder,
    pythonBin,
    pythonEnv,
    timestamp: executedAt,
  };

  if (selectedTracks.includes('t3')) {
    trackResults.T3_CN_CausalChain_208 = await runT3Competitors(ctx);
  }
  if (selectedTracks.includes('t4')) {
    trackResults.T4_Local_Governance_80 = await runT4Competitors(ctx);
  }
  if (selectedTracks.includes('t6')) {
    const t6 = await runT6Competitors(ctx);
    trackResults.T6_Paper_Reconstruct_54 = t6.structured54;
    trackResults.T6_Whole_Paper_ZeroFile_Reconstruct = t6.wholePaper;
  }

  const armSpecs = {};
  for (const id of selectedArms) {
    armSpecs[id] = COMPETITOR_ARMS[id];
  }

  const report = {
    schemaVersion: 'agentsoul-v4-competitors-offline-1',
    executedAt,
    protocolRules: {
      forbidCrossTrackArithmeticMean: true,
      forbidLocomoCorePlusCat5Sum: true,
      sameRulerSharedCorpus: true,
      sameRulerSharedEmbedder: true,
      sameRulerSharedJudges: true,
      inputFilesSha256Verified: verifiedFiles.length,
      zeroCloudApiKeyPassthrough: true,
      zeroSourceFileReadsInT6: true,
    },
    protocolNote: 'Per Benchmark v4.0 spec, cross-track arithmetic averaging is strictly forbidden; every track reports its own denominator, primary metrics, and full four-tuple disclosure.',
    fourTuple: {
      corpusHash,
      judgeModel: 'none (mechanical_zero_llm)',
      judgeProtocol: 'mechanical_zero_llm_per_track_exact',
      answerModel: 'none (retrieval_only_offline)',
      retrievalProtocol: `same_ruler_shared_embedder:${embedderMeta.modelId}(dim=${embedderMeta.dimension},synthetic=${embedderMeta.isSynthetic})`,
      timestamp: executedAt,
    },
    environment: {
      nodeVersion: process.version,
      embedder: embedderMeta,
      pythonEnv,
    },
    armsCatalog: armSpecs,
    selectedTracks,
    selectedArms,
    tracks: trackResults,
  };

  const check = verifyCompetitorReportInvariants(report);
  if (!check.ok) {
    throw new Error(`Competitor report failed anti-cheat/privacy invariant check:\n- ${check.errors.join('\n- ')}`);
  }

  if (outPath) {
    writeJsonPretty(outPath, report);
  }
  return report;
}

const pct = (v) => (v == null ? '   N/A' : `${(Number(v) * 100).toFixed(2).padStart(6)}%`);

export function formatCompetitorReport(report) {
  const lines = [];
  lines.push('========================================================================================');
  lines.push('AgentSoul Unified Benchmark v4.0 — Same-Ruler Open-Source Competitor Comparison');
  lines.push(`corpusHash : ${report.fourTuple.corpusHash}`);
  lines.push(`embedder   : ${report.environment.embedder.modelId} (dim=${report.environment.embedder.dimension}, synthetic=${report.environment.embedder.isSynthetic})`);
  lines.push(`judge      : ${report.fourTuple.judgeProtocol}`);
  lines.push(`timestamp  : ${report.fourTuple.timestamp}`);
  if (report.environment.pythonEnv?.packages) {
    const pkgs = Object.entries(report.environment.pythonEnv.packages).map(([k, v]) => `${k}==${v}`).join(', ');
    lines.push(`pythonLibs : Python ${report.environment.pythonEnv.pythonVersion} | ${pkgs}`);
  }
  lines.push('========================================================================================');

  const t3 = report.tracks.T3_CN_CausalChain_208;
  if (t3) {
    lines.push('\n[Track T3] CN-CausalChain (chain_state_probe, N=208, mechanical_zero_llm)');
    lines.push('  Arm              | EvRecall | MechAcc | AvgTok | Elapsed(ms) | Mode');
    lines.push('  -----------------+----------+---------+--------+-------------+-------------------------');
    for (const [armId, a] of Object.entries(t3.arms)) {
      lines.push(
        `  ${armId.padEnd(16)} | ${pct(a.evidenceRecall)}  | ${pct(a.mechanicalAccuracy)} | ${String(a.avgInjectedTokens).padStart(6)} | ${String(a.elapsedMs).padStart(11)} | ${a.fourTuple.system_config.offlineMode}`,
      );
    }
  }

  const t4 = report.tracks.T4_Local_Governance_80;
  if (t4) {
    lines.push('\n[Track T4] Local-Governance (Golden 80: 64 pos + 16 negative_abstain)');
    lines.push('  Arm              | Recall@5 | MRR@10  | StaleSup | NegTop1 | AbsRec  | AbsPrec | FalseAbs | P95(ms)');
    lines.push('  -----------------+----------+---------+----------+---------+---------+---------+----------+--------');
    for (const [armId, a] of Object.entries(t4.arms)) {
      const m = a.metrics;
      lines.push(
        `  ${armId.padEnd(16)} | ${pct(m.RecallAt5)}  | ${pct(m.MRRAt10)} | ${pct(m.StaleFactSuppressionRate)}  | ${pct(m.NegationTop1Acc)} | ${pct(m.abstentionRecall)} | ${pct(m.abstentionPrecision)} | ${pct(a.diagnostics.FalseAbstainRate)}  | ${String(m.P95LatencyMs).padStart(7)}`,
      );
    }
  }

  const t6q = report.tracks.T6_Paper_Reconstruct_54;
  if (t6q) {
    lines.push('\n[Track T6-54Q] Paper-Reconstruct Structured Verification (N=54, 6 dims x 9)');
    lines.push('  Arm              | Overall | D1 Reord | D2 Form | D3 Tbl  | D4 MHop | D5 Cite | D6 Abst | AbsPrec');
    lines.push('  -----------------+---------+----------+---------+---------+---------+---------+---------+--------');
    for (const [armId, a] of Object.entries(t6q.arms)) {
      const d = a.byDimension;
      lines.push(
        `  ${armId.padEnd(16)} | ${pct(a.overallPassRate)} | ${pct(d.D1_section_reorder?.passRate)}  | ${pct(d.D2_formula_fidelity?.passRate)} | ${pct(d.D3_table_exact_number?.passRate)} | ${pct(d.D4_cross_section_multihop?.passRate)} | ${pct(d.D5_citation_anchor_provenance?.passRate)} | ${pct(d.D6_abstain_fabrication_or_misattribution?.passRate)} | ${pct(a.abstentionPrecision)}`,
      );
    }
  }

  const t6w = report.tracks.T6_Whole_Paper_ZeroFile_Reconstruct;
  if (t6w) {
    lines.push('\n[Track T6-WholePaper] Zero-File-Read Whole-Paper Reconstruction (36 gold chunks, 51 shuffled w/ ~30% distractor)');
    lines.push('  Arm              | Comp5D  | Cov     | C_micro | FullRec | Tau     | RougeL  | FormNum | F_joint | PtrProv | Contam  | Tokens');
    lines.push('  -----------------+---------+---------+---------+---------+---------+---------+---------+---------+---------+---------+-------');
    for (const [armId, a] of Object.entries(t6w.arms)) {
      const m = a.metrics;
      lines.push(
        `  ${armId.padEnd(16)} | ${pct(a.compositeFiveDim)} | ${pct(m.chunkCoverage)} | ${pct(m.C_micro)} | ${pct(m.fullChunkRecall)} | ${pct(m.orderKendallTau)} | ${pct(m.charRougeL)} | ${pct(m.formulaAndNumberFidelity)} | ${pct(m.F_joint)} | ${pct(m.ptrProvenancePrecision)} | ${pct(m.contaminationRate)} | ${String(a.telemetry?.injectedTokens ?? 0).padStart(6)}`,
      );
    }
  }

  lines.push('\nNote: Cross-track arithmetic averaging is forbidden. mem0_local runs authentic mem0ai + local Qdrant with infer=False (llmFactExtraction=requires_llm_key).');
  return lines.join('\n');
}

function isDirectRun() {
  if (!process.argv[1]) return false;
  return path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
}

if (isDirectRun()) {
  const opts = parseCompetitorCliArgs(process.argv.slice(2));
  if (opts.help) {
    console.log('Usage: node benchmarks/v4/run-v4-competitors.mjs [--tracks=t3,t4,t6] [--arms=bm25,dense,hybrid_rrf,mem0_local,sliding_window,echo_v43] [--embedder=auto|real|deterministic] [--corpus-root=<dir>] [--out=<file>] [--python=<exe>] [--json]');
    process.exit(0);
  }
  runV4CompetitorsBenchmark(opts).then((report) => {
    if (opts.json) {
      process.stdout.write(JSON.stringify(report, null, 2) + '\n');
    } else {
      console.log(formatCompetitorReport(report));
      console.log(`\nReport written to: ${opts.outPath}`);
    }
  }).catch((err) => {
    console.error('[run-v4-competitors] FAILED:', err?.stack || err);
    process.exit(1);
  });
}
