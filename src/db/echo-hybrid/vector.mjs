// src/db/echo-hybrid/vector.mjs — Auto-split domain module from echo-hybrid-search.mjs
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
import { DEFAULT_HOPFIELD_BETA, DEFAULT_HOPFIELD_LAMBDA, DEFAULT_HOPFIELD_MAX_KEEP, DEFAULT_HOPFIELD_MIN_SEED_SCORE, DEFAULT_HOPFIELD_SCAN_LIMIT, DEFAULT_HOPFIELD_SEED_COUNT, MULTIHOP_REL_RE, RRF_K, checkNegativeConditionForCandidate, evaluateTextOverlap, isHopfieldEnabled, optionalAudienceCols, quoteFtsToken, shouldKeepByHygiene, tableExists } from './fts.mjs';
import { effectiveCragGeometry } from './crag.mjs';

function listWindowModelRows(targetDb) {
  if (!targetDb || !tableExists(targetDb, 'echo_vector_models', true)) return [];
  try {
    return targetDb
      .prepare("SELECT * FROM echo_vector_models WHERE preprocess_spec LIKE '%sentence-window%' ORDER BY created_at DESC")
      .all()
      .map((r) => ({
        space: embeddingIdentity(r),
        modelKey: String(r.model_key || ''),
        modelId: String(r.model_id || ''),
        dimension: Number(r.dimension) || 0,
        createdAt: String(r.created_at || ''),
      }))
      .filter((r) => Boolean(r.modelKey));
  } catch (err) {
    if (isEchoReadLocked(err)) throw err;
    return [];
  }
}

function probeWindowVectorPresence(targetDb, sourceIds, modelKey) {
  const present = new Set();
  if (!targetDb || !modelKey || !Array.isArray(sourceIds) || sourceIds.length === 0) return present;
  if (!tableExists(targetDb, 'echo_word_windows', true)) return present;
  try {
    const stmt = targetDb.prepare('SELECT 1 AS x FROM echo_word_windows WHERE echo_source_id = ? AND model_key = ? LIMIT 1');
    for (const sid of sourceIds) {
      if (stmt.get(sid, modelKey)) present.add(sid);
    }
  } catch (err) { if (isEchoReadLocked(err)) throw err; }
  return present;
}

function countWindowVectorsForModel(targetDb, sourceIds, modelKey) {
  if (!targetDb || !modelKey || !Array.isArray(sourceIds) || sourceIds.length === 0) return 0;
  if (!tableExists(targetDb, 'echo_word_windows', true)) return 0;
  let total = 0;
  try {
    const stmt = targetDb.prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE echo_source_id = ? AND model_key = ?');
    for (const sid of sourceIds) {
      const r = stmt.get(sid, modelKey);
      total += Number(r && r.n) || 0;
    }
  } catch (err) { if (isEchoReadLocked(err)) throw err; }
  return total;
}

function extractEmbedderHints(opts, qVecOverride = null) {
  const vec = qVecOverride || (opts && opts.queryVector) || null;
  const emb = opts && opts.embedder ? opts.embedder : null;
  let wantDimension = null;
  if (vec && Number.isFinite(Number(vec.length)) && Number(vec.length) > 0) {
    wantDimension = Number(vec.length);
  } else if (emb) {
    const d = Number(emb.dimension || (emb.fingerprint && emb.fingerprint.dimension) || (emb.modelSpec && emb.modelSpec.dimension) || 0);
    if (Number.isFinite(d) && d > 0) wantDimension = d;
  }
  const wantModelId = String(
    (opts && opts.modelId)
    || (emb && emb.fingerprint && emb.fingerprint.modelId)
    || (emb && emb.modelSpec && emb.modelSpec.modelId)
    || (emb && emb.modelId)
    || '',
  ).trim() || null;
  return { wantDimension, wantModelId };
}

function resolveWindowSearchPlan(metaDb, candidateSourceIds, explicitModelKey, opts, qVecOverride = null) {
  const probeDbs = [];
  let ownedExtStore = null;
  try {
    if (opts.vectorDb) {
      probeDbs.push(opts.vectorDb);
    } else if (opts.preferMetaOnly !== true) {
      const vecPath = resolveVectorsDbForMetaDb(metaDb);
      if (vecPath) {
        try {
          ownedExtStore = openVectorsStore(vecPath, { readOnly: true });
          if (ownedExtStore && ownedExtStore.db) probeDbs.push(ownedExtStore.db);
        } catch (err) { if (isEchoReadLocked(err)) throw err; }
      }
    }
    probeDbs.push(metaDb);

    const { wantDimension, wantModelId } = extractEmbedderHints(opts, qVecOverride);
    const provider = opts.queryVectorFingerprint || opts.embedder;
    let modelMismatch = false;

    const hasFallbackProvider = Boolean(
      (opts && typeof opts.resolveEmbedderForModel === 'function')
      || (opts && opts.fallbackEmbedders && (
        (opts.fallbackEmbedders instanceof Map && opts.fallbackEmbedders.size > 0)
        || (typeof opts.fallbackEmbedders === 'object' && Object.keys(opts.fallbackEmbedders).length > 0)
      )),
    );

    const buildPerSourceFallbackPlans = (emptySources, allWindowModels, excludeModelKey, primaryDim) => {
      if (!Array.isArray(emptySources) || emptySources.length === 0) return [];
      if (!Array.isArray(allWindowModels) || allWindowModels.length === 0) return [];
      const plans = [];
      for (const sid of emptySources) {
        let best = null;
        for (const m of allWindowModels) {
          if (!m || !m.modelKey) continue;
          if (excludeModelKey && m.modelKey === excludeModelKey) continue;
          const mDim = Number(m.dimension) || 0;
          const sameDim = Boolean(primaryDim && primaryDim > 0 && mDim === primaryDim);
          // A second key may use different weights even at identical dimensions.
          if (!hasFallbackProvider) continue;
          let rowCount = 0;
          for (const pdb of probeDbs) {
            rowCount = Math.max(rowCount, countWindowVectorsForModel(pdb, [sid], m.modelKey));
          }
          if (rowCount <= 0) continue;
          if (
            !best
            || (sameDim && !best.sameDim)
            || (sameDim === best.sameDim && (
              rowCount > best.rowCount
              || (rowCount === best.rowCount && String(m.createdAt || '') > String(best.createdAt || ''))
            ))
          ) {
            best = {
              echoSourceId: sid,
              modelKey: m.modelKey,
              modelId: m.modelId || null,
              dimension: mDim || null,
              rowCount,
              sameDim,
              space: m.space,
              allowDimensionLookup: allWindowModels.filter(x=>x.dimension===mDim).length===1,
              createdAt: m.createdAt || '',
            };
          }
        }
        if (best) plans.push(best);
      }
      return plans;
    };

    // 1. 收集候选窗口模型（显式优先，否则收集外部向量分库 + meta.sqlite 全部 sentence-window 模型）
    let allWindowModels = [];
    let candidateModels = [];
    let filteredByDimension = false;
    if (explicitModelKey) {
      const mk = String(explicitModelKey);
      let meta = null;
      for (const pdb of probeDbs) {
        const hit = listWindowModelRows(pdb).find((r) => r.modelKey === mk);
        if (hit) { meta = hit; break; }
      }
      candidateModels = [meta || { modelKey: mk, modelId: '', dimension: 0, createdAt: '' }];
      // BUG-08 修复：显式传 modelKey 时仍严格执行维度门禁校验，绝不跨维度强查
      if (wantDimension && wantDimension > 0) {
        const before = candidateModels.length;
        candidateModels = candidateModels.filter((m) => !m.dimension || Number(m.dimension) === wantDimension);
        if (before > 0 && candidateModels.length === 0) filteredByDimension = true;
      }
    } else {
      const seenModels = new Set();
      for (const pdb of probeDbs) {
        for (const row of listWindowModelRows(pdb)) {
          if (!seenModels.has(row.modelKey)) {
            seenModels.add(row.modelKey);
            allWindowModels.push(row);
          }
        }
      }
      candidateModels = allWindowModels.slice();
      // ★ v3.1.1 精准维度门禁：已知查询向量/底座维度时，严格过滤维度一致的模型，绝不拿 1024d 去查 512d 矩阵！
      if (wantDimension && wantDimension > 0) {
        const before = candidateModels.length;
        candidateModels = candidateModels.filter((m) => Number(m.dimension) === wantDimension);
        if (before > 0 && candidateModels.length === 0) filteredByDimension = true;
      }
    }

    if (candidateModels.length) {
      candidateModels = candidateModels.filter(m =>
        (!wantModelId || m.modelId===wantModelId) && matchesRegisteredSpace(provider,m.space));
      // Callers with just a vector or dimension cannot disambiguate two
      // different spaces. Require a key or a more specific fingerprint.
      if (!explicitModelKey && candidateModels.length>1) {
        const visible = candidateModels.filter(m=>probeDbs.some(pdb=>
          probeWindowVectorPresence(pdb,candidateSourceIds,m.modelKey).size>0));
        if (new Set(visible.map(m=>JSON.stringify(m.space))).size>1) candidateModels=[];
        else if (visible.length) candidateModels=visible;
      }
      modelMismatch = candidateModels.length===0;
    }
    if (candidateModels.length === 0) {
      // 仅当未显式指定 modelKey 且调用方显式提供了跨维 fallback embedder 时，尝试为源规划安全跨维回落
      const fallbackPlans = (!explicitModelKey && hasFallbackProvider)
        ? buildPerSourceFallbackPlans(candidateSourceIds, allWindowModels, null, wantDimension)
        : [];
      return {
        modelKey: null,
        modelId: null,
        dimension: null,
        dimensionMismatch: filteredByDimension,
        modelMismatch,
        activeSources: [],
        skippedEmptySources: candidateSourceIds.slice(),
        fallbackPlans,
      };
    }

    // 2. 为每个候选模型做 O(log N) 点查，优先匹配对应 model_id 且有非空窗口向量的最新 model_key
    let chosenModel = candidateModels[0];
    let chosenActiveSet = new Set();
    let bestModelIdMatch = false;
    let bestActiveCount = -1;
    let bestRowCount = -1;
    let bestCreatedAt = '';

    for (const m of candidateModels) {
      const mk = m.modelKey;
      const activeSet = new Set();
      for (const pdb of probeDbs) {
        const hitSet = probeWindowVectorPresence(pdb, candidateSourceIds, mk);
        for (const sid of hitSet) activeSet.add(sid);
      }
      if (activeSet.size === 0) continue;

      if (candidateModels.length === 1) {
        chosenModel = m;
        chosenActiveSet = activeSet;
        bestActiveCount = activeSet.size;
        break;
      }

      const isModelIdMatch = Boolean(wantModelId && m.modelId === wantModelId);
      let rowCount = 0;
      const activeList = Array.from(activeSet);
      for (const pdb of probeDbs) {
        rowCount = Math.max(rowCount, countWindowVectorsForModel(pdb, activeList, mk));
      }

      // 优先规则：
      //   1) 精确匹配 wantModelId 的非空模型优先；
      //   2) 同匹配级别下，若 wantModelId 命中则优先最新 createdAt（再按 rowCount 破平）；
      //      否则沿用最大覆盖窗口数 rowCount（再按 activeSet.size 破平）。
      const better = bestActiveCount < 0
        || (isModelIdMatch && !bestModelIdMatch)
        || (isModelIdMatch === bestModelIdMatch && (
          isModelIdMatch
            ? (m.createdAt > bestCreatedAt || (m.createdAt === bestCreatedAt && (rowCount > bestRowCount || activeSet.size > bestActiveCount)))
            : (rowCount > bestRowCount || (rowCount === bestRowCount && activeSet.size > bestActiveCount))
        ));
      if (better) {
        chosenModel = m;
        chosenActiveSet = activeSet;
        bestModelIdMatch = isModelIdMatch;
        bestActiveCount = activeSet.size;
        bestRowCount = rowCount;
        bestCreatedAt = m.createdAt || '';
      }
    }

    const activeSources = candidateSourceIds.filter((sid) => chosenActiveSet.has(sid));
    const skippedEmptySources = candidateSourceIds.filter((sid) => !chosenActiveSet.has(sid));
    const fallbackPlans = (!explicitModelKey && skippedEmptySources.length > 0)
      ? buildPerSourceFallbackPlans(
        skippedEmptySources,
        allWindowModels,
        chosenModel.modelKey,
        wantDimension || chosenModel.dimension || null,
      )
      : [];
    return {
      modelKey: chosenModel.modelKey,
      space: chosenModel.space,
      modelId: chosenModel.modelId || null,
      dimension: chosenModel.dimension || null,
      activeSources,
      skippedEmptySources,
      fallbackPlans,
    };
  } finally {
    if (ownedExtStore) {
      try { ownedExtStore.close(); } catch {}
    }
  }
}

