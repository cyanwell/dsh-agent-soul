// src/db/echo-hybrid/fusion.mjs — Auto-split domain module from echo-hybrid-search.mjs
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
import { BOOK_TITLE_ENTITY_RE, DEFAULT_CRAG_THRESHOLDS, DEFAULT_DIRECTED_INHERITANCE_TOP_N, DEFAULT_HOPFIELD_WEIGHT, DEFAULT_SUPERSEDED_PENALTY, DEONTIC_FAST_RE, EARLIEST_INIT_CUE_RE, EN_STOP_WORDS, GENERIC_EN_TECH_TERMS, GENERIC_ZH_BIGRAMS, INTENT_WEIGHTS, MULTIHOP_REL_RE, PATH_TWO_SEG_RE, QUOTED_ENTITY_RE, RRF_K, SUPERSEDE_NEG_VOICE_RE, applySessionDiversityQuota, checkNegativeConditionForCandidate, computeBitemporalBoost, computeBitemporalConflictProvenance, computeDeonticBindingForItem, evaluateTextOverlap, extractQueryObjectTerms, extractQueryUnits, isDirectedInheritanceEnabled, ledgerAdmits, normalizeWeightsForChannels, optionalAudienceCols, overlapForRetrieval, overlapState, quoteFtsToken, retirementAdmits, scopedFtsRows, shouldKeepByHygiene, tableExists } from './fts.mjs';
import { applyDirectedInheritanceShortlistRerank } from './continuation.mjs';

function searchLedgerChannel(db, query, intent, units, opts, viewerCtx, hygieneCtx, conditionCtx) {
  const status = { available: false, degraded: false, count: 0, supersededCount: 0, reason: null };
  if (!tableExists(db, 'mo_ledger')) {
    status.reason = 'mo_ledger_missing';
    return { items: [], status, supersededMap: new Map() };
  }

  status.available = true;
  const supersededMap = getSupersededMap(db);
  const hasVis = tableExists(db, 'mo_ledger_visibility');
  let hasMutCol = false;
  try {
    hasMutCol = db.prepare('PRAGMA table_info(mo_ledger)').all().some((c) => String(c.name) === 'mutability');
  } catch { /* ignore */ }
  const mutSelect = hasMutCol ? ', m.mutability' : '';
  const where = [];
  const params = [];
  if (opts.since) {
    where.push('m.t >= ?');
    params.push(opts.since);
  }
  if (opts.until) {
    where.push('m.t <= ?');
    params.push(opts.until);
  }

  const sql = hasVis
    ? `SELECT m.row_id, m.t, m.type, m.text, m.by, m.ref, m.feel, m.by_user${mutSelect}, v.audience, v.scene FROM mo_ledger m LEFT JOIN mo_ledger_visibility v ON v.row_id = m.row_id`
      + (where.length ? ' WHERE ' + where.join(' AND ') : '')
      + ' ORDER BY m.row_id DESC'
    : `SELECT m.row_id, m.t, m.type, m.text, m.by, m.ref, m.feel, m.by_user${mutSelect} FROM mo_ledger m`
      + (where.length ? ' WHERE ' + where.join(' AND ') : '')
      + ' ORDER BY m.row_id DESC';

  const select = db.prepare(sql);
  // Only replacement chains need random access. Keep the common path
  // sequential and do not allocate a second full per-row lookup table.
  const needsReplacement = supersededMap.size > 0;
  const rows = !needsReplacement && typeof select.iterate === 'function'
    ? select.iterate(...params) : select.all(...params);
  const rowById = new Map();
  if (needsReplacement) for (const r of rows) rowById.set(Number(r.row_id), r);

  const matchedById = new Map();
  const makeLedgerItem = (row, overlap, rawScore, supRec, promotedFrom = null) => {
    const rowId = Number(row.row_id);
    const isSup = Boolean(supRec);
    const safeText = viewerCtx.nonOwner ? redactForViewer(String(row.text || ''), viewerCtx.viewer) : String(row.text || '');
    const safeFeel = row.feel != null
      ? (viewerCtx.nonOwner ? redactForViewer(String(row.feel), viewerCtx.viewer) : String(row.feel))
      : null;

    // 现行权威类型微加权（promise / lead / fact 为事实与承诺主轴）
    const typeBonus = (row.type === 'promise' || row.type === 'lead') ? 1.15 : (row.type === 'fact' ? 1.08 : 1.0);
    const negBoost = Number.isFinite(Number(opts.negationBoost)) ? Number(opts.negationBoost) : 1.25;
    const negBonus = (intent.hasNegation && overlap.negationMatched) ? negBoost : 1.0;
    const effectiveScore = rawScore * typeBonus * negBonus * (isSup ? opts.supersededPenalty : 1.0);

    const promotedFromText = promotedFrom && rowById.has(Number(promotedFrom))
      ? String(rowById.get(Number(promotedFrom)).text || '')
      : '';
    const ledgerSourceId = (typeof opts.echoSourceId === 'string' && opts.echoSourceId.trim())
      ? opts.echoSourceId.trim()
      : '__mo_ledger__';
    const ledgerEpoch = Number.isSafeInteger(Number(row.epoch ?? row.revision)) && Number(row.epoch ?? row.revision) > 0
      ? Number(row.epoch ?? row.revision)
      : (Number.isSafeInteger(rowId) && rowId > 0 ? rowId : 1);
    return {
      key: 'mo:' + rowId,
      kind: 'mo_ledger',
      surface: 'ledger',
      ptr: '墨:' + rowId,
      factKey: 'mo:' + rowId,
      echoSourceId: ledgerSourceId,
      sourceId: ledgerSourceId,
      epoch: ledgerEpoch,
      revision: ledgerEpoch,
      structuredEvidence: true,
      rowId,
      ledgerType: row.type,
      t: row.t,
      validFrom: row.t || null,
      by: row.by,
      ref: row.ref || null,
      feel: safeFeel,
      byUser: Boolean(row.by_user),
      text: safeText,
      snippet: safeText.length > 280 ? safeText.slice(0, 280) + '…' : safeText,
      authority: isSup ? 'ledger_superseded' : 'ledger_active',
      mutability: isAppendOnlyLedgerRow(row) ? 'append_only' : (row.mutability || 'mutable'),
      superseded: isSup,
      supersededBy: supRec ? resolveSupersedeTarget(supersededMap, rowId) : null,
      validUntil: supRec ? supRec.validUntil : null,
      supersedeReason: supRec ? supRec.reason : null,
      ...(promotedFrom ? { parents: [{ key: '墨:' + promotedFrom, ptr: '墨:' + promotedFrom }] } : {}),
      ...(isAppendOnlyLedgerRow(row) && supersededMap.has(rowId) ? { appendOnlySupersedeBlocked: true } : {}),
      promotedFromSupersede: promotedFrom,
      promotedFromText,
      overlap,
      ledgerScore: effectiveScore,
      rawLedgerScore: rawScore,
    };
  };

  const activeMoRefs = new Set();
  for (const row of rows) {
    // Preserve all live shared anchors in the same order as the SELECT,
    // including ones that do not match the current request.
    if (row.ref && (!supersededMap.has(Number(row.row_id)) || isAppendOnlyLedgerRow(row))) {
      const norm = normalizeAnchorPtr(row.ref);
      if (norm) activeMoRefs.add(norm);
    }
    if (viewerCtx.hasExplicitViewer) {
      const policy = {
        audience: row.audience || 'self',
        scene: row.scene || 'direct',
      };
      if (!allowed(policy, viewerCtx.viewer)) continue;
    }

    const rowId = Number(row.row_id);
    const moPtr = '墨:' + rowId;
    if (hygieneCtx && !hygieneCtx.includeQuarantined && hygieneCtx.quarantinedSet && hygieneCtx.quarantinedSet.has(moPtr)) {
      hygieneCtx.filtered.quarantined += 1;
      hygieneCtx.filtered.total += 1;
      continue;
    }
    if (checkNegativeConditionForCandidate(moPtr, rowId, String(row.text || ''), query, conditionCtx)) {
      continue;
    }
    const rawSupRec = supersededMap.get(rowId) || null;
    // P0-2 / A1 invariant #4: append_only ledger entries (e.g. diary/experience/feeling) are physically immune to supersede.
    const supRec = isAppendOnlyLedgerRow(row) ? null : rawSupRec;
    if (supRec && opts.excludeSuperseded === true) {
      // 即使排除旧条，仍探测它是否命中以便把它的新替代条目拉上来
      const probeText = String(row.text || '') + (row.feel ? ' ' + String(row.feel) : '');
      const probeOverlap = overlapForRetrieval(probeText,intent,units,retirementAdmits);
      if (probeOverlap) {
        const finalTargetId = resolveSupersedeTarget(supersededMap, rowId);
        if (finalTargetId && rowById.has(finalTargetId) && !matchedById.has(finalTargetId)) {
          const targetRow = rowById.get(finalTargetId);
          if (checkNegativeConditionForCandidate('墨:' + finalTargetId, finalTargetId, String(targetRow.text || ''), query, conditionCtx)) {
            continue;
          }
          const tText = String(targetRow.text || '') + (targetRow.feel ? ' ' + String(targetRow.feel) : '');
          const tOverlap = evaluateTextOverlap(tText, intent, units);
          const promotedRaw = Math.max(
            (tOverlap.exactSymbolCoverage * 4.0) + (tOverlap.lexicalCoverage * 2.0),
            ((probeOverlap.exactSymbolCoverage * 4.0) + (probeOverlap.lexicalCoverage * 2.0)) * 0.95,
          );
          matchedById.set(finalTargetId, makeLedgerItem(targetRow, tOverlap, promotedRaw, null, rowId));
        }
      }
      continue;
    }

    const combinedText = String(row.text || '') + (row.feel ? ' ' + String(row.feel) : '') + (row.ref ? ' ' + String(row.ref) : '');
    const overlap = overlapForRetrieval(combinedText,intent,units,ledgerAdmits);
    if (!overlap) continue;

    const rawScore = (overlap.exactSymbolCoverage * 4.0) + (overlap.lexicalCoverage * 2.2);
    matchedById.set(rowId, makeLedgerItem(row, overlap, rawScore, supRec, null));

    // 若命中了已废止的旧《墨》，自动将其最终生效替代条目拉进候选并确保新结论分高于旧结论
    if (supRec) {
      status.supersededCount += 1;
      const finalTargetId = resolveSupersedeTarget(supersededMap, rowId);
      if (finalTargetId && rowById.has(finalTargetId)) {
        const targetRow = rowById.get(finalTargetId);
        if (
          !checkNegativeConditionForCandidate('墨:' + finalTargetId, finalTargetId, String(targetRow.text || ''), query, conditionCtx)
          && (!viewerCtx.hasExplicitViewer || allowed({ audience: targetRow.audience || 'self', scene: targetRow.scene || 'direct' }, viewerCtx.viewer))
        ) {
          const tText = String(targetRow.text || '') + (targetRow.feel ? ' ' + String(targetRow.feel) : '');
          const tOverlap = evaluateTextOverlap(tText, intent, units);
          const existing = matchedById.get(finalTargetId);
          const boostedRaw = Math.max(
            existing ? existing.rawLedgerScore : 0,
            (tOverlap.exactSymbolCoverage * 4.0) + (tOverlap.lexicalCoverage * 2.2),
            rawScore * 1.05,
          );
          matchedById.set(finalTargetId, makeLedgerItem(targetRow, tOverlap, boostedRaw, null, (existing && existing.promotedFromSupersede) || rowId));
        }
      }
    }
  }

  const out = Array.from(matchedById.values());
  out.sort((a, b) => {
    // 现行有效《墨》对同分或近似分废止旧《墨》天然占优
    if (b.ledgerScore !== a.ledgerScore) return b.ledgerScore - a.ledgerScore;
    if (a.superseded !== b.superseded) return a.superseded ? 1 : -1;
    return b.rowId - a.rowId;
  });

  // 供跨表级联废止传播使用：返回每一条废止关系的旧/新《墨》行文本、锚点 ref 与时间边界（跳过 append_only）
  const supersedeChains = [];
  for (const [oldId, supRec] of supersededMap.entries()) {
    const oldRow = rowById.get(oldId);
    if (!oldRow || isAppendOnlyLedgerRow(oldRow)) continue;
    const finalNewId = resolveSupersedeTarget(supersededMap, oldId);
    const newRow = finalNewId ? rowById.get(finalNewId) : null;
    if (oldRow && newRow) {
      supersedeChains.push({
        oldId,
        newId: finalNewId,
        oldRef: normalizeAnchorPtr(oldRow.ref),
        oldText: String(oldRow.text || ''),
        newText: String(newRow.text || ''),
        validUntil: supRec.validUntil || null,
        oldRow,
        newRow,
      });
    }
  }

  const cap = Math.max(20, Math.min(80, Number(opts.ledgerCandidateLimit) || (opts.limit * 4)));
  status.count = out.length;
  return { items: out.slice(0, cap), status, supersededMap, supersedeChains, activeMoRefs, rowById, makeLedgerItem };
}

