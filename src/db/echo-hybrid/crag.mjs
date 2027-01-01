// src/db/echo-hybrid/crag.mjs — Auto-split domain module from echo-hybrid-search.mjs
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
import { DEFAULT_CRAG_THRESHOLDS, MULTIHOP_REL_RE, MULTI_SESSION_AGG_RE, RRF_K, classifyQueryIntent, computeEpistemicHint, evaluateTextOverlap, extractQueryDomainTerms, extractQueryUnits, extractScopedAliases, hasMultiChoiceStatusEnum, isBareNumericTerm, matchesDomainTerm, resolveBitemporalOptional } from './fts.mjs';

function isHopfieldWithoutVector(candidate) {
  return candidate.isHopfieldOnly === true
    || (Array.isArray(candidate.channels) && candidate.channels.includes('hopfield')
      && !candidate.channels.includes('vector'));
}

// Use provenance on surviving evidence. Channel metadata describes pre-fusion
// retrieval and must never decide how a surviving candidate is scored.
function effectiveCragGeometry(candidates, fallback) {
  return candidates?.find(c => c && !c.superseded && !isHopfieldWithoutVector(c) && c.geometry)?.geometry ?? fallback;
}

export const CRAG_STATES = Object.freeze({
  ANSWER: 'ANSWER',
  NEEDS_VERIFICATION: 'NEEDS_VERIFICATION',
  ABSTAIN_NO_EVIDENCE: 'ABSTAIN_NO_EVIDENCE',
  CONFLICT_UNRESOLVED: 'CONFLICT_UNRESOLVED',
});

function pickDefinedValue(...vals) {
  for (const v of vals) {
    if (v !== undefined && v !== null && v !== '') return v;
  }
  return null;
}

function extractFourTimeMeta(cand) {
  if (!cand || typeof cand !== 'object') {
    return {
      eventTime: { validFrom: null, validUntil: null },
      utteredAt: null,
      knownAt: null,
      governanceVersion: null,
    };
  }
  const validFrom = pickDefinedValue(cand.validFrom, cand.validFromMs, cand.valid_from_ms, cand.eventTime, cand.eventAt, cand.t);
  const validUntil = pickDefinedValue(cand.validUntil, cand.validUntilMs, cand.valid_until_ms, cand.validTo);
  const utteredAt = pickDefinedValue(cand.utteredAt, cand.utteredAtMs, cand.uttered_at_ms, cand.t, cand.eventAt);
  const knownAt = pickDefinedValue(cand.knownAt, cand.knownAtMs, cand.recordedAt, cand.recordedAtMs, cand.recorded_at_ms, cand.t);
  const rawGov = pickDefinedValue(cand.governanceVersion, cand.governance_version);
  const governanceVersion = rawGov !== null ? rawGov : 1;
  return {
    eventTime: { validFrom, validUntil },
    utteredAt,
    knownAt,
    governanceVersion,
  };
}

function normalizeConflictSourceId(raw) {
  if (raw === undefined || raw === null) return null;
  const s = String(raw).trim();
  return s ? s : null;
}

function lookupConflictCandidate(ref, sourceId, candByScopedKey, candByKey) {
  if (ref === undefined || ref === null || ref === '') return null;
  const key = String(ref);
  const normSrc = sourceId ? String(sourceId).trim().toLowerCase() : '';
  if (normSrc && candByScopedKey) {
    const scopedHits = candByScopedKey.get(`${normSrc}\u0000${key}`);
    if (Array.isArray(scopedHits) && scopedHits.length === 1) return scopedHits[0];
    return null;
  }
  const globalHits = candByKey.get(key);
  if (Array.isArray(globalHits)) {
    return globalHits.length === 1 ? globalHits[0] : null;
  }
  return globalHits || null;
}

function normalizeConflictMember(rawMember, fallbackSourceId, fallbackSccId, candByScopedKey, candByKey) {
  if (!rawMember || typeof rawMember !== 'object') return null;
  const declaredSource = normalizeConflictSourceId(
    rawMember.echoSourceId ?? rawMember.sourceId ?? rawMember.scope ?? fallbackSourceId,
  );
  const cand = lookupConflictCandidate(rawMember.ptr, declaredSource, candByScopedKey, candByKey)
    || lookupConflictCandidate(rawMember.id ?? rawMember.key, declaredSource, candByScopedKey, candByKey)
    || null;
  const echoSourceId = declaredSource
    ?? normalizeConflictSourceId(cand?.echoSourceId ?? cand?.sourceId ?? cand?.scope)
    ?? null;
  const ptr = rawMember.ptr ?? cand?.ptr ?? null;
  const id = rawMember.id ?? rawMember.key ?? cand?.id ?? cand?.key ?? null;
  const sccId = rawMember.sccId ?? fallbackSccId ?? null;
  const mergedForTime = cand ? { ...cand, ...rawMember } : rawMember;
  return {
    ptr,
    id,
    echoSourceId,
    sccId,
    fourTime: extractFourTimeMeta(mergedForTime),
  };
}

function normalizeConflictEntry(raw, candByScopedKey, candByKey) {
  if (!raw || typeof raw !== 'object') return null;
  const rawSourceId = normalizeConflictSourceId(raw.echoSourceId ?? raw.sourceId ?? raw.scope);
  const sccId = raw.sccId ?? raw.cycleId ?? null;
  const reason = String(raw.reason || 'mutually_exclusive_unresolved');
  const claimKey = raw.claimKey ?? null;

  // P1-07: Full adapter supporting both `items: [...]` (from resolveBitemporal / SCC cycles) and `left/right/a/b`
  if (Array.isArray(raw.items) && raw.items.length > 0) {
    const members = raw.items
      .map((item) => normalizeConflictMember(item, rawSourceId, sccId, candByScopedKey, candByKey))
      .filter(Boolean);
    if (members.length === 0) return null;
    const first = members[0] || null;
    const second = members[1] || null;
    const entrySourceId = rawSourceId ?? first?.echoSourceId ?? second?.echoSourceId ?? null;
    return {
      ptrA: first?.ptr ?? null,
      ptrB: second?.ptr ?? null,
      idA: first?.id ?? null,
      idB: second?.id ?? null,
      echoSourceId: entrySourceId,
      sccId,
      ...(claimKey !== null ? { claimKey } : {}),
      reason,
      items: members,
      fourTimeA: first ? first.fourTime : extractFourTimeMeta(null),
      fourTimeB: second ? second.fourTime : extractFourTimeMeta(null),
    };
  }

  const srcA = normalizeConflictSourceId(raw.echoSourceIdA ?? raw.sourceIdA ?? raw.a?.echoSourceId ?? raw.left?.echoSourceId ?? rawSourceId);
  const srcB = normalizeConflictSourceId(raw.echoSourceIdB ?? raw.sourceIdB ?? raw.b?.echoSourceId ?? raw.right?.echoSourceId ?? rawSourceId);
  const candA = raw.a || raw.left
    || lookupConflictCandidate(raw.idA, srcA, candByScopedKey, candByKey)
    || lookupConflictCandidate(raw.ptrA ?? raw.leftPtr, srcA, candByScopedKey, candByKey);
  const candB = raw.b || raw.right
    || lookupConflictCandidate(raw.idB, srcB, candByScopedKey, candByKey)
    || lookupConflictCandidate(raw.ptrB ?? raw.rightPtr, srcB, candByScopedKey, candByKey);

  const memberA = normalizeConflictMember({
    ...(candA || {}),
    ...(raw.metaA || {}),
    ptr: raw.ptrA ?? candA?.ptr ?? raw.leftPtr ?? null,
    id: raw.idA ?? candA?.id ?? candA?.key ?? null,
    echoSourceId: srcA ?? candA?.echoSourceId ?? candA?.sourceId ?? null,
    sccId: raw.sccIdA ?? sccId,
  }, rawSourceId, sccId, candByScopedKey, candByKey);

  const hasB = Boolean(candB || raw.ptrB != null || raw.idB != null || raw.rightPtr != null || raw.metaB);
  const memberB = hasB ? normalizeConflictMember({
    ...(candB || {}),
    ...(raw.metaB || {}),
    ptr: raw.ptrB ?? candB?.ptr ?? raw.rightPtr ?? null,
    id: raw.idB ?? candB?.id ?? candB?.key ?? null,
    echoSourceId: srcB ?? candB?.echoSourceId ?? candB?.sourceId ?? null,
    sccId: raw.sccIdB ?? sccId,
  }, rawSourceId, sccId, candByScopedKey, candByKey) : null;

  const members = [memberA, memberB].filter((m) => m && (m.ptr !== null || m.id !== null));
  const entrySourceId = rawSourceId ?? memberA?.echoSourceId ?? memberB?.echoSourceId ?? null;
  return {
    ptrA: memberA?.ptr ?? null,
    ptrB: memberB?.ptr ?? null,
    idA: memberA?.id ?? null,
    idB: memberB?.id ?? null,
    echoSourceId: entrySourceId,
    sccId,
    ...(claimKey !== null ? { claimKey } : {}),
    reason,
    items: members,
    fourTimeA: memberA ? memberA.fourTime : extractFourTimeMeta(null),
    fourTimeB: memberB ? memberB.fourTime : extractFourTimeMeta(null),
  };
}