// ── 路 2：句窗语义向量检索（优雅降级，永不阻断）───────────────────────────────
async function searchVectorChannel(db, query, intent, units, opts, viewerCtx, hygieneCtx) {
  const status = { available: false, degraded: false, count: 0, reason: null, mode: null };
  if (opts.enableVector === false) {
    status.reason = 'disabled';
    return { items: [], status };
  }

  const vecLimit = Math.max(20, Math.min(80, Number(opts.vectorCandidateLimit) || (opts.limit * 4)));
  const vecFetchLimit = vecLimit;
  const includeNonDialogue = opts.includeNonDialogue === true || opts.includeInjected === true;
  let rawHits = null;
  let resolvedSourceId = opts.echoSourceId || null;
  let hopfieldContext = null;
  const projectedRefsBySource = new Map();
  let relationalContext = null;


  try {
    if (typeof opts.vectorSearchFn === 'function') {
      status.mode = 'injected';
      const out = await awaitEchoAbortable(opts.vectorSearchFn(query, {
        db,
        limit: vecLimit,
        echoSourceId: resolvedSourceId,
        intent,
        includeNonDialogue,
      }), opts.signal);
      rawHits = Array.isArray(out) ? out : (out && Array.isArray(out.results) ? out.results : []);
      status.geometry = out?.geometry ?? opts.geometry;
      status.available = true;
      if (out && out._projectedRef && resolvedSourceId) {
        projectedRefsBySource.set(String(resolvedSourceId), out._projectedRef);
      }
      if (opts.queryVector || (out && (out.queryVector || out._projectedRef))) {
        const injectedQVec = opts.queryVector || out?.queryVector || null;
        relationalContext = {
          qVec: injectedQVec,
          dimension: injectedQVec ? injectedQVec.length : null,
          projectedRefsBySource,
          activeFrame: opts.isotropyFrame || out?._projectedRef?.activeFrame || null,
        };
      }
    } else if (
      opts.queryVector
      || (opts.embedder && typeof opts.embedder.embedQueries === 'function')
      || typeof opts.resolveEmbedderForModel === 'function'
      || Boolean(opts.fallbackEmbedders)
    ) {
      if (!tableExists(db, 'echo_index_sources', true)) {
        status.degraded = true;
        status.reason = 'vector_tables_missing';
        return { items: [], status };
      }

      const candidateSourceIds = resolvedSourceId
        ? [String(resolvedSourceId)]
        : db
            .prepare("SELECT echo_source_id FROM echo_index_sources WHERE state = 'committed' ORDER BY generation DESC, echo_source_id ASC")
            .all()
            .map((r) => String(r.echo_source_id))
            .filter(Boolean);

      if (candidateSourceIds.length === 0) {
        status.degraded = true;
        status.reason = 'no_committed_source';
        return { items: [], status };
      }

      let qVec = opts.queryVector || null;
      const preHints = extractEmbedderHints(opts, qVec);
      let plan = null;
      if (preHints.wantDimension || opts.modelKey) {
        plan = resolveWindowSearchPlan(db, candidateSourceIds, opts.modelKey || null, opts, qVec);
        const hasFallbackPlans = Array.isArray(plan.fallbackPlans) && plan.fallbackPlans.length > 0;
        if (!plan.modelKey && !hasFallbackPlans) {
          status.degraded = true;
          status.reason = plan.dimensionMismatch ? 'dimension_mismatch' : plan.modelMismatch ? 'vector_space_mismatch' : 'window_model_not_found';
          return { items: [], status };
        }
        if (plan.activeSources.length === 0 && !hasFallbackPlans) {
          status.degraded = true;
          status.reason = 'ECHO_WINDOW_SOURCE_EMPTY';
          status.coveredSources = [];
          status.skippedEmptySources = plan.skippedEmptySources;
          return { items: [], status };
        }
      }

      if (!qVec && opts.embedder && typeof opts.embedder.embedQueries === 'function') {
        const needPrimaryEmbed = !plan || plan.activeSources.length > 0;
        if (needPrimaryEmbed) {
          const request = opts.embedder.deferred
            ? opts.embedder.embedQueries([query],plan?.space)
            : opts.embedder.embedQueries([query]);
          const embedded = await awaitEchoAbortable(request, opts.signal);
          opts.signal?.throwIfAborted();
          opts.checkCancelled?.();
          qVec = embedded && embedded[0] ? embedded[0].vector : null;
        }
      }

      if (!plan) {
        plan = resolveWindowSearchPlan(db, candidateSourceIds, opts.modelKey || null, opts, qVec);
        const hasFallbackPlans = Array.isArray(plan.fallbackPlans) && plan.fallbackPlans.length > 0;
        if (!plan.modelKey && !hasFallbackPlans) {
          status.degraded = true;
          status.reason = plan.dimensionMismatch ? 'dimension_mismatch' : plan.modelMismatch ? 'vector_space_mismatch' : 'window_model_not_found';
          return { items: [], status };
        }
        if (plan.activeSources.length === 0 && !hasFallbackPlans) {
          status.degraded = true;
          status.reason = 'ECHO_WINDOW_SOURCE_EMPTY';
          status.coveredSources = [];
          status.skippedEmptySources = plan.skippedEmptySources;
          return { items: [], status };
        }
      }

      if (!qVec && plan.activeSources.length > 0) {
        status.degraded = true;
        status.reason = 'query_embedding_unavailable';
        return { items: [], status };
      }

      const modelKey = plan.modelKey;
      status.mode = 'window-vectors';
      if (modelKey) status.modelKey = modelKey;
      if (plan.dimension || qVec) status.dimension = plan.dimension || (qVec ? qVec.length : null);
      if (plan.modelId) status.modelId = plan.modelId;
      const mergedHits = [];
      const coveredSources = [];
      const skippedEmptySet = new Set(plan.skippedEmptySources || []);
      const fallbackSources = [];
      let lastError = null;
      let primaryActiveFrame = null;

      if (modelKey && qVec && plan.activeSources.length > 0) {
        for (const srcId of plan.activeSources) {
          opts.checkCancelled?.();
          opts.signal?.throwIfAborted();
          try {
            const res = await searchWindowVectorsAsync(db, qVec, {
              modelKey,
              echoSourceId: srcId,
              limit: vecFetchLimit,
              includeNonDialogue,
              isotropyFrame: opts.isotropyFrame,
              useIsotropy: opts.useIsotropy,
              vectorDb: opts.vectorDb || null,
              preferMetaOnly: opts.preferMetaOnly === true,
              kernelEndpoint: opts.ternaryEndpoint || opts.kernelEndpoint || null,
              disableTernary: opts.disableTernary === true,
            });
            coveredSources.push(srcId);
            if (res && res._projectedRef) {
              projectedRefsBySource.set(srcId, res._projectedRef);
              if (!primaryActiveFrame && res._projectedRef.activeFrame) {
                primaryActiveFrame = res._projectedRef.activeFrame;
              }
            }
            const rows = Array.isArray(res && res.results) ? res.results : [];
            for (const hit of rows) {
              mergedHits.push({
                ...hit,
                geometry: res.geometry,
                echoSourceId: hit.echoSourceId || srcId,
              });
            }
          } catch (srcErr) {
            if (isEchoReadLocked(srcErr)) throw srcErr;
            if (srcErr && srcErr.code === 'ECHO_WINDOW_SOURCE_EMPTY') {
              skippedEmptySet.add(srcId);
            } else {
              lastError = srcErr;
            }
          }
        }
      }

      // Encode once per registered model key. No shared query buffer across model keys.
      const fallbackPlans = Array.isArray(plan.fallbackPlans) ? plan.fallbackPlans : [];
      if (fallbackPlans.length > 0) {
        const resolveFallbackQueryVec = async (fp) => {
          const targetDim = Number(fp.dimension) || 0;
          const modelMeta = {
            modelKey: fp.modelKey,
            modelId: fp.modelId || null,
            dimension: targetDim || null,
            echoSourceId: fp.echoSourceId,
            space: fp.space,
            allowDimensionLookup: fp.allowDimensionLookup,
          };
          let provider = getFallbackProvider(opts.fallbackEmbedders, modelMeta);
          if (!provider && typeof opts.resolveEmbedderForModel === 'function') {
            try {
              provider = await awaitEchoAbortable(opts.resolveEmbedderForModel(modelMeta), opts.signal);
              opts.signal?.throwIfAborted();
              opts.checkCancelled?.();
            } catch (fbErr) {
              if (isEchoReadLocked(fbErr)) throw fbErr;
              provider = null;
            }
          }
          if (!provider || !matchesRegisteredSpace(provider.embedder || provider, fp.space)) return null;

          let vec = null;
          if (Array.isArray(provider) || ArrayBuffer.isView(provider)) {
            vec = provider;
          } else if (provider.vector && (Array.isArray(provider.vector) || ArrayBuffer.isView(provider.vector))) {
            vec = provider.vector;
          } else {
            const embObj = typeof provider.embedQueries === 'function'
              ? provider
              : (provider.embedder && typeof provider.embedder.embedQueries === 'function' ? provider.embedder : null);
            if (embObj) {
              const embedded = await awaitEchoAbortable(embObj.embedQueries([query]), opts.signal);
              opts.signal?.throwIfAborted();
              opts.checkCancelled?.();
              vec = embedded && embedded[0] ? embedded[0].vector : null;
            }
          }

          // 严格维度校验：绝不拿不匹配维度的向量强查矩阵
          if (!vec || (targetDim > 0 && vec.length !== targetDim)) {
            return null;
          }
          return vec;
        };

        const plansByModel = new Map();
        for (const fp of fallbackPlans) {
          if (!plansByModel.has(fp.modelKey)) plansByModel.set(fp.modelKey, []);
          plansByModel.get(fp.modelKey).push(fp);
        }
        for (const group of plansByModel.values()) {
          const sample = group[0];
          const fbVec = await resolveFallbackQueryVec(sample);
          if (!fbVec) continue;
          for (const fp of group) {
            opts.checkCancelled?.();
            opts.signal?.throwIfAborted();
            const srcId = fp.echoSourceId;
            if (coveredSources.includes(srcId)) continue;
            try {
              const res = await searchWindowVectorsAsync(db, fbVec, {
                modelKey: fp.modelKey,
                echoSourceId: srcId,
                limit: vecFetchLimit,
                includeNonDialogue,
                isotropyFrame: undefined,
                useIsotropy: opts.useIsotropy,
                vectorDb: opts.vectorDb || null,
                preferMetaOnly: opts.preferMetaOnly === true,
                kernelEndpoint: opts.ternaryEndpoint || opts.kernelEndpoint || null,
                disableTernary: opts.disableTernary === true,
              });
              coveredSources.push(srcId);
              skippedEmptySet.delete(srcId);
              fallbackSources.push({
                echoSourceId: srcId,
                modelKey: fp.modelKey,
                modelId: fp.modelId || null,
                dimension: fp.dimension || fbVec.length,
                fallbackFromModelKey: modelKey || null,
              });
              // Do not share projections or centering across distinct encoders.
              const rows = Array.isArray(res && res.results) ? res.results : [];
              for (const hit of rows) {
                mergedHits.push({
                  ...hit,
                  geometry: res.geometry,
                  echoSourceId: hit.echoSourceId || srcId,
                  fallbackFromModelKey: modelKey || null,
                });
              }
            } catch (srcErr) {
              if (isEchoReadLocked(srcErr)) throw srcErr;
              if (srcErr && srcErr.code === 'ECHO_WINDOW_SOURCE_EMPTY') {
                skippedEmptySet.add(srcId);
              } else {
                lastError = srcErr;
              }
            }
          }
        }
      }

      const skippedEmptySources = Array.from(skippedEmptySet);

      if (coveredSources.length === 0) {
        status.available = false;
        status.degraded = true;
        status.reason = (lastError && lastError.code) || (plan.dimensionMismatch ? 'dimension_mismatch' : 'ECHO_WINDOW_SOURCE_EMPTY');
        status.coveredSources = [];
        status.skippedEmptySources = skippedEmptySources;
        return { items: [], status };
      }

      if (!status.modelKey && fallbackSources.length > 0) {
        status.modelKey = fallbackSources[0].modelKey;
        status.dimension = fallbackSources[0].dimension;
        if (fallbackSources[0].modelId) status.modelId = fallbackSources[0].modelId;
      }
      if (fallbackSources.length > 0) {
        status.fallbackSources = fallbackSources;
      }

      const bySimilarity = (a, b) => {
        const sa = Number(a.score !== undefined ? a.score : a.similarity) || 0;
        const sb = Number(b.score !== undefined ? b.score : b.similarity) || 0;
        if (sb !== sa) return sb - sa;
        return String(a.ptr || '').localeCompare(String(b.ptr || ''));
      };
      if (!fallbackSources.length) {
        rawHits = mergedHits.sort(bySimilarity).slice(0, vecFetchLimit);
      } else {
        // Cosine magnitudes are not comparable across embedding spaces.
        // Interleave local ranks, then require independent text support.
        const spaces = new Map();
        const keyOf = new Map(fallbackSources.map(f=>[f.echoSourceId,f.modelKey]));
        for (const hit of mergedHits) {
          const key = keyOf.get(hit.echoSourceId) || modelKey;
          if (!spaces.has(key)) spaces.set(key,[]);
          spaces.get(key).push(hit);
        }
        for (const list of spaces.values()) list.sort(bySimilarity);
        status.spaceCount = spaces.size;
        rawHits = [];
        for (let i=0; rawHits.length < Math.min(vecFetchLimit, mergedHits.length); i++) {
          for (const list of spaces.values()) {
            if (list[i]) rawHits.push(list[i]);
            if (rawHits.length === vecFetchLimit) break;
          }
        }
      }
      resolvedSourceId = coveredSources[0];
      status.available = true;
      status.coveredSources = coveredSources;
      status.skippedEmptySources = skippedEmptySources;
      hopfieldContext = (qVec && modelKey)
        ? {
          qVec,
          modelKey,
          coveredSources: coveredSources.filter((sid) => !fallbackSources.some((f) => f.echoSourceId === sid)),
          dimension: plan.dimension || qVec.length,
        }
        : null;
      relationalContext = {
        qVec: qVec || null,
        dimension: qVec ? qVec.length : (status.dimension || null),
        projectedRefsBySource,
        activeFrame: opts.isotropyFrame || primaryActiveFrame || null,
      };
    } else {
      status.degraded = true;
      status.reason = 'no_vector_provider';
      return { items: [], status };
    }
  } catch (err) {
    if (isEchoReadLocked(err)) throw err;
    status.available = false;
    status.degraded = true;
    status.reason = (err && err.code) || 'vector_search_failed';
    return { items: [], status };
  }

  if (!Array.isArray(rawHits) || rawHits.length === 0) {
    status.count = 0;
    return { items: [], status };
  }

  // 按 wordOrd 批量水合原文、元数据与真实命名空间（BUG-08：绝不硬编码 'log'）
  const sourceNsById = new Map();
  if (tableExists(db, 'echo_index_sources', true)) {
    try {
      for (const s of db.prepare('SELECT echo_source_id, namespace FROM echo_index_sources').all()) {
        sourceNsById.set(String(s.echo_source_id), String(s.namespace || 'log'));
      }
    } catch (err) { if (isEchoReadLocked(err)) throw err; }
  }
  const hasWordsTable = tableExists(db, 'echo_words', true);
  const wordMetaByKey = new Map();
  if (hasWordsTable) {
    const audCols = optionalAudienceCols(db, 'echo_words', 'w');
    const bySource = new Map();
    for (const h of rawHits) {
      const sid = h.echoSourceId || resolvedSourceId;
      const ord = h.wordOrd !== undefined ? Number(h.wordOrd) : null;
      if (sid && Number.isInteger(ord) && ord >= 0) {
        if (!bySource.has(sid)) bySource.set(sid, new Set());
        bySource.get(sid).add(ord);
      }
    }
    for (const [sid, ordSet] of bySource) {
      const ords = Array.from(ordSet);
      const ph = ords.map(() => '?').join(',');
      try {
        const rows = db.prepare(
          'SELECT w.echo_source_id, w.word_ord, w.session, w.ws, w.seq, w.t, w.role, w.kind, w.text' + audCols
          + ' FROM echo_words w WHERE w.echo_source_id = ? AND w.word_ord IN (' + ph + ')',
        ).all(sid, ...ords);
        for (const r of rows) {
          wordMetaByKey.set(sid + '\u0000' + Number(r.word_ord), r);
        }
      } catch (err) { if (isEchoReadLocked(err)) throw err; }
    }
  }

  const out = [];
  const seenKeys = new Set();
  for (const h of rawHits) {
    const score = Number(h.score !== undefined ? h.score : h.similarity);
    if (!Number.isFinite(score)) continue;
    const sid = h.echoSourceId || resolvedSourceId || null;
    const ord = h.wordOrd !== undefined && h.wordOrd !== null ? Number(h.wordOrd) : null;
    const hydrated = (sid && ord !== null) ? wordMetaByKey.get(sid + '\u0000' + ord) : null;

    if (hydrated && viewerCtx.hasExplicitViewer && !allowed(inferAudienceFromStorageRow(hydrated), viewerCtx.viewer)) {
      continue;
    }

    const fullText = hydrated ? String(hydrated.text || '') : String(h.text || h.snippet || '');
    const charStart = h.charStart !== undefined && h.charStart !== null ? Number(h.charStart) : null;
    const charEnd = h.charEnd !== undefined && h.charEnd !== null ? Number(h.charEnd) : null;
    let windowText = fullText;
    if (
      fullText
      && charStart !== null
      && charEnd !== null
      && charStart >= 0
      && charEnd > charStart
      && charEnd <= fullText.length
    ) {
      windowText = fullText.slice(charStart, charEnd);
    }

    const safeFullText = viewerCtx.nonOwner ? redactForViewer(fullText, viewerCtx.viewer) : fullText;
    const safeWindowText = viewerCtx.nonOwner ? redactForViewer(windowText, viewerCtx.viewer) : windowText;

    const realNs = (sid && sourceNsById.get(String(sid)))
      || (h.namespace ? String(h.namespace) : null)
      || (h.ptr && String(h.ptr).includes(':') ? String(h.ptr).split(':', 1)[0] : 'log');
    const ptr = h.ptr || (hydrated ? makePtr(realNs, hydrated.session, Number(hydrated.seq)) : null);
    if (!shouldKeepByHygiene(ptr, fullText || windowText, hygieneCtx)) continue;
    const key = (sid && ord !== null)
      ? ('w:' + sid + ':' + ord)
      : (ptr ? ('ptr:' + ptr) : ('vec:' + out.length));

    // 同一个 word 命中多个句窗时，只保留余弦最高的那一个窗口（已按降序进来，跳过更低分窗口）
    if (seenKeys.has(key)) continue;
    seenKeys.add(key);

    const overlap = evaluateTextOverlap(safeFullText || safeWindowText, intent, units);
    out.push({
      key,
      kind: 'echo_word',
      surface: 'windows',
      ptr,
      echoSourceId: sid,
      namespace: realNs,
      wordOrd: ord,
      windowOrd: h.windowOrd !== undefined && h.windowOrd !== null ? Number(h.windowOrd) : null,
      charStart,
      charEnd,
      hitWindowText: safeWindowText,
      session: hydrated ? hydrated.session : (h.session || null),
      seq: hydrated ? Number(hydrated.seq) : (h.seq !== undefined ? Number(h.seq) : null),
      t: hydrated ? hydrated.t : (h.t || null),
      role: hydrated ? (hydrated.role || null) : (h.role || null),
      text: safeFullText,
      snippet: safeWindowText.length > 280 ? safeWindowText.slice(0, 280) + '…' : safeWindowText,
      authority: 'echo_window',
      superseded: false,
      supersededBy: null,
      validUntil: null,
      vectorScore: score,
      geometry: h.geometry ?? status.geometry,
      rawScore: h.rawScore ?? score,
      zScore: h.zScore ?? null,
      ...(h.fallbackFromModelKey !== undefined ? { fallbackFromModelKey: h.fallbackFromModelKey } : {}),
      ...(h.projectedVector ? { projectedVector: h.projectedVector } : {}),
      ...(h.vector ? { vector: h.vector } : {}),
      overlap,
    });
  }

  out.sort((a, b) => b.vectorScore - a.vectorScore);
  const cappedOut = out.slice(0, vecLimit);
  status.count = cappedOut.length;
  status.geometry = effectiveCragGeometry(cappedOut);
  return { items: cappedOut, status, hopfieldContext, relationalContext };
}

