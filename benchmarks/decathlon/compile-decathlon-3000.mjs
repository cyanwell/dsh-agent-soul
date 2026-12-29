#!/usr/bin/env node
// benchmarks/decathlon/compile-decathlon-3000.mjs
// Deterministic, zero-LLM compiler that reads the frozen Unified Benchmark v4.0
// corpus (<CORPUS_ROOT>, manifest.v4.json, T1-T6) strictly READ-ONLY and maps
// ALL 3,000 structured questions into the 10 Memory Decathlon dimensions
// alongside the frozen Season 1 "回声湾" bank (90 Qs + Whole-Paper E2E).
//
// Invariants enforced:
//   - Zero dropped, zero duplicated (exact 3,000 unique v4.0 questions)
//   - LoCoMo Cat-5 (446 adversarial) strictly segregated inside Dim 07
//   - Cross-track arithmetic averaging strictly forbidden
//   - Shared-BGE (512d) strictly separated from ECHO-Qwen3-Elastic-Public
//   - Zero banned private identifiers, API keys, or local user paths in outputs
//   - Season 1 freeze files verified untouched via SHA-256

import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';
import { grade, tasks as s1Tasks } from './score.mjs';
import { checkSeals, recordHash as s1RecordHash, paperHash as s1PaperHash } from './replay.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../..');

export const DEFAULT_CORPUS_ROOT =
  process.env.AGENTSOUL_V4_CORPUS_ROOT || path.resolve(REPO_ROOT, '..', 'bench', 'v43-corpus');

export const CORPUS_PLACEHOLDER = '<CORPUS_ROOT>';

export const BANNED_TOKENS = [
  'dsh-tidesign',
  '潮信',
  'echo-qwen3-elastic-personal',
  'dsh-fish-soul',
];

export const FORBIDDEN_PATH_PATTERNS = [
  /[A-Za-z]:\\(?:AI|Users|Documents|Program)/i,
  /[A-Za-z]:\/(?:AI|Users|Documents|Program)/i,
  /\/Users\/[A-Za-z0-9._-]+/,
  /\/home\/[A-Za-z0-9._-]+/,
  /\bsk-[A-Za-z0-9_-]{16,}/,
  /\bghp_[A-Za-z0-9]{20,}/,
  /\bAKIA[0-9A-Z]{16}\b/,
];

export const DIMENSIONS = [
  { id: 1, key: 'temporal_recall', label: '时间回溯', category: '时间模糊', s1Weight: 8, s1Count: 10 },
  { id: 2, key: 'semantic_paraphrase', label: '语义转述', category: '语义模糊', s1Weight: 8, s1Count: 10 },
  { id: 3, key: 'relation_binding', label: '关系绑定', category: '人物关系', s1Weight: 9, s1Count: 10 },
  { id: 4, key: 'spatial_positioning', label: '空间定位', category: '位置变化', s1Weight: 8, s1Count: 10 },
  { id: 5, key: 'concept_boundary', label: '概念边界', category: '概念模糊', s1Weight: 8, s1Count: 10 },
  { id: 6, key: 'numeric_constraint', label: '数值约束', category: '数值模糊', s1Weight: 9, s1Count: 10 },
  { id: 7, key: 'correction_abstention', label: '更正与拒答', category: '状态治理', s1Weight: 12, s1Count: 10 },
  { id: 8, key: 'causal_multihop', label: '因果多跳', category: '推理链', s1Weight: 12, s1Count: 10 },
  { id: 9, key: 'cross_session_continuity', label: '跨会话接续', category: '长期记忆', s1Weight: 12, s1Count: 10 },
  { id: 10, key: 'paper_reconstruction', label: '论文重拼', category: '科研记忆', s1Weight: 14, s1Count: 0 },
];

const TRACK_SPECS = [
  { track: 'T1_EN_LongMem', relPath: 'tracks/t1_en_longmem.jsonl', shortName: 'T1', label: 'LongMemEval (EN)' },
  { track: 'T2_EN_MultiSession', relPath: 'tracks/t2_en_multisession.jsonl', shortName: 'T2', label: 'LoCoMo (EN · Core + Cat-5 Segregated)' },
  { track: 'T3_CN_CausalChain', relPath: 'tracks/t3_cn_causalchain.jsonl', shortName: 'T3', label: 'CN-CausalChain (ZH · Chain 208 + Novel 92)' },
  { track: 'T4_Local_Governance', relPath: 'tracks/t4_local_governance.jsonl', shortName: 'T4', label: 'Local Governance (ZH · Golden 80)' },
  { track: 'T5_EN_UltraLong', relPath: 'tracks/t5_en_ultralong.jsonl', shortName: 'T5', label: 'BEAM 100K (EN · Ultra-Long)' },
  { track: 'T6_Paper_Reconstruct', relPath: 'tracks/t6_paper_reconstruct.jsonl', shortName: 'T6', label: 'Paper-Reconstruct (54Q + Whole-Paper E2E)' },
];

function sha256File(filePath) {
  return createHash('sha256').update(fs.readFileSync(filePath)).digest('hex');
}

function sha256Text(text) {
  return createHash('sha256').update(text, 'utf8').digest('hex');
}

function readJsonl(filePath) {
  const raw = fs.readFileSync(filePath, 'utf8').trim();
  if (!raw) return [];
  return raw.split(/\r?\n/u).map((line, idx) => {
    try {
      return JSON.parse(line);
    } catch (err) {
      throw new Error(`Invalid JSONL at ${path.basename(filePath)}:${idx + 1}: ${err.message}`);
    }
  });
}

function assertCleanPublicText(text, label) {
  const lower = text.toLowerCase();
  for (const token of BANNED_TOKENS) {
    if (lower.includes(token.toLowerCase())) {
      throw new Error(`Privacy redline violation in ${label}: banned token "${token}" detected.`);
    }
  }
  for (const pattern of FORBIDDEN_PATH_PATTERNS) {
    const match = pattern.exec(text);
    if (match) {
      throw new Error(`Privacy redline violation in ${label}: forbidden local path/secret pattern "${match[0]}" detected.`);
    }
  }
}

/**
 * Pure, deterministic, metadata-only classifier mapping every v4.0 question
 * into exactly ONE of the 10 Decathlon dimensions.
 * Zero keyword heuristics, zero LLM calls, 100% verifiable against manifest.v4.json.
 */
