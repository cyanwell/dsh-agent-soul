// src/db/echo-hybrid/continuation.mjs — Auto-split domain module from echo-hybrid-search.mjs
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
import { DEFAULT_DIRECTED_INHERITANCE_TOP_N, MAX_DIRECTED_INHERITANCE_TOP_N, isDirectedInheritanceEnabled } from './fts.mjs';

const DIRECTED_FOCUS_THRESHOLD_CHARS = 1000;
const DIRECTED_FOCUS_MAX_CHARS = 1200;
const DIRECTED_FOCUS_MAX_FRAGMENTS = 16;
const DIRECTED_WINDOW_CHARS = 600;
const DIRECTED_PAIRWISE_MAX_SCAN = 10;
const EVOLUTION_OVERRIDE_CUE_RE = /(?:最新升级|最新定案|最新调整|现行|已改为|已改|改将|替代原|取代原|不再使用|不再推进|废弃原|废弃|废止|淘汰|升级为|更新为|\b(?:superseded|deprecated|replaced\s+by|no\s+longer|migrated\s+to|switched\s+to|changed\s+to|updated\s+to)\b)/iu;

function collectQueryFocusNeedles(extractedQ) {
  const needles = new Set();
  for (const u of (extractedQ?.units || [])) {
    if (u.value && u.value.length >= 2) {
      needles.add(u.value.toLowerCase());
      if (u.type === 'file_path') {
        const slash = u.value.lastIndexOf('/');
        if (slash >= 0 && u.value.length - slash - 1 >= 3) {
          needles.add(u.value.slice(slash + 1).toLowerCase());
        }
      }
    }
    if (u.subject && u.subject.length >= 2 && u.subject !== 'state') {
      needles.add(u.subject.toLowerCase());
    }
    if (Array.isArray(u.terms)) {
      for (const t of u.terms) {
        if (t && t.length >= 2) needles.add(String(t).toLowerCase());
      }
    }
    if (u.type === 'port_binding') {
      needles.add('port');
      needles.add('端口');
    } else if (u.type === 'identity_name') {
      needles.add('renamed');
      needles.add('call me');
      needles.add('改名');
      needles.add('更名');
      needles.add('改叫');
    }
  }
  return Array.from(needles);
}

/**
 * Query-anchored tight-window focusing for medium/long passages (> 1,000 chars).
 * 1) Finds the highest-concentration local window (<= 600 chars) around the best anchor match
 *    so scattered single-word hits across multi-KB passages do not fabricate fake high coverage.
 * 2) Caps the focused slice to <= 1,200 chars, slashing O(|D|) extraction cost while preserving
 *    100% of concentrated query-bearing clauses and restoring full-document dilution scaling.
 */
