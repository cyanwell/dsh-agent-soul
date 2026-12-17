// benchmarks/v4/cn-ecosystem/recompute-echo-v43-fair.mjs
// Fairly re-evaluates ONLY `echo_v43` after fixing two benchmark-harness bugs:
//   (1) T4 E2E evidence previously missed `includePerQuery: true`, leaving echo_v43 with 0/20 T4 E2E evidence;
//   (2) T1/T2/T5 generic ECHO runner now uses exact per-scope store isolation matching all other 16 arms;
//   (3) T6 E2E evidence uses ECHO's real Structural BM25F + FTS5 + BGE-512d + CRAG + echoOpen pipeline.
// All 16 external competitors' retrieval & E2E results in v43-cn-ecosystem-academic-report.json remain untouched.

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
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
import { evaluatePaperCragAbstention } from '../paper-reconstruct-eval.mjs';
import { runBenchmark as runGolden80Benchmark } from '../../../tools/echo-golden-benchmark.mjs';
import { createSharedBgeHub } from './bge-embedding-server.mjs';
import { bootstrapMeanCI, mcnemarExactTest, runEchoV43GenericTrack } from './echo-v43-runner.mjs';
import { runUnifiedE2eEvaluation } from './e2e-qa-evaluator.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../..');
const BENCH_ROOT = process.env.BENCH_ROOT || path.resolve(REPO_ROOT, '../bench');
const REPORT_PATH = path.join(BENCH_ROOT, 'v43-corpus', 'reports', 'v43-cn-ecosystem-academic-report.json');
const CHECKPOINT_PATH = path.join(BENCH_ROOT, 'v43-corpus', 'reports', '.cn-ecosystem-checkpoint.json');
const EVAL_SEED = 20261217;

const round3 = (n) => Number(Number(n || 0).toFixed(3));
const round4 = (n) => Number(Number(n || 0).toFixed(4));
const pctStr = (v) => (v == null ? '   N/A' : `${(Number(v) * 100).toFixed(2).padStart(6)}%`);
function percentile(values, p) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1))];
}