// ── 路 5（灰度实验）：Modern Hopfield 一步实时多跳通道 + 4 条 CRAG 零污染铁律 ───
function decodeFloat32Blob(blob, expectedDim) {
  if (!blob || !Number.isInteger(expectedDim) || expectedDim <= 0) return null;
  const bytes = blob instanceof Uint8Array
    ? blob
    : (ArrayBuffer.isView(blob) ? new Uint8Array(blob.buffer, blob.byteOffset, blob.byteLength) : null);
  if (!bytes || bytes.byteLength < expectedDim * 4) return null;
  const out = new Float32Array(expectedDim);
  const dv = new DataView(bytes.buffer, bytes.byteOffset, expectedDim * 4);
  for (let i = 0; i < expectedDim; i += 1) {
    const v = dv.getFloat32(i * 4, true);
    if (!Number.isFinite(v)) return null;
    out[i] = v;
  }
  return out;
}

function l2NormalizeCopy(vec) {
  if (!vec || !Number.isFinite(Number(vec.length)) || vec.length <= 0) return null;
  const n = vec.length;
  const out = new Float32Array(n);
  let sq = 0;
  for (let i = 0; i < n; i += 1) {
    const v = Number(vec[i]);
    if (!Number.isFinite(v)) return null;
    out[i] = v;
    sq += v * v;
  }
  if (sq <= 1e-12) return null;
  const inv = 1 / Math.sqrt(sq);
  for (let i = 0; i < n; i += 1) out[i] *= inv;
  return out;
}