function focusCandidateTextForQuery(candidateText, needles) {
  const text = String(candidateText || '');
  if (text.length <= DIRECTED_FOCUS_THRESHOLD_CHARS || needles.length === 0) {
    return { text, fullLengthScale: 1, focused: false, matchedAny: true, windowConcentration: 1 };
  }
  const fragments = text.split(/(?<=[。！？；;!?\n])|\.(?=\s+[A-Za-z\u4e00-\u9fff0-9])/);
  const hits = [];
  const allMatchedNeedles = new Set();
  let offset = 0;
  for (let i = 0; i < fragments.length; i += 1) {
    const frag = fragments[i];
    const start = offset;
    offset += frag.length + 1;
    if (!frag || !frag.trim()) continue;
    const low = frag.toLowerCase();
    const matched = [];
    for (let k = 0; k < needles.length; k += 1) {
      if (low.includes(needles[k])) {
        matched.push(k);
        allMatchedNeedles.add(k);
      }
    }
    if (matched.length > 0) {
      hits.push({ idx: i, start, end: start + frag.length, matched });
    }
  }
  if (hits.length === 0) {
    return { text: '', fullLengthScale: 1, focused: true, matchedAny: false, windowConcentration: 0 };
  }

  // Sliding local window (<= DIRECTED_WINDOW_CHARS) to find best concentrated anchor region
  let bestWinCount = 0;
  let bestWinSpan = Infinity;
  let bestWinStartHit = 0;
  let bestWinEndHit = 0;
  let right = 0;
  const winNeedleFreq = new Map();
  for (let left = 0; left < hits.length; left += 1) {
    if (right < left) {
      right = left;
      winNeedleFreq.clear();
    }
    while (right < hits.length && (hits[right].end - hits[left].start) <= DIRECTED_WINDOW_CHARS) {
      for (const nk of hits[right].matched) {
        winNeedleFreq.set(nk, (winNeedleFreq.get(nk) || 0) + 1);
      }
      right += 1;
    }
    const endIdx = Math.max(left, right - 1);
    const distinct = winNeedleFreq.size;
    const span = hits[endIdx].end - hits[left].start;
    if (distinct > bestWinCount || (distinct === bestWinCount && span < bestWinSpan)) {
      bestWinCount = distinct;
      bestWinSpan = span;
      bestWinStartHit = left;
      bestWinEndHit = endIdx;
    }
    // Also ensure single-fragment hit longer than DIRECTED_WINDOW_CHARS is considered
    if (right === left) {
      const singleDistinct = hits[left].matched.length;
      if (singleDistinct > bestWinCount) {
        bestWinCount = singleDistinct;
        bestWinSpan = hits[left].end - hits[left].start;
        bestWinStartHit = left;
        bestWinEndHit = left;
      }
    } else {
      for (const nk of hits[left].matched) {
        const nextC = (winNeedleFreq.get(nk) || 0) - 1;
        if (nextC <= 0) winNeedleFreq.delete(nk);
        else winNeedleFreq.set(nk, nextC);
      }
    }
  }

  const totalMatchedDistinct = Math.max(1, allMatchedNeedles.size);
  let windowConcentration = bestWinCount / totalMatchedDistinct;
  if (bestWinCount <= 1 && needles.length >= 2) {
    windowConcentration = Math.min(windowConcentration, 1 / Math.min(needles.length, 3));
  }

  // Build focused slice anchored strictly around the best concentrated window first
  const keepIndices = new Set();
  const addWithNeighbors = (fragIdx) => {
    if (fragIdx > 0 && keepIndices.size < DIRECTED_FOCUS_MAX_FRAGMENTS) keepIndices.add(fragIdx - 1);
    if (keepIndices.size < DIRECTED_FOCUS_MAX_FRAGMENTS) keepIndices.add(fragIdx);
    if (fragIdx + 1 < fragments.length && keepIndices.size < DIRECTED_FOCUS_MAX_FRAGMENTS) keepIndices.add(fragIdx + 1);
  };
  for (let h = bestWinStartHit; h <= bestWinEndHit && keepIndices.size < DIRECTED_FOCUS_MAX_FRAGMENTS; h += 1) {
    addWithNeighbors(hits[h].idx);
  }
  // If budget remains and another hit carries multiple distinct needles, include top secondary anchor
  if (keepIndices.size < DIRECTED_FOCUS_MAX_FRAGMENTS) {
    let secondaryHit = null;
    for (let h = 0; h < hits.length; h += 1) {
      if (h >= bestWinStartHit && h <= bestWinEndHit) continue;
      if (hits[h].matched.length >= 2 && (!secondaryHit || hits[h].matched.length > secondaryHit.matched.length)) {
        secondaryHit = hits[h];
      }
    }
    if (secondaryHit) addWithNeighbors(secondaryHit.idx);
  }

  const ordered = Array.from(keepIndices).sort((a, b) => a - b);
  let focusedText = '';
  for (const idx of ordered) {
    const piece = fragments[idx].trim();
    if (!piece) continue;
    if (focusedText.length + piece.length + 1 > DIRECTED_FOCUS_MAX_CHARS && focusedText.length > 0) break;
    focusedText = focusedText ? `${focusedText} ${piece}` : piece;
  }
  const fullTokens = Math.max(1, estimateTokensLite(text));
  const focusedTokens = Math.max(1, estimateTokensLite(focusedText));
  const fullLengthScale = Math.max(1, fullTokens / focusedTokens);
  return {
    text: focusedText,
    fullLengthScale,
    focused: true,
    matchedAny: true,
    windowConcentration: Number(windowConcentration.toFixed(6)),
  };
}

