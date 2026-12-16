/**
 * ECHO v4.3 Orthogonal Residual Two-Hop Retrieval, Evidence Calibration & Submodular Coverage.
 *
 * Purity contract (strictly enforced):
 *   - Zero database access
 *   - Zero process.env reads
 *   - Zero wall-clock calls (no Date.now / performance.now)
 *   - Never mutates any caller-supplied object, array, Map, or TypedArray
 *
 * Implements Blueprint §1 & §2.1:
 *   1. computeOrthogonalResidualQuery(queryVec, anchorVecs, opts)
 *      Modified Gram-Schmidt (with reorthogonalization & basisNormFloor) -> Q_A,
 *      residual r = q - Q_A Q_A^T q, degenerate fallback guard (zero NaN).
 *   2. scoreResidualSecondHop(candidates, residualState, anchors, opts)
 *      s_2(j) = s_perp(j) + lambda_e * E_rare(A_1, j) + lambda_s * S_exact(A_1, j)
 *      Strictly enforces non-empty sameScope isolation for E_rare and S_exact.
 *   3. calibrateEvidenceFeatures(features, profile)
 *      Maps 6-D bounded evidence vector x_i(q) = [l_i, s_i, g_i, r_i, t_i, p_i] to
 *      bounded log-odds (nats) + sigmoid prob, explicitly marking
 *      scale: 'calibrated_nats' ONLY when a valid frozen calibration profile is supplied,
 *      otherwise scale: 'heuristic'.
 *   4. computeSubmodularCoverageGain(candidateAspects, selectedCoverage, aspectWeights)
 *      Monotone submodular coverage F_cov(S | q) = sum_a w_a * (1 - prod_{i in S}(1 - w_{ia}))
 *      and marginal gain Delta_i(S).
 */

export const DEFAULT_BASIS_NORM_FLOOR = 1e-6;
export const DEFAULT_RESIDUAL_EPSILON = 1e-4;
export const DEFAULT_LAMBDA_E = 0.35;
export const DEFAULT_LAMBDA_S = 0.45;
export const DEFAULT_LAMBDA_FALLBACK = 0.50;
export const DEFAULT_MAX_ABS_LOG_ODDS = 8.0;

export const EVIDENCE_FEATURE_NAMES = Object.freeze([
  'lexical',
  'semantic',
  'graph',
  'residual',
  'temporal',
  'provenance',
]);

// Bounded monotone heuristic default weights (NEVER labeled calibrated_nats).
const DEFAULT_HEURISTIC_WEIGHTS = Object.freeze([1.35, 1.45, 0.85, 0.95, 0.65, 0.55]);
const DEFAULT_HEURISTIC_BIAS = -1.65;

const EN_STOP_WORDS = new Set([
  'the', 'a', 'an', 'is', 'are', 'was', 'were', 'be', 'been', 'being',
  'to', 'of', 'in', 'on', 'at', 'for', 'with', 'by', 'from', 'about',
  'as', 'into', 'how', 'what', 'which', 'who', 'when', 'where', 'why',
  'this', 'that', 'these', 'those', 'it', 'its', 'and', 'or', 'if', 'then',
  'not', 'no', 'yes', 'do', 'does', 'did', 'can', 'could', 'will', 'would',
  'should', 'may', 'might', 'has', 'have', 'had', 'all', 'any', 'both',
]);

const ZH_STOP_RE = /(?:现在|目前|当前|最新|之前|以前|曾经|原来|请问|帮我|查一下|查下|找一下|找下|看看|告诉我|什么|怎么|如何|为什么|哪儿|哪里|哪个|哪些|是否|能不能|可以|一下|已经|就是|还是|或者|以及|因为|所以|如果|但是|而且|并且|关于|针对|[的了吗呢吧啊哦嘛呀么与和及在时后前中内里上下是为把被将对给用按从到由让使之其该此每各])+/g;