const APPEND_ONLY_LEDGER_TYPES = new Set(['diary', 'experience', 'feeling']);

function isAppendOnlyLedgerRow(row) {
  if (!row || typeof row !== 'object') return false;
  if (row.mutability === 'append_only') return true;
  const tp = String(row.type ?? row.ledgerType ?? '').trim().toLowerCase();
  return APPEND_ONLY_LEDGER_TYPES.has(tp);
}

function loadAppendOnlyMoIds(db) {
  const out = new Set();
  if (!db || !tableExists(db, 'mo_ledger', true)) return out;
  try {
    const cols = db.prepare('PRAGMA table_info(mo_ledger)').all();
    const hasMut = cols.some((c) => String(c.name) === 'mutability');
    const sql = hasMut
      ? "SELECT row_id FROM mo_ledger WHERE mutability = 'append_only' OR LOWER(COALESCE(type,'')) IN ('diary','experience','feeling')"
      : "SELECT row_id FROM mo_ledger WHERE LOWER(COALESCE(type,'')) IN ('diary','experience','feeling')";
    for (const r of db.prepare(sql).all()) {
      const rid = Number(r.row_id);
      if (Number.isInteger(rid) && rid > 0) out.add(rid);
    }
  } catch (err) {
    if (isEchoReadLocked(err)) throw err;
  }
  return out;
}

/**
 * P0-1 / A1 invariant #1: Check in SQLite whether an unqualified (namespace, session, seq) pointer
 * collides across >1 distinct `echo_source_id` in the database (even when the current query filters
 * to a single `echoSourceId`).
 */
function isPointerAmbiguousInDb(db, rawOrNormPtr, cache = null) {
  if (!db || !rawOrNormPtr) return false;
  const parsed = parseExactScopedPtr(rawOrNormPtr);
  if (!parsed || parsed.kind !== 'word') return false;
  const key = `${parsed.namespace}:${parsed.session}#${parsed.seq}`;
  if (cache && cache.has(key)) return cache.get(key);

  let ambiguous = false;
  try {
    if (tableExists(db, 'echo_words', true)) {
      if (tableExists(db, 'echo_index_sources', true)) {
        const row = db.prepare(
          'SELECT COUNT(DISTINCT w.echo_source_id) AS n' +
          ' FROM echo_words w JOIN echo_index_sources s ON s.echo_source_id = w.echo_source_id' +
          ' WHERE LOWER(s.namespace) = ? AND LOWER(w.session) = ? AND w.seq = ?'
        ).get(parsed.namespace, parsed.session, parsed.seq);
        if (row && Number(row.n) > 1) ambiguous = true;
      } else {
        const row = db.prepare(
          'SELECT COUNT(DISTINCT echo_source_id) AS n FROM echo_words WHERE LOWER(session) = ? AND seq = ?'
        ).get(parsed.session, parsed.seq);
        if (row && Number(row.n) > 1) ambiguous = true;
      }
    }
  } catch (err) {
    if (isEchoReadLocked(err)) throw err;
  }
  if (cache) cache.set(key, ambiguous);
  return ambiguous;
}

function normalizeAnchorPtr(rawPtr) {
  // Preserve namespace (v4log: vs log:) per A1 invariant #1 to prevent cross-namespace collisions.
  return normalizeExactPtr(rawPtr);
}

// ── 跨表级联废止传播（v3.2.0 重构：前置 query 相关性 + oldRow.ref 精确锚点优先 + 严收词面兜底 + 防多主题株连）─
function extractDistinctiveTokens(text) {
  const s = String(text || '');
  const tokens = new Set();
  for (const m of s.matchAll(/[A-Za-z0-9_./:-]{2,}/g)) {
    const low = String(m[0]).toLowerCase();
    if (!EN_STOP_WORDS.has(low)) tokens.add(low);
  }
  const built = buildSearchText(s);
  for (const tk of built.tokens) {
    if (tk.t && tk.t.length >= 2 && !GENERIC_ZH_BIGRAMS.has(tk.t)) {
      tokens.add(tk.t);
    }
  }
  return tokens;
}

// 去掉新《墨》中“替代原 XXX / 废止原 XXX”之后的旧值尾部，避免旧值错误混入 shared 导致 oldOnly 为空
function stripReplacedOldTail(text) {
  return String(text || '').replace(/(?:替代原|取代原|废弃原|废止原|不再使用|淘汰原)[^，。；;\n]*/g, ' ');
}