function parseCandidateTimestampMs(item) {
  if (!item || typeof item !== 'object') return NaN;
  if (Number.isFinite(Number(item.ts))) return Number(item.ts);
  if (item.t) {
    const ms = Date.parse(String(item.t));
    if (Number.isFinite(ms)) return ms;
  }
  return NaN;
}

function detectShortlistPairwiseSuperseded(head, revision, temporalBias = 'none', temporalExtreme = 'none') {
  const supersededIndices = new Set();
  const scanCount = Math.min(DIRECTED_PAIRWISE_MAX_SCAN, head.length);
  if (scanCount < 2) return supersededIndices;

  const meta = [];
  for (let i = 0; i < scanCount; i += 1) {
    const item = head[i];
    if (!item || typeof item !== 'object') {
      meta.push(null);
      continue;
    }
    const text = String(item.text || item.hitWindowText || item.snippet || '');
    const ts = parseCandidateTimestampMs(item);
    const id = String(item.id ?? item.rowId ?? item.ptr ?? item.key ?? '');
    meta.push({
      idx: i,
      item,
      id,
      ts,
      text,
      hasEvoCue: EVOLUTION_OVERRIDE_CUE_RE.test(text),
    });
  }

  for (let i = 0; i < scanCount; i += 1) {
    const a = meta[i];
    if (!a || !a.text.trim()) continue;
    for (let j = i + 1; j < scanCount; j += 1) {
      const b = meta[j];
      if (!b || !b.text.trim()) continue;

      // Explicit metadata supersession link inside shortlist
      if ((a.item.supersededBy && String(a.item.supersededBy) === b.id) || (b.item.supersedesId && String(b.item.supersedesId) === a.id)) {
        supersededIndices.add(i);
        continue;
      }
      if ((b.item.supersededBy && String(b.item.supersededBy) === a.id) || (a.item.supersedesId && String(a.item.supersedesId) === b.id)) {
        supersededIndices.add(j);
        continue;
      }

      if (!Number.isFinite(a.ts) || !Number.isFinite(b.ts) || a.ts === b.ts) continue;
      const older = a.ts < b.ts ? a : b;
      const newer = a.ts < b.ts ? b : a;
      if (supersededIndices.has(older.idx)) continue;
      if (older.item.superseded === true || newer.item.superseded === true) continue;

      // Never semantically suppress older historical records when query explicitly asks about past/earliest history
      if (temporalBias === 'past' || temporalExtreme === 'earliest') continue;

      // Only run pairwise semantic supersession check when query asks for latest state or newer item carries explicit evolution cues
      const checkPair = temporalBias === 'latest' || (temporalBias !== 'transition' && newer.hasEvoCue && older.item.kind === 'mo_ledger');
      if (!checkPair) continue;

      const pair = revision(older, newer);
      const cVec = pair?.C || {};
      const hasExplicitCorrectionOrSupersede = (cVec.corrected || 0) > 0 || (cVec.superseded || 0) > 0;
      const hasLatestOverride = temporalBias === 'latest'
        && newer.hasEvoCue
        && ((cVec.contradicted || 0) > 0 || (pair.inheritance || 0) >= 0.45);

      if (hasExplicitCorrectionOrSupersede || hasLatestOverride) {
        supersededIndices.add(older.idx);
      }
    }
  }
  return supersededIndices;
}