function dotProductF32(a, b) {
  const n = Math.min(a.length, b.length);
  let sum = 0;
  for (let i = 0; i < n; i += 1) sum += a[i] * b[i];
  return sum;
}

/**
 * Modern Hopfield 一步查询扩展（纯函数）：
 *   w_s = softmax(beta * cos(q, v_s))
 *   q_hop = norm((1 - lambda) * q + lambda * sum_s(w_s * v_s))
 */
export function computeHopfieldExpandedQuery(queryVector, seedVectors, options = {}) {
  const qUnit = l2NormalizeCopy(queryVector);
  if (!qUnit || !Array.isArray(seedVectors) || seedVectors.length === 0) return null;
  const dim = qUnit.length;
  const beta = Number.isFinite(Number(options.beta)) ? Number(options.beta) : DEFAULT_HOPFIELD_BETA;
  const rawLambda = Number.isFinite(Number(options.lambda)) ? Number(options.lambda) : DEFAULT_HOPFIELD_LAMBDA;
  const lambda = Math.max(0, Math.min(1, rawLambda));

  const normSeeds = [];
  const cosines = [];
  for (const rawSeed of seedVectors) {
    if (!rawSeed || rawSeed.length !== dim) continue;
    const unitSeed = l2NormalizeCopy(rawSeed);
    if (!unitSeed) continue;
    normSeeds.push(unitSeed);
    cosines.push(dotProductF32(qUnit, unitSeed));
  }
  if (normSeeds.length === 0) return null;

  let maxLogit = -Infinity;
  const logits = cosines.map((c) => {
    const lg = beta * c;
    if (lg > maxLogit) maxLogit = lg;
    return lg;
  });
  let sumExp = 0;
  const exps = logits.map((lg) => {
    const e = Math.exp(lg - maxLogit);
    sumExp += e;
    return e;
  });
  const weights = sumExp > 0 ? exps.map((e) => e / sumExp) : exps.map(() => 1 / exps.length);

  const combined = new Float32Array(dim);
  const keepWeight = 1 - lambda;
  for (let i = 0; i < dim; i += 1) {
    combined[i] = keepWeight * qUnit[i];
  }
  for (let s = 0; s < normSeeds.length; s += 1) {
    const w = lambda * weights[s];
    const sv = normSeeds[s];
    for (let i = 0; i < dim; i += 1) {
      combined[i] += w * sv[i];
    }
  }
  const qHop = l2NormalizeCopy(combined);
  if (!qHop) return null;
  return { qUnit, qHop, weights, seedCosines: cosines };
}

function loadExactWindowVectors(metaDb, extVecDb, modelKey, expectedDim, targets) {
  const out = new Map();
  if (!modelKey || !Array.isArray(targets) || targets.length === 0) return out;
  const probeDbs = [];
  if (extVecDb && tableExists(extVecDb, 'echo_word_windows')) probeDbs.push(extVecDb);
  if (metaDb && metaDb !== extVecDb && tableExists(metaDb, 'echo_word_windows')) probeDbs.push(metaDb);
  if (probeDbs.length === 0) return out;

  const stmts = probeDbs.map((pdb) => ({
    exact: pdb.prepare(
      'SELECT vector_dimension, vector_blob FROM echo_word_windows WHERE echo_source_id = ? AND word_ord = ? AND window_ord = ? AND model_key = ?',
    ),
    firstWin: pdb.prepare(
      'SELECT vector_dimension, vector_blob FROM echo_word_windows WHERE echo_source_id = ? AND word_ord = ? AND model_key = ? ORDER BY window_ord ASC LIMIT 1',
    ),
  }));

  for (const t of targets) {
    if (!t || !t.echoSourceId || !Number.isInteger(t.wordOrd) || t.wordOrd < 0) continue;
    const winOrd = Number.isInteger(t.windowOrd) && t.windowOrd >= 0 ? t.windowOrd : null;
    const mapKey = `${t.echoSourceId}\u0000${t.wordOrd}\u0000${winOrd !== null ? winOrd : '*'}`;
    if (out.has(mapKey)) continue;
    for (const st of stmts) {
      let row = null;
      try {
        row = winOrd !== null
          ? st.exact.get(t.echoSourceId, t.wordOrd, winOrd, modelKey)
          : st.firstWin.get(t.echoSourceId, t.wordOrd, modelKey);
      } catch {
        row = null;
      }
      if (!row || !row.vector_blob) continue;
      const rowDim = Number(row.vector_dimension) || expectedDim;
      if (rowDim !== expectedDim) continue;
      const decoded = decodeFloat32Blob(row.vector_blob, expectedDim);
      const unit = decoded ? l2NormalizeCopy(decoded) : null;
      if (unit) {
        out.set(mapKey, unit);
        break;
      }
    }
  }
  return out;
}

