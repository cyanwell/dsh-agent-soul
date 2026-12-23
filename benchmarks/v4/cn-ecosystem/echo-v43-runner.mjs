// benchmarks/v4/cn-ecosystem/echo-v43-runner.mjs
// Live AgentSoul ECHO v4.3 executor for T1/T2/T5 (using production ECHO SQLite/FTS5/Vector/
// classifyQueryIntent/fuseHybridCandidates/evaluateCragGate/echoOpen primitives)
// + statistical helpers (Bootstrap 95% CI, exact two-sided McNemar test).
// Strictly matches the exact per-scope isolation policy used by all other 16 systems on scoped tracks.

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';
import {
  openMetaStore,
  buildSearchText,
  registerEchoVectorModel,
  putEchoSourceVectors,
  searchEchoSourceVectors,
} from '../../../src/db/index.mjs';
import {
  classifyQueryIntent,
  fuseHybridCandidates,
  evaluateTextOverlap,
  evaluateCragGate,
  INTENT_WEIGHTS,
} from '../../../src/db/echo-hybrid-search.mjs';
import { EXTENDED_EN_STOP_WORDS, scoreDualFieldBm25f } from '../../../src/db/echo-adaptive-fusion.mjs';
import { extractTemporalQuerySpec, filterByOrdinalVisibility } from '../../../src/db/echo-temporal.mjs';
import { compileEvidenceQuery, planVectorUse } from '../../../src/memory/echo-evidence-policy.mjs';
import { sha256Text, mulberry32 } from '../v4-utils.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../..');
const BENCH_ROOT = process.env.BENCH_ROOT || path.resolve(REPO_ROOT, '../bench');
const WORK_TMP_ROOT = path.join(BENCH_ROOT, '.tmp', 'cn-echo-runs');

function round3(n) { return Number(Number(n || 0).toFixed(3)); }
function round4(n) { return Number(Number(n || 0).toFixed(4)); }

function buildFtsOrQuery(queryText) {
  const s = String(queryText ?? '');
  const terms = [];
  for (const m of s.matchAll(/[A-Za-z0-9][A-Za-z0-9._:/-]{1,}/g)) {
    const low = m[0].toLowerCase();
    if (!EXTENDED_EN_STOP_WORDS.has(low) && low.length >= 2) terms.push(low);
  }
  for (const m of s.matchAll(/[\u4e00-\u9fff]{2,}/g)) {
    const run = m[0];
    if (run.length <= 4) terms.push(run);
    else {
      for (let i = 0; i < run.length - 1; i += 1) {
        terms.push(run.slice(i, i + 2));
      }
    }
  }
  const uniq = Array.from(new Set(terms));
  if (!uniq.length) return null;
  return uniq.map((t) => `"${t.replace(/"/g, '')}"`).join(' OR ');
}

/**
 * Run live AgentSoul ECHO v4.3 engine (SQLite + FTS5 + BGE-512d Vector + Intent RRF + CRAG + echoOpen)
 * with exact per-scope store isolation matching all competing systems on scoped tracks.
 */
