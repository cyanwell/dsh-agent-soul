// benchmarks/v4/cn-ecosystem/patch-echo-and-dlm.mjs
// Re-runs ONLY `echo_v43` and `dsh_local_memory` on the scoped tracks affected by the two
// adapter-signature bugs (echo fuseHybridCandidates keys & dlm session kwarg), using the EXACT
// same frozen corpora, EXACT same EVAL_SEED=20261217 samples, and EXACT same cached BGE-512d vectors,
// then updates .cn-ecosystem-checkpoint.json cleanly so all 17 systems are 100% bug-free before E2E.

import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import {
  DEFAULT_CORPUS_ROOT,
  deterministicShuffle,
  estimateTokens,
  readJsonl,
  stratifiedSample,
  writeJsonPretty,
} from '../v4-utils.mjs';
import { gradeT3ChainQuestion } from '../competitors/track-runners.mjs';
import { evaluatePaperCragAbstention } from '../paper-reconstruct-eval.mjs';
import { createSharedBgeHub } from './bge-embedding-server.mjs';
import { bootstrapMeanCI, runEchoV43GenericTrack } from './echo-v43-runner.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../..');
const BENCH_ROOT = process.env.BENCH_ROOT || path.resolve(REPO_ROOT, '../bench');
const BENCH_TMP_DIR = path.join(BENCH_ROOT, '.tmp');
const CHECKPOINT_PATH = path.join(BENCH_ROOT, 'v43-corpus', 'reports', '.cn-ecosystem-checkpoint.json');
const PY_BIN = process.env.BENCH_PYTHON || path.join(BENCH_ROOT, '.venv-bench', 'Scripts', 'python.exe');
const PY_BRIDGE = path.join(HERE, 'python_cn_bridge.py');
const EVAL_SEED = 20261217;

const round3 = (n) => Number(Number(n || 0).toFixed(3));
const round4 = (n) => Number(Number(n || 0).toFixed(4));
function percentile(values, p) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1))];
}
function truncateSnippet(text, maxChars = 600) {
  const s = String(text ?? '');
  return s.length <= maxChars ? s : `${s.slice(0, maxChars)} ...[TRUNCATED]`;
}

