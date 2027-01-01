// src/db/echo-hybrid/rerank.mjs — Auto-split domain module from echo-hybrid-search.mjs
import { embeddingIdentity, matchesRegisteredSpace, getFallbackProvider } from '../echo-vector-space.mjs';
import { buildSearchText, isCjkChar } from '../search.mjs';
import { stripPromptWrappers } from '../echo-injection-guard.mjs';
import { continueFromStore } from '../../memory/echo-continuation.mjs';
import { computeZScore } from '../echo-isotropy.mjs';
import {
  EXTENDED_EN_STOP_WORDS,
  computeChannelSharpness,
  adaptChannelWeights,
  normalizeEnglishStemLite,
  scoreMonotonicBm25Coord,
  scoreDualFieldBm25f,
  compileSingleDocumentBm25f,
  computeDirectedInheritanceLift,
} from '../echo-adaptive-fusion.mjs';
import {
  extractInformationUnits,
  compileShortlistScorers,
  deduplicateContextByInheritance,
  computeInformationDensity,
  estimateTokensLite,
} from '../../memory/echo-information-inheritance.mjs';
import { speakerEvidence, conflictingSpeaker } from '../../memory/echo-speaker-evidence.mjs';
import { compileSelectors, checkSelectors, compileEvidenceQuery, planVectorUse, guardVectorContrast, assessEvidence, directionalAdjustment, evidenceRoute, answerRequirement } from '../../memory/echo-evidence-policy.mjs';
import * as echoTemporal from '../echo-temporal.mjs';
import { buildReadOnlyEvolutionTimeline } from '../../memory/echo-event-worlds.mjs';
import { getSupersededMap, resolveSupersedeTarget } from '../ledger-service.mjs';
import {
  buildNormalizedLaplacianCSR,
  coherentInterferenceRerank,
  selfDrivingRelationalRerank,
  projectUnitSoftWhiteDirection,
} from '../echo-math-kernel.mjs';
import { runEchoRelationalOperator } from '../echo-relational-operator.mjs';
import {
  computeOrthogonalResidualQuery,
  scoreResidualSecondHop,
  calibrateEvidenceFeatures,
  extractRareTermsFromText,
  extractExactSymbolsFromText,
  extractUncoveredQueryTerms,
} from '../echo-residual-hop.mjs';
import { loadHistoricalBridgeEdges } from '../echo-graph.mjs';
import {
  signedEdgeRerank,
  buildExactSupersedeEdges,
  linearizeExactSupersessionOrder,
  normalizeExactPtr,
  parseExactScopedPtr,
} from '../echo-signed-rerank.mjs';
import {
  extractDocumentStructuralFields,
  createStructuralBm25fIndex,
  reconstructOrderBeam2Opt,
} from '../echo-structural-anchors.mjs';
import { searchWindowVectors, searchWindowVectorsAsync } from '../echo-window-search.mjs';
import { resolveVectorsDbForMetaDb, openVectorsStore } from '../vectors-store.mjs';
import { makePtr } from '../ptr.mjs';
import { isMainThread } from 'node:worker_threads';
import { awaitEchoAbortable, emptyEchoRecall, isEchoReadLocked, queryHybridInWorker, withShortEchoReadTimeout } from '../echo-query-worker.mjs';
import { classifyEchoText } from '../echo-injection-guard.mjs';
import { expandChineseLexical, extractChineseExpansionGrams, lexicalExpandEnabled } from '../echo-lexical-expansion.mjs';
import { buildScopedHomophoneIndex, findScopedHomophoneMatches } from '../echo-zh-homophone.mjs';
import { classifyExternalDelivery } from '../../adapters/outbox.mjs';
import {
  isToolFrame,
  lookupToolSymbolFollowupDialogue,
  loadBatchTemplateSignatures,
  isBatchTemplateItem,
} from '../echo-tool-compact.mjs';
import { loadActiveQuarantinedSet } from '../../memory/echo-hygiene.mjs';
import {
  getConditionsByMoId,
  extractInlineNegativeConditions,
  evaluateNegativeCondition,
} from '../../memory/echo-conditions.mjs';
import {
  allowed,
  isPrivilegedViewer,
  redactForViewer,
  resolveViewerOrDefault,
  inferAudienceFromStorageRow,
} from '../../security/audience-policy.mjs';
import { DEFAULT_CRAG_THRESHOLDS, DEFAULT_SUPERSEDED_PENALTY, MULTIHOP_REL_RE, MULTI_SESSION_AGG_RE, classifyQueryIntent, evaluateTextOverlap, extractQueryUnits, tableExists, unwrapDb } from './fts.mjs';
import { evaluateCragGate } from './crag.mjs';

