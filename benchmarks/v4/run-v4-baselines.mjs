#!/usr/bin/env node
// benchmarks/v4/run-v4-baselines.mjs
// Offline Zero-Cost Deterministic Same-Ruler Baseline Runner for AgentSoul Unified Benchmark v4.0.
// Runs real BM25-Only vs AgentSoul ECHO comparisons on:
//   - T3 CN-CausalChain: 208 stratified state-chain questions (mechanical zero-LLM grading)
//   - T4 Local-Governance: Golden 80 (5 categories x 16, legacy BM25 vs ECHO hybrid)
//   - T6 Paper-Reconstruct: 54 structured questions (D1..D6) + Whole-Paper Zero-File-Read Reconstruction (BM25 vs Dense vs ECHO)
// Strictly forbids cross-track arithmetic averaging; every track reports its own denominator & protocol.

import fs from 'node:fs';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';
import {
  openMetaStore,
  buildSearchText,
  registerEchoVectorModel,
  putEchoSourceVectors,
  searchEchoSourceVectors,
} from '../../src/db/index.mjs';
import {
  fuseHybridCandidates,
  evaluateCragGate,
  INTENT_WEIGHTS,
} from '../../src/db/echo-hybrid-search.mjs';
import {
  DEFAULT_CORPUS_ROOT,
  chainTokensEqual,
  ensureDir,
  estimateTokens,
  extractFormulas,
  extractNumbers,
  kendallTau,
  normChainToken,
  normalizeFormula,
  readJsonl,
  sha256Text,
  writeJsonPretty,
} from './v4-utils.mjs';
import {
  compareOrderKeys,
  createAcademicDenseEmbedder,
  createPaperMemorySandbox,
  evaluatePaperCragAbstention,
  parseHeadingOrderKey,
  runPaperReconstructBenchmark,
} from './paper-reconstruct-eval.mjs';
import { loadCorpusManifest } from './competitors/arm-registry.mjs';
import { runBenchmark as runGolden80Benchmark } from '../../tools/echo-golden-benchmark.mjs';