function applyCascadingSupersede(ftsItems, vectorItems, ledgerItems, supersedeChains, intent, units, makeLedgerItem, activeMoRefs = new Set(), hopfieldItems = [], db = null) {
  if (!Array.isArray(supersedeChains) || supersedeChains.length === 0) {
    return { cascadedWords: 0, lexicalDiagnostics: 0, skippedAmbiguousCrossSource: 0, promotedLedgers: 0 };
  }

  // 1. 前置当前 query 相关性过滤：与当前问句无关的废止链绝不跨表扫描或插队
  const relevantChains = [];
  for (const ch of supersedeChains) {
    const oldOv = evaluateTextOverlap(ch.oldText, intent, units);
    const newOv = evaluateTextOverlap(ch.newText, intent, units);
    const maxSym = Math.max(oldOv.exactSymbolCoverage, newOv.exactSymbolCoverage);
    const maxLex = Math.max(oldOv.weightedLexicalCoverage, newOv.weightedLexicalCoverage);
    if (maxSym <= 0 && maxLex < 0.16) continue;
    relevantChains.push({ ...ch, oldOv, newOv });
  }
  if (relevantChains.length === 0) return { cascadedWords: 0, promotedLedgers: 0 };

  // 2. 预计算每条相关废止链的 oldOnly / newOnly / shared 特征
  const sigs = relevantChains.map((ch) => {
    const oldSet = extractDistinctiveTokens(ch.oldText);
    const newSetClean = extractDistinctiveTokens(stripReplacedOldTail(ch.newText));
    const oldOnly = [];
    const newOnly = [];
    const shared = [];
    for (const t of oldSet) {
      if (newSetClean.has(t)) shared.push(t);
      else oldOnly.push(t);
    }
    for (const t of newSetClean) {
      if (!oldSet.has(t)) newOnly.push(t);
    }
    return { ...ch, oldSet, newSet: newSetClean, oldOnly, newOnly, shared };
  });

  const existingLedgerIds = new Set(ledgerItems.map((x) => x.rowId).filter((x) => x != null));
  let cascadedWords = 0;
  let lexicalDiagnostics = 0;
  let skippedAmbiguousCrossSource = 0;
  let promotedLedgers = 0;
  const dbAmbigCache = new Map();

  // Detect ambiguous multi-source pointers sharing identical (namespace, session, seq) per A1 invariant #1
  const ptrSources = new Map();
  for (const list of [ftsItems, vectorItems, hopfieldItems]) {
    if (!Array.isArray(list)) continue;
    for (const it of list) {
      if (!it || it.kind === 'mo_ledger') continue;
      const np = normalizeAnchorPtr(it.ptr);
      const sid = it.echoSourceId ? String(it.echoSourceId).trim().toLowerCase() : null;
      if (!np || !sid) continue;
      let set = ptrSources.get(np);
      if (!set) {
        set = new Set();
        ptrSources.set(np, set);
      }
      set.add(sid);
    }
  }

  const promoteNewLedger = (sig) => {
    if (existingLedgerIds.has(sig.newId) || typeof makeLedgerItem !== 'function') return;
    const newText = String(sig.newRow.text || '') + (sig.newRow.feel ? ' ' + String(sig.newRow.feel) : '');
    const tOverlap = evaluateTextOverlap(newText, intent, units);
    // 删除 1.6 暴力插队保底分：严格按真实重叠度 + 废止链关联相关性评分
    const realRaw = (tOverlap.exactSymbolCoverage * 4.0) + (tOverlap.lexicalCoverage * 2.2);
    const oldRaw = (sig.oldOv.exactSymbolCoverage * 4.0) + (sig.oldOv.lexicalCoverage * 2.2);
    const rawScore = Math.max(realRaw, oldRaw * 0.92);
    if (rawScore <= 0) return;
    ledgerItems.unshift(makeLedgerItem(sig.newRow, tOverlap, rawScore, null, sig.oldId));
    existingLedgerIds.add(sig.newId);
    promotedLedgers += 1;
  };

  const inspectWord = (item) => {
    if (!item || item.kind === 'mo_ledger') return;
    const txt = String(item.text || item.snippet || '');
    if (!txt) return;
    const normItemPtr = normalizeAnchorPtr(item.ptr);
    const isSharedActiveAnchor = Boolean(normItemPtr && activeMoRefs && activeMoRefs.has(normItemPtr));
    const itemMs = item.t ? Date.parse(item.t) : NaN;
    const wordHasNegVoice = SUPERSEDE_NEG_VOICE_RE.test(txt);
    const wordSet = extractDistinctiveTokens(txt);

    for (const sig of sigs) {
      // 时间守卫：明显晚于废止生效时间（> 1 天）的新记录不是旧《墨》的同期历史原文帧
      const validUntilMs = sig.validUntil ? Date.parse(sig.validUntil) : NaN;
      if (Number.isFinite(itemMs) && Number.isFinite(validUntilMs) && itemMs > validUntilMs + 86_400_000) {
        continue;
      }

      // 否定/废止语态守卫：若该原文是在反对/废止旧值（而旧《墨》本身并非否定约束），绝不误判为旧结论帧
      if (wordHasNegVoice && !SUPERSEDE_NEG_VOICE_RE.test(sig.oldText)) {
        continue;
      }

      // 路径 A：仅沿 oldRow.ref 精确锚点压制（严格区分 namespace + DB 级防跨源歧义 + 防 append_only + 不株连共享活跃锚点）
      const anchorExactMatch = Boolean(sig.oldRef && normItemPtr && sig.oldRef === normItemPtr);
      if (anchorExactMatch) {
        if (isSharedActiveAnchor) continue;
        if (item.mutability === 'append_only' || isAppendOnlyLedgerRow(sig.oldRow)) {
          continue;
        }
        const distinctSids = ptrSources.get(normItemPtr);
        const dbAmbiguous = !sig.oldEchoSourceId && isPointerAmbiguousInDb(db, sig.oldRef, dbAmbigCache);
        if (dbAmbiguous || (distinctSids && distinctSids.size > 1 && !sig.oldEchoSourceId)) {
          // A1 invariant #1 / P0-1: refuse ambiguous cross-source suppression even under single-source query filter
          skippedAmbiguousCrossSource += 1;
          continue;
        }
        if (sig.oldEchoSourceId && item.echoSourceId && String(item.echoSourceId).trim().toLowerCase() !== String(sig.oldEchoSourceId).trim().toLowerCase()) {
          continue;
        }
        item.superseded = true;
        item.supersededBy = sig.newId;
        item.validUntil = sig.validUntil;
        item.authority = 'echo_word_superseded';
        item.cascadedFromMoId = sig.oldId;
        item.cascadeMatchMode = 'anchor_ref';
        cascadedWords += 1;
        promoteNewLedger(sig);
        break;
      }

      // 若该原话已是其他现行活跃《墨》的权威锚点，跳过后续词面诊断
      if (isSharedActiveAnchor) continue;

      // 路径 B（Wave 3 W3-A + A1 不变量 #4）：词面匹配降级为纯诊断字段，绝不连坐降权无精确指针的同主题原话
      if (sig.oldOnly.length === 0 || sig.shared.length === 0) continue;

      let sharedHits = 0;
      for (const t of sig.shared) if (wordSet.has(t)) sharedHits += 1;
      const sharedRatio = sharedHits / sig.shared.length;

      let oldOnlyHits = 0;
      for (const t of sig.oldOnly) if (wordSet.has(t)) oldOnlyHits += 1;
      const oldOnlyRatio = oldOnlyHits / sig.oldOnly.length;

      let newOnlyHits = 0;
      for (const t of sig.newOnly) if (wordSet.has(t)) newOnlyHits += 1;
      const newOnlyRatio = sig.newOnly.length > 0 ? newOnlyHits / sig.newOnly.length : 0;

      const oldRelatedCount = sharedHits + oldOnlyHits;
      const multiTopicSafe = txt.length <= 420 || (wordSet.size > 0 && (oldRelatedCount / wordSet.size) >= 0.30);
      const strictOldMatch = (oldOnlyHits >= 2 && oldOnlyRatio >= 0.50)
        || (sig.oldOnly.length === 1 && oldOnlyHits === 1 && oldOnlyRatio === 1.0);
      if (
        sharedHits >= 3
        && sharedRatio >= 0.60
        && strictOldMatch
        && newOnlyRatio < 0.25
        && multiTopicSafe
      ) {
        item.lexicalSupersedeDiagnostic = {
          mode: 'lexical_diagnostic_only',
          matchedOldMoId: sig.oldId,
          newMoId: sig.newId,
        };
        lexicalDiagnostics += 1;
        promoteNewLedger(sig);
        break;
      }
    }
  };

  for (const item of ftsItems) inspectWord(item);
  for (const item of vectorItems) inspectWord(item);
  for (const item of hopfieldItems) inspectWord(item);
  return { cascadedWords, lexicalDiagnostics, skippedAmbiguousCrossSource, promotedLedgers };
}

// ── 路 4：轻量 2-Hop 实体桥接展开（v3.2.0 治理：门控防空转 + 书名号/路径末两段 + DF>60 剔除 + bridgeWeight=0.22）
const BRIDGE_ENTITY_RE = /\b(?:[A-Z][a-z0-9]+(?:[A-Z][A-Za-z0-9]*)+|[a-z]+[A-Z][A-Za-z0-9]{2,}|[A-Z][A-Z0-9]{2,}(?:_[A-Z0-9]+)+|[A-Za-z0-9._-]+\.(?:mjs|js|ts|rs|py|json|sqlite|md))\b/g;

function extractQuotedEntities(text) {
  const src = String(text || '');
  const out = [];
  for (const re of [QUOTED_ENTITY_RE, BOOK_TITLE_ENTITY_RE]) {
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(src)) !== null) {
      const val = String(m[1] || '').trim();
      if (val && !out.includes(val)) out.push(val);
    }
  }
  return out;
}

function probeBridgeEntityDocFreq(db, entity, maxDf = 60) {
  const built = buildSearchText(entity);
  if (!built.tokens.length) return maxDf + 1;
  const expr = built.tokens.length === 1
    ? quoteFtsToken(built.tokens[0].t)
    : '(' + built.tokens.map((x) => quoteFtsToken(x.t)).join(' AND ') + ')';
  try {
    const row = db.prepare(
      'SELECT COUNT(*) AS n FROM (SELECT rowid FROM echo_words_fts WHERE echo_words_fts MATCH ? LIMIT ?)',
    ).get(expr, maxDf + 1);
    return Number(row && row.n) || 0;
  } catch {
    return 0;
  }
}

