#!/usr/bin/env node
// benchmarks/v4/compile-v4-benchmark.mjs
// AgentSoul Unified Benchmark v4.0 (Exact 3,000-Question Six-Track Compiler)
// Pure Node 22, zero third-party dependencies.
// All raw datasets and compiled frozen corpora are written under DEFAULT_CORPUS_ROOT (env AGENTSOUL_BENCH_CORPUS_ROOT or sibling bench/v43-corpus, NEVER C:\).

import fs from 'node:fs';
import path from 'node:path';
import { Readable } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import { fileURLToPath } from 'node:url';
import {
  DEFAULT_CORPUS_ROOT,
  DEFAULT_SEED,
  canonicalJson,
  ensureDir,
  estimateTokens,
  formatPrivacyLeakSummary,
  parsePythonLiteral,
  scanPrivacyLeaks,
  sha256File,
  sha256Text,
  stratifiedSample,
  writeJsonPretty,
  writeJsonl,
} from './v4-utils.mjs';
import {
  buildShuffledPaperPool,
  generateT6Questions,
  sliceArxivHtmlFile,
} from './paper-slicer.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..', '..');

const DEFAULT_HIVE_ROOT = process.env.AGENTSOUL_BENCH_HIVE_ROOT
  || path.resolve(REPO_ROOT, '..', 'bench', 'hive-memory-bench-main');
const DEFAULT_GOLDEN_PATH = path.join(REPO_ROOT, 'test', 'fixtures', 'echo-golden-benchmark.json');

const REMOTE_SOURCES = Object.freeze({
  longmemeval_s: 'https://huggingface.co/datasets/xiaowu0162/longmemeval-cleaned/resolve/main/longmemeval_s_cleaned.json',
  locomo10: 'https://raw.githubusercontent.com/snap-research/locomo/main/data/locomo10.json',
  beam_100k_api: 'https://datasets-server.huggingface.co/rows?dataset=Mohammadta/BEAM&config=default&split=100K',
  beam_100k_parquet: 'https://huggingface.co/datasets/Mohammadta/BEAM/resolve/main/data/100K-00000-of-00001.parquet',
  arxiv_main: 'https://arxiv.org/html/2410.10813v2',
  arxiv_distractor: 'https://arxiv.org/html/2405.14831v2',
});

// ---------------------------------------------------------------------------
// Resilient HTTP fetch & streaming download (pure Node 22)
// ---------------------------------------------------------------------------

async function fetchWithRetry(url, { retries = 3, timeoutMs = 120_000, label = url } = {}) {
  let lastErr = null;
  for (let attempt = 1; attempt <= retries; attempt += 1) {
    const ctrl = new AbortController();
    const timer = setTimeout(() => ctrl.abort(new Error(`Timeout after ${timeoutMs}ms`)), timeoutMs);
    try {
      const res = await fetch(url, {
        redirect: 'follow',
        signal: ctrl.signal,
        headers: { 'user-agent': 'AgentSoul-Benchmark-v4-Compiler/4.0 (Node22)' },
      });
      clearTimeout(timer);
      if (!res.ok) {
        lastErr = new Error(`${label} HTTP ${res.status} ${res.statusText}`);
        if (attempt < retries) {
          await new Promise((r) => setTimeout(r, attempt * 1500));
          continue;
        }
        throw lastErr;
      }
      return res;
    } catch (err) {
      clearTimeout(timer);
      lastErr = err;
      if (attempt < retries) {
        await new Promise((r) => setTimeout(r, attempt * 1500));
        continue;
      }
    }
  }
  throw lastErr;
}

async function downloadFileToDisk(url, destPath, { minBytes = 1024, force = false, label = url, timeoutMs = 300_000 } = {}) {
  ensureDir(path.dirname(destPath));
  if (!force && fs.existsSync(destPath)) {
    const st = fs.statSync(destPath);
    if (st.size >= minBytes) {
      return { reused: true, bytes: st.size, sha256: sha256File(destPath), httpStatus: 200 };
    }
  }
  const tmpPath = `${destPath}.part.${process.pid}`;
  const res = await fetchWithRetry(url, { retries: 3, timeoutMs, label });
  const ws = fs.createWriteStream(tmpPath);
  await pipeline(Readable.fromWeb(res.body), ws);
  const st = fs.statSync(tmpPath);
  if (st.size < minBytes) {
    try { fs.unlinkSync(tmpPath); } catch {}
    throw new Error(`${label}: downloaded file too small (${st.size} bytes < ${minBytes})`);
  }
  fs.renameSync(tmpPath, destPath);
  return { reused: false, bytes: st.size, sha256: sha256File(destPath), httpStatus: res.status };
}

// ---------------------------------------------------------------------------
// Minimal zero-dependency YAML extractor for Hive cards/*.yaml
// ---------------------------------------------------------------------------