// Exact symbol patterns: code identifiers, versions, error codes, pointers, flags, paths, citations
const EXACT_SYMBOL_PATTERNS = Object.freeze([
  /(?:log|v4log|idx|墨):[^\s,，。；;!?！？()（）]+/g,
  /\/api\/[A-Za-z0-9/_-]+/g,
  /\b[A-Za-z0-9._-]+\.(?:mjs|cjs|js|ts|tsx|jsx|json|sqlite|sql|md|rs|py|toml|yaml|yml|html|css|sh|ps1)\b/gi,
  /\bv\d+(?:\.\d+){1,3}(?:-[A-Za-z0-9._-]+)?\b/gi,
  /\b[A-Z][A-Z0-9]{1,}(?:_[A-Z0-9]+)+\b/g,
  /\b[a-z][a-z0-9]*(?:_[a-z0-9]+)+\b/g,
  /\b(?:[a-z]+[A-Z][A-Za-z0-9]*|[A-Z][a-z]+[A-Z][A-Za-z0-9]*)\b/g,
  /\b[A-Za-z][A-Za-z0-9]*(?:-[A-Za-z0-9]+){2,}\b/g,
  /\b0x[0-9a-fA-F]{2,}\b/g,
  /--[a-zA-Z][a-zA-Z0-9-]{1,}\b/g,
  /\[[A-Za-z0-9_.:-]{2,24}\]/g,
]);

function clamp(v, low, high) {
  return Math.max(low, Math.min(high, v));
}

function stableSigmoid(x) {
  const z = clamp(x, -40, 40);
  if (z >= 0) return 1 / (1 + Math.exp(-z));
  const ez = Math.exp(z);
  return ez / (1 + ez);
}

function normalizeScope(raw) {
  if (raw === undefined || raw === null) return '';
  return String(raw).trim().toLowerCase();
}

function toFiniteFloat64(vec) {
  if (!vec || !Number.isSafeInteger(vec.length) || vec.length === 0) return null;
  const out = new Float64Array(vec.length);
  for (let i = 0; i < vec.length; i += 1) {
    const x = Number(vec[i]);
    if (!Number.isFinite(x)) return null;
    out[i] = x;
  }
  return out;
}

function normL2(vec) {
  let sum = 0;
  for (let i = 0; i < vec.length; i += 1) {
    sum += vec[i] * vec[i];
  }
  return Math.sqrt(sum);
}

function dotRaw(a, b) {
  let sum = 0;
  for (let i = 0; i < a.length; i += 1) {
    sum += a[i] * b[i];
  }
  return sum;
}

function unitVector(vec, floor = 1e-12) {
  const f = toFiniteFloat64(vec);
  if (!f) return null;
  const n = normL2(f);
  if (!Number.isFinite(n) || !(n > floor)) return null;
  const inv = 1 / n;
  for (let i = 0; i < f.length; i += 1) f[i] *= inv;
  return f;
}

/**
 * Pure helper: extract canonical exact symbols from text and/or explicit symbol list.
 */
export function extractExactSymbolsFromText(text = '', explicitSymbols = null) {
  const raw = String(text || '');
  const set = new Set();

  if (Array.isArray(explicitSymbols) || explicitSymbols instanceof Set) {
    for (const sym of explicitSymbols) {
      const s = String(sym || '').trim().toLowerCase();
      if (s.length >= 2) set.add(s);
    }
  }

  for (const re of EXACT_SYMBOL_PATTERNS) {
    re.lastIndex = 0;
    let m;
    while ((m = re.exec(raw)) !== null) {
      const hit = String(m[0] || '').trim().toLowerCase();
      if (hit.length >= 2) set.add(hit);
    }
  }

  return set;
}

/**
 * Pure helper: extract candidate rare/entity terms from text and/or explicit term list.
 */