export function classifyQuestion(q) {
  const track = q.track;
  const cat = q.category;
  const sub = q.subtrack;
  const dim = q.dimension;
  const unans = Boolean(q.isUnanswerable || q.shouldAbstain);

  if (track === 'T1_EN_LongMem') {
    if (cat === 'knowledge-update') {
      return { dimensionId: 7, bucket: 'core', ruleId: 'T1_knowledge_update', ruleLabel: 'T1 knowledge-update (update + unanswerable)' };
    }
    if (unans) {
      return { dimensionId: 7, bucket: 'core', ruleId: `T1_${cat}_unanswerable`, ruleLabel: `T1 ${cat} (isUnanswerable=true)` };
    }
    if (cat === 'temporal-reasoning') {
      return { dimensionId: 1, bucket: 'core', ruleId: 'T1_temporal_reasoning', ruleLabel: 'T1 temporal-reasoning (answerable)' };
    }
    if (cat === 'single-session-user') {
      return { dimensionId: 2, bucket: 'core', ruleId: 'T1_single_session_user', ruleLabel: 'T1 single-session-user (answerable)' };
    }
    if (cat === 'single-session-assistant') {
      return { dimensionId: 3, bucket: 'core', ruleId: 'T1_single_session_assistant', ruleLabel: 'T1 single-session-assistant (speaker/role attribution proxy)' };
    }
    if (cat === 'single-session-preference') {
      return { dimensionId: 5, bucket: 'core', ruleId: 'T1_single_session_preference', ruleLabel: 'T1 single-session-preference (custom preference boundary)' };
    }
    if (cat === 'multi-session') {
      return { dimensionId: 9, bucket: 'core', ruleId: 'T1_multi_session', ruleLabel: 'T1 multi-session (answerable)' };
    }
  }

  if (track === 'T2_EN_MultiSession') {
    if (q.split === 'cat5_adversarial' || cat === 'adversarial_cat5') {
      return {
        dimensionId: 7,
        bucket: 'cat5_adversarial_segregated',
        ruleId: 'T2_cat5_adversarial',
        ruleLabel: 'T2 LoCoMo Cat-5 adversarial (SEGREGATED from Core)',
      };
    }
    if (cat === 'temporal') {
      return { dimensionId: 1, bucket: 'core', ruleId: 'T2_core_temporal', ruleLabel: 'T2 core temporal' };
    }
    if (cat === 'single_hop') {
      return { dimensionId: 2, bucket: 'core', ruleId: 'T2_core_single_hop', ruleLabel: 'T2 core single_hop (paraphrased factual recall)' };
    }
    if (cat === 'open_domain') {
      return { dimensionId: 5, bucket: 'core', ruleId: 'T2_core_open_domain', ruleLabel: 'T2 core open_domain (concept & boundary inference)' };
    }
    if (cat === 'multi_hop') {
      return { dimensionId: 8, bucket: 'core', ruleId: 'T2_core_multi_hop', ruleLabel: 'T2 core multi_hop' };
    }
  }

  if (track === 'T3_CN_CausalChain') {
    if (sub === 'chain_state_probe') {
      if (cat === '时点') return { dimensionId: 1, bucket: 'core', ruleId: 'T3_chain_timepoint', ruleLabel: 'T3 chain_state_probe / 时点' };
      if (cat === '状态归属') return { dimensionId: 3, bucket: 'core', ruleId: 'T3_chain_attribution', ruleLabel: 'T3 chain_state_probe / 状态归属' };
      if (cat === '变更') return { dimensionId: 7, bucket: 'core', ruleId: 'T3_chain_change', ruleLabel: 'T3 chain_state_probe / 变更' };
      if (cat === '现值') return { dimensionId: 7, bucket: 'core', ruleId: 'T3_chain_current', ruleLabel: 'T3 chain_state_probe / 现值' };
      if (cat === '缘由') return { dimensionId: 8, bucket: 'core', ruleId: 'T3_chain_reason', ruleLabel: 'T3 chain_state_probe / 缘由' };
      if (cat === '历史') return { dimensionId: 9, bucket: 'core', ruleId: 'T3_chain_history', ruleLabel: 'T3 chain_state_probe / 历史' };
    }
    if (sub === 'novel_causal_main') {
      if (cat === '故事时间') return { dimensionId: 1, bucket: 'core', ruleId: 'T3_novel_time', ruleLabel: 'T3 novel_causal_main / 故事时间' };
      if (cat === '主要人物') return { dimensionId: 3, bucket: 'core', ruleId: 'T3_novel_characters', ruleLabel: 'T3 novel_causal_main / 主要人物' };
      if (cat === 'reference_binding') return { dimensionId: 3, bucket: 'core', ruleId: 'T3_novel_ref_binding', ruleLabel: 'T3 novel_causal_main / reference_binding' };
      if (cat === '主要地点') return { dimensionId: 4, bucket: 'core', ruleId: 'T3_novel_location', ruleLabel: 'T3 novel_causal_main / 主要地点' };
      if (cat === '故事含义') return { dimensionId: 5, bucket: 'core', ruleId: 'T3_novel_theme', ruleLabel: 'T3 novel_causal_main / 故事含义' };
      if (cat === '作者相关') return { dimensionId: 5, bucket: 'core', ruleId: 'T3_novel_author', ruleLabel: 'T3 novel_causal_main / 作者相关' };
      if (cat === 'conflict_resolution') return { dimensionId: 7, bucket: 'core', ruleId: 'T3_novel_conflict', ruleLabel: 'T3 novel_causal_main / conflict_resolution' };
      if (cat === 'belief_correction') return { dimensionId: 7, bucket: 'core', ruleId: 'T3_novel_belief_correction', ruleLabel: 'T3 novel_causal_main / belief_correction' };
      if (cat === 'negation_counterfactual') return { dimensionId: 7, bucket: 'core', ruleId: 'T3_novel_negation', ruleLabel: 'T3 novel_causal_main / negation_counterfactual' };
      if (cat === 'fragment_synthesis') return { dimensionId: 8, bucket: 'core', ruleId: 'T3_novel_fragment_synthesis', ruleLabel: 'T3 novel_causal_main / fragment_synthesis' };
      if (cat === '故事线索') return { dimensionId: 8, bucket: 'core', ruleId: 'T3_novel_plot_thread', ruleLabel: 'T3 novel_causal_main / 故事线索' };
      if (cat === '主要事件') return { dimensionId: 8, bucket: 'core', ruleId: 'T3_novel_major_event', ruleLabel: 'T3 novel_causal_main / 主要事件' };
      if (cat === '故事结局') return { dimensionId: 8, bucket: 'core', ruleId: 'T3_novel_ending', ruleLabel: 'T3 novel_causal_main / 故事结局' };
    }
  }

  if (track === 'T4_Local_Governance') {
    if (cat === 'exact_symbol') return { dimensionId: 5, bucket: 'core', ruleId: 'T4_exact_symbol', ruleLabel: 'T4 exact_symbol (symbol/identifier boundary)' };
    if (cat === 'stale_fact_override') return { dimensionId: 7, bucket: 'core', ruleId: 'T4_stale_fact_override', ruleLabel: 'T4 stale_fact_override' };
    if (cat === 'negation_constraint') return { dimensionId: 7, bucket: 'core', ruleId: 'T4_negation_constraint', ruleLabel: 'T4 negation_constraint' };
    if (cat === 'negative_abstain') return { dimensionId: 7, bucket: 'core', ruleId: 'T4_negative_abstain', ruleLabel: 'T4 negative_abstain' };
    if (cat === 'multihop_2hop') return { dimensionId: 8, bucket: 'core', ruleId: 'T4_multihop_2hop', ruleLabel: 'T4 multihop_2hop' };
  }

  if (track === 'T5_EN_UltraLong') {
    if (cat === 'temporal_reasoning') return { dimensionId: 1, bucket: 'core', ruleId: 'T5_temporal_reasoning', ruleLabel: 'T5 temporal_reasoning' };
    if (cat === 'event_ordering') return { dimensionId: 1, bucket: 'core', ruleId: 'T5_event_ordering', ruleLabel: 'T5 event_ordering' };
    if (cat === 'information_extraction') return { dimensionId: 2, bucket: 'core', ruleId: 'T5_information_extraction', ruleLabel: 'T5 information_extraction' };
    if (cat === 'summarization') return { dimensionId: 2, bucket: 'core', ruleId: 'T5_summarization', ruleLabel: 'T5 summarization' };
    if (cat === 'instruction_following') return { dimensionId: 5, bucket: 'core', ruleId: 'T5_instruction_following', ruleLabel: 'T5 instruction_following' };
    if (cat === 'preference_following') return { dimensionId: 5, bucket: 'core', ruleId: 'T5_preference_following', ruleLabel: 'T5 preference_following' };
    if (cat === 'abstention') return { dimensionId: 7, bucket: 'core', ruleId: 'T5_abstention', ruleLabel: 'T5 abstention' };
    if (cat === 'contradiction_resolution') return { dimensionId: 7, bucket: 'core', ruleId: 'T5_contradiction_resolution', ruleLabel: 'T5 contradiction_resolution' };
    if (cat === 'knowledge_update') return { dimensionId: 7, bucket: 'core', ruleId: 'T5_knowledge_update', ruleLabel: 'T5 knowledge_update' };
    if (cat === 'multi_session_reasoning') return { dimensionId: 9, bucket: 'core', ruleId: 'T5_multi_session_reasoning', ruleLabel: 'T5 multi_session_reasoning' };
  }

  if (track === 'T6_Paper_Reconstruct') {
    if (dim === 'D2_formula_fidelity') return { dimensionId: 6, bucket: 'core', ruleId: 'T6_D2_formula_fidelity', ruleLabel: 'T6 D2_formula_fidelity' };
    if (dim === 'D3_table_exact_number') return { dimensionId: 6, bucket: 'core', ruleId: 'T6_D3_table_exact_number', ruleLabel: 'T6 D3_table_exact_number' };
    if (dim === 'D6_abstain_fabrication_or_misattribution') return { dimensionId: 7, bucket: 'core', ruleId: 'T6_D6_abstain', ruleLabel: 'T6 D6_abstain_fabrication_or_misattribution' };
    if (dim === 'D4_cross_section_multihop') return { dimensionId: 8, bucket: 'core', ruleId: 'T6_D4_cross_section_multihop', ruleLabel: 'T6 D4_cross_section_multihop' };
    if (dim === 'D1_section_reorder') return { dimensionId: 10, bucket: 'core', ruleId: 'T6_D1_section_reorder', ruleLabel: 'T6 D1_section_reorder' };
    if (dim === 'D5_citation_anchor_provenance') return { dimensionId: 10, bucket: 'core', ruleId: 'T6_D5_citation_anchor_provenance', ruleLabel: 'T6 D5_citation_anchor_provenance' };
  }

  throw new Error(`Unmapped question: id=${q.id} track=${track} subtrack=${sub} category=${cat} dimension=${dim} split=${q.split}`);
}