function parseHiveCardYaml(yamlText) {
  const lines = String(yamlText || '').split(/\r?\n/);
  const card = {
    qid: '',
    kind: '',
    category: '',
    qtype: '',
    span: '',
    inference_layer: '',
    unit_ids: [],
    rubricPoints: [],
    evidenceCids: [],
    antiPatternsCount: 0,
    gradingMode: '',
  };

  let section = null;
  for (let i = 0; i < lines.length; i += 1) {
    const raw = lines[i];
    const trimmed = raw.trim();
    if (!trimmed || trimmed.startsWith('#')) continue;

    // Top-level key
    const topMatch = /^([a-zA-Z0-9_]+):\s*(.*)$/.exec(raw);
    if (topMatch) {
      const [, key, val] = topMatch;
      section = key;
      const cleanVal = val.replace(/^['"]|['"]$/g, '').trim();
      if (key === 'qid') card.qid = cleanVal;
      else if (key === 'kind') card.kind = cleanVal;
      else if (key === 'category') card.category = cleanVal;
      else if (key === 'qtype') card.qtype = cleanVal;
      else if (key === 'span') card.span = cleanVal;
      else if (key === 'inference_layer') card.inference_layer = cleanVal;
      continue;
    }

    if (section === 'unit_ids' && trimmed.startsWith('- ')) {
      card.unit_ids.push(trimmed.slice(2).replace(/^['"]|['"]$/g, '').trim());
    } else if ((section === 'rubric' || section === 'answer_points') && /^-\s+id:\s*(.+)$/.test(trimmed)) {
      const m = /^-\s+id:\s*(.+)$/.exec(trimmed);
      card.rubricPoints.push({ id: m[1].trim(), required: true });
    } else if ((section === 'rubric' || section === 'answer_points') && /^required:\s*(true|false)$/i.test(trimmed)) {
      if (card.rubricPoints.length) {
        card.rubricPoints[card.rubricPoints.length - 1].required = /true/i.test(trimmed);
      }
    } else if ((section === 'evidence_pool' || section === 'supporting_evidence') && /^-\s+cid:\s*(.+)$/.test(trimmed)) {
      const cid = trimmed.replace(/^-\s+cid:\s*/, '').replace(/^['"]|['"]$/g, '').trim();
      if (cid && !card.evidenceCids.includes(cid)) card.evidenceCids.push(cid);
    } else if (section === 'anti_patterns' && trimmed.startsWith('- ')) {
      card.antiPatternsCount += 1;
    } else if (section === 'grading' && /^mode:\s*(.+)$/.test(trimmed)) {
      card.gradingMode = trimmed.replace(/^mode:\s*/, '').replace(/^['"]|['"]$/g, '').trim();
    }
  }
  return card;
}

// ---------------------------------------------------------------------------
// Track Compilers (T1..T6)
// ---------------------------------------------------------------------------

async function compileT1LongMem({ rawDir, tracksDir, forceDownload }) {
  const rawPath = path.join(rawDir, 'longmemeval_s_cleaned.json');
  console.log('[T1] Fetching/verifying LongMemEval_S cleaned (500 questions)...');
  const dl = await downloadFileToDisk(REMOTE_SOURCES.longmemeval_s, rawPath, {
    minBytes: 100_000_000,
    force: forceDownload,
    label: 'LongMemEval_S',
    timeoutMs: 600_000,
  });

  const rawText = fs.readFileSync(rawPath, 'utf8');
  const data = JSON.parse(rawText);
  if (!Array.isArray(data) || data.length !== 500) {
    throw new Error(`T1 expected 500 questions, got ${Array.isArray(data) ? data.length : typeof data}`);
  }

  // Exact v3/v4 stratified 101-question Full-Context anchor selection:
  // Preserving original question order within each of the 6 official categories:
  // m = max(6, round(0.2 * n)), indices floor(j * n / m), j = 0..m-1
  const byTypeIndices = new Map();
  data.forEach((item, idx) => {
    const qt = String(item.question_type || 'unknown');
    if (!byTypeIndices.has(qt)) byTypeIndices.set(qt, []);
    byTypeIndices.get(qt).push(idx);
  });

  const anchor101Set = new Set();
  const typeDistribution = {};
  for (const [qt, idxList] of byTypeIndices.entries()) {
    typeDistribution[qt] = idxList.length;
    const n = idxList.length;
    const m = Math.max(6, Math.round(0.2 * n));
    for (let j = 0; j < m; j += 1) {
      const pick = idxList[Math.floor((j * n) / m)];
      anchor101Set.add(pick);
    }
  }

  let unanswerableCount = 0;
  const compiled = data.map((item, idx) => {
    const rawId = String(item.question_id || `lme_${idx}`);
    const isUnanswerable = rawId.endsWith('_abs');
    if (isUnanswerable) unanswerableCount += 1;

    const sessions = Array.isArray(item.haystack_sessions) ? item.haystack_sessions : [];
    let turnCount = 0;
    let charCount = 0;
    for (const sess of sessions) {
      if (!Array.isArray(sess)) continue;
      turnCount += sess.length;
      for (const turn of sess) {
        charCount += String(turn?.content || '').length;
      }
    }

    return {
      id: `T1-LME-${String(idx + 1).padStart(4, '0')}`,
      rawQuestionId: rawId,
      track: 'T1_EN_LongMem',
      category: String(item.question_type || 'unknown'),
      question: String(item.question || '').trim(),
      answer: String(item.answer ?? '').trim(),
      questionDate: item.question_date ?? null,
      isUnanswerable,
      inFullContextAnchor101: anchor101Set.has(idx),
      answerSessionIds: Array.isArray(item.answer_session_ids) ? item.answer_session_ids : [],
      haystackSessionCount: sessions.length,
      haystackTurnCount: turnCount,
      haystackCharCount: charCount,
      estimatedHaystackTokens: Math.round(charCount / 4),
      rawCorpusRef: 'raw/longmemeval_s_cleaned.json',
      rawIndex: idx,
    };
  });

  const outJsonl = path.join(tracksDir, 't1_en_longmem.jsonl');
  await writeJsonl(outJsonl, compiled);

  const meta = {
    track: 'T1_EN_LongMem',
    sourceUrl: REMOTE_SOURCES.longmemeval_s,
    rawFile: 'raw/longmemeval_s_cleaned.json',
    rawBytes: dl.bytes,
    rawSha256: dl.sha256,
    questionCount: compiled.length,
    unanswerableCount,
    fullContextAnchor101Count: anchor101Set.size,
    fullContextAnchor101Ids: compiled.filter((q) => q.inFullContextAnchor101).map((q) => q.id),
    categoryDistribution: typeDistribution,
    protocol: {
      grading: 'official_longmemeval_per_category_plus_abstention',
      unanswerableFlagField: 'isUnanswerable',
      fullContextAnchorFormula: 'm=max(6,round(0.2*n)), floor(j*n/m)',
    },
  };
  const outMeta = path.join(tracksDir, 't1_en_longmem.meta.json');
  writeJsonPretty(outMeta, meta);

  console.log(`[T1] Done: ${compiled.length} questions, ${unanswerableCount} unanswerable, ${anchor101Set.size} anchor-101.`);
  return {
    track: 'T1_EN_LongMem',
    count: compiled.length,
    files: [
      { relPath: 'tracks/t1_en_longmem.jsonl', sha256: sha256File(outJsonl), bytes: fs.statSync(outJsonl).size },
      { relPath: 'tracks/t1_en_longmem.meta.json', sha256: sha256File(outMeta), bytes: fs.statSync(outMeta).size },
    ],
    rawSources: [
      { relPath: 'raw/longmemeval_s_cleaned.json', url: REMOTE_SOURCES.longmemeval_s, sha256: dl.sha256, bytes: dl.bytes },
    ],
    summary: {
      categoryDistribution: typeDistribution,
      unanswerableCount,
      fullContextAnchor101Count: anchor101Set.size,
    },
  };
}

async function compileT2LoCoMo({ rawDir, tracksDir, forceDownload }) {
  const rawPath = path.join(rawDir, 'locomo10.json');
  console.log('[T2] Fetching/verifying LoCoMo-10 (1,540 Core + 446 Cat-5 = 1,986)...');
  const dl = await downloadFileToDisk(REMOTE_SOURCES.locomo10, rawPath, {
    minBytes: 100_000,
    force: forceDownload,
    label: 'LoCoMo-10',
  });

  const data = JSON.parse(fs.readFileSync(rawPath, 'utf8'));
  const catNames = {
    1: 'multi_hop',
    2: 'temporal',
    3: 'open_domain',
    4: 'single_hop',
    5: 'adversarial_cat5',
  };

  const compiled = [];
  const byCategory = { 1: 0, 2: 0, 3: 0, 4: 0, 5: 0 };
  let coreCount = 0;
  let cat5Count = 0;
  let seq = 0;

  data.forEach((conv, convIdx) => {
    const sampleId = String(conv.sample_id || `conv_${convIdx}`);
    const qaList = Array.isArray(conv.qa) ? conv.qa : [];
    qaList.forEach((qa, qaIdx) => {
      seq += 1;
      const cat = Number(qa.category);
      byCategory[cat] = (byCategory[cat] || 0) + 1;
      const isCat5 = cat === 5;
      if (isCat5) cat5Count += 1;
      else coreCount += 1;

      compiled.push({
        id: `T2-LCM-${String(seq).padStart(4, '0')}`,
        track: 'T2_EN_MultiSession',
        split: isCat5 ? 'cat5_adversarial' : 'core',
        categoryCode: cat,
        category: catNames[cat] || `cat_${cat}`,
        conversationId: sampleId,
        conversationIndex: convIdx,
        qaIndex: qaIdx,
        question: String(qa.question || '').trim(),
        answer: isCat5 ? null : String(qa.answer ?? '').trim(),
        adversarialTrapAnswer: isCat5 ? String(qa.adversarial_answer ?? '').trim() : null,
        evidence: Array.isArray(qa.evidence) ? qa.evidence : [],
        shouldAbstain: isCat5,
        rawCorpusRef: 'raw/locomo10.json',
      });
    });
  });

  if (coreCount !== 1540 || cat5Count !== 446 || compiled.length !== 1986) {
    throw new Error(`T2 count mismatch: core=${coreCount}, cat5=${cat5Count}, total=${compiled.length}`);
  }

  const outJsonl = path.join(tracksDir, 't2_en_multisession.jsonl');
  await writeJsonl(outJsonl, compiled);

  const meta = {
    track: 'T2_EN_MultiSession',
    sourceUrl: REMOTE_SOURCES.locomo10,
    rawFile: 'raw/locomo10.json',
    rawBytes: dl.bytes,
    rawSha256: dl.sha256,
    questionCount: compiled.length,
    coreCount,
    cat5AdversarialCount: cat5Count,
    categoryDistribution: {
      cat1_multi_hop: byCategory[1],
      cat2_temporal: byCategory[2],
      cat3_open_domain: byCategory[3],
      cat4_single_hop: byCategory[4],
      cat5_adversarial: byCategory[5],
    },
    protocol: {
      forbidCorePlusCat5Sum: true,
      coreDenominator: 1540,
      cat5Denominator: 446,
      cat5DualProtocol: ['regex16_abstention', 'strict_honest_refusal_without_trap'],
    },
  };
  const outMeta = path.join(tracksDir, 't2_en_multisession.meta.json');
  writeJsonPretty(outMeta, meta);

  console.log(`[T2] Done: ${coreCount} Core + ${cat5Count} Cat-5 = ${compiled.length} questions.`);
  return {
    track: 'T2_EN_MultiSession',
    count: compiled.length,
    files: [
      { relPath: 'tracks/t2_en_multisession.jsonl', sha256: sha256File(outJsonl), bytes: fs.statSync(outJsonl).size },
      { relPath: 'tracks/t2_en_multisession.meta.json', sha256: sha256File(outMeta), bytes: fs.statSync(outMeta).size },
    ],
    rawSources: [
      { relPath: 'raw/locomo10.json', url: REMOTE_SOURCES.locomo10, sha256: dl.sha256, bytes: dl.bytes },
    ],
    summary: {
      coreCount,
      cat5AdversarialCount: cat5Count,
      forbidCorePlusCat5Sum: true,
      categoryDistribution: meta.categoryDistribution,
    },
  };
}

async function compileT3CnCausalChain({ hiveRoot, tracksDir, seed }) {
  console.log('[T3] Compiling CN-CausalChain (208 chain stratified + 92 novel causal = 300)...');
  const chainKeysPath = path.join(hiveRoot, 'chain', 'keys', 'keys.json');
  const chainCorpusPath = path.join(hiveRoot, 'chain', 'corpus', 'corpus.json');
  const mainQPath = path.join(hiveRoot, 'questions', '题目_主轮.json');
  const cardsDir = path.join(hiveRoot, 'cards');

  const chainKeys = JSON.parse(fs.readFileSync(chainKeysPath, 'utf8'));
  const chainCorpus = JSON.parse(fs.readFileSync(chainCorpusPath, 'utf8'));
  const mainQuestions = JSON.parse(fs.readFileSync(mainQPath, 'utf8'));

  // 1. Stratified proportional sample of 208 chain questions across all 6 question types (seed=42)
  const sampledChain = stratifiedSample(chainKeys, (k) => k.type, 208, {
    seed,
    mode: 'proportional',
  });
  // Sort deterministically by original qid for stable inspection
  sampledChain.sort((a, b) => String(a.qid).localeCompare(String(b.qid)));

  const chainTypeDist = {};
  const chainItems = sampledChain.map((k, idx) => {
    chainTypeDist[k.type] = (chainTypeDist[k.type] || 0) + 1;
    return {
      id: `T3-CHN-${String(idx + 1).padStart(4, '0')}`,
      rawQuestionId: k.qid,
      track: 'T3_CN_CausalChain',
      subtrack: 'chain_state_probe',
      category: k.type,
      doc: k.doc,
      docId: k.doc_id,
      subject: k.subject,
      slot: k.slot,
      question: String(k.question || '').trim(),
      answer: {
        value: k.answer?.value ?? null,
        state: k.answer?.state ?? null,
        at_seq: k.answer?.at_seq ?? null,
        chainLength: Array.isArray(k.answer?.chain) ? k.answer.chain.length : 0,
        chain: Array.isArray(k.answer?.chain) ? k.answer.chain : [],
        change_chain: Array.isArray(k.answer?.change_chain) ? k.answer.change_chain : [],
        accept: k.answer?.accept ?? null,
      },
      gradingProtocol: 'mechanical_zero_llm',
      sourceRef: 'local://hive-memory-bench/chain/keys/keys.json',
    };
  });

  // 2. All 92 novel causal questions paired with cards/*.yaml
  const novelTypeDist = {};
  const novelItems = mainQuestions.map((q, idx) => {
    const cardPath = path.join(cardsDir, `${q.qid}.yaml`);
    if (!fs.existsSync(cardPath)) {
      throw new Error(`T3 missing YAML card for ${q.qid}`);
    }
    const card = parseHiveCardYaml(fs.readFileSync(cardPath, 'utf8'));
    const cat = card.category || card.qtype || card.kind || 'novel_causal';
    novelTypeDist[cat] = (novelTypeDist[cat] || 0) + 1;
    return {
      id: `T3-NVL-${String(idx + 1).padStart(4, '0')}`,
      rawQuestionId: q.qid,
      track: 'T3_CN_CausalChain',
      subtrack: 'novel_causal_main',
      kind: card.kind || 'open',
      category: cat,
      span: card.span || 'long',
      inferenceLayer: card.inference_layer || '',
      unitIds: card.unit_ids,
      question: String(q.question || '').trim(),
      rubricPointCount: card.rubricPoints.length,
      requiredPointCount: card.rubricPoints.filter((p) => p.required).length,
      evidenceCids: card.evidenceCids,
      antiPatternsCount: card.antiPatternsCount,
      gradingProtocol: card.gradingMode || 'rubric_plus_evidence',
      sourceRef: `local://hive-memory-bench/cards/${q.qid}.yaml`,
    };
  });

  const combined = [...chainItems, ...novelItems];
  if (chainItems.length !== 208 || novelItems.length !== 92 || combined.length !== 300) {
    throw new Error(`T3 count mismatch: chain=${chainItems.length}, novel=${novelItems.length}, total=${combined.length}`);
  }

  const outJsonl = path.join(tracksDir, 't3_cn_causalchain.jsonl');
  await writeJsonl(outJsonl, combined);

  // Freeze chain corpus (270 commits) for zero-LLM deterministic mechanical evaluation
  const outChainCorpus = path.join(tracksDir, 't3_cn_chain_corpus.json');
  writeJsonPretty(outChainCorpus, {
    schemaVersion: 't3-chain-corpus-v4.0',
    sourceRef: 'local://hive-memory-bench/chain/corpus/corpus.json',
    sourceSha256: sha256File(chainCorpusPath),
    commitCount: chainCorpus.length,
    commits: chainCorpus,
  });

  const meta = {
    track: 'T3_CN_CausalChain',
    seed,
    questionCount: combined.length,
    chainCount: chainItems.length,
    novelCausalCount: novelItems.length,
    chainPoolTotal: chainKeys.length,
    chainTypeDistribution: chainTypeDist,
    novelCategoryDistribution: novelTypeDist,
    sourceChecksums: {
      'local://hive-memory-bench/chain/keys/keys.json': sha256File(chainKeysPath),
      'local://hive-memory-bench/chain/corpus/corpus.json': sha256File(chainCorpusPath),
      'local://hive-memory-bench/questions/题目_主轮.json': sha256File(mainQPath),
    },
    protocol: {
      chainGrading: 'mechanical_zero_llm_value_state_seq_chain',
      novelGrading: 'rubric_evidence_card_audit',
    },
  };
  const outMeta = path.join(tracksDir, 't3_cn_causalchain.meta.json');
  writeJsonPretty(outMeta, meta);

  console.log(`[T3] Done: ${chainItems.length} chain + ${novelItems.length} novel = ${combined.length} questions.`);
  return {
    track: 'T3_CN_CausalChain',
    count: combined.length,
    files: [
      { relPath: 'tracks/t3_cn_causalchain.jsonl', sha256: sha256File(outJsonl), bytes: fs.statSync(outJsonl).size },
      { relPath: 'tracks/t3_cn_chain_corpus.json', sha256: sha256File(outChainCorpus), bytes: fs.statSync(outChainCorpus).size },
      { relPath: 'tracks/t3_cn_causalchain.meta.json', sha256: sha256File(outMeta), bytes: fs.statSync(outMeta).size },
    ],
    rawSources: [
      { relPath: 'local://hive-memory-bench/chain/keys/keys.json', sha256: sha256File(chainKeysPath), bytes: fs.statSync(chainKeysPath).size },
      { relPath: 'local://hive-memory-bench/chain/corpus/corpus.json', sha256: sha256File(chainCorpusPath), bytes: fs.statSync(chainCorpusPath).size },
      { relPath: 'local://hive-memory-bench/questions/题目_主轮.json', sha256: sha256File(mainQPath), bytes: fs.statSync(mainQPath).size },
    ],
    summary: {
      chainCount: chainItems.length,
      novelCausalCount: novelItems.length,
      chainTypeDistribution: chainTypeDist,
    },
  };
}

async function compileT4LocalGovernance({ goldenPath, tracksDir }) {
  console.log('[T4] Compiling Local-Governance Golden 80 (5 x 16 = 80)...');
  const raw = fs.readFileSync(goldenPath, 'utf8').replace(/^\uFEFF/, '');
  const fx = JSON.parse(raw);

  const byCat = {};
  const compiled = fx.queries.map((q, idx) => {
    byCat[q.category] = (byCat[q.category] || 0) + 1;
    return {
      id: `T4-GOV-${String(idx + 1).padStart(4, '0')}`,
      rawQuestionId: q.id,
      track: 'T4_Local_Governance',
      category: q.category,
      question: String(q.query || '').trim(),
      expectedIds: Array.isArray(q.expectedIds) ? q.expectedIds : [],
      forbiddenStaleIds: Array.isArray(q.forbiddenStaleIds) ? q.forbiddenStaleIds : [],
      bridgeDocIds: Array.isArray(q.bridgeDocIds) ? q.bridgeDocIds : [],
      shouldAbstain: Boolean(q.shouldAbstain),
      notes: q.notes || '',
      sourceRef: 'local://agent-soul/test/fixtures/echo-golden-benchmark.json',
    };
  });

  if (compiled.length !== 80) {
    throw new Error(`T4 expected 80 queries, got ${compiled.length}`);
  }

  const outJsonl = path.join(tracksDir, 't4_local_governance.jsonl');
  await writeJsonl(outJsonl, compiled);

  const outCorpus = path.join(tracksDir, 't4_local_governance_corpus.json');
  writeJsonPretty(outCorpus, {
    schemaVersion: 't4-local-governance-corpus-v4.0',
    sourceRef: 'local://agent-soul/test/fixtures/echo-golden-benchmark.json',
    sourceSha256: sha256File(goldenPath),
    categories: fx.categories,
    corpus: fx.corpus,
  });

  const meta = {
    track: 'T4_Local_Governance',
    questionCount: compiled.length,
    positiveCount: compiled.filter((q) => !q.shouldAbstain).length,
    abstainCount: compiled.filter((q) => q.shouldAbstain).length,
    categoryDistribution: byCat,
    sourceSha256: sha256File(goldenPath),
    protocol: {
      metrics: ['Recall@5', 'MRR@10', 'StaleFactSuppressionRate', 'NegationTop1Acc', 'AbstainPrecision', 'P95LatencyMs'],
    },
  };
  const outMeta = path.join(tracksDir, 't4_local_governance.meta.json');
  writeJsonPretty(outMeta, meta);

  console.log(`[T4] Done: ${compiled.length} questions across 5 categories.`);
  return {
    track: 'T4_Local_Governance',
    count: compiled.length,
    files: [
      { relPath: 'tracks/t4_local_governance.jsonl', sha256: sha256File(outJsonl), bytes: fs.statSync(outJsonl).size },
      { relPath: 'tracks/t4_local_governance_corpus.json', sha256: sha256File(outCorpus), bytes: fs.statSync(outCorpus).size },
      { relPath: 'tracks/t4_local_governance.meta.json', sha256: sha256File(outMeta), bytes: fs.statSync(outMeta).size },
    ],
    rawSources: [
      { relPath: 'local://agent-soul/test/fixtures/echo-golden-benchmark.json', sha256: sha256File(goldenPath), bytes: fs.statSync(goldenPath).size },
    ],
    summary: { categoryDistribution: byCat },
  };
}

async function compileT5EnUltraLong({ rawDir, tracksDir, seed, forceDownload }) {
  console.log('[T5] Fetching/verifying Mohammadta/BEAM 100K split via HuggingFace Datasets Server API...');
  const rawRowsPath = path.join(rawDir, 'beam_100k_rows.json');
  let allRows = null;
  const httpDiagnostics = [];

  if (!forceDownload && fs.existsSync(rawRowsPath) && fs.statSync(rawRowsPath).size > 50_000) {
    const cached = JSON.parse(fs.readFileSync(rawRowsPath, 'utf8'));
    if (Array.isArray(cached.rows) && cached.rows.length === 20) {
      allRows = cached.rows;
      httpDiagnostics.push({ source: 'cache', rows: allRows.length, status: 200 });
    }
  }

  if (!allRows) {
    allRows = [];
    const batchSize = 4;
    let totalExpected = 20;
    for (let offset = 0; offset < totalExpected; offset += batchSize) {
      const url = `${REMOTE_SOURCES.beam_100k_api}&offset=${offset}&length=${batchSize}`;
      const res = await fetchWithRetry(url, { retries: 3, timeoutMs: 120_000, label: `BEAM_100K_offset_${offset}` });
      httpDiagnostics.push({ url, status: res.status, offset, length: batchSize });
      const payload = await res.json();
      if (Number.isFinite(payload.num_rows_total)) totalExpected = payload.num_rows_total;
      const rows = Array.isArray(payload.rows) ? payload.rows : [];
      for (const entry of rows) {
        allRows.push(entry.row);
      }
    }
    writeJsonPretty(rawRowsPath, {
      dataset: 'Mohammadta/BEAM',
      split: '100K',
      fetchedAt: new Date().toISOString(),
      numRowsTotal: allRows.length,
      httpDiagnostics,
      rows: allRows,
    });
  }

  // Extract every probing question across all 20 ultra-long conversations
  const pool = [];
  const convIndex = [];
  const rawAbilityCounts = {};

  for (const row of allRows) {
    const convId = String(row.conversation_id);
    const seedInfo = row.conversation_seed || {};
    const chatBatches = Array.isArray(row.chat) ? row.chat : [];
    let turnCount = 0;
    let charCount = 0;
    for (const batch of chatBatches) {
      if (!Array.isArray(batch)) continue;
      turnCount += batch.length;
      for (const turn of batch) {
        charCount += String(turn?.content || '').length;
      }
    }
    convIndex.push({
      conversationId: convId,
      category: seedInfo.category || 'unknown',
      title: seedInfo.title || '',
      theme: seedInfo.theme || '',
      batchCount: chatBatches.length,
      turnCount,
      charCount,
      estimatedTokens: Math.round(charCount / 4),
    });

    const parsedProbing = typeof row.probing_questions === 'string'
      ? parsePythonLiteral(row.probing_questions)
      : row.probing_questions;

    if (!parsedProbing || typeof parsedProbing !== 'object') continue;
    for (const [abilityType, qList] of Object.entries(parsedProbing)) {
      if (!Array.isArray(qList)) continue;
      qList.forEach((qObj, qIdx) => {
        if (!qObj || typeof qObj !== 'object' || !qObj.question) return;
        rawAbilityCounts[abilityType] = (rawAbilityCounts[abilityType] || 0) + 1;
        const answer = qObj.answer ?? qObj.ideal_answer ?? qObj.ideal_response ?? '';
        const isAbstention = abilityType === 'abstention';
        pool.push({
          rawId: `beam100k_c${convId}_${abilityType}_${qIdx}`,
          conversationId: convId,
          conversationCategory: seedInfo.category || 'unknown',
          conversationTitle: seedInfo.title || '',
          abilityType,
          difficulty: qObj.difficulty || 'unspecified',
          question: String(qObj.question).trim(),
          answer: String(answer).trim(),
          rubric: Array.isArray(qObj.rubric) ? qObj.rubric : [],
          sourceChatIds: qObj.source_chat_ids ?? qObj.conversation_sessions ?? null,
          isUnanswerable: isAbstention,
          estimatedConvTokens: Math.round(charCount / 4),
        });
      });
    }
  }

  if (pool.length < 80) {
    throw new Error(`T5 BEAM 100K extracted only ${pool.length} probing questions (< 80)`);
  }

  // Equal-quota stratified sampling across all BEAM ability types with seed=42 -> exact 80 questions
  const sampled = stratifiedSample(pool, (x) => x.abilityType, 80, {
    seed,
    mode: 'equal',
  });
  sampled.sort((a, b) => a.abilityType.localeCompare(b.abilityType) || a.rawId.localeCompare(b.rawId));

  const sampledAbilityDist = {};
  const compiled = sampled.map((item, idx) => {
    sampledAbilityDist[item.abilityType] = (sampledAbilityDist[item.abilityType] || 0) + 1;
    return {
      id: `T5-ULG-${String(idx + 1).padStart(4, '0')}`,
      rawQuestionId: item.rawId,
      track: 'T5_EN_UltraLong',
      dataset: 'Mohammadta/BEAM',
      split: '100K',
      category: item.abilityType,
      difficulty: item.difficulty,
      conversationId: item.conversationId,
      conversationCategory: item.conversationCategory,
      conversationTitle: item.conversationTitle,
      question: item.question,
      answer: item.answer,
      rubric: item.rubric,
      sourceChatIds: item.sourceChatIds,
      isUnanswerable: item.isUnanswerable,
      estimatedConvTokens: item.estimatedConvTokens,
      rawCorpusRef: 'raw/beam_100k_rows.json',
    };
  });

  if (compiled.length !== 80) {
    throw new Error(`T5 expected 80 questions, got ${compiled.length}`);
  }

  const outJsonl = path.join(tracksDir, 't5_en_ultralong.jsonl');
  await writeJsonl(outJsonl, compiled);

  const meta = {
    track: 'T5_EN_UltraLong',
    dataset: 'Mohammadta/BEAM',
    split: '100K',
    splitNote: 'Official HF Mohammadta/BEAM publishes 100K / 500K / 1M splits (100K is the ~100K-128K context tier).',
    sourceUrl: REMOTE_SOURCES.beam_100k_parquet,
    apiUrl: REMOTE_SOURCES.beam_100k_api,
    rawFile: 'raw/beam_100k_rows.json',
    rawSha256: sha256File(rawRowsPath),
    rawBytes: fs.statSync(rawRowsPath).size,
    seed,
    samplingMode: 'equal_stratified_by_ability_type',
    totalPoolQuestions: pool.length,
    questionCount: compiled.length,
    rawAbilityDistribution: rawAbilityCounts,
    sampledAbilityDistribution: sampledAbilityDist,
    conversations: convIndex,
    httpDiagnostics,
  };
  const outMeta = path.join(tracksDir, 't5_en_ultralong.meta.json');
  writeJsonPretty(outMeta, meta);

  console.log(`[T5] Done: ${compiled.length} questions sampled equally from ${pool.length} BEAM 100K probing questions across ${Object.keys(sampledAbilityDist).length} ability types.`);
  return {
    track: 'T5_EN_UltraLong',
    count: compiled.length,
    files: [
      { relPath: 'tracks/t5_en_ultralong.jsonl', sha256: sha256File(outJsonl), bytes: fs.statSync(outJsonl).size },
      { relPath: 'tracks/t5_en_ultralong.meta.json', sha256: sha256File(outMeta), bytes: fs.statSync(outMeta).size },
    ],
    rawSources: [
      { relPath: 'raw/beam_100k_rows.json', url: REMOTE_SOURCES.beam_100k_api, sha256: sha256File(rawRowsPath), bytes: fs.statSync(rawRowsPath).size },
    ],
    summary: {
      dataset: 'Mohammadta/BEAM (100K split)',
      totalPoolQuestions: pool.length,
      sampledAbilityDistribution: sampledAbilityDist,
    },
  };
}

async function compileT6PaperReconstruct({ rawDir, tracksDir, seed, forceDownload }) {
  console.log('[T6] Fetching/slicing arXiv:2410.10813v2 (primary) + 2405.14831v2 (distractor)...');
  const papersDir = path.join(rawDir, 'papers');
  const mainHtmlPath = path.join(papersDir, '2410.10813v2.html');
  const distHtmlPath = path.join(papersDir, '2405.14831v2.html');

  const dlMain = await downloadFileToDisk(REMOTE_SOURCES.arxiv_main, mainHtmlPath, {
    minBytes: 100_000,
    force: forceDownload,
    label: 'arXiv:2410.10813v2',
  });
  const dlDist = await downloadFileToDisk(REMOTE_SOURCES.arxiv_distractor, distHtmlPath, {
    minBytes: 100_000,
    force: forceDownload,
    label: 'arXiv:2405.14831v2',
  });

  const mainSliced = sliceArxivHtmlFile(mainHtmlPath, {
    paperId: '2410.10813v2',
    paperRole: 'primary',
  });
  const distSliced = sliceArxivHtmlFile(distHtmlPath, {
    paperId: '2405.14831v2',
    paperRole: 'distractor',
  });

  const pool = buildShuffledPaperPool(mainSliced.chunks, distSliced.chunks, {
    seed,
    distractorShare: 0.30,
  });
  const questions = generateT6Questions(mainSliced.chunks, distSliced.chunks, { seed });

  if (questions.length !== 54) {
    throw new Error(`T6 expected 54 questions, got ${questions.length}`);
  }

  const outQuestions = path.join(tracksDir, 't6_paper_reconstruct.jsonl');
  const outGoldChunks = path.join(tracksDir, 't6_paper_primary_gold.jsonl');
  const outGoldMd = path.join(tracksDir, 't6_paper_primary_gold.md');
  const outShuffled = path.join(tracksDir, 't6_paper_shuffled_chunks.jsonl');
  const outMeta = path.join(tracksDir, 't6_paper_reconstruct.meta.json');

  await writeJsonl(outQuestions, questions);
  await writeJsonl(outGoldChunks, mainSliced.chunks);
  fs.writeFileSync(
    outGoldMd,
    `# ${mainSliced.paperTitle}\n\n` + mainSliced.chunks.map((c) => c.text).join('\n\n---\n\n') + '\n',
    'utf8',
  );
  await writeJsonl(outShuffled, pool.shuffled);

  const byDim = {};
  for (const q of questions) byDim[q.dimension] = (byDim[q.dimension] || 0) + 1;

  const meta = {
    track: 'T6_Paper_Reconstruct',
    seed,
    questionCount: questions.length,
    dimensionDistribution: byDim,
    primaryPaper: {
      paperId: mainSliced.paperId,
      title: mainSliced.paperTitle,
      url: REMOTE_SOURCES.arxiv_main,
      rawFile: 'raw/papers/2410.10813v2.html',
      rawSha256: dlMain.sha256,
      rawBytes: dlMain.bytes,
      chunkCount: mainSliced.chunks.length,
      totalTokens: mainSliced.chunks.reduce((s, c) => s + c.tokenCount, 0),
      formulaCount: mainSliced.chunks.reduce((s, c) => s + c.formulas.length, 0),
      tableChunkCount: mainSliced.chunks.filter((c) => c.blockKinds.includes('table')).length,
    },
    distractorPaper: {
      paperId: distSliced.paperId,
      title: distSliced.paperTitle,
      url: REMOTE_SOURCES.arxiv_distractor,
      rawFile: 'raw/papers/2405.14831v2.html',
      rawSha256: dlDist.sha256,
      rawBytes: dlDist.bytes,
      fullChunkCount: distSliced.chunks.length,
      injectedDistractorChunkCount: pool.stats.distractorCount,
    },
    shuffledPoolStats: pool.stats,
    protocol: {
      antiCheat: 'no_source_file_read_allowed_only_memory_search_and_echoOpen_ptr',
      endToEndMetrics: [
        'chunkCoverage',
        'orderKendallTau',
        'charRougeL',
        'formulaAndNumberFidelity',
        'ptrProvenancePrecision',
      ],
      auxiliaryDiagnostics: ['contaminationRate', 'retrievalSteps', 'injectedTokens'],
    },
  };
  writeJsonPretty(outMeta, meta);

  console.log(`[T6] Done: ${questions.length} structured questions + ${pool.stats.totalCount} shuffled chunks (${pool.stats.primaryCount} primary + ${pool.stats.distractorCount} distractor, shuffle tau=${pool.stats.primaryOrderShuffleTau}).`);
  return {
    track: 'T6_Paper_Reconstruct',
    count: questions.length,
    files: [
      { relPath: 'tracks/t6_paper_reconstruct.jsonl', sha256: sha256File(outQuestions), bytes: fs.statSync(outQuestions).size },
      { relPath: 'tracks/t6_paper_primary_gold.jsonl', sha256: sha256File(outGoldChunks), bytes: fs.statSync(outGoldChunks).size },
      { relPath: 'tracks/t6_paper_primary_gold.md', sha256: sha256File(outGoldMd), bytes: fs.statSync(outGoldMd).size },
      { relPath: 'tracks/t6_paper_shuffled_chunks.jsonl', sha256: sha256File(outShuffled), bytes: fs.statSync(outShuffled).size },
      { relPath: 'tracks/t6_paper_reconstruct.meta.json', sha256: sha256File(outMeta), bytes: fs.statSync(outMeta).size },
    ],
    rawSources: [
      { relPath: 'raw/papers/2410.10813v2.html', url: REMOTE_SOURCES.arxiv_main, sha256: dlMain.sha256, bytes: dlMain.bytes },
      { relPath: 'raw/papers/2405.14831v2.html', url: REMOTE_SOURCES.arxiv_distractor, sha256: dlDist.sha256, bytes: dlDist.bytes },
    ],
    summary: {
      dimensionDistribution: byDim,
      shuffledPoolStats: pool.stats,
    },
  };
}

// ---------------------------------------------------------------------------
// Main Compiler Orchestrator
// ---------------------------------------------------------------------------

export async function compileV4Benchmark({
  corpusRoot = DEFAULT_CORPUS_ROOT,
  hiveRoot = DEFAULT_HIVE_ROOT,
  goldenPath = DEFAULT_GOLDEN_PATH,
  seed = DEFAULT_SEED,
  forceDownload = false,
} = {}) {
  const resolvedRoot = path.resolve(corpusRoot);
  if (/^[cC]:[\\/]/.test(resolvedRoot)) {
    throw new Error('Refusing to write benchmark corpus to C: drive; set AGENTSOUL_BENCH_CORPUS_ROOT or pass --corpus-root=<non-C-dir>');
  }

  const rawDir = path.join(resolvedRoot, 'raw');
  const tracksDir = path.join(resolvedRoot, 'tracks');
  ensureDir(rawDir);
  ensureDir(tracksDir);

  const t1 = await compileT1LongMem({ rawDir, tracksDir, forceDownload });
  const t2 = await compileT2LoCoMo({ rawDir, tracksDir, forceDownload });
  const t3 = await compileT3CnCausalChain({ hiveRoot, tracksDir, seed });
  const t4 = await compileT4LocalGovernance({ goldenPath, tracksDir });
  const t5 = await compileT5EnUltraLong({ rawDir, tracksDir, seed, forceDownload });
  const t6 = await compileT6PaperReconstruct({ rawDir, tracksDir, seed, forceDownload });

  const tracks = [t1, t2, t3, t4, t5, t6];
  const totalQuestions = tracks.reduce((sum, t) => sum + t.count, 0);
  if (totalQuestions !== 3000) {
    throw new Error(`Frozen benchmark totalQuestions MUST equal 3000, got ${totalQuestions}`);
  }

  const manifestCore = {
    schemaVersion: 'agentsoul-unified-benchmark-v4.0',
    benchmarkName: 'AgentSoul Unified Benchmark v4.0 (3,000-Question Six-Track + Paper-Reconstruct)',
    seed,
    totalQuestions,
    protocolRules: {
      forbidCrossTrackArithmeticMean: true,
      forbidLocomoCorePlusCat5Sum: true,
      requireFourTupleDisclosure: ['system_config', 'dataset_and_mask', 'model_and_judge', 'cost_and_latency'],
      paperReconstructAntiCheat: 'zero_source_file_read_memory_search_and_ptr_only',
    },
    tracks: tracks.map((t) => ({
      track: t.track,
      questionCount: t.count,
      files: t.files,
      rawSources: t.rawSources,
      summary: t.summary,
    })),
  };

  const manifestDigest = sha256Text(canonicalJson(manifestCore));
  const manifest = {
    ...manifestCore,
    compiledAt: new Date().toISOString(),
    manifestSha256: manifestDigest,
  };

  // Self-check manifest for zero privacy / local-path leaks
  const leakHits = scanPrivacyLeaks(JSON.stringify(manifest));
  if (leakHits.length > 0) {
    throw new Error(`Privacy/local-path leak detected in manifest: ${formatPrivacyLeakSummary(leakHits)}`);
  }

  const manifestPath = path.join(resolvedRoot, 'manifest.v4.json');
  writeJsonPretty(manifestPath, manifest);
  console.log(`\n[v4.0] Compiled exact ${totalQuestions} questions across 6 tracks.`);
  console.log(`[v4.0] Manifest written: ${manifestPath} (manifestSha256=${manifestDigest})`);
  return manifest;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const corpusArg = args.find((a) => a.startsWith('--corpus-root='))?.split('=')[1] || DEFAULT_CORPUS_ROOT;
  const forceDownload = args.includes('--force-download');
  compileV4Benchmark({ corpusRoot: corpusArg, forceDownload }).catch((err) => {
    console.error('[compile-v4-benchmark] FAILED:', err);
    process.exit(1);
  });
}