function estimateRoughTokens(text) {
  const s = String(text || '');
  if (!s) return 0;
  let cjk = 0;
  let other = 0;
  for (let i = 0; i < s.length; i += 1) {
    const c = s.charCodeAt(i);
    if (c >= 0x4e00 && c <= 0x9fff) cjk += 1;
    else other += 1;
  }
  return Math.ceil(cjk * 0.65 + other * 0.28);
}

function cluePassesTimeCut(clue, cut = {}) {
  const vMs = cut.validAtMs != null && Number.isFinite(Number(cut.validAtMs)) ? Number(cut.validAtMs) : null;
  const kMs = cut.knownAtMs != null && Number.isFinite(Number(cut.knownAtMs)) ? Number(cut.knownAtMs) : null;
  const gVer = cut.governanceVersion != null && Number.isFinite(Number(cut.governanceVersion)) ? Number(cut.governanceVersion) : null;

  const toMs = (x) => {
    if (x == null) return null;
    if (typeof x === 'number' && Number.isFinite(x)) return x;
    const p = Date.parse(String(x));
    return Number.isFinite(p) ? p : null;
  };

  if (kMs !== null) {
    const known = toMs(clue.knownAt ?? clue.known_at ?? clue.updated_at);
    if (known !== null && known > kMs) return false;
  }
  if (gVer !== null) {
    const gv = Number(clue.governanceVersion ?? clue.governance_version ?? 1);
    if (Number.isFinite(gv) && gv > gVer) return false;
  }
  if (vMs !== null) {
    const vf = toMs(clue.validFrom ?? clue.valid_from);
    const vu = toMs(clue.validUntil ?? clue.valid_until);
    if (vf !== null && vf > vMs) return false;
    if (vu !== null && vMs >= vu) return false;
  }
  return true;
}

function loadBeliefCardClues(clueDb, limit = 128) {
  if (!clueDb || typeof clueDb.prepare !== 'function') return [];
  if (!tableExists(clueDb, 'belief_cards')) return [];
  try {
    const rows = clueDb.prepare(
      "SELECT card_id, topic, scope, updated_at, evidence_ptrs, status FROM belief_cards WHERE status = 'active' ORDER BY updated_at DESC LIMIT ?"
    ).all(limit);
    const out = [];
    for (const r of rows) {
      let ptrs = [];
      try {
        const parsed = JSON.parse(String(r.evidence_ptrs || '[]'));
        if (Array.isArray(parsed)) ptrs = parsed.map((p) => String(p || '').trim()).filter(Boolean);
      } catch {}
      if (ptrs.length === 0) continue;
      out.push({
        clueId: `card:${r.card_id}`,
        cardId: String(r.card_id),
        queryTerms: [String(r.topic || ''), String(r.scope || '')].filter(Boolean),
        evidencePtrs: ptrs,
        validFrom: null,
        validUntil: null,
        utteredAt: r.updated_at || null,
        knownAt: r.updated_at || null,
        cardVersion: 1,
        governanceVersion: 1,
        contentHash: null,
      });
    }
    return out;
  } catch {
    return [];
  }
}