async function searchHopfieldTwoHopChannel(db, query, intent, units, vecRes, ftsRes, ledgerRes, opts, viewerCtx, hygieneCtx) {
  const t0 = Date.now();
  const beta = Number.isFinite(Number(opts.hopfieldBeta)) ? Number(opts.hopfieldBeta) : DEFAULT_HOPFIELD_BETA;
  const lambda = Number.isFinite(Number(opts.hopfieldLambda)) ? Number(opts.hopfieldLambda) : DEFAULT_HOPFIELD_LAMBDA;
  const minSeedScore = Number.isFinite(Number(opts.hopfieldMinSeedScore))
    ? Number(opts.hopfieldMinSeedScore)
    : DEFAULT_HOPFIELD_MIN_SEED_SCORE;
  const seedLimit = Math.max(3, Math.min(5, Number.isFinite(Number(opts.hopfieldSeedCount))
    ? Math.trunc(Number(opts.hopfieldSeedCount))
    : DEFAULT_HOPFIELD_SEED_COUNT));
  const scanLimit = Math.max(8, Math.min(32, Number.isFinite(Number(opts.hopfieldScanLimit))
    ? Math.trunc(Number(opts.hopfieldScanLimit))
    : DEFAULT_HOPFIELD_SCAN_LIMIT));
  const maxKeep = Math.max(1, Math.min(12, Number.isFinite(Number(opts.hopfieldMaxKeep))
    ? Math.trunc(Number(opts.hopfieldMaxKeep))
    : DEFAULT_HOPFIELD_MAX_KEEP));

  const status = {
    enabled: false,
    available: false,
    triggered: false,
    degraded: false,
    count: 0,
    seedCount: 0,
    seedTop1Score: null,
    scanned: 0,
    rawKept: 0,
    beta,
    lambda,
    reason: null,
    ms: 0,
  };

  // 0. 灰度开关门控（默认 false）
  if (!isHopfieldEnabled(opts)) {
    status.reason = 'disabled';
    return { items: [], status };
  }
  status.enabled = true;

  // 1. 强符号查询严格禁开 + 仅允许 semantic 或显式多跳关系词触发
  if (intent.intent === 'exact_symbol' || intent.hasExactSymbols) {
    status.reason = 'exact_symbol_blocked';
    return { items: [], status };
  }
  const hasMultiHopCue = MULTIHOP_REL_RE.test(query);
  if (intent.intent !== 'semantic' && !hasMultiHopCue) {
    status.reason = 'intent_not_eligible';
    return { items: [], status };
  }

  // 检查 1-hop 窗口向量上下文可用性
  const hCtx = vecRes && vecRes.hopfieldContext ? vecRes.hopfieldContext : null;
  const vecItems = Array.isArray(vecRes && vecRes.items) ? vecRes.items : [];
  if (
    !vecRes?.status?.available
    || !hCtx
    || !hCtx.qVec
    || !hCtx.modelKey
    || !Array.isArray(hCtx.coveredSources)
    || hCtx.coveredSources.length === 0
    || vecItems.length === 0
  ) {
    status.reason = 'one_hop_vector_unavailable';
    return { items: [], status };
  }

  const seedTop1 = vecItems[0];
  const top1VecScore = Number(seedTop1.rawScore ?? seedTop1.vectorScore);
  status.seedTop1Score = Number.isFinite(top1VecScore) ? Number(top1VecScore.toFixed(6)) : null;

  // 2. 1-hop 尚未高覆盖直接满足门控：top1WeightedLex < 0.45 && top1VecScore < 0.72
  const top1FtsLex = ftsRes?.items?.[0]?.overlap?.weightedLexicalCoverage ?? ftsRes?.items?.[0]?.overlap?.lexicalCoverage ?? 0;
  const top1VecLex = seedTop1?.overlap?.weightedLexicalCoverage ?? seedTop1?.overlap?.lexicalCoverage ?? 0;
  const top1LedgerLex = (ledgerRes?.items?.[0] && !ledgerRes.items[0].superseded)
    ? (ledgerRes.items[0].overlap?.weightedLexicalCoverage ?? ledgerRes.items[0].overlap?.lexicalCoverage ?? 0)
    : 0;
  const top1WeightedLex = Math.max(top1FtsLex, top1VecLex, top1LedgerLex);
  if (!(top1WeightedLex < 0.45 && top1VecScore < 0.72)) {
    status.reason = 'one_hop_sufficient';
    return { items: [], status };
  }

  // 3. 高质量种子硬门槛：seedTop1.vectorScore >= 0.55
  if (!Number.isFinite(top1VecScore) || top1VecScore < minSeedScore) {
    status.reason = 'seed_score_below_threshold';
    return { items: [], status };
  }

  let ownedExtStore = null;
  let extVecDb = null;
  try {
    if (opts.vectorDb) {
      extVecDb = opts.vectorDb;
    } else if (opts.preferMetaOnly !== true) {
      const vecPath = resolveVectorsDbForMetaDb(db);
      if (vecPath) {
        try {
          ownedExtStore = openVectorsStore(vecPath, { readOnly: true, timeoutMs: 0 });
          extVecDb = ownedExtStore.db;
        } catch (err) {
          if (isEchoReadLocked(err)) throw err;
          extVecDb = null;
        }
      }
    }

    // 取 1-hop 去重 word_ord 后的 Top-S (S in [3, 5]) 精确向量
    const seedTargets = [];
    const seenSeedWords = new Set();
    for (const item of vecItems) {
      if (!item || !item.echoSourceId || !Number.isInteger(item.wordOrd) || item.wordOrd < 0) continue;
      const wKey = `${item.echoSourceId}\u0000${item.wordOrd}`;
      if (seenSeedWords.has(wKey)) continue;
      seenSeedWords.add(wKey);
      seedTargets.push({
        echoSourceId: item.echoSourceId,
        wordOrd: item.wordOrd,
        windowOrd: Number.isInteger(item.windowOrd) && item.windowOrd >= 0 ? item.windowOrd : null,
      });
      if (seedTargets.length >= seedLimit) break;
    }

    const dim = Number(hCtx.dimension) || hCtx.qVec.length;
    const seedVecMap = loadExactWindowVectors(db, extVecDb, hCtx.modelKey, dim, seedTargets);
    const seedVectors = [];
    for (const st of seedTargets) {
      const k = `${st.echoSourceId}\u0000${st.wordOrd}\u0000${st.windowOrd !== null ? st.windowOrd : '*'}`;
      const v = seedVecMap.get(k);
      if (v) seedVectors.push(v);
    }
    if (seedVectors.length === 0) {
      status.degraded = true;
      status.reason = 'seed_vectors_missing';
      status.ms = Date.now() - t0;
      return { items: [], status };
    }

    const expanded = computeHopfieldExpandedQuery(hCtx.qVec, seedVectors, { beta, lambda });
    if (!expanded) {
      status.degraded = true;
      status.reason = 'hopfield_expansion_failed';
      status.ms = Date.now() - t0;
      return { items: [], status };
    }

    status.available = true;
    status.triggered = true;
    status.seedCount = seedVectors.length;

    // 复扫 searchWindowVectorsAsync 取 Top-16
    const mergedHopHits = [];
    for (const srcId of hCtx.coveredSources) {
      try {
        const res = await searchWindowVectorsAsync(db, expanded.qHop, {
          modelKey: hCtx.modelKey,
          echoSourceId: srcId,
          limit: scanLimit,
          includeNonDialogue: opts.includeNonDialogue === true || opts.includeInjected === true,
          // Hopfield expands raw seeds and recomputes original-query cosines in raw space.
          useIsotropy: false,
          vectorDb: opts.vectorDb || null,
          preferMetaOnly: opts.preferMetaOnly === true,
          kernelEndpoint: opts.ternaryEndpoint || opts.kernelEndpoint || null,
          disableTernary: opts.disableTernary === true,
        });
        status.scanned += Number(res && res.scanned) || 0;
        const rows = Array.isArray(res && res.results) ? res.results : [];
        for (const hit of rows) {
          mergedHopHits.push({
            ...hit,
            echoSourceId: hit.echoSourceId || srcId,
          });
        }
      } catch (err) {
        if (isEchoReadLocked(err)) throw err;
        // 单源异常不阻断主流程
      }
    }

    mergedHopHits.sort((a, b) => {
      const sa = Number(a.score !== undefined ? a.score : a.similarity) || 0;
      const sb = Number(b.score !== undefined ? b.score : b.similarity) || 0;
      if (sb !== sa) return sb - sa;
      return String(a.ptr || '').localeCompare(String(b.ptr || ''));
    });

    // 剔除 1-hop 已命中 word_ord，同 word 去重后保留最多 Top-8
    const oneHopWordKeys = new Set();
    for (const it of vecItems) {
      if (it && it.echoSourceId && Number.isInteger(it.wordOrd)) {
        oneHopWordKeys.add(`${it.echoSourceId}\u0000${it.wordOrd}`);
      }
    }

    const keptHits = [];
    const seenNewWords = new Set();
    for (const h of mergedHopHits.slice(0, scanLimit)) {
      const sid = h.echoSourceId || hCtx.coveredSources[0] || null;
      const ord = h.wordOrd !== undefined && h.wordOrd !== null ? Number(h.wordOrd) : null;
      if (!sid || !Number.isInteger(ord) || ord < 0) continue;
      const wKey = `${sid}\u0000${ord}`;
      if (oneHopWordKeys.has(wKey) || seenNewWords.has(wKey)) continue;
      seenNewWords.add(wKey);
      keptHits.push({
        ...h,
        echoSourceId: sid,
        wordOrd: ord,
        windowOrd: h.windowOrd !== undefined && h.windowOrd !== null ? Number(h.windowOrd) : null,
      });
      if (keptHits.length >= maxKeep) break;
    }

    status.rawKept = keptHits.length;
    if (keptHits.length === 0) {
      status.reason = 'no_novel_candidates';
      status.ms = Date.now() - t0;
      return { items: [], status };
    }

    // 点查这最多 8 条候选的精确向量，严格用原始查询向量 q 计算 rawQueryCos = dot(q, v_k)
    const candVecMap = loadExactWindowVectors(db, extVecDb, hCtx.modelKey, dim, keptHits);

    // 水合 echo_words 与真实 namespace
    const sourceNsById = new Map();
    if (tableExists(db, 'echo_index_sources')) {
      try {
        for (const s of db.prepare('SELECT echo_source_id, namespace FROM echo_index_sources').all()) {
          sourceNsById.set(String(s.echo_source_id), String(s.namespace || 'log'));
        }
      } catch (err) {
        if (isEchoReadLocked(err)) throw err;
      }
    }
    const wordMetaByKey = new Map();
    if (tableExists(db, 'echo_words')) {
      const audCols = optionalAudienceCols(db, 'echo_words', 'w');
      const bySource = new Map();
      for (const h of keptHits) {
        if (!bySource.has(h.echoSourceId)) bySource.set(h.echoSourceId, new Set());
        bySource.get(h.echoSourceId).add(h.wordOrd);
      }
      for (const [sid, ordSet] of bySource) {
        const ords = Array.from(ordSet);
        const ph = ords.map(() => '?').join(',');
        try {
          const rows = db.prepare(
            'SELECT w.echo_source_id, w.word_ord, w.session, w.ws, w.seq, w.t, w.role, w.kind, w.text' + audCols
            + ' FROM echo_words w WHERE w.echo_source_id = ? AND w.word_ord IN (' + ph + ')',
          ).all(sid, ...ords);
          for (const r of rows) {
            wordMetaByKey.set(`${sid}\u0000${Number(r.word_ord)}`, r);
          }
        } catch (err) {
        if (isEchoReadLocked(err)) throw err;
      }
      }
    }

    const out = [];
    for (const h of keptHits) {
      const hopScore = Number(h.score !== undefined ? h.score : h.similarity);
      if (!Number.isFinite(hopScore)) continue;
      const winKey = `${h.echoSourceId}\u0000${h.wordOrd}\u0000${Number.isInteger(h.windowOrd) && h.windowOrd >= 0 ? h.windowOrd : '*'}`;
      const candVec = candVecMap.get(winKey);
      // 铁律 2：拿不到精确候选向量就宁可放弃，严禁把 cos(q_hop, v_k) 填入 vectorScore！
      if (!candVec) continue;
      const rawQueryCos = dotProductF32(expanded.qUnit, candVec);
      if (!Number.isFinite(rawQueryCos)) continue;

      const hydrated = wordMetaByKey.get(`${h.echoSourceId}\u0000${h.wordOrd}`) || null;
      if (hydrated && viewerCtx.hasExplicitViewer && !allowed(inferAudienceFromStorageRow(hydrated), viewerCtx.viewer)) {
        continue;
      }

      const fullText = hydrated ? String(hydrated.text || '') : String(h.text || h.snippet || '');
      const charStart = h.charStart !== undefined && h.charStart !== null ? Number(h.charStart) : null;
      const charEnd = h.charEnd !== undefined && h.charEnd !== null ? Number(h.charEnd) : null;
      let windowText = fullText;
      if (
        fullText
        && charStart !== null
        && charEnd !== null
        && charStart >= 0
        && charEnd > charStart
        && charEnd <= fullText.length
      ) {
        windowText = fullText.slice(charStart, charEnd);
      }

      const safeFullText = viewerCtx.nonOwner ? redactForViewer(fullText, viewerCtx.viewer) : fullText;
      const safeWindowText = viewerCtx.nonOwner ? redactForViewer(windowText, viewerCtx.viewer) : windowText;
      const realNs = sourceNsById.get(String(h.echoSourceId))
        || (h.namespace ? String(h.namespace) : null)
        || (h.ptr && String(h.ptr).includes(':') ? String(h.ptr).split(':', 1)[0] : 'log');
      const ptr = h.ptr || (hydrated ? makePtr(realNs, hydrated.session, Number(hydrated.seq)) : null);
      if (!shouldKeepByHygiene(ptr, fullText || windowText, hygieneCtx)) continue;

      const overlap = evaluateTextOverlap(safeFullText || safeWindowText, intent, units);
      out.push({
        key: `w:${h.echoSourceId}:${h.wordOrd}`,
        kind: 'echo_word',
        surface: 'hopfield_2hop',
        ptr,
        echoSourceId: h.echoSourceId,
        namespace: realNs,
        wordOrd: h.wordOrd,
        windowOrd: h.windowOrd,
        charStart,
        charEnd,
        hitWindowText: safeWindowText,
        session: hydrated ? hydrated.session : (h.session || null),
        seq: hydrated ? Number(hydrated.seq) : (h.seq !== undefined ? Number(h.seq) : null),
        t: hydrated ? hydrated.t : (h.t || null),
        role: hydrated ? (hydrated.role || null) : (h.role || null),
        text: safeFullText,
        snippet: safeWindowText.length > 280 ? safeWindowText.slice(0, 280) + '…' : safeWindowText,
        authority: 'echo_hopfield_2hop',
        superseded: false,
        supersededBy: null,
        validUntil: null,
        vectorScore: rawQueryCos,
        hopfieldScore: hopScore,
        overlap,
      });
    }

    out.sort((a, b) => {
      if (b.hopfieldScore !== a.hopfieldScore) return b.hopfieldScore - a.hopfieldScore;
      return b.vectorScore - a.vectorScore;
    });

    status.count = out.length;
    status.ms = Date.now() - t0;
    return { items: out, status };
  } catch (err) {
    if (isEchoReadLocked(err)) throw err;
    status.degraded = true;
    status.reason = (err && err.code) || 'hopfield_search_failed';
    status.ms = Date.now() - t0;
    return { items: [], status };
  } finally {
    if (ownedExtStore) {
      try { ownedExtStore.close(); } catch { /* ignore */ }
    }
  }
}