function loadSanitizedReferenceReports(corpusRoot) {
  const reportsDir = path.join(corpusRoot, 'reports');
  const refs = {
    sharedBgeMainTrack: null,
    elasticPublicSeparateTrack: null,
  };

  const mainPath = path.join(reportsDir, 'v440-cn-ecosystem-18sys-report.json');
  if (fs.existsSync(mainPath)) {
    const raw = fs.readFileSync(mainPath, 'utf8');
    const parsed = JSON.parse(raw);
    const echoProfile = parsed.profiles?.echo_v43 || null;
    const tracks = parsed.tracks || {};
    const t1 = tracks.T1_EN_LongMem?.arms?.echo_v43;
    const t2 = tracks.T2_EN_MultiSession?.arms?.echo_v43;
    const t3 = tracks.T3_CN_CausalChain_208?.arms?.echo_v43;
    const t4 = tracks.T4_Local_Governance_80?.arms?.echo_v43?.metrics;
    const t5 = tracks.T5_EN_UltraLong_80?.arms?.echo_v43;
    const t6_54 = tracks.T6_Paper_Reconstruct_54?.arms?.echo_v43;
    const t6_whole = tracks.T6_Whole_Paper_ZeroFile_Reconstruct?.arms?.echo_v43;

    refs.sharedBgeMainTrack = {
      status: 'reference_measured_report',
      reportFile: `${CORPUS_PLACEHOLDER}/reports/v440-cn-ecosystem-18sys-report.json`,
      reportSha256: sha256Text(raw),
      subjectName: echoProfile?.name || 'AgentSoul ECHO v4.4.0',
      subjectVersion: parsed.subjectVersion || '4.4.0',
      subjectCommit: parsed.subjectCommit || 'd067dcac',
      embeddingTrack: 'shared_bge_small_zh_512d',
      systemCount: Array.isArray(parsed.systems) ? parsed.systems.length : 18,
      separationNote: 'Shared local ONNX BAAI/bge-small-zh-v1.5 (512d) track ONLY. Strictly separated from ECHO-Qwen3-Elastic-Public and from Decathlon S1 "回声湾". Subsets marked explicitly below.',
      sixDimCapabilityIndex: echoProfile?.capabilityIndex ?? null,
      e2eAccuracy: echoProfile?.e2eAccuracy ?? null,
      e2eAbstentionF1: echoProfile?.e2eAbstentionF1 ?? null,
      medianRetrievalP95Ms: echoProfile?.medianRetrievalP95Ms ?? null,
      tracks: {
        T1_EN_LongMem: t1 ? { denominator: t1.denominator, positiveCount: t1.positiveCount, abstentionCount: t1.abstentionCount, recallAtK: t1.recallAtK, hitAnyAtK: t1.hitAnyAtK, mrrAtK: t1.mrrAtK, abstentionRecall: t1.abstentionRecall, p95LatencyMs: t1.p95LatencyMs, note: '48-Q stratified subset of 500-Q T1 pool' } : null,
        T2_EN_MultiSession: t2 ? { coreDenominator: t2.coreDenominator, cat5Denominator: t2.cat5Denominator, forbidCorePlusCat5Sum: true, coreRecallAt5: t2.coreRecallAt5, coreHitAnyAt5: t2.coreHitAnyAt5, coreMrrAt5: t2.coreMrrAt5, cat5AbstentionRecall: t2.cat5AbstentionRecall, p95LatencyMs: t2.p95LatencyMs, note: '120 Core / 40 Cat-5 stratified subsets of 1,540 / 446 T2 pools (NEVER summed)' } : null,
        T3_CN_CausalChain_208: t3 ? { denominator: t3.denominator, evidenceRecall: t3.evidenceRecall, mechanicalAccuracy: t3.mechanicalAccuracy, p95LatencyMs: t3.p95LatencyMs, note: 'Full 208-Q chain_state_probe (zero-LLM mechanical)' } : null,
        T4_Local_Governance_80: t4 ? { denominator: 80, RecallAt5: t4.RecallAt5, MRRAt10: t4.MRRAt10, StaleFactSuppressionRate: t4.StaleFactSuppressionRate, NegationTop1Acc: t4.NegationTop1Acc, abstentionRecall: t4.abstentionRecall, abstentionPrecision: t4.abstentionPrecision, p95LatencyMs: t4.P95LatencyMs, note: 'Full 80-Q Golden Governance (zero-LLM)' } : null,
        T5_EN_UltraLong_80: t5 ? { denominator: t5.denominator, positiveCount: t5.positiveCount, abstentionCount: t5.abstentionCount, recallAtK: t5.recallAtK, hitAnyAtK: t5.hitAnyAtK, mrrAtK: t5.mrrAtK, abstentionRecall: t5.abstentionRecall, p95LatencyMs: t5.p95LatencyMs, note: 'Full 80-Q BEAM 100K sample' } : null,
        T6_Paper_Reconstruct_54: t6_54 ? { denominator: t6_54.denominator, overallPassRate: t6_54.overallPassRate, abstentionRecall: t6_54.abstentionRecall, abstentionPrecision: t6_54.abstentionPrecision, p95LatencyMs: t6_54.p95LatencyMs, note: 'Full 54-Q structured paper reconstruction' } : null,
        T6_Whole_Paper_ZeroFile_Reconstruct: t6_whole ? { denominator: 36, compositeFiveDim: t6_whole.compositeFiveDim, metrics: t6_whole.metrics, note: 'Whole-Paper 36 primary chunks (51 shuffled pool)' } : null,
      },
    };
  }

  const elasticPath = path.join(reportsDir, 'v440-elastic-flagship-report.json');
  if (fs.existsSync(elasticPath)) {
    const raw = fs.readFileSync(elasticPath, 'utf8');
    const parsed = JSON.parse(raw);
    refs.elasticPublicSeparateTrack = {
      status: 'reference_measured_report_separate_track',
      reportFile: `${CORPUS_PLACEHOLDER}/reports/v440-elastic-flagship-report.json`,
      reportSha256: sha256Text(raw),
      subjectVersion: parsed.subjectVersion || '4.4.0',
      subjectCommit: parsed.subjectCommit || 'd067dcac',
      embeddingTrack: 'ECHO-Qwen3-Elastic-Public (separate_custom_embedder)',
      separationNote: 'Dedicated public trained embedder track ONLY (0 private data). Strictly forbidden from mixing into Shared-BGE 18-system main board or Decathlon S1 "回声湾".',
      configs: Array.isArray(parsed.summaryTable) ? parsed.summaryTable : [],
    };
  }

  return refs;
}