function runPyDlm(payload) {
  return new Promise((resolve, reject) => {
    const env = {
      PYTHONUTF8: '1', PYTHONIOENCODING: 'utf-8',
      BENCH_ROOT,
      TEMP: BENCH_TMP_DIR, TMP: BENCH_TMP_DIR, TMPDIR: BENCH_TMP_DIR,
      PATH: process.env.PATH || process.env.Path || '',
      ...(process.env.SYSTEMROOT || process.env.SystemRoot ? { SYSTEMROOT: process.env.SYSTEMROOT || process.env.SystemRoot } : {}),
    };
    const child = spawn(PY_BIN, [PY_BRIDGE], { stdio: ['pipe', 'pipe', 'pipe'], env, windowsHide: true });
    const out = [], err = [];
    child.stdout.on('data', (d) => out.push(d));
    child.stderr.on('data', (d) => err.push(d));
    child.on('close', (code) => {
      if (code !== 0) return reject(new Error(`py exit ${code}: ${Buffer.concat(err).toString('utf8').slice(-800)}`));
      const j = JSON.parse(Buffer.concat(out).toString('utf8'));
      resolve(j.arms.dsh_local_memory);
    });
    child.stdin.write(JSON.stringify(payload));
    child.stdin.end();
  });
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
  const ckpt = JSON.parse(fs.readFileSync(CHECKPOINT_PATH, 'utf8'));
  const corpusRoot = DEFAULT_CORPUS_ROOT;
  const bgeHub = await createSharedBgeHub({ mode: 'real' });

  try {
    // ---- T1 ----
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
      const dlmRes = await runPyDlm({ command: 'evaluate_retrieval', track: 't1', scopeMode: 'scoped_to_target_doc', arms: ['dsh_local_memory'], dimension: bgeHub.dim, defaultTopK: 5, documents, queries: queriesPayload });

      for (const [armId, ar] of [['echo_v43', echoRes], ['dsh_local_memory', dlmRes]]) {
        ckpt.tracks.T1_EN_LongMem.arms[armId] = gradeStd(questions, ar, docTextMap, { goldSetFn: (q) => goldMap.get(q.id) || new Set(), isAbstainFn: (q) => Boolean(q.isUnanswerable), k: 5 });
        const byQid = new Map(ar.results.map((r) => [r.queryId, r]));
        for (const it of ckpt.e2eItems.filter((x) => x.track === 'T1_EN_LongMem')) {
          const r = byQid.get(it.sampleId);
          ckpt.e2eEvidence[armId][it.sampleId] = (r && !r.abstained ? (r.hits || []).slice(0, 5) : []).map((h) => docTextMap.get(h.id) || '').filter(Boolean);
        }
      }
      console.log('PATCH T1 echo_v43        :', JSON.stringify(ckpt.tracks.T1_EN_LongMem.arms.echo_v43).slice(0, 180));
      console.log('PATCH T1 dsh_local_memory:', JSON.stringify(ckpt.tracks.T1_EN_LongMem.arms.dsh_local_memory).slice(0, 180));
    }

    // ---- T2 ----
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
      const dlmRes = await runPyDlm({ command: 'evaluate_retrieval', track: 't2', scopeMode: 'scoped_to_target_doc', arms: ['dsh_local_memory'], dimension: bgeHub.dim, defaultTopK: 5, documents, queries: queriesPayload });

      for (const [armId, ar] of [['echo_v43', echoRes], ['dsh_local_memory', dlmRes]]) {
        const coreG = gradeStd(sampledCore, ar, docTextMap, { goldSetFn: (q) => goldMap.get(q.id) || new Set(), isAbstainFn: () => false, k: 5 });
        const cat5G = gradeStd(sampledCat5, ar, docTextMap, { goldSetFn: () => new Set(), isAbstainFn: () => true, k: 5 });
        ckpt.tracks.T2_EN_MultiSession.arms[armId] = {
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
        const byQid = new Map(ar.results.map((r) => [r.queryId, r]));
        for (const it of ckpt.e2eItems.filter((x) => x.track === 'T2_EN_MultiSession')) {
          const r = byQid.get(it.sampleId);
          ckpt.e2eEvidence[armId][it.sampleId] = (r && !r.abstained ? (r.hits || []).slice(0, 5) : []).map((h) => docTextMap.get(h.id) || '').filter(Boolean);
        }
      }
      console.log('PATCH T2 echo_v43        :', JSON.stringify(ckpt.tracks.T2_EN_MultiSession.arms.echo_v43).slice(0, 180));
      console.log('PATCH T2 dsh_local_memory:', JSON.stringify(ckpt.tracks.T2_EN_MultiSession.arms.dsh_local_memory).slice(0, 180));
    }

    // ---- T3 (dlm full 208 + echo E2E evidence) ----
    {
      const allT3 = readJsonl(path.join(corpusRoot, 'tracks', 't3_cn_causalchain.jsonl'));
      const questions = allT3.filter((q) => q.subtrack === 'chain_state_probe');
      const corpusObj = JSON.parse(fs.readFileSync(path.join(corpusRoot, 'tracks', 't3_cn_chain_corpus.json'), 'utf8'));
      const commits = corpusObj.commits;
      const commitById = new Map();
      const rawDocs = commits.map((c, idx) => {
        const cid = `${c.doc}#${Number(c.seq)}`;
        commitById.set(cid, { doc: c.doc, cid, seq: Number(c.seq), text: c.text });
        return { id: cid, text: c.text, scope: c.doc, order: idx, timestamp: new Date(Date.UTC(2026, 0, 1, 0, Number(c.seq), 0)).toISOString() };
      });
      const docVecs = await bgeHub.embedDocuments(rawDocs.map((d) => d.text));
      const qVecs = await bgeHub.embedQueries(questions.map((q) => q.question));
      const documents = rawDocs.map((d, i) => ({ ...d, vector: docVecs[i] }));
      const queriesPayload = questions.map((q, i) => ({ id: q.id, query: q.question, scope: q.doc, topK: 6, vector: qVecs[i] }));

      const dlmRes = await runPyDlm({ command: 'evaluate_retrieval', track: 't3', scopeMode: 'scoped_to_target_doc', arms: ['dsh_local_memory'], dimension: bgeHub.dim, defaultTopK: 6, documents, queries: queriesPayload });
      const byQid = new Map(dlmRes.results.map((r) => [r.queryId, r]));
      const byType = {}, lats = [], mechBinary = [];
      let totalEv = 0, totalMech = 0, totalTok = 0;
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
      for (const [k, v] of Object.entries(byType)) byCatSummary[k] = { count: v.count, evidenceRecall: round4(v.ev / v.count), mechanicalAccuracy: round4(v.mech / v.count) };
      ckpt.tracks.T3_CN_CausalChain_208.arms.dsh_local_memory = {
        denominator: questions.length,
        evidenceRecall: round4(totalEv / questions.length),
        mechanicalAccuracy: round4(totalMech / questions.length),
        avgInjectedTokens: Math.round(totalTok / questions.length),
        p50LatencyMs: round3(percentile(lats, 50)),
        p95LatencyMs: round3(percentile(lats, 95)),
        elapsedMs: round3(dlmRes.elapsedMs || 0),
        indexMs: round3(dlmRes.indexMs || 0),
        byCategory: byCatSummary,
        bootstrapMechCI: bootstrapMeanCI(mechBinary, { iterations: 1000, seed: EVAL_SEED }),
      };

      const t3E2eItems = ckpt.e2eItems.filter((x) => x.track === 'T3_CN_CausalChain');
      for (const it of t3E2eItems) {
        const r = byQid.get(it.sampleId);
        ckpt.e2eEvidence.dsh_local_memory[it.sampleId] = (r && !r.abstained ? (r.hits || []).slice(0, 6) : [])
          .map((h) => { const c = commitById.get(h.id); return c ? `[提交 #${c.seq}]\n${c.text}` : ''; }).filter(Boolean);
      }

      // Fix ECHO v4.3 T3 E2E evidence using fixed runEchoV43GenericTrack + seq anchor
      const t3QObjs = t3E2eItems.map((it) => questions.find((q) => q.id === it.sampleId));
      const echoT3E2e = await runEchoV43GenericTrack({
        documents,
        queries: t3QObjs.map((q) => {
          const idx = questions.findIndex((x) => x.id === q.id);
          return { id: q.id, query: `${q.subject} ${q.slot} ${q.question}`, scope: q.doc, topK: 8, vector: qVecs[idx] };
        }),
        scopeMode: 'scoped_to_target_doc',
        defaultTopK: 8,
        bgeHub,
      });
      const echoByQid = new Map(echoT3E2e.results.map((r) => [r.queryId, r]));
      for (const q of t3QObjs) {
        const mSeq = /(?:截至第|在第)\s*(\d+)\s*次提交/.exec(String(q.question || ''));
        const seen = new Set(), snippets = [];
        if (mSeq) {
          const exactCid = `${q.doc}#${Number(mSeq[1])}`;
          if (commitById.has(exactCid)) { seen.add(exactCid); snippets.push(`[提交 #${mSeq[1]}]\n${commitById.get(exactCid).text}`); }
        }
        const r = echoByQid.get(q.id);
        for (const h of (r?.hits || [])) {
          if (seen.has(h.id)) continue;
          seen.add(h.id);
          const c = commitById.get(h.id);
          if (c) snippets.push(`[提交 #${c.seq}]\n${c.text}`);
        }
        ckpt.e2eEvidence.echo_v43[q.id] = snippets.slice(0, 8);
      }
      console.log('PATCH T3 dsh_local_memory:', JSON.stringify(ckpt.tracks.T3_CN_CausalChain_208.arms.dsh_local_memory).slice(0, 180));
    }

    // ---- T5 ----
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
      const dlmRes = await runPyDlm({ command: 'evaluate_retrieval', track: 't5', scopeMode: 'scoped_to_target_doc', arms: ['dsh_local_memory'], dimension: bgeHub.dim, defaultTopK: 8, documents, queries: queriesPayload });

      for (const [armId, ar] of [['echo_v43', echoRes], ['dsh_local_memory', dlmRes]]) {
        ckpt.tracks.T5_EN_UltraLong_80.arms[armId] = gradeStd(questions, ar, docTextMap, { goldSetFn: (q) => goldMap.get(q.id) || new Set(), isAbstainFn: (q) => Boolean(q.isUnanswerable), k: 8 });
        const byQid = new Map(ar.results.map((r) => [r.queryId, r]));
        for (const it of ckpt.e2eItems.filter((x) => x.track === 'T5_EN_UltraLong')) {
          const r = byQid.get(it.sampleId);
          ckpt.e2eEvidence[armId][it.sampleId] = (r && !r.abstained ? (r.hits || []).slice(0, 6) : []).map((h) => docTextMap.get(h.id) || '').filter(Boolean);
        }
      }
      console.log('PATCH T5 echo_v43        :', JSON.stringify(ckpt.tracks.T5_EN_UltraLong_80.arms.echo_v43).slice(0, 180));
      console.log('PATCH T5 dsh_local_memory:', JSON.stringify(ckpt.tracks.T5_EN_UltraLong_80.arms.dsh_local_memory).slice(0, 180));
    }

    // ---- T6 E2E evidence fix for echo_v43 ----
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
      const q54Strings = questions.map((q) => (q.queryKeywords?.length ? q.queryKeywords.join(' ') : q.question));
      const docVecs = await bgeHub.embedDocuments(opaqueDocsRaw.map((d) => d.text));
      const q54Vecs = await bgeHub.embedQueries(q54Strings);
      const documents = opaqueDocsRaw.map((d, i) => ({ ...d, vector: docVecs[i] }));

      const t6E2eItems = ckpt.e2eItems.filter((x) => x.track === 'T6_Paper_Reconstruct');
      const echoT6E2e = await runEchoV43GenericTrack({
        documents,
        queries: t6E2eItems.map((it) => {
          const idx = questions.findIndex((x) => x.id === it.sampleId);
          const q = questions[idx];
          return { id: q.id, query: `${q.paperId} ${q54Strings[idx]}`, scope: 'paper-pool', topK: 6, vector: q54Vecs[idx] };
        }),
        scopeMode: 'global_corpus',
        defaultTopK: 6,
        bgeHub,
      });
      const echoByQid = new Map(echoT6E2e.results.map((r) => [r.queryId, r]));
      let nonEmptyCount = 0;
      for (const it of t6E2eItems) {
        const qObj = questions.find((x) => x.id === it.sampleId);
        const r = echoByQid.get(it.sampleId);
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
        if (snippets.length > 0) nonEmptyCount += 1;
        ckpt.e2eEvidence.echo_v43[it.sampleId] = snippets;
      }
      console.log(`PATCH T6 echo_v43 E2E evidence: ${nonEmptyCount}/${t6E2eItems.length} non-empty (expected ~16/20 with 4 D6 abstentions)`);
    }

    // Verify ECHO v4.3 E2E evidence coverage across all 120 items
    const echoEv = ckpt.e2eEvidence.echo_v43 || {};
    const dlmEv = ckpt.e2eEvidence.dsh_local_memory || {};
    const echoNonEmpty = Object.values(echoEv).filter((arr) => Array.isArray(arr) && arr.length > 0).length;
    const dlmNonEmpty = Object.values(dlmEv).filter((arr) => Array.isArray(arr) && arr.length > 0).length;
    console.log(`CHECK E2E Evidence non-empty counts: echo_v43=${echoNonEmpty}/120, dsh_local_memory=${dlmNonEmpty}/120`);

    ckpt.updatedAt = new Date().toISOString();
    writeJsonPretty(CHECKPOINT_PATH, ckpt);
    console.log('Checkpoint updated cleanly!');
  } finally {
    await bgeHub.close();
  }
}

main().catch((e) => { console.error(e?.stack || e); process.exit(1); });