function extractBridgeEntities(seedItems, query, quotedEntities = []) {
  const qLow = String(query || '').toLowerCase();
  const ordered = seedItems.slice(0, 6).map((seed, idx) => {
    const txt = String((seed && (seed.text || seed.snippet)) || '');
    const hasQuoted = quotedEntities.length > 0 && quotedEntities.some((qe) => txt.includes(qe));
    const seedLex = seed?.overlap?.weightedLexicalCoverage ?? seed?.overlap?.lexicalCoverage ?? 0;
    return { seed, txt, hasQuoted, seedRank: idx + 1, seedLex };
  });
  if (quotedEntities.length > 0) {
    ordered.sort((a, b) => (a.hasQuoted === b.hasQuoted ? a.seedRank - b.seedRank : (a.hasQuoted ? -1 : 1)));
  }

  const bridges = new Map();
  const addBridge = (ent, seed, seedRank, seedLex, hasQuoted, entityKind = 'code') => {
    const clean = String(ent || '').trim();
    const low = clean.toLowerCase();
    if (clean.length < 2 || qLow.includes(low) || EN_STOP_WORDS.has(low) || GENERIC_EN_TECH_TERMS.has(low)) return;
    let rec = bridges.get(low);
    if (!rec) {
      rec = { entity: clean, entityKind, sources: [], sourceKeys: new Set() };
      bridges.set(low, rec);
    } else if (rec.entityKind === 'book' && entityKind !== 'book') {
      rec.entityKind = entityKind;
    }
    if (!rec.sourceKeys.has(seed.key)) {
      rec.sourceKeys.add(seed.key);
      rec.sources.push({ key: seed.key, seedRank, seedLex, hasQuoted });
    }
  };

  for (const item of ordered) {
    const { seed, txt, hasQuoted, seedRank, seedLex } = item;
    if (!txt) continue;

    // 1) 代码标识符 / 驼峰 / 大写常量 / 文件名（硬核跳板实体）
    BRIDGE_ENTITY_RE.lastIndex = 0;
    let m;
    while ((m = BRIDGE_ENTITY_RE.exec(txt)) !== null) {
      if (String(m[0]).length >= 4) addBridge(m[0], seed, seedRank, seedLex, hasQuoted, 'code');
    }
    // 2) 路径末两段（如 db/echo-reflex.mjs，硬核跳板实体）
    PATH_TWO_SEG_RE.lastIndex = 0;
    while ((m = PATH_TWO_SEG_RE.exec(txt)) !== null) {
      if (m[1]) addBridge(m[1], seed, seedRank, seedLex, hasQuoted, 'path');
    }
    // 3) 书名号中文专名（《...》：弱叙事跳板，仅轻量补充绝不抢强语义 Top-1）
    BOOK_TITLE_ENTITY_RE.lastIndex = 0;
    while ((m = BOOK_TITLE_ENTITY_RE.exec(txt)) !== null) {
      const val = String(m[1] || '').trim();
      if (val.length >= 2 && val.length <= 20) addBridge(val, seed, seedRank, seedLex, hasQuoted, 'book');
    }
  }
  return Array.from(bridges.values()).slice(0, 8);
}

function searchBridgeTwoHopChannel(db, query, intent, units, seedItems, opts, viewerCtx, hygieneCtx) {
  const status = { available: false, degraded: false, count: 0, bridges: [], skippedHighDf: [], reason: null };
  if (opts.enableBridgeTwoHop === false || !tableExists(db, 'echo_words') || !tableExists(db, 'echo_words_fts')) {
    return { items: [], status };
  }
  if (!Array.isArray(seedItems) || seedItems.length === 0) return { items: [], status };

  const quotedEntities = extractQuotedEntities(query);
  const hasExplicitMultiHopCue = MULTIHOP_REL_RE.test(query);
  const top1Seed = seedItems[0];
  const top1WeightedLex = top1Seed?.overlap?.weightedLexicalCoverage ?? top1Seed?.overlap?.lexicalCoverage ?? 0;
  const top1SymCov = top1Seed?.overlap?.exactSymbolCoverage ?? 0;
  const isWeakOneHop = top1WeightedLex < 0.35 && top1SymCov < 0.50;

  // 路 4 触发门控：仅在引号/书名号专名、显式多跳关系词或 1-hop 弱命中时触发（消灭 65% 空转）
  if (quotedEntities.length === 0 && !hasExplicitMultiHopCue && !isWeakOneHop) {
    status.reason = 'bridge_gate_not_needed';
    return { items: [], status };
  }

  // 若 1-hop Top-1 已经直接高覆盖回答了原问句（无需多跳），跳过桥接避免次生干扰
  if (top1Seed && (top1Seed.overlap?.lexicalCoverage || 0) >= 0.58 && quotedEntities.length === 0) {
    status.reason = 'top1_direct_sufficient';
    return { items: [], status };
  }

  // 仅当 1-hop 种子确实具备实质词面重合（不是纯泛词噪音）且携带着新桥接实体时触发 2-hop
  const validSeeds = seedItems.slice(0, 5).filter((s) => (s.overlap?.weightedLexicalCoverage || 0) >= 0.14);
  if (validSeeds.length === 0) return { items: [], status };

  const seedInfoByKey = new Map();
  validSeeds.forEach((s, idx) => {
    const txt = String(s.text || s.snippet || '');
    seedInfoByKey.set(s.key, {
      seedRank: idx + 1,
      seedLex: s.overlap?.weightedLexicalCoverage ?? s.overlap?.lexicalCoverage ?? 0,
      hasQuoted: quotedEntities.length > 0 && quotedEntities.some((qe) => txt.includes(qe)),
      text: txt,
    });
  });

  const rawBridges = extractBridgeEntities(validSeeds, query, quotedEntities);
  if (rawBridges.length === 0) return { items: [], status };

  // FTS 文档频次 > 60 泛实体剔除（防止高频通用类名/文件名把 2-hop 变全库噪音广播）
  const maxBridgeDf = Number.isFinite(Number(opts.maxBridgeDocFreq)) ? Number(opts.maxBridgeDocFreq) : 60;
  const bridges = [];
  for (const b of rawBridges) {
    const df = probeBridgeEntityDocFreq(db, b.entity, maxBridgeDf);
    if (df > maxBridgeDf) {
      status.skippedHighDf.push(b.entity);
      continue;
    }
    bridges.push(b);
    if (bridges.length >= 6) break;
  }
  if (bridges.length === 0) {
    status.reason = 'all_bridges_too_generic';
    return { items: [], status };
  }

  status.available = true;
  status.bridges = bridges.map((b) => b.entity);

  const sources = new Map();
  try {
    for (const s of db.prepare("SELECT echo_source_id, namespace, source_version FROM echo_index_sources WHERE state='committed'").all()) {
      sources.set(s.echo_source_id, { namespace: s.namespace || 'log', sourceVersion: s.source_version || null });
    }
  } catch { /* ignore */ }

  const clauses = [];
  for (const b of bridges) {
    const built = buildSearchText(b.entity);
    if (built.tokens.length === 1) clauses.push(quoteFtsToken(built.tokens[0].t));
    else if (built.tokens.length >= 2) clauses.push('(' + built.tokens.map((x) => quoteFtsToken(x.t)).join(' AND ') + ')');
  }
  if (clauses.length === 0) return { items: [], status };

  const expr = clauses.join(' OR ');
  const results = [];
  const seenKeys = new Set();

  try {
    const ftsRows = scopedFtsRows(db, true, expr, 24, opts);
    if (ftsRows.length > 0) {
      const rids = ftsRows.map((r) => Number(r.rid));
      const audCols = optionalAudienceCols(db, 'echo_words', 'w');
      const rows = db.prepare(
        'SELECT w.rowid AS rid, w.echo_source_id, w.word_ord, w.session, w.ws, w.seq, w.t, w.role, w.kind, w.content_class, w.text' + audCols
        + ' FROM echo_words w WHERE w.rowid IN (' + rids.map(() => '?').join(',') + ')',
      ).all(...rids);

      for (const row of rows) {
        const src = sources.get(row.echo_source_id);
        if (!src) continue;
        if (!opts.includeNonDialogue && row.content_class && row.content_class !== 'dialogue') continue;
        if (viewerCtx.hasExplicitViewer && !allowed(inferAudienceFromStorageRow(row), viewerCtx.viewer)) continue;
        const key = 'w:' + row.echo_source_id + ':' + Number(row.word_ord);
        if (seenKeys.has(key)) continue;

        const rawText = String(row.text || '');
        const bridgePtr = makePtr(src.namespace, row.session, Number(row.seq));
        if (!shouldKeepByHygiene(bridgePtr, rawText, hygieneCtx)) continue;
        const low = rawText.toLowerCase();
        const rowHasQuoted = quotedEntities.length > 0 && quotedEntities.some((qe) => rawText.includes(qe));
        const candSeed = seedInfoByKey.get(key) || null;

        // Forward-Only 2-hop 守卫：只接受来自“非自身”源种子的正向桥接跳转，
        // 严禁从高覆盖属性答案文档反向跳回引号主体起跳句或更低覆盖的 1-hop 种子。
        const hitBridges = [];
        for (const b of bridges) {
          if (!low.includes(b.entity.toLowerCase())) continue;
          const validSources = b.sources.filter((s) => {
            if (s.key === key) return false;
            if (quotedEntities.length > 0 && rowHasQuoted && !s.hasQuoted) return false;
            if (candSeed && !s.hasQuoted && s.seedRank < candSeed.seedRank && s.seedLex > candSeed.seedLex + 0.10) return false;
            return true;
          });
          if (validSources.length > 0) {
            validSources.sort((a, c) => (a.hasQuoted === c.hasQuoted ? a.seedRank - c.seedRank : (a.hasQuoted ? -1 : 1)));
            hitBridges.push({ entity: b.entity, entityKind: b.entityKind || 'code', bestSource: validSources[0] });
          }
        }
        if (hitBridges.length === 0) continue;

        seenKeys.add(key);
        const overlap = evaluateTextOverlap(rawText, intent, units);
        // 第 2 跳闭合强度：命中高排名种子的桥接实体 + 与原问句残余属性词（如阈值/心跳/周期/策略）的覆盖
        const bestBridge = hitBridges[0].bestSource;
        const hopScore = (1.5 / bestBridge.seedRank) + (overlap.weightedLexicalCoverage * 3.0) + (overlap.lexicalCoverage * 1.5);
        const safeText = viewerCtx.nonOwner ? redactForViewer(rawText, viewerCtx.viewer) : rawText;

        results.push({
          key,
          kind: 'echo_word',
          surface: 'bridge_2hop',
          ptr: makePtr(src.namespace, row.session, Number(row.seq)),
          echoSourceId: row.echo_source_id,
          namespace: src.namespace,
          wordOrd: Number(row.word_ord),
          session: row.session,
          seq: Number(row.seq),
          t: row.t,
          role: row.role || null,
          text: safeText,
          snippet: safeText.length > 280 ? safeText.slice(0, 280) + '…' : safeText,
          authority: 'echo_bridge_2hop',
          superseded: false,
          supersededBy: null,
          validUntil: null,
          bridgedVia: hitBridges.map((b) => b.entity),
          bridgeHardEntity: hitBridges.some((b) => b.entityKind !== 'book'),
          bridgedFromQuoted: Boolean(bestBridge.hasQuoted && !rowHasQuoted),
          bridgeSeedText: (seedInfoByKey.get(bestBridge.key) && seedInfoByKey.get(bestBridge.key).text) || '',
          overlap,
          hopScore,
        });
      }
    }
  } catch (err) {
    status.degraded = true;
    status.reason = String((err && err.message) || err).slice(0, 120);
  }

  results.sort((a, b) => b.hopScore - a.hopScore);
  status.count = results.length;
  return { items: results.slice(0, 12), status };
}