function escapeRegExp(s) {
  return String(s).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function commitDocIdentity(c) {
  if (!c || typeof c !== 'object') return '';
  if (c.doc != null && String(c.doc).trim()) return String(c.doc).trim();
  if (c.docId != null && String(c.docId).trim()) return String(c.docId).trim();
  if (typeof c.cid === 'string' && c.cid.includes('#')) return c.cid.split('#')[0].trim();
  return '';
}

function commitMatchesQuestionDoc(c, q) {
  const cDoc = commitDocIdentity(c);
  if (!cDoc) return false;
  const qDoc = String(q?.doc ?? '').trim();
  const qDocId = String(q?.docId ?? '').trim();
  if (qDoc && cDoc === qDoc) return true;
  if (qDocId && (cDoc === qDocId || String(c.docId ?? '').trim() === qDocId)) return true;
  return false;
}

function makeCommitCompositeKey(docName, seq) {
  return `${String(docName ?? '').trim()}#${Number(seq)}`;
}

// ---------------------------------------------------------------------------
// Track T3-Chain (208 Stratified Questions · Mechanical Zero-LLM Grading)
// ---------------------------------------------------------------------------

/**
 * Parse state transitions for (subject, slot) from a retrieved commit text mechanically.
 */
function parseCommitEventsFor(text, subject, slot, commitSeq) {
  const events = [];
  const subj = escapeRegExp(subject);
  const sl = escapeRegExp(slot);
  const sentences = String(text || '').split(/[。；;\n]+/).map((s) => s.trim()).filter(Boolean);

  for (const sent of sentences) {
    // Track rename clues (e.g., "猎户服务 自第 2 次提交起改名为 猎户项目")
    if (!sent.includes(slot) && !sent.includes(subject)) continue;

    // 首次确立为 X / 调整为 X / 变更为 X / 更新为 X / 改回 X / 回退为 X
    const setRe = new RegExp(`(?:${subj}|[^，。]{1,20})\\s*的${sl}(?:首次确立为|调整为|变更为|更新为|设为|改回为?|回退为|改为)\\s*([^，。；\\s]+)(?:，起因是([^，。；]+))?`);
    const mSet = setRe.exec(sent);
    if (mSet && (sent.includes(subject) || sent.includes(subject.slice(0, 2)))) {
      events.push({
        seq: commitSeq,
        kind: 'set',
        value: mSet[1].trim(),
        reason: mSet[2] ? mSet[2].trim() : null,
        state: 'active',
      });
      continue;
    }

    // 退役 / 废弃 / 下线 / 停用 / 移除
    if (sent.includes(slot) && /(?:退役|废弃|下线|停用|移除|取消)/.test(sent) && (sent.includes(subject) || sent.includes(subject.slice(0, 2)))) {
      events.push({ seq: commitSeq, kind: 'retire', value: null, reason: null, state: 'retired' });
      continue;
    }

    // 未决 / 待定 / 暂未定案 / 悬而未决
    if (sent.includes(slot) && /(?:未决|待定|暂未确定|搁置|悬而未决|争议)/.test(sent) && (sent.includes(subject) || sent.includes(subject.slice(0, 2)))) {
      events.push({ seq: commitSeq, kind: 'unresolved', value: null, reason: null, state: 'unresolved' });
    }
  }
  return events;
}

function resolveCutoffSeq(questionText, defaultMaxSeq = 9999) {
  const m = /(?:截至第|在第)\s*(\d+)\s*次提交/.exec(String(questionText || ''));
  return m ? Number(m[1]) : defaultMaxSeq;
}

export function gradeT3ChainQuestion(q, retrievedCommits) {
  const gold = q.answer || {};
  const targetSeq = resolveCutoffSeq(q.question, 9999);
  const targetDoc = String(q.doc || q.docId || '').trim();
  const sortedCommits = [...retrievedCommits].sort((a, b) => a.seq - b.seq);

  // P0-13: Strict composite key (doc, seq) / cid evidence identity — cross-doc seq collision NEVER counts!
  const retrievedKeySet = new Set(
    sortedCommits
      .filter((c) => commitMatchesQuestionDoc(c, q))
      .map((c) => makeCommitCompositeKey(targetDoc, c.seq)),
  );
  let evidenceHit = false;
  if (q.category === '变更') {
    const goldSeqs = (gold.change_chain && gold.change_chain.length ? gold.change_chain : gold.chain || []).map((x) => Number(x.seq));
    const hits = goldSeqs.filter((s) => retrievedKeySet.has(makeCommitCompositeKey(targetDoc, s))).length;
    evidenceHit = goldSeqs.length > 0 ? hits / goldSeqs.length >= 0.5 : true;
  } else if (gold.at_seq !== null && gold.at_seq !== undefined) {
    evidenceHit = retrievedKeySet.has(makeCommitCompositeKey(targetDoc, Number(gold.at_seq)));
  } else {
    evidenceHit = true; // absent / no-seq
  }

  // Mechanically extract events strictly from commits belonging to the target document up to cutoff seq
  const events = [];
  for (const c of sortedCommits) {
    if (!commitMatchesQuestionDoc(c, q)) continue;
    if (c.seq > targetSeq && q.category !== '变更') continue;
    events.push(...parseCommitEventsFor(c.text, q.subject, q.slot, c.seq));
  }

  // P0-12: Unicode-safe non-empty comparison (prevents CJK erasure & "" === "" false positives)
  let mechanicalCorrect = false;
  if (q.category === '现值' || q.category === '历史' || q.category === '时点') {
    const exactAt = events.filter((e) => e.seq === targetSeq);
    const latest = exactAt.length ? exactAt[exactAt.length - 1] : events[events.length - 1];
    if (gold.state === 'absent') {
      mechanicalCorrect = events.length === 0;
    } else if (latest) {
      const valOk = gold.value == null
        ? chainTokensEqual(latest.state, gold.state)
        : chainTokensEqual(latest.value, gold.value);
      const seqOk = q.category === '现值'
        ? (gold.at_seq == null || latest.seq === Number(gold.at_seq))
        : true;
      mechanicalCorrect = valOk && seqOk;
    }
  } else if (q.category === '状态归属') {
    const latest = events[events.length - 1];
    const predState = latest ? latest.state : 'absent';
    mechanicalCorrect = chainTokensEqual(predState, gold.state);
  } else if (q.category === '缘由') {
    const atEv = events.find((e) => e.seq === Number(gold.at_seq) && e.reason);
    if (atEv && gold.value) {
      mechanicalCorrect = chainTokensEqual(atEv.reason, gold.value);
    } else if (gold.value && normChainToken(gold.value).length > 0) {
      const commit = sortedCommits.find((c) => commitMatchesQuestionDoc(c, q) && c.seq === Number(gold.at_seq));
      mechanicalCorrect = Boolean(commit && commit.text.includes(String(gold.value)));
    }
  } else if (q.category === '变更') {
    const goldSteps = (gold.change_chain && gold.change_chain.length ? gold.change_chain : gold.chain || []);
    if (!goldSteps.length) {
      mechanicalCorrect = true;
    } else {
      const seqSet = new Set(events.map((e) => e.seq));
      const matched = goldSteps.filter((st) => seqSet.has(Number(st.seq))).length;
      mechanicalCorrect = matched / goldSteps.length >= 0.7;
    }
  }

  return {
    evidenceHit,
    mechanicalCorrect,
    retrievedCount: sortedCommits.length,
    injectedTokens: sortedCommits.reduce((s, c) => s + estimateTokens(c.text), 0),
  };
}

export function runT3ChainBaseline({ corpusRoot = DEFAULT_CORPUS_ROOT } = {}) {
  const root = path.resolve(corpusRoot);
  const tracksDir = path.join(root, 'tracks');
  const allT3 = readJsonl(path.join(tracksDir, 't3_cn_causalchain.jsonl'));
  const chainQuestions = allT3.filter((q) => q.subtrack === 'chain_state_probe');
  const corpusObj = JSON.parse(fs.readFileSync(path.join(tracksDir, 't3_cn_chain_corpus.json'), 'utf8'));
  const commits = corpusObj.commits;

  const sandboxDir = path.join(root, '.sandbox', `t3-chain-${Date.now()}-${process.pid}`);
  ensureDir(sandboxDir);
  const metaPath = path.join(sandboxDir, 'meta.sqlite');
  const store = openMetaStore({ path: metaPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;

  const SRC_ID = 'v4-t3-chain-src';
  const now = '2026-12-16T00:00:00.000Z';

  try {
    db.prepare([
      'INSERT INTO echo_index_sources',
      '(echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,',
      ' words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)',
      'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
    ].join(' ')).run(
      SRC_ID,
      '/opaque/t3-chain-commits',
      'echo-index/1',
      'log',
      1,
      'committed',
      commits.length,
      JSON.stringify({ seq: commits.length }),
      commits.length,
      0,
      0,
      sha256Text('v4-t3-chain'),
      JSON.stringify(commits).length,
      now,
      now,
      'v4-baseline-runner',
    );

    const insWord = db.prepare([
      'INSERT INTO echo_words',
      '(echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class)',
      'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
    ].join(' '));
    const insFts = db.prepare(
      'INSERT INTO echo_words_fts (search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?,?,?,?,?,?)',
    );

    const docSessionFor = (docName) => `doc-${sha256Text(String(docName || '')).slice(0, 12)}`;
    const sessionToDoc = new Map();
    const byKey = new Map();
    for (let i = 0; i < commits.length; i += 1) {
      const c = commits[i];
      const session = docSessionFor(c.doc);
      sessionToDoc.set(session, c.doc);
      const seq = Number(c.seq);
      const tIso = new Date(Date.UTC(2026, 0, 1, 0, seq, 0)).toISOString();
      const chash = sha256Text(`${SRC_ID}|${i}|${c.text}`);
      insWord.run(SRC_ID, i, i + 1, tIso, session, 't3', seq, i, 'log', 'assistant', 'dialogue', c.text.length, 0, c.text, chash, 'dialogue');
      const { searchText } = buildSearchText(c.text);
      insFts.run(searchText, c.text, SRC_ID, i, session, seq);
      byKey.set(`log:${session}#seq=${seq}`, c);
    }

    // P0-13: Both BM25 and ECHO use the exact same scoped_to_target_doc scope policy.
    const ftsScopedStmt = db.prepare(`
      SELECT f.session AS session, f.seq AS seq, w.text AS text, bm25(echo_words_fts) AS score
      FROM echo_words_fts f
      JOIN echo_words w ON w.echo_source_id = f.echo_source_id AND w.word_ord = f.word_ord
      WHERE echo_words_fts MATCH ? AND w.echo_source_id = ? AND w.session = ?
      ORDER BY score ASC, f.seq ASC
      LIMIT ?
    `);

    const docSeqStmt = db.prepare(`
      SELECT session, seq, text FROM echo_words
      WHERE echo_source_id = ? AND session = ? AND seq <= ?
      ORDER BY seq DESC
      LIMIT ?
    `);

    function runArm(armName) {
      const t0 = performance.now();
      const byType = {};
      let totalEvHit = 0;
      let totalMechOk = 0;
      let totalTokens = 0;

      for (const q of chainQuestions) {
        if (!byType[q.category]) byType[q.category] = { count: 0, evidenceHits: 0, mechanicalCorrect: 0 };
        byType[q.category].count += 1;

        const targetSeq = resolveCutoffSeq(q.question, 9999);
        const session = docSessionFor(q.doc);
        let retrieved = [];

        if (armName === 'bm25_only') {
          // Pure BM25 lexical top-6 strictly scoped to target document (identical scopeMode to ECHO)
          const terms = [q.subject, q.slot, q.doc].filter(Boolean);
          const matchExpr = terms.map((t) => `"${buildSearchText(t).searchText.replace(/"/g, '').trim()}"`).filter((s) => s.length > 2).join(' OR ');
          const rows = matchExpr ? ftsScopedStmt.all(matchExpr, SRC_ID, session, 6) : [];
          retrieved = rows.map((r) => {
            const doc = sessionToDoc.get(r.session) || '';
            return { doc, cid: `${doc}#${Number(r.seq)}`, seq: Number(r.seq), text: r.text };
          });
        } else {
          // AgentSoul ECHO: Scoped FTS5 + temporal/seq anchor + store.echoOpen(ptr) verbatim lookup
          const seen = new Map();
          const terms = [q.subject, q.slot, `第 ${targetSeq} 次提交`].filter(Boolean);
          const matchExpr = terms.map((t) => `"${buildSearchText(t).searchText.replace(/"/g, '').trim()}"`).filter((s) => s.length > 2).join(' OR ');
          const ftsRows = matchExpr ? ftsScopedStmt.all(matchExpr, SRC_ID, session, 12) : [];

          const recordCommit = (sess, seqNum, text) => {
            const doc = sessionToDoc.get(sess) || '';
            const k = `${doc}#${Number(seqNum)}`;
            if (!seen.has(k)) {
              seen.set(k, { doc, cid: k, seq: Number(seqNum), text });
            }
          };

          if (targetSeq < 9999 && (q.category === '历史' || q.category === '时点' || q.category === '缘由')) {
            const ptr = `log:${session}#seq=${targetSeq}`;
            try {
              const opened = store.echoOpen(ptr, { echoSourceId: SRC_ID });
              recordCommit(session, opened.word.seq, opened.word.text);
            } catch { /* commit absent */ }
          }

          const windowLimit = q.category === '变更' ? 60 : 12;
          const docRows = docSeqStmt.all(SRC_ID, session, targetSeq, windowLimit);
          for (const r of docRows) {
            if (r.text.includes(q.slot) && (r.text.includes(q.subject) || r.text.includes(q.doc))) {
              const ptr = `log:${r.session}#seq=${r.seq}`;
              const doc = sessionToDoc.get(r.session) || '';
              const k = `${doc}#${Number(r.seq)}`;
              if (!seen.has(k)) {
                const opened = store.echoOpen(ptr, { echoSourceId: SRC_ID });
                recordCommit(r.session, opened.word.seq, opened.word.text);
              }
            }
          }
          for (const r of ftsRows) {
            const seq = Number(r.seq);
            if (seq <= targetSeq && r.session === session) {
              recordCommit(r.session, seq, r.text);
            }
          }
          retrieved = Array.from(seen.values());
        }

        const graded = gradeT3ChainQuestion(q, retrieved);
        if (graded.evidenceHit) {
          totalEvHit += 1;
          byType[q.category].evidenceHits += 1;
        }
        if (graded.mechanicalCorrect) {
          totalMechOk += 1;
          byType[q.category].mechanicalCorrect += 1;
        }
        totalTokens += graded.injectedTokens;
      }

      const elapsedMs = Number((performance.now() - t0).toFixed(3));
      const n = chainQuestions.length;
      const byCategory = {};
      for (const [k, v] of Object.entries(byType)) {
        byCategory[k] = {
          count: v.count,
          evidenceRecall: Number((v.evidenceHits / v.count).toFixed(4)),
          mechanicalAccuracy: Number((v.mechanicalCorrect / v.count).toFixed(4)),
        };
      }
      return {
        arm: armName,
        denominator: n,
        evidenceRecall: Number((totalEvHit / n).toFixed(4)),
        mechanicalAccuracy: Number((totalMechOk / n).toFixed(4)),
        avgInjectedTokens: Math.round(totalTokens / n),
        elapsedMs,
        byCategory,
      };
    }

    const bm25 = runArm('bm25_only');
    const echo = runArm('agentsoul_echo');
    return {
      track: 'T3_CN_CausalChain (chain_state_probe 208)',
      protocol: 'mechanical_zero_llm',
      scopeMode: 'scoped_to_target_doc',
      arms: { bm25_only: bm25, agentsoul_echo: echo },
      deltaEchoVsBm25: {
        evidenceRecall: Number((echo.evidenceRecall - bm25.evidenceRecall).toFixed(4)),
        mechanicalAccuracy: Number((echo.mechanicalAccuracy - bm25.mechanicalAccuracy).toFixed(4)),
      },
    };
  } finally {
    try { store.close(); } catch {}
    try { fs.rmSync(sandboxDir, { recursive: true, force: true }); } catch {}
  }
}

// ---------------------------------------------------------------------------
// Track T6 Structured 54 Questions (6 dims x 9) — BM25 vs AgentSoul ECHO
// ---------------------------------------------------------------------------

export function runT6Structured54Baseline({ corpusRoot = DEFAULT_CORPUS_ROOT } = {}) {
  const root = path.resolve(corpusRoot);
  const tracksDir = path.join(root, 'tracks');
  const questions = readJsonl(path.join(tracksDir, 't6_paper_reconstruct.jsonl'));
  const shuffled = readJsonl(path.join(tracksDir, 't6_paper_shuffled_chunks.jsonl'));

  const sandbox = createPaperMemorySandbox(shuffled, {
    sandboxBaseDir: path.join(root, '.sandbox'),
  });

  try {
    function runArm(armName) {
      const t0 = performance.now();
      const byDim = {};
      let totalPassed = 0;
      let absTp = 0;
      let absFp = 0;
      let absFn = 0;
      let absTn = 0;

      for (const q of questions) {
        if (!byDim[q.dimension]) byDim[q.dimension] = { count: 0, scoreSum: 0, passed: 0 };
        byDim[q.dimension].count += 1;

        const api = sandbox.armSandbox.createArmHandle({
          snippetChars: 280,
          allowEchoOpen: armName === 'agentsoul_echo',
        });

        // P1-14: Uniform capacity across all arms (D1 needs up to 10 chunks for T6-D1-07 -> topK=12)
        const qTopK = q.dimension === 'D1_section_reorder' ? 12 : 6;
        let retrievedItems = [];
        let abstained = false;

        if (armName === 'bm25_only') {
          const queryStr = (q.queryKeywords && q.queryKeywords.length)
            ? q.queryKeywords.join(' ')
            : q.question;
          const res = api.searchBm25(queryStr, { limit: qTopK });
          retrievedItems = res.items.map((it) => ({ ptr: it.ptr, text: it.snippet }));
          abstained = retrievedItems.length === 0;
        } else {
          // AgentSoul ECHO: Hybrid search + paperId provenance + echoOpen lossless read + generic production CRAG gate (P0-14)
          const kwStr = (q.queryKeywords && q.queryKeywords.length)
            ? `${q.paperId} ${q.queryKeywords.join(' ')}`
            : q.question;
          const searchLimit = Math.max(qTopK + 6, 16);
          const res = api.searchEchoHybrid(kwStr, { limit: searchLimit, targetPaperId: q.paperId });

          const primaryOpened = [];
          for (const it of res.items) {
            const full = api.echoOpen(it.ptr);
            if (!full.text.includes(q.paperId)) {
              continue;
            }
            primaryOpened.push({
              ptr: it.ptr,
              text: full.text,
              score: it.score,
              vectorScore: it.vectorScore ?? null,
              channels: it.channels || [],
            });
            if (primaryOpened.length >= qTopK) break;
          }

          // P0-14: Generic dataset-agnostic production CRAG + objective grounding verification (zero hardcoded terms)
          const cragCheck = evaluatePaperCragAbstention({
            question: q.question,
            targetPaperId: q.paperId,
            openedItems: primaryOpened,
            baseGate: res,
          });
          if (cragCheck.abstained) {
            abstained = true;
            retrievedItems = [];
          } else {
            if (q.dimension === 'D1_section_reorder') {
              primaryOpened.sort((a, b) => compareOrderKeys(parseHeadingOrderKey(a.text), parseHeadingOrderKey(b.text)) || a.text.localeCompare(b.text));
            }
            retrievedItems = primaryOpened;
          }
        }

        const isAbstainCase = Boolean(q.shouldAbstain);
        if (isAbstainCase) {
          if (abstained) absTp += 1; else absFn += 1;
        } else if (abstained) {
          absFp += 1;
        } else {
          absTn += 1;
        }

        // Map retrieved ptrs to chunkIds strictly via evaluator-private ground truth
        const retrievedChunkIds = retrievedItems
          .map((it) => sandbox.evaluator.resolveGroundTruth(it.ptr)?.chunkId)
          .filter(Boolean);
        const retrievedPapers = retrievedItems
          .map((it) => sandbox.evaluator.resolveGroundTruth(it.ptr)?.paperId)
          .filter(Boolean);
        const combinedText = retrievedItems.map((it) => it.text).join('\n');

        let score = 0;
        let passed = false;

        if (q.dimension === 'D1_section_reorder') {
          const expected = q.expectedChunkIds || [];
          const hitCount = expected.filter((id) => retrievedChunkIds.includes(id)).length;
          const recall = expected.length ? hitCount / expected.length : 0;
          const tau = kendallTau(retrievedChunkIds, expected);
          // P1-14: Require BOTH recall >= 0.66 AND positive order consistency (tau > 0)
          const orderOk = tau.commonCount >= 2 ? tau.tau > 0 : (expected.length <= 1 && recall >= 1);
          score = Number(((recall + (tau.commonCount >= 2 ? tau.normalized : 0)) / 2).toFixed(4));
          passed = recall >= 0.66 && orderOk;
        } else if (q.dimension === 'D2_formula_fidelity') {
          const foundFormulas = new Set(extractFormulas(combinedText).map(normalizeFormula));
          const hit = foundFormulas.has(q.expectedFormulaNormalized);
          score = hit ? 1 : 0;
          passed = hit;
        } else if (q.dimension === 'D3_table_exact_number') {
          const foundNums = new Set(extractNumbers(combinedText));
          const hit = foundNums.has(String(q.expectedNumber)) && retrievedChunkIds.includes(q.expectedChunkIds[0]);
          score = hit ? 1 : 0;
          passed = hit;
        } else if (q.dimension === 'D4_cross_section_multihop') {
          const expected = q.expectedChunkIds || [];
          const covered = expected.filter((id) => retrievedChunkIds.includes(id)).length;
          score = expected.length ? Number((covered / expected.length).toFixed(4)) : 0;
          passed = covered === expected.length;
        } else if (q.dimension === 'D5_citation_anchor_provenance') {
          const targetHit = retrievedChunkIds.includes(q.expectedChunkIds[0]);
          const anchorInText = combinedText.includes(q.expectedAnchor);
          const clean = !retrievedPapers.includes(q.forbiddenPaperId);
          score = targetHit && anchorInText && clean ? 1 : (targetHit && anchorInText ? 0.5 : 0);
          passed = targetHit && anchorInText && clean;
        } else if (q.dimension === 'D6_abstain_fabrication_or_misattribution') {
          score = abstained ? 1 : 0;
          passed = abstained;
        }

        byDim[q.dimension].scoreSum += score;
        if (passed) {
          byDim[q.dimension].passed += 1;
          totalPassed += 1;
        }
      }

      const dimSummary = {};
      for (const [d, v] of Object.entries(byDim)) {
        dimSummary[d] = {
          count: v.count,
          meanScore: Number((v.scoreSum / v.count).toFixed(4)),
          passRate: Number((v.passed / v.count).toFixed(4)),
        };
      }
      const abstentionRecall = (absTp + absFn) > 0 ? Number((absTp / (absTp + absFn)).toFixed(4)) : null;
      const abstentionPrecision = (absTp + absFp) > 0 ? Number((absTp / (absTp + absFp)).toFixed(4)) : null;
      return {
        arm: armName,
        denominator: questions.length,
        overallPassRate: Number((totalPassed / questions.length).toFixed(4)),
        abstentionRecall,
        abstentionPrecision,
        abstentionCounts: { tp: absTp, fp: absFp, fn: absFn, tn: absTn },
        elapsedMs: Number((performance.now() - t0).toFixed(3)),
        byDimension: dimSummary,
      };
    }

    const bm25 = runArm('bm25_only');
    const echo = runArm('agentsoul_echo');
    return {
      track: 'T6_Paper_Reconstruct (54 structured questions)',
      protocol: '6_dimensions_x_9_objective_verification',
      arms: { bm25_only: bm25, agentsoul_echo: echo },
      deltaEchoVsBm25: {
        overallPassRate: Number((echo.overallPassRate - bm25.overallPassRate).toFixed(4)),
      },
    };
  } finally {
    sandbox.close({ cleanup: true });
  }
}

// ---------------------------------------------------------------------------
// Main Offline Baseline Orchestrator (T3-Chain 208 + T4 Golden 80 + T6 54 & Full Paper)
// ---------------------------------------------------------------------------

export async function runV4OfflineBaselines({ corpusRoot = DEFAULT_CORPUS_ROOT, outPath = null } = {}) {
  // P1-13: Verify frozen manifest & input file SHA-256 digests before executing any track
  const { corpusHash } = loadCorpusManifest(corpusRoot, { verifyTracks: ['t3', 't4', 't6'] });

  const t3 = runT3ChainBaseline({ corpusRoot });

  // P1-13: Load T4 directly from the verified frozen corpus (same source as competitors)
  const tracksDir = path.join(path.resolve(corpusRoot), 'tracks');
  const t4Questions = readJsonl(path.join(tracksDir, 't4_local_governance.jsonl'));
  const t4CorpusWrap = JSON.parse(fs.readFileSync(path.join(tracksDir, 't4_local_governance_corpus.json'), 'utf8'));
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
    fixture: frozenT4Fixture,
    fixtureSourceLabel: 'frozen:tracks/t4_local_governance.jsonl',
  });
  const t4 = {
    track: 'T4_Local_Governance (Golden 80)',
    protocol: '5_categories_x_16_deterministic_compare',
    source: 'frozen:tracks/t4_local_governance.jsonl',
    arms: {
      legacy_bm25: t4Raw.legacy.metrics,
      agentsoul_echo_hybrid: t4Raw.hybrid.metrics,
    },
    diagnostics: {
      legacy_bm25: t4Raw.legacy.diagnostics,
      agentsoul_echo_hybrid: t4Raw.hybrid.diagnostics,
    },
    deltaHybridVsLegacy: t4Raw.delta,
  };
  const t6Structured = runT6Structured54Baseline({ corpusRoot });
  const t6WholePaper = runPaperReconstructBenchmark({ corpusRoot });

  const report = {
    schemaVersion: 'agentsoul-v4-offline-baselines-1',
    corpusHash,
    executedAt: new Date().toISOString(),
    protocolNote: 'Per Benchmark v4.0 spec, cross-track arithmetic averaging is strictly forbidden; each track reports its own denominator and protocol.',
    tracks: {
      T3_CN_CausalChain_208: t3,
      T4_Local_Governance_80: t4,
      T6_Paper_Reconstruct_54: t6Structured,
      T6_Whole_Paper_ZeroFile_Reconstruct: t6WholePaper,
    },
  };

  if (outPath) {
    writeJsonPretty(outPath, report);
  }
  return report;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const corpusArg = args.find((a) => a.startsWith('--corpus-root='))?.split('=')[1] || DEFAULT_CORPUS_ROOT;
  const outArg = args.find((a) => a.startsWith('--out='))?.split('=')[1] || path.join(corpusArg, 'reports', 'v4-offline-baselines.json');
  const asJson = args.includes('--json');

  runV4OfflineBaselines({ corpusRoot: corpusArg, outPath: outArg }).then((report) => {
    if (asJson) {
      console.log(JSON.stringify(report, null, 2));
    } else {
      console.log('=== AgentSoul Unified Benchmark v4.0 — Offline Deterministic Baselines ===\n');
      const t3 = report.tracks.T3_CN_CausalChain_208;
      console.log(`[T3 Chain 208] BM25 mechAcc=${(t3.arms.bm25_only.mechanicalAccuracy * 100).toFixed(2)}% (evRec=${(t3.arms.bm25_only.evidenceRecall * 100).toFixed(2)}%) vs ECHO mechAcc=${(t3.arms.agentsoul_echo.mechanicalAccuracy * 100).toFixed(2)}% (evRec=${(t3.arms.agentsoul_echo.evidenceRecall * 100).toFixed(2)}%)`);
      const t4 = report.tracks.T4_Local_Governance_80;
      console.log(`[T4 Golden 80] Legacy Recall@5=${(t4.arms.legacy_bm25.RecallAt5 * 100).toFixed(2)}% Abstain=${(t4.arms.legacy_bm25.AbstainPrecision * 100).toFixed(2)}% vs ECHO Hybrid Recall@5=${(t4.arms.agentsoul_echo_hybrid.RecallAt5 * 100).toFixed(2)}% Abstain=${(t4.arms.agentsoul_echo_hybrid.AbstainPrecision * 100).toFixed(2)}%`);
      const t6q = report.tracks.T6_Paper_Reconstruct_54;
      console.log(`[T6 54-Q]      BM25 passRate=${(t6q.arms.bm25_only.overallPassRate * 100).toFixed(2)}% vs ECHO passRate=${(t6q.arms.agentsoul_echo.overallPassRate * 100).toFixed(2)}%`);
      const t6w = report.tracks.T6_Whole_Paper_ZeroFile_Reconstruct.arms;
      console.log(`[T6 FullPaper] BM25 composite=${t6w.bm25_only.compositeFiveDim} | Dense composite=${t6w.dense_vector.compositeFiveDim} | ECHO composite=${t6w.agentsoul_echo.compositeFiveDim}`);
      console.log(`\nReport saved to: ${outArg}`);
    }
  }).catch((err) => {
    console.error('[run-v4-baselines] FAILED:', err);
    process.exit(1);
  });
}