export async function runEchoV43GenericTrack({
  documents,
  queries,
  scopeMode = 'global_corpus',
  defaultTopK = 6,
  bgeHub,
  evidenceRoute = 'adaptive',
  replayLegacyThresholds = false,
  scoreEngine = null,
}) {
  const fuse = scoreEngine?.fuseHybridCandidates ?? fuseHybridCandidates;
  const gate = scoreEngine?.evaluateCragGate ?? evaluateCragGate;
  fs.mkdirSync(WORK_TMP_ROOT, { recursive: true });
  const runDir = path.join(WORK_TMP_ROOT, `echo-${Date.now()}-${crypto.randomBytes(4).toString('hex')}`);
  fs.mkdirSync(runDir, { recursive: true });
  const scoped = scopeMode === 'scoped_to_target_doc';

  const t0 = performance.now();
  const openedStores = [];
  const SRC_ID = 'cn-eco-echo-v43';
  const now = '2026-12-17T00:00:00.000Z';

  try {
    const byScope = new Map();
    for (const d of documents) {
      const sc = scoped ? String(d.scope || 'global') : 'global';
      if (!byScope.has(sc)) byScope.set(sc, []);
      byScope.get(sc).push(d);
    }

    const scopeCtx = new Map();
    let scIdx = 0;
    for (const [sc, docs] of byScope.entries()) {
      const metaPath = path.join(runDir, `meta_${scIdx++}.sqlite`);
      const store = openMetaStore({ path: metaPath, mode: 'readwrite' });
      store.migrate();
      openedStores.push(store);
      const db = store.db;

      db.prepare([
        'INSERT INTO echo_index_sources',
        '(echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,',
        ' words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)',
        'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
      ].join(' ')).run(
        SRC_ID, '/opaque/cn-eco-pool', 'echo-index/1', 'log', 1, 'committed',
        docs.length, JSON.stringify({ seq: docs.length }), docs.length, 0, 0,
        sha256Text(`cn-eco-${scIdx}`), docs.reduce((s, d) => s + String(d.text || '').length, 0),
        now, now, 'cn-ecosystem-bench',
      );

      const insWord = db.prepare([
        'INSERT INTO echo_words',
        '(echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class)',
        'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
      ].join(' '));
      const insFts = db.prepare(
        'INSERT INTO echo_words_fts (search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?,?,?,?,?,?)',
      );

      const ptrToDocId = new Map();
      const textByPtr = new Map();
      const vectorRows = [];

      db.exec('BEGIN');
      for (let i = 0; i < docs.length; i += 1) {
        const d = docs[i];
        const seq = i + 1;
        const body = String(d.text || '');
        const chash = sha256Text(`${SRC_ID}|${i}|${body}`);
        const tIso = d.timestamp || new Date(Date.UTC(2026, 0, 1, 0, i, 0)).toISOString();
        insWord.run(SRC_ID, i, seq, tIso, 's0', 'bench', seq, i, 'log', 'assistant', 'dialogue', body.length, 0, body, chash, 'dialogue');
        const { searchText } = buildSearchText(body);
        insFts.run(searchText, body, SRC_ID, i, 's0', seq);
        const ptr = `log:s0#seq=${seq}`;
        ptrToDocId.set(ptr, d.id);
        textByPtr.set(ptr, body);
        if (d.vector) {
          vectorRows.push({ wordOrd: i, contentHash: chash, vector: Float32Array.from(d.vector) });
        }
      }
      db.exec('COMMIT');

      const regModel = registerEchoVectorModel(db, bgeHub.shared.modelSpec, { preferMetaOnly: true });
      if (vectorRows.length > 0) {
        putEchoSourceVectors(db, SRC_ID, bgeHub.shared.modelSpec, vectorRows, {
          mode: 'replace',
          preferMetaOnly: true,
        });
      }

      const ftsStmt = db.prepare(`
        SELECT f.session AS session, f.seq AS seq, f.word_ord AS word_ord, w.text AS text, bm25(echo_words_fts) AS score
        FROM echo_words_fts f
        JOIN echo_words w ON w.echo_source_id = f.echo_source_id AND w.word_ord = f.word_ord
        WHERE echo_words_fts MATCH ? AND f.echo_source_id = ?
        ORDER BY score ASC, f.word_ord ASC
        LIMIT ?
      `);

      scopeCtx.set(sc, { store, db, regModel, ptrToDocId, textByPtr, ftsStmt });
    }

    const indexMs = round3(performance.now() - t0);

    const results = [];
    for (const q of queries) {
      const qt0 = performance.now();
      const topK = Math.max(1, Number(q.topK || defaultTopK));
      const poolK = Math.max(topK * 4, 24);
      const sc = scoped ? String(q.scope || 'global') : 'global';
      const ctx = scopeCtx.get(sc);
      if (!ctx) {
        results.push({ queryId: q.id, abstained: true, hits: [], latencyMs: round3(performance.now() - qt0) });
        continue;
      }

      const intent = classifyQueryIntent(q.query);
      const temporalSpec = extractTemporalQuerySpec(q.query, Date.parse(now));
      const packedTopK = temporalSpec.ordinalAnchor ? Math.min(6, topK) : topK;

      // Channel 1: Scope-exact FTS5 BM25
      const matchExpr = buildFtsOrQuery(q.query);
      let ftsItems = [];
      if (matchExpr) {
        try {
          const rows = ctx.ftsStmt.all(matchExpr, SRC_ID, poolK);
          ftsItems = rows.map((r) => {
            const ptr = `log:${r.session}#seq=${r.seq}`;
            const text = r.text || ctx.textByPtr.get(ptr) || '';
            return { key: ptr, ptr, seq: Number(r.seq), text, bm25: Number(r.score), overlap: evaluateTextOverlap(text, intent) };
          });
        } catch (error) { throw new Error('FTS failed for ' + q.id, {cause:error}); }
      }

      // Channel 2: Scope-exact BGE-512d Dense Vector Search (zero post-filter truncation!)
      const plan = planVectorUse(compileEvidenceQuery(q.query, intent, {evidenceRoute}), ftsItems);
      let vectorItems = [];
      if (plan.role !== 'off' && q.vector) {
        const qVec = Float32Array.from(q.vector);
        const vRes = searchEchoSourceVectors(ctx.db, qVec, {
          modelKey: ctx.regModel.modelKey,
          echoSourceId: SRC_ID,
          limit: poolK,
          preferMetaOnly: true,
        });
        for (const r of Array.isArray(vRes?.results) ? vRes.results : []) {
          const ptr = String(r.ptr || '');
          const text = ctx.textByPtr.get(ptr) || '';
          const seqMatch = /#seq=(\d+)/.exec(ptr);
          vectorItems.push({ key: ptr, ptr, ...(seqMatch ? { seq: Number(seqMatch[1]) } : {}), text, vectorScore: Number(r.score ?? 0), overlap: evaluateTextOverlap(text, intent) });
        }
      }

      if (temporalSpec.ordinalAnchor) {
        const visibilityOptions = { topK: Number.MAX_SAFE_INTEGER };
        ftsItems = filterByOrdinalVisibility(ftsItems, temporalSpec, visibilityOptions);
        vectorItems = filterByOrdinalVisibility(vectorItems, temporalSpec, visibilityOptions);
      }
      const ftsDualScores = scoreDualFieldBm25f(q.query, ftsItems.map((item) => item.text));
      const ftsDualScoreByIndex = new Map(ftsDualScores.map((item) => [item.index, item.score]));
      ftsItems = ftsItems.map((item, index) => ({
        ...item,
        channelScore: Number(item.overlap?.weightedLexicalCoverage || 0) + Math.log1p(ftsDualScoreByIndex.get(index) || 0),
      }));

      // Production Intent-Aware RRF Fusion (fuseHybridCandidates)
      const weights = INTENT_WEIGHTS[intent?.intent] || INTENT_WEIGHTS.balanced;
      const fused = fuse({
        evidencePlan: plan,
        ftsItems,
        vectorItems,
        intent,
        weights,
        query: q.query,
        selectionLimit: packedTopK,
      });
      const fusedItems = Array.isArray(fused) ? fused : (fused?.items || []);
      const visibleItems = temporalSpec.ordinalAnchor
        ? filterByOrdinalVisibility(fusedItems, temporalSpec, { topK: Number.MAX_SAFE_INTEGER })
        : fusedItems;
      const items = visibleItems.slice(0, packedTopK);
      const topVecScore = vectorItems.length ? vectorItems[0].vectorScore : 0;

      // Production CRAG gate evaluation (align full visible pool + temporalSpec before packedTopK truncation)
      let cragAbstained = false;
      let verdict='abstain';
      try {
        const crag = gate({
          evidenceRoute,
          query: q.query,
          intent,
          temporalSpec,
          candidates: visibleItems,
          channels: { ftsCount: ftsItems.length, vectorCount: vectorItems.length },
        });
        verdict=crag?.verdict || 'abstain';
        if (crag?.verdict === 'abstain' || crag?.abstained === true) {
          cragAbstained = true;
        }
      } catch (error) {
        throw new Error('CRAG failed for ' + q.id, {cause:error});
      }

      if (replayLegacyThresholds && cragAbstained && (ftsItems.length >= 2 || topVecScore >= 0.42)) {
        cragAbstained = false;
      }
      if (!cragAbstained && items.length === 0) {
        cragAbstained = true;
      }

      // Verbatim provenance verification via store.echoOpen(ptr)
      const hits = [];
      if (!cragAbstained) {
        for (const it of items.slice(0, packedTopK)) {
          const ptr = it.ptr || it.key;
          const origId = ctx.ptrToDocId.get(ptr);
          if (!origId) continue;
          const source = ctx.store.echoOpen(ptr, { echoSourceId: SRC_ID });
          if (!source || source.ok === false) throw new Error('Missing evidence for ' + q.id);
          hits.push({
            id: origId,
            score: Number(Number(it.finalScore ?? it.rrfScore ?? it.score ?? 0).toFixed(6)),
          });
        }
      }

      results.push({
        queryId: q.id,
        verdict,
        vectorRole: plan.role,
        vectorUsed: Boolean(plan.role !== 'off' && q.vector),
        reason: plan.reason,
        poolIds: [...new Set([...ftsItems,...vectorItems].map(item=>ctx.ptrToDocId.get(item.ptr)).filter(Boolean))],
        abstained: cragAbstained || hits.length === 0,
        hits,
        latencyMs: round3(performance.now() - qt0),
      });
    }

    return {
      elapsedMs: round3(performance.now() - t0),
      indexMs,
      evidenceRoute,
      gatePolicy: replayLegacyThresholds ? 'archive-4.3.2' : 'strict',
      scopeMode,
      results,
    };
  } finally {
    for (const st of openedStores) {
      try { st.close(); } catch {}
    }
    try { fs.rmSync(runDir, { recursive: true, force: true }); } catch {}
  }
}