function originPtrKey(item) {
  const ptr = String(item?.ptr || '').trim();
  if (!ptr) return '';
  const idx = ptr.indexOf(':');
  return idx > 0 ? ptr.slice(0, idx).toLowerCase() + ptr.slice(idx) : ptr;
}

function hasExplicitVersionRelation(item) {
  if (!item || typeof item !== 'object') return false;
  return Boolean(
    item.superseded === true
    || item.supersededBy
    || item.supersedesId
    || item.supersedesIds
    || item.supersedesPtr
    || item.supersedesPtrs
    || item.supersedes
    || item.conflictsWith,
  );
}

function originContentFingerprint(item) {
  if (!item || typeof item !== 'object') return '';
  if (hasExplicitVersionRelation(item)) return '';
  if (typeof item.contentHash === 'string' && item.contentHash.trim()) {
    return 'h:' + item.contentHash.trim().toLowerCase();
  }
  const raw = String(item.text ?? item.snippet ?? item.hitWindowText ?? '')
    .normalize('NFKC')
    .replace(/\s+/g, ' ')
    .trim()
    .toLowerCase();
  return raw.length >= 16 ? 't:' + raw : '';
}

function isExcludedExternalAttempt(item, includeAttempts = false) {
  if (includeAttempts === true || !item || typeof item !== 'object') return false;
  if (item.speechState === 'attempt') return true;
  if (item.delivery && typeof item.delivery === 'object') {
    return !classifyExternalDelivery(item.delivery).searchableByDefault;
  }
  return false;
}

/**
 * P0-B 同出处副本按源去重不增票：
 * 同一 echoSourceId 下的相同门牌或相同正文副本仅保留首位，不产生额外排名票数；
 * 不同 echoSourceId 的独立来源记录原样保留，绝不跨源合并。
 */
export function dedupeSameOriginCandidates(candidates, { includeAttempts = false } = {}) {
  return dedupeBySource(candidates,includeAttempts,originContentFingerprint);
}

function dedupeBySource(candidates,includeAttempts,fingerprint) {
  const list = Array.isArray(candidates) ? candidates : [];
  if (list.length === 0) return [];
  const out = [];
  const seenPtrBySource = new Set();
  const seenContentBySource = new Set();
  for (const item of list) {
    if (!item || typeof item !== 'object') continue;
    if (item.echoAside === true || item.autoInjected === true) continue;
    if (isExcludedExternalAttempt(item, includeAttempts)) continue;
    const src = String(item.echoSourceId || item.sourceId || '').trim();
    if (!src) {
      out.push(item);
      continue;
    }
    const ptrK = originPtrKey(item);
    const bodyK = fingerprint(item);
    const fullPtrKey = ptrK ? src + '\u0000p:' + ptrK : '';
    const fullBodyKey = bodyK ? src + '\u0000b:' + bodyK : '';
    if (fullPtrKey && seenPtrBySource.has(fullPtrKey)) continue;
    if (fullBodyKey && seenContentBySource.has(fullBodyKey)) continue;
    if (fullPtrKey) seenPtrBySource.add(fullPtrKey);
    if (fullBodyKey) seenContentBySource.add(fullBodyKey);
    out.push(item);
  }
  return out;
}