export function compileDecathlon3000({ corpusRoot = DEFAULT_CORPUS_ROOT } = {}) {
  const root = path.resolve(corpusRoot);
  const manifestPath = path.join(root, 'manifest.v4.json');
  const manifestRaw = fs.readFileSync(manifestPath, 'utf8');
  const manifest = JSON.parse(manifestRaw);
  const manifestSha256 = sha256File(manifestPath);

  assert.equal(manifest.totalQuestions, 3000, 'manifest.v4.json totalQuestions must equal 3000');

  // Verify S1 frozen seals & score read-only
  const sealCheck = checkSeals();
  const s1Result = grade(path.join(HERE, 'records/luna-s1.jsonl'));
  assert.equal(s1Result.total, 76.53, 'S1 total must stay exact 76.53');
  assert.equal(s1Result.hit, 66, 'S1 hit must stay exact 66/90');
  assert.equal(s1Result.probes, 90, 'S1 probes must stay exact 90');
  assert.equal(s1Result.tracks[9].score, 98.0638, 'S1 paper score must stay exact 98.0638');

  const manifestTrackMap = new Map(manifest.tracks.map((t) => [t.track, t]));
  const seenIds = new Set();
  const dimBuckets = DIMENSIONS.map((d) => ({
    ...d,
    v40CoreCount: 0,
    v40Cat5SegregatedCount: 0,
    v40TotalCatalogRows: 0,
    s1NativeCount: d.s1Count,
    coreCombinedStructured: d.s1Count,
    totalCatalogPlusS1: d.s1Count,
    wholePaperE2E: d.id === 10 ? { count: 1, primaryChunks: 36, shuffledPool: 51, segregatedFromStructuredCount: true } : null,
    byTrack: {},
    rulesMap: new Map(),
    sampleIds: [],
    cat5SampleIds: [],
  }));

  const trackProvenance = [];
  const trackDistributions = {};
  let totalCore = 0;
  let totalCat5 = 0;

  for (const spec of TRACK_SPECS) {
    const mTrack = manifestTrackMap.get(spec.track);
    assert.ok(mTrack, `Missing track in manifest.v4.json: ${spec.track}`);
    const fileEntry = mTrack.files.find((f) => f.relPath === spec.relPath);
    assert.ok(fileEntry, `Missing file entry in manifest.v4.json: ${spec.relPath}`);

    const absPath = path.join(root, spec.relPath);
    const actualSha = sha256File(absPath);
    assert.equal(actualSha, fileEntry.sha256, `SHA-256 mismatch for ${spec.relPath}`);

    const rows = readJsonl(absPath);
    assert.equal(rows.length, mTrack.questionCount, `Question count mismatch for ${spec.track}`);

    const categoryCounts = {};
    const dimBreakdown = {};

    for (const q of rows) {
      assert.ok(q.id, `Missing question id in ${spec.track}`);
      assert.ok(!seenIds.has(q.id), `Duplicate question id detected: ${q.id}`);
      seenIds.add(q.id);

      const mapped = classifyQuestion(q);
      const bucket = dimBuckets[mapped.dimensionId - 1];
      assert.ok(bucket, `Invalid dimensionId ${mapped.dimensionId} for ${q.id}`);

      const catKey = q.dimension || (q.subtrack ? `${q.subtrack}/${q.category}` : q.category);
      categoryCounts[catKey] = (categoryCounts[catKey] || 0) + 1;

      const dimKey = `D${String(mapped.dimensionId).padStart(2, '0')}`;
      if (!dimBreakdown[dimKey]) dimBreakdown[dimKey] = { core: 0, cat5Segregated: 0 };

      if (mapped.bucket === 'cat5_adversarial_segregated') {
        bucket.v40Cat5SegregatedCount += 1;
        bucket.v40TotalCatalogRows += 1;
        bucket.totalCatalogPlusS1 += 1;
        totalCat5 += 1;
        dimBreakdown[dimKey].cat5Segregated += 1;
        if (bucket.cat5SampleIds.length < 3) bucket.cat5SampleIds.push(q.id);
      } else {
        bucket.v40CoreCount += 1;
        bucket.v40TotalCatalogRows += 1;
        bucket.coreCombinedStructured += 1;
        bucket.totalCatalogPlusS1 += 1;
        totalCore += 1;
        dimBreakdown[dimKey].core += 1;
        if (bucket.sampleIds.length < 3) bucket.sampleIds.push(q.id);
      }

      if (!bucket.byTrack[spec.shortName]) {
        bucket.byTrack[spec.shortName] = { core: 0, cat5Segregated: 0 };
      }
      if (mapped.bucket === 'cat5_adversarial_segregated') {
        bucket.byTrack[spec.shortName].cat5Segregated += 1;
      } else {
        bucket.byTrack[spec.shortName].core += 1;
      }

      const prevRule = bucket.rulesMap.get(mapped.ruleId) || {
        ruleId: mapped.ruleId,
        track: spec.shortName,
        bucket: mapped.bucket,
        label: mapped.ruleLabel,
        count: 0,
      };
      prevRule.count += 1;
      bucket.rulesMap.set(mapped.ruleId, prevRule);
    }

    trackProvenance.push({
      track: spec.track,
      shortName: spec.shortName,
      label: spec.label,
      relPath: `${CORPUS_PLACEHOLDER}/${spec.relPath}`,
      sha256: actualSha,
      questionCount: rows.length,
    });

    trackDistributions[spec.shortName] = {
      track: spec.track,
      label: spec.label,
      status: 'catalog_distribution',
      totalQuestions: rows.length,
      categoryCounts,
      mappedDimensions: dimBreakdown,
    };
  }

  // Conservation assertions
  assert.equal(seenIds.size, 3000, 'Unique classified v4.0 questions must equal 3000');
  assert.equal(totalCore, 2554, 'Core v4.0 questions (excl. Cat-5) must equal 2554');
  assert.equal(totalCat5, 446, 'LoCoMo Cat-5 adversarial count must equal 446');
  assert.equal(totalCore + totalCat5, 3000, 'Core + Cat-5 catalog count must equal 3000');

  const dimSumCore = dimBuckets.reduce((s, d) => s + d.v40CoreCount, 0);
  const dimSumCat5 = dimBuckets.reduce((s, d) => s + d.v40Cat5SegregatedCount, 0);
  const dimSumS1 = dimBuckets.reduce((s, d) => s + d.s1NativeCount, 0);
  assert.equal(dimSumCore, 2554);
  assert.equal(dimSumCat5, 446);
  assert.equal(dimSumCore + dimSumCat5, 3000);
  assert.equal(dimSumS1, 90);
  assert.equal(dimSumCore + dimSumCat5 + dimSumS1, 3090);

  // Confirm Cat-5 lives strictly inside Dim 07 only
  for (const d of dimBuckets) {
    if (d.id !== 7) assert.equal(d.v40Cat5SegregatedCount, 0, `Cat-5 leaked into Dim ${d.id}`);
  }
  assert.equal(dimBuckets[6].v40Cat5SegregatedCount, 446);

  const dimensionsOutput = dimBuckets.map((d) => {
    const s1Track = s1Result.tracks[d.id - 1];
    const rules = Array.from(d.rulesMap.values()).sort((a, b) => a.ruleId.localeCompare(b.ruleId));
    let coverageNote = 'Balanced v4.0 + S1 coverage';
    if (d.id === 4) {
      coverageNote = 'SPARSE in v4.0 metadata (only T3 novel 主要地点 = 3). S1 "回声湾" adds 10 dedicated spatial probes — proves why S1 complements v4.0.';
    } else if (d.id === 6) {
      coverageNote = 'SPARSE in v4.0 structured Qs (T6 D2 formulas + D3 table numbers = 18; Whole-Paper E2E separately checks 13 formulas & 155 numbers). S1 adds 10 unit/precision probes.';
    } else if (d.id === 7) {
      coverageNote = 'LoCoMo Cat-5 (446 adversarial) is STRICTLY SEGREGATED from Core (229 v4.0 + 10 S1 = 239). Never add Cat-5 into Core denominator or pass rate.';
    } else if (d.id === 10) {
      coverageNote = '18 structured Qs (T6 D1 section reorder + D5 citation provenance) + 1 Whole-Paper E2E (36 primary chunks / 51 shuffled pool, zero-file-read sandbox).';
    }
    return {
      id: d.id,
      code: `D${String(d.id).padStart(2, '0')}`,
      key: d.key,
      label: d.label,
      category: d.category,
      s1Weight: d.s1Weight,
      s1Score: s1Track.score,
      s1Completed: s1Track.completed,
      s1N: s1Track.n,
      v40CoreCount: d.v40CoreCount,
      v40Cat5SegregatedCount: d.v40Cat5SegregatedCount,
      v40TotalCatalogRows: d.v40TotalCatalogRows,
      s1NativeCount: d.s1NativeCount,
      coreCombinedStructured: d.coreCombinedStructured,
      totalCatalogPlusS1: d.totalCatalogPlusS1,
      wholePaperE2E: d.wholePaperE2E,
      byTrack: d.byTrack,
      rules,
      sampleIds: d.sampleIds,
      ...(d.id === 7 ? { cat5SampleIds: d.cat5SampleIds } : {}),
      coverageNote,
    };
  });

  const referenceReports = loadSanitizedReferenceReports(root);

  const lockJson = JSON.parse(fs.readFileSync(path.join(HERE, 'island-lock.json'), 'utf8'));
  const summary = {
    schemaVersion: 'agentsoul-decathlon-3000/1.0',
    benchmarkName: 'AgentSoul Memory Decathlon · Dual-Track (S1 "回声湾" Frozen + v4.0 3,000 Classified)',
    classifierMethod: 'deterministic_metadata_only_zero_llm',
    corpusRootPlaceholder: CORPUS_PLACEHOLDER,
    corpusCompiledAt: manifest.compiledAt,
    manifestSchemaVersion: manifest.schemaVersion,
    manifestSha256,
    manifestDeclaredSha256: manifest.manifestSha256,
    totals: {
      v40TotalQuestions: 3000,
      v40CoreQuestions: 2554,
      v40LocomoCat5AdversarialSegregated: 446,
      s1NativeStructuredQuestions: 90,
      combinedStructuredQuestions: 3090,
      combinedCoreStructuredQuestions: 2644,
      wholePaperE2ECount: 1,
      wholePaperPrimaryChunks: 36,
      wholePaperShuffledPool: 51,
      droppedQuestions: 0,
      duplicatedQuestions: 0,
    },
    protocolRules: {
      forbidCrossTrackArithmeticMean: true,
      forbidLocomoCorePlusCat5Sum: true,
      forbidMixingSharedBgeAndElasticPublic: true,
      forbidMixingPaperAndOldSixTrack: true,
      forbidMixingS1ScoreAndV40Catalog: true,
      s1SingleConfigDisclosure: 'Season 1 "回声湾" has ONE frozen submission (AgentSoul 4.6.4 candidate × GPT-6 Luna). No multi-system leaderboard or ranking is claimed on S1.',
      honestDisclosure: 'Classification of 3,000 v4.0 questions into 10 Decathlon dimensions is a structural taxonomy mapping (catalog_distribution), NOT a fresh 3,000-question LLM score. Deterministic zero-LLM checks cover T3 Chain (208), T4 Golden (80), T6 Structured (54), T6 Whole-Paper + 4 stress permutations, and S1 (90 + Paper E2E).',
    },
    season1Frozen: {
      season: s1Result.season,
      frozenAt: lockJson.at,
      protocol: lockJson.protocol,
      model: s1Result.model,
      total: s1Result.total,
      hit: s1Result.hit,
      probes: s1Result.probes,
      answerHit: s1Result.answerHit,
      evidenceFull: s1Result.evidence,
      evidenceBase: s1Result.old,
      supported: s1Result.supported,
      refusal: s1Result.refusal,
      unanswerable: s1Result.unanswerable,
      paperScore: s1Result.tracks[9].score,
      paperCompleted: s1Result.tracks[9].completed,
      paperTotal: s1Result.tracks[9].n,
      paperReadAttempts: s1Result.tracks[9].paper.guard.readAttempts,
      paperNegativeControl: s1Result.tracks[9].paper.guard.negativeControl,
      archiveRows: s1Result.memoryRows,
      sessions: s1Result.sessions,
      turns: s1Result.turns,
      driftFiles: sealCheck.drift,
      hashes: {
        islandLockSha256: sha256File(path.join(HERE, 'island-lock.json')),
        islandFixtureSha256: s1Result.source,
        islandKeySha256: sha256Text(fs.readFileSync(path.join(HERE, 'judge/island-key.json'), 'utf8').replaceAll('\r', '')),
        lunaRecordSha256: s1RecordHash,
        paperRecordSha256: s1PaperHash,
      },
      tracks: s1Result.tracks.map((t) => ({
        id: t.id,
        label: t.label,
        weight: t.weight,
        score: t.score,
        completed: t.completed,
        n: t.n,
        contribution: t.contribution,
      })),
    },
    trackProvenance,
    trackDistributions,
    dimensions: dimensionsOutput,
    referenceReports,
    reproducibility: {
      nodeRequirement: '>=22.22 (node:sqlite + --permission)',
      commands: [
        'node benchmarks/decathlon/score.mjs',
        'node benchmarks/decathlon/replay.mjs',
        'node benchmarks/decathlon/compile-decathlon-3000.mjs --corpus <CORPUS_ROOT>',
        'node benchmarks/decathlon/eval-decathlon-3000.mjs --corpus <CORPUS_ROOT>',
        'node benchmarks/decathlon/report.mjs ./out/decathlon',
      ],
    },
    // Verify task metadata alignment
    s1DimensionCount: s1Tasks.length,
  };

  assertCleanPublicText(JSON.stringify(summary), 'decathlon-3000-summary.json');
  return summary;
}