// ---------------------------------------------------------------------------
// Statistical Rigor: 1,000-Sample Bootstrap 95% CI & Exact McNemar Significance
// ---------------------------------------------------------------------------

export function bootstrapMeanCI(binaryOrScores, { iterations = 1000, seed = 20261217 } = {}) {
  const n = binaryOrScores.length;
  if (n === 0) return { mean: 0, ciLow: 0, ciHigh: 0, stdErr: 0 };
  const rng = mulberry32(seed);
  const means = new Array(iterations);
  for (let b = 0; b < iterations; b += 1) {
    let sum = 0;
    for (let i = 0; i < n; i += 1) sum += binaryOrScores[Math.floor(rng() * n)];
    means[b] = sum / n;
  }
  means.sort((a, b) => a - b);
  const mean = binaryOrScores.reduce((s, x) => s + x, 0) / n;
  const ciLow = means[Math.floor(iterations * 0.025)];
  const ciHigh = means[Math.min(iterations - 1, Math.floor(iterations * 0.975))];
  const variance = means.reduce((s, x) => s + (x - mean) ** 2, 0) / iterations;
  return { mean: round4(mean), ciLow: round4(ciLow), ciHigh: round4(ciHigh), stdErr: round4(Math.sqrt(variance)) };
}

export function mcnemarExactTest(vecA, vecB) {
  const n = Math.min(vecA.length, vecB.length);
  let b = 0, c = 0;
  for (let i = 0; i < n; i += 1) {
    if (vecA[i] && !vecB[i]) b += 1;
    else if (!vecA[i] && vecB[i]) c += 1;
  }
  const m = b + c;
  if (m === 0) return { aWins: b, bWins: c, discordants: 0, pValue: 1.0, significant05: false, significant01: false };
  const k = Math.min(b, c);
  const logFact = new Array(m + 1).fill(0);
  for (let i = 1; i <= m; i += 1) logFact[i] = logFact[i - 1] + Math.log(i);
  const logHalf = -Math.log(2) * m;
  let tailProb = 0;
  for (let i = 0; i <= k; i += 1) {
    tailProb += Math.exp(logFact[m] - logFact[i] - logFact[m - i] + logHalf);
  }
  const pValue = Math.min(1.0, 2 * tailProb);
  return {
    aWins: b,
    bWins: c,
    discordants: m,
    pValue: Number(pValue.toFixed(6)),
    significant05: pValue < 0.05,
    significant01: pValue < 0.01,
  };
}