function resolveOriginalByPtrOnDb(db, rawPtr, opts = {}) {
  const ptr = String(rawPtr || '').trim();
  if (!ptr || !db || typeof db.prepare !== 'function') return null;

  // 1. Ledger pointer: 墨:<row_id>
  const moMatch = /^墨:([1-9]\d{0,11})$/.exec(ptr);
  if (moMatch && tableExists(db, 'mo_ledger')) {
    const rowId = Number(moMatch[1]);
    try {
      const row = db.prepare('SELECT row_id, t, type, text, ref FROM mo_ledger WHERE row_id = ?').get(rowId);
      if (!row || !row.text) return null;
      return {
        key: `mo:${row.row_id}`,
        kind: 'mo_ledger',
        ptr: `墨:${row.row_id}`,
        rowId: Number(row.row_id),
        ledgerType: row.type || null,
        ref: row.ref || null,
        t: row.t || null,
        text: String(row.text),
        snippet: String(row.text).slice(0, 280),
        echoSourceId: 'mo',
        session: 'mo_ledger',
        seq: Number(row.row_id),
      };
    } catch {
      return null;
    }
  }

  // 2. Log/v4log pointer: <ns>:<session>#seq=<seq>
  const parsed = parseExactScopedPtr(ptr);
  if (!parsed || !tableExists(db, 'echo_words')) return null;
  try {
    const hasSources = tableExists(db, 'echo_index_sources');
    let row = null;
    if (hasSources) {
      const rows = db.prepare(
        'SELECT w.echo_source_id, w.word_ord, w.t, w.session, w.ws, w.seq, w.text, s.namespace' +
        ' FROM echo_words w JOIN echo_index_sources s ON s.echo_source_id = w.echo_source_id' +
        ' WHERE LOWER(s.namespace) = ? AND LOWER(w.session) = ? AND w.seq = ? LIMIT 4'
      ).all(parsed.namespace.toLowerCase(), parsed.session.toLowerCase(), parsed.seq);
      const filtered = opts.echoSourceId
        ? rows.filter((r) => String(r.echo_source_id) === String(opts.echoSourceId))
        : rows;
      const distinctSids = new Set(filtered.map((r) => String(r.echo_source_id)));
      // Fail-closed on cross-source ambiguity
      if (distinctSids.size === 1) row = filtered[0];
    } else {
      const rows = db.prepare(
        'SELECT echo_source_id, word_ord, t, session, ws, seq, text FROM echo_words WHERE LOWER(session) = ? AND seq = ? LIMIT 4'
      ).all(parsed.session.toLowerCase(), parsed.seq);
      const filtered = opts.echoSourceId
        ? rows.filter((r) => String(r.echo_source_id) === String(opts.echoSourceId))
        : rows;
      const distinctSids = new Set(filtered.map((r) => String(r.echo_source_id)));
      if (distinctSids.size === 1) row = filtered[0];
    }
    if (!row || !row.text) return null;
    const ns = row.namespace || parsed.namespace || 'log';
    const canonicalPtr = makePtr(ns, row.session, row.seq);
    return {
      key: `${row.echo_source_id}:w:${row.word_ord}`,
      kind: 'word',
      ptr: canonicalPtr,
      echoSourceId: String(row.echo_source_id),
      namespace: ns,
      wordOrd: Number(row.word_ord),
      session: String(row.session || ''),
      seq: Number(row.seq || 0),
      t: row.t || null,
      text: String(row.text),
      snippet: String(row.text).slice(0, 280),
      ws: row.ws || null,
    };
  } catch {
    return null;
  }
}

/**
 * 可选轻派生线索层（默认关闭，RFC §3.3）：
 *   认识卡/只读线索召回 -> 按规范门牌回源 ECHO 取回原文 -> 返回原文候选与节流诊断。
 *   绝不把派生线索摘要正文作为交付内容，仅输出 ECHO 真实原文。
 */