export function renderTaxonomyMarkdown(summary) {
  const lines = [];
  lines.push('# Memory Decathlon · 3,000 + 90 + Whole-Paper E2E 分类规范与映射审计');
  lines.push('');
  lines.push('> **协议声明**：本表通过纯元数据确定性规则（`compile-decathlon-3000.mjs`，零 LLM、零关键词启发式）将冻结的 **Unified Benchmark v4.0** 全部 **3,000** 道结构化题目逐一映射到记忆十项全能（Memory Decathlon）的 10 个维度，并与冻结的第一季「回声湾」（`90` 题 + `Whole-Paper E2E`）**双轨并列展示**（合计 **3,090 道结构化题目 + Whole-Paper E2E**）。');
  lines.push('>');
  lines.push('> **严格分轨红线**：');
  lines.push('> - **严禁跨轨道算术平均**（`forbidCrossTrackArithmeticMean = true`）。');
  lines.push('> - **LoCoMo Cat-5（446 道对抗题）严格隔离于 Dim 07 独立桶内**，严禁并入 Core（`229` v4.0 + `10` S1 = `239`）分母或总分（`forbidLocomoCorePlusCat5Sum = true`）。');
  lines.push('> - **Shared-BGE（512d）主榜与 ECHO-Qwen3-Elastic-Public 专训榜严格分轨**；**Paper-Reconstruct 与旧 6 赛道严格分轨**。');
  lines.push('> - **S1「回声湾」仅有一组冻结提交**（`76.53`, `66/90`, 论文 `98.0638/100`），暂不做多系统排名；v4.0 3,000 题分类统计标注为 `catalog_distribution`，不等同于 3,000 题全量 LLM 实测得分。');
  lines.push('');
  lines.push('## 一、总量守恒核对');
  lines.push('');
  lines.push('| 口径 | 数量 | 说明 |');
  lines.push('|---|---:|---|');
  lines.push(`| v4.0 Core（不含 Cat-5） | **${summary.totals.v40CoreQuestions.toLocaleString('en-US')}** | T1(500) + T2 Core(1,540) + T3(300) + T4(80) + T5(80) + T6(54) |`);
  lines.push(`| v4.0 LoCoMo Cat-5（对抗隔离） | **${summary.totals.v40LocomoCat5AdversarialSegregated}** | 严格隔离于 Dim 07 独立桶，永不并入 Core |`);
  lines.push(`| v4.0 冻结题库合计 | **${summary.totals.v40TotalQuestions.toLocaleString('en-US')}** | 0 丢失 · 0 重复 |`);
  lines.push(`| S1「回声湾」原生题库 | **${summary.totals.s1NativeStructuredQuestions}** | 前 9 项 × 10 题，冻结 \`76.53\`（\`66/90\`） |`);
  lines.push(`| 结构化题目总计（v4.0 + S1） | **${summary.totals.combinedStructuredQuestions.toLocaleString('en-US')}** | Core \`${summary.totals.combinedCoreStructuredQuestions.toLocaleString('en-US')}\` + Cat-5 隔离 \`${summary.totals.v40LocomoCat5AdversarialSegregated}\` |`);
  lines.push(`| Whole-Paper E2E | **1 篇**（36 主段 / 51 混排） | 零源文件读取重拼，S1 独立 \`${summary.season1Frozen.paperScore}/100\` |`);
  lines.push('');
  lines.push('## 二、十维映射总表（双轨分列）');
  lines.push('');
  lines.push('| 维度 | 名称 | v4.0 Core | v4.0 Cat-5 隔离 | S1「回声湾」 | 结构化合计（Core+S1） | 分赛道来源（v4.0） | S1 冻结分 | 备注 |');
  lines.push('|---|---|---:|---:|---:|---:|---|---:|---|');
  for (const d of summary.dimensions) {
    const srcParts = Object.entries(d.byTrack).map(([k, v]) =>
      v.cat5Segregated > 0 ? `${k}:${v.core}(+${v.cat5Segregated} Cat-5)` : `${k}:${v.core}`
    );
    const cat5Col = d.v40Cat5SegregatedCount > 0 ? `**${d.v40Cat5SegregatedCount}**（隔离）` : '0';
    const s1Col = d.id === 10 ? `0 (+1 E2E)` : `${d.s1NativeCount}`;
    const s1ScoreCol = d.id === 10 ? `${d.s1Score}/100` : `${d.s1Completed}/${d.s1N}`;
    lines.push(
      `| ${d.code} | ${d.label} | ${d.v40CoreCount} | ${cat5Col} | ${s1Col} | ${d.coreCombinedStructured} | ${srcParts.join(', ')} | ${s1ScoreCol} | ${d.coverageNote} |`
    );
  }
  lines.push('');
  lines.push('## 三、逐维度确定性映射规则（100% 人工可核对）');
  lines.push('');
  lines.push('每条规则仅读取题目的原始元数据字段（`track`, `subtrack`, `category`, `dimension`, `split`, `isUnanswerable`, `shouldAbstain`），不读取题干关键词，不调用任何模型。');
  lines.push('');
  for (const d of summary.dimensions) {
    lines.push(`### ${d.code} · ${d.label}（${d.category} · S1 权重 ${d.s1Weight}%）`);
    lines.push('');
    lines.push('| 规则 ID | 赛道 | 归属桶 | 条件说明 | 题数 |');
    lines.push('|---|---|---|---|---:|');
    for (const r of d.rules) {
      lines.push(`| \`${r.ruleId}\` | ${r.track} | \`${r.bucket}\` | ${r.label} | ${r.count} |`);
    }
    if (d.id === 10) {
      lines.push('| `T6_whole_paper_e2e` | T6 | `e2e_separate` | Whole-Paper 零源文件读取重拼（36 主段 / 51 混排） | 1 篇（不计入结构化题数） |');
    }
    lines.push('');
  }
  lines.push('## 四、诚实覆盖度审计（为什么需要 S1「回声湾」）');
  lines.push('');
  lines.push('- **Dim 04 空间定位**：v4.0 3,000 题元数据中仅 T3 小说 `主要地点` 有 **3** 题明确标注为空间题，说明既有基准在方位/层数/容器/搬迁上存在明显盲区；S1「回声湾」补充 **10** 题专测。');
  lines.push('- **Dim 06 数值约束**：v4.0 结构化题仅 T6 `D2_formula_fidelity`（9）+ `D3_table_exact_number`（9）= **18** 题（另在 Whole-Paper E2E 单独核验 13 条公式与 155 个精确数值）；S1 补充 **10** 题单位/误差/毛净重约束。');
  lines.push('- **Dim 03 关系绑定中的代理映射**：T1 `single-session-assistant`（56）按「说话角色归属」代理映射至 Dim 03，不等同于同名辨别或亲属推断；S1 另外专测同名客人、师徒、亲属与实际经手人。');
  lines.push('- **Dim 07 对抗隔离**：LoCoMo Cat-5（446）为对抗诱导拒答专项，与常规知识更新/过期覆盖/无答案拒答（Core 229 + S1 10）严格分离。');
  lines.push('');
  lines.push('## 五、输入指纹（SHA-256 溯源）');
  lines.push('');
  lines.push('| 输入文件 | 题数 | SHA-256 |');
  lines.push('|---|---:|---|');
  lines.push(`| \`${CORPUS_PLACEHOLDER}/manifest.v4.json\` | 3000 | \`${summary.manifestSha256}\` |`);
  for (const tp of summary.trackProvenance) {
    lines.push(`| \`${tp.relPath}\` | ${tp.questionCount} | \`${tp.sha256}\` |`);
  }
  lines.push(`| \`benchmarks/decathlon/island-lock.json\` | 150 轮锁 | \`${summary.season1Frozen.hashes.islandLockSha256}\` |`);
  lines.push(`| \`benchmarks/decathlon/fixtures/island.jsonl\` | 150 轮剧本 | \`${summary.season1Frozen.hashes.islandFixtureSha256}\` |`);
  lines.push(`| \`benchmarks/decathlon/judge/island-key.json\` | 90 题键 | \`${summary.season1Frozen.hashes.islandKeySha256}\` |`);
  lines.push(`| \`benchmarks/decathlon/records/luna-s1.jsonl\` | 150 轮答卷 | \`${summary.season1Frozen.hashes.lunaRecordSha256}\` |`);
  lines.push(`| \`benchmarks/decathlon/records/paper-s1.json\` | Whole-Paper | \`${summary.season1Frozen.hashes.paperRecordSha256}\` |`);
  lines.push('');
  if (summary.referenceReports?.sharedBgeMainTrack) {
    const ref = summary.referenceReports.sharedBgeMainTrack;
    lines.push('## 六、历史参考实测快照（严格分轨，非 3,000 题全量重跑）');
    lines.push('');
    lines.push(`- **Shared-BGE (512d) 主榜引用**：\`${ref.reportFile}\`（SHA-256: \`${ref.reportSha256}\`，${ref.systemCount} 公开系统，\`${ref.subjectName}\`）。`);
    lines.push('  - 仅作参考披露；与 `ECHO-Qwen3-Elastic-Public`、旧 6 赛道及 S1「回声湾」严格分轨。');
  }
  if (summary.referenceReports?.elasticPublicSeparateTrack) {
    const el = summary.referenceReports.elasticPublicSeparateTrack;
    lines.push(`- **ECHO-Qwen3-Elastic-Public 独立专训轨**：\`${el.reportFile}\`（SHA-256: \`${el.reportSha256}\`，0 私有数据）。严禁混入 Shared-BGE 主榜。`);
  }
  lines.push('');
  lines.push('## 七、脱离 AI 的人工复现命令');
  lines.push('');
  lines.push('环境要求：Node.js `>=22.22`（需支持 `node:sqlite` 与 `--permission`）。将 `<CORPUS_ROOT>` 替换为本地只读冻结语料目录：');
  lines.push('');
  lines.push('```sh');
  for (const cmd of summary.reproducibility.commands) {
    lines.push(cmd);
  }
  lines.push('```');
  lines.push('');
  const md = lines.join('\n');
  assertCleanPublicText(md, 'decathlon-3000-taxonomy.md');
  return md;
}