/**
 * Run bounded Directed Information Inheritance I(Q -> D) + three-state C reranking
 * strictly over the top-K shortlisted candidates (default 20, max 40).
 */
export function applyDirectedInheritanceShortlistRerank(candidates, query, intent = null, opts = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  const t0 = performance.now();
  const requestedTopN = Number(opts.topN ?? opts.directedInheritanceTopN);
  const topN = Math.min(
    list.length,
    Number.isFinite(requestedTopN) && requestedTopN > 0
      ? Math.max(1, Math.min(MAX_DIRECTED_INHERITANCE_TOP_N, Math.trunc(requestedTopN)))
      : DEFAULT_DIRECTED_INHERITANCE_TOP_N,
  );
  const summary = {
    enabled: true,
    applied: false,
    shortlistCount: topN,
    rescuedCount: 0,
    conflictTaggedCount: 0,
    evolutionTaggedCount: 0,
    pairwiseSupersededCount: 0,
    elapsedMs: 0,
  };
  if (topN === 0 || !String(query || '').trim()) {
    summary.elapsedMs = Number((performance.now() - t0).toFixed(4));
    return { candidates: list, summary };
  }

  const extractedQ = extractInformationUnits(String(query || ''), { maxTextChars: 4000 });
  if (!extractedQ.units.length) {
    summary.elapsedMs = Number((performance.now() - t0).toFixed(4));
    return { candidates: list, summary };
  }

  const needles = collectQueryFocusNeedles(extractedQ);
  const head = list.slice(0, topN);
  const tail = list.slice(topN);

  const temporalBias = intent?.temporalBias || 'none';
  const temporalExtreme = intent?.temporalExtreme || 'none';
  const hasExactSymbols = Boolean(intent?.hasExactSymbols);
  const strongNegationTerms = Array.isArray(intent?.negationTerms)
    ? intent.negationTerms.filter((t) => String(t || '').trim().toLowerCase() !== 'without')
    : [];
  const neutralQueryPropositions = strongNegationTerms.length === 0;
  const selectors = opts.evidencePlan && opts.evidencePlan.route !== 'hybrid' ? compileSelectors(query) : [];
  const actors = opts.evidencePlan && opts.evidencePlan.route !== 'hybrid'
    ? speakerEvidence(query, head) : [];
  const { coverage: scoreCoverage, revision } = compileShortlistScorers(extractedQ, neutralQueryPropositions);
  const pairwiseSupersededSet = detectShortlistPairwiseSuperseded(head, revision, temporalBias, temporalExtreme);
  summary.pairwiseSupersededCount = pairwiseSupersededSet.size;

  // Anchor score = highest base score among active non-stale shortlist candidates
  let anchorScore = 0;
  for (let i = 0; i < head.length; i += 1) {
    const item = head[i];
    if (!item || item.superseded || item.isStale || item.temporalSuperseded || Number(item.stalePenalty || 0) > 0 || String(item.status || '').toLowerCase() === 'superseded' || pairwiseSupersededSet.has(i)) continue;
    const sc = Number(item.score || 0);
    if (Number.isFinite(sc) && sc > anchorScore) anchorScore = sc;
  }

  let anyChanged = false;

  const updatedHead = head.map((item, idx) => {
    if (!item || typeof item !== 'object') return item;
    const rawText = String(item.text || item.hitWindowText || item.snippet || '');
    if (!rawText.trim()) return item;

    const focused = focusCandidateTextForQuery(rawText, needles);
    let covRes;
    if (!focused.matchedAny) {
      covRes = {
        coverage: 0,
        reverseCoverage: 0,
        asymmetry: 0,
        conflictRate: 0,
        C: { contradicted: 0, corrected: 0, superseded: 0, total: 0 },
        effectiveScore: 0,
        symmetricCosine: 0,
        asymmetryRescueGain: 0,
        hasConflicts: false,
        hasSupersessionOrCorrection: false,
        hasPureContradiction: false,
      };
    } else {
      covRes = scoreCoverage(focused.text);
      if (focused.focused && focused.fullLengthScale > 1) {
        const scaledSymCos = Number((covRes.symmetricCosine / Math.sqrt(focused.fullLengthScale)).toFixed(6));
        const rescueGain = Number(Math.max(0, covRes.coverage - scaledSymCos).toFixed(6));
        const reverseApprox = Number(Math.min(1, covRes.coverage / focused.fullLengthScale).toFixed(6));
        covRes = {
          ...covRes,
          symmetricCosine: scaledSymCos,
          asymmetryRescueGain: rescueGain,
          reverseCoverage: reverseApprox,
          asymmetry: Number((covRes.coverage - reverseApprox).toFixed(6)),
        };
      } else if (covRes.coverage > 0) {
        // Approximate reverse coverage cheaply from token ratio when skipReverse=true
        const qTok = Math.max(1, extractedQ.estimatedTokens || 1);
        const dTok = Math.max(1, estimateTokensLite(rawText));
        const revApprox = Math.min(1, (covRes.coverage * qTok) / dTok);
        covRes = {
          ...covRes,
          reverseCoverage: Number(revApprox.toFixed(6)),
          asymmetry: Number((covRes.coverage - revApprox).toFixed(6)),
        };
      }
    }

    const baseScore = Number(item.score || 0);
    const lift = computeDirectedInheritanceLift(covRes, {
      ...opts,
      baseScore,
      anchorScore,
      superseded: Boolean(item.superseded),
      isStale: Boolean(item.isStale),
      stalePenalty: Number(item.stalePenalty || 0),
      temporalSuperseded: Boolean(item.temporalSuperseded),
      status: item.status || '',
      pairwiseSuperseded: pairwiseSupersededSet.has(idx),
      candidateCharLength: rawText.length,
      windowConcentration: focused.windowConcentration,
      onlyGenericHits: Boolean(item.overlap?.onlyGenericHits),
      hasExactSymbols,
      exactSymbolCoverage: Number(item.overlap?.exactSymbolCoverage || 0),
      promotedFromSupersede: Boolean(item.promotedFromSupersede),
      temporalBias,
    });

    if (lift.rescued) summary.rescuedCount += 1;
    if (lift.C.contradicted > 0) summary.conflictTaggedCount += 1;
    if (lift.evolutionAware) summary.evolutionTaggedCount += 1;
    if (lift.applied) anyChanged = true;

    const constraint = opts.evidencePlan?.constrained && !opts.evidencePlan.historical
      ? assessEvidence({units:extractedQ}, focused.text, covRes) : null;
    let adjustment = constraint && !item.promotedFromSupersede
      ? directionalAdjustment(constraint) : 1;
    const selector=checkSelectors(selectors,item);
    if (selector?.conflict && !item.promotedFromSupersede) adjustment *= .4;
    const speaker = actors[idx];
    if (speaker && !item.promotedFromSupersede) {
      // A speaker label may occur in every chunk of a dialogue. Do not
      // promote an unrelated chunk merely because that participant talked.
      if (speaker.self) adjustment *= 1 + .10 * speaker.direct;
    }
    if (item.superseded || item.isStale || item.temporalSuperseded || item.stalePenalty > 0
      || pairwiseSupersededSet.has(idx) || !covRes.coverage || (hasExactSymbols && !item.overlap?.exactSymbolCoverage)) {
      adjustment = Math.min(adjustment,1);
    }
    if (adjustment !== 1) anyChanged = true;
    const nextScore = Number((lift.adjustedScore * adjustment).toFixed(6));
    const nextItem = {
      ...item,
      preInheritanceScore: baseScore,
      // The temporal, graph and relational deltas are rank-only. Directed
      // query coverage is computed on the unmodified document evidence.
      evidenceScore: nextScore,
      score: nextScore,
      ...(speaker ? {speakerSupport:speaker} : {}),
      ...(selector ? {selectorSupport:selector} : {}),
      ...(constraint ? { directedTypedSupport: constraint.support, directedContradiction: constraint.contradiction } : {}),
      directedCoverage: Number(lift.coverage.toFixed(6)),
      directedAsymmetry: Number(lift.asymmetry.toFixed(6)),
      directedRescueGain: Number(lift.asymmetryRescueGain.toFixed(6)),
      directedConflictRate: Number(lift.conflictRate.toFixed(6)),
      directedConflictC: {
        contradicted: Number(lift.C.contradicted.toFixed(6)),
        corrected: Number(lift.C.corrected.toFixed(6)),
        superseded: Number(lift.C.superseded.toFixed(6)),
        total: Number(lift.C.total.toFixed(6)),
      },
      directedLift: Number(lift.delta.toFixed(6)),
      directedState: lift.state,
      ...(lift.rescued ? { directedRescued: true } : {}),
      ...(lift.evolutionAware ? { directedEvolutionAware: true } : {}),
    };
    if (Number.isFinite(item.temporalRankScore)) {
      const tDelta = Number.isFinite(item.temporalConflictDelta) ? item.temporalConflictDelta : 0;
      nextItem.temporalRankScore = Number((nextScore * (1 + tDelta)).toFixed(6));
    }
    return nextItem;
  });

  // Preserve supersession chain invariant: active newer ledger strictly above superseded old item
  // ECHO-4.7-A: skip forced newest>oldest push when temporalExtreme === 'earliest'
  const supMap = opts.supersededMap instanceof Map ? opts.supersededMap : null;
  if (supMap && supMap.size > 0 && temporalExtreme !== 'earliest') {
    const byRowId = new Map();
    for (const item of updatedHead) {
      if (item.kind === 'mo_ledger' && item.rowId != null) byRowId.set(item.rowId, item);
    }
    for (const item of updatedHead) {
      if (item.superseded) {
        const refOldId = item.kind === 'mo_ledger' ? item.rowId : item.cascadedFromMoId;
        const finalNewId = refOldId != null ? resolveSupersedeTarget(supMap, refOldId) : item.supersededBy;
        const newer = finalNewId ? byRowId.get(finalNewId) : null;
        if (newer && newer.score <= item.score) {
          newer.score = Number((item.score * 1.40 + 0.001).toFixed(6));
          if (Number.isFinite(newer.temporalRankScore)) {
            const tDelta = Number.isFinite(newer.temporalConflictDelta) ? newer.temporalConflictDelta : 0;
            newer.temporalRankScore = Number((newer.score * (1 + tDelta)).toFixed(6));
          }
        }
      }
    }
  }

  updatedHead.sort((a, b) => {
    if (Number.isFinite(b.temporalRankScore) && Number.isFinite(a.temporalRankScore)
      && b.temporalRankScore !== a.temporalRankScore) return b.temporalRankScore - a.temporalRankScore;
    if (b.score !== a.score) return b.score - a.score;
    if (a.superseded !== b.superseded) return a.superseded ? 1 : -1;
    return String(a.ptr || '').localeCompare(String(b.ptr || ''));
  });

  summary.applied = anyChanged;
  summary.elapsedMs = Number((performance.now() - t0).toFixed(4));
  return {
    candidates: [...updatedHead, ...tail],
    summary,
  };
}