export function resolveDerivedClueLayer(dbOrStore, query, opts = {}) {
  const db = dbOrStore ? unwrapDb(dbOrStore) : null;
  const rawQuery = String(query || '').trim();
  const intent = opts.intent || classifyQueryIntent(rawQuery);
  const units = extractQueryUnits(rawQuery, intent);
  const maxCluePtrs = Number.isInteger(opts.maxCluePtrs) && opts.maxCluePtrs > 0 ? opts.maxCluePtrs : 24;
  const clueDb = opts.clueDb || opts.graphDb || db;

  const rawClues = [];
  if (Array.isArray(opts.derivedClues)) {
    for (const c of opts.derivedClues) {
      if (c && typeof c === 'object') rawClues.push(c);
    }
  }
  if (clueDb && opts.readBeliefCards !== false) {
    for (const c of loadBeliefCardClues(clueDb)) rawClues.push(c);
  }

  const timeCut = {
    validAtMs: opts.validAtMs ?? opts.bitemporalCut?.validAt ?? null,
    knownAtMs: opts.knownAtMs ?? opts.bitemporalCut?.knownAt ?? null,
    governanceVersion: opts.governanceVersion ?? opts.bitemporalCut?.governanceVersion ?? null,
  };

  const qLow = rawQuery.toLowerCase();
  const qTokens = [
    ...(intent.exactSymbols || []).map((s) => s.toLowerCase()),
    ...(units.asciiWords || []),
    ...(units.zhBigrams || []),
  ];

  const matchedClues = [];
  for (const clue of rawClues) {
    if (!cluePassesTimeCut(clue, timeCut)) continue;
    const ptrs = Array.isArray(clue.evidencePtrs) ? clue.evidencePtrs.map((p) => String(p || '').trim()).filter(Boolean) : [];
    if (ptrs.length === 0) continue;
    const terms = Array.isArray(clue.queryTerms)
      ? clue.queryTerms.map((t) => String(t || '').trim().toLowerCase()).filter(Boolean)
      : (typeof clue.topic === 'string' ? [clue.topic.trim().toLowerCase()] : []);
    let hits = 0;
    for (const t of terms) {
      if (qLow.includes(t)) hits += 2;
      else if (qTokens.some((qt) => t.includes(qt) || qt.includes(t))) hits += 1;
    }
    if (hits > 0) {
      matchedClues.push({
        clueId: String(clue.clueId ?? clue.cardId ?? `clue-${matchedClues.length}`),
        cardId: clue.cardId ?? null,
        hits,
        ptrs,
      });
    }
  }

  matchedClues.sort((a, b) => b.hits - a.hits || a.clueId.localeCompare(b.clueId));

  const ptrToClueIds = new Map();
  const routedPtrs = [];
  for (const mc of matchedClues) {
    for (const ptr of mc.ptrs) {
      if (!ptrToClueIds.has(ptr)) {
        if (routedPtrs.length >= maxCluePtrs) break;
        ptrToClueIds.set(ptr, []);
        routedPtrs.push(ptr);
      }
      ptrToClueIds.get(ptr).push(mc.clueId);
    }
    if (routedPtrs.length >= maxCluePtrs) break;
  }

  const resolvedOriginals = [];
  const unresolvedPtrs = [];
  const hasExplicitViewer = Object.prototype.hasOwnProperty.call(opts, 'viewer') && opts.viewer !== undefined;
  const viewer = resolveViewerOrDefault(opts.viewer);
  const nonOwner = hasExplicitViewer && !isPrivilegedViewer(viewer);

  for (const ptr of routedPtrs) {
    const orig = typeof opts.resolveOriginalFn === 'function'
      ? opts.resolveOriginalFn(ptr)
      : resolveOriginalByPtrOnDb(db, ptr, opts);
    if (!orig || !orig.text) {
      unresolvedPtrs.push(ptr);
      continue;
    }
    if (hasExplicitViewer) {
      const rec = inferAudienceFromStorageRow(orig);
      if (!allowed(rec, viewer)) {
        unresolvedPtrs.push(ptr);
        continue;
      }
    }
    const text = nonOwner ? redactForViewer(orig.text, viewer) : orig.text;
    const overlap = evaluateTextOverlap(text, intent, units);
    resolvedOriginals.push({
      ...orig,
      text,
      snippet: text.slice(0, 280),
      overlap,
      channels: ['derived_clue_routed'],
      routedFromClueIds: ptrToClueIds.get(ptr) || [],
      deliveredFromOriginal: true,
    });
  }

  const clueFocusedTokens = resolvedOriginals.reduce((acc, it) => acc + estimateRoughTokens(it.text), 0);
  const baselineTokens = Number.isFinite(Number(opts.baselineInjectedTokens))
    ? Math.max(0, Math.round(Number(opts.baselineInjectedTokens)))
    : clueFocusedTokens;
  const clueTokensSaved = Math.max(0, baselineTokens - clueFocusedTokens);
  const clueOriginalResolutionRate = routedPtrs.length > 0
    ? Number((resolvedOriginals.length / routedPtrs.length).toFixed(4))
    : 1;

  return {
    enabled: true,
    deliveredOriginalsOnly: true,
    cluesScanned: rawClues.length,
    cluesMatched: matchedClues.length,
    routedPtrCount: routedPtrs.length,
    resolvedOriginalCount: resolvedOriginals.length,
    unresolvedPtrCount: unresolvedPtrs.length,
    unresolvedPtrs,
    clueOriginalResolutionRate,
    baselineInjectedTokens: baselineTokens,
    clueFocusedTokens,
    clueTokensSaved,
    items: resolvedOriginals,
  };
}

// ── 30ms 强符号高置信快轨（Step 2.3）─────────────────────────────────────────
/**
 * 判定当前检索是否可直接跳过重型 ONNX Cross-Encoder 精排 30ms 直出：
 *   - 含强符号（strongSymbols > 0）
 *   - 非否定（!hasNegation）且非演化/时态（!hasTemporal）
 *   - Top-1 未废止且完整命中全部强符号（exactSymbolCoverage >= 0.99）
 *   - 具备强向量（vectorScore >= 0.72）或双路高分差（multiChannelHits >= 2 && margin >= 0.25）
 */