function resolveBitemporalEvidencePool(candidates, opts = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  if (opts.bitemporalResolution && typeof opts.bitemporalResolution === 'object') {
    if (opts.bitemporalResolution.failed === true) {
      return {
        active: true,
        failed: true,
        state: null,
        evidence: [],
        conflicts: [],
        error: String(opts.bitemporalResolution.error || 'bitemporal_resolution_failed'),
        resolution: opts.bitemporalResolution,
      };
    }
    const evidence = Array.isArray(opts.bitemporalResolution.evidence)
      ? opts.bitemporalResolution.evidence
      : list;
    return {
      active: true,
      failed: false,
      state: opts.bitemporalResolution.state ?? null,
      evidence,
      conflicts: Array.isArray(opts.bitemporalResolution.conflicts) ? opts.bitemporalResolution.conflicts : [],
      error: null,
      resolution: opts.bitemporalResolution,
    };
  }

  if (opts.bitemporalCut) {
    const resolver = typeof opts.bitemporalResolver === 'function'
      ? opts.bitemporalResolver
      : resolveBitemporalOptional;
    if (typeof resolver !== 'function') {
      return {
        active: true,
        failed: true,
        state: null,
        evidence: [],
        conflicts: [],
        error: 'bitemporal_resolver_unavailable',
        resolution: null,
      };
    }
    try {
      const res = resolver(list, Array.isArray(opts.bitemporalEdges) ? opts.bitemporalEdges : [], opts.bitemporalCut);
      if (!res || typeof res !== 'object') {
        throw new Error('invalid_bitemporal_resolution_result');
      }
      return {
        active: true,
        failed: false,
        state: res.state || null,
        evidence: Array.isArray(res.evidence) ? res.evidence : [],
        conflicts: Array.isArray(res.conflicts) ? res.conflicts : [],
        error: null,
        resolution: res,
      };
    } catch (err) {
      return {
        active: true,
        failed: true,
        state: null,
        evidence: [],
        conflicts: [],
        error: String(err?.message || err || 'bitemporal_resolution_threw'),
        resolution: null,
      };
    }
  }

  return {
    active: false,
    failed: false,
    state: null,
    evidence: list,
    conflicts: [],
    error: null,
    resolution: null,
  };
}

function detectUnresolvedConflicts(candidates, opts = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  const candByScopedKey = new Map();
  const candByKey = new Map();
  const pushMap = (map, k, item) => {
    let bucket = map.get(k);
    if (!bucket) { bucket = []; map.set(k, bucket); }
    if (!bucket.includes(item)) bucket.push(item);
  };
  for (const c of list) {
    if (!c || typeof c !== 'object') continue;
    const normSrc = String(c.echoSourceId ?? c.sourceId ?? c.scope ?? '').trim().toLowerCase();
    for (const k of [c.id, c.key, c.ptr]) {
      if (k === undefined || k === null || k === '') continue;
      const ks = String(k);
      if (normSrc) pushMap(candByScopedKey, `${normSrc}\u0000${ks}`, c);
      pushMap(candByKey, ks, c);
    }
  }

  const out = [];
  const seen = new Set();
  const pushConflict = (entry) => {
    const norm = normalizeConflictEntry(entry, candByScopedKey, candByKey);
    if (!norm) return;
    const entrySrc = String(norm.echoSourceId ?? '').trim().toLowerCase();
    const memberTokens = Array.isArray(norm.items) && norm.items.length > 0
      ? norm.items
        .map((m) => `${String(m.echoSourceId ?? entrySrc).trim().toLowerCase()}#${String(m.ptr ?? m.id ?? '')}`)
        .sort()
      : [
        `${entrySrc}#${String(norm.ptrA ?? norm.idA ?? '')}`,
        `${entrySrc}#${String(norm.ptrB ?? norm.idB ?? '')}`,
      ].sort();
    const key = `${entrySrc}|${String(norm.sccId ?? '')}|${memberTokens.join('|')}`;
    if (seen.has(key)) return;
    seen.add(key);
    out.push(norm);
  };

  // 1. Explicit unresolved conflicts or pre-computed bitemporalResolution
  if (Array.isArray(opts.unresolvedConflicts)) {
    for (const item of opts.unresolvedConflicts) pushConflict(item);
  }
  if (Array.isArray(opts.conflicts)) {
    for (const item of opts.conflicts) pushConflict(item);
  }
  if (opts.bitemporalResolution?.state === CRAG_STATES.CONFLICT_UNRESOLVED
    && Array.isArray(opts.bitemporalResolution.conflicts)) {
    for (const item of opts.bitemporalResolution.conflicts) pushConflict(item);
  }

  const bitemporalState = opts.bitemporalResolution?.state ?? null;

  // 2. Candidate-level unresolved mutual-exclusion flags (same scope, both active / not superseded)
  for (let i = 0; i < list.length; i += 1) {
    const c = list[i];
    if (!c || c.superseded) continue;
    if (c.conflictState === CRAG_STATES.CONFLICT_UNRESOLVED || c.unresolvedConflict === true) {
      const peers = Array.isArray(c.unresolvedConflictWith)
        ? c.unresolvedConflictWith
        : (Array.isArray(c.conflictWithIds) ? c.conflictWithIds : (c.conflictPeer ? [c.conflictPeer] : []));
      if (peers.length === 0) {
        pushConflict({ a: c, b: null, reason: c.conflictReason || 'candidate_marked_unresolved_conflict' });
      } else {
        const sidA = normalizeConflictSourceId(c.echoSourceId ?? c.sourceId ?? c.scope);
        for (const pRef of peers) {
          const peer = lookupConflictCandidate(pRef, sidA, candByScopedKey, candByKey);
          if (peer && peer.superseded) continue;
          const sidB = normalizeConflictSourceId(peer?.echoSourceId ?? peer?.sourceId ?? peer?.scope);
          if (peer && sidA && sidB && sidA.toLowerCase() !== sidB.toLowerCase()) continue;
          pushConflict({
            a: c,
            b: peer,
            ptrB: peer?.ptr ?? null,
            idB: peer?.id ?? String(pRef),
            echoSourceId: sidA ?? sidB ?? null,
            reason: c.conflictReason || 'same_scope_active_mutual_exclusion',
          });
        }
      }
    }
  }

  return { conflicts: out, bitemporalState };
}

function finalizeCragResult(payload, cragState, conflicts = []) {
  return {
    ...payload,
    decision: payload.verdict,
    cragState,
    conflicts,
  };
}

