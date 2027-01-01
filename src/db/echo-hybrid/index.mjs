// src/db/echo-hybrid/index.mjs — Auto-split domain module from echo-hybrid-search.mjs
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
import { DEFAULT_HOPFIELD_WEIGHT, DEFAULT_SUPERSEDED_PENALTY, GENERIC_ZH_BIGRAMS, MULTI_SESSION_AGG_RE, RRF_K, checkNegativeConditionForCandidate, classifyQueryIntent, computeEpistemicHint, defaultEchoGenome, evaluateDeonticGuard, evaluateTextOverlap, extractQueryDomainTerms, extractQueryUnits, extractScopedAliases, extractTemporalQuerySpec, filterByOrdinalVisibility, isDirectedInheritanceEnabled, isResidualSecondHopEnabled, isStructuralAnchorsEnabled, normalizeWeightsForChannels, optionalAudienceCols, overlapState, quoteFtsToken, resolveRelationalMode, scopedFtsRows, searchFtsChannel, shouldKeepByHygiene, tableExists, unwrapDb, withinRetrievalScope } from './fts.mjs';
import { runResidualSecondHopStage, searchHopfieldTwoHopChannel, searchVectorChannel } from './vector.mjs';
import { applyCascadingSupersede, fuseHybridCandidates, isAppendOnlyLedgerRow, isPointerAmbiguousInDb, loadAppendOnlyMoIds, normalizeAnchorPtr, searchBridgeTwoHopChannel, searchLedgerChannel } from './fusion.mjs';
import { packEchoEvidenceWithInheritance } from './continuation.mjs';
import { effectiveCragGeometry, evaluateCragGate, resolveBitemporalEvidencePool } from './crag.mjs';
import { applyCoherentInterferenceRerank, applyRerankScores, collectRerankScores, estimateRoughTokens, resolveDerivedClueLayer, resolveOriginalByPtrOnDb } from './rerank.mjs';

export async function echoHybridSearch(dbOrStore, query, options = {}) {
  const db = unwrapDb(dbOrStore);
  options.signal?.throwIfAborted();
  const rawQ = String(query == null ? '' : query).trim();
  const q = stripPromptWrappers(rawQ, { forQuery: true }) || rawQ;
  if (!q) {
    throw Object.assign(new Error('query must be a non-empty string'), { code: 'INVALID_INPUT' });
  }
  if (isMainThread && (options.offload === true || db.__readOnly === true)) {
    const inWorker = queryHybridInWorker(db, q, options, defaultEchoGenome);
    if (inWorker) return inWorker;
    let vectorDb = options.vectorDb?.db ?? options.vectorDb;
    if (db.location?.() || vectorDb?.location?.()) {
      // Connection-local transactions and callback-injected searches need their original connection.
      let ownedVectors;
      try {
        return await withShortEchoReadTimeout(db, () => {
          db.prepare('SELECT name FROM sqlite_schema LIMIT 1').get();
          if (!vectorDb && options.preferMetaOnly !== true) {
            const splitPath = resolveVectorsDbForMetaDb(db);
            if (splitPath) {
              try {
                ownedVectors = openVectorsStore(splitPath, { readOnly: true, timeoutMs: 0 });
                vectorDb = ownedVectors.db;
              } catch (err) { if (isEchoReadLocked(err)) throw err; }
            }
          }
          const opts = { ...options, vectorDb, preferMetaOnly: !vectorDb };
          if (!vectorDb || vectorDb === db) return searchHybridOnConnection(db, q, opts);
          return withShortEchoReadTimeout(vectorDb, () => {
            vectorDb.prepare('SELECT name FROM sqlite_schema LIMIT 1').get();
            return searchHybridOnConnection(db, q, opts);
          });
        });
      } catch (err) {
        if (isEchoReadLocked(err)) return emptyEchoRecall('ECHO_QUERY_BUSY');
        throw err;
      } finally {
        ownedVectors?.close();
      }
    }
  }
  if (isMainThread) {
    try {
      return await searchHybridOnConnection(db, q, options);
    } catch (err) {
      if (isEchoReadLocked(err)) return emptyEchoRecall('ECHO_QUERY_BUSY');
      throw err;
    }
  }
  return searchHybridOnConnection(db, q, options);
}

function ledgerIdForPrior(hit) {
  for (const value of [hit.ptr, hit.key, hit.id]) {
    const match = /^(?:墨|mo|ledger):(\d+)$/i.exec(value ?? '');
    if (match) return Number(match[1]);
  }
  const id = Number(hit.moId ?? hit.rowId);
  return Number.isSafeInteger(id) && id > 0 ? id : null;
}

function refreshLedgerEvidence(db, hits, warningItems, fused, opts, viewerCtx, hygiene) {
  // Vector expansion and reranking can each yield. Resolve both candidates
  // and advisories against one live map at each boundary.
  const supersededMap = getSupersededMap(db);
  const visible = tableExists(db, 'mo_ledger_visibility', true);
  const ledgerExists = tableExists(db, 'mo_ledger', true);
  const read = ledgerExists ? db.prepare(visible
    ? 'SELECT m.*,v.audience,v.scene FROM mo_ledger m LEFT JOIN mo_ledger_visibility v ON v.row_id=m.row_id WHERE m.row_id=?'
    : 'SELECT * FROM mo_ledger WHERE row_id=?') : null;
  const rows = new Map();
  function load(id) {
    if (!id || !read) return null;
    if (!rows.has(id)) rows.set(id, read.get(id));
    const row = rows.get(id);
    return row && (!opts.since || row.t >= opts.since) && (!opts.until || row.t <= opts.until) ? row : null;
  }
  const warnings = new Map();
  const resolved = new Map();
  function keep(hit) {
    const key = hit.ptr ?? hit.key ?? hit.id;
    if (!resolved.has(key) || hit.score > resolved.get(key).score) resolved.set(key, hit);
  }
  function liveEligible(row) {
    return row && (!viewerCtx.hasExplicitViewer || allowed({
      audience: row.audience || 'self', scene: row.scene || 'direct',
    }, viewerCtx.viewer)) && shouldKeepByHygiene('墨:' + row.row_id, row.text, hygiene);
  }
  function replacementFor(id) {
    const targetId = resolveSupersedeTarget(supersededMap, id);
    const row = supersededMap.has(targetId) ? null : load(targetId);
    return liveEligible(row) ? row : null;
  }
  function recordWarning(item, rec, target) {
    const id = item.rowId;
    if (warnings.has(id) || viewerCtx.nonOwner) return;
    warnings.set(id, {
      oldRowId: id, oldPtr: item.ptr, oldText: item.text,
      newRowId: target?.row_id ?? null, newPtr: target ? '墨:' + target.row_id : null,
      newText: target?.text ?? null, validUntil: rec.validUntil, reason: rec.reason,
      matchedSymbols: item.matchedSymbols, score: item.score,
    });
  }
  const appendOnlyMoIds = loadAppendOnlyMoIds(db);
  const dbAmbigCache = new Map();
  // Warnings are independently matched in L0 and can survive an L0 hit cap.
  const warningHits = warningItems.map(w => ({
    ptr: w.oldPtr, rowId: w.oldRowId, superseded: true, matchedSymbols: w.matchedSymbols, score: w.score,
  }));
  for (const hit of [...hits, ...warningHits]) {
    const id = ledgerIdForPrior(hit);
    if (id === null) {
      keep(hit);
      continue;
    }
    const row = load(id);
    if (!liveEligible(row)) continue;
    const ptr = '墨:' + id;
    const text = String(row.text || '');
    const isAppendOnly = appendOnlyMoIds.has(id) || isAppendOnlyLedgerRow(row);
    const current = { ...hit, key: 'mo:' + id, ptr, rowId: id, text, snippet: text.slice(0, 280),
      t: row.t, ledgerType: row.type, kind: 'mo_ledger',
      mutability: isAppendOnly ? 'append_only' : (row.mutability || 'mutable') };
    const rec = isAppendOnly ? null : supersededMap.get(id);
    if (!rec) {
      if (!hit.superseded) keep({ ...current, superseded: false, supersededBy: null });
      continue;
    }
    const target = replacementFor(id);
    const newRowId = target?.row_id ?? null;
    const newPtr = target ? '墨:' + newRowId : null;
    const newText = target ? String(target.text || '') : null;
    recordWarning(current, rec, target);
    const historical = { ...current, category: 'superseded_warning', authority: 'ledger_superseded',
      superseded: true, supersededBy: newRowId, validUntil: rec.validUntil, supersedeReason: rec.reason,
      replacement: target ? { rowId: newRowId, ptr: newPtr, text: newText } : null };
    delete historical.l0Boost;
    keep(historical);
    if (target) keep({
      id: 'supersede-replacement:mo:' + newRowId, key: 'mo:' + newRowId, ptr: newPtr,
      rowId: newRowId, text: newText, snippet: newText.slice(0, 280), t: target.t, ledgerType: target.type,
      kind: 'mo_ledger', category: 'supersede_replacement', authority: 'ledger_active',
      superseded: false, supersededBy: null, promotedFromSupersede: id,
      score: hit.score, matchedSymbols: hit.matchedSymbols,
    });
  }
  // Build live ref-anchor index so original log frames explicitly cited by a newly superseded ledger entry
  // are also retired immediately (while preserving shared anchors, append_only refs, and DB-ambiguous cross-source refs).
  const liveActiveMoRefs = new Set();
  const liveSupersededRefToMoId = new Map();
  if (supersededMap.size > 0 && tableExists(db, 'mo_ledger')) {
    try {
      const refRows = db.prepare("SELECT row_id, ref FROM mo_ledger WHERE ref IS NOT NULL AND ref != ''").all();
      for (const r of refRows) {
        const rid = Number(r.row_id);
        const norm = normalizeAnchorPtr(r.ref);
        if (!norm) continue;
        if (!supersededMap.has(rid) || appendOnlyMoIds.has(rid)) liveActiveMoRefs.add(norm);
      }
      for (const r of refRows) {
        const rid = Number(r.row_id);
        if (!supersededMap.has(rid) || appendOnlyMoIds.has(rid)) continue;
        const norm = normalizeAnchorPtr(r.ref);
        if (!norm || liveActiveMoRefs.has(norm)) continue;
        // P0-1: check DB-level cross-source ambiguity even when current query filters to one echoSourceId
        if (isPointerAmbiguousInDb(db, r.ref, dbAmbigCache)) continue;
        if (!liveSupersededRefToMoId.has(norm)) liveSupersededRefToMoId.set(norm, rid);
      }
    } catch (err) {
      if (isEchoReadLocked(err)) throw err;
    }
  }
  // Detect multi-source pointer collisions within fused candidates to avoid cross-source retirement (A1)
  const fusedPtrSources = new Map();
  for (const item of fused) {
    if (!item || item.kind === 'mo_ledger' || !item.ptr || !item.echoSourceId) continue;
    const norm = normalizeAnchorPtr(item.ptr);
    if (!norm) continue;
    let sset = fusedPtrSources.get(norm);
    if (!sset) {
      sset = new Set();
      fusedPtrSources.set(norm, sset);
    }
    sset.add(String(item.echoSourceId).trim().toLowerCase());
  }

  let ledgerChanged = false;
  for (const item of fused) {
    if (item.mutability === 'append_only' || isAppendOnlyLedgerRow(item)) continue;
    let id = item.kind === 'mo_ledger' ? item.rowId : item.cascadedFromMoId;
    if (id == null && item.kind !== 'mo_ledger' && item.ptr) {
      const normPtr = normalizeAnchorPtr(item.ptr);
      const sset = normPtr ? fusedPtrSources.get(normPtr) : null;
      if ((!sset || sset.size <= 1) && !isPointerAmbiguousInDb(db, item.ptr, dbAmbigCache)) {
        const refMoId = normPtr ? liveSupersededRefToMoId.get(normPtr) : null;
        if (refMoId != null && !appendOnlyMoIds.has(refMoId)) {
          id = refMoId;
          item.cascadedFromMoId = refMoId;
          item.cascadeMatchMode = 'anchor_ref';
        }
      }
    }
    if (appendOnlyMoIds.has(id)) continue;
    const rec = supersededMap.get(id);
    if (!rec) continue;
    const target = replacementFor(id);
    const newRowId = target?.row_id ?? null;
    if (item.superseded && item.supersededBy === newRowId && item.validUntil === rec.validUntil
        && !item.l0Boost) continue;
    ledgerChanged = true;
    if (!item.superseded && !item.supersededPenaltyApplied) {
      item.score = Math.max(0, item.score - (item.l0Boost ?? 0)) * opts.supersededPenalty;
      item.supersededPenaltyApplied = true;
    }
    delete item.l0Boost;
    item.superseded = true;
    item.supersededBy = newRowId;
    item.validUntil = rec.validUntil;
    item.supersedeReason = rec.reason;
    if (item.kind !== 'mo_ledger') {
      const oldRow = load(id);
      if (oldRow) recordWarning({ rowId: id, ptr: '墨:' + id, text: String(oldRow.text || ''), matchedSymbols: item.matchedSymbols, score: item.score }, rec, target);
      continue;
    }
    item.authority = 'ledger_superseded';
    recordWarning(item, rec, target);
  }
  const items = [...warnings.values()];
  const primary = items[0];
  const supersededWarning = primary ? {
    triggered: true, count: items.length, items,
    message: `⚠️ 命中已废止旧事实 ${primary.oldPtr}，请切勿沿用旧结论。`
      + (primary.newPtr ? `现行有效结论为 ${primary.newPtr}：${primary.newText}` : ''),
  } : null;
  return { l0Hits: [...resolved.values()].sort((a, b) => b.score - a.score), supersededWarning, ledgerChanged };
}