export function canFastTrackSkipRerank(intent, candidates = []) {
  if (!intent || !Array.isArray(candidates) || candidates.length === 0) {
    return { skip: false, reason: 'no_candidates' };
  }
  if (intent.hasNegation) return { skip: false, reason: 'has_negation' };
  if (intent.hasTemporal || intent.temporalSpec?.hasTemporal || intent.multiSessionAggregate
      || MULTIHOP_REL_RE.test(String(intent.query || '')) || MULTI_SESSION_AGG_RE.test(String(intent.query || ''))) {
    return { skip: false, reason: 'complex_temporal_or_aggregate' };
  }

  const top1 = candidates[0];
  if (!top1 || top1.superseded) return { skip: false, reason: 'top1_superseded' };
  const strongSyms = intent.strongSymbols || intent.exactSymbols || [];
  const symCov = Number(top1.overlap?.exactSymbolCoverage || 0);
  const lexicalCov = Number(top1.overlap?.weightedLexicalCoverage ?? top1.overlap?.lexicalCoverage ?? 0);

  const vecScore = top1.vectorScore !== null && top1.vectorScore !== undefined ? Number(top1.vectorScore) : null;
  const vectorCandidates = candidates.filter((candidate) => Number.isFinite(candidate?.vectorScore));
  const vectorSharpness = computeChannelSharpness(vectorCandidates.map((candidate) => candidate.vectorScore));
  const vectorIndex = vectorCandidates.indexOf(top1);
  const vectorZ = vectorIndex >= 0 ? vectorSharpness.candidateZScores[vectorIndex] : null;
  const vectorCalibrationAvailable = vectorCandidates.length >= 3;
  const multiCh = Array.isArray(top1.channels) ? top1.channels.filter((c) => c !== 'hopfield').length : 1;
  const top2 = candidates.length > 1 ? candidates[1] : null;
  const margin = top2 && top1.score > 0 ? Math.max(0, (top1.score - top2.score) / top1.score) : 1;
  const hasConflict = candidates.some((c) => c && (c.superseded || c.suppressedBy || c.conflict === true
    || c.supersedesId || c.supersedesIds || c.supersedesPtr || c.supersedesPtrs || c.supersededBy));
  if (hasConflict || top1.signedDelta < 0) return { skip: false, reason: 'signed_conflict' };

  const highVector = top1.geometry?.mode === 'softwhite'
    ? top1.zScore >= DEFAULT_CRAG_THRESHOLDS.highZMin
    : vectorCalibrationAvailable ? vectorZ !== null && vectorZ >= DEFAULT_CRAG_THRESHOLDS.highZMin
      : vecScore >= DEFAULT_CRAG_THRESHOLDS.highVectorMin;
  if ((strongSyms.length > 0 && symCov >= 0.99 && (highVector || (multiCh >= 2 && margin >= 0.25)))
      || (strongSyms.length === 0 && !intent.hasTemporal && !intent.multiSessionAggregate && multiCh >= 2 && margin >= 0.38 && lexicalCov >= 0.5
        && (vecScore === null || (vectorCalibrationAvailable ? vectorZ >= DEFAULT_CRAG_THRESHOLDS.abstainZMin : vecScore >= 0.62)))) {
    return {
      skip: true,
      reason: strongSyms.length ? (highVector ? 'strong_symbol_high_vector_fast_track' : 'strong_symbol_dual_channel_margin_fast_track') : 'safe_single_peak_fast_track',
    };
  }
  return { skip: false, reason: 'confidence_needs_rerank' };
}