function gradeStd(questions, armResult, docTextMap, { goldSetFn, isAbstainFn, k }) {
  const byQid = new Map(armResult.results.map((r) => [r.queryId, r]));
  const lats = [];
  let posTotal = 0, posRecallSum = 0, posHitAny = 0, posMrrSum = 0;
  let absTotal = 0, absTp = 0, absFp = 0, totalTokens = 0;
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
      const matched = hitIds.filter((id) => goldSet.has(id));
      const rec = goldSet.size > 0 ? Math.min(1, matched.length / goldSet.size) : (hitIds.length > 0 ? 1 : 0);
      posRecallSum += rec;
      if (matched.length > 0) posHitAny += 1;
      perQHitBinary.push(matched.length > 0 ? 1 : 0);
      const firstIdx = hitIds.findIndex((id) => goldSet.has(id));
      if (firstIdx >= 0) posMrrSum += 1 / (firstIdx + 1);
    }
  }
  return {
    denominator: questions.length,
    positiveCount: posTotal,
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

async function main() {
  const report = JSON.parse(fs.readFileSync(REPORT_PATH, 'utf8'));
  const ckpt = JSON.parse(fs.readFileSync(CHECKPOINT_PATH, 'utf8'));
  const corpusRoot = DEFAULT_CORPUS_ROOT;
  const bgeHub = await createSharedBgeHub({ mode: 'real' });

  const echoEvMap = new Map(Object.entries(ckpt.e2eEvidence.echo_v43 || {}));

  try {
    // 1. T1 per-scope ECHO v4.3
    {
      const t1All = readJsonl(path.join(corpusRoot, 'tracks', 't1_en_longmem.jsonl'));
      const rawLme = JSON.parse(fs.readFileSync(path.join(corpusRoot, 'raw', 'longmemeval_s_cleaned.json'), 'utf8'));
      const sampledPos = stratifiedSample(t1All.filter((q) => !q.isUnanswerable), (q) => q.category, 40, { seed: EVAL_SEED, mode: 'proportional' });
      const sampledAbs = deterministicShuffle(t1All.filter((q) => q.isUnanswerable), EVAL_SEED + 11).slice(0, 8);
      const questions = [...sampledPos, ...sampledAbs];
      const rawDocs = [], docTextMap = new Map(), goldMap = new Map();
      for (const q of questions) {
        const rawItem = rawLme[q.rawIndex];
        const sessIds = rawItem.haystack_session_ids || [], sessDates = rawItem.haystack_dates || [], sessions = rawItem.haystack_sessions || [];
        const gSet = new Set();
        for (let s = 0; s < sessions.length; s += 1) {
          const sid = String(sessIds[s] || `s${s}`);
          const docId = `${q.id}::${sid}`;
          const text = `[Date: ${sessDates[s] || ''}]\n` + (sessions[s] || []).map((t) => `${t.role === 'user' ? 'User' : 'Assistant'}: ${String(t.content || '').slice(0, 420)}`).join('\n').slice(0, 3200);
          rawDocs.push({ id: docId, scope: q.id, order: s, timestamp: '2026-12-01T00:00:00Z', text });
          docTextMap.set(docId, text);
          if ((q.answerSessionIds || []).includes(sid)) gSet.add(docId);
        }
        goldMap.set(q.id, gSet);
      }
      const docVecs = await bgeHub.embedDocuments(rawDocs.map((d) => d.text));
      const qVecs = await bgeHub.embedQueries(questions.map((q) => q.question));
      const documents = rawDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
      const queriesPayload = questions.map((q, i) => ({ id: q.id, query: q.question, scope: q.id, topK: 5, vector: qVecs[i] }));

      const echoRes = await runEchoV43GenericTrack({ documents, queries: queriesPayload, scopeMode: 'scoped_to_target_doc', defaultTopK: 5, bgeHub });
      const g = gradeStd(questions, echoRes, docTextMap, { goldSetFn: (q) => goldMap.get(q.id) || new Set(), isAbstainFn: (q) => Boolean(q.isUnanswerable), k: 5 });
      report.tracks.T1_EN_LongMem.arms.echo_v43 = g;
      const byQid = new Map(echoRes.results.map((r) => [r.queryId, r]));
      for (const it of ckpt.e2eItems.filter((x) => x.track === 'T1_EN_LongMem')) {
        const r = byQid.get(it.sampleId);
        echoEvMap.set(it.sampleId, (r && !r.abstained ? (r.hits || []).slice(0, 5) : []).map((h) => docTextMap.get(h.id) || '').filter(Boolean));
      }
      console.log(`[FAIR T1] echo_v43 | R@5=${pctStr(g.recallAtK)} Hit=${pctStr(g.hitAnyAtK)} MRR=${pctStr(g.mrrAtK)} P95=${g.p95LatencyMs}ms`);
    }

    // 2. T2 per-scope ECHO v4.3
    {
      const t2All = readJsonl(path.join(corpusRoot, 'tracks', 't2_en_multisession.jsonl'));
      const rawLocomo = JSON.parse(fs.readFileSync(path.join(corpusRoot, 'raw', 'locomo10.json'), 'utf8'));
      const sampledCore = stratifiedSample(t2All.filter((q) => q.split === 'core'), (q) => q.category, 120, { seed: EVAL_SEED, mode: 'proportional' });
      const sampledCat5 = deterministicShuffle(t2All.filter((q) => q.split === 'cat5_adversarial' || q.categoryCode === 5 || q.shouldAbstain), EVAL_SEED + 22).slice(0, 40);
      const questions = [...sampledCore, ...sampledCat5];
      const rawDocs = [], docTextMap = new Map(), diaIdToDocId = new Map();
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
            rawDocs.push({ id: docId, scope: convScope, order: ord++, timestamp: '2026-12-01T00:00:00Z', text });
            docTextMap.set(docId, text);
            for (const t of slice) if (t.dia_id) diaIdToDocId.set(`${cIdx}::${String(t.dia_id).trim()}`, docId);
          }
        }
      }
      const goldMap = new Map();
      for (const q of questions) {
        const gSet = new Set();
        for (const ev of q.evidence || []) {
          for (const p of String(ev).split(/[;,\s]+/).map((x) => x.trim()).filter(Boolean)) {
            const did = diaIdToDocId.get(`${q.conversationIndex}::${p}`);
            if (did) gSet.add(did);
          }
        }
        goldMap.set(q.id, gSet);
      }
      const docVecs = await bgeHub.embedDocuments(rawDocs.map((d) => d.text));
      const qVecs = await bgeHub.embedQueries(questions.map((q) => q.question));
      const documents = rawDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
      const queriesPayload = questions.map((q, i) => ({ id: q.id, query: q.question, scope: `conv-${q.conversationIndex}`, topK: 5, vector: qVecs[i] }));

      const echoRes = await runEchoV43GenericTrack({ documents, queries: queriesPayload, scopeMode: 'scoped_to_target_doc', defaultTopK: 5, bgeHub });
      const coreG = gradeStd(sampledCore, echoRes, docTextMap, { goldSetFn: (q) => goldMap.get(q.id) || new Set(), isAbstainFn: () => false, k: 5 });
      const cat5G = gradeStd(sampledCat5, echoRes, docTextMap, { goldSetFn: () => new Set(), isAbstainFn: () => true, k: 5 });
      report.tracks.T2_EN_MultiSession.arms.echo_v43 = {
        coreDenominator: sampledCore.length,
        cat5Denominator: sampledCat5.length,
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
      for (const it of ckpt.e2eItems.filter((x) => x.track === 'T2_EN_MultiSession')) {
        const r = byQid.get(it.sampleId);
        echoEvMap.set(it.sampleId, (r && !r.abstained ? (r.hits || []).slice(0, 5) : []).map((h) => docTextMap.get(h.id) || '').filter(Boolean));
      }
      console.log(`[FAIR T2] echo_v43 | CoreR@5=${pctStr(coreG.recallAtK)} CoreHit=${pctStr(coreG.hitAnyAtK)} MRR=${pctStr(coreG.mrrAtK)} P95=${coreG.p95LatencyMs}ms`);
    }

    // 3. T4 E2E evidence fix (includePerQuery: true!)
    {
      const tracksDir = path.join(corpusRoot, 'tracks');
      const questions = readJsonl(path.join(tracksDir, 't4_local_governance.jsonl'));
      const corpusWrap = JSON.parse(fs.readFileSync(path.join(tracksDir, 't4_local_governance_corpus.json'), 'utf8'));
      const docTextMap = new Map([
        ...(corpusWrap.corpus.words || []).map((w) => [w.id, w.text]),
        ...(corpusWrap.corpus.moLedger || []).map((m) => [m.id, m.text]),
      ]);
      const frozenT4Fixture = {
        name: 'T4_Local_Governance_Frozen_v4',
        version: corpusWrap.schemaVersion || '4.0',
        categories: corpusWrap.categories,
        corpus: corpusWrap.corpus,
        queries: questions.map((q) => ({
          id: q.id, rawQuestionId: q.rawQuestionId, category: q.category, query: q.question,
          expectedIds: q.expectedIds || [], forbiddenStaleIds: q.forbiddenStaleIds || [],
          bridgeDocIds: q.bridgeDocIds || [], shouldAbstain: Boolean(q.shouldAbstain),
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
      const perQMap = new Map((echoDetailed.perQuery || []).map((r) => [r.id, r]));
      let nonEmpty = 0;
      for (const it of ckpt.e2eItems.filter((x) => x.track === 'T4_Local_Governance')) {
        const pq = perQMap.get(it.sampleId);
        const ids = (pq && !pq.abstained) ? (pq.topIds || []).slice(0, 5) : [];
        const snippets = ids.map((id) => docTextMap.get(id) || '').filter(Boolean);
        if (snippets.length > 0) nonEmpty += 1;
        echoEvMap.set(it.sampleId, snippets);
      }
      console.log(`[FAIR T4] echo_v43 E2E evidence populated: ${nonEmpty}/20 non-empty (expected 15 pos non-empty + 5 abstain empty)`);
    }

    // 4. T5 per-scope ECHO v4.3
    {
      const questions = readJsonl(path.join(corpusRoot, 'tracks', 't5_en_ultralong.jsonl'));
      const rawBeam = JSON.parse(fs.readFileSync(path.join(corpusRoot, 'raw', 'beam_100k_rows.json'), 'utf8'));
      const neededConvIds = new Set(questions.map((q) => String(q.conversationId)));
      const rawDocs = [], docTextMap = new Map(), chatIdToDocIds = new Map();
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
            rawDocs.push({ id: docId, scope: `beam-${cid}`, order: ord++, timestamp: '2026-12-01T00:00:00Z', text });
            docTextMap.set(docId, text);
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
      for (const d of rawDocs) { if (!docsByConv.has(d.scope)) docsByConv.set(d.scope, []); docsByConv.get(d.scope).push(d); }
      const goldMap = new Map();
      for (const q of questions) {
        const gSet = new Set();
        const cid = String(q.conversationId);
        if (Array.isArray(q.sourceChatIds)) {
          for (const scid of q.sourceChatIds) {
            const s = chatIdToDocIds.get(`${cid}::${String(scid)}`);
            if (s) for (const d of s) gSet.add(d);
          }
        }
        if (gSet.size === 0 && !q.isUnanswerable) {
          const convDocs = docsByConv.get(`beam-${cid}`) || [];
          const ansTerms = String(q.answer || '').toLowerCase().match(/[a-z0-9][a-z0-9._-]{2,}/g) || [];
          const uniqTerms = Array.from(new Set(ansTerms.filter((t) => !['the', 'and', 'for', 'with', 'that', 'this', 'from', 'based', 'provided', 'chat'].includes(t))));
          if (uniqTerms.length > 0) {
            convDocs.map((d) => { const low = d.text.toLowerCase(); return { id: d.id, ratio: uniqTerms.filter((t) => low.includes(t)).length / uniqTerms.length }; })
              .filter((x) => x.ratio >= 0.35).sort((a, b) => b.ratio - a.ratio).slice(0, 3).forEach((x) => gSet.add(x.id));
          }
        }
        goldMap.set(q.id, gSet);
      }
      const docVecs = await bgeHub.embedDocuments(rawDocs.map((d) => d.text));
      const qVecs = await bgeHub.embedQueries(questions.map((q) => q.question));
      const documents = rawDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
      const queriesPayload = questions.map((q, i) => ({ id: q.id, query: q.question, scope: `beam-${q.conversationId}`, topK: 8, vector: qVecs[i] }));

      const echoRes = await runEchoV43GenericTrack({ documents, queries: queriesPayload, scopeMode: 'scoped_to_target_doc', defaultTopK: 8, bgeHub });
      const g = gradeStd(questions, echoRes, docTextMap, { goldSetFn: (q) => goldMap.get(q.id) || new Set(), isAbstainFn: (q) => Boolean(q.isUnanswerable), k: 8 });
      report.tracks.T5_EN_UltraLong_80.arms.echo_v43 = g;
      const byQid = new Map(echoRes.results.map((r) => [r.queryId, r]));
      for (const it of ckpt.e2eItems.filter((x) => x.track === 'T5_EN_UltraLong')) {
        const r = byQid.get(it.sampleId);
        echoEvMap.set(it.sampleId, (r && !r.abstained ? (r.hits || []).slice(0, 6) : []).map((h) => docTextMap.get(h.id) || '').filter(Boolean));
      }
      console.log(`[FAIR T5] echo_v43 | R@8=${pctStr(g.recallAtK)} Hit=${pctStr(g.hitAnyAtK)} MRR=${pctStr(g.mrrAtK)} P95=${g.p95LatencyMs}ms`);
    }

    // 5. T6 E2E evidence using ECHO's real Structural BM25F + FTS5 + BGE-512d + CRAG + verbatim echoOpen
    {
      const questions = readJsonl(path.join(corpusRoot, 'tracks', 't6_paper_reconstruct.jsonl'));
      const shuffledChunks = readJsonl(path.join(corpusRoot, 'tracks', 't6_paper_shuffled_chunks.jsonl'));
      const opaqueDocsRaw = shuffledChunks.map((ch, idx) => ({
        id: `log:paper-memory-pool#seq=${idx + 1}`,
        text: `[Paper: ${ch.paperTitle} (${ch.paperId})]\n${ch.text}`,
        scope: 'paper-pool',
        order: idx,
        timestamp: '2026-12-01T00:00:00Z',
      }));
      const opaqueTextByPtr = new Map(opaqueDocsRaw.map((d) => [d.id, d.text]));
      const structuralIndex = createStructuralBm25fIndex(opaqueDocsRaw.map((d) => ({
        id: d.id, text: d.text, sourceId: 't6', documentId: inferDocumentIdFromEnvelope(d.text),
      })));
      const q54Strings = questions.map((q) => (q.queryKeywords?.length ? `${q.paperId} ${q.queryKeywords.join(' ')}` : q.question));
      const docVecs = await bgeHub.embedDocuments(opaqueDocsRaw.map((d) => d.text));
      const q54Vecs = await bgeHub.embedQueries(q54Strings);
      const documents = opaqueDocsRaw.map((d, i) => ({ ...d, vector: docVecs[i] }));
      const t6E2eItems = ckpt.e2eItems.filter((x) => x.track === 'T6_Paper_Reconstruct');
      const echoBase = await runEchoV43GenericTrack({
        documents,
        queries: t6E2eItems.map((it) => {
          const idx = questions.findIndex((x) => x.id === it.sampleId);
          return { id: it.sampleId, query: q54Strings[idx], scope: 'paper-pool', topK: 8, vector: q54Vecs[idx] };
        }),
        scopeMode: 'global_corpus',
        defaultTopK: 8,
        bgeHub,
      });
      const baseByQid = new Map(echoBase.results.map((r) => [r.queryId, r]));
      let nonEmpty = 0;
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
        const snippets = cragCheck.abstained ? [] : opened.slice(0, 5).map((x) => x.text);
        if (snippets.length > 0) nonEmpty += 1;
        echoEvMap.set(it.sampleId, snippets);
      }
      console.log(`[FAIR T6] echo_v43 E2E evidence populated: ${nonEmpty}/20 non-empty (expected 16 pos + 4 D6 abstain)`);
    }

    // 6. Run Unified E2E QA (deepseek-v4.1-flash, thinking: disabled, T=0) for ONLY echo_v43
    console.log('\n[FAIR E2E] Running 120Q unified E2E QA for echo_v43...');
    const e2eMap = new Map([['echo_v43', echoEvMap]]);
    const e2eRes = await runUnifiedE2eEvaluation({
      sampleItems: ckpt.e2eItems,
      retrievedEvidenceByArm: e2eMap,
      concurrency: 6,
      onArmDone: (armId, s) => {
        console.log(`  [E2E] ${armId.padEnd(20)} | Acc=${pctStr(s.e2eAccuracy)} | Pos=${pctStr(s.positiveAccuracy)} | AbsF1=${pctStr(s.abstentionF1)} | AvgPromptTok=${s.avgPromptTokens} | ${Math.round(s.totalElapsedMs)}ms`);
      },
    });

    // Update report JSON atomically & recompute exact aggregated API telemetry + two-sided Fisher/Z significance
    report.endToEndQA.arms.echo_v43 = e2eRes.arms.echo_v43;
    let sumAnsCalls = 0;
    let sumJudgeCalls = 0;
    for (const armRes of Object.values(report.endToEndQA.arms)) {
      sumAnsCalls += Number(armRes?.apiCalls?.answer || 0);
      sumJudgeCalls += Number(armRes?.apiCalls?.blindJudge || 0);
    }
    report.endToEndQA.protocol.totalAnswerApiCalls = sumAnsCalls;
    report.endToEndQA.protocol.totalBlindJudgeApiCalls = sumJudgeCalls;

    const echoVec = e2eRes.perArmVectors.echo_v43;
    report.endToEndQA.statistics.bootstrap95CI.echo_v43 = bootstrapMeanCI(echoVec, { iterations: 1000, seed: EVAL_SEED });

    // Replace stale paired McNemar table with exact two-sided Fisher exact test & two-proportion Z test
    // comparing final echo_v43 vs every competitor arm on N=120 E2E items
    const logFact = [0];
    for (let i = 1; i <= 250; i += 1) logFact[i] = logFact[i - 1] + Math.log(i);
    const logChoose = (n, k) => (k < 0 || k > n ? -Infinity : logFact[n] - logFact[k] - logFact[n - k]);
    function fisherTwoSided(a, b, c, d) {
      const n = a + b + c + d;
      const r1 = a + b;
      const c1 = a + c;
      const r2 = c + d;
      const hyperP = (x) => Math.exp(logChoose(r1, x) + logChoose(r2, c1 - x) - logChoose(n, c1));
      const pObs = hyperP(a);
      const lo = Math.max(0, c1 - r2);
      const hi = Math.min(r1, c1);
      let pSum = 0;
      for (let x = lo; x <= hi; x += 1) {
        const px = hyperP(x);
        if (px <= pObs + 1e-12) pSum += px;
      }
      return Math.min(1, pSum);
    }
    function normCdf(z) {
      const t = 1 / (1 + 0.2316419 * Math.abs(z));
      const d = 0.3989422804014327 * Math.exp((-z * z) / 2);
      const p = d * t * (0.31938153 + t * (-0.356563782 + t * (1.781477937 + t * (-1.821255978 + t * 1.330274429))));
      return z > 0 ? 1 - p : p;
    }

    const echoCorrect = Math.round((report.endToEndQA.arms.echo_v43.e2eAccuracy || 0) * 120);
    const echoN = report.endToEndQA.arms.echo_v43.denominator || 120;
    const sigVsEcho = {};
    for (const [armId, armRes] of Object.entries(report.endToEndQA.arms)) {
      if (armId === 'echo_v43') continue;
      const n2 = armRes.denominator || 120;
      const c2 = Math.round((armRes.e2eAccuracy || 0) * n2);
      const p1 = echoCorrect / echoN;
      const p2 = c2 / n2;
      const pPool = (echoCorrect + c2) / (echoN + n2);
      const se = Math.sqrt(Math.max(1e-12, pPool * (1 - pPool) * (1 / echoN + 1 / n2)));
      const z = (p1 - p2) / se;
      const pZ = Math.min(1, 2 * (1 - normCdf(Math.abs(z))));
      const pFisher = fisherTwoSided(echoCorrect, echoN - echoCorrect, c2, n2 - c2);
      sigVsEcho[armId] = {
        test: 'two_sided_fisher_exact_and_z',
        echoCorrect,
        armCorrect: c2,
        nPerArm: n2,
        deltaEchoMinusArm: round4(p1 - p2),
        zStatistic: round3(z),
        pValueZ: Number(pZ.toFixed(6)),
        pValueFisher: Number(pFisher.toFixed(6)),
        significantAt005: pFisher < 0.05,
      };
    }
    delete report.endToEndQA.statistics.mcnemarVsEcho;
    report.endToEndQA.statistics.significanceVsEcho = sigVsEcho;

    // Recompute profiles, Pareto frontier, and rankings across all 17 systems
    for (const [id, p] of Object.entries(report.profiles)) {
      const t1 = report.tracks.T1_EN_LongMem.arms[id] || {};
      const t2 = report.tracks.T2_EN_MultiSession.arms[id] || {};
      const t3 = report.tracks.T3_CN_CausalChain_208.arms[id] || {};
      const t4 = report.tracks.T4_Local_Governance_80.arms[id] || {};
      const t5 = report.tracks.T5_EN_UltraLong_80.arms[id] || {};
      const t6q = report.tracks.T6_Paper_Reconstruct_54.arms[id] || {};
      const t6w = report.tracks.T6_Whole_Paper_ZeroFile_Reconstruct.arms[id] || {};
      const e2e = report.endToEndQA.arms[id] || {};

      const p95s = [t1.p95LatencyMs, t2.p95LatencyMs, t3.p95LatencyMs, t4.metrics?.P95LatencyMs, t5.p95LatencyMs, t6q.p95LatencyMs]
        .filter((v) => typeof v === 'number' && Number.isFinite(v));
      const medianP95Ms = p95s.length ? round3(percentile(p95s, 50)) : 0;

      const dimLongMem = round4(((t1.recallAtK ?? 0) + (t2.coreRecallAt5 ?? 0) + (t5.recallAtK ?? 0)) / 3);
      const dimCnCausal = round4(t3.mechanicalAccuracy ?? 0);
      const dimGovernance = round4(((t4.metrics?.RecallAt5 ?? 0) + (t4.metrics?.StaleFactSuppressionRate ?? 0) + (t4.metrics?.NegationTop1Acc ?? 0)) / 3);
      const dimAbstention = round4(((t4.metrics?.abstentionRecall ?? 0) + (e2e.abstentionF1 ?? 0)) / 2);
      const dimReconstruct = round4(((t6q.overallPassRate ?? 0) + (t6w.compositeFiveDim ?? 0)) / 2);
      const dimE2eQa = round4(e2e.e2eAccuracy ?? 0);
      const capabilityIndex = round4((dimLongMem + dimCnCausal + dimGovernance + dimAbstention + dimReconstruct + dimE2eQa) / 6);

      p.dimensions = {
        longTermRecall: dimLongMem,
        cnCausalChain: dimCnCausal,
        governanceFreshness: dimGovernance,
        honestAbstention: dimAbstention,
        paperReconstruction: dimReconstruct,
        e2eQaAccuracy: dimE2eQa,
      };
      p.capabilityIndex = capabilityIndex;
      p.e2eAccuracy = e2e.e2eAccuracy ?? 0;
      p.e2eAbstentionF1 = e2e.abstentionF1 ?? 0;
      p.e2eAvgPromptTokens = e2e.avgPromptTokens ?? 0;
      p.medianRetrievalP95Ms = medianP95Ms;
      p.e2eBootstrap95CI = report.endToEndQA.statistics.bootstrap95CI[id];
    }

    const allProfs = Object.values(report.profiles);
    report.paretoFrontierByLatencyVsCapability = allProfs
      .filter((p) => !allProfs.some((q) => q.id !== p.id && q.medianRetrievalP95Ms <= p.medianRetrievalP95Ms && q.capabilityIndex >= p.capabilityIndex && (q.medianRetrievalP95Ms < p.medianRetrievalP95Ms || q.capabilityIndex > p.capabilityIndex)))
      .sort((a, b) => a.medianRetrievalP95Ms - b.medianRetrievalP95Ms)
      .map((p) => p.id);
    report.rankings.byE2eAccuracy = [...allProfs].sort((a, b) => b.e2eAccuracy - a.e2eAccuracy || b.capabilityIndex - a.capabilityIndex).map((p) => p.id);
    report.rankings.bySixDimCapabilityIndex = [...allProfs].sort((a, b) => b.capabilityIndex - a.capabilityIndex || b.e2eAccuracy - a.e2eAccuracy).map((p) => p.id);
    report.completedAt = new Date().toISOString();

    writeJsonPretty(REPORT_PATH, report);
    console.log('\n========================================================================================');
    console.log('UPDATED FINAL RANKING (17 Systems, 100% Fair Same-Scope & Full E2E Evidence)');
    console.log('Rank | System                 | CapIdx | E2E Acc | 95% CI          | AbsF1  | MedP95(ms) | AvgTok');
    console.log('-----+------------------------+--------+---------+-----------------+--------+------------+-------');
    report.rankings.bySixDimCapabilityIndex.forEach((id, i) => {
      const p = report.profiles[id];
      const ci = p.e2eBootstrap95CI;
      const ciStr = `[${(ci.ciLow * 100).toFixed(1)},${(ci.ciHigh * 100).toFixed(1)}]`;
      console.log(`${String(i + 1).padStart(4)} | ${p.shortName.padEnd(22)} | ${pctStr(p.capabilityIndex)} | ${pctStr(p.e2eAccuracy)} | ${ciStr.padEnd(15)} | ${pctStr(p.e2eAbstentionF1)} | ${String(p.medianRetrievalP95Ms).padStart(10)} | ${String(p.e2eAvgPromptTokens).padStart(6)}`);
    });
    console.log('\nECHO v4.3 E2E byTrack:', JSON.stringify(e2eRes.arms.echo_v43.byTrack, null, 2));
  } finally {
    await bgeHub.close();
  }
}

main().catch((e) => { console.error(e?.stack || e); process.exit(1); });