/**
 * Pack recalled ECHO evidence snippets with Directed Information Inheritance deduplication,
 * atomic contradiction/bitemporal supersession chain preservation, and density efficiency accounting.
 *
 * Toggleable via `disableDirectedInheritance: true` / `enableDirectedInheritance: false` for A0 baseline comparison.
 */
export function packEchoEvidenceWithInheritance(candidates, opts = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  const enabled = isDirectedInheritanceEnabled(opts);
  const rawBudget = Number(opts.tokenBudget ?? opts.budget);
  const hasBudget = Number.isFinite(rawBudget) && rawBudget > 0;
  const tokenBudget = hasBudget ? Math.max(1, Math.floor(rawBudget)) : Infinity;

  const textOf = (item) => (typeof item === 'string'
    ? item
    : String(item?.text ?? item?.content ?? item?.hitWindowText ?? item?.snippet ?? ''));
  const combinedBefore = list.map(textOf).filter(Boolean).join('\n');
  const densityBeforeInfo = computeInformationDensity(combinedBefore);
  const tokensBefore = list.reduce((sum, item) => sum + estimateTokensLite(textOf(item)), 0);

  if (list.length === 0) {
    return {
      enabled,
      kept: [],
      folded: [],
      droppedByBudget: [],
      supersessionChains: [],
      stats: {
        inputCount: 0,
        keptCount: 0,
        foldedCount: 0,
        droppedByBudgetCount: 0,
        conflictLinks: 0,
        atomicChainsPreserved: 0,
        tokensBefore: 0,
        tokensAfter: 0,
        tokensSaved: 0,
        densityBefore: 0,
        densityAfter: 0,
        densityGain: 1,
      },
    };
  }

  // A0 baseline mode: preserve input order without inheritance folding
  if (!enabled) {
    const kept = [];
    const droppedByBudget = [];
    let usedTokens = 0;
    for (const item of list) {
      const tok = estimateTokensLite(textOf(item));
      if (usedTokens + tok <= tokenBudget || kept.length === 0 && !hasBudget) {
        kept.push(item);
        usedTokens += tok;
      } else {
        droppedByBudget.push(item);
      }
    }
    const combinedAfter = kept.map(textOf).filter(Boolean).join('\n');
    const densityAfterInfo = computeInformationDensity(combinedAfter);
    const densityGain = densityBeforeInfo.density > 0
      ? Number((densityAfterInfo.density / densityBeforeInfo.density).toFixed(6))
      : 1;
    return {
      enabled: false,
      kept,
      folded: [],
      droppedByBudget,
      supersessionChains: [],
      stats: {
        inputCount: list.length,
        keptCount: kept.length,
        foldedCount: 0,
        droppedByBudgetCount: droppedByBudget.length,
        conflictLinks: 0,
        atomicChainsPreserved: 0,
        tokensBefore,
        tokensAfter: usedTokens,
        tokensSaved: Math.max(0, tokensBefore - usedTokens),
        densityBefore: densityBeforeInfo.density,
        densityAfter: densityAfterInfo.density,
        densityGain,
      },
    };
  }

  const dedup = deduplicateContextByInheritance(list, {
    threshold: opts.threshold ?? opts.dedupThreshold ?? 0.85,
    equalWeights: opts.equalWeights === true,
  });

  // Group linked contradiction / supersession chains into atomic units so budget packing
  // NEVER splits a conflict or supersession pair in half.
  const idToItem = new Map();
  const idOrder = new Map();
  dedup.kept.forEach((item, idx) => {
    idToItem.set(item.id, item);
    idOrder.set(item.id, idx);
  });

  const itemIdentitySet = (item) => {
    const ids = new Set();
    if (item && typeof item === 'object') {
      for (const v of [item.id, item.ptr, item.key, item.rowId, item.moId, item.ref]) {
        if (v !== undefined && v !== null && String(v).trim()) ids.add(String(v).trim());
      }
    }
    return ids;
  };
  const pointsToAny = (val, idSet) => (Array.isArray(val) ? val : val == null ? [] : [val])
    .some((x) => idSet.has(String(x).trim()));
  const hasExplicitPairLink = (oldItem, newItem) => {
    const oldIds = itemIdentitySet(oldItem);
    const newIds = itemIdentitySet(newItem);
    return pointsToAny(oldItem?.supersededBy, newIds)
      || pointsToAny(newItem?.supersedesId ?? newItem?.supersedesIds ?? newItem?.supersedes, oldIds)
      || pointsToAny(oldItem?.conflictWithIds, newIds)
      || pointsToAny(newItem?.conflictWithIds, oldIds);
  };

  const adjacency = new Map();
  for (const chain of dedup.supersessionChains) {
    if (!idToItem.has(chain.oldId) || !idToItem.has(chain.newId)) continue;
    const oldItem = idToItem.get(chain.oldId);
    const newItem = idToItem.get(chain.newId);
    const hasSemanticConflict = Number(chain.semanticC?.total || 0) > 0
      || (Array.isArray(chain.conflicts) && chain.conflicts.some((c) => c && c.reason !== 'explicit_bitemporal_metadata'));
    const hasExplicitLink = hasExplicitPairLink(oldItem, newItem);
    if (!hasSemanticConflict && !hasExplicitLink) continue;
    if (!adjacency.has(chain.oldId)) adjacency.set(chain.oldId, new Set());
    if (!adjacency.has(chain.newId)) adjacency.set(chain.newId, new Set());
    adjacency.get(chain.oldId).add(chain.newId);
    adjacency.get(chain.newId).add(chain.oldId);
  }

  const visited = new Set();
  const atomicGroups = [];
  for (const item of dedup.kept) {
    if (visited.has(item.id)) continue;
    const queue = [item.id];
    visited.add(item.id);
    const members = [];
    while (queue.length > 0) {
      const curId = queue.shift();
      const curItem = idToItem.get(curId);
      if (curItem) members.push(curItem);
      const peers = adjacency.get(curId);
      if (peers) {
        for (const p of peers) {
          if (!visited.has(p)) {
            visited.add(p);
            queue.push(p);
          }
        }
      }
    }
    members.sort((a, b) => (idOrder.get(a.id) ?? 0) - (idOrder.get(b.id) ?? 0));
    const groupTokens = members.reduce((sum, m) => sum + estimateTokensLite(textOf(m)), 0);
    const firstOrder = Math.min(...members.map((m) => idOrder.get(m.id) ?? 0));
    atomicGroups.push({
      members,
      tokens: groupTokens,
      isConflictChain: members.length > 1,
      firstOrder,
    });
  }
  atomicGroups.sort((a, b) => a.firstOrder - b.firstOrder);

  const kept = [];
  const droppedByBudget = [];
  let usedTokens = 0;
  let atomicChainsPreserved = 0;

  for (const group of atomicGroups) {
    if (usedTokens + group.tokens <= tokenBudget) {
      for (const m of group.members) kept.push(m);
      usedTokens += group.tokens;
      if (group.isConflictChain) atomicChainsPreserved += 1;
    } else {
      for (const m of group.members) droppedByBudget.push(m);
    }
  }

  const combinedAfter = kept.map(textOf).filter(Boolean).join('\n');
  const densityAfterInfo = computeInformationDensity(combinedAfter);
  const densityGain = densityBeforeInfo.density > 0
    ? Number((densityAfterInfo.density / densityBeforeInfo.density).toFixed(6))
    : 1;

  return {
    enabled: true,
    kept,
    folded: dedup.folded,
    droppedByBudget,
    supersessionChains: dedup.supersessionChains,
    stats: {
      inputCount: list.length,
      keptCount: kept.length,
      foldedCount: dedup.folded.length,
      droppedByBudgetCount: droppedByBudget.length,
      conflictLinks: dedup.supersessionChains.length,
      atomicChainsPreserved,
      tokensBefore,
      tokensAfter: usedTokens,
      tokensSaved: Math.max(0, tokensBefore - usedTokens),
      densityBefore: densityBeforeInfo.density,
      densityAfter: densityAfterInfo.density,
      densityGain,
    },
  };
}