// ── CRAG 四态自纠偏门控（ANSWER / NEEDS_VERIFICATION / ABSTAIN_NO_EVIDENCE / CONFLICT_UNRESOLVED）──
// 同时严格保留旧版三态字段 `verdict` / `decision`: 'high' | 'ambiguous' | 'abstain' 向后兼容。
export function evaluateCragGate({
  query,
  intent = classifyQueryIntent(query),
  candidates = [],
  channels = {},
  evidenceRoute: policy = 'hybrid',
  geometry: geometryFallback,
  rerankerApplied = false,
  thresholds = {},
  k = RRF_K,
  temporalSpec = null,
  unresolvedConflicts,
  conflicts: explicitConflicts,
  bitemporalCut,
  bitemporalEdges,
  bitemporalResolution,
  bitemporalResolver,
}) {
  const th = Object.assign({}, DEFAULT_CRAG_THRESHOLDS, thresholds || {});

  // P0-09: Resolve (v, tau, g) bitemporal slice FIRST to produce the single filtered visible evidence pool.
  const bitemp = resolveBitemporalEvidencePool(candidates, {
    bitemporalCut,
    bitemporalEdges,
    bitemporalResolution,
    bitemporalResolver,
  });

  if (bitemp.failed) {
    const locks = {
      oovLock: false,
      geometryZLock: false,
      rerankLock: false,
      bitemporalErrorLock: true,
      bitemporalError: bitemp.error,
      topZScore: null,
      geometryMode: 'raw',
    };
    return finalizeCragResult({
      verdict: 'ambiguous',
      confidence: 0,
      abstained: false,
      abstainReason: null,
      needsVerification: true,
      verificationHint: `双时态切片解析异常，已拒绝强答并降级为人工核验：${bitemp.error}`,
      locks,
      bitemporalDiagnostics: {
        active: true,
        failed: true,
        error: bitemp.error,
      },
      signals: {
        top1Score: 0,
        top1Norm: 0,
        lexicalCoverage: 0,
        exactSymbolCoverage: 0,
        vectorCosine: null,
        rerankScore: null,
        margin: 0,
        multiChannelHits: 0,
        top1Superseded: false,
      },
    }, CRAG_STATES.NEEDS_VERIFICATION, []);
  }

  const effectiveCandidates = bitemp.active ? bitemp.evidence : (Array.isArray(candidates) ? candidates : []);

  const geometry = effectiveCragGeometry(effectiveCandidates, geometryFallback);
  const geometryFor = c => c?.geometry ?? geometryFallback ?? geometry;
  const soft = geometryFor(effectiveCandidates?.[0])?.mode === 'softwhite';
  const rawVectorCandidates = effectiveCandidates.filter((candidate) =>
    !candidate?.superseded
    && !isHopfieldWithoutVector(candidate)
    && (Number.isFinite(candidate?.vectorScore)
      || (Array.isArray(candidate?.channels) && candidate.channels.includes('vector') && Number.isFinite(candidate?.rawScore))),
  );
  const rawVectorStats = computeChannelSharpness(rawVectorCandidates.map((candidate) => candidate.vectorScore ?? candidate.rawScore));
  const rawVectorZByCandidate = new Map(rawVectorCandidates.map((candidate, index) => [candidate, rawVectorStats.candidateZScores[index]]));
  const rawVectorCalibrationAvailable = rawVectorCandidates.length >= 3;
  const locks = { oovLock: false, geometryZLock: false, rerankLock: false,
    topZScore: null, geometryMode: soft ? 'softwhite' : 'raw' };
  function zFor(c) {
    if (!c || c.superseded || isHopfieldWithoutVector(c)) return null;
    const g = geometryFor(c);
    if (g?.mode !== 'softwhite') return null;
    if (Number.isFinite(c.zScore)) return c.zScore;
    if (Number.isFinite(c.vectorScore) && Number.isFinite(g.noiseMean) && g.noiseStd > 0) {
      return computeZScore(c.vectorScore, g);
    }
    return null;
  }
  for (const c of effectiveCandidates) {
    const z = zFor(c);
    if (z !== null && (locks.topZScore === null || z > locks.topZScore)) locks.topZScore = z;
  }

  const conflictCheck = detectUnresolvedConflicts(effectiveCandidates, {
    unresolvedConflicts,
    conflicts: explicitConflicts,
    bitemporalResolution: bitemp.resolution,
  });

  if (conflictCheck.conflicts.length > 0 || conflictCheck.bitemporalState === CRAG_STATES.CONFLICT_UNRESOLVED) {
    locks.conflictLock = true;
    const top1 = effectiveCandidates?.[0] || null;
    return finalizeCragResult({
      verdict: 'abstain',
      confidence: 0,
      abstained: true,
      abstainReason: `检测到 ${Math.max(1, conflictCheck.conflicts.length)} 组同作用域未决冲突，已拒绝强答并透传冲突门牌与四时间元数据`,
      needsVerification: true,
      verificationHint: '存在同作用域同有效时间的互斥证据且缺乏唯一合法废止决议，请人工核对冲突双方门牌。',
      locks,
      signals: {
        top1Score: Number(top1?.score || 0),
        top1Norm: 0,
        lexicalCoverage: Number(top1?.overlap?.lexicalCoverage || 0),
        exactSymbolCoverage: Number(top1?.overlap?.exactSymbolCoverage || 0),
        vectorCosine: null,
        rerankScore: null,
        margin: 0,
        multiChannelHits: 0,
        top1Superseded: Boolean(top1?.superseded),
        unresolvedConflictCount: conflictCheck.conflicts.length,
      },
    }, CRAG_STATES.CONFLICT_UNRESOLVED, conflictCheck.conflicts);
  }

  if (!effectiveCandidates || effectiveCandidates.length === 0 || conflictCheck.bitemporalState === CRAG_STATES.ABSTAIN_NO_EVIDENCE) {
    return finalizeCragResult({
      verdict: 'abstain',
      confidence: 0,
      abstained: true,
      abstainReason: conflictCheck.bitemporalState === CRAG_STATES.ABSTAIN_NO_EVIDENCE || bitemp.active
        ? '当前双时态 (v, τ, g) 切片内无可见原文证据，已弃权不强推'
        : '三路检索均未命中任何相关记忆证据（零召回），已弃权不强推',
      needsVerification: false,
      verificationHint: null,
      locks,
      signals: {
        top1Score: 0,
        top1Norm: 0,
        lexicalCoverage: 0,
        exactSymbolCoverage: 0,
        vectorCosine: null,
        rerankScore: null,
        margin: 0,
        multiChannelHits: 0,
        top1Superseded: false,
      },
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  const top1 = effectiveCandidates[0];
  const top2 = effectiveCandidates.length > 1 ? effectiveCandidates[1] : null;
  const maxTheoreticalRrf = 1 / (k + 1);
  const top1Norm = Math.min(1.5, top1.score / maxTheoreticalRrf);
  // Explicit L0 results can reach the kernel without a hybrid overlap record.
  const overlap = top1.overlap ?? (top1.category && top1.text
    ? evaluateTextOverlap(top1.text, intent, extractQueryUnits(query, intent)) : null);
  const lexicalCoverage = Number(overlap?.lexicalCoverage ?? 0);
  const weightedLexicalCoverage = Number(overlap?.weightedLexicalCoverage ?? lexicalCoverage);
  const onlyGenericHits = Boolean(overlap?.onlyGenericHits);
  const exactSymbolCoverage = Number(overlap?.exactSymbolCoverage ?? 0);
  const vectorCosine = soft ? top1.vectorScore ?? null : top1.rawScore ?? top1.vectorScore ?? null;
  const rawVectorZ = rawVectorZByCandidate.get(top1) ?? null;
  const verifiedRerank = top1.reranked === true || (top1.reranked !== false && rerankerApplied === true);
  const rerankProb = verifiedRerank && Number.isFinite(top1.rerankProb) && top1.rerankProb >= 0 && top1.rerankProb <= 1
    ? top1.rerankProb : null;
  const rerankScore = rerankProb ?? (Number.isFinite(top1.rerankScore) ? top1.rerankScore : null);
  const topZ = zFor(top1);
  const highVector = soft ? topZ !== null && topZ >= th.highZMin
    : rawVectorCalibrationAvailable ? rawVectorZ !== null && rawVectorZ >= th.highZMin
      : vectorCosine !== null && vectorCosine >= th.highVectorMin;
  const margin = top2 && top1.score > 0
    ? Math.max(0, (top1.score - top2.score) / top1.score)
    : 1;
  const rawChannels = Array.isArray(top1.channels) ? top1.channels : [];
  // CRAG 铁律 3/4：hopfield 派生自 vector，不计入独立多路共振也不给 confidence 托底加分
  const nonHopfieldChannels = rawChannels.filter((c) => c !== 'hopfield');
  const multiChannelHits = nonHopfieldChannels.length > 0 ? nonHopfieldChannels.length : 1;
  const top1Superseded = Boolean(top1.superseded);
  const top1BridgeHit = Boolean(top1.bridgedVia && top1.bridgedVia.length > 0);
  const softMultichannelSupport = !verifiedRerank
    && nonHopfieldChannels.length >= 2
    && !top1Superseded
    && (exactSymbolCoverage >= 0.5 || extractQueryDomainTerms(query, intent).length > 0 || Boolean(top1.temporalBoost > 0))
    && (lexicalCoverage >= 0.12
      || exactSymbolCoverage >= 0.5
      || Boolean(top1.temporalBoost > 0)
      || (top1BridgeHit && weightedLexicalCoverage >= 0.05));
  const top1PromotedLedger = Boolean(
    top1.kind === 'mo_ledger'
    && !top1.superseded
    && !onlyGenericHits
    && (top1.promotedFromSupersede || lexicalCoverage >= 0.22 || exactSymbolCoverage >= 0.5),
  );

  // 综合信心分 [0, 1]（使用去泛词加权覆盖率防止泛化问句靠通用词虚高）
  const lexPart = weightedLexicalCoverage;
  const symPart = intent.hasExactSymbols ? exactSymbolCoverage : weightedLexicalCoverage;
  const vecPart = soft || rawVectorCalibrationAvailable
    ? Math.max(0, Math.min(1, ((soft ? topZ : rawVectorZ) ?? 0) / th.highZMin))
    : Math.max(0, Math.min(1, vectorCosine));
  const rerankPart = rerankScore !== null ? Math.max(0, Math.min(1, rerankScore)) : 0;

  let confidence;
  if (rerankScore !== null) {
    confidence = 0.45 * rerankPart + 0.30 * Math.max(lexPart, vecPart) + 0.15 * symPart + 0.10 * Math.min(1, margin + (multiChannelHits > 1 ? 0.3 : 0));
  } else if (vectorCosine !== null) {
    confidence = intent.hasExactSymbols
      ? (0.45 * symPart + 0.25 * vecPart + 0.20 * lexPart + 0.10 * Math.min(1, margin + (multiChannelHits > 1 ? 0.3 : 0)))
      : (0.45 * vecPart + 0.35 * lexPart + 0.10 * Math.min(1, top1Norm) + 0.10 * Math.min(1, margin + (multiChannelHits > 1 ? 0.3 : 0)));
  } else {
    confidence = intent.hasExactSymbols
      ? (0.55 * symPart + 0.30 * lexPart + 0.15 * Math.min(1, top1Norm))
      : (0.70 * lexPart + 0.20 * Math.min(1, top1Norm) + 0.10 * Math.min(1, margin + (multiChannelHits > 1 ? 0.3 : 0)));
  }
  if (top1Superseded) {
    confidence *= 0.55;
  } else if (top1PromotedLedger) {
    confidence = Math.max(confidence + 0.22, 0.52);
  } else if (top1.kind === 'mo_ledger' && (lexicalCoverage >= 0.35 || exactSymbolCoverage >= 0.5)) {
    confidence += 0.12;
  } else if (top1BridgeHit && (weightedLexicalCoverage >= 0.12 || lexicalCoverage >= 0.16)) {
    // v3.2.0：取消 top1BridgeHit 无条件 0.45 托底，仅在 2-hop 命中具备实质属性词重合时温和加分
    confidence = Math.min(1, confidence + 0.16);
  }
  confidence = Number(Math.max(0, Math.min(1, confidence)).toFixed(4));

  // v3.2.0 / v4.5.0 CRAG OOV 专词覆盖率硬锁计算（单调保真：先用 4.4 基线 domainTerms 评估；
  // 仅当基线触发 OOV 硬锁且存在独立语义向量/时序切点/同源别名锚点时，才执行框架词剥离二次挽救，
  // 数学上严禁将原本 high/ambiguous 的结果反杀为 abstain！）
  const domainTerms = extractQueryDomainTerms(query, intent);
  const scopedAliasMap = extractScopedAliases(effectiveCandidates.slice(0, 6));
  let usedScopedAlias = false;
  const matchesTermWithScopedAlias = (dt, lowText, cand) => {
    if (matchesDomainTerm(dt, lowText)) return true;
    if (dt.kind !== 'zh_domain' && dt.kind !== 'en_domain') return false;
    const srcKey = cand?.echoSourceId || cand?.sourceId || (cand?.session ? `session:${String(cand.session)}` : '__default__');
    const srcAliases = scopedAliasMap.get(srcKey);
    if (!srcAliases) return false;
    const peers = srcAliases.get(dt.low);
    if (!peers) return false;
    for (const peer of peers) {
      const pLow = String(peer).toLowerCase();
      if (pLow && pLow !== dt.low && lowText.includes(pLow)) {
        usedScopedAlias = true;
        return true;
      }
    }
    return false;
  };
  let top3DomainBestCov = 1;
  let top3DomainMinMissing = 0;
  let inheritedDomainMatches = 0;
  const top3UnionMatchedSet = new Set();
  if (domainTerms.length >= 2) {
    top3DomainBestCov = 0;
    top3DomainMinMissing = domainTerms.length;
    for (const cand of effectiveCandidates.slice(0, 3)) {
      if (!cand) continue;
      const low = String(cand.text || cand.snippet || '').toLowerCase();
      let matched = 0;
      const canJoinUnion = !cand.superseded && !isHopfieldWithoutVector(cand);
      for (const dt of domainTerms) {
        if (matchesTermWithScopedAlias(dt, low, cand)) {
          matched += 1;
          if (canJoinUnion) top3UnionMatchedSet.add(dt.low);
        }
      }
      // A live, verified replacement may have dropped the subject in prose.
      // The old subject is only a locator. A value, negation or identifier
      // from the predecessor must never pass the evidence gate by inheritance.
      if (policy !== 'hybrid' && cand.kind === 'mo_ledger' && cand.authority === 'ledger_active'
          && !cand.superseded && cand.promotedFromSupersede && cand.promotedFromText
          && !intent.hasNegation && intent.temporalBias !== 'past' && matched > 0) {
        const before = String(cand.promotedFromText).toLowerCase();
        const locators = domainTerms.filter(dt => dt.kind === 'zh_domain' || dt.kind === 'en_domain');
        const extra = locators.filter(dt => !matchesDomainTerm(dt, low) && matchesDomainTerm(dt, before));
        inheritedDomainMatches = Math.max(inheritedDomainMatches, extra.length);
        matched += extra.length;
        for (const dt of extra) top3UnionMatchedSet.add(dt.low);
      }
      const cov = matched / domainTerms.length;
      const missing = domainTerms.length - matched;
      if (cov > top3DomainBestCov) top3DomainBestCov = cov;
      if (missing < top3DomainMinMissing) top3DomainMinMissing = missing;
    }
  }
  const top3UnionMatchedCount = top3UnionMatchedSet.size;
  const top3UnionDomainCov = domainTerms.length >= 2 ? top3UnionMatchedCount / domainTerms.length : 1;

  const hasSemanticVectorChannel = effectiveCandidates.slice(0, 3).some((c) => {
    if (!c || c.superseded || isHopfieldWithoutVector(c)) return false;
    const ch = Array.isArray(c.channels) ? c.channels : [];
    const rawVec = Number(c.rawScore ?? c.vectorScore ?? 0);
    return ch.includes('vector') && Number.isFinite(rawVec) && rawVec >= 0.50;
  });
  const hasTemporalOrdinalCut = Boolean(temporalSpec?.ordinalAnchor);
  const hasIndependentAnchorForRescue = hasSemanticVectorChannel || hasTemporalOrdinalCut || usedScopedAlias;

  const signals = {
    top1Score: top1.score,
    top1Norm: Number(top1Norm.toFixed(4)),
    lexicalCoverage: Number(lexicalCoverage.toFixed(4)),
    weightedLexicalCoverage: Number(weightedLexicalCoverage.toFixed(4)),
    onlyGenericHits,
    exactSymbolCoverage: Number(exactSymbolCoverage.toFixed(4)),
    domainTermCount: domainTerms.length,
    inheritedDomainMatches,
    top3DomainCoverage: Number(top3DomainBestCov.toFixed(4)),
    top3DomainMissing: top3DomainMinMissing,
    vectorCosine: vectorCosine !== null ? Number(vectorCosine.toFixed(4)) : null,
    vectorZScore: rawVectorZ !== null ? Number(rawVectorZ.toFixed(4)) : null,
    rerankScore: rerankScore !== null ? Number(rerankScore.toFixed(4)) : null,
    margin: Number(margin.toFixed(4)),
    multiChannelHits,
    top1Superseded,
    top1BridgeHit,
  };

  // Only a Cross-Encoder probability can release the OOV lock.
  const strongSymbol = intent.hasExactSymbols && exactSymbolCoverage >= 0.99
    && (intent.strongSymbols ?? intent.exactSymbols ?? []).some((sym) =>
      !isBareNumericTerm(sym) && (/[0-9._:/\\-]/u.test(sym) || /^[A-Z]{3,}$/u.test(sym)
        || ((String(sym).match(/[A-Z]/gu) || []).length >= 3 && /[a-z]/u.test(sym)))
      && String(top1.text || top1.snippet || '').toLowerCase().includes(String(sym).toLowerCase()));
  // Only the retrieved, verified bridge evidence can release this lock. A quote
  // in user text alone is insufficient.
  const verifiedQuotedBridge = top1BridgeHit && /["“”‘’「」『』]/u.test(String(query || ''));
  const isMultiHopOrEvolution = MULTIHOP_REL_RE.test(String(query || '')) || MULTI_SESSION_AGG_RE.test(String(query || ''));

  // 单调二次框架词剥离校验（仅在具备独立语义向量/时序切点/同源别名锚点，或纯中文长口语问句 FTS 命中核心非泛实体时计算；
  // 绝不放行英文/代码符号/短 OOV 探测/无关闲聊）
  const isLongColloquialZhFts = !intent.hasExactSymbols
    && !top1Superseded
    && !onlyGenericHits
    && !isHopfieldWithoutVector(top1)
    && Array.from(String(query || '').trim()).length >= 14
    && nonHopfieldChannels.some((c) => c === 'fts' || c === 'ledger')
    && domainTerms.length >= 2
    && domainTerms.every((dt) => dt.kind === 'zh_domain');
  const statusEnumStripped = hasMultiChoiceStatusEnum(query);
  let calibratedTerms = [];
  let calBestCov = 0;
  let calMinMissing = Infinity;
  let calUnionMatchedCount = 0;
  let calUnionDomainCov = 0;
  let calibratedTermCount = 0;
  let framingCalibratedRescue = false;
  if ((hasIndependentAnchorForRescue || isLongColloquialZhFts) && domainTerms.length >= 2) {
    calibratedTerms = extractQueryDomainTerms(query, intent, { stripFraming: true });
    calibratedTermCount = calibratedTerms.length;
    if (calibratedTerms.length >= 1 && calibratedTerms.length < domainTerms.length) {
      calMinMissing = calibratedTerms.length;
      const calUnionSet = new Set();
      let hasNonGenericHit = false;
      for (const cand of effectiveCandidates.slice(0, 3)) {
        if (!cand || cand.superseded || isHopfieldWithoutVector(cand)) continue;
        const low = String(cand.text || cand.snippet || '').toLowerCase();
        let matched = 0;
        for (const dt of calibratedTerms) {
          if (matchesTermWithScopedAlias(dt, low, cand)) {
            matched += 1;
            calUnionSet.add(dt.low);
          }
        }
        if (matched > 0 && !cand.overlap?.onlyGenericHits) hasNonGenericHit = true;
        const cov = matched / calibratedTerms.length;
        const missing = calibratedTerms.length - matched;
        if (cov > calBestCov) calBestCov = cov;
        if (missing < calMinMissing) calMinMissing = missing;
      }
      calUnionMatchedCount = calUnionSet.size;
      calUnionDomainCov = calUnionMatchedCount / calibratedTerms.length;
      if (hasNonGenericHit) {
        if (hasIndependentAnchorForRescue) {
          if (calibratedTerms.length === 1) {
            // Multi-choice status enum stripping down to 1 entity must never unlock rescue alone.
            framingCalibratedRescue = !statusEnumStripped && calBestCov >= 0.99;
          } else {
            framingCalibratedRescue = (calBestCov >= 0.35 || calMinMissing < 2)
              || (isMultiHopOrEvolution && effectiveCandidates.length >= 2 && calBestCov > 0 && calUnionMatchedCount >= 2 && calUnionDomainCov >= 0.50);
          }
        } else if (isLongColloquialZhFts && !statusEnumStripped) {
          // Strict FTS-only pure Chinese colloquial rescue:
          // requires the stripped core entity(ies) to genuinely hit in top-3 (calBestCov >= 0.50 for >=2 terms, 1.0 for 1 term)
          framingCalibratedRescue = calibratedTerms.length === 1
            ? calBestCov >= 0.99
            : calBestCov >= 0.50;
        }
      }
    }
  }

  const allowCalibratedCov = calibratedTermCount > 0 && !(statusEnumStripped && calibratedTermCount === 1);
  const effectiveCalibratedCov = allowCalibratedCov ? calBestCov : top3DomainBestCov;
  const queryHasZhDomain = domainTerms.some((dt) => dt.kind === 'zh_domain') || /[\u4e00-\u9fff]/u.test(String(query || ''));
  const queryHasEnOrSymDomain = domainTerms.some((dt) => dt.kind === 'en_domain' || dt.kind === 'symbol') || /[a-zA-Z]{3,}/.test(String(query || ''));
  const calibratedCrossChannelSupport = effectiveCandidates.slice(0, 3).some((candidate) => {
    if (!candidate || candidate.superseded || isHopfieldWithoutVector(candidate)) return false;
    const channels = new Set((Array.isArray(candidate?.channels) ? candidate.channels : [])
      .filter((name) => name === 'fts' || name === 'vector' || name === 'ledger'));
    const overlap = candidate?.overlap;
    const weightedLex = Number(overlap?.weightedLexicalCoverage ?? overlap?.lexicalCoverage ?? 0);
    const channelZScores = candidate?.channelZScores || {};
    const sharpIndependentChannel = Array.from(channels).some((name) => Number(channelZScores[name]) >= 1.5);
    if (channels.size >= 2 && weightedLex >= 0.22 && !overlap?.onlyGenericHits && sharpIndependentChannel) {
      return true;
    }
    const rawVec = Number(candidate?.rawScore ?? candidate?.vectorScore ?? 0);
    if (channels.has('fts') && channels.has('vector') && !overlap?.onlyGenericHits) {
      if (weightedLex >= 0.25 && rawVec >= 0.54 && (effectiveCalibratedCov >= 0.20 || (calibratedTermCount === 0 && domainTerms.length <= 2))) {
        return true;
      }
      if (rawVec >= 0.58 && weightedLex >= 0.12 && effectiveCalibratedCov >= 0.35) {
        return true;
      }
    }
    // v4.5.1: Read-only proposalVectorScore endorsement (strict per-candidate self-anchor;
    // never borrows top3DomainBestCov across candidates and never unlocks hasSemanticVectorChannel).
    const proposalVec = Number(candidate?.proposalVectorScore);
    if (
      !channels.has('vector')
      && channels.has('fts')
      && !overlap?.onlyGenericHits
      && !(candidate?.selectorSupport?.conflict > 0)
      && Number.isFinite(proposalVec)
      && proposalVec >= 0.60
      && weightedLex >= 0.24
    ) {
      const candLow = String(candidate.text || candidate.snippet || '').toLowerCase();
      let candDomainMatched = 0;
      let candZhEntityMatched = 0;
      for (const dt of domainTerms) {
        if (matchesTermWithScopedAlias(dt, candLow, candidate)) {
          candDomainMatched += 1;
          if (dt.kind === 'zh_domain' && Array.from(dt.term).length >= 2) {
            candZhEntityMatched += 1;
          }
        }
      }
      const candDomainCov = domainTerms.length > 0 ? candDomainMatched / domainTerms.length : 1;
      const hasEnSelfAnchor = Number(overlap?.exactAsciiMatched ?? 0) >= 1 || Number(overlap?.exactSymbolCoverage ?? 0) > 0;
      const hasZhSelfAnchor = candZhEntityMatched >= 1;
      const hasSelfAnchor = (queryHasZhDomain && !queryHasEnOrSymDomain)
        ? hasZhSelfAnchor
        : (queryHasEnOrSymDomain && !queryHasZhDomain)
          ? hasEnSelfAnchor
          : (hasEnSelfAnchor || hasZhSelfAnchor);
      const meetsLargeQueryFloor = domainTerms.length < 4 || candDomainMatched >= 2 || weightedLex >= 0.35;
      if (hasSelfAnchor && candDomainCov >= 0.25 && meetsLargeQueryFloor) {
        return true;
      }
    }
    return false;
  });
  const multiHopUnionDomainSupport = hasIndependentAnchorForRescue
    && isMultiHopOrEvolution
    && effectiveCandidates.length >= 2
    && top3DomainBestCov > 0
    && top3UnionMatchedCount >= 2
    && top3UnionDomainCov >= 0.50
    && effectiveCandidates.slice(0, 3).some((c) => c && !c.superseded && !isHopfieldWithoutVector(c) && !c.overlap?.onlyGenericHits);
  const hybridDensePoolDualSupport = Boolean(
    hasIndependentAnchorForRescue
    && !top1Superseded
    && !isHopfieldWithoutVector(top1)
    && !onlyGenericHits
    && nonHopfieldChannels.includes('fts')
    && nonHopfieldChannels.includes('vector')
    && (vectorCosine ?? 0) >= 0.58
    && (weightedLexicalCoverage >= 0.10 || lexicalCoverage >= 0.10)
    && (hasTemporalOrdinalCut || effectiveCandidates.length >= 12)
    && ((effectiveCalibratedCov >= 0.35 && !(statusEnumStripped && calibratedTermCount === 1))
      || (domainTerms.length === 1 && top3DomainBestCov >= 0.99)),
  );
  const top1ProposalVec = Number(top1?.proposalVectorScore);
  let proposalDensePoolDualSupport = false;
  if (
    !hybridDensePoolDualSupport
    && !top1Superseded
    && !isHopfieldWithoutVector(top1)
    && !onlyGenericHits
    && !(top1?.selectorSupport?.conflict > 0)
    && nonHopfieldChannels.includes('fts')
    && !nonHopfieldChannels.includes('vector')
    && Number.isFinite(top1ProposalVec)
    && top1ProposalVec >= 0.60
    && (weightedLexicalCoverage >= 0.10 || lexicalCoverage >= 0.10)
    && (hasTemporalOrdinalCut || effectiveCandidates.length >= 12)
  ) {
    const top1CalTerms = calibratedTerms.length > 0
      ? calibratedTerms
      : extractQueryDomainTerms(query, intent, { stripFraming: true });
    if (top1CalTerms.length >= 2) {
      const top1Low = String(top1.text || top1.snippet || '').toLowerCase();
      let top1CalMatched = 0;
      let top1ZhMatched = 0;
      for (const dt of top1CalTerms) {
        if (matchesTermWithScopedAlias(dt, top1Low, top1)) {
          top1CalMatched += 1;
          if (dt.kind === 'zh_domain' && Array.from(dt.term).length >= 2) top1ZhMatched += 1;
        }
      }
      const top1CalCov = top1CalMatched / top1CalTerms.length;
      const top1EnAnchor = Number(overlap?.exactAsciiMatched ?? 0) >= 1 || Number(overlap?.exactSymbolCoverage ?? 0) > 0;
      const top1SelfAnchor = (queryHasZhDomain && !queryHasEnOrSymDomain)
        ? top1ZhMatched >= 1
        : (queryHasEnOrSymDomain && !queryHasZhDomain)
          ? top1EnAnchor
          : (top1EnAnchor || top1ZhMatched >= 1);
      if (top1SelfAnchor && top1CalMatched >= 2 && top1CalCov >= 0.50) {
        proposalDensePoolDualSupport = true;
      }
    }
  }
  const densePoolDualEntitySupport = hybridDensePoolDualSupport || proposalDensePoolDualSupport;
  const effectiveSoftMultichannelSupport = softMultichannelSupport || densePoolDualEntitySupport;

  // S2 Root-Cause 1 fix (decoupled literal term gate):
  //   Allow semantic paraphrase / distributed multi-hop / multi-fragment proofs whose non-Hopfield
  //   Top-6 already holds verified same-source evidence consensus, while strictly preserving the OOV
  //   hard-lock for: negation/conflict/bitemporal queries, Hopfield-only candidates, pure missing
  //   exact-symbol probes, and zero-anchor OOV queries (D07 refusal & LoCoMo Cat-5 non-regression).
  // P2-02: Require a non-empty verified echoSourceId/sourceId on top1 and matching sourceIds
  // across the Top-6 pool so unattributed fragments can never relax the OOV refusal lock.
  const rawTop1Src = top1.echoSourceId ?? top1.sourceId ?? '';
  const top1SrcId = typeof rawTop1Src === 'string' && rawTop1Src.trim() ? rawTop1Src.trim() : null;
  const canEvalOovRelief = Boolean(top1SrcId)
    && !top1Superseded
    && !isHopfieldWithoutVector(top1)
    && !intent.hasNegation
    && !bitemp.active
    && conflictCheck.conflicts.length === 0
    && !(intent.hasExactSymbols && exactSymbolCoverage === 0)
    && domainTerms.length >= 2;
  let top6DistributedUnionSupport = false;
  let semanticParaphraseConsensus = false;
  if (canEvalOovRelief) {
    const top6SameSrc = effectiveCandidates.slice(0, 6).filter((c) => {
      if (!c || c.superseded || isHopfieldWithoutVector(c)) return false;
      const rawCSrc = c.echoSourceId ?? c.sourceId ?? '';
      const cSrc = typeof rawCSrc === 'string' && rawCSrc.trim() ? rawCSrc.trim() : null;
      return Boolean(cSrc) && cSrc === top1SrcId;
    });
    const activeTermList = calibratedTerms.length >= 2 ? calibratedTerms : domainTerms;
    const unionMatched = new Set();
    let groundedDocs = 0;
    let strongVecDocs = 0;
    let top1AnchorMatched = false;
    for (let idx = 0; idx < top6SameSrc.length; idx += 1) {
      const c = top6SameSrc[idx];
      const ch = Array.isArray(c.channels) ? c.channels : [];
      const hasFts = ch.includes('fts') || ch.includes('ledger');
      const rawVec = Number(c.rawScore ?? c.vectorScore ?? 0);
      const hasVec = ch.includes('vector') && Number.isFinite(rawVec) && rawVec >= 0.48;
      if (hasVec && rawVec >= 0.56) strongVecDocs += 1;
      if (!hasFts && !hasVec) continue;
      const low = String(c.text || c.snippet || '').toLowerCase();
      let docHits = 0;
      for (const dt of activeTermList) {
        if (matchesTermWithScopedAlias(dt, low, c)) {
          unionMatched.add(dt.low);
          docHits += 1;
        }
      }
      if (docHits > 0 && !c.overlap?.onlyGenericHits) groundedDocs += 1;
      if (idx === 0 && c === top1 && (docHits > 0 || (c.overlap?.exactSymbolCoverage ?? 0) > 0)) {
        top1AnchorMatched = true;
      }
    }
    const unionCov = activeTermList.length > 0 ? unionMatched.size / activeTermList.length : 0;
    top6DistributedUnionSupport = top1AnchorMatched
      && groundedDocs >= 2
      && unionMatched.size >= 2
      && unionCov >= 0.45;
    const top1HasVec = nonHopfieldChannels.includes('vector');
    const top1RawVec = Number(top1.rawScore ?? top1.vectorScore ?? 0);
    const top1Z = rawVectorZ !== null ? rawVectorZ : (soft ? topZ : null);
    semanticParaphraseConsensus = top1AnchorMatched
      && top1HasVec
      && !onlyGenericHits
      && Number.isFinite(top1RawVec)
      && top1RawVec >= 0.58
      && (top1Z === null || top1Z >= Math.max(1.5, th.abstainZMin))
      && strongVecDocs >= 2
      && (nonHopfieldChannels.includes('fts') || unionCov >= 0.25 || top3DomainBestCov >= 0.20);
  }

  const baseOovLock = domainTerms.length >= 2 && top3DomainBestCov < 0.35 && top3DomainMinMissing >= 2
    && !(rerankProb >= 0.85 && !isHopfieldWithoutVector(top1))
    && !strongSymbol && !verifiedQuotedBridge && !calibratedCrossChannelSupport
    && !multiHopUnionDomainSupport && !densePoolDualEntitySupport
    && !top6DistributedUnionSupport && !semanticParaphraseConsensus;
  locks.oovLock = baseOovLock && !framingCalibratedRescue;
  locks.rerankLock = !strongSymbol && verifiedRerank && Number.isFinite(rerankScore) && rerankScore < 0.10;
  locks.geometryZLock = soft && !strongSymbol && (locks.topZScore ?? -Infinity) < th.abstainZMin
    && (onlyGenericHits || weightedLexicalCoverage < th.minLexicalForKeep)
    && !(rerankProb >= th.highRerankMin)
    && !(densePoolDualEntitySupport && (locks.topZScore ?? -Infinity) >= 1.2);
  const strongest=effectiveCandidates.slice(0,5);
  const conflictSelectors = policy!=='hybrid' && !top1PromotedLedger && !top1BridgeHit
    && strongest.some(c=>c.selectorSupport?.conflict>0)
    && !strongest.some(c=>c.selectorSupport?.matched>0 && !c.selectorSupport.conflict);
  if (conflictSelectors && top1.selectorSupport?.conflict>0) {
    return finalizeCragResult({
      verdict:'abstain',confidence:Math.min(.24,confidence),abstained:true,
      abstainReason:'候选只提到了不同的版本、序号或带单位的数值',
      needsVerification:false,verificationHint:null,signals:{...signals,selectorMismatch:true},locks,
    },CRAG_STATES.ABSTAIN_NO_EVIDENCE,[]);
  }
  if (policy !== 'hybrid' && !top1PromotedLedger && !top1BridgeHit
      && top1.speakerSupport && !effectiveCandidates.slice(0,3).some(c=>c.authority==='ledger_active')
      && conflictingSpeaker(effectiveCandidates.slice(0,5).map(c=>c.speakerSupport))) {
    return finalizeCragResult({
      verdict: 'abstain', confidence: Math.min(.24, confidence), abstained: true,
      abstainReason: '对话主题相符，但相关陈述属于另一位说话人',
      needsVerification: false, verificationHint: null, signals: {...signals, speakerMismatch:true}, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }
  if (policy !== 'hybrid' && domainTerms.length === 0 && !intent.hasExactSymbols
      && !top1BridgeHit && !top1PromotedLedger && !intent.hasTemporal
      && weightedLexicalCoverage < th.genericSingleChannelMinWeightedLex
      && !(nonHopfieldChannels.length >= 2 && !onlyGenericHits && weightedLexicalCoverage >= 0.22 && (vectorCosine ?? 0) >= 0.54)
      && !(verifiedRerank && rerankProb >= th.highRerankMin)) {
    return finalizeCragResult({
      verdict: 'abstain', confidence: Math.min(.24, confidence), abstained: true,
      abstainReason: '没有可定位的主题词，原文也未充分支持问题',
      needsVerification: false, verificationHint: null, signals, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }
  if (locks.oovLock) {
    return finalizeCragResult({
      verdict: 'abstain',
      confidence: Math.min(confidence, 0.22),
      abstained: true,
      abstainReason: `CRAG OOV 专词覆盖率硬锁触发：查询含 ${domainTerms.length} 个领域专词，Top-3 覆盖率 ${(top3DomainBestCov * 100).toFixed(1)}% (<35%) 且缺失 ${top3DomainMinMissing} 项，已强制弃权`,
      needsVerification: false,
      verificationHint: null,
      signals, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  if (locks.geometryZLock || locks.rerankLock) {
    return finalizeCragResult({ verdict: 'abstain', confidence: Math.min(confidence, 0.22), abstained: true,
      abstainReason: locks.rerankLock ? 'CRAG 精排概率低于 0.10' : 'CRAG Z-score 与词面证据不足',
      needsVerification: false, verificationHint: null, signals, locks }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  // 1. 判定 abstain（宁缺毋滥，阻断低重叠/全泛词噪音强推；同时检查 Top-3 防止单条噪声占住 Top-1 导致误弃权）
  const hasStrongTop3Support = effectiveCandidates.slice(1, 3).some((c) => {
    if (!c || c.superseded) return false;
    const cLex = c.overlap && c.overlap.weightedLexicalCoverage !== undefined
      ? Number(c.overlap.weightedLexicalCoverage)
      : Number(c.overlap?.lexicalCoverage || 0);
    const cSym = Number(c.overlap?.exactSymbolCoverage || 0);
    if (c.overlap && c.overlap.onlyGenericHits) return false;
    if (c.kind === 'mo_ledger' && (c.promotedFromSupersede || cLex >= 0.26 || cSym >= 0.5)) return true;
    if (intent.hasExactSymbols && cSym >= 0.5 && cLex >= 0.25) return true;
    // Secondary hits can come from a different source and geometry than Top-1.
    if (isHopfieldWithoutVector(c)) return false;
    if (geometryFor(c)?.mode === 'softwhite') return (zFor(c) ?? -Infinity) >= th.abstainZMin;
    const score = c.rawScore ?? c.vectorScore;
    if (rawVectorCalibrationAvailable && rawVectorZByCandidate.has(c)) {
      return rawVectorZByCandidate.get(c) >= th.abstainZMin && (cLex >= 0.12 || rawVectorZByCandidate.get(c) >= th.highZMin);
    }
    return score >= 0.52 && (cLex >= 0.12 || score >= 0.60);
  });

  const top1CalEntityMatch = Boolean(
    framingCalibratedRescue
    && isLongColloquialZhFts
    && !onlyGenericHits
    && !top1Superseded
    && calibratedTerms.length > 0
    && (() => {
      const tLow = String(top1.text || top1.snippet || '').toLowerCase();
      const matched = calibratedTerms.filter((dt) => matchesTermWithScopedAlias(dt, tLow, top1)).length;
      return matched >= 1 && (matched / calibratedTerms.length) >= 0.50;
    })(),
  );
  const noLexical = weightedLexicalCoverage < th.minLexicalForKeep && !top1PromotedLedger && !top1BridgeHit && !top1CalEntityMatch;
  const zeroLexical = lexicalCoverage === 0 && exactSymbolCoverage === 0 && !top1PromotedLedger && !top1BridgeHit;
  const effectiveVecMin = zeroLexical ? Math.max(th.abstainVectorMin, 0.62) : th.abstainVectorMin;
  const noStrongVector = soft ? locks.topZScore < th.abstainZMin
    : rawVectorCalibrationAvailable && rawVectorZByCandidate.has(top1)
      ? rawVectorZ < th.abstainZMin
      : vectorCosine === null || vectorCosine < effectiveVecMin;
  const noStrongRerank = rerankScore === null || rerankScore < th.abstainRerankMin;

  if (noLexical && noStrongVector && noStrongRerank && !hasStrongTop3Support && !effectiveSoftMultichannelSupport) {
    return finalizeCragResult({
      verdict: 'abstain',
      confidence,
      abstained: true,
      abstainReason: 'Top-1 候选去泛词重叠过低且无足够语义/精排证据支撑，触发 CRAG 弃权（避免强推噪音）',
      needsVerification: false,
      verificationHint: null,
      signals, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  // 全泛词问句护栏（如“日志报错了怎么处理”“配置修改后界面加载慢怎么办”）：零专有实体且无高语义/精排支撑 → 果断弃权
  if (
    onlyGenericHits
    && !top1PromotedLedger
    && !top1BridgeHit
    && !hasStrongTop3Support
    && !effectiveSoftMultichannelSupport
    && !highVector
    && (rerankScore === null || rerankScore < th.highRerankMin)
  ) {
    return finalizeCragResult({
      verdict: 'abstain',
      confidence: Math.min(confidence, 0.24),
      abstained: true,
      abstainReason: '查询仅触发通用开发泛词且缺乏专有实体与高语义区分度，触发 CRAG 宁缺毋滥弃权',
      needsVerification: false,
      verificationHint: null,
      signals, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  if (
    intent.hasExactSymbols
    && exactSymbolCoverage === 0
    && !top1PromotedLedger
    && !top1BridgeHit
    && !hasStrongTop3Support
    && weightedLexicalCoverage < 0.30
    && !highVector
    && (rerankScore === null || rerankScore < th.highRerankMin)
  ) {
    return finalizeCragResult({
      verdict: 'abstain',
      confidence,
      abstained: true,
      abstainReason: '查询包含精确符号（' + intent.exactSymbols.slice(0, 3).join(', ') + '），但候选均未命中该符号且语义支撑不足，已弃权',
      needsVerification: false,
      verificationHint: null,
      signals, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  if (confidence < th.abstainConfidence && !hasStrongTop3Support && !effectiveSoftMultichannelSupport && !(top1CalEntityMatch && top1Norm >= 0.50)) {
    return finalizeCragResult({
      verdict: 'abstain',
      confidence,
      abstained: true,
      abstainReason: '综合证据置信度（' + confidence + '）低于弃权阈值（' + th.abstainConfidence + '），已弃权',
      needsVerification: false,
      verificationHint: null,
      signals, locks,
    }, CRAG_STATES.ABSTAIN_NO_EVIDENCE, []);
  }

  if (policy!=='hybrid' && !top1PromotedLedger && !top1BridgeHit) {
    const speakers=strongest.map(c=>c.speakerSupport).filter(Boolean);
    const direct=Math.max(0,...speakers.map(s=>s.direct));
    const rival=Math.max(0,...speakers.map(s=>s.competing));
    if (conflictSelectors || top1.selectorSupport?.conflict || (rival>=.4 && rival>direct)) {
      return finalizeCragResult({
        verdict:'ambiguous',confidence:Math.min(.49,confidence),abstained:false,abstainReason:null,
        needsVerification:true,verificationHint:rival>direct?'需核实是哪位说话人的陈述':'需核实原文中的版本、序号或数量',
        signals:{...signals,needsAttributionCheck:true},locks,
      },CRAG_STATES.NEEDS_VERIFICATION,[]);
    }
  }
  // 2. 判定 high（高置信直出 -> ANSWER）
  const strongExactHit = intent.hasExactSymbols && exactSymbolCoverage >= 0.5 && lexicalCoverage >= 0.35;
  const strongMultiChannel = multiChannelHits >= 2 && (lexicalCoverage >= 0.45
    || (soft || rawVectorCalibrationAvailable ? highVector : vectorCosine >= 0.62));
  const strongSingleChannel = lexicalCoverage >= th.highLexicalMin
    || highVector
    || (rerankScore !== null && rerankScore >= th.highRerankMin);

  const confidenceHigh = confidence >= th.highConfidence && (!soft || weightedLexicalCoverage >= th.minLexicalForKeep);
  if (!top1Superseded && (strongExactHit || strongMultiChannel || strongSingleChannel || confidenceHigh)) {
    // A missing witness can downgrade a result but a match never promotes it.
    // A semantic neighbour, a repeated question or the wrong event clock
    // cannot become an assertion just by receiving several high scores.
    const required = policy === 'hybrid' ? null : answerRequirement(query, top1);
    // ECHO-4.7-C Part 1: Read-only epistemic slot-witness hint attached on high/ambiguous verdicts
    // (never alters verdict / decision / confidence / abstained / cragState / locks!)
    if (required?.state === 'missing') {
      const res = finalizeCragResult({
        verdict:'ambiguous', confidence:Math.min(.49,confidence), abstained:false,
        abstainReason:null, needsVerification:true,
        verificationHint:'找到了相关主题，尚未核实问题所要求的具体值。请打开原文。',
        signals:{...signals,missingAnswerKind:required.kind}, locks,
      }, CRAG_STATES.NEEDS_VERIFICATION, []);
      const eh = computeEpistemicHint(query, res, effectiveCandidates);
      if (eh) res.epistemicHint = eh;
      return res;
    }
    const highRes = finalizeCragResult({
      verdict: 'high',
      confidence,
      abstained: false,
      abstainReason: null,
      needsVerification: false,
      verificationHint: null,
      signals, locks,
    }, CRAG_STATES.ANSWER, []);
    const highEh = computeEpistemicHint(query, highRes, effectiveCandidates);
    if (highEh) highRes.epistemicHint = highEh;
    return highRes;
  }

  // 3. 判定 ambiguous（弱相关或仅剩已废止旧结论 -> NEEDS_VERIFICATION）
  const verificationHint = top1Superseded
    ? '最接近的历史记录已被双时态废止链标记为失效（validUntil=' + (top1.validUntil || 'unknown') + '），建议核实最新状态。'
    : '命中证据相关度中等（confidence=' + confidence + '），建议打开原门牌核实上下文或补充精确关键词。';

  const ambRes = finalizeCragResult({
    verdict: 'ambiguous',
    confidence,
    abstained: false,
    abstainReason: null,
    needsVerification: true,
    verificationHint,
    signals, locks,
  }, CRAG_STATES.NEEDS_VERIFICATION, []);
  const ambEh = computeEpistemicHint(query, ambRes, effectiveCandidates);
  if (ambEh) ambRes.epistemicHint = ambEh;
  return ambRes;
}

// ── 默认关闭的轻量派生线索层（derivedClueLayer，RFC §3.3）────────────────────────
// 铁律：认识卡/派生线索只作门牌候选路由提示，绝不替代原文交付；必须经 ECHO 按门牌取回原文。


// Internal cross-module exports for sibling echo-hybrid modules
export { effectiveCragGeometry, resolveBitemporalEvidencePool };