export function extractRareTermsFromText(text = '', explicitTerms = null) {
  const raw = String(text || '');
  const set = new Set();

  if (Array.isArray(explicitTerms) || explicitTerms instanceof Set) {
    for (const t of explicitTerms) {
      const s = String(t || '').trim().toLowerCase();
      if (s.length >= 2) set.add(s);
    }
  }

  // Quoted / bracketed entities (e.g. "Project Aurora", 《...》, 「...」)
  for (const m of raw.matchAll(/[“"「『《]([^”"」』》\n]{2,28})[”"」』》]/g)) {
    const hit = String(m[1] || '').trim().toLowerCase();
    if (hit.length >= 2) set.add(hit);
  }

  // ASCII content words & technical identifiers
  for (const m of raw.matchAll(/[A-Za-z][A-Za-z0-9_.-]{1,}/g)) {
    const tok = String(m[0] || '').replace(/^[.-]+|[.-]+$/g, '').toLowerCase();
    if (tok.length >= 3 && !EN_STOP_WORDS.has(tok)) {
      set.add(tok);
    }
  }

  // CJK segments + overlapping bigrams (filtering high-frequency function words)
  const zhCleaned = raw
    .replace(/[A-Za-z0-9_./:@#\-]+/g, ' ')
    .replace(/[^\p{L}\p{N}\s]+/gu, ' ')
    .replace(ZH_STOP_RE, ' ');
  for (const seg of zhCleaned.split(/\s+/)) {
    const s = seg.trim();
    if (!s) continue;
    const chars = Array.from(s);
    if (chars.length >= 2 && chars.length <= 12) {
      set.add(s.toLowerCase());
    }
    if (chars.length >= 3) {
      for (let i = 0; i + 1 < chars.length; i += 1) {
        set.add((chars[i] + chars[i + 1]).toLowerCase());
      }
    }
  }

  return set;
}

/**
 * Compute query terms not yet covered by first-hop anchors (for degenerate residual fallback).
 */
export function extractUncoveredQueryTerms(queryText = '', anchorTexts = []) {
  const qTerms = extractRareTermsFromText(queryText);
  const qSyms = extractExactSymbolsFromText(queryText);
  const covered = new Set();
  for (const at of (Array.isArray(anchorTexts) ? anchorTexts : [])) {
    for (const t of extractRareTermsFromText(at)) covered.add(t);
    for (const s of extractExactSymbolsFromText(at)) covered.add(s);
  }
  const uncovered = new Set();
  for (const s of qSyms) {
    if (!covered.has(s)) uncovered.add(s);
  }
  for (const t of qTerms) {
    if (!covered.has(t)) uncovered.add(t);
  }
  return Array.from(uncovered);
}

/**
 * 2.1 Orthogonal Residual Second-Hop Query Projection (Blueprint §2.1):
 *
 *   Q_A = orthonormal basis of first-hop anchor vectors A_1 via Modified Gram-Schmidt
 *         with reorthogonalization and basisNormFloor (default 1e-6).
 *   r   = q - Q_A Q_A^T q
 *   If ||r||_2 <= epsilon (default 1e-4):
 *     returns { degenerate: true, residualNorm, residualVec: null, basisRank, ... } (zero NaN!)
 *   Else:
 *     returns normalized residualVec = r / ||r||_2, residualNorm, basisRank, coveredEnergyRatio.
 */
export function computeOrthogonalResidualQuery(queryVec, anchorVecs = [], opts = {}) {
  const basisNormFloor = Number.isFinite(Number(opts.basisNormFloor)) && Number(opts.basisNormFloor) > 0
    ? Number(opts.basisNormFloor)
    : DEFAULT_BASIS_NORM_FLOOR;
  const epsilon = Number.isFinite(Number(opts.epsilon ?? opts.residualNormFloor)) && Number(opts.epsilon ?? opts.residualNormFloor) >= 0
    ? Number(opts.epsilon ?? opts.residualNormFloor)
    : DEFAULT_RESIDUAL_EPSILON;
  const maxAnchors = Number.isInteger(opts.maxAnchors) && opts.maxAnchors > 0
    ? opts.maxAnchors
    : (Array.isArray(anchorVecs) ? anchorVecs.length : 0);

  const qUnit = unitVector(queryVec, basisNormFloor);
  if (!qUnit) {
    return {
      degenerate: true,
      reason: 'invalid_query_vector',
      residualNorm: 0,
      residualVec: null,
      basisRank: 0,
      coveredEnergyRatio: 0,
      dimension: 0,
      fallbackMode: 'uncovered_terms_and_exact_symbols',
      basis: [],
    };
  }

  const dim = qUnit.length;
  const basis = [];
  const rawAnchors = Array.isArray(anchorVecs) ? anchorVecs : [];

  // Reorthogonalized Modified Gram-Schmidt (MGS2) for high numerical stability
  let considered = 0;
  for (let idx = 0; idx < rawAnchors.length && considered < maxAnchors; idx += 1) {
    const raw = rawAnchors[idx];
    if (!raw || raw.length !== dim) continue;
    const aUnit = unitVector(raw, basisNormFloor);
    if (!aUnit) continue;
    considered += 1;

    const v = new Float64Array(aUnit);
    for (let pass = 0; pass < 2; pass += 1) {
      for (let k = 0; k < basis.length; k += 1) {
        const uk = basis[k];
        const proj = dotRaw(uk, v);
        for (let i = 0; i < dim; i += 1) {
          v[i] -= proj * uk[i];
        }
      }
    }

    const vNorm = normL2(v);
    if (Number.isFinite(vNorm) && vNorm > basisNormFloor) {
      const inv = 1 / vNorm;
      for (let i = 0; i < dim; i += 1) v[i] *= inv;
      basis.push(v);
      if (basis.length >= dim) break;
    }
  }

  // Project query onto orthogonal complement of span(Q_A) with two-pass MGS
  const r = new Float64Array(qUnit);
  for (let pass = 0; pass < 2; pass += 1) {
    for (let k = 0; k < basis.length; k += 1) {
      const uk = basis[k];
      const proj = dotRaw(uk, r);
      for (let i = 0; i < dim; i += 1) {
        r[i] -= proj * uk[i];
      }
    }
  }

  const residualNorm = normL2(r);
  const safeNorm = Number.isFinite(residualNorm) ? residualNorm : 0;
  const coveredEnergyRatio = clamp(1 - safeNorm * safeNorm, 0, 1);

  if (!(safeNorm > epsilon)) {
    return {
      degenerate: true,
      reason: 'query_covered_by_anchors',
      residualNorm: safeNorm,
      residualVec: null,
      basisRank: basis.length,
      coveredEnergyRatio,
      dimension: dim,
      fallbackMode: 'uncovered_terms_and_exact_symbols',
      basis,
    };
  }

  const invRes = 1 / safeNorm;
  const residualVec = new Float64Array(dim);
  for (let i = 0; i < dim; i += 1) {
    residualVec[i] = r[i] * invRes;
  }

  return {
    degenerate: false,
    reason: null,
    residualNorm: safeNorm,
    residualVec,
    basisRank: basis.length,
    coveredEnergyRatio,
    dimension: dim,
    fallbackMode: null,
    basis,
  };
}

/**
 * 2.1 Second-hop Residual Bridge Scorer (Blueprint §2.1):
 *
 *   s_2(j) = s_perp(j) + lambda_e * E_rare(A_1, j) + lambda_s * S_exact(A_1, j)
 *
 * Strict same-source isolation:
 *   When requireSameNonEmptyScope !== false (default true), E_rare and S_exact are
 *   computed ONLY between candidates and anchors sharing an identical NON-EMPTY
 *   normalized echoSourceId/sourceId. Cross-document/cross-source bleed is strictly 0.
 *
 * Degenerate residual fallback:
 *   When residualState.degenerate === true (or residualVec === null), s_perp(j) = 0
 *   and optional uncovered query terms (opts.uncoveredTerms or derived from opts.queryText)
 *   combine with same-scope E_rare and S_exact without ever producing NaN.
 */
export function scoreResidualSecondHop(candidates = [], residualState = null, anchors = [], opts = {}) {
  const candList = Array.isArray(candidates) ? candidates : [];
  const anchorList = Array.isArray(anchors) ? anchors : [];
  const lambdaE = Number.isFinite(Number(opts.lambdaE)) ? Number(opts.lambdaE) : DEFAULT_LAMBDA_E;
  const lambdaS = Number.isFinite(Number(opts.lambdaS)) ? Number(opts.lambdaS) : DEFAULT_LAMBDA_S;
  const lambdaFallback = Number.isFinite(Number(opts.lambdaFallback))
    ? Number(opts.lambdaFallback)
    : DEFAULT_LAMBDA_FALLBACK;
  const requireSameNonEmptyScope = opts.requireSameNonEmptyScope !== false && opts.sameScope !== false;
  const maxDfRatio = Number.isFinite(Number(opts.maxDfRatio)) && Number(opts.maxDfRatio) > 0
    ? Number(opts.maxDfRatio)
    : 0.65;
  const clampNegativePerp = opts.clampNegativePerp === true;

  const resVec = (residualState && !residualState.degenerate && residualState.residualVec)
    ? unitVector(residualState.residualVec, 1e-12)
    : null;
  const isDegenerate = !resVec;

  // Group anchors by normalized non-empty scope
  const anchorsByScope = new Map();
  const allAnchorRecords = [];
  for (let i = 0; i < anchorList.length; i += 1) {
    const a = anchorList[i] || {};
    const scope = normalizeScope(a.echoSourceId ?? a.sourceId);
    const text = String(a.text ?? a.snippet ?? '');
    const rareTerms = extractRareTermsFromText(text, a.rareTerms ?? a.entities);
    const exactSymbols = extractExactSymbolsFromText(text, a.exactSymbols ?? a.symbols);
    const rec = { index: i, scope, text, rareTerms, exactSymbols };
    allAnchorRecords.push(rec);
    if (scope) {
      let bucket = anchorsByScope.get(scope);
      if (!bucket) {
        bucket = { rareTerms: new Set(), exactSymbols: new Set(), count: 0, texts: [] };
        anchorsByScope.set(scope, bucket);
      }
      for (const t of rareTerms) bucket.rareTerms.add(t);
      for (const s of exactSymbols) bucket.exactSymbols.add(s);
      bucket.count += 1;
      bucket.texts.push(text);
    }
  }

  // Pre-extract candidate terms & symbols and build per-scope DF tables so cross-source documents
  // can NEVER pollute IDF rarity statistics inside an isolated source.
  const candMeta = new Array(candList.length);
  const globalDfMap = new Map();
  const dfByScope = new Map();
  const docCountByScope = new Map();
  const incScopeDf = (scopeKey, termSet) => {
    docCountByScope.set(scopeKey, (docCountByScope.get(scopeKey) || 0) + 1);
    let sMap = dfByScope.get(scopeKey);
    if (!sMap) {
      sMap = new Map();
      dfByScope.set(scopeKey, sMap);
    }
    for (const t of termSet) {
      sMap.set(t, (sMap.get(t) || 0) + 1);
    }
  };

  for (let j = 0; j < candList.length; j += 1) {
    const c = candList[j] || {};
    const scope = normalizeScope(c.echoSourceId ?? c.sourceId);
    const text = String(c.text ?? c.snippet ?? '');
    const rareTerms = extractRareTermsFromText(text, c.rareTerms ?? c.entities);
    const exactSymbols = extractExactSymbolsFromText(text, c.exactSymbols ?? c.symbols);
    for (const t of rareTerms) {
      globalDfMap.set(t, (globalDfMap.get(t) || 0) + 1);
    }
    if (scope) incScopeDf(scope, rareTerms);
    candMeta[j] = {
      id: String(c.id ?? c.key ?? c.ptr ?? `cand-${j}`),
      ptr: c.ptr ?? null,
      scope,
      text,
      rareTerms,
      exactSymbols,
      rawVec: c.projectedVector ?? c.vector ?? null,
    };
  }
  const globalCorpusN = Math.max(1, candList.length + anchorList.length);
  for (const a of allAnchorRecords) {
    for (const t of a.rareTerms) {
      globalDfMap.set(t, (globalDfMap.get(t) || 0) + 1);
    }
    if (a.scope) incScopeDf(a.scope, a.rareTerms);
  }

  const termIdf = (term, scopeKey) => {
    const useScoped = requireSameNonEmptyScope && scopeKey && dfByScope.has(scopeKey);
    const dfMapUse = useScoped ? dfByScope.get(scopeKey) : globalDfMap;
    const corpusN = useScoped ? Math.max(1, docCountByScope.get(scopeKey) || 1) : globalCorpusN;
    const df = dfMapUse.get(term) || 1;
    // When scope/corpus is small (< 5), do not discard terms purely on ratio
    if (corpusN >= 5 && (df / corpusN) > maxDfRatio) return 0;
    return Math.log((corpusN + 1) / (df + 1)) + 0.1;
  };

  // Explicit or derived uncovered query terms for degenerate fallback
  const explicitUncovered = Array.isArray(opts.uncoveredTerms)
    ? opts.uncoveredTerms.map((t) => String(t || '').trim().toLowerCase()).filter((t) => t.length >= 2)
    : null;

  const items = new Array(candList.length);
  const byIndex = new Array(candList.length);
  const byId = new Map();
  let blockedCrossScopeCount = 0;
  let sameScopeScoredCount = 0;

  for (let j = 0; j < candList.length; j += 1) {
    const meta = candMeta[j];

    // 1. Orthogonal residual projection cosine s_perp(j)
    let residualCosine = 0;
    let sPerp = 0;
    if (resVec && meta.rawVec && meta.rawVec.length === resVec.length) {
      const cUnit = unitVector(meta.rawVec, 1e-12);
      if (cUnit) {
        residualCosine = clamp(dotRaw(resVec, cUnit), -1, 1);
        sPerp = clampNegativePerp ? Math.max(0, residualCosine) : residualCosine;
      }
    }

    // 2. Same non-empty scope resolution for E_rare(A_1, j) and S_exact(A_1, j)
    let anchorRareSet = null;
    let anchorExactSet = null;
    let sameScopeAnchorCount = 0;
    let sameScope = false;

    if (requireSameNonEmptyScope) {
      if (meta.scope && anchorsByScope.has(meta.scope)) {
        const bucket = anchorsByScope.get(meta.scope);
        anchorRareSet = bucket.rareTerms;
        anchorExactSet = bucket.exactSymbols;
        sameScopeAnchorCount = bucket.count;
        sameScope = true;
        sameScopeScoredCount += 1;
      } else {
        blockedCrossScopeCount += 1;
      }
    } else if (allAnchorRecords.length > 0) {
      anchorRareSet = new Set();
      anchorExactSet = new Set();
      for (const a of allAnchorRecords) {
        for (const t of a.rareTerms) anchorRareSet.add(t);
        for (const s of a.exactSymbols) anchorExactSet.add(s);
      }
      sameScopeAnchorCount = allAnchorRecords.length;
      sameScope = true;
      sameScopeScoredCount += 1;
    }

    // 3. E_rare(A_1, j): IDF-weighted rare entity overlap (only within same non-empty scope)
    let eRare = 0;
    const matchedRareTerms = [];
    if (sameScope && anchorRareSet && anchorRareSet.size > 0 && meta.rareTerms.size > 0) {
      let idfTotal = 0;
      let idfMatched = 0;
      for (const t of anchorRareSet) {
        const w = termIdf(t, meta.scope);
        if (!(w > 0)) continue;
        idfTotal += w;
        if (meta.rareTerms.has(t)) {
          idfMatched += w;
          matchedRareTerms.push(t);
        }
      }
      if (idfTotal > 0) {
        eRare = clamp(idfMatched / idfTotal, 0, 1);
      }
    }

    // 4. S_exact(A_1, j): exact symbol overlap (only within same non-empty scope)
    let sExact = 0;
    const matchedExactSymbols = [];
    if (sameScope && anchorExactSet && anchorExactSet.size > 0 && meta.exactSymbols.size > 0) {
      let hits = 0;
      for (const sym of anchorExactSet) {
        if (meta.exactSymbols.has(sym)) {
          hits += 1;
          matchedExactSymbols.push(sym);
        }
      }
      sExact = clamp(hits / anchorExactSet.size, 0, 1);
    }

    // 5. Degenerate fallback on uncovered query terms (when residual norm <= epsilon)
    let uncoveredFallback = 0;
    if (isDegenerate) {
      const scopeBucket = meta.scope ? anchorsByScope.get(meta.scope) : null;
      const uncoveredList = explicitUncovered !== null
        ? explicitUncovered
        : (opts.queryText
          ? extractUncoveredQueryTerms(opts.queryText, scopeBucket ? scopeBucket.texts : [])
          : []);
      if (uncoveredList.length > 0 && (sameScope || !requireSameNonEmptyScope)) {
        const lowText = meta.text.toLowerCase();
        let hit = 0;
        for (const u of uncoveredList) {
          if (meta.rareTerms.has(u) || meta.exactSymbols.has(u) || lowText.includes(u)) {
            hit += 1;
          }
        }
        uncoveredFallback = clamp(hit / uncoveredList.length, 0, 1);
      }
    }

    const totalScore = sPerp
      + lambdaE * eRare
      + lambdaS * sExact
      + (isDegenerate ? lambdaFallback * uncoveredFallback : 0);

    const record = {
      index: j,
      id: meta.id,
      ptr: meta.ptr,
      echoSourceId: meta.scope || null,
      score: Number.isFinite(totalScore) ? totalScore : 0,
      sPerp: Number.isFinite(sPerp) ? sPerp : 0,
      residualCosine: Number.isFinite(residualCosine) ? residualCosine : 0,
      eRare,
      sExact,
      uncoveredFallback,
      sameScope,
      sameScopeAnchorCount,
      matchedRareTerms,
      matchedExactSymbols,
    };

    items[j] = record;
    byIndex[j] = record;
    byId.set(meta.id, record);
  }

  const ranked = items.slice().sort((a, b) => (b.score - a.score) || (a.index - b.index));

  return {
    items: ranked,
    byIndex,
    byId,
    degenerate: isDegenerate,
    usedFallback: isDegenerate,
    blockedCrossScopeCount,
    sameScopeScoredCount,
  };
}

function isFrozenCalibrationProfile(profile) {
  if (!profile || typeof profile !== 'object') return false;
  if (!Array.isArray(profile.weights) || profile.weights.length !== 6) return false;
  if (!profile.weights.every((w) => Number.isFinite(Number(w)))) return false;
  if (!Number.isFinite(Number(profile.bias))) return false;
  if (profile.temperature !== undefined && (!Number.isFinite(Number(profile.temperature)) || Number(profile.temperature) <= 0)) {
    return false;
  }
  const hasFrozenFlag = profile.frozen === true
    || profile.calibrated === true
    || (typeof profile.calibratorHash === 'string' && profile.calibratorHash.trim().length > 0);
  return hasFrozenFlag;
}

function normalizeEvidenceFeatureVector(features) {
  if (Array.isArray(features) || ArrayBuffer.isView(features)) {
    const out = new Array(6);
    for (let i = 0; i < 6; i += 1) {
      const raw = i < features.length ? Number(features[i]) : 0;
      out[i] = Number.isFinite(raw) ? clamp(raw, -1, 1) : 0;
    }
    return out;
  }
  if (features && typeof features === 'object') {
    const pick = (...vals) => {
      for (const v of vals) {
        if (v !== undefined && v !== null) {
          const n = Number(v);
          if (Number.isFinite(n)) return clamp(n, -1, 1);
        }
      }
      return 0;
    };
    return [
      pick(features.lexical, features.l, features.ell, features[0]),
      pick(features.semantic, features.s, features[1]),
      pick(features.graph, features.g, features[2]),
      pick(features.residual, features.r, features[3]),
      pick(features.temporal, features.t, features[4]),
      pick(features.provenance, features.p, features[5]),
    ];
  }
  return [0, 0, 0, 0, 0, 0];
}

/**
 * 1. Unified Evidence Feature Calibrator (Blueprint §1):
 *
 * Maps 6-D bounded evidence vector x_i(q) = [l_i, s_i, g_i, r_i, t_i, p_i] into
 * bounded log-odds (nats) b_i(q) and sigmoid probability prob = sigmoid(b_i(q)).
 *
 * Honesty contract:
 *   - scale === 'calibrated_nats' ONLY when a valid frozen calibration profile is supplied.
 *   - scale === 'heuristic' whenever no frozen calibration profile is supplied (never
 *     masquerades uncalibrated heuristic scores as calibrated probabilities).
 */
export function calibrateEvidenceFeatures(features, profile = null) {
  const vec = normalizeEvidenceFeatureVector(features);
  const validCalibrated = isFrozenCalibrationProfile(profile);

  const weights = validCalibrated
    ? profile.weights.map(Number)
    : DEFAULT_HEURISTIC_WEIGHTS;
  const bias = validCalibrated
    ? Number(profile.bias)
    : DEFAULT_HEURISTIC_BIAS;
  const temperature = validCalibrated && profile.temperature !== undefined
    ? Number(profile.temperature)
    : 1.0;
  const maxAbsLogOdds = validCalibrated && Number.isFinite(Number(profile.maxAbsLogOdds)) && Number(profile.maxAbsLogOdds) > 0
    ? Number(profile.maxAbsLogOdds)
    : DEFAULT_MAX_ABS_LOG_ODDS;

  let z = bias;
  for (let i = 0; i < 6; i += 1) {
    z += weights[i] * vec[i];
  }
  const scaled = z / temperature;
  const logOddsNats = Number.isFinite(scaled) ? clamp(scaled, -maxAbsLogOdds, maxAbsLogOdds) : 0;
  const prob = stableSigmoid(logOddsNats);

  return {
    features: vec,
    featureNames: EVIDENCE_FEATURE_NAMES,
    logOddsNats,
    prob,
    scale: validCalibrated ? 'calibrated_nats' : 'heuristic',
    calibrated: validCalibrated,
    bounded: true,
    profileVersion: validCalibrated ? (profile.version ?? null) : null,
    calibratorHash: validCalibrated ? (profile.calibratorHash ?? null) : null,
  };
}

function readAspectMap(input) {
  const out = new Map();
  if (!input) return out;
  if (input instanceof Map) {
    for (const [k, v] of input.entries()) {
      const n = Number(v);
      if (Number.isFinite(n)) out.set(String(k), n);
    }
    return out;
  }
  if (Array.isArray(input) || ArrayBuffer.isView(input)) {
    for (let i = 0; i < input.length; i += 1) {
      const n = Number(input[i]);
      if (Number.isFinite(n)) out.set(String(i), n);
    }
    return out;
  }
  if (typeof input === 'object') {
    for (const [k, v] of Object.entries(input)) {
      const n = Number(v);
      if (Number.isFinite(n)) out.set(String(k), n);
    }
  }
  return out;
}

/**
 * 1. Monotone Submodular Coverage Gain (Blueprint §1):
 *
 *   F_cov(S | q) = sum_a omega_a * (1 - prod_{i in S}(1 - w_{ia}))
 *   C_S(a)       = 1 - prod_{i in S}(1 - w_{ia}) in [0, 1]
 *   Delta_i(S)   = F_cov(S U {i} | q) - F_cov(S | q)
 *                = sum_a omega_a * (1 - C_S(a)) * w_{ia}
 *
 * Strictly monotone and submodular (diminishing returns) for all omega_a >= 0, w_{ia} in [0, 1].
 * Never mutates any input object/Map/Array.
 */
export function computeSubmodularCoverageGain(candidateAspects, selectedCoverage = null, aspectWeights = null) {
  const candMap = readAspectMap(candidateAspects);
  const selMap = readAspectMap(selectedCoverage);
  const weightMap = readAspectMap(aspectWeights);

  const allKeys = new Set();
  for (const k of selMap.keys()) allKeys.add(k);
  for (const k of candMap.keys()) allKeys.add(k);
  for (const k of weightMap.keys()) allKeys.add(k);

  let beforeCoverageValue = 0;
  let afterCoverageValue = 0;
  let gain = 0;
  const nextCoverage = {};
  const perAspectGain = {};

  for (const key of allKeys) {
    const omega = weightMap.has(key) ? Math.max(0, weightMap.get(key)) : 1.0;
    const prevCov = clamp(selMap.get(key) ?? 0, 0, 1);
    const wia = clamp(candMap.get(key) ?? 0, 0, 1);
    const deltaA = (1 - prevCov) * wia;
    const nextCov = clamp(prevCov + deltaA, 0, 1);
    const weightedDelta = omega * deltaA;

    beforeCoverageValue += omega * prevCov;
    afterCoverageValue += omega * nextCov;
    gain += weightedDelta;
    nextCoverage[key] = nextCov;
    perAspectGain[key] = weightedDelta;
  }

  return {
    gain,
    marginalGain: gain,
    beforeCoverageValue,
    afterCoverageValue,
    nextCoverage,
    perAspectGain,
  };
}

/**
 * Pure helper: directly evaluate F_cov(S | q) for a list of selected items' aspect vectors.
 */
export function evaluateSubmodularCoverageSet(selectedAspectList = [], aspectWeights = null) {
  let currentCoverage = {};
  let totalValue = 0;
  const list = Array.isArray(selectedAspectList) ? selectedAspectList : [];
  for (const itemAspects of list) {
    const step = computeSubmodularCoverageGain(itemAspects, currentCoverage, aspectWeights);
    currentCoverage = step.nextCoverage;
    totalValue = step.afterCoverageValue;
  }
  return {
    coverageValue: totalValue,
    coverageByAspect: currentCoverage,
  };
}