// ── P1 Cross-Encoder 精排插件槽 ──────────────────────────────────────────────
async function collectRerankScores(query, candidates, rerankerFn, options = {}) {
  const meta = { enabled: false, applied: false, degraded: false, fastTracked: false, skipReason: null, topN: 0, error: null };
  if (typeof rerankerFn !== 'function' || candidates.length === 0) {
    return { meta };
  }

  meta.enabled = true;
  if (options.forceRerank !== true && options.intent) {
    const ft = canFastTrackSkipRerank(options.intent, candidates);
    if (ft.skip && !evaluateCragGate({ query, intent: options.intent, candidates }).locks.oovLock) {
      meta.fastTracked = true;
      meta.skipReason = ft.reason;
      return { meta };
    }
  }

  const topN = Math.max(1, Math.min(candidates.length, Number(options.rerankTopN) || 14));
  meta.topN = topN;
  const head = candidates.slice(0, topN);

  try {
    const response = await awaitEchoAbortable(rerankerFn(query, head.map((c, idx) => ({
      index: idx,
      key: c.key,
      ptr: c.ptr,
      kind: c.kind,
      ledgerType: c.ledgerType || null,
      t: c.t || null,
      charStart: c.charStart !== undefined ? c.charStart : null,
      charEnd: c.charEnd !== undefined ? c.charEnd : null,
      hitWindowText: c.hitWindowText || null,
      text: c.text || c.snippet || '',
      snippet: c.snippet || '',
      rrfScore: c.rrfScore,
      score: c.score,
      superseded: c.superseded,
    }))), options.signal);

    if (response?.reranked === false) {
      meta.skipReason = 'reranker_not_applied';
      return { meta };
    }
    const rawOut = Array.isArray(response) ? response : response?.items;
    if (!Array.isArray(rawOut) || rawOut.length === 0) {
      meta.degraded = true;
      meta.error = 'reranker_empty_output';
      return { meta };
    }

    const scoreByIndex = new Map();
    const scoreByKey = new Map();
    const scoreByPtr = new Map();

    if (typeof rawOut[0] === 'number') {
      rawOut.forEach((s, idx) => {
        if (Number.isFinite(Number(s))) scoreByIndex.set(idx, Number(s));
      });
    } else {
      for (let i = 0; i < rawOut.length; i += 1) {
        const item = rawOut[i];
        if (!item || typeof item !== 'object' || item.reranked === false) continue;
        const sc = item.rerankProb ?? item.rerankScore ?? item.score;
        if (!Number.isFinite(sc)) continue;
        const index = item.index ?? (Number.isInteger(item.originalRank) ? item.originalRank - 1 : null);
        if (Number.isInteger(index)) scoreByIndex.set(index, sc);
        if (typeof item.key === 'string') scoreByKey.set(item.key, sc);
        if (typeof item.ptr === 'string') scoreByPtr.set(item.ptr, sc);
      }
    }

    const scores = head.map((c, idx) => scoreByIndex.get(idx) ?? scoreByKey.get(c.key) ?? scoreByPtr.get(c.ptr));
    meta.applied = scores.some(Number.isFinite);
    if (!meta.applied) meta.skipReason = 'reranker_not_applied';
    return { scores, meta };
  } catch (err) {
    if (options.failOnRerankerError === true) throw err;
    meta.degraded = true;
    meta.error = String((err && err.message) || err).slice(0, 160);
    return { meta };
  }
}

// Keep the submitted order until each score is attached. Ledger validity and
// L0 boosts must already reflect the snapshot taken after the model returned.
function applyRerankScores(candidates, { scores, meta }, penalty) {
  if (!meta.applied) return candidates;
  const head = candidates.slice(0, meta.topN);
  const safePenalty = Number.isFinite(penalty) && penalty > 0 ? penalty : DEFAULT_SUPERSEDED_PENALTY;
  // Recover pre-penalty RRF scale for already-penalized items so penalty is strictly idempotent (A3)
  const unpenalized = head.map((c) => (c.superseded && safePenalty > 0 ? c.score / safePenalty : c.score));
  const maxRrf = Math.max(1e-9, ...unpenalized);
  const ranked = head.map((c, idx) => {
    const rs = scores[idx];
    if (!Number.isFinite(rs)) return c;
    const clampedRs = Math.max(0, Math.min(1, rs));
    const normRrf = Math.min(1, unpenalized[idx] / maxRrf);
    const fusedScore = (0.70 * clampedRs + 0.30 * normRrf) * (c.superseded ? safePenalty : 1);
    return {
      ...c,
      reranked: true,
      rerankScore: Number(clampedRs.toFixed(6)),
      // Out-of-range plug-in scores may rank, but cannot release a hard lock.
      rerankProb: rs >= 0 && rs <= 1 ? rs : null,
      supersededPenaltyApplied: Boolean(c.superseded),
      score: Number(fusedScore.toFixed(6)),
    };
  });
  ranked.sort((a, b) => {
    if (b.score !== a.score) return b.score - a.score;
    if (a.superseded !== b.superseded) return a.superseded ? 1 : -1;
    return b.rrfScore - a.rrfScore;
  });
  return [...ranked, ...candidates.slice(meta.topN)];
}

function mathKernelNodeId(candidate, index) {
  return String(candidate._mathKernelNodeId ?? candidate.key ?? candidate.ptr ?? `cand-${index}`);
}