// Priors are not an independent retrieval channel. Match by pointer as well as
// key (fitness records can use either), and never revive superseded evidence.
function mergeL0Priors(candidates, hits, intent, units, hygiene, k) {
  let boosted = 0;
  for (const hit of hits) {
    if (hit.superseded || !hit.text || !Number.isFinite(hit.score) || hit.score <= 0) continue;
    let item = candidates.find(c => c.key === hit.key || (hit.ptr && c.ptr === hit.ptr));
    if (item?.superseded || item?.l0Boost) continue;
    if (!item) {
      if (!shouldKeepByHygiene(hit.ptr, hit.text, hygiene)) continue;
      item = { ...hit, surface: 'l0', channels: ['l0'], ranks: {}, score: 0, rrfScore: 0,
        vectorScore: null, rerankScore: null, overlap: evaluateTextOverlap(hit.text, intent, units) };
      candidates.push(item);
    }
    item.l0Boost = Math.min(1, hit.score) * 0.08 / (k + 1);
    item.score = Number((item.score + item.l0Boost).toFixed(6));
    boosted++;
  }
  if (boosted) candidates.sort((a, b) => b.score - a.score);
}

async function searchHybridOnConnection(db, q, options) {
  const t0 = Date.now();
  const perfT0 = performance.now();
  const roundStageMs = (ms) => Number(Math.max(0, Number(ms) || 0).toFixed(3));
  const liveStageTimings = {
    ftsMs: 0,
    vectorMs: 0,
    ledgerMs: 0,
    cragMs: 0,
    totalMs: 0,
    workerFallback: false,
    timedOut: false,
  };
  const emitStageTimings = () => {
    liveStageTimings.totalMs = roundStageMs(performance.now() - perfT0);
    if (options.stageTimingsRef && typeof options.stageTimingsRef === 'object') {
      Object.assign(options.stageTimingsRef, liveStageTimings);
    }
    if (typeof options.onStageTimings === 'function') {
      try { options.onStageTimings({ ...liveStageTimings }); } catch {}
    }
  };
  const limit = Math.max(1, Math.min(50, Number.isFinite(Number(options.limit)) ? Math.trunc(Number(options.limit)) : 10));
  const genome = (options.genome && typeof options.genome === 'object') ? options.genome : defaultEchoGenome;
  const effRrfK = Number.isFinite(Number(genome?.rrfK)) ? Math.round(Number(genome.rrfK)) : RRF_K;
  const effSupersededPenalty = options.supersededPenalty !== undefined
    ? options.supersededPenalty
    : (Number.isFinite(Number(genome?.supersededPenalty)) ? Number(genome.supersededPenalty) : undefined);
  const effNegationBoost = Number.isFinite(Number(genome?.negationBoost)) ? Number(genome.negationBoost) : 1.25;
  const supersededPenalty = Number.isFinite(Number(effSupersededPenalty))
    ? Math.max(0.01, Math.min(0.99, Number(effSupersededPenalty))) : DEFAULT_SUPERSEDED_PENALTY;
  const opts = { ...options, limit, supersededPenalty, negationBoost: effNegationBoost };

  const hasExplicitViewer = Object.prototype.hasOwnProperty.call(opts, 'viewer') && opts.viewer !== undefined;
  const viewer = resolveViewerOrDefault(opts.viewer);
  const nonOwner = hasExplicitViewer && !isPrivilegedViewer(viewer);
  const viewerCtx = { hasExplicitViewer, viewer, nonOwner };

  // 1. 意图识别与特征提取
  const intent = classifyQueryIntent(q);
  const temporalSpec = extractTemporalQuerySpec(q, Number(opts.nowMs) || Date.now());
  intent.temporalSpec = temporalSpec;
  intent.multiSessionAggregate = MULTI_SESSION_AGG_RE.test(q);
  if (genome && genome.intentWeights) {
    const gKey = intent.intent === 'ledger_temporal' ? 'temporal' : intent.intent;
    const gw = genome.intentWeights[gKey] || genome.intentWeights[intent.intent];
    if (gw && Number.isFinite(Number(gw.fts)) && Number.isFinite(Number(gw.vector)) && Number.isFinite(Number(gw.ledger))) {
      intent.weights = { fts: Number(gw.fts), vector: Number(gw.vector), ledger: Number(gw.ledger) };
    }
  }
  const units = extractQueryUnits(q, intent);
  overlapState.set(units, {score:compileSingleDocumentBm25f(q), memo:new Map()});

  // 1b. ECHO v3.1 卫生治理上下文 + 条件级负路由上下文
  const hygieneCtx = {
    includeInjected: opts.includeInjected === true,
    includeTranscripts: opts.includeTranscripts === true,
    includeQuarantined: opts.includeQuarantined === true,
    quarantinedSet: opts.includeQuarantined === true ? new Set() : loadActiveQuarantinedSet(db),
    filtered: {
      total: 0,
      injection: 0,
      secondhand_transcript: 0,
      quarantined: 0,
    },
  };
  const conditionCtx = {
    context: opts.context !== undefined ? opts.context : (opts.conditionContext || ''),
    conditionsByMoId: getConditionsByMoId(db),
    excluded: [],
    seenExcludedPtrs: new Set(),
  };

  // 2. 三路独立召回 + 独立第 5 路 Hopfield 灰度扩展 + Layer 0 工具强符号回溯 + 跨表级联废止传播 + 第 4 路实体桥接 2-Hop 展开
  const ftsT0 = performance.now();
  const ftsRes = searchFtsChannel(db, q, intent, units, opts, viewerCtx, hygieneCtx);
  const ftsMs = roundStageMs(performance.now() - ftsT0);
  if (ftsRes?.status) ftsRes.status.ms = ftsMs;
  liveStageTimings.ftsMs = ftsMs;
  emitStageTimings();

  const ledgerT0 = performance.now();
  const ledgerRes = searchLedgerChannel(db, q, intent, units, opts, viewerCtx, hygieneCtx, conditionCtx);
  const ledgerMs = roundStageMs(performance.now() - ledgerT0);
  if (ledgerRes?.status) ledgerRes.status.ms = ledgerMs;
  liveStageTimings.ledgerMs = ledgerMs;
  emitStageTimings();

  const mode = isDirectedInheritanceEnabled(opts) ? evidenceRoute(opts) : 'hybrid';
  const evidencePlan = mode === 'hybrid'
    ? {route:mode, role:opts.enableVector === false ? 'off' : 'hybrid', reason:'compatibility'}
    : planVectorUse(compileEvidenceQuery(q, intent, opts), ftsRes.items, ledgerRes.items, opts);
  const vectorOpts = evidencePlan.role === 'off' ? {...opts, enableVector:false} : opts;
  const vecT0 = performance.now();
  const vecRes = await searchVectorChannel(db, q, intent, units, vectorOpts, viewerCtx, hygieneCtx);
  const vecWallMs = roundStageMs(performance.now() - vecT0);
  const vectorMs = roundStageMs(vecRes?.status?.ms ?? vecWallMs);
  if (vecRes?.status && vecRes.status.ms === undefined) vecRes.status.ms = vectorMs;
  liveStageTimings.vectorMs = vectorMs;
  emitStageTimings();
  opts.checkCancelled?.();
  opts.signal?.throwIfAborted();
  vecRes.items = vecRes.items.filter(item => withinRetrievalScope(item, opts));
  vecRes.status.count = vecRes.items.length;
  if (vecRes.status.spaceCount > 1) {
    evidencePlan.role = 'proposal';
    evidencePlan.reason = 'multiple-vector-spaces';
  }
  const geometricVote = evidencePlan.role === 'hybrid';
  const hopOpts = geometricVote ? opts : {...opts,enableHopfield:false};
  const hopfieldRes = await searchHopfieldTwoHopChannel(db, q, intent, units, vecRes, ftsRes, ledgerRes, hopOpts, viewerCtx, hygieneCtx);
  opts.checkCancelled?.();
  opts.signal?.throwIfAborted();

  // Layer 0 强符号兜底回溯：当查询含强符号且对话主召回稀缺时，从 tool_symbol_index 回溯同会话后 12 帧对话
  let toolSymbolFollowups = 0;
  if (intent.hasExactSymbols && (ftsRes.items.length + (geometricVote ? vecRes.items.length : 0)) < 2) {
    const followups = lookupToolSymbolFollowupDialogue(db, intent.strongSymbols || intent.exactSymbols, {
      echoSourceId: opts.echoSourceId || null,
      windowFrames: 12,
      limit: 6,
    });
    const seenFtsKeys = new Set(ftsRes.items.map((x) => x.key));
    for (const fu of followups) {
      if (seenFtsKeys.has(fu.key) || !shouldKeepByHygiene(fu.ptr, fu.text, hygieneCtx)) continue;
      seenFtsKeys.add(fu.key);
      const safeText = viewerCtx.nonOwner ? redactForViewer(fu.text, viewerCtx.viewer) : fu.text;
      // 将工具关联强符号拼入重叠校验上下文（但交付原文仍是真实对话帧）
      const overlap = evaluateTextOverlap(safeText + ' ' + fu.viaToolSymbol, intent, units);
      ftsRes.items.push({
        key: fu.key,
        kind: 'echo_word',
        surface: 'tool_symbol_followup',
        ptr: fu.ptr,
        echoSourceId: fu.echoSourceId,
        namespace: fu.namespace,
        wordOrd: fu.wordOrd,
        session: fu.session,
        seq: fu.seq,
        t: fu.t,
        role: fu.role,
        text: safeText,
        snippet: safeText.length > 280 ? safeText.slice(0, 280) + '…' : safeText,
        authority: 'echo_tool_followup',
        superseded: false,
        supersededBy: null,
        validUntil: null,
        viaToolPtr: fu.viaToolPtr,
        viaToolSymbol: fu.viaToolSymbol,
        bm25: -1,
        overlap,
        channelScore: (overlap.exactSymbolCoverage * 3.2) + (overlap.lexicalCoverage * 1.6),
      });
      toolSymbolFollowups += 1;
    }
    if (toolSymbolFollowups > 0) {
      ftsRes.status.available = true;
      ftsRes.status.count = ftsRes.items.length;
    }
  }

  // v4.5.0 同源实体改名别名闭环：严守 echoSourceId 隔离，仅在同一来源内补召回改名前/后记录
  try {
    const aliasSeedPool = [...ftsRes.items.slice(0, 10), ...vecRes.items.slice(0, 6)];
    const aliasBySource = extractScopedAliases(aliasSeedPool);
    if (aliasBySource.size > 0 && tableExists(db, 'echo_words_fts') && tableExists(db, 'echo_words')) {
      const qLow = q.toLowerCase();
      const existingKeys = new Set(ftsRes.items.map((it) => String(it.key || it.ptr || '')));
      const sourceNsMap = new Map();
      try {
        for (const s of db.prepare("SELECT echo_source_id, namespace FROM echo_index_sources WHERE state='committed'").all()) {
          sourceNsMap.set(String(s.echo_source_id), String(s.namespace || 'log'));
        }
      } catch { /* ignore */ }
      const audCols = optionalAudienceCols(db, 'echo_words', 'w');
      let aliasAdded = 0;
      for (const [srcKey, aliasMap] of aliasBySource.entries()) {
        if (!srcKey || srcKey === '__default__' || srcKey.startsWith('session:')) continue;
        if (opts.echoSourceId && String(opts.echoSourceId) !== String(srcKey)) continue;
        const srcNs = sourceNsMap.get(srcKey) || 'log';
        const extraAliases = new Set();
        for (const [aliasLow, peers] of aliasMap.entries()) {
          if (aliasLow.length >= 2 && qLow.includes(aliasLow)) {
            for (const peer of peers) {
              const pStr = String(peer).trim();
              if (pStr.length >= 2 && !qLow.includes(pStr.toLowerCase())) {
                extraAliases.add(pStr);
              }
            }
          }
        }
        for (const aliasTerm of Array.from(extraAliases).slice(0, 3)) {
          const built = buildSearchText(aliasTerm);
          const toks = built.tokens.map((x) => quoteFtsToken(x.t));
          const clause = toks.length === 1 ? toks[0] : (toks.length >= 2 ? '(' + toks.join(' AND ') + ')' : '');
          if (!clause) continue;
          let ftsRows = [];
          try {
            ftsRows = scopedFtsRows(db, true, clause, 6, { ...opts, echoSourceId: srcKey });
          } catch {
            ftsRows = [];
          }
          if (ftsRows.length === 0) continue;
          const rids = ftsRows.map((r) => Number(r.rid));
          const bm25ByRid = new Map(ftsRows.map((r) => [Number(r.rid), Number(r.bm25_score)]));
          const rows = db.prepare([
            'SELECT w.rowid AS rid, w.echo_source_id, w.word_ord, w.session, w.ws, w.seq, w.t, w.role, w.kind, w.content_class, w.text' + audCols,
            'FROM echo_words w',
            'WHERE w.rowid IN (' + rids.map(() => '?').join(',') + ') AND w.echo_source_id = ?',
          ].join(' ')).all(...rids, srcKey);
          for (const r of rows) {
            if (!opts.includeNonDialogue && r.content_class && r.content_class !== 'dialogue') continue;
            if (viewerCtx.hasExplicitViewer && !allowed(inferAudienceFromStorageRow(r), viewerCtx.viewer)) continue;
            const key = `w:${r.echo_source_id}:${Number(r.word_ord)}`;
            if (existingKeys.has(key)) continue;
            const rawText = String(r.text || '');
            const ptr = makePtr(srcNs, r.session, Number(r.seq));
            if (!shouldKeepByHygiene(ptr, rawText, hygieneCtx)) continue;
            const safeText = viewerCtx.nonOwner ? redactForViewer(rawText, viewerCtx.viewer) : rawText;
            const overlap = evaluateTextOverlap(safeText, intent, units);
            const bm25 = bm25ByRid.get(Number(r.rid)) ?? 0;
            const candidate = {
              key,
              kind: 'echo_word',
              surface: 'words',
              ptr,
              echoSourceId: r.echo_source_id,
              namespace: srcNs,
              wordOrd: Number(r.word_ord),
              session: r.session,
              seq: Number(r.seq),
              t: r.t,
              role: r.role || null,
              kindRaw: r.kind,
              text: safeText,
              snippet: safeText.length > 280 ? safeText.slice(0, 280) + '…' : safeText,
              authority: 'echo_word',
              superseded: false,
              supersededBy: null,
              validUntil: null,
              viaScopedAlias: aliasTerm,
              bm25,
              overlap,
              channelScore: Math.max(0.35, (overlap.exactSymbolCoverage * 3.0) + (overlap.lexicalCoverage * 1.8) + 0.35),
            };
            if (!withinRetrievalScope(candidate, opts)) continue;
            ftsRes.items.push(candidate);
            existingKeys.add(key);
            aliasAdded += 1;
          }
        }
      }
      if (aliasAdded > 0) {
        ftsRes.status.available = true;
        ftsRes.status.count = ftsRes.items.length;
        ftsRes.status.scopedAliasAdded = aliasAdded;
      }
    }
  } catch { /* 同源别名补召回异常绝不阻断主检索 */ }

  // ECHO-4.7-C Part 2: Strictly gated zero/low-recall 1-char homophone proper-noun rescue.
  // Skips completely (0.00ms) when exact symbols are present or primary recall has >= 2 hits.
  // Only matches REAL existing terms inside retrieval scope; NEVER unlocks CRAG oovLock.
  if (!intent.hasExactSymbols && ftsRes.items.length < 2 && tableExists(db, 'echo_words') && tableExists(db, 'echo_words_fts')) {
    try {
      const candidateZhTerms = [];
      const seenCandZh = new Set();
      const rawSegPool = [];
      for (const dt of extractQueryDomainTerms(q, intent)) {
        if (dt.kind === 'zh_domain') rawSegPool.push(String(dt.term || '').trim());
      }
      for (const seg of units.zhSegments || []) {
        rawSegPool.push(String(seg || '').trim());
      }
      const ftsTextLow = ftsRes.items.map((it) => String(it.text || it.snippet || '').toLowerCase()).join('\n');
      for (const seg of rawSegPool) {
        const chars = Array.from(seg);
        if (chars.length >= 2 && chars.length <= 4 && !GENERIC_ZH_BIGRAMS.has(seg) && !seenCandZh.has(seg)) {
          if (ftsRes.items.length < 2 || !ftsTextLow.includes(seg.toLowerCase())) {
            seenCandZh.add(seg);
            candidateZhTerms.push(seg);
          }
        } else if (chars.length > 4 && (ftsRes.items.length < 2 || !ftsTextLow.includes(seg.toLowerCase()))) {
          // Slide 2-char windows for missing sub-names inside longer Chinese phrases
          for (let i = 0; i + 1 < chars.length && candidateZhTerms.length < 8; i += 1) {
            const bg = chars[i] + chars[i + 1];
            if (!GENERIC_ZH_BIGRAMS.has(bg) && !seenCandZh.has(bg) && !ftsTextLow.includes(bg.toLowerCase())) {
              seenCandZh.add(bg);
              candidateZhTerms.push(bg);
            }
          }
        }
      }
      if (candidateZhTerms.length > 0 && (ftsRes.items.length < 2 || candidateZhTerms.some((t) => !ftsTextLow.includes(t.toLowerCase())))) {
        const targetLengths = new Set(candidateZhTerms.map((t) => Array.from(t).length));
        const scopedVocab = new Set();
        const vocabWhere = [];
        const vocabParams = [];
        if (opts.echoSourceId) { vocabWhere.push('echo_source_id = ?'); vocabParams.push(opts.echoSourceId); }
        const vocabSql = 'SELECT text FROM echo_words' + (vocabWhere.length ? ' WHERE ' + vocabWhere.join(' AND ') : '') + ' ORDER BY word_ord DESC LIMIT 600';
        const vocabRows = db.prepare(vocabSql).all(...vocabParams);
        for (const vr of vocabRows) {
          const vt = String(vr.text || '');
          for (const m of vt.matchAll(/[\u4e00-\u9fff]{2,8}/gu)) {
            const run = m[0];
            const rChars = Array.from(run);
            for (const len of targetLengths) {
              if (rChars.length < len) continue;
              for (let i = 0; i + len <= rChars.length; i += 1) {
                const slice = rChars.slice(i, i + len).join('');
                if (!GENERIC_ZH_BIGRAMS.has(slice)) scopedVocab.add(slice);
                if (scopedVocab.size >= 4096) break;
              }
              if (scopedVocab.size >= 4096) break;
            }
            if (scopedVocab.size >= 4096) break;
          }
          if (scopedVocab.size >= 4096) break;
        }
        if (tableExists(db, 'mo_ledger')) {
          try {
            const lRows = db.prepare('SELECT text FROM mo_ledger ORDER BY row_id DESC LIMIT 200').all();
            for (const lr of lRows) {
              if (scopedVocab.size >= 4096) break;
              const lt = String(lr.text || '');
              for (const m of lt.matchAll(/[\u4e00-\u9fff]{2,8}/gu)) {
                const rChars = Array.from(m[0]);
                for (const len of targetLengths) {
                  if (rChars.length < len) continue;
                  for (let i = 0; i + len <= rChars.length; i += 1) {
                    const slice = rChars.slice(i, i + len).join('');
                    if (!GENERIC_ZH_BIGRAMS.has(slice)) scopedVocab.add(slice);
                    if (scopedVocab.size >= 4096) break;
                  }
                  if (scopedVocab.size >= 4096) break;
                }
              }
            }
          } catch { /* ignore */ }
        }
        if (scopedVocab.size > 0) {
          const hpIndex = buildScopedHomophoneIndex(scopedVocab, 4096);
          const sourceNsMap = new Map();
          try {
            for (const s of db.prepare("SELECT echo_source_id, namespace FROM echo_index_sources WHERE state='committed'").all()) {
              sourceNsMap.set(String(s.echo_source_id), String(s.namespace || 'log'));
            }
          } catch { /* ignore */ }
          const existingKeys = new Set(ftsRes.items.map((it) => String(it.key || it.ptr || '')));
          const audCols = optionalAudienceCols(db, 'echo_words', 'w');
          let hpAdded = 0;
          for (const qTerm of candidateZhTerms.slice(0, 4)) {
            const matches = findScopedHomophoneMatches(qTerm, hpIndex, 3);
            for (const mTerm of matches) {
              if (mTerm === qTerm) continue;
              const built = buildSearchText(mTerm);
              const toks = built.tokens.map((x) => quoteFtsToken(x.t));
              const clause = toks.length === 1 ? toks[0] : (toks.length >= 2 ? '(' + toks.join(' AND ') + ')' : '');
              if (!clause) continue;
              let hpFtsRows = [];
              try {
                hpFtsRows = scopedFtsRows(db, true, clause, 6, opts);
              } catch { hpFtsRows = []; }
              if (hpFtsRows.length === 0) continue;
              const rids = hpFtsRows.map((r) => Number(r.rid));
              const bm25ByRid = new Map(hpFtsRows.map((r) => [Number(r.rid), Number(r.bm25_score)]));
              const rows = db.prepare([
                'SELECT w.rowid AS rid, w.echo_source_id, w.word_ord, w.session, w.ws, w.seq, w.t, w.role, w.kind, w.content_class, w.text' + audCols,
                'FROM echo_words w',
                'WHERE w.rowid IN (' + rids.map(() => '?').join(',') + ')',
              ].join(' ')).all(...rids);
              for (const r of rows) {
                const srcNs = sourceNsMap.get(String(r.echo_source_id)) || 'log';
                if (!opts.includeNonDialogue && r.content_class && r.content_class !== 'dialogue') continue;
                if (viewerCtx.hasExplicitViewer && !allowed(inferAudienceFromStorageRow(r), viewerCtx.viewer)) continue;
                const key = `w:${r.echo_source_id}:${Number(r.word_ord)}`;
                if (existingKeys.has(key)) {
                  // Annotate existing primary-recall hit that lacked literal qTerm with homophone link metadata
                  // (never unlocks oovLock or exactSymbolCoverage)
                  const prev = ftsRes.items.find((it) => String(it.key || '') === key);
                  if (prev && !prev.viaHomophoneFrom && !String(prev.text || '').includes(qTerm)) {
                    prev.viaHomophoneFrom = qTerm;
                    prev.viaHomophoneTo = mTerm;
                  }
                  continue;
                }
                const rawText = String(r.text || '');
                const ptr = makePtr(srcNs, r.session, Number(r.seq));
                if (!shouldKeepByHygiene(ptr, rawText, hygieneCtx)) continue;
                const safeText = viewerCtx.nonOwner ? redactForViewer(rawText, viewerCtx.viewer) : rawText;
                const baseOverlap = evaluateTextOverlap(safeText, intent, units);
                const subOverlap = evaluateTextOverlap(safeText + ' ' + qTerm, intent, units);
                // Discount lexical score by 0.88; NEVER promote exactSymbolCoverage!
                const discountedLex = Number((Math.max(baseOverlap.lexicalCoverage, subOverlap.lexicalCoverage * 0.88)).toFixed(6));
                const discountedWLex = Number((Math.max(baseOverlap.weightedLexicalCoverage, subOverlap.weightedLexicalCoverage * 0.88)).toFixed(6));
                const overlap = {
                  ...baseOverlap,
                  lexicalCoverage: Math.min(1, discountedLex),
                  weightedLexicalCoverage: Math.min(1, discountedWLex),
                  onlyGenericHits: false,
                };
                // Gate: require weightedLex >= 0.25 or co-occurrence with another non-generic term
                if (overlap.weightedLexicalCoverage < 0.25 && baseOverlap.weightedLexicalCoverage <= 0) continue;
                const bm25 = bm25ByRid.get(Number(r.rid)) ?? 0;
                const candidate = {
                  key,
                  kind: 'echo_word',
                  surface: 'words',
                  ptr,
                  echoSourceId: r.echo_source_id,
                  namespace: srcNs,
                  wordOrd: Number(r.word_ord),
                  session: r.session,
                  seq: Number(r.seq),
                  t: r.t,
                  role: r.role || null,
                  kindRaw: r.kind,
                  text: safeText,
                  snippet: safeText.length > 280 ? safeText.slice(0, 280) + '…' : safeText,
                  authority: 'echo_word',
                  superseded: false,
                  supersededBy: null,
                  validUntil: null,
                  viaHomophoneFrom: qTerm,
                  viaHomophoneTo: mTerm,
                  bm25,
                  overlap,
                  channelScore: Math.max(0.30, (overlap.weightedLexicalCoverage * 1.8) + 0.25),
                };
                if (!withinRetrievalScope(candidate, opts)) continue;
                ftsRes.items.push(candidate);
                existingKeys.add(key);
                hpAdded += 1;
              }
            }
          }
          if (hpAdded > 0) {
            ftsRes.status.available = true;
            ftsRes.status.count = ftsRes.items.length;
            ftsRes.status.homophoneRescued = hpAdded;
          }
        }
      }
    } catch { /* 同音专名回退异常绝不阻断主检索 */ }
  }

  if (temporalSpec.ordinalAnchor) {
    const visibilityOptions = {
      topK: Number.MAX_SAFE_INTEGER,
      keepUnknown: opts.strictOrdinalCut !== true,
    };
    ftsRes.items = filterByOrdinalVisibility(ftsRes.items, temporalSpec, visibilityOptions);
    vecRes.items = filterByOrdinalVisibility(vecRes.items, temporalSpec, visibilityOptions);
    ledgerRes.items = filterByOrdinalVisibility(ledgerRes.items, temporalSpec, visibilityOptions);
    hopfieldRes.items = filterByOrdinalVisibility(hopfieldRes.items, temporalSpec, visibilityOptions);
  }

  const cascadeStats = applyCascadingSupersede(
    ftsRes.items,
    vecRes.items,
    ledgerRes.items,
    ledgerRes.supersedeChains,
    intent,
    units,
    ledgerRes.makeLedgerItem,
    ledgerRes.activeMoRefs,
    hopfieldRes.items,
    db,
  );
  if (cascadeStats.promotedLedgers > 0) {
    ledgerRes.status.count = ledgerRes.items.length;
  }

  const seedForBridge = [...ftsRes.items.slice(0, 4), ...(geometricVote ? vecRes.items.slice(0, 2) : [])];
  const bridgeRes = searchBridgeTwoHopChannel(db, q, intent, units, seedForBridge, opts, viewerCtx, hygieneCtx);
  if (temporalSpec.ordinalAnchor) {
    bridgeRes.items = filterByOrdinalVisibility(bridgeRes.items, temporalSpec, {
      topK: Number.MAX_SAFE_INTEGER,
      keepUnknown: opts.strictOrdinalCut !== true,
    });
  }

  const activeFlags = {
    fts: ftsRes.status.available,
    vector: vecRes.status.available && evidencePlan.role === 'hybrid',
    ledger: ledgerRes.status.available,
  };
  const effectiveWeights = normalizeWeightsForChannels(intent.weights, activeFlags);

  const effBridgeWeight = (intent.intent === 'ledger_temporal' || intent.hasTemporal)
    ? Math.min(0.15, Number.isFinite(Number(genome?.bridgeWeight)) ? Number(genome.bridgeWeight) : 0.15)
    : (Number.isFinite(Number(genome?.bridgeWeight)) ? Math.min(0.35, Number(genome.bridgeWeight)) : 0.22);

  const batchTemplateSignatures = opts.disableBatchTemplateDemote === true
    ? new Set()
    : loadBatchTemplateSignatures(db, { echoSourceId: opts.echoSourceId || null });

  const effHopfieldWeight = Number.isFinite(Number(opts.hopfieldWeight))
    ? Math.max(0.01, Math.min(0.20, Number(opts.hopfieldWeight)))
    : DEFAULT_HOPFIELD_WEIGHT;

  // 3. 五路动态权重 RRF 融合（k = effRrfK）+ v4.3.2 Shortlist 有向信息继承重排
  const directedInheritanceSummary = {};
  const rawFusedCandidates = fuseHybridCandidates({
    ftsItems: ftsRes.items,
    vectorItems: vecRes.items,
    ledgerItems: ledgerRes.items,
    bridgeItems: bridgeRes.items,
    hopfieldItems: hopfieldRes.items,
    weights: effectiveWeights,
    intent,
    query: q,
    temporalSpec,
    selectionLimit: limit,
    supersededMap: ledgerRes.supersededMap,
    supersededPenalty: opts.supersededPenalty,
    k: effRrfK,
    ledgerNormFloor: Number.isFinite(Number(genome?.ledgerNormFloor)) ? Number(genome.ledgerNormFloor) : 0.65,
    ledgerNormSlope: Number.isFinite(Number(genome?.ledgerNormSlope)) ? Number(genome.ledgerNormSlope) : 0.45,
    exactSymbolBoost: Number.isFinite(Number(genome?.exactSymbolBoost)) ? Number(genome.exactSymbolBoost) : 0.65,
    negationBoost: effNegationBoost,
    bridgeWeight: effBridgeWeight,
    hopfieldWeight: effHopfieldWeight,
    batchTemplateSignatures,
    enableDirectedInheritance: opts.enableDirectedInheritance,
    disableDirectedInheritance: opts.disableDirectedInheritance === true,
    directedInheritanceTopN: opts.directedInheritanceTopN,
    directedInheritanceOpts: opts.directedInheritanceOpts || null,
    directedInheritanceSummaryOut: directedInheritanceSummary,
    evidencePlan,
    includeAttempts: opts.includeAttempts === true,
  });

  const priors = !nonOwner && Array.isArray(opts.l0Hits) ? opts.l0Hits : [];
  const warnings = !nonOwner && Array.isArray(opts.l0WarningItems) ? opts.l0WarningItems : [];
  let liveL0 = priors.length || warnings.length
    ? refreshLedgerEvidence(db, priors, warnings, rawFusedCandidates, opts, viewerCtx, hygieneCtx) : null;
  let ledgerChanged = liveL0?.ledgerChanged ?? false;
  if (ledgerChanged) rawFusedCandidates.sort((a, b) => b.score - a.score);
  if (liveL0 && opts.useL0Boost !== false) {
    mergeL0Priors(rawFusedCandidates, liveL0.l0Hits, intent, units, hygieneCtx, effRrfK);
  }

  // 3b. 融合后对全渠道候选补扫内联负路由条件（保证含内联 "不适用于:" 的对话/级联晋升条目也严格遵守条件级负路由）
  let fusedCandidates = rawFusedCandidates.filter((item) => {
    const ptr = item.ptr || item.key || '';
    const moId = item.kind === 'mo_ledger' ? item.rowId : null;
    return withinRetrievalScope(item, opts) && !checkNegativeConditionForCandidate(ptr, moId, String(item.text || item.snippet || ''), q, conditionCtx);
  });

  // 3c. 可选轻派生线索层（默认关闭；仅作门牌路由提示，必须按门牌回源 ECHO 原文，绝不替代原文交付）
  let derivedClueLayerDiag = null;
  if (opts.enableDerivedClueLayer === true) {
    const baselineTokens = fusedCandidates.reduce((acc, c) => acc + estimateRoughTokens(c.text || c.snippet || ''), 0);
    const clueRes = resolveDerivedClueLayer(db, q, {
      ...opts,
      intent,
      baselineInjectedTokens: baselineTokens,
    });
    const existingByPtr = new Map();
    for (const c of fusedCandidates) {
      if (c.ptr) existingByPtr.set(normalizeAnchorPtr(c.ptr) || c.ptr, c);
    }
    const maxFusedScore = fusedCandidates.reduce((m, c) => Math.max(m, Number(c.score) || 0), 0);
    const clueBaseScore = maxFusedScore > 0 ? Number((maxFusedScore * 0.85).toFixed(6)) : Number((1 / (effRrfK + 1)).toFixed(6));
    let injectedNewOriginals = 0;
    for (const orig of clueRes.items) {
      if (!withinRetrievalScope(orig, opts)) continue;
      const normP = normalizeAnchorPtr(orig.ptr) || orig.ptr;
      if (existingByPtr.has(normP)) {
        const cur = existingByPtr.get(normP);
        if (Array.isArray(cur.channels) && !cur.channels.includes('derived_clue_routed')) {
          cur.channels = [...cur.channels, 'derived_clue_routed'];
        }
        cur.routedFromClueIds = orig.routedFromClueIds;
      } else if (shouldKeepByHygiene(orig.ptr, orig.text, hygieneCtx)
        && !checkNegativeConditionForCandidate(orig.ptr, orig.rowId ?? null, orig.text, q, conditionCtx)) {
        fusedCandidates.push({
          ...orig,
          surface: 'derived_clue_original',
          ranks: { fts: null, vector: null, ledger: null, bridge: null, hopfield: null },
          rrfScore: clueBaseScore,
          score: clueBaseScore,
          vectorScore: null,
          rerankScore: null,
        });
        existingByPtr.set(normP, fusedCandidates[fusedCandidates.length - 1]);
        injectedNewOriginals += 1;
      }
    }
    if (injectedNewOriginals > 0) {
      fusedCandidates.sort((a, b) => (Number(b.score) || 0) - (Number(a.score) || 0));
    }
    derivedClueLayerDiag = {
      enabled: true,
      deliveredOriginalsOnly: true,
      cluesScanned: clueRes.cluesScanned,
      cluesMatched: clueRes.cluesMatched,
      routedPtrCount: clueRes.routedPtrCount,
      resolvedOriginalCount: clueRes.resolvedOriginalCount,
      unresolvedPtrCount: clueRes.unresolvedPtrCount,
      injectedNewOriginals,
      clueOriginalResolutionRate: clueRes.clueOriginalResolutionRate,
      baselineInjectedTokens: clueRes.baselineInjectedTokens,
      clueFocusedTokens: clueRes.clueFocusedTokens,
      clueTokensSaved: clueRes.clueTokensSaved,
    };
  }

  if (temporalSpec.ordinalAnchor) {
    const keepUnknown = opts.strictOrdinalCut !== true;
    // Preserve full visible candidate pool before rerank & CRAG within-query Z calibration;
    // final slice to `limit` runs cleanly after CRAG & signed rerank.
    const ordinalFiltered = filterByOrdinalVisibility(fusedCandidates, temporalSpec, {
      topK: Number.MAX_SAFE_INTEGER,
      keepUnknown,
    });
    if (ordinalFiltered.length > 0 || fusedCandidates.length === 0 || opts.strictOrdinalCut === true) {
      fusedCandidates = ordinalFiltered;
    }
  }

  // 4. 可选 P1 Cross-Encoder 精排插件槽（含 30ms 强符号高置信快轨）
  const rerankOut = await collectRerankScores(q, fusedCandidates, opts.rerankerFn, { ...opts, intent });
  opts.checkCancelled?.();
  opts.signal?.throwIfAborted();
  // A declined or failed reranker may also have yielded to a ledger writer.
  if (rerankOut.meta.topN > 0 && (liveL0 || fusedCandidates.some(c => c.kind === 'mo_ledger' || c.cascadedFromMoId || c.ptr))) {
    liveL0 = refreshLedgerEvidence(db, liveL0?.l0Hits ?? [], liveL0?.supersededWarning?.items ?? [],
      fusedCandidates, opts, viewerCtx, hygieneCtx);
    ledgerChanged ||= liveL0.ledgerChanged;
  }
  let rankedCandidates = applyRerankScores(fusedCandidates, rerankOut, supersededPenalty);
  if (ledgerChanged) {
    // Keep newly historical items behind active evidence, even across the rerank cutoff.
    rankedCandidates = opts.excludeSuperseded === true ? rankedCandidates.filter(c => !c.superseded)
      : rankedCandidates.sort((a, b) => Number(Boolean(a.superseded)) - Number(Boolean(b.superseded)));
  }

  // 4d. P0-09: When (v, tau, g) bitemporal cut / resolution is enabled, produce the single
  //     visible, non-superseded effective evidence pool BEFORE CRAG, signed rerank, expansion, and final slice.
  let bitemporalDiagnostics = null;
  let resolvedBitemporalForCrag = opts.bitemporalResolution ?? null;
  if (opts.bitemporalCut || opts.bitemporalResolution) {
    const bitempPool = resolveBitemporalEvidencePool(rankedCandidates, {
      bitemporalCut: opts.bitemporalCut,
      bitemporalEdges: opts.bitemporalEdges,
      bitemporalResolution: opts.bitemporalResolution,
      bitemporalResolver: opts.bitemporalResolver,
    });
    if (bitempPool.failed) {
      bitemporalDiagnostics = {
        active: true,
        failed: true,
        error: bitempPool.error,
        inputCount: rankedCandidates.length,
        visibleCount: 0,
      };
      rankedCandidates = [];
      resolvedBitemporalForCrag = { failed: true, error: bitempPool.error };
    } else {
      bitemporalDiagnostics = {
        active: true,
        failed: false,
        state: bitempPool.state,
        inputCount: rankedCandidates.length,
        visibleCount: bitempPool.evidence.length,
        conflictCount: bitempPool.conflicts.length,
      };
      rankedCandidates = bitempPool.evidence;
      resolvedBitemporalForCrag = bitempPool.resolution;
    }
  }

  // 5. CRAG 三态自纠偏门控 — STRICT A3 / P0-4 INVARIANT:
  //   Evaluated strictly on PRE-SIGNED-RERANK ordering & raw evidence (rerankProb / vectorScore / zScore / FTS).
  //   Graph scores or signed reordering MUST NEVER unlock OOV hard-lock or flip CRAG verdict/confidence/abstained!
  const channels = {
    fts: ftsRes.status,
    vector: { ...vecRes.status, role: evidencePlan.role, routingReason: evidencePlan.reason },
    ledger: ledgerRes.status,
    bridge: bridgeRes.status,
    hopfield: hopfieldRes.status,
    cascade: cascadeStats,
    v31: {
      hygieneFiltered: { ...hygieneCtx.filtered },
      excludedByNegativeConditionCount: conditionCtx.excluded.length,
    },
  };
  const genomeCrag = genome ? {
    ...(Number.isFinite(Number(genome.cragHighConf)) ? { highConfidence: Number(genome.cragHighConf) } : {}),
    ...(Number.isFinite(Number(genome.cragAbstainConf)) ? { abstainConfidence: Number(genome.cragAbstainConf) } : {}),
    ...(Number.isFinite(Number(genome.cragMinLexical)) ? { minLexicalForKeep: Number(genome.cragMinLexical) } : {}),
  } : null;
  const cragContext = {
    evidenceRoute: mode,
    dispersedEvidence: evidencePlan.reason === 'long-context-ambiguity',
    thresholds: { ...genomeCrag, ...opts.cragThresholds },
    k: effRrfK,
    temporalSpec,
    ...(opts.unresolvedConflicts ? { unresolvedConflicts: opts.unresolvedConflicts } : {}),
    ...(opts.bitemporalCut ? { bitemporalCut: opts.bitemporalCut } : {}),
    ...(opts.bitemporalEdges ? { bitemporalEdges: opts.bitemporalEdges } : {}),
    ...(resolvedBitemporalForCrag ? { bitemporalResolution: resolvedBitemporalForCrag } : {}),
    ...(typeof opts.bitemporalResolver === 'function' ? { bitemporalResolver: opts.bitemporalResolver } : {}),
  };
  const preSignedCandidates = rankedCandidates;
  const geometry = effectiveCragGeometry(preSignedCandidates);
  const cragT0 = performance.now();
  const crag = evaluateCragGate({ query: q, intent, candidates: preSignedCandidates, geometry, ...cragContext });
  liveStageTimings.cragMs = roundStageMs(performance.now() - cragT0);
  emitStageTimings();

  // 5b. Top-48 Directed Signed-Edge Rerank (W3-B + A1/A2/A3):
  //   - Runs strictly AFTER CRAG verdict & OOV lock are finalized (cannot alter CRAG or evidence fields).
  //   - Skips append_only rows and their referenced frames (P0-2) and DB-ambiguous cross-source pointers (P0-1).
  //   - Preserves full IEEE-754 precision for score/signedScore + explicit signedRank (P0-3).
  //   - `opts.enableSignedRerank === false` disables graph reranking while keeping exact supersede protection intact.
  const enableSignedRerank = opts.enableSignedRerank !== false;
  const relationalMode = resolveRelationalMode(opts);
  let signedRerankSummary = {
    enabled: enableSignedRerank,
    applied: false,
    topN: 0,
    posEdgesApplied: 0,
    negEdgesApplied: 0,
    suppressedCount: 0,
    projectedCount: 0,
    skippedAppendOnly: 0,
    skippedAmbiguousCrossSource: 0,
    elapsedMs: 0,
  };
  let mathKernelEdges = [];
  let signedEdgesById = [];
  if (enableSignedRerank && rankedCandidates.length > 1 && intent?.temporalExtreme !== 'earliest') {
    const topN = Math.min(48, rankedCandidates.length);
    const head = rankedCandidates.slice(0, topN);
    const tail = rankedCandidates.slice(topN);
    const nowMs = Date.now();

    const liveSupMap = getSupersededMap(db);
    const appendOnlyMoIds = loadAppendOnlyMoIds(db);
    const dbAmbigCache = new Map();
    const enrichedSupMap = new Map();
    const refByOldId = new Map();
    for (const ch of (ledgerRes.supersedeChains || [])) {
      if (ch && ch.oldId != null && ch.oldRef && !appendOnlyMoIds.has(ch.oldId)) {
        refByOldId.set(ch.oldId, ch.oldRef);
      }
    }
    if (liveSupMap.size > 0 && tableExists(db, 'mo_ledger', true)) {
      try {
        const refRows = db.prepare("SELECT row_id, ref FROM mo_ledger WHERE ref IS NOT NULL AND ref != ''").all();
        for (const r of refRows) {
          const rid = Number(r.row_id);
          if (liveSupMap.has(rid) && !appendOnlyMoIds.has(rid) && !refByOldId.has(rid)) {
            refByOldId.set(rid, normalizeAnchorPtr(r.ref));
          }
        }
      } catch (err) {
        if (isEchoReadLocked(err)) throw err;
      }
    }
    let skippedAppendOnlyMap = 0;
    let skippedAmbiguousMap = 0;
    for (const [oldId, rec] of liveSupMap.entries()) {
      // P0-2: NEVER emit negative supersede edge targeting an append_only entry or its referenced frame
      if (appendOnlyMoIds.has(oldId)) {
        skippedAppendOnlyMap += 1;
        continue;
      }
      let safeOldRef = refByOldId.get(oldId) ?? null;
      // P0-1: NEVER emit negative edge for an unqualified ref that collides across >1 source in DB
      if (safeOldRef && isPointerAmbiguousInDb(db, safeOldRef, dbAmbigCache)) {
        safeOldRef = null;
        skippedAmbiguousMap += 1;
      }
      enrichedSupMap.set(oldId, {
        supersededBy: rec.newMoId ?? null,
        oldRef: safeOldRef,
      });
    }

    const rerankInputs = head.map((c, idx) => {
      const parsedTs = c.t ? Date.parse(c.t) : NaN;
      const ageHours = Number.isFinite(parsedTs) ? Math.max(0, (nowMs - parsedTs) / 3_600_000) : 0;
      const normPtr = normalizeAnchorPtr(c.ptr);
      const isSharedActiveAnchor = Boolean(
        c.kind !== 'mo_ledger' && normPtr && ledgerRes.activeMoRefs && ledgerRes.activeMoRefs.has(normPtr)
      );
      const isAppendOnlyItem = c.mutability === 'append_only'
        || isAppendOnlyLedgerRow(c)
        || (c.kind === 'mo_ledger' && appendOnlyMoIds.has(c.rowId));
      return {
        id: c.key || c.ptr || `cand-${idx}`,
        key: c.key,
        rowId: c.rowId,
        kind: c.kind,
        ptr: c.ptr,
        ref: c.ref,
        echoSourceId: c.echoSourceId || null,
        namespace: c.namespace || null,
        session: c.session || null,
        seq: c.seq,
        baseScore: c.score,
        ageHours,
        mutability: isAppendOnlyItem ? 'append_only' : (c.mutability || null),
        ledgerType: c.ledgerType || null,
        isSuperseded: Boolean(c.superseded),
        supersededBy: c.supersededBy ?? null,
        isSharedActiveAnchor,
      };
    });

    const edgeDiag = {};
    const signedEdges = buildExactSupersedeEdges(rerankInputs, enrichedSupMap, { diagnostics: edgeDiag });

    // Optional positive cooperative edges between an active mo_ledger row and its exact active anchor word
    const activeLedgerIdxByRef = new Map();
    for (let i = 0; i < head.length; i++) {
      const c = head[i];
      if (c.kind === 'mo_ledger' && !c.superseded && c.ref) {
        const np = normalizeAnchorPtr(c.ref);
        if (np) activeLedgerIdxByRef.set(np, i);
      }
    }
    for (let i = 0; i < head.length; i++) {
      const c = head[i];
      if (c.kind === 'mo_ledger' || c.superseded || !c.ptr) continue;
      const np = normalizeAnchorPtr(c.ptr);
      const moIdx = np ? activeLedgerIdxByRef.get(np) : undefined;
      if (moIdx !== undefined && moIdx !== i) {
        signedEdges.push({ fromIdx: moIdx, toIdx: i, kind: 'mo_anchor', polarity: 1, weight: 0.45 });
      }
    }
    if (Array.isArray(opts.signedPositiveEdges)) {
      for (const pe of opts.signedPositiveEdges) {
        if (pe && pe.polarity === 1) signedEdges.push(pe);
      }
    }
    signedEdgesById = signedEdges.map((edge) => ({
      fromId: rerankInputs[edge.fromIdx]?.id,
      toId: rerankInputs[edge.toIdx]?.id,
      kind: edge.kind,
      polarity: edge.polarity,
      weight: Number(edge.weight),
      source: edge.source || null,
      echoSourceId: rerankInputs[edge.fromIdx]?.echoSourceId || rerankInputs[edge.toIdx]?.echoSourceId || null,
    }));
    mathKernelEdges = signedEdges.map((edge) => ({
      fromId: rerankInputs[edge.fromIdx]?.id,
      toId: rerankInputs[edge.toIdx]?.id,
      weight: Number(edge.weight) * (edge.polarity === -1 ? -1 : 1),
    }));

    if (signedEdges.length > 0) {
      const srRes = signedEdgeRerank(rerankInputs, signedEdges, opts.signedRerankOpts || {});
      const hasEffectiveEdges = srRes.stats.posEdgesApplied > 0 || srRes.stats.negEdgesApplied > 0;
      signedRerankSummary = {
        enabled: true,
        applied: hasEffectiveEdges,
        topN,
        posEdgesApplied: srRes.stats.posEdgesApplied,
        negEdgesApplied: srRes.stats.negEdgesApplied,
        suppressedCount: srRes.stats.suppressedCount,
        projectedCount: srRes.stats.projectedCount,
        skippedAppendOnly: skippedAppendOnlyMap + (edgeDiag.skippedAppendOnly || 0) + (srRes.stats.skippedAppendOnly || 0),
        skippedAmbiguousCrossSource: skippedAmbiguousMap + (edgeDiag.skippedAmbiguousCrossSource || 0),
        elapsedMs: Number(srRes.stats.elapsedMs.toFixed(4)),
      };
      if (hasEffectiveEdges) {
        // P0-3: Preserve full IEEE-754 precision on rankScore/signedScore + explicit signedRank so
        // tiny positive scores (e.g. 5e-8 vs 2.5e-8) NEVER collapse equal under 6-decimal rounding.
        const reorderedHead = srRes.items.map((srItem) => {
          const orig = head[srItem.originalIdx];
          const nextRankScore = srItem.rankScore;
          return {
            ...orig,
            _mathKernelNodeId: String(rerankInputs[srItem.originalIdx]?.id ?? `cand-${srItem.originalIdx}`),
            evidenceScore: orig.evidenceScore ?? orig.score,
            rankScore: nextRankScore,
            signedScore: nextRankScore,
            signedDelta: nextRankScore - orig.score,
            signedRank: srItem.signedRank,
            suppressionTier: srItem.suppressionTier,
            suppressedBy: srItem.suppressedBy ?? orig.suppressedBy ?? null,
            score: orig.score,
          };
        });
        if (ledgerChanged) {
          reorderedHead.sort((a, b) => {
            const supDiff = Number(Boolean(a.superseded)) - Number(Boolean(b.superseded));
            if (supDiff !== 0) return supDiff;
            const rankA = Number.isFinite(a.rankScore) ? a.rankScore : a.score;
            const rankB = Number.isFinite(b.rankScore) ? b.rankScore : b.score;
            if (rankB !== rankA) return rankB - rankA;
            return (a.signedRank ?? 0) - (b.signedRank ?? 0);
          });
        }
        rankedCandidates = [...reorderedHead, ...tail];
      }
    } else {
      signedRerankSummary.skippedAppendOnly = skippedAppendOnlyMap + (edgeDiag.skippedAppendOnly || 0);
      signedRerankSummary.skippedAmbiguousCrossSource = skippedAmbiguousMap + (edgeDiag.skippedAmbiguousCrossSource || 0);
    }
  }

  // 5b-residual: ECHO v4.3 Orthogonal Residual Second-Hop Retrieval (默认关闭，显式或联动开启)
  const residualSecondHopEnabled = geometricVote && isResidualSecondHopEnabled(opts, intent, q);
  let residualHopDiagnostics = null;
  let residualScoreByKey = new Map();
  let residualEntityClosureByPair = new Map();
  let residualBridgeEdges = [];
  let residualCandidateVectorsByKey = new Map();

  if (residualSecondHopEnabled && rankedCandidates.length > 0) {
    const resStage = await runResidualSecondHopStage(
      db,
      q,
      intent,
      units,
      rankedCandidates,
      vecRes,
      opts,
      viewerCtx,
      hygieneCtx,
      conditionCtx,
    );
    residualHopDiagnostics = resStage.diagnostics;
    residualScoreByKey = resStage.residualScoreByKey;
    residualEntityClosureByPair = resStage.entityClosureByPair;
    residualBridgeEdges = resStage.bridgeEdges;
    residualCandidateVectorsByKey = resStage.candidateVectorsByKey || new Map();

    if (resStage.bridgedItems.length > 0) {
      // Keep direct top-1 anchor intact while placing high-scoring residual bridges inside the relational head window
      const insertAt = Math.min(rankedCandidates.length, Math.max(1, Number(opts.residualAnchorLimit) || 4));
      rankedCandidates = [
        ...rankedCandidates.slice(0, insertAt),
        ...resStage.bridgedItems,
        ...rankedCandidates.slice(insertAt),
      ];
    }
    // Annotate existing candidates with residual score metadata (non-mutating copy)
    if (residualScoreByKey.size > 0) {
      rankedCandidates = rankedCandidates.map((item) => {
        const key = String(item.key || item.ptr || '');
        const rec = residualScoreByKey.get(key);
        if (!rec) return item;
        return {
          ...item,
          residualSecondHopScore: Number(rec.score.toFixed(6)),
          residualCosine: Number(rec.residualCosine.toFixed(6)),
          residualERare: Number(rec.eRare.toFixed(6)),
          residualSExact: Number(rec.sExact.toFixed(6)),
        };
      });
    }
  }

  // 5b-rel: ECHO v4.3 Self-Driving Relational Rerank & Independent Non-Backtracking Operator (默认灰度 'off'，零行为变更)
  // S2 Root-Cause 2 fix (D08 causal multi-hop): only promote relationalMode='off' to 'on' on
  // EXPLICIT residual opt-in (enableResidualSecondHop:true / AGENT_SOUL_ECHO_RESIDUAL_HOP=on),
  // never from implicit causal/evolution keyword detection (recovered +204/-1 BGE, +348/-11 window).
  const explicitResidualOptIn = opts.enableResidualSecondHop === true
    || ['on', '1', 'true'].includes(String(process.env.AGENT_SOUL_ECHO_RESIDUAL_HOP || '').trim().toLowerCase());
  const effectiveRelationalMode = (relationalMode === 'off' && explicitResidualOptIn && opts.relationalMode !== 'off')
    ? 'on'
    : relationalMode;
  let relationalRerankSummary = {
    mode: effectiveRelationalMode,
    applied: false,
    candidateCount: 0,
    expandedSubgraphNodes: 0,
    historicalBridgeEdgesLoaded: 0,
    vectorizedCount: 0,
    hops: 0,
    rounds: 0,
    rho: 0,
    gamma: 0.70,
    residual: 0,
    deltaL1: 0,
    certifiedErrorBound: 0,
    errorBound: 0,
    directionStatsSource: null,
    orderChangeRate: 0,
    top10Displacement: 0,
    legacyGlobalScaleC: 1,
    globalVsLocalDiffRatio: 0,
    lowDegreeCollateralFree: true,
    gateClosedRate: 0,
    implicitEdgesDisabled: false,
    implicitDisableReason: null,
    atomicGroupCount: 0,
    pairCouplingCount: 0,
    top1Changed: false,
    orderChanged: false,
    elapsedMs: 0,
  };
  if ((effectiveRelationalMode === 'shadow' || effectiveRelationalMode === 'on') && rankedCandidates.length > 0) {
    const relT0 = performance.now();
    const relTopN = Math.min(48, rankedCandidates.length);
    let relHead = rankedCandidates.slice(0, relTopN);
    const relTail = rankedCandidates.slice(relTopN);
    const relCtx = geometricVote ? vecRes.relationalContext : null;
    const relQueryVec = geometricVote ? (relCtx?.qVec || opts.queryVector || null) : null;
    const relQueryDim = relQueryVec && Number.isFinite(Number(relQueryVec.length)) ? Number(relQueryVec.length) : 0;
    const projRefs = relCtx?.projectedRefsBySource || null;
    const rawActiveFrame = opts.isotropyFrame || relCtx?.activeFrame || null;
    const activeFrame = (rawActiveFrame && rawActiveFrame.mu && relQueryDim > 0 && rawActiveFrame.mu.length === relQueryDim)
      ? rawActiveFrame
      : null;

    // 48 -> 320 local subgraph expansion along authorized historical_bridge edges (when graphDb or historicalBridgeEdges supplied)
    const maxSubgraphNodes = Math.max(48, Math.min(320, Number(opts.relationalOpts?.maxSubgraphNodes) || 320));
    let bridgeEdgesRaw = Array.isArray(opts.historicalBridgeEdges) ? opts.historicalBridgeEdges.slice() : [];
    const seedPtrs = relHead.map((c) => c.ptr).filter(Boolean);
    if (opts.graphDb && seedPtrs.length > 0) {
      const dbBridges = loadHistoricalBridgeEdges(opts.graphDb, {
        echoSourceId: opts.echoSourceId || null,
        ptrs: seedPtrs,
        validAtMs: opts.bitemporalCut?.validAt ?? opts.validAtMs ?? null,
        knownAtMs: opts.bitemporalCut?.knownAt ?? opts.knownAtMs ?? null,
        governanceVersion: opts.bitemporalCut?.governanceVersion ?? opts.governanceVersion ?? null,
        limit: 640,
      });
      if (dbBridges.length > 0) bridgeEdgesRaw = bridgeEdgesRaw.concat(dbBridges);
    }

    const headPtrIndex = new Map();
    for (let i = 0; i < relHead.length; i += 1) {
      if (relHead[i]?.ptr) headPtrIndex.set(String(relHead[i].ptr), i);
    }
    const expandedHead = relHead.slice();
    const expandedBridgeEdges = [];
    for (const be of bridgeEdgesRaw) {
      if (!be || typeof be !== 'object') continue;
      const fPtr = String(be.fromPtr ?? be.from_ptr ?? '').trim();
      const tPtr = String(be.toPtr ?? be.to_ptr ?? '').trim();
      if (!fPtr || !tPtr || fPtr === tPtr) continue;
      const ensurePtrInSubgraph = (ptr) => {
        if (headPtrIndex.has(ptr)) return headPtrIndex.get(ptr);
        if (expandedHead.length >= maxSubgraphNodes) return undefined;
        const orig = resolveOriginalByPtrOnDb(db, ptr, { echoSourceId: be.echoSourceId || opts.echoSourceId || null });
        if (!orig || !withinRetrievalScope(orig, opts)) return undefined;
        if (opts.bitemporalCut && typeof echoTemporal.visibleAt === 'function' && !echoTemporal.visibleAt(orig, opts.bitemporalCut)) {
          return undefined;
        }
        if (hasExplicitViewer && !allowed(inferAudienceFromStorageRow(orig), viewer)) return undefined;
        if (!shouldKeepByHygiene(orig.ptr, orig.text, hygieneCtx)) return undefined;
        const nextIdx = expandedHead.length;
        const text = nonOwner ? redactForViewer(orig.text, viewer) : orig.text;
        expandedHead.push({
          ...orig,
          text,
          snippet: text.slice(0, 280),
          overlap: evaluateTextOverlap(text, intent, units),
          channels: ['historical_bridge_expanded'],
          ranks: { fts: null, vector: null, ledger: null, bridge: null, hopfield: null },
          rrfScore: 0,
          score: 0,
          evidenceScore: 0,
          rankScore: 0,
          vectorScore: null,
          rerankScore: null,
        });
        headPtrIndex.set(ptr, nextIdx);
        return nextIdx;
      };
      const fIdx = ensurePtrInSubgraph(fPtr);
      const tIdx = ensurePtrInSubgraph(tPtr);
      if (fIdx !== undefined && tIdx !== undefined && fIdx !== tIdx) {
        expandedBridgeEdges.push({
          fromIdx: fIdx,
          toIdx: tIdx,
          kind: String(be.edgeKind ?? be.edge_kind ?? 'historical_bridge'),
          polarity: 1,
          weight: Number.isFinite(Number(be.weight)) ? Number(be.weight) : 0.70,
          echoSourceId: be.echoSourceId ?? be.echo_source_id ?? null,
        });
      }
    }
    const expandedSubgraphNodes = expandedHead.length - relHead.length;
    if (expandedSubgraphNodes > 0) relHead = expandedHead;

    relationalRerankSummary.candidateCount = relHead.length;
    relationalRerankSummary.expandedSubgraphNodes = expandedSubgraphNodes;
    relationalRerankSummary.historicalBridgeEdgesLoaded = expandedBridgeEdges.length;

    const useOperatorPrimary = opts.useRelationalOperator === true
      || opts.relationalOpts?.operatorMode === 'non_backtracking'
      || residualSecondHopEnabled
      || (expandedBridgeEdges.length > 0 && (!relQueryVec || relQueryDim === 0));

    if ((relQueryVec && relQueryDim > 0) || useOperatorPrimary) {
      const idToRelIdx = new Map();
      const usedScopedKeys = new Set();
      let vectorizedCount = 0;
      const headForRel = relHead.map((c, idx) => {
        const baseId = String(c._mathKernelNodeId ?? c.key ?? c.ptr ?? `cand-${idx}`);
        if (!idToRelIdx.has(baseId)) idToRelIdx.set(baseId, idx);
        if (c.key && !idToRelIdx.has(String(c.key))) idToRelIdx.set(String(c.key), idx);
        if (c.ptr && !idToRelIdx.has(String(c.ptr))) idToRelIdx.set(String(c.ptr), idx);
        const sidStr = String(c.echoSourceId || '');
        let uniqueId = baseId;
        while (usedScopedKeys.has(`${sidStr}\u0000${uniqueId}`)) {
          uniqueId = `${baseId}#${idx}`;
        }
        usedScopedKeys.add(`${sidStr}\u0000${uniqueId}`);

        let projVec = null;
        let rawVec = null;
        if (relQueryDim > 0 && projRefs && c.echoSourceId && Number.isInteger(c.wordOrd) && Number.isInteger(c.windowOrd)) {
          const ref = projRefs.get(c.echoSourceId);
          if (ref && typeof ref.lookup === 'function') {
            try {
              const looked = ref.lookup(c.wordOrd, c.windowOrd);
              if (looked && looked.length === relQueryDim) projVec = looked;
            } catch { /* ignore */ }
          }
        }
        if (relQueryDim > 0 && !projVec && c.projectedVector && c.projectedVector.length === relQueryDim) {
          projVec = c.projectedVector;
        }
        if (relQueryDim > 0 && !projVec && c.vector && c.vector.length === relQueryDim) {
          rawVec = c.vector;
        }
        if (relQueryDim > 0 && !projVec && !rawVec && c.key && residualCandidateVectorsByKey.has(String(c.key))) {
          const cached = residualCandidateVectorsByKey.get(String(c.key));
          if (cached && cached.length === relQueryDim) rawVec = cached;
        }
        if (projVec || rawVec) vectorizedCount += 1;

        const baseRankScore = Number.isFinite(c.rankScore) ? c.rankScore : Number(c.score || 0);
        return {
          id: uniqueId,
          key: c.key || uniqueId,
          ptr: c.ptr || null,
          echoSourceId: c.echoSourceId || null,
          wordOrd: c.wordOrd,
          mutability: c.mutability || null,
          ledgerType: c.ledgerType || null,
          score: baseRankScore,
          evidenceScore: c.evidenceScore ?? c.score,
          ...(projVec ? { projectedVector: projVec } : {}),
          ...(rawVec ? { vector: rawVec } : {}),
        };
      });

      relationalRerankSummary.vectorizedCount = vectorizedCount;

      const hasResidualGraphSignal = residualSecondHopEnabled && (residualBridgeEdges.length > 0 || residualScoreByKey.size > 0);
      if (vectorizedCount >= 2 || (useOperatorPrimary && (expandedBridgeEdges.length > 0 || hasResidualGraphSignal))) {
        const posEdges = [...expandedBridgeEdges];
        const negEdges = [];
        const resolveRelIdx = (rawId) => (rawId !== undefined && rawId !== null ? idToRelIdx.get(String(rawId)) : undefined);
        for (const rbe of residualBridgeEdges) {
          const fIdx = resolveRelIdx(rbe.fromKey) ?? resolveRelIdx(rbe.fromPtr);
          const tIdx = resolveRelIdx(rbe.toKey) ?? resolveRelIdx(rbe.toPtr);
          if (fIdx !== undefined && tIdx !== undefined && fIdx !== tIdx) {
            posEdges.push({
              fromIdx: fIdx,
              toIdx: tIdx,
              directed: rbe.directed === true,
              kind: 'residual_bridge',
              polarity: 1,
              weight: rbe.weight,
              echoSourceId: rbe.echoSourceId,
              entityClosure: rbe.entityClosure,
              relationMatch: rbe.relationMatch ?? 0,
            });
          }
        }
        for (const e of signedEdgesById) {
          const fromIdx = resolveRelIdx(e.fromId);
          const toIdx = resolveRelIdx(e.toId);
          if (fromIdx === undefined || toIdx === undefined || fromIdx === toIdx) continue;
          if (e.polarity === -1) {
            negEdges.push({
              fromIdx,
              toIdx,
              newIndex: fromIdx,
              oldIndex: toIdx,
              kind: 'supersedes',
              polarity: -1,
              weight: Number.isFinite(e.weight) && e.weight > 0 ? e.weight : 1.0,
              echoSourceId: e.echoSourceId || null,
            });
          } else if (e.polarity === 1) {
            posEdges.push({
              fromIdx,
              toIdx,
              kind: e.kind || 'positive',
              polarity: 1,
              weight: Number.isFinite(e.weight) && e.weight > 0 ? e.weight : 0.45,
              echoSourceId: e.echoSourceId || null,
            });
          }
        }
        if (Array.isArray(opts.signedPositiveEdges) && signedEdgesById.length === 0) {
          for (const pe of opts.signedPositiveEdges) {
            if (!pe || pe.polarity !== 1) continue;
            const fIdx = Number.isInteger(pe.fromIdx) ? pe.fromIdx : resolveRelIdx(pe.fromId ?? pe.fromKey);
            const tIdx = Number.isInteger(pe.toIdx) ? pe.toIdx : resolveRelIdx(pe.toId ?? pe.toKey);
            if (fIdx !== undefined && tIdx !== undefined && fIdx >= 0 && fIdx < relHead.length && tIdx >= 0 && tIdx < relHead.length && fIdx !== tIdx) {
              posEdges.push({ fromIdx: fIdx, toIdx: tIdx, kind: pe.kind || 'positive', polarity: 1, weight: Number(pe.weight) || 0.45 });
            }
          }
        }

        // Build queryConditioning for runEchoRelationalOperator when residual second-hop is enabled
        let queryConditioning = opts.relationalOpts?.queryConditioning ?? null;
        if (residualSecondHopEnabled && !queryConditioning) {
          const residualScoreArr = new Float64Array(relHead.length);
          for (let i = 0; i < relHead.length; i += 1) {
            const c = relHead[i];
            const k = String(c.key || c.ptr || '');
            const rec = residualScoreByKey.get(k);
            residualScoreArr[i] = rec
              ? rec.score
              : (Number.isFinite(Number(c.residualSecondHopScore)) ? Number(c.residualSecondHopScore) : 0);
          }
          const closureMap = new Map();
          for (const [pairKey, closureVal] of residualEntityClosureByPair.entries()) {
            const [kA, kB] = pairKey.split('\u0000');
            const idxA = resolveRelIdx(kA);
            const idxB = resolveRelIdx(kB);
            if (idxA !== undefined && idxB !== undefined && idxA !== idxB) {
              const lo = Math.min(idxA, idxB);
              const hi = Math.max(idxA, idxB);
              closureMap.set(`${lo}:${hi}`, closureVal);
            }
          }
          queryConditioning = {
            residualScores: residualScoreArr,
            entityClosure: closureMap,
            relationMatch: opts.relationalOpts?.relationMatch ?? null,
          };
        }

        try {
          // Run pure-function v4.3 non-backtracking relational operator for full shadow diagnostics & bundle extraction
          const opQueryStats = opts.relationalOpts?.queryStats ?? (activeFrame && Number.isFinite(activeFrame.noiseMean) && Number.isFinite(activeFrame.noiseStd)
            ? { mean: activeFrame.noiseMean, std: activeFrame.noiseStd, sampleCount: activeFrame.sampleCount || 32, statsSource: 'isotropy_frame' }
            : null);
          const opRes = runEchoRelationalOperator({
            nodes: headForRel,
            edges: posEdges,
            queryStats: opQueryStats,
            ...(queryConditioning ? { queryConditioning } : {}),
            opts: {
              ...(opts.relationalOpts || {}),
              isotropyFrame: activeFrame,
              maxSubgraphNodes,
              ...(queryConditioning ? { queryConditioning } : {}),
            },
          });
          const opDiag = opRes?.diagnostics || {};

          const relRes = useOperatorPrimary
            ? {
              status: opRes.status,
              ranked: opRes.ranked,
              diagnostics: {
                hops: opDiag.rounds ?? 0,
                rho: opDiag.gamma ?? 0.70,
                residual: opDiag.deltaL1 ?? 0,
                certifiedErrorBound: opDiag.errorBound ?? 0,
                directionStatsSource: opDiag.hardNegativeStats?.statsSource ?? 'query_pool_hard_negatives',
              },
            }
            : selfDrivingRelationalRerank({
              queryVec: relQueryVec,
              candidates: headForRel,
              edges: posEdges,
              supersedes: negEdges,
              isotropyFrame: activeFrame,
              opts: opts.relationalOpts || {},
            });

          if (relRes && relRes.status === 'ok' && Array.isArray(relRes.ranked) && relRes.ranked.length === relHead.length) {
            // 终态精确替代 Kahn 线性化（复用 echo-signed-rerank.linearizeExactSupersessionOrder）
            const posByOrigIdx = new Map();
            relRes.ranked.forEach((item, pos) => posByOrigIdx.set(item.originalIndex, pos));
            const kahnEdges = [];
            for (const ne of negEdges) {
              const newPos = posByOrigIdx.get(ne.fromIdx);
              const oldPos = posByOrigIdx.get(ne.toIdx);
              if (newPos !== undefined && oldPos !== undefined && newPos !== oldPos) {
                kahnEdges.push({
                  newIdx: newPos,
                  oldIdx: oldPos,
                  kind: 'supersedes',
                  polarity: -1,
                  echoSourceId: ne.echoSourceId || null,
                });
              }
            }
            const linRes = linearizeExactSupersessionOrder(relRes.ranked, kahnEdges);
            const finalRelItems = linRes.items;
            const finalOrigOrder = finalRelItems.map((it) => it.originalIndex);
            const top1Changed = finalOrigOrder.length > 0 && finalOrigOrder[0] !== 0;
            const orderChanged = finalOrigOrder.some((origIdx, pos) => origIdx !== pos);
            const diag = relRes.diagnostics || {};

            const cleanAtomicGroups = Array.isArray(opRes?.bundles?.atomicGroups)
              ? opRes.bundles.atomicGroups.map((g) => ({
                groupId: String(g.groupId),
                memberIndices: g.memberIndices.slice(),
                memberIds: g.memberIds.slice(),
                kind: String(g.kind),
                isHard: Boolean(g.isHard),
                couplingWeight: Number(g.couplingWeight || 0),
              }))
              : [];
            const cleanPairCouplings = Array.isArray(opRes?.bundles?.pairCouplings)
              ? opRes.bundles.pairCouplings.map((p) => ({
                uIdx: p.uIdx,
                vIdx: p.vIdx,
                uId: String(p.uId),
                vId: String(p.vId),
                weight: Number(p.weight || 0),
                kind: String(p.kind || 'explicit'),
              }))
              : [];

            relationalRerankSummary = {
              mode: effectiveRelationalMode,
              applied: effectiveRelationalMode === 'on',
              operatorPrimary: useOperatorPrimary,
              queryConditioned: Boolean(opDiag.queryConditioned),
              subStochasticRowNorm: Boolean(opDiag.subStochasticRowNorm ?? true),
              candidateCount: relHead.length,
              expandedSubgraphNodes,
              historicalBridgeEdgesLoaded: expandedBridgeEdges.length,
              vectorizedCount,
              hops: Number(diag.hops ?? opDiag.rounds ?? 0),
              rounds: Number(opDiag.rounds ?? 0),
              rho: Number(diag.rho ?? opDiag.gamma ?? 0),
              gamma: Number(opDiag.gamma ?? 0.70),
              residual: Number(diag.residual ?? opDiag.deltaL1 ?? 0),
              deltaL1: Number(opDiag.deltaL1 ?? 0),
              certifiedErrorBound: Number(diag.certifiedErrorBound ?? opDiag.errorBound ?? 0),
              errorBound: Number(opDiag.errorBound ?? 0),
              directionStatsSource: diag.directionStatsSource ?? opDiag.hardNegativeStats?.statsSource ?? null,
              orderChangeRate: Number(opDiag.orderChangeRate ?? 0),
              top10Displacement: Number(opDiag.top10Displacement ?? 0),
              legacyGlobalScaleC: Number(opDiag.legacyGlobalScaleC ?? 1),
              globalVsLocalDiffRatio: Number(opDiag.globalVsLocalDiffRatio ?? 0),
              lowDegreeCollateralFree: Boolean(opDiag.lowDegreeCollateralFree ?? true),
              gateClosedRate: Number(opDiag.gateClosedRate ?? 0),
              implicitEdgesDisabled: Boolean(opDiag.implicitEdgesDisabled),
              implicitDisableReason: opDiag.implicitDisableReason ?? null,
              atomicGroupCount: cleanAtomicGroups.length,
              pairCouplingCount: cleanPairCouplings.length,
              bundles: {
                atomicGroups: cleanAtomicGroups,
                pairCouplings: cleanPairCouplings,
              },
              top1Changed,
              orderChanged,
              elapsedMs: Number((performance.now() - relT0).toFixed(4)),
            };

            if (effectiveRelationalMode === 'on') {
              const reorderedRelHead = finalRelItems.map((relItem) => {
                const orig = relHead[relItem.originalIndex];
                // 严格保留 evidenceScore 与 score 不被覆盖，所有关系重排诊断字段纯 JSON 可克隆
                const cleanProv = relItem.relationalProvenance ? {
                  retrievalRole: relItem.relationalProvenance.retrievalRole,
                  hops: Number(relItem.relationalProvenance.hops ?? relItem.relationalProvenance.rounds ?? 0),
                  rho: Number(relItem.relationalProvenance.rho ?? relItem.relationalProvenance.gamma ?? 0),
                  certifiedErrorBound: Number(relItem.relationalProvenance.certifiedErrorBound ?? relItem.relationalProvenance.errorBound ?? 0),
                  propagatedZ: Number(relItem.relationalProvenance.propagatedZ ?? relItem.propagatedZ ?? 0),
                  topContributors: Array.isArray(relItem.relationalProvenance.topContributors)
                    ? relItem.relationalProvenance.topContributors.map((tc) => ({
                      fromIndex: tc.fromIndex,
                      fromId: tc.fromId ?? null,
                      weight: Number(tc.weight ?? 0),
                      contribution: Number(tc.contribution ?? 0),
                    }))
                    : [],
                } : null;
                return {
                  ...orig,
                  evidenceScore: orig.evidenceScore ?? orig.score,
                  score: orig.score,
                  rankScore: relItem.rankScore,
                  retrievalRole: orig.retrievalRole === 'residual_bridge' ? 'residual_bridge' : (relItem.retrievalRole || 'direct'),
                  ...(cleanProv ? { relationalProvenance: cleanProv } : {}),
                };
              });
              if (ledgerChanged) {
                const activePart = reorderedRelHead.filter((x) => !x.superseded);
                const supPart = reorderedRelHead.filter((x) => x.superseded);
                rankedCandidates = [...activePart, ...supPart, ...relTail];
              } else {
                rankedCandidates = [...reorderedRelHead, ...relTail];
              }
            }
          }
        } catch {
          relationalRerankSummary.elapsedMs = Number((performance.now() - relT0).toFixed(4));
        }
      }
    }
  }

  // 5b-cal: Unified 6-D Evidence Feature Vector & Calibration Scale (active when residualSecondHop or explicit calibration requested)
  const emitEvidenceCalibration = residualSecondHopEnabled || opts.includeEvidenceCalibration === true || Boolean(opts.calibrationProfile);
  let calibrationScale = null;
  if (emitEvidenceCalibration) {
    const calProfile = opts.calibrationProfile || null;
    const probeCal = calibrateEvidenceFeatures([0, 0, 0, 0, 0, 0], calProfile);
    calibrationScale = probeCal.scale;
    rankedCandidates = rankedCandidates.map((item) => {
      const lexicalFeat = Math.max(
        0,
        Math.min(1, Math.max(
          Number(item.overlap?.weightedLexicalCoverage ?? item.overlap?.lexicalCoverage ?? 0) || 0,
          Number(item.overlap?.exactSymbolCoverage ?? 0) || 0,
        )),
      );
      const rawSem = item.rerankScore ?? item.vectorScore ?? item.rawScore ?? 0;
      const semanticFeat = Math.max(0, Math.min(1, Number.isFinite(Number(rawSem)) ? Number(rawSem) : 0));
      const rawGraph = item.relationalProvenance?.propagatedZ
        ?? (Array.isArray(item.channels) && (item.channels.includes('bridge') || item.channels.includes('historical_bridge_expanded')) ? 0.5 : 0);
      const graphFeat = Math.max(0, Math.min(1, Number.isFinite(Number(rawGraph)) ? Number(rawGraph) : 0));
      const key = String(item.key || item.ptr || '');
      const rawRes = item.residualSecondHopScore ?? residualScoreByKey.get(key)?.score ?? 0;
      const residualFeat = Math.max(-1, Math.min(1, Number.isFinite(Number(rawRes)) ? Number(rawRes) : 0));
      const temporalFeat = item.superseded
        ? -0.5
        : Math.max(-1, Math.min(1, Number.isFinite(Number(item.temporalBoost)) ? Number(item.temporalBoost) : 0));
      const hasGroundedProvenance = Boolean(item.echoSourceId && item.ptr);
      const provenanceFeat = item.kind === 'mo_ledger'
        ? (item.superseded ? 0.15 : 0.95)
        : (hasGroundedProvenance ? 0.70 : 0.30);

      const cal = calibrateEvidenceFeatures(
        [lexicalFeat, semanticFeat, graphFeat, residualFeat, temporalFeat, provenanceFeat],
        calProfile,
      );
      return {
        ...item,
        evidenceFeatures: cal.features.map((x) => Number(x.toFixed(6))),
        evidenceLogOddsNats: Number(cal.logOddsNats.toFixed(6)),
        evidenceProb: Number(cal.prob.toFixed(6)),
        calibrationScale: cal.scale,
      };
    });
  }

  const mathKernelOut = applyCoherentInterferenceRerank(rankedCandidates, mathKernelEdges, opts);
  rankedCandidates = mathKernelOut.candidates;

  const cleanResultItem = (item) => ({
    key: item.key,
    kind: item.kind,
    surface: item.surface,
    ptr: item.ptr,
    score: item.score,
    rrfScore: item.rrfScore,
    reranked: Boolean(item.reranked),
    rerankScore: item.rerankScore,
    vectorScore: item.vectorScore,
    rawScore: item.rawScore,
    zScore: item.zScore,
    geometry: item.geometry,
    rerankProb: item.rerankProb,
    l0Boost: item.l0Boost,
    ...(item.hopfieldScore !== undefined && item.hopfieldScore !== null ? { hopfieldScore: Number(item.hopfieldScore.toFixed(6)) } : {}),
    channels: Array.isArray(item.channels) ? item.channels : [],
    ranks: item.ranks,
    authority: item.authority,
    superseded: Boolean(item.superseded),
    supersededBy: item.supersededBy ?? null,
    suppressedBy: item.suppressedBy ?? null,
    temporalBoost: Number.isFinite(item.temporalBoost) ? item.temporalBoost : 0,
    ...(item.temporalRole ? { temporalRole: item.temporalRole } : {}),
    ...(item.historyOrderRank !== undefined ? { historyOrderRank: item.historyOrderRank } : {}),
    ...(item.temporalProvenance ? { temporalProvenance: item.temporalProvenance } : {}),
    ...(Number.isFinite(item.temporalConflictDelta) ? { temporalConflictDelta: item.temporalConflictDelta } : {}),
    signedDelta: Number.isFinite(item.signedDelta) ? item.signedDelta : null,
    crag: item.crag || null,
    ...(item.mathKernelProvenance ? { mathKernelProvenance: item.mathKernelProvenance } : {}),
    ...(item.evidenceScore !== undefined ? { evidenceScore: item.evidenceScore } : {}),
    ...(item.rankScore !== undefined ? { rankScore: item.rankScore } : {}),
    ...(item.retrievalRole ? { retrievalRole: item.retrievalRole } : {}),
    ...(item.continuationAnchor ? { continuationAnchor: item.continuationAnchor } : {}),
    ...(item.relationalProvenance ? { relationalProvenance: item.relationalProvenance } : {}),
    ...(item.residualSecondHopScore !== undefined ? { residualSecondHopScore: item.residualSecondHopScore } : {}),
    ...(item.residualCosine !== undefined ? { residualCosine: item.residualCosine } : {}),
    ...(item.residualERare !== undefined ? { residualERare: item.residualERare } : {}),
    ...(item.residualSExact !== undefined ? { residualSExact: item.residualSExact } : {}),
    ...(Array.isArray(item.evidenceFeatures) ? { evidenceFeatures: item.evidenceFeatures } : {}),
    ...(item.evidenceLogOddsNats !== undefined ? { evidenceLogOddsNats: item.evidenceLogOddsNats } : {}),
    ...(item.evidenceProb !== undefined ? { evidenceProb: item.evidenceProb } : {}),
    ...(item.calibrationScale ? { calibrationScale: item.calibrationScale } : {}),
    ...(item.fallbackFromModelKey !== undefined ? { fallbackFromModelKey: item.fallbackFromModelKey } : {}),
    ...(item.signedScore !== undefined ? { signedScore: item.signedScore, signedDelta: item.signedDelta } : {}),
    ...(item.signedRank !== undefined ? { signedRank: item.signedRank } : {}),
    ...(item.suppressionTier !== undefined ? { suppressionTier: item.suppressionTier } : {}),
    ...(item.appendOnlySupersedeBlocked ? { appendOnlySupersedeBlocked: true } : {}),
    ...(item.cascadeMatchMode ? { cascadeMatchMode: item.cascadeMatchMode } : {}),
    ...(item.lexicalSupersedeDiagnostic ? { lexicalSupersedeDiagnostic: item.lexicalSupersedeDiagnostic } : {}),
    validUntil: item.validUntil ?? null,
    ...(item.validFrom !== undefined ? { validFrom: item.validFrom } : {}),
    ...(item.epoch !== undefined ? { epoch: item.epoch } : {}),
    ...(item.sourceEpoch !== undefined ? { sourceEpoch: item.sourceEpoch } : {}),
    ...(item.revision !== undefined ? { revision: item.revision } : {}),
    ...(item.generation !== undefined ? { generation: item.generation } : {}),
    ...(item.factKey !== undefined ? { factKey: item.factKey } : {}),
    ...(item.originRootId !== undefined ? { originRootId: item.originRootId } : {}),
    ...(item.derivedFrom !== undefined ? { derivedFrom: item.derivedFrom } : {}),
    ...(item.isDerivedSummary !== undefined ? { isDerivedSummary: Boolean(item.isDerivedSummary) } : {}),
    ...(Array.isArray(item.parents) ? { parents: item.parents } : {}),
    ...(item.revoked !== undefined ? { revoked: Boolean(item.revoked) } : {}),
    ...(item.deleted !== undefined ? { deleted: Boolean(item.deleted) } : {}),
    ...(item.redacted !== undefined ? { redacted: Boolean(item.redacted) } : {}),
    ...(item.accessDenied !== undefined ? { accessDenied: Boolean(item.accessDenied) } : {}),
    ...(item.readable !== undefined ? { readable: Boolean(item.readable) } : {}),
    ...(item.private !== undefined ? { private: Boolean(item.private) } : {}),
    ...(item.contextEvidence && typeof item.contextEvidence === 'object' ? { contextEvidence: item.contextEvidence } : {}),
    ...(item.evidenceState !== undefined ? { evidenceState: item.evidenceState } : {}),
    ...(item.structuredEvidence === true ? { structuredEvidence: true } : {}),
    ...(item.supersedeReason ? { supersedeReason: item.supersedeReason } : {}),
    ...(item.promotedFromSupersede ? { promotedFromSupersede: item.promotedFromSupersede } : {}),
    t: item.t || null,
    session: item.session || null,
    seq: item.seq !== undefined ? item.seq : null,
    echoSourceId: item.echoSourceId || null,
    wordOrd: item.wordOrd !== undefined ? item.wordOrd : null,
    windowOrd: item.windowOrd !== undefined ? item.windowOrd : null,
    charStart: item.charStart !== undefined ? item.charStart : null,
    charEnd: item.charEnd !== undefined ? item.charEnd : null,
    ...(item.hitWindowText ? { hitWindowText: item.hitWindowText } : {}),
    ...(item.batchTemplateDemoted ? { batchTemplateDemoted: true } : {}),
    ...(item.viaToolPtr ? { viaToolPtr: item.viaToolPtr, viaToolSymbol: item.viaToolSymbol } : {}),
    ...(item.viaHomophoneFrom ? { viaHomophoneFrom: item.viaHomophoneFrom, viaHomophoneTo: item.viaHomophoneTo } : {}),
    ...(item.deonticGuard ? { deonticGuard: item.deonticGuard } : {}),
    rowId: item.rowId !== undefined ? item.rowId : null,
    ledgerType: item.ledgerType || null,
    ref: item.ref || null,
    snippet: item.snippet || '',
    exactSymbolsMatched: item.overlap ? item.overlap.matchedSymbols : [],
    lexicalCoverage: item.overlap ? Number(item.overlap.lexicalCoverage.toFixed(4)) : 0,
    weightedLexicalCoverage: item.overlap ? Number((item.overlap.weightedLexicalCoverage ?? item.overlap.lexicalCoverage ?? 0).toFixed(4)) : 0,
    onlyGenericHits: Boolean(item.overlap && item.overlap.onlyGenericHits),
    ...(item.semanticProposal ? { semanticProposal:true } : {}),
    ...(item.speakerSupport ? {speakerSupport:item.speakerSupport} : {}),
    ...(item.selectorSupport ? {selectorSupport:item.selectorSupport} : {}),
    ...(item.directedTypedSupport !== undefined ? { directedTypedSupport:item.directedTypedSupport, directedContradiction:item.directedContradiction } : {}),
    ...(item.directedCoverage !== undefined ? { directedCoverage: item.directedCoverage } : {}),
    ...(item.directedAsymmetry !== undefined ? { directedAsymmetry: item.directedAsymmetry } : {}),
    ...(item.directedRescueGain !== undefined ? { directedRescueGain: item.directedRescueGain } : {}),
    ...(item.directedConflictRate !== undefined ? { directedConflictRate: item.directedConflictRate } : {}),
    ...(item.directedConflictC ? { directedConflictC: item.directedConflictC } : {}),
    ...(item.directedLift !== undefined ? { directedLift: item.directedLift } : {}),
    ...(item.directedState ? { directedState: item.directedState } : {}),
    ...(item.directedRescued ? { directedRescued: true } : {}),
    ...(item.directedEvolutionAware ? { directedEvolutionAware: true } : {}),
  });

  // ECHO-4.7-B: Read-only deonticGuard (never alters CRAG verdict or negationBoost)
  const deonticGuard = !crag.abstained
    ? evaluateDeonticGuard(q, rankedCandidates.slice(0, 12), intent)
    : null;
  if (deonticGuard && deonticGuard.triggered && deonticGuard.evidencePtr) {
    for (const item of rankedCandidates) {
      if ((item.ptr || item.key) === deonticGuard.evidencePtr) {
        item.deonticGuard = deonticGuard;
        break;
      }
    }
  }

  // ECHO-4.7-C Part 1: Reuse read-only epistemicHint computed inside evaluateCragGate
  // (strictly NEVER mutates crag.verdict / confidence / abstained / cragState / locks!)
  const epistemicHint = crag?.epistemicHint ?? computeEpistemicHint(q, crag, preSignedCandidates);

  // Post-gate only. Keep scope, authority, temporal cuts and top-1 intact.
  const continuation = continueFromStore(db, q, rankedCandidates, {
    limit: Number.isSafeInteger(opts.continuationLimit)
      ? Math.max(1, Math.min(limit, opts.continuationLimit)) : limit,
    protectedPtr: deonticGuard?.evidencePtr,
    trusted: hasExplicitViewer && !nonOwner && opts.viewer?.role === 'owner' &&
      viewer?.role === 'owner' && viewer.scene === 'direct',
    disabled: crag.abstained || crag.conflicts?.length > 0 || opts.continuation === false ||
      opts.includeQuarantined === true || opts.includeTranscripts === true ||
      !!opts.bitemporalCut || !!opts.bitemporalResolution || !!opts.unresolvedConflicts?.length ||
      process.env.AGENT_SOUL_ECHO_CONTINUATION === '0' || !!temporalSpec.ordinalAnchor ||
      opts.includeNonDialogue === true || !!opts.rerankerFn || opts.includeInjected === true,
    // Reuse the authorised local FTS path, never the embedder, the LLM or
    // the external reranker. A child query may only narrow the parent.
    lookup: opts.enableBridgeTwoHop === false || opts.continuationLookup === false ||
      opts.signal?.aborted || !!opts.bitemporalEdges?.length || intent.hasNegation ||
      deonticGuard?.triggered || opts.includeAttempts === true ? null : (label, anchor, _scope, accepts) => {
      const probe = { ...opts, echoSourceId: anchor.echoSourceId, ftsCandidateLimit: 30, limit: 8 };
      const child = classifyQueryIntent(label);
      const parts = extractQueryUnits(label, child);
      overlapState.set(parts, { score: compileSingleDocumentBm25f(label), memo: new Map() });
      const hygiene = { ...hygieneCtx, quarantinedSet: loadActiveQuarantinedSet(db),
        filtered: { total: 0, injection: 0, secondhand_transcript: 0, quarantined: 0 } };
      const found = searchFtsChannel(db, label, child, parts, probe, viewerCtx, hygiene);
      if (!found.status.available || found.status.degraded || found.items.length >= probe.limit) return [];
      const filtered = found.items.filter(item => withinRetrievalScope(item, probe) &&
        accepts(item) && !checkNegativeConditionForCandidate(item.ptr, null, item.text, q, conditionCtx));
      if (filtered.length < 2 || filtered.length > 6) return [];
      const collisions = new Map();
      if (filtered.some(r => isPointerAmbiguousInDb(db, r.ptr, collisions))) return [];
      const pool = fuseHybridCandidates({
        ftsItems: filtered, weights: { fts: 1, vector: 0, ledger: 0 }, query: label, intent: child,
        selectionLimit: probe.limit, k: effRrfK, supersededMap: ledgerRes.supersededMap,
        supersededPenalty: opts.supersededPenalty, batchTemplateSignatures,
      });
      refreshLedgerEvidence(db, [], [], pool, probe, viewerCtx, hygiene);
      if (pool.length !== filtered.length || pool.some(row => row.superseded || row.suppressedBy)) return [];
      const gate = evaluateCragGate({ query: label, intent: child, candidates: pool,
        geometry: effectiveCragGeometry(pool), thresholds: cragContext.thresholds, k: effRrfK });
      if (gate.abstained || gate.conflicts?.length) return [];
      // Do not export rank, confidence or matched lexical spans from the
      // implicit label as if the caller had explicitly asked about it.
      return filtered.map(item => ({
        key: item.key, kind: item.kind, surface: item.surface, ptr: item.ptr, session: item.session,
        seq: item.seq, t: item.t, role: item.role, wordOrd: item.wordOrd, echoSourceId: item.echoSourceId,
        text: item.text, snippet: item.snippet, channels: ['fts'], ranks: {}, authority: 'echo_word',
        score: 0, rrfScore: 0, overlap: evaluateTextOverlap(item.text, intent, units),
      }));
    },
  });
  rankedCandidates = continuation.items;
  const finalResults = crag.abstained
    ? []
    : rankedCandidates.slice(0, limit).map((item) => cleanResultItem({
      ...item,
      crag: { verdict: crag.verdict, confidence: crag.confidence, abstained: crag.abstained, needsVerification: crag.needsVerification },
    }));

  let evidencePack = null;
  if (opts.packByInheritance === true && !crag.abstained && finalResults.length > 0) {
    const rawForPack = rankedCandidates.slice(0, limit).map((item, idx) => ({
      ...finalResults[idx],
      text: item.text || item.hitWindowText || item.snippet || '',
    }));
    evidencePack = packEchoEvidenceWithInheritance(rawForPack, {
      enableDirectedInheritance: opts.enableDirectedInheritance,
      disableDirectedInheritance: opts.disableDirectedInheritance === true,
      ...(opts.inheritancePackOpts && typeof opts.inheritancePackOpts === 'object' ? opts.inheritancePackOpts : {}),
    });
  }

  const deliveredResults = (opts.replaceResultsWithPacked === true && evidencePack)
    ? evidencePack.kept
    : finalResults;

  // Read-only structural anchor overlay (feature-gated, OFF by default, fault-isolated)
  let structuralAnchors = null;
  if (isStructuralAnchorsEnabled(opts) && !crag.abstained && deliveredResults.length > 0) {
    try {
      const anchorDocs = deliveredResults.map((item, idx) => {
        const text = String(item.hitWindowText || item.snippet || item.text || '');
        const id = String(item.ptr || item.key || item.id || `doc_${idx}`);
        const fields = extractDocumentStructuralFields({ id, text });
        return { id, text, fields };
      });
      const anchorIndex = createStructuralBm25fIndex(anchorDocs.map((d) => ({ id: d.id, text: d.text })));
      const anchorScores = anchorIndex.scoreQuery(q, { limit: Math.min(20, anchorDocs.length) });
      let orderedIds = anchorDocs.map((d) => d.id);
      let orderDiagnostics = null;
      if (anchorDocs.length >= 2) {
        const orderRes = reconstructOrderBeam2Opt(anchorDocs.map((d) => ({ id: d.id, text: d.text })));
        orderedIds = orderRes.orderedIds;
        orderDiagnostics = orderRes.diagnostics || null;
      }
      structuralAnchors = {
        enabled: true,
        ok: true,
        readOnly: true,
        docCount: anchorDocs.length,
        topMatches: anchorScores.map((s) => ({ id: s.id, score: Number((s.score || 0).toFixed(4)), anchorSelected: Boolean(s.anchorSelected) })),
        orderedIds,
        orderDiagnostics,
      };
    } catch (err) {
      structuralAnchors = {
        enabled: true,
        ok: false,
        readOnly: true,
        error: String((err && err.message) || err).slice(0, 180),
      };
    }
  }

  const payload = {
    ok: true,
    engine: 'echo-hybrid-p0',
    query: q,
    intent: {
      type: intent.intent,
      hasExactSymbols: intent.hasExactSymbols,
      exactSymbols: intent.exactSymbols,
      hasNegation: intent.hasNegation,
      negationTerms: intent.negationTerms,
      hasTemporal: intent.hasTemporal,
      temporalTerms: intent.temporalTerms,
      temporalBias: intent.temporalBias,
      temporalExtreme: intent.temporalExtreme || 'none',
    },
    weights: {
      base: intent.weights,
      effective: effectiveWeights,
      rrfK: effRrfK,
    },
    channels,
    geometry,
    ...(opts.includeCragEvidence ? { cragContext, cragEvidence: preSignedCandidates.slice(0, limit) } : {}),
    l0Hits: liveL0?.l0Hits ?? [],
    supersededWarning: liveL0?.supersededWarning ?? null,
    l0BoostApplied: rankedCandidates.some(c => c.l0Boost > 0),
    reranker: rerankOut.meta,
    signedRerank: signedRerankSummary,
    directedInheritance: directedInheritanceSummary,
    evidencePlan,
    ...(evidencePack ? { evidencePack } : {}),
    ...(effectiveRelationalMode !== 'off' || opts.includeRelationalDiagnostics === true ? { relationalRerank: relationalRerankSummary } : {}),
    ...(residualHopDiagnostics ? { residualHopDiagnostics } : {}),
    ...(calibrationScale ? { calibrationScale } : {}),
    ...(derivedClueLayerDiag ? { derivedClueLayer: derivedClueLayerDiag } : {}),
    ...(bitemporalDiagnostics ? { bitemporalDiagnostics } : {}),
    ...(structuralAnchors ? { structuralAnchors } : {}),
    ...(continuation.summary.active ? { continuation: continuation.summary } : {}),
    mathKernelProvenance: mathKernelOut.summary,
    crag,
    ...(deonticGuard ? { deonticGuard } : {}),
    ...(epistemicHint ? { epistemicHint } : {}),
    verdict: crag.verdict,
    decision: crag.decision ?? crag.verdict,
    cragState: crag.cragState,
    conflicts: crag.conflicts || [],
    confidence: crag.confidence,
    abstained: crag.abstained,
    abstainReason: crag.abstainReason,
    counts: {
      returned: deliveredResults.length,
      fused: rankedCandidates.length,
      fts: ftsRes.status.count,
      vector: vecRes.status.count,
      ledger: ledgerRes.status.count,
      hopfield: hopfieldRes.status.count,
      suppressed: crag.abstained ? rankedCandidates.length : Math.max(0, rankedCandidates.length - deliveredResults.length),
    },
    results: deliveredResults,
    items: deliveredResults,
    meta: {
      ledgerChanged,
      hygieneFiltered: { ...hygieneCtx.filtered },
      excludedByNegativeCondition: conditionCtx.excluded,
      evolution: deliveredResults.length > 0 ? buildReadOnlyEvolutionTimeline(deliveredResults) : null,
    },
    stageTimings: {
      ...liveStageTimings,
      totalMs: roundStageMs(performance.now() - perfT0),
    },
    ms: Date.now() - t0,
  };

  if (opts.returnAbstainedCandidates === true && crag.abstained) {
    payload.rawCandidates = rankedCandidates.slice(0, limit).map(cleanResultItem);
  }

  return payload;
}