// ── 五路动态权重 RRF 融合（FTS5 + Vector + Ledger + Bridge-2Hop + Hopfield灰度, k = 60）───────
export function fuseHybridCandidates({
  ftsItems = [],
  vectorItems = [],
  ledgerItems = [],
  bridgeItems = [],
  hopfieldItems = [],
  weights,
  intent,
  supersededMap = new Map(),
  supersededPenalty = DEFAULT_SUPERSEDED_PENALTY,
  k = RRF_K,
  ledgerNormFloor = 0.65,
  ledgerNormSlope = 0.45,
  exactSymbolBoost = 0.65,
  negationBoost = 1.25,
  bridgeWeight = 0.22,
  hopfieldWeight = DEFAULT_HOPFIELD_WEIGHT,
  batchTemplateSignatures = null,
  query = intent?.query || '',
  temporalSpec = null,
  enableBitemporalConflictProvenance = true,
  adaptiveFusion = true,
  selectionLimit = 10,
  enableDirectedInheritance = undefined,
  disableDirectedInheritance = false,
  directedInheritanceTopN = DEFAULT_DIRECTED_INHERITANCE_TOP_N,
  directedInheritanceOpts = null,
  directedInheritanceSummaryOut = null,
  evidencePlan = null,
  includeAttempts = false,
}) {
  // P0-B / P1-B: 同源副本按源去重不增票，并默认排除外部未确认 attempt 与自动旁注。
  // Each candidate object is immutable for the duration of this synchronous
  // fusion pass. Reuse only its normalization; the source namespace remains
  // part of every comparison and no preference or score escapes this call.
  const keys=new WeakMap();
  const fingerprint=item=>{
    let key=keys.get(item);
    if(key===undefined){key=originContentFingerprint(item);keys.set(item,key);}
    return key;
  };
  ftsItems=dedupeBySource(ftsItems,includeAttempts,fingerprint);
  vectorItems=dedupeBySource(vectorItems,includeAttempts,fingerprint);
  ledgerItems=dedupeBySource(ledgerItems,includeAttempts,fingerprint);
  bridgeItems=dedupeBySource(bridgeItems,includeAttempts,fingerprint);
  hopfieldItems=dedupeBySource(hopfieldItems,includeAttempts,fingerprint);
  let missingUnits;
  const fallbackOverlap=text=>{
    if(!missingUnits){
      missingUnits=extractQueryUnits(query,intent||{});
      overlapState.set(missingUnits,{score:compileSingleDocumentBm25f(intent?.query||''),memo:new Map()});
    }
    return evaluateTextOverlap(text,intent,missingUnits);
  };
  evidencePlan = guardVectorContrast(evidencePlan, vectorItems);
  // In proposal mode geometry can open a door to a missing document but
  // cannot vote for its truth, supply a margin or count twice as a channel.
  const proposals = evidencePlan?.role === 'proposal' ? vectorItems : [];
  if (evidencePlan?.role === 'off' || evidencePlan?.role === 'proposal') {
    vectorItems = [];
    hopfieldItems = [];
  }
  let baseWeights = weights || intent?.weights || INTENT_WEIGHTS[intent?.intent] || INTENT_WEIGHTS.balanced;
  if (evidencePlan?.role === 'proposal' || evidencePlan?.role === 'off') {
    baseWeights = normalizeWeightsForChannels(baseWeights, {
      fts: ftsItems.length > 0, ledger: ledgerItems.length > 0, vector: false,
    });
  }
  const channelLists = { fts: ftsItems, vector: vectorItems, ledger: ledgerItems, bridge: bridgeItems, hopfield: hopfieldItems };
  const channelScores = {
    fts: ftsItems.map((item, index) => Number.isFinite(Number(item?.channelScore))
      ? Number(item.channelScore)
      : Number.isFinite(Number(item?.overlap?.weightedLexicalCoverage))
        ? Number(item.overlap.weightedLexicalCoverage)
        : Number.isFinite(Number(item?.bm25)) ? Math.log1p(Math.max(0, -Number(item.bm25))) : 1 / (index + 1)),
    vector: vectorItems.map((item, index) => Number(item?.vectorScore ?? item?.cosine ?? item?.score ?? (1 / (index + 1)))),
    ledger: ledgerItems.map((item, index) => Number(item?.ledgerScore ?? item?.channelScore ?? item?.score ?? (1 / (index + 1)))),
    bridge: bridgeItems.map((item, index) => Number(item?.channelScore ?? item?.score ?? (1 / (index + 1)))),
    hopfield: hopfieldItems.map((item, index) => Number(item?.hopfieldScore ?? item?.score ?? (1 / (index + 1)))),
  };
  const channelStats = Object.fromEntries(Object.entries(channelScores).map(([name, values]) => [name, computeChannelSharpness(values)]));
  const activePriors = Object.fromEntries(['fts', 'vector', 'ledger']
    .filter((name) => channelLists[name].length > 0)
    .map((name) => [name, baseWeights[name] ?? 0]));
  const adaptive = adaptChannelWeights(activePriors, channelStats, { topK: selectionLimit, maxRadiusFactor: 4 });
  const extraChannels = ['bridge', 'hopfield'].filter((name) => channelLists[name].length > 0);
  const extraRadii = extraChannels.length > 0
    ? adaptChannelWeights(Object.fromEntries(extraChannels.map((name) => [name, 1])), channelStats, {
      topK: selectionLimit,
      maxRadiusFactor: 4,
    }).radii
    : {};
  const activePriorTotal = Object.values(activePriors).reduce((sum, weight) =>
    sum + (Number.isFinite(Number(weight)) ? Math.max(0, Number(weight)) : 0), 0);
  const calibratedWeights = Object.fromEntries(Object.entries(adaptive.weights)
    .map(([name, weight]) => [name, weight * activePriorTotal]));
  const activeLists = Object.fromEntries(Object.keys(channelLists).map((name) => [
    name,
    adaptiveFusion ? channelLists[name].slice(0, adaptive.radii[name] ?? extraRadii[name] ?? channelLists[name].length) : channelLists[name],
  ]));
  const activeWeights = adaptiveFusion ? { ...baseWeights, ...calibratedWeights } : baseWeights;
  const effectiveBridgeWeight = bridgeWeight;
  const effectiveHopfieldWeight = hopfieldWeight;
  const map = new Map();
  const originKeyMap = new Map();

  const resolveCanonicalEntryKey = (item) => {
    if (map.has(item.key)) return item.key;
    const src = String(item?.echoSourceId || item?.sourceId || '').trim();
    if (!src) return item.key;
    const ptrK = originPtrKey(item);
    if (ptrK) {
      const pk = src + '\u0000p:' + ptrK;
      if (originKeyMap.has(pk)) return originKeyMap.get(pk);
    }
    const bodyK = fingerprint(item);
    if (bodyK) {
      const bk = src + '\u0000b:' + bodyK;
      if (originKeyMap.has(bk)) return originKeyMap.get(bk);
    }
    return item.key;
  };

  const registerOriginKeys = (item, canonicalKey) => {
    const src = String(item?.echoSourceId || item?.sourceId || '').trim();
    if (!src) return;
    const ptrK = originPtrKey(item);
    if (ptrK) originKeyMap.set(src + '\u0000p:' + ptrK, canonicalKey);
    const bodyK = fingerprint(item);
    if (bodyK) originKeyMap.set(src + '\u0000b:' + bodyK, canonicalKey);
  };

  const touch = (item, channelName, rank) => {
    const entryKey = resolveCanonicalEntryKey(item);
    let entry = map.get(entryKey);
    if (!entry) {
      entry = {
        ...item,
        channels: [],
        ranks: { fts: null, vector: null, ledger: null, bridge: null, hopfield: null },
        rrfScore: 0,
        vectorScore: item.vectorScore !== undefined ? item.vectorScore : null,
        proposalVectorScore: null,
        hopfieldScore: item.hopfieldScore !== undefined ? item.hopfieldScore : null,
        bm25: item.bm25 !== undefined ? item.bm25 : null,
        ledgerScore: item.ledgerScore !== undefined ? item.ledgerScore : null,
      };
      map.set(entryKey, entry);
      registerOriginKeys(item, entryKey);
    } else {
      if (item.vectorScore !== undefined && item.vectorScore !== null) {
        if (channelName === 'vector' || entry.vectorScore === null) {
          entry.vectorScore = item.vectorScore;
          entry.rawScore = item.rawScore;
          entry.zScore = item.zScore;
          entry.geometry = item.geometry;
        }
      }
      if (item.hopfieldScore !== undefined && item.hopfieldScore !== null) {
        entry.hopfieldScore = entry.hopfieldScore === null ? item.hopfieldScore : Math.max(entry.hopfieldScore, item.hopfieldScore);
      }
      if (item.charStart !== undefined && item.charStart !== null && entry.charStart == null) {
        entry.charStart = item.charStart;
        entry.charEnd = item.charEnd;
        entry.windowOrd = item.windowOrd;
      } else if (item.windowOrd !== undefined && item.windowOrd !== null && entry.windowOrd == null) {
        entry.windowOrd = item.windowOrd;
      }
      if (item.projectedVector && !entry.projectedVector) {
        entry.projectedVector = item.projectedVector;
      }
      if (item.vector && !entry.vector) {
        entry.vector = item.vector;
      }
      if (item.fallbackFromModelKey !== undefined && entry.fallbackFromModelKey === undefined) {
        entry.fallbackFromModelKey = item.fallbackFromModelKey;
      }
      if (item.hitWindowText && !entry.hitWindowText) {
        entry.hitWindowText = item.hitWindowText;
      }
      if (item.bm25 !== undefined && item.bm25 !== null && entry.bm25 == null) {
        entry.bm25 = item.bm25;
      }
      if (item.superseded && !entry.superseded) {
        entry.superseded = true;
        entry.supersededBy = item.supersededBy ?? entry.supersededBy;
        entry.validUntil = item.validUntil ?? entry.validUntil;
        entry.authority = item.authority || entry.authority;
      }
      if (item.bridgedVia && !entry.bridgedVia) {
        entry.bridgedVia = item.bridgedVia;
      }
      if (item.bridgedFromQuoted && !entry.bridgedFromQuoted) {
        entry.bridgedFromQuoted = true;
      }
      if (item.bridgeHardEntity !== undefined && entry.bridgeHardEntity !== true) {
        entry.bridgeHardEntity = Boolean(item.bridgeHardEntity);
      }
      if (item.bridgeSeedText && !entry.bridgeSeedText) {
        entry.bridgeSeedText = item.bridgeSeedText;
      }
      if (item.overlap) {
        entry.overlap = {
          exactSymbolCoverage: Math.max(entry.overlap?.exactSymbolCoverage || 0, item.overlap.exactSymbolCoverage || 0),
          matchedSymbols: Array.from(new Set([...(entry.overlap?.matchedSymbols || []), ...(item.overlap.matchedSymbols || [])])),
          weakSymbolCoverage: Math.max(entry.overlap?.weakSymbolCoverage || 0, item.overlap.weakSymbolCoverage || 0),
          matchedWeakSymbols: Array.from(new Set([...(entry.overlap?.matchedWeakSymbols || []), ...(item.overlap.matchedWeakSymbols || [])])),
          lexicalCoverage: Math.max(entry.overlap?.lexicalCoverage || 0, item.overlap.lexicalCoverage || 0),
          weightedLexicalCoverage: Math.max(entry.overlap?.weightedLexicalCoverage || 0, item.overlap.weightedLexicalCoverage || 0),
          exactAsciiMatched: Math.max(entry.overlap?.exactAsciiMatched || 0, item.overlap.exactAsciiMatched || 0),
          stemAsciiMatched: Math.max(entry.overlap?.stemAsciiMatched || 0, item.overlap.stemAsciiMatched || 0),
          dualFieldBm25fScore: Math.max(entry.overlap?.dualFieldBm25fScore || 0, item.overlap.dualFieldBm25fScore || 0),
          onlyGenericHits: Boolean((entry.overlap?.onlyGenericHits ?? true) && (item.overlap.onlyGenericHits ?? true)),
          negationMatched: Boolean(entry.overlap?.negationMatched || item.overlap.negationMatched),
        };
      }
    }

    if (!entry.channels.includes(channelName)) entry.channels.push(channelName);
    if (entry.ranks[channelName] === null || rank < entry.ranks[channelName]) {
      entry.ranks[channelName] = rank;
    }
  };

  activeLists.fts.forEach((item, idx) => touch(item, 'fts', idx + 1));
  activeLists.vector.forEach((item, idx) => touch(item, 'vector', idx + 1));
  activeLists.ledger.forEach((item, idx) => touch(item, 'ledger', idx + 1));
  activeLists.bridge.forEach((item, idx) => touch(item, 'bridge', idx + 1));
  activeLists.hopfield.forEach((item, idx) => touch(item, 'hopfield', idx + 1));
  for (const proposal of proposals) {
    if (!proposal?.key) continue;
    const canonicalKey = resolveCanonicalEntryKey(proposal);
    if (map.has(canonicalKey)) {
      const existing = map.get(canonicalKey);
      if (proposal.fallbackFromModelKey !== undefined) {
        existing.fallbackFromModelKey = proposal.fallbackFromModelKey;
      }
      // v4.5.1: In proposal mode, attach read-only proposalVectorScore strictly to
      // already-retrieved FTS entries without mutating channels, vectorScore, or rrfScore.
      if (evidencePlan?.role === 'proposal' && existing.channels.includes('fts')) {
        const pScore = Number(proposal.rawScore ?? proposal.vectorScore);
        if (Number.isFinite(pScore)) {
          existing.proposalVectorScore = existing.proposalVectorScore == null
            ? pScore
            : Math.max(existing.proposalVectorScore, pScore);
        }
      }
      continue;
    }
    const text = proposal.text || proposal.hitWindowText || proposal.snippet || '';
    if (!text.trim()) continue;
    const overlap = proposal.overlap || fallbackOverlap(text);
    map.set(proposal.key, {
      ...proposal, overlap, semanticProposal: true, channels: [],
      ranks: { fts: null, vector: null, ledger: null, bridge: null, hopfield: null },
      vectorScore: null, rawScore: null, geometry: null, zScore: null, hopfieldScore: null,
      proposalVectorScore: null,
    });
  }

  // 预计算候选时间范围（供 temporalBias === 'latest' 与 ECHO-4.7-A temporalExtreme === 'earliest' 使用）
  const isEarliestExtremal = intent?.temporalExtreme === 'earliest';
  let minTs = Infinity;
  let maxTs = -Infinity;
  const extremalBoundsBySource = new Map();
  const extremalTimestampsBySource = new Map();
  if (intent.hasTemporal && intent.temporalBias === 'latest') {
    for (const entry of map.values()) {
      const ms = entry.t ? Date.parse(entry.t) : NaN;
      if (Number.isFinite(ms)) {
        if (ms < minTs) minTs = ms;
        if (ms > maxTs) maxTs = ms;
      }
    }
  } else if (isEarliestExtremal) {
    for (const entry of map.values()) {
      const lex = entry.overlap ? Number(entry.overlap.lexicalCoverage || 0) : 0;
      const wLex = entry.overlap && entry.overlap.weightedLexicalCoverage !== undefined
        ? Number(entry.overlap.weightedLexicalCoverage)
        : lex;
      const sCov = entry.overlap ? Number(entry.overlap.exactSymbolCoverage || 0) : 0;
      if (!((wLex >= 0.16 || sCov > 0) && !entry.overlap?.onlyGenericHits)) continue;
      const ms = entry.t ? Date.parse(entry.t) : NaN;
      if (!Number.isFinite(ms)) continue;
      const srcKey = String(entry.echoSourceId || '__default__');
      let b = extremalBoundsBySource.get(srcKey);
      if (!b) {
        b = { min: ms, max: ms };
        extremalBoundsBySource.set(srcKey, b);
      } else {
        if (ms < b.min) b.min = ms;
        if (ms > b.max) b.max = ms;
      }
      let arr = extremalTimestampsBySource.get(srcKey);
      if (!arr) { arr = []; extremalTimestampsBySource.set(srcKey, arr); }
      arr.push(ms);
    }
    for (const arr of extremalTimestampsBySource.values()) {
      arr.sort((a, b) => a - b);
    }
  }
  const tsSpan = maxTs > minTs ? (maxTs - minTs) : 0;
  // ECHO-4.7-B: compute query object terms lazily at most once per fusion call (only if a candidate matches DEONTIC_FAST_RE)
  let cachedDeonticQueryTerms = null;

  const fused = [];
  for (const entry of map.values()) {
    if (!entry.overlap && (entry.text || entry.snippet || entry.hitWindowText)) {
      entry.overlap = fallbackOverlap(entry.text || entry.snippet || entry.hitWindowText);
    }
    const lexCov = entry.overlap ? Number(entry.overlap.lexicalCoverage || 0) : 0;
    const weightedLex = entry.overlap && entry.overlap.weightedLexicalCoverage !== undefined
      ? Number(entry.overlap.weightedLexicalCoverage)
      : lexCov;
    const symCov = entry.overlap ? Number(entry.overlap.exactSymbolCoverage || 0) : 0;
    const vectorRankZ = entry.ranks.vector !== null
      ? (Number.isFinite(entry.zScore) ? entry.zScore : channelStats.vector?.candidateZScores?.[entry.ranks.vector - 1] ?? 0)
      : 0;

    const isHardQuotedTwoHop = Boolean(
      entry.ranks.bridge !== null
      && entry.bridgedFromQuoted
      && entry.bridgeHardEntity !== false
      && (weightedLex >= 0.05 || lexCov >= 0.06),
    );

    let rrf = entry.semanticProposal ? Math.max(symCov, weightedLex) / (k + 1) : 0;
    if (entry.ranks.fts !== null) {
      // 相关性调制 RRF：压制纯靠 FTS OR 宽召回擦边进来的极低词面重叠噪声（硬核 2-hop 闭合保留原 FTS 权重）
      const ftsMod = (symCov > 0 || weightedLex >= 0.22 || isHardQuotedTwoHop)
        ? 1.0
        : (0.35 + 2.95 * Math.max(0, weightedLex));
      const safeFtsMod = !adaptiveFusion || entry.overlap || weightedLex > 0 || symCov > 0 ? ftsMod : 1.0;
      rrf += ((activeWeights.fts ?? 0) * safeFtsMod) / (k + entry.ranks.fts);
    }
    if (entry.ranks.vector !== null) {
      const vecScore = entry.geometry?.mode === 'softwhite'
        ? (entry.zScore ?? computeZScore(entry.vectorScore, entry.geometry)) / DEFAULT_CRAG_THRESHOLDS.highZMin
        : Number(entry.vectorScore ?? 0);
      const vecMod = adaptiveFusion
        ? channelStats.vector.count < 3
          ? 1.0
          : (symCov > 0 || weightedLex >= 0.18 || vectorRankZ >= 1.5)
            ? 1.0 : (0.45 + 0.35 * Math.max(0, Math.min(1, vectorRankZ / 1.5)))
        : (symCov > 0 || weightedLex >= 0.18 || vecScore >= 0.50)
          ? 1.0 : (0.45 + 1.10 * Math.max(0, vecScore));
      rrf += ((activeWeights.vector ?? 0) * vecMod) / (k + entry.ranks.vector);
    }
    if (entry.ranks.bridge !== null) {
      // bridge 仅对「硬核代码/路径实体从引号专名起跳」的真 2-hop 闭合赋予高提权；
      // 弱叙事书名号跳板仅做轻量补充，严禁抢占强语义向量 Top-1。
      if (isHardQuotedTwoHop) {
         rrf += (effectiveBridgeWeight * 3.2) / (k + entry.ranks.bridge);
      } else if (entry.ranks.fts === null) {
        const bBoost = entry.bridgeHardEntity === false
          ? (weightedLex >= 0.14 ? 0.75 : 0.45)
          : (weightedLex >= 0.08 ? 1.15 : 0.75);
         rrf += (effectiveBridgeWeight * bBoost) / (k + entry.ranks.bridge);
      } else {
         rrf += (effectiveBridgeWeight * 0.20) / (k + entry.ranks.bridge);
      }
    }
    if (entry.ranks.hopfield !== null) {
      // CRAG 铁律 3：独立第 5 路权重严格克制在 hopfieldWeight=0.14（低于 bridgeWeight=0.22），
      // 仅按原始查询余弦 rawQueryCos 温和调制，且绝不计入 independentSources 多路共振。
      const hopRankZ = channelStats.hopfield?.candidateZScores?.[entry.ranks.hopfield - 1] ?? 0;
      const rawCos = entry.rawScore ?? entry.vectorScore ?? 0;
      const hopMod = adaptiveFusion
        ? (symCov > 0 || weightedLex >= 0.18 || hopRankZ >= 1.5)
          ? 1.0 : (0.50 + 0.10 * Math.max(0, Math.min(1.5, hopRankZ)))
        : (symCov > 0 || weightedLex >= 0.18 || rawCos >= 0.45)
          ? 1.0 : (0.50 + 1.00 * Math.max(0, rawCos));
      rrf += (effectiveHopfieldWeight * hopMod) / (k + entry.ranks.hopfield);
    }
    if (entry.ranks.ledger !== null) {
      let ledgerW = activeWeights.ledger ?? 0;
      if (entry.kind === 'mo_ledger' && !entry.superseded) {
        const matchStrength = (symCov > 0 && !entry.promotedFromSupersede)
          ? Math.min(1, 0.55 * lexCov + 0.45 * symCov)
          : Math.max(lexCov, symCov);
        if (matchStrength >= 0.25 || entry.promotedFromSupersede) {
          const dualSpan = (activeWeights.fts || 0) + (activeWeights.vector || 0);
          const normWeight = dualSpan * (ledgerNormFloor + ledgerNormSlope * Math.min(1, matchStrength));
          ledgerW = Math.max(ledgerW, normWeight);
        }
      }
      rrf += ledgerW / (k + entry.ranks.ledger);
    }

    let multiplier = 1.0;

    // 1. 多路共振加权：按独立证据源计数（fts 与弱 bridge 同属词面域，hopfield 派生自 vector 严禁计入独立源）
    const independentSources =
      ((entry.ranks.fts !== null || entry.ranks.bridge !== null) ? 1 : 0)
      + (entry.ranks.vector !== null ? 1 : 0)
      + (entry.ranks.ledger !== null ? 1 : 0)
      + ((isHardQuotedTwoHop && entry.ranks.fts !== null) ? 1 : 0);
    const resonantSources = [
      ['fts', entry.ranks.fts],
      ['vector', entry.ranks.vector],
      ['ledger', entry.ranks.ledger],
      ['bridge', entry.ranks.bridge],
    ].filter(([name, rank]) => rank !== null
      && (channelStats[name]?.candidateZScores?.[rank - 1] ?? 0) >= 1.5).length;
    const hasSubstantialRelevance = symCov > 0
      || weightedLex >= 0.16
      || vectorRankZ >= 1.5
      || entry.kind === 'mo_ledger'
      || Boolean(entry.bridgedVia && entry.bridgedVia.length > 0);
    if (independentSources >= 2 && (!adaptiveFusion || resonantSources >= 2) && hasSubstantialRelevance) {
      multiplier *= independentSources >= 3 ? 1.28 : 1.15;
    }

    // 2. 精确符号加权 / 多符号全命中增强 / 缺失衰减（根治稠密向量专有名词失明）
    if (intent.hasExactSymbols) {
      if (symCov > 0) {
        let symMult = 1 + exactSymbolBoost * symCov;
        if ((intent.exactSymbols || []).length >= 2) {
          symMult *= symCov >= 0.99 ? 1.30 : 0.82;
        }
        multiplier *= symMult;
      } else if (!entry.promotedFromSupersede) {
        multiplier *= 0.60;
      }
    }
    // 弱符号（如端口号）仅在已有强符号或实质语义命中时做区分加权（同错误码不同端口），绝不单独免检
    const weakSymCov = entry.overlap ? Number(entry.overlap.weakSymbolCoverage || 0) : 0;
    if ((intent.weakSymbols || []).length > 0 && (symCov > 0 || weightedLex >= 0.16)) {
      multiplier *= weakSymCov > 0 ? (1 + 0.45 * weakSymCov) : 0.72;
    }

    // 2b. Layer 0 批量子智能体模板降权（seq <= 25 前 65 字跨 >= 3 会话碰撞 -> ×0.55，零删除）
    let batchTemplateDemoted = false;
    if (batchTemplateSignatures && batchTemplateSignatures.size > 0 && isBatchTemplateItem(entry, batchTemplateSignatures)) {
      multiplier *= 0.55;
      batchTemplateDemoted = true;
    }

    // 3. 否定/约束词对齐加权（严禁不带否定约束的 bridge / hopfield 二跳文档插队到真实红线前面）
    if (intent.hasNegation) {
      if (entry.overlap && entry.overlap.negationMatched) {
        multiplier *= negationBoost;
      } else if ((entry.channels.includes('bridge') || entry.channels.includes('hopfield')) && entry.channels.length === 1) {
        multiplier *= 0.45;
      } else {
        multiplier *= 0.78;
      }
    } else if (!entry.superseded && !(entry.overlap && entry.overlap.onlyGenericHits)) {
      // ECHO-4.7-B: Orthogonal clause-level deontic binding lift on affirmative queries
      // (does not alter negationBoost or intent.hasNegation path; lazy fast-path regex gate)
      const entryTextForDeontic = entry.text || entry.snippet || entry.hitWindowText || '';
      if (entryTextForDeontic && DEONTIC_FAST_RE.test(entryTextForDeontic)) {
        if (cachedDeonticQueryTerms === null) cachedDeonticQueryTerms = extractQueryObjectTerms(query, intent);
        const dBind = computeDeonticBindingForItem(query, entry, intent, cachedDeonticQueryTerms);
        if (dBind.binding >= 0.55) {
          multiplier *= (1 + 0.14 * dBind.binding);
        }
      }
    }

    // 4. 权威度加权、跨表级联废止压制与最新/最早极值时态偏置（受相关性门控约束，防无关文档抢跑）
    let temporalRole = null;
    let historyOrderRank = null;
    if (isEarliestExtremal) {
      const isRelForExtremal = (weightedLex >= 0.16 || symCov > 0) && !entry.overlap?.onlyGenericHits;
      // AGM justification preservation: relax superseded penalty during earliest queries,
      // strictly preserving entry.superseded === true and validUntil honest markers!
      if (entry.superseded) {
        multiplier *= 0.92;
      }
      if (isRelForExtremal) {
        const ms = entry.t ? Date.parse(entry.t) : NaN;
        const srcKey = String(entry.echoSourceId || '__default__');
        const bounds = extremalBoundsBySource.get(srcKey);
        if (bounds && Number.isFinite(ms)) {
          const span = bounds.max - bounds.min;
          if (span > 0) {
            const antiquity = (bounds.max - ms) / span; // 1 (oldest) .. 0 (newest)
            const txt = String(entry.text || entry.snippet || '');
            const initCue = EARLIEST_INIT_CUE_RE.test(txt) ? 1 : 0;
            multiplier *= (0.86 + 0.34 * Math.pow(antiquity, 1.25)) * (1 + 0.12 * initCue);
          }
          const ordered = extremalTimestampsBySource.get(srcKey) || [];
          const rankIdx = ordered.indexOf(ms);
          if (rankIdx >= 0) historyOrderRank = rankIdx + 1;
          if (span === 0 || ms === bounds.min) temporalRole = 'earliest_origin';
          else if (ms === bounds.max) temporalRole = 'latest_revision';
          else temporalRole = 'intermediate';
        }
      }
    } else if (entry.superseded) {
      multiplier *= supersededPenalty;
    } else if (entry.kind === 'mo_ledger') {
      const temporalBoost = (intent.hasTemporal && intent.temporalBias !== 'past') ? 1.40 : 1.22;
      const supersedeBoost = entry.promotedFromSupersede ? 1.35 : 1.0;
      multiplier *= temporalBoost * supersedeBoost;
    } else if (intent.hasTemporal && intent.temporalBias === 'latest' && (weightedLex >= 0.16 || symCov > 0)) {
      const ms = entry.t ? Date.parse(entry.t) : NaN;
      if (tsSpan > 0 && Number.isFinite(ms)) {
        const recency = (ms - minTs) / tsSpan; // 0 (oldest) .. 1 (newest)
        multiplier *= (0.88 + 0.26 * recency);
      }
      const txt = String(entry.text || entry.snippet || '');
      if (/(?:最新调整|最新升级|现行|已改为|已改|替代原|不再使用|废弃原|废弃|升级为|更新为)/.test(txt)) {
        multiplier *= 1.16;
      }
    }

    const tBoost = temporalSpec ? computeBitemporalBoost(entry, temporalSpec) : 0;
    const score = rrf * multiplier * (1 + tBoost);
    const channelZScores = {};
    for (const channelName of ['fts', 'vector', 'ledger', 'bridge', 'hopfield']) {
      const rank = entry.ranks[channelName];
      if (rank === null) continue;
      const z = channelStats[channelName]?.candidateZScores?.[rank - 1];
      if (Number.isFinite(z)) channelZScores[channelName] = z;
    }
    if (entry.geometry?.mode === 'softwhite' && Number.isFinite(entry.zScore)) {
      channelZScores.vector = entry.zScore;
    }
    fused.push({
      ...entry,
      channelZScores,
      rrfScore: Number(rrf.toFixed(6)),
      score: Number(score.toFixed(6)),
      batchTemplateDemoted,
      temporalBoost: tBoost,
      ...(temporalRole ? { temporalRole } : {}),
      ...(historyOrderRank !== null ? { historyOrderRank } : {}),
      reranked: false,
      rerankScore: null,
    });
  }

  // Bitemporal provenance is an in-memory ranking adjustment. Preserve the
  // retrieval score as evidenceScore and attach bounded diagnostics before sorting.
  if (enableBitemporalConflictProvenance && temporalSpec?.hasTemporal) {
    const provenance = computeBitemporalConflictProvenance(fused, temporalSpec);
    for (let i = 0; i < fused.length; i++) {
      const item = fused[i];
      const temporalProvenance = provenance[i];
      item.evidenceScore = item.score;
      item.temporalProvenance = temporalProvenance;
      item.temporalConflictDelta = temporalProvenance.delta;
      item.temporalRankScore = item.score * (1 + temporalProvenance.delta);
    }
  }

  // 不变量保障：同一条废止链的新《墨》严格高于被它废止的旧《墨》以及级联旧原文帧
  // ECHO-4.7-A: earliest 极值查询跳过“新《墨》强压旧《墨》”强制抬升，但保留 item.superseded 诚实标记
  if (!isEarliestExtremal) {
    const byRowId = new Map();
    for (const item of fused) {
      if (item.kind === 'mo_ledger' && item.rowId != null) byRowId.set(item.rowId, item);
    }
    for (const item of fused) {
      if (item.superseded) {
        const refOldId = item.kind === 'mo_ledger' ? item.rowId : item.cascadedFromMoId;
        const finalNewId = refOldId != null ? resolveSupersedeTarget(supersededMap, refOldId) : item.supersededBy;
        const newer = finalNewId ? byRowId.get(finalNewId) : null;
        if (newer && newer.score <= item.score) {
          newer.score = Number((item.score * 1.40 + 0.001).toFixed(6));
        }
      }
    }
  }

  fused.sort((a, b) => {
    if (Number.isFinite(b.temporalRankScore) && Number.isFinite(a.temporalRankScore)
      && b.temporalRankScore !== a.temporalRankScore) return b.temporalRankScore - a.temporalRankScore;
    if (b.score !== a.score) return b.score - a.score;
    if (a.superseded !== b.superseded) return a.superseded ? 1 : -1;
    return String(a.ptr || '').localeCompare(String(b.ptr || ''));
  });

  // v4.3.2 Directed Information Inheritance I(Q -> D) + three-state C shortlist rerank (toggleable for A0 ablation)
  const directedEnabled = isDirectedInheritanceEnabled({
    enableDirectedInheritance,
    disableDirectedInheritance,
  });
  let finalFused = fused;
  if (directedEnabled && fused.length > 0 && String(query || '').trim()) {
    const dirRes = applyDirectedInheritanceShortlistRerank(fused, query, intent, {
      topN: directedInheritanceTopN,
      evidencePlan,
      supersededMap,
      ...(directedInheritanceOpts && typeof directedInheritanceOpts === 'object' ? directedInheritanceOpts : {}),
    });
    finalFused = dirRes.candidates;
    if (directedInheritanceSummaryOut && typeof directedInheritanceSummaryOut === 'object') {
      Object.assign(directedInheritanceSummaryOut, dirRes.summary);
    }
  } else if (directedInheritanceSummaryOut && typeof directedInheritanceSummaryOut === 'object') {
    Object.assign(directedInheritanceSummaryOut, {
      enabled: directedEnabled,
      applied: false,
      shortlistCount: 0,
      rescuedCount: 0,
      conflictTaggedCount: 0,
      evolutionTaggedCount: 0,
      elapsedMs: 0,
    });
  }

  return applySessionDiversityQuota(finalFused, { query, limit: selectionLimit });
}


// Internal cross-module exports for sibling echo-hybrid modules
export { applyCascadingSupersede, isAppendOnlyLedgerRow, isPointerAmbiguousInDb, loadAppendOnlyMoIds, normalizeAnchorPtr, searchBridgeTwoHopChannel, searchLedgerChannel };