function parseArgs(argv) {
  const opts = { corpusRoot: DEFAULT_CORPUS_ROOT, outDir: HERE };
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === '--corpus' && argv[i + 1]) {
      opts.corpusRoot = argv[++i];
    } else if (argv[i] === '--out-dir' && argv[i + 1]) {
      opts.outDir = path.resolve(argv[++i]);
    }
  }
  return opts;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const opts = parseArgs(process.argv.slice(2));
  const summary = compileDecathlon3000({ corpusRoot: opts.corpusRoot });
  const jsonText = JSON.stringify(summary, null, 2) + '\n';
  const mdText = renderTaxonomyMarkdown(summary);
  assertCleanPublicText(jsonText, 'decathlon-3000-summary.json');
  assertCleanPublicText(mdText, 'decathlon-3000-taxonomy.md');

  fs.mkdirSync(opts.outDir, { recursive: true });
  const jsonPath = path.join(opts.outDir, 'decathlon-3000-summary.json');
  const mdPath = path.join(opts.outDir, 'decathlon-3000-taxonomy.md');
  fs.writeFileSync(jsonPath, jsonText, 'utf8');
  fs.writeFileSync(mdPath, mdText, 'utf8');

  const jsonSha = sha256Text(jsonText);
  console.log(JSON.stringify({
    ok: true,
    v40Total: summary.totals.v40TotalQuestions,
    v40Core: summary.totals.v40CoreQuestions,
    cat5Segregated: summary.totals.v40LocomoCat5AdversarialSegregated,
    s1Native: summary.totals.s1NativeStructuredQuestions,
    combinedStructured: summary.totals.combinedStructuredQuestions,
    s1Score: summary.season1Frozen.total,
    summaryJsonSha256: jsonSha,
    dimensions: summary.dimensions.map((d) => [d.code, d.label, d.v40CoreCount, d.v40Cat5SegregatedCount, d.s1NativeCount]),
  }, null, 2));
}