function applyCoherentInterferenceRerank(candidates, edges, options) {
  const enabled = options.enableMathKernelRerank !== false;
  const requestedTopN = Number(options.mathKernelTopN);
  const configuredTopN = Number.isSafeInteger(requestedTopN) && requestedTopN > 0
    ? Math.min(48, requestedTopN)
    : 2;
  const candidateCount = Math.min(configuredTopN, candidates.length);
  const summary = {
    enabled,
    applied: false,
    status: enabled ? 'skipped' : 'disabled',
    orderingMode: options.mathKernelRankAll === true
      ? 'full_shortlist'
      : (options.mathKernelTieBreak === true ? 'stable_score_ties' : 'diagnostics_only'),
    candidateCount,
    topN: candidateCount,
    order: null,
    samples: null,
    edgeCount: 0,
    constructiveGainTotal: 0,
    destructivePenaltyTotal: 0,
    elapsedMs: 0,
  };
  if (!enabled || candidateCount < 2) {
    return { candidates, summary };
  }
  if (edges.length === 0) {
    summary.status = 'no_coherent_edges';
    return { candidates, summary };
  }

  const startedAt = process.hrtime.bigint();
  try {
    const shortlist = candidates.slice(0, candidateCount);
    const nodeById = new Map();
    const nodeIds = shortlist.map((candidate, index) => {
      const id = mathKernelNodeId(candidate, index);
      nodeById.set(id, index);
      return id;
    });
    const graphEdges = [];
    for (const edge of edges) {
      const from = nodeById.get(String(edge.fromId));
      const to = nodeById.get(String(edge.toId));
      const weight = Number(edge.weight);
      if (from === undefined || to === undefined || from === to || !Number.isFinite(weight) || weight === 0) continue;
      graphEdges.push({ u: from, v: to, weight });
    }
    if (graphEdges.length === 0) {
      summary.status = 'no_coherent_edges';
      summary.elapsedMs = Number(process.hrtime.bigint() - startedAt) / 1e6;
      return { candidates, summary };
    }
    const graph = buildNormalizedLaplacianCSR(shortlist.length, graphEdges);
    const kernelCandidates = shortlist.map((candidate, index) => {
      const rankScore = Number(candidate.rankScore ?? candidate.signedScore ?? candidate.score ?? candidate.evidenceScore ?? 0);
      if (!Number.isFinite(rankScore)) throw new RangeError('candidate rank score must be finite');
      const temporalConflict = Number(candidate.temporalConflictDelta);
      const verifiedConflict = Boolean(candidate.superseded)
        || (Number.isFinite(candidate.signedDelta) && candidate.signedDelta < 0)
        || (Number.isFinite(temporalConflict) && temporalConflict < 0);
      return {
        id: nodeIds[index],
        node: index,
        score: rankScore,
        rankScore,
        superseded: Boolean(candidate.superseded),
        stale: Boolean(candidate.superseded),
        verifiedConflict,
      };
    });
    const requestedT = Number(options.mathKernelT);
    const requestedOrder = Number(options.mathKernelOrder);
    const kernelOrder = Number.isSafeInteger(requestedOrder) && requestedOrder >= 0
      ? Math.min(12, requestedOrder)
      : 1;
    const defaultSamples = kernelOrder + 1;
    const requestedSamples = Number(options.mathKernelSamples);
    const requestedConstructiveWeight = Number(options.mathKernelConstructiveWeight);
    const requestedDestructiveWeight = Number(options.mathKernelDestructiveWeight);
    const reranked = coherentInterferenceRerank(kernelCandidates, graph, {
      t: Number.isFinite(requestedT) && requestedT >= 0 ? Math.min(2, requestedT) : 0.35,
      order: kernelOrder,
      samples: Number.isSafeInteger(requestedSamples) && requestedSamples >= kernelOrder + 1
        ? Math.min(128, requestedSamples)
        : defaultSamples,
      signedEdges: graph.hasSignedEdges,
      constructiveWeight: Number.isFinite(requestedConstructiveWeight) && requestedConstructiveWeight >= 0
        ? requestedConstructiveWeight
        : 0.05,
      destructiveWeight: Number.isFinite(requestedDestructiveWeight) && requestedDestructiveWeight >= 0
        ? requestedDestructiveWeight
        : 0.05,
    });
    const byOriginalIndex = new Map(reranked.map((item) => [item.originalIndex, item]));
    const partitions = [
      shortlist.map((candidate, index) => ({ candidate, index })).filter(({ candidate }) => !candidate.superseded).map(({ index }) => index),
      shortlist.map((candidate, index) => ({ candidate, index })).filter(({ candidate }) => candidate.superseded).map(({ index }) => index),
    ];
    const order = [];
    for (const partition of partitions) {
      if (options.mathKernelRankAll === true) {
        partition.sort((left, right) => {
          const scoreDiff = byOriginalIndex.get(right).score - byOriginalIndex.get(left).score;
          return scoreDiff || left - right;
        });
        order.push(...partition);
        continue;
      }
      if (options.mathKernelTieBreak !== true) {
        order.push(...partition);
        continue;
      }
      for (let cursor = 0; cursor < partition.length;) {
        const firstIndex = partition[cursor];
        const firstScore = kernelCandidates[firstIndex].rankScore;
        let end = cursor + 1;
        while (end < partition.length && kernelCandidates[partition[end]].rankScore === firstScore) end += 1;
        const tied = partition.slice(cursor, end);
        tied.sort((left, right) => {
          const scoreDiff = byOriginalIndex.get(right).score - byOriginalIndex.get(left).score;
          return scoreDiff || left - right;
        });
        order.push(...tied);
        cursor = end;
      }
    }

    const orderedHead = order.map((originalIndex, outputIndex) => {
      const item = byOriginalIndex.get(originalIndex);
      const base = shortlist[originalIndex];
      const baseRankScore = Number(kernelCandidates[originalIndex].rankScore);
      const provenance = {
        applied: true,
        algorithm: 'chebyshev_coherent_interference',
        shortlistRank: originalIndex + 1,
        rerankedRank: outputIndex + 1,
        inputRankScore: baseRankScore,
        suggestedRankScore: item.score,
        constructiveGain: item.constructiveGain,
        destructivePenalty: item.destructivePenalty,
        interferenceDelta: item.interferenceDelta,
        coherentScore: item.coherentScore,
        incoherentScore: item.incoherentScore,
      };
      summary.constructiveGainTotal += item.constructiveGain;
      summary.destructivePenaltyTotal += item.destructivePenalty;
      return { ...base, mathKernelProvenance: provenance };
    });
    summary.applied = true;
    summary.status = 'applied';
    summary.order = kernelOrder;
    summary.samples = Number.isSafeInteger(requestedSamples) && requestedSamples >= kernelOrder + 1
      ? Math.min(128, requestedSamples)
      : defaultSamples;
    summary.edgeCount = graphEdges.length;
    summary.elapsedMs = Number(process.hrtime.bigint() - startedAt) / 1e6;
    return {
      candidates: [...orderedHead, ...candidates.slice(shortlist.length)],
      summary,
    };
  } catch (error) {
    summary.status = 'degraded';
    summary.errorCode = String(error?.code || error?.name || 'MATH_KERNEL_ERROR').slice(0, 64);
    summary.elapsedMs = Number(process.hrtime.bigint() - startedAt) / 1e6;
    return { candidates, summary };
  }
}