// Public barrel re-exports preserving exact echo-hybrid-search.mjs API
export { DEFAULT_CRAG_THRESHOLDS, DEFAULT_DIRECTED_INHERITANCE_TOP_N, DEFAULT_HOPFIELD_BETA, DEFAULT_HOPFIELD_LAMBDA, DEFAULT_HOPFIELD_MAX_KEEP, DEFAULT_HOPFIELD_MIN_SEED_SCORE, DEFAULT_HOPFIELD_SCAN_LIMIT, DEFAULT_HOPFIELD_SEED_COUNT, DEFAULT_HOPFIELD_WEIGHT, DEFAULT_SUPERSEDED_PENALTY, INTENT_WEIGHTS, MAX_DIRECTED_INHERITANCE_TOP_N, MULTIHOP_REL_RE, MULTI_SESSION_AGG_RE, RRF_K, applySessionDiversityQuota, classifyQueryIntent, computeEpistemicHint, evaluateDeonticGuard, evaluateTextOverlap, extractDeonticConstraint, extractQueryDomainTerms, getDefaultEchoGenome, isDirectedInheritanceEnabled, isHopfieldEnabled, isResidualSecondHopEnabled, isStructuralAnchorsEnabled, resolveRelationalMode, setDefaultEchoGenome } from './fts.mjs';
export { computeHopfieldExpandedQuery } from './vector.mjs';
export { dedupeSameOriginCandidates, fuseHybridCandidates } from './fusion.mjs';
export { applyDirectedInheritanceShortlistRerank, packEchoEvidenceWithInheritance } from './continuation.mjs';
export { CRAG_STATES, evaluateCragGate } from './crag.mjs';
export { canFastTrackSkipRerank, resolveDerivedClueLayer } from './rerank.mjs';