// ── 路 5b：正交残差二跳检索（Blueprint §2.1）+ 同源实体闭合构造 ─────────────────
async function runResidualSecondHopStage(
  db,
  query,
  intent,
  units,
  rankedCandidates,
  vecRes,
  opts,
  viewerCtx,
  hygieneCtx,
  conditionCtx,
) {
  const anchorLimit = Math.max(1, Math.min(8, Number(opts.residualAnchorLimit) || 4));
  const scanLimit = Math.max(8, Math.min(48, Number(opts.residualScanLimit) || 24));
  const maxBridged = Math.max(1, Math.min(16, Number(opts.residualMaxBridged) || 8));
  const minBridgeScore = Number.isFinite(Number(opts.residualMinBridgeScore))
    ? Number(opts.residualMinBridgeScore)
    : 0.10;
  const residualOpts = opts.residualHopOpts && typeof opts.residualHopOpts === 'object' ? opts.residualHopOpts : {};

  const relCtx = vecRes?.relationalContext || null;
  const hCtx = vecRes?.hopfieldContext || null;
  const qVec = relCtx?.qVec || hCtx?.qVec || opts.queryVector || null;
  const dim = qVec && Number.isFinite(Number(qVec.length)) ? Number(qVec.length) : 0;
  const modelKey = hCtx?.modelKey || vecRes?.status?.modelKey || opts.modelKey || null;
  const projRefs = relCtx?.projectedRefsBySource || null;

  let ownedExtStore = null;
  let extVecDb = null;

  const residualScoreByKey = new Map();
  const entityClosureByPair = new Map();
  const bridgeEdges = [];

  try {
    if (opts.vectorDb) {
      extVecDb = opts.vectorDb;
    } else if (opts.preferMetaOnly !== true && modelKey) {
      const vecPath = resolveVectorsDbForMetaDb(db);
      if (vecPath) {
        try {
          ownedExtStore = openVectorsStore(vecPath, { readOnly: true, timeoutMs: 0 });
          extVecDb = ownedExtStore.db;
        } catch (err) {
          if (isEchoReadLocked(err)) throw err;
          extVecDb = null;
        }
      }
    }

    // 1. Collect Top-M first-hop anchors (preferring candidates with non-empty echoSourceId)
    const anchorCandidates = [];
    for (const c of rankedCandidates) {
      if (!c) continue;
      if (anchorCandidates.length >= anchorLimit) break;
      anchorCandidates.push(c);
    }

    // Load exact window vectors for top-48 candidates when not already attached (enables accurate residual scoring & peer redundancy)
    const poolLookupTargets = [];
    for (const c of rankedCandidates.slice(0, 48)) {
      if (c && c.echoSourceId && Number.isInteger(c.wordOrd) && c.wordOrd >= 0) {
        poolLookupTargets.push({
          echoSourceId: c.echoSourceId,
          wordOrd: c.wordOrd,
          windowOrd: Number.isInteger(c.windowOrd) && c.windowOrd >= 0 ? c.windowOrd : null,
        });
      }
    }
    const anchorVecMap = (modelKey && dim > 0 && poolLookupTargets.length > 0)
      ? loadExactWindowVectors(db, extVecDb, modelKey, dim, poolLookupTargets)
      : new Map();
    const candidateVectorsByKey = new Map();
    for (const c of rankedCandidates.slice(0, 48)) {
      if (!c) continue;
      const scope = String(c.echoSourceId || '').trim();
      const k = String(c.key || c.ptr || '');
      if (!k || dim <= 0) continue;
      let vec = (c.vector && c.vector.length === dim)
        ? c.vector
        : ((c.projectedVector && c.projectedVector.length === dim) ? c.projectedVector : null);
      if (!vec && scope && Number.isInteger(c.wordOrd)) {
        const wKey = `${scope}\u0000${c.wordOrd}\u0000${Number.isInteger(c.windowOrd) && c.windowOrd >= 0 ? c.windowOrd : '*'}`;
        vec = anchorVecMap.get(wKey) || null;
      }
      if (vec) candidateVectorsByKey.set(k, vec);
    }

    const anchorVectors = [];
    const anchorRecords = [];
    const anchorScopes = new Set();
    for (let i = 0; i < anchorCandidates.length; i += 1) {
      const a = anchorCandidates[i];
      const scope = String(a.echoSourceId || '').trim();
      if (scope) anchorScopes.add(scope);

      let vec = null;
      if (dim > 0) {
        if (a.vector && a.vector.length === dim) vec = a.vector;
        else if (a.projectedVector && a.projectedVector.length === dim) vec = a.projectedVector;
        else if (scope && Number.isInteger(a.wordOrd)) {
          const wKey = `${scope}\u0000${a.wordOrd}\u0000${Number.isInteger(a.windowOrd) && a.windowOrd >= 0 ? a.windowOrd : '*'}`;
          vec = anchorVecMap.get(wKey) || null;
          if (!vec && projRefs && Number.isInteger(a.windowOrd)) {
            const ref = projRefs.get(scope);
            if (ref && typeof ref.lookup === 'function') {
              try {
                const looked = ref.lookup(a.wordOrd, a.windowOrd);
                if (looked && looked.length === dim) vec = looked;
              } catch { /* ignore */ }
            }
          }
        }
      }
      if (vec) anchorVectors.push(vec);
      anchorRecords.push({
        id: String(a.key || a.ptr || `anchor-${i}`),
        key: String(a.key || a.ptr || `anchor-${i}`),
        ptr: a.ptr || null,
        echoSourceId: scope || null,
        text: String(a.text || a.snippet || ''),
        vector: vec,
      });
    }

    // 2. Compute orthogonal residual query via Modified Gram-Schmidt
    const residualState = computeOrthogonalResidualQuery(qVec, anchorVectors, residualOpts);

    // 3. Gather novel same-source candidates using residual vector (or FTS fallback when degenerate)
    const existingWordKeys = new Set();
    const existingKeys = new Set();
    const existingPtrs = new Set();
    for (const c of rankedCandidates) {
      if (c?.key) existingKeys.add(String(c.key));
      if (c?.ptr) existingPtrs.add(String(c.ptr));
      if (c?.echoSourceId && Number.isInteger(c.wordOrd)) {
        existingWordKeys.add(`${String(c.echoSourceId).trim()}\u0000${c.wordOrd}`);
      }
    }

    const novelRawHits = [];
    let scannedCount = 0;
    const seenNovelWords = new Set();

    // Path A: non-degenerate orthogonal residual vector scan strictly within same non-empty anchor sources
    if (!residualState.degenerate && residualState.residualVec && modelKey && anchorScopes.size > 0) {
      const residualQueryF32 = Float32Array.from(residualState.residualVec);
      for (const srcId of anchorScopes) {
        try {
          const res = await searchWindowVectorsAsync(db, residualQueryF32, {
            modelKey,
            echoSourceId: srcId,
            limit: scanLimit,
            includeNonDialogue: opts.includeNonDialogue === true || opts.includeInjected === true,
            useIsotropy: false,
            vectorDb: opts.vectorDb || null,
            preferMetaOnly: opts.preferMetaOnly === true,
            kernelEndpoint: opts.ternaryEndpoint || opts.kernelEndpoint || null,
            disableTernary: opts.disableTernary === true,
          });
          scannedCount += Number(res?.scanned) || 0;
          const rows = Array.isArray(res?.results) ? res.results : [];
          for (const hit of rows) {
            const sid = String(hit.echoSourceId || srcId).trim();
            const ord = hit.wordOrd !== undefined && hit.wordOrd !== null ? Number(hit.wordOrd) : null;
            if (!sid || !anchorScopes.has(sid) || !Number.isInteger(ord) || ord < 0) continue;
            const wk = `${sid}\u0000${ord}`;
            if (existingWordKeys.has(wk) || seenNovelWords.has(wk)) continue;
            seenNovelWords.add(wk);
            novelRawHits.push({
              echoSourceId: sid,
              wordOrd: ord,
              windowOrd: hit.windowOrd !== undefined && hit.windowOrd !== null ? Number(hit.windowOrd) : null,
              charStart: hit.charStart !== undefined && hit.charStart !== null ? Number(hit.charStart) : null,
              charEnd: hit.charEnd !== undefined && hit.charEnd !== null ? Number(hit.charEnd) : null,
              ptr: hit.ptr || null,
              namespace: hit.namespace || null,
              session: hit.session || null,
              seq: hit.seq,
              t: hit.t || null,
              role: hit.role || null,
              text: hit.text || hit.snippet || '',
            });
          }
        } catch (err) {
          if (isEchoReadLocked(err)) throw err;
        }
      }
    }

    // Path B: degenerate fallback or lexical bridge supplement strictly within same non-empty anchor sources
    if ((residualState.degenerate || novelRawHits.length === 0) && anchorScopes.size > 0 && tableExists(db, 'echo_words_fts', true)) {
      const anchorTexts = anchorRecords.map((a) => a.text);
      const uncoveredTerms = extractUncoveredQueryTerms(query, anchorTexts);
      const bridgeQueryTokens = new Set(uncoveredTerms);
      for (const a of anchorRecords) {
        for (const s of extractExactSymbolsFromText(a.text)) bridgeQueryTokens.add(s);
        for (const r of extractRareTermsFromText(a.text)) {
          if (bridgeQueryTokens.size < 16) bridgeQueryTokens.add(r);
        }
      }
      const clauses = [];
      for (const tok of bridgeQueryTokens) {
        if (clauses.length >= 12) break;
        const built = buildSearchText(tok);
        if (built.tokens.length === 1) {
          clauses.push(quoteFtsToken(built.tokens[0].t));
        } else if (built.tokens.length >= 2 && built.tokens.length <= 4) {
          clauses.push('(' + built.tokens.map((x) => quoteFtsToken(x.t)).join(' AND ') + ')');
        }
      }
      if (clauses.length > 0) {
        const ftsExpr = clauses.join(' OR ');
        for (const srcId of anchorScopes) {
          try {
            const ftsRows = db.prepare(
              'SELECT echo_source_id, word_ord, session, seq, raw_text FROM echo_words_fts '
              + 'WHERE echo_words_fts MATCH ? AND echo_source_id = ? LIMIT ?',
            ).all(ftsExpr, srcId, scanLimit);
            scannedCount += ftsRows.length;
            for (const row of ftsRows) {
              const sid = String(row.echo_source_id || srcId).trim();
              const ord = Number(row.word_ord);
              if (!sid || !anchorScopes.has(sid) || !Number.isInteger(ord) || ord < 0) continue;
              const wk = `${sid}\u0000${ord}`;
              if (existingWordKeys.has(wk) || seenNovelWords.has(wk)) continue;
              seenNovelWords.add(wk);
              novelRawHits.push({
                echoSourceId: sid,
                wordOrd: ord,
                windowOrd: null,
                charStart: null,
                charEnd: null,
                ptr: null,
                namespace: null,
                session: row.session || null,
                seq: row.seq,
                t: null,
                role: null,
                text: String(row.raw_text || ''),
              });
            }
          } catch (err) {
            if (isEchoReadLocked(err)) throw err;
          }
        }
      }
    }

    // Hydrate novel same-source candidates and load their exact vectors
    const novelCandVecMap = (modelKey && dim > 0 && novelRawHits.length > 0)
      ? loadExactWindowVectors(db, extVecDb, modelKey, dim, novelRawHits)
      : new Map();
    const sourceNsById = new Map();
    if (novelRawHits.length > 0 && tableExists(db, 'echo_index_sources', true)) {
      try {
        for (const s of db.prepare('SELECT echo_source_id, namespace FROM echo_index_sources').all()) {
          sourceNsById.set(String(s.echo_source_id), String(s.namespace || 'log'));
        }
      } catch (err) {
        if (isEchoReadLocked(err)) throw err;
      }
    }
    const wordMetaByKey = new Map();
    if (novelRawHits.length > 0 && tableExists(db, 'echo_words', true)) {
      const audCols = optionalAudienceCols(db, 'echo_words', 'w');
      const bySource = new Map();
      for (const h of novelRawHits) {
        if (!bySource.has(h.echoSourceId)) bySource.set(h.echoSourceId, new Set());
        bySource.get(h.echoSourceId).add(h.wordOrd);
      }
      for (const [sid, ordSet] of bySource) {
        const ords = Array.from(ordSet);
        const ph = ords.map(() => '?').join(',');
        try {
          const rows = db.prepare(
            'SELECT w.echo_source_id, w.word_ord, w.session, w.ws, w.seq, w.t, w.role, w.kind, w.text' + audCols
            + ' FROM echo_words w WHERE w.echo_source_id = ? AND w.word_ord IN (' + ph + ')',
          ).all(sid, ...ords);
          for (const r of rows) {
            wordMetaByKey.set(`${sid}\u0000${Number(r.word_ord)}`, r);
          }
        } catch (err) {
          if (isEchoReadLocked(err)) throw err;
        }
      }
    }

    const qUnit = qVec ? l2NormalizeCopy(qVec) : null;
    const hydratedNovel = [];
    for (const h of novelRawHits) {
      const hydrated = wordMetaByKey.get(`${h.echoSourceId}\u0000${h.wordOrd}`) || null;
      if (hydrated && viewerCtx.hasExplicitViewer && !allowed(inferAudienceFromStorageRow(hydrated), viewerCtx.viewer)) {
        continue;
      }
      const fullText = hydrated ? String(hydrated.text || '') : String(h.text || '');
      let windowText = fullText;
      if (
        fullText
        && h.charStart !== null
        && h.charEnd !== null
        && h.charStart >= 0
        && h.charEnd > h.charStart
        && h.charEnd <= fullText.length
      ) {
        windowText = fullText.slice(h.charStart, h.charEnd);
      }
      const safeFullText = viewerCtx.nonOwner ? redactForViewer(fullText, viewerCtx.viewer) : fullText;
      const safeWindowText = viewerCtx.nonOwner ? redactForViewer(windowText, viewerCtx.viewer) : windowText;
      const realNs = sourceNsById.get(String(h.echoSourceId))
        || (h.namespace ? String(h.namespace) : null)
        || (h.ptr && String(h.ptr).includes(':') ? String(h.ptr).split(':', 1)[0] : 'log');
      const ptr = h.ptr || (hydrated ? makePtr(realNs, hydrated.session, Number(hydrated.seq)) : null);
      if (ptr && existingPtrs.has(ptr)) continue;
      if (!shouldKeepByHygiene(ptr, fullText || windowText, hygieneCtx)) continue;
      if (checkNegativeConditionForCandidate(ptr || '', null, fullText || windowText, query, conditionCtx)) continue;
      if (opts.bitemporalCut && hydrated && typeof echoTemporal.visibleAt === 'function' && !echoTemporal.visibleAt(hydrated, opts.bitemporalCut)) {
        continue;
      }

      const winKey = `${h.echoSourceId}\u0000${h.wordOrd}\u0000${Number.isInteger(h.windowOrd) && h.windowOrd >= 0 ? h.windowOrd : '*'}`;
      const candVec = novelCandVecMap.get(winKey) || null;
      const rawQueryCos = (qUnit && candVec && qUnit.length === candVec.length)
        ? dotProductF32(qUnit, candVec)
        : null;
      const key = `w:${h.echoSourceId}:${h.wordOrd}`;
      if (existingKeys.has(key)) continue;

      hydratedNovel.push({
        key,
        kind: 'echo_word',
        surface: 'residual_2hop',
        ptr,
        echoSourceId: h.echoSourceId,
        namespace: realNs,
        wordOrd: h.wordOrd,
        windowOrd: h.windowOrd,
        charStart: h.charStart,
        charEnd: h.charEnd,
        hitWindowText: safeWindowText,
        session: hydrated ? hydrated.session : (h.session || null),
        seq: hydrated ? Number(hydrated.seq) : (h.seq !== undefined ? Number(h.seq) : null),
        t: hydrated ? hydrated.t : (h.t || null),
        role: hydrated ? (hydrated.role || null) : (h.role || null),
        text: safeFullText,
        snippet: safeWindowText.length > 280 ? safeWindowText.slice(0, 280) + '…' : safeWindowText,
        authority: 'echo_residual_2hop',
        superseded: false,
        supersededBy: null,
        validUntil: null,
        vectorScore: Number.isFinite(rawQueryCos) ? Number(rawQueryCos.toFixed(6)) : null,
        rawScore: Number.isFinite(rawQueryCos) ? Number(rawQueryCos.toFixed(6)) : null,
        rerankScore: null,
        overlap: evaluateTextOverlap(safeFullText || safeWindowText, intent, units),
        channels: ['residual_second_hop'],
        ranks: { fts: null, vector: null, ledger: null, bridge: null, hopfield: null },
        retrievalRole: 'residual_bridge',
        ...(candVec ? { vector: candVec } : {}),
        _isNovelResidual: true,
      });
    }

    // 4. Score both existing pool and hydrated novel candidates via pure scoreResidualSecondHop
    const existingPoolForScore = rankedCandidates.slice(0, 48).map((c, idx) => {
      const scope = String(c.echoSourceId || '').trim();
      let vec = c.vector || c.projectedVector || null;
      if (!vec && dim > 0 && scope && Number.isInteger(c.wordOrd)) {
        const wKey = `${scope}\u0000${c.wordOrd}\u0000${Number.isInteger(c.windowOrd) && c.windowOrd >= 0 ? c.windowOrd : '*'}`;
        vec = anchorVecMap.get(wKey) || null;
      }
      return {
        id: String(c.key || c.ptr || `cand-${idx}`),
        key: String(c.key || c.ptr || `cand-${idx}`),
        ptr: c.ptr || null,
        echoSourceId: scope || null,
        text: String(c.text || c.snippet || ''),
        vector: vec,
        _isNovelResidual: false,
      };
    });

    const combinedPool = [
      ...existingPoolForScore,
      ...hydratedNovel.map((c) => ({
        id: c.key,
        key: c.key,
        ptr: c.ptr,
        echoSourceId: c.echoSourceId,
        text: c.text,
        vector: c.vector || null,
        _isNovelResidual: true,
      })),
    ];

    const scoreOut = scoreResidualSecondHop(combinedPool, residualState, anchorRecords, {
      queryText: query,
      requireSameNonEmptyScope: true,
      ...residualOpts,
    });

    for (const rec of scoreOut.items) {
      residualScoreByKey.set(rec.id, rec);
    }

    const maxExistingScore = rankedCandidates.reduce((m, c) => Math.max(m, Number(c?.score) || 0), 0);
    const baseBridgeScale = maxExistingScore > 0 ? maxExistingScore : (1 / (RRF_K + 1));

    const scoredNovel = [];
    for (const cand of hydratedNovel) {
      const rec = residualScoreByKey.get(cand.key);
      if (!rec || !rec.sameScope || !(rec.score > minBridgeScore)) continue;
      const normS2 = Math.max(0.05, Math.min(0.95, rec.score));
      const bridgeScore = Number((baseBridgeScale * (0.45 + 0.45 * normS2)).toFixed(6));
      scoredNovel.push({
        ...cand,
        rrfScore: bridgeScore,
        score: bridgeScore,
        evidenceScore: bridgeScore,
        rankScore: bridgeScore,
        residualSecondHopScore: Number(rec.score.toFixed(6)),
        residualCosine: Number(rec.residualCosine.toFixed(6)),
        residualERare: Number(rec.eRare.toFixed(6)),
        residualSExact: Number(rec.sExact.toFixed(6)),
        _residualSort: rec.score,
      });
    }
    scoredNovel.sort((a, b) => (b._residualSort - a._residualSort) || String(a.key).localeCompare(String(b.key)));
    const bridgedItems = scoredNovel.slice(0, maxBridged).map(({ _residualSort, _isNovelResidual, ...rest }) => rest);
    for (const bi of bridgedItems) {
      if (bi.vector && bi.key) candidateVectorsByKey.set(String(bi.key), bi.vector);
    }

    // 5. Compute same-source entity closure for queryConditioning and anchor -> residual bridge edges
    const anchorMeta = anchorRecords.map((a) => ({
      key: a.key,
      ptr: a.ptr,
      scope: String(a.echoSourceId || '').trim().toLowerCase(),
      rare: extractRareTermsFromText(a.text),
      exact: extractExactSymbolsFromText(a.text),
    }));

    const computePairClosure = (metaA, metaB) => {
      if (!metaA.scope || !metaB.scope || metaA.scope !== metaB.scope) return 0;
      let sharedRare = 0;
      const minRare = Math.min(metaA.rare.size, metaB.rare.size);
      if (minRare > 0) {
        for (const t of metaA.rare) if (metaB.rare.has(t)) sharedRare += 1;
      }
      let sharedExact = 0;
      const minExact = Math.min(metaA.exact.size, metaB.exact.size);
      if (minExact > 0) {
        for (const s of metaA.exact) if (metaB.exact.has(s)) sharedExact += 1;
      }
      const rareRatio = minRare > 0 ? sharedRare / minRare : 0;
      const exactRatio = minExact > 0 ? sharedExact / minExact : 0;
      return Math.max(0, Math.min(1, 0.6 * rareRatio + 0.4 * exactRatio));
    };

    const anchorKeySet = new Set(anchorMeta.map((a) => a.key));
    const existingTailTargets = rankedCandidates
      .slice(anchorLimit, 48)
      .filter((c) => {
        const k = String(c?.key || c?.ptr || '');
        if (!k || anchorKeySet.has(k)) return false;
        const rec = residualScoreByKey.get(k);
        return Boolean(rec && rec.sameScope && rec.score > minBridgeScore);
      })
      .map((b) => ({
        key: String(b.key || b.ptr || ''),
        ptr: b.ptr || null,
        scope: String(b.echoSourceId || '').trim().toLowerCase(),
        rare: extractRareTermsFromText(b.text || b.snippet || ''),
        exact: extractExactSymbolsFromText(b.text || b.snippet || ''),
      }));

    const allClosureNodes = [
      ...anchorMeta,
      ...bridgedItems.map((b) => ({
        key: String(b.key || b.ptr || ''),
        ptr: b.ptr || null,
        scope: String(b.echoSourceId || '').trim().toLowerCase(),
        rare: extractRareTermsFromText(b.text || b.snippet || ''),
        exact: extractExactSymbolsFromText(b.text || b.snippet || ''),
      })),
      ...existingTailTargets,
    ];

    for (let i = 0; i < anchorMeta.length; i += 1) {
      const a = anchorMeta[i];
      if (!a.scope) continue;
      for (let j = anchorMeta.length; j < allClosureNodes.length; j += 1) {
        const b = allClosureNodes[j];
        if (!b.scope || a.scope !== b.scope || a.key === b.key) continue;
        const closure = computePairClosure(a, b);
        const resRec = residualScoreByKey.get(b.key);
        const s2 = resRec ? resRec.score : 0;
        if (closure > 0 || s2 > minBridgeScore) {
          entityClosureByPair.set(`${a.key}\u0000${b.key}`, closure);
          bridgeEdges.push({
            fromKey: a.key,
            fromPtr: a.ptr,
            toKey: b.key,
            toPtr: b.ptr,
            directed: true,
            echoSourceId: b.scope,
            weight: Number(Math.max(0.55, Math.min(0.95, 0.55 + 0.40 * Math.max(closure, Math.max(0, s2)))).toFixed(6)),
            entityClosure: closure,
            relationMatch: Math.max(0, Math.min(1, s2)),
          });
        }
      }
    }

    return {
      bridgedItems,
      residualScoreByKey,
      entityClosureByPair,
      bridgeEdges,
      candidateVectorsByKey,
      diagnostics: {
        enabled: true,
        basisRank: residualState.basisRank,
        residualNorm: Number(residualState.residualNorm.toFixed(6)),
        coveredEnergyRatio: Number(residualState.coveredEnergyRatio.toFixed(6)),
        degenerate: Boolean(residualState.degenerate),
        fallbackMode: residualState.fallbackMode ?? null,
        anchorCount: anchorRecords.length,
        anchorVectorCount: anchorVectors.length,
        scannedCount,
        bridgedCount: bridgedItems.length,
        blockedCrossScopeCount: scoreOut.blockedCrossScopeCount,
        sameScopeScoredCount: scoreOut.sameScopeScoredCount,
      },
    };
  } catch (err) {
    if (isEchoReadLocked(err)) throw err;
    return {
      bridgedItems: [],
      residualScoreByKey,
      entityClosureByPair,
      bridgeEdges,
      candidateVectorsByKey: new Map(),
      diagnostics: {
        enabled: true,
        basisRank: 0,
        residualNorm: 0,
        coveredEnergyRatio: 0,
        degenerate: true,
        fallbackMode: 'error_fallback',
        anchorCount: 0,
        anchorVectorCount: 0,
        scannedCount: 0,
        bridgedCount: 0,
        blockedCrossScopeCount: 0,
        sameScopeScoredCount: 0,
        error: String(err?.code || err?.message || 'residual_hop_failed'),
      },
    };
  } finally {
    if (ownedExtStore) {
      try { ownedExtStore.close(); } catch { /* ignore */ }
    }
  }
}

// ── 路 3：《墨》结构化账本检索 + 双时态废止链压制 + 条件级负路由 ──────────────

// Internal cross-module exports for sibling echo-hybrid modules
export { runResidualSecondHopStage, searchHopfieldTwoHopChannel, searchVectorChannel };