/**
 * ECHO P0 混合记忆检索主入口。
 *
 * @param {object} dbOrStore  SQLite db 句柄或 MetaStore 实例
 * @param {string} query      用户查询串
 * @param {object} [options]
 *   - limit: number (默认 10, 1..50)
 *   - echoSourceId?: string
 *   - since?: string
 *   - until?: string
 *   - includeNonDialogue?: boolean (默认 false)
 *   - excludeSuperseded?: boolean (默认 false；false 时保留旧《墨》但降权 ×0.25 并打 superseded 标记)
 *   - supersededPenalty?: number (默认 0.25)
 *   - enableVector?: boolean (默认 true；无向量模型/向量源时自动优雅退化为 FTS5 + 《墨》两路)
 *   - vectorSearchFn?: (query, ctx) => Promise<Array|object>
 *   - queryVector?: Float32Array|number[]
 *   - embedder?: { embedQueries(texts: string[]): Promise<Array<{ vector }>> }
 *   - modelKey?: string
 *   - vectorDb?: object
 *   - preferMetaOnly?: boolean
 *   - rerankerFn?: (query, candidates) => Promise<Array|number[]>（P1 Cross-Encoder 插件槽）
 *   - rerankTopN?: number (默认 30)
 *   - cragThresholds?: object
 *   - viewer?: object（受众隔离与非 owner 脱敏）
 *   - returnAbstainedCandidates?: boolean（默认 false；true 时弃权仍在 rawCandidates 返回被抑制候选供调试）
 */

// Internal cross-module exports for sibling echo-hybrid modules
export { applyCoherentInterferenceRerank, applyRerankScores, collectRerankScores, estimateRoughTokens, resolveOriginalByPtrOnDb };
