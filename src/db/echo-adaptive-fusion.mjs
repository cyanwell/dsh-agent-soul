// Domain independent channel calibration and dual field lexical scoring.
// All functions are deterministic and have no runtime dependencies.

const clamp = (value, low = 0, high = 1) => Math.max(low, Math.min(high, value));
const finite = (value, fallback = 0) => Number.isFinite(Number(value)) ? Number(value) : fallback;

export const EXTENDED_EN_STOP_WORDS = new Set((
  'a able about above abroad according accordingly across actually after afterwards again against ago ahead '
  + 'aint all allow allows almost alone along alongside already also although always am amid amidst among amongst '
  + 'an and another any anybody anyhow anyone anything anyway anyways anywhere apart appear appreciate appropriate '
  + 'are arent around as aside ask asking associated at available away awfully '
  + 'b back backward backwards be became because become becomes becoming been before beforehand behind being believe '
  + 'below beside besides best better between beyond both brief but by '
  + 'c cmon cs came can cant cannot caption cause causes certain certainly changes clearly co com come comes '
  + 'concerning consequently consider considering contain containing contains corresponding could couldnt course '
  + 'currently '
  + 'd dare definitely described despite did didnt different directly do does doesnt doing done dont down downward '
  + 'downwards during '
  + 'e each edu eg eight eighty either else elsewhere end ending enough entirely especially et etc even ever '
  + 'evermore every everybody everyone everything everywhere ex exactly example except '
  + 'f fairly far farther few fewer fifth first five followed following follows for forever former formerly forth '
  + 'forward found four from further furthermore '
  + 'g get gets getting given gives go goes going gone got gotten greetings '
  + 'h had hadnt half happens hardly has hasnt have havent having he hed hell hello help hence her here hereafter '
  + 'hereby herein heres hereupon hers herself hes hi him himself his hither hopefully how howbeit however '
  + 'hundred '
  + 'i id ie if ignored ill im immediate in inasmuch inc indeed indicate indicated indicates inner inside insofar '
  + 'instead into inward is isnt it itd itll its itself ive '
  + 'j just '
  + 'k keep keeps kept know known knows '
  + 'l last lately later latter latterly least less lest let lets like liked likely likewise little look looking '
  + 'looks low lower '
  + 'm made mainly make makes making many may maybe maynt me mean meanwhile merely might mightnt mine minus '
  + 'miss more moreover most mostly much must mustnt my myself '
  + 'n name namely nd near nearly necessary need needs neither never nevertheless new next nine ninety no nobody '
  + 'non none nonetheless noone nor normally not nothing notwithstanding novel now nowhere '
  + 'o obviously of off often oh ok okay old on once one ones only onto opposite or other others otherwise ought '
  + 'oughtnt our ours ourselves out outside over overall own '
  + 'p particular particularly past per perhaps placed please plus possible presumably probably provided provides '
  + 'q que quite qv '
  + 'r rather rd re readily really reasonably recent recently regarding regardless regards relatively respectively '
  + 'right round '
  + 's said same saw say saying says second secondly see seeing seem seemed seeming seems seen self selves sensible '
  + 'sent serious seriously seven several shall shant she shed shell shes should shouldnt since six so some somebody '
  + 'somehow someone something sometime sometimes somewhat somewhere soon sorry specified specify specifying still '
  + 'sub such sup sure '
  + 't take taken taking tell tends than thank thanks thanx that thatll thats thatve the their theirs them '
  + 'themselves then thence there thereafter thereby therefore theres therein therell thereupon these they theyd '
  + 'theyll theyre theyve thing things think third thirty this thorough thoroughly those though three through '
  + 'throughout thru thus till to together too took toward towards tried tries truly try trying ts twice two '
  + 'u un under underneath undo unfortunately unless unlike unlikely until unto up upon upwards us use used useful '
  + 'uses using usually '
  + 'v value various versus very via viz vs '
  + 'w want wants was wasnt way we wed welcome well went were werent weve what whatever whats when whence whenever '
  + 'where whereafter whereas whereby wherein wheres whereupon wherever whether which whichever while whilst whither '
  + 'who whoever whole whom whomever whos whose why will willing wish with within without wonder wont would wouldnt '
  + 'x y yes yet you your yours yourself yourselves youve youll youre '
  + 'z zero'
).split(/\s+/));

function median(values) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[middle] : sorted[middle - 1] / 2 + sorted[middle] / 2;
}

function scoreValue(value) {
  if (typeof value === 'number') return value;
  return finite(value?.score ?? value?.vectorScore ?? value?.channelScore, NaN);
}

/** Compute entropy gain and robust peak separation for one ranked channel. */
export function computeChannelSharpness(scores, { tau = 0.05, epsilon = 1e-9 } = {}) {
  const values = (Array.isArray(scores) ? scores : []).map(scoreValue).filter(Number.isFinite);
  const count = values.length;
  if (count === 0) {
    return { count: 0, informationGain: 0, entropy: 0, zSharpness: 0, rho: 0, median: 0, mad: 0, candidateZScores: [], probabilities: [] };
  }

  const temperature = Math.max(Number.EPSILON, Math.abs(finite(tau, 0.05)));
  const maximum = values.reduce((max, value) => Math.max(max, value), -Infinity);
  const expValues = values.map((value) => Math.exp(Math.max(-745, Math.min(0, (value - maximum) / temperature))));
  const sumExp = expValues.reduce((sum, value) => sum + value, 0);
  const probabilities = sumExp > 0 && Number.isFinite(sumExp)
    ? expValues.map((value) => value / sumExp)
    : values.map(() => 1 / count);
  const entropy = probabilities.reduce((sum, probability) => probability > 0 ? sum - probability * Math.log(probability) : sum, 0);
  const informationGain = count > 1 ? clamp(1 - entropy / Math.log(count)) : 0;
  const center = median(values);
  const mad = median(values.map((value) => Math.abs(value - center)));
  const scale = values.reduce((max, value) => Math.max(max, Math.abs(value)), Math.max(Math.abs(center), 1));
  const denominator = mad + Math.max(Number.EPSILON, Math.abs(finite(epsilon, 1e-9)) * scale);
  const rawPeakZ = (maximum - center) / denominator;
  const zSharpness = Number.isFinite(rawPeakZ) ? clamp(rawPeakZ, 0, 1e6) : 1e6;
  const candidateZScores = values.map((value) => {
    const z = (value - center) / denominator;
    return Number.isFinite(z) ? clamp(z, -1e6, 1e6) : 0;
  });
  const zEvidence = zSharpness / (zSharpness + 3);
  const rho = clamp(informationGain + zEvidence - informationGain * zEvidence);
  return { count, informationGain, entropy, zSharpness, rho, median: center, mad, candidateZScores, probabilities };
}

/** Modulate prior channel weights by observed sharpness and derive per-channel rank radii. */
export function adaptChannelWeights(priorWeights, channelStats, opts = {}) {
  const priors = priorWeights && typeof priorWeights === 'object' ? priorWeights : {};
  const stats = channelStats && typeof channelStats === 'object' ? channelStats : {};
  const names = Object.keys(priors);
  const positivePriorTotal = names.reduce((sum, name) => sum + Math.max(0, finite(priors[name])), 0);
  const base = Object.fromEntries(names.map((name) => [name,
    positivePriorTotal > 0 ? Math.max(0, finite(priors[name])) / positivePriorTotal : (names.length ? 1 / names.length : 0),
  ]));
  const priorMass = Number.isFinite(Number(opts.priorMass)) ? Math.max(0, Number(opts.priorMass)) : 0.25;
  const precisions = {};
  for (const name of names) {
    const stat = stats[name];
    const count = Number(stat?.count);
    const rho = count >= 3 && Number.isFinite(Number(stat?.rho)) ? clamp(Number(stat.rho)) : 0.5;
    precisions[name] = priorMass + rho * rho;
  }
  const adjustedTotal = names.reduce((sum, name) => sum + base[name] * precisions[name], 0);
  const adjustedWeights = Object.fromEntries(names.map((name) => [name,
    adjustedTotal > 0 ? base[name] * precisions[name] / adjustedTotal : base[name],
  ]));

  const topK = Math.max(1, Math.floor(finite(opts.topK, 10)));
  const maxRadiusFactor = Math.max(1, finite(opts.maxRadiusFactor, 4));
  const radii = {};
  for (const name of names) {
    const stat = stats[name];
    const count = Number(stat?.count);
    const rho = count >= 3 && Number.isFinite(Number(stat?.rho)) ? clamp(Number(stat.rho)) : 0.5;
    radii[name] = Math.max(1, Math.ceil(topK * (1 + (maxRadiusFactor - 1) * rho)));
  }
  return { weights: adjustedWeights, effectiveWeights: adjustedWeights, radii, effectiveRadii: radii, topK };
}

/** Monotonic BM25 evidence with an explicit IDF and coordination multiplier. */
export function scoreMonotonicBm25Coord(bm25, idfCoord = 1) {
  const raw = finite(bm25, NaN);
  const coord = Math.max(0, finite(idfCoord, 0));
  if (!Number.isFinite(raw) || coord === 0) return 0;
  const score = -raw * coord;
  return Number.isFinite(score) ? score : Math.sign(score) * Number.MAX_VALUE;
}

/** A deliberately light stemmer for ordinary lowercase Latin words only. */
export function normalizeEnglishStemLite(word) {
  const raw = String(word ?? '');
  if (!/^(?:[a-z]{3,}|[A-Z][a-z]{2,})$/.test(raw)) return raw;
  let stem = raw.toLowerCase();
  if (stem.length > 5 && stem.endsWith('ies')) stem = `${stem.slice(0, -3)}y`;
  else if (stem.length > 5 && stem.endsWith('ing')) stem = stem.slice(0, -3);
  else if (stem.length > 4 && stem.endsWith('ed')) stem = stem.slice(0, -2);
  else if (stem.length > 5 && stem.endsWith('ity')) stem = stem.slice(0, -3);
  else if (stem.length > 4 && stem.endsWith('s') && !stem.endsWith('ss') && !stem.endsWith('us')) stem = stem.slice(0, -1);
  if (stem.length > 3 && stem.endsWith('e')) stem = stem.slice(0, -1);
  if (stem.length > 3 && /([b-df-hj-np-tv-z])\1$/.test(stem)) stem = stem.slice(0, -1);
  return stem;
}

function tokenizeField(text) {
  return String(text ?? '').match(/[\p{L}\p{N}_]+(?:[./:+-][\p{L}\p{N}_]+)*/gu) || [];
}

function frequencies(tokens) {
  const counts = new Map();
  for (const token of tokens) counts.set(token, (counts.get(token) || 0) + 1);
  return counts;
}

function bm25Term(tf, length, avgLength, docCount, docFreq, { k1, b }) {
  if (!tf || docCount <= 0) return 0;
  const idf = Math.log1p((docCount - docFreq + 0.5) / (docFreq + 0.5));
  const norm = tf + k1 * (1 - b + b * length / Math.max(1, avgLength));
  return idf * (tf * (k1 + 1)) / Math.max(Number.EPSILON, norm);
}

/**
 * Score documents with an exact surface field and a discounted stem field.
 * Strings and objects with text/content/body fields are accepted as documents.
 */
export function scoreDualFieldBm25f(query, docs, opts = {}) {
  const documents = Array.isArray(docs) ? docs : [];
  const queryRawTokens = tokenizeField(query);
  const retainedQueryTokens = queryRawTokens.filter((token) => !EXTENDED_EN_STOP_WORDS.has(token.toLowerCase()));
  const queryTokens = retainedQueryTokens.map((token) => token.toLowerCase());
  const queryCounts = frequencies(queryTokens);
  const exactDocs = documents.map((doc) => tokenizeField(typeof doc === 'string' ? doc : (doc?.text ?? doc?.content ?? doc?.body ?? '')));
  const stemToken = (token) => normalizeEnglishStemLite(token).toLowerCase();
  const stemDocs = exactDocs.map((tokens) => tokens.map(stemToken));
  const exactFreqs = exactDocs.map((tokens) => frequencies(tokens.map((token) => token.toLowerCase())));
  const stemFreqs = stemDocs.map(frequencies);
  const exactDf = new Map();
  const stemDf = new Map();
  for (const freq of exactFreqs) for (const term of freq.keys()) exactDf.set(term, (exactDf.get(term) || 0) + 1);
  for (const freq of stemFreqs) for (const term of freq.keys()) stemDf.set(term, (stemDf.get(term) || 0) + 1);
  const exactLengths = exactDocs.map((tokens) => tokens.length);
  const stemLengths = stemDocs.map((tokens) => tokens.length);
  const average = (lengths) => lengths.length ? lengths.reduce((sum, length) => sum + length, 0) / lengths.length : 0;
  const avgExact = average(exactLengths);
  const avgStem = average(stemLengths);
  const k1 = Math.max(0.01, finite(opts.k1, 1.2));
  const b = clamp(finite(opts.b, 0.75));
  const wExact = Math.max(0, finite(opts.wExact ?? opts.w_exact, 1));
  const wStem = Math.max(0, finite(opts.wStem ?? opts.w_stem, 0.4));
  const maxTerms = Math.max(1, Math.floor(finite(opts.maxQueryTerms, 256)));
  const termsInfo = Array.from(queryCounts.entries()).map(([term, qtf]) => {
    const rawTerm = retainedQueryTokens.find((token) => token.toLowerCase() === term) || term;
    const stem = stemToken(rawTerm);
    const df = exactDf.get(term) || 0;
    const stemDocumentFreq = stemDf.get(stem) || 0;
    const idf = Math.log1p((documents.length - df + 0.5) / (df + 0.5));
    const stemIdf = Math.log1p((documents.length - stemDocumentFreq + 0.5) / (stemDocumentFreq + 0.5));
    return { term, stem, qtf, idf, stemIdf, information: Math.max(idf, stemIdf) };
  }).sort((a, bTerm) => bTerm.information - a.information || a.term.localeCompare(bTerm.term)).slice(0, maxTerms);

  return documents.map((doc, index) => {
    let exactScore = 0;
    let stemScore = 0;
    const matchedExact = [];
    const matchedStem = [];
    for (const termInfo of termsInfo) {
      const { term, stem, qtf } = termInfo;
      const qtfWeight = 1 + Math.log1p(Math.max(0, qtf - 1));
      const exactTf = exactFreqs[index].get(term) || 0;
      const stemTf = stemFreqs[index].get(stem) || 0;
      if (exactTf > 0) matchedExact.push(term);
      if (stemTf > 0) matchedStem.push(term);
      exactScore += qtfWeight * bm25Term(exactTf, exactLengths[index], avgExact, documents.length, exactDf.get(term) || 0, { k1, b });
      stemScore += qtfWeight * bm25Term(stemTf, stemLengths[index], avgStem, documents.length, stemDf.get(stem) || 0, { k1, b });
    }
    const score = wExact * exactScore + wStem * stemScore;
    return { doc, index, score: Number.isFinite(score) ? score : 0, exactScore, stemScore, matchedExact, matchedStem };
  }).sort((a, bScore) => bScore.score - a.score || a.index - bScore.index);
}

/**
 * Compile one query for many independent, one-document BM25F comparisons.
 * Both field lengths equal their means, so the normalizer is k1. All matching
 * terms have the same df=1. Keep the batch function's two IDF groups and
 * summation order (including surface/stem case differences).
 */
export function compileSingleDocumentBm25f(query) {
  const terms = new Map();
  const stemSet = new Set();
  for (const raw of tokenizeField(query)) {
    const key = raw.toLowerCase();
    if (EXTENDED_EN_STOP_WORDS.has(key)) continue;
    let item = terms.get(key);
    if (!item) {
      item = { key, stem: normalizeEnglishStemLite(raw).toLowerCase(), qtf: 0 };
      terms.set(key, item);
      stemSet.add(item.stem);
    }
    item.qtf += 1;
  }
  if (!terms.size) return () => 0;
  if (terms.size > 256) return doc => scoreDualFieldBm25f(query, [doc])[0].score;
  const sorted = [...terms.values()].sort((a,b) => a.key.localeCompare(b.key));
  for (const t of sorted) t.scale = 1 + Math.log1p(t.qtf - 1);
  const idf = Math.log1p(0.5 / 1.5);
  const contribution = tf => idf * (tf * (1.2 + 1)) / (tf + 1.2);
  return doc => {
    const exact = new Map();
    const stems = new Map();
    for (const raw of tokenizeField(doc)) {
      const key = raw.toLowerCase();
      if (terms.has(key)) exact.set(key, (exact.get(key) || 0) + 1);
      const stem = normalizeEnglishStemLite(raw).toLowerCase();
      if (stemSet.has(stem)) stems.set(stem, (stems.get(stem) || 0) + 1);
    }
    if (!exact.size && !stems.size) return 0;
    let surface = 0, stemmed = 0;
    for (let group=0; group<=1; group++) {
      for (const t of sorted) {
        const a = exact.get(t.key), b = stems.get(t.stem);
        if ((a && b ? 1 : 0) !== group) continue;
        if (a) surface += t.scale * contribution(a);
        if (b) stemmed += t.scale * contribution(b);
      }
    }
    return surface + 0.4 * stemmed;
  };
}

export const DEFAULT_DIRECTED_INHERITANCE_FUSION_OPTS = Object.freeze({
  minCoverage: 0.25,
  coverageWeight: 0.22,
  rescueMinCoverage: 0.50,
  longDocRescueMinCoverage: 0.72,
  rescueMinGain: 0.22,
  rescueAlpha: 0.65,
  maxRelativeLift: 0.55,
  maxAdditiveFactor: 0.72,
  maxRescueAnchorRatio: 1.45,
  longDocThresholdChars: 1200,
  minLongDocWindowConcentration: 0.60,
  contradictionPenalty: 0.35,
  evolutionBonus: 0.12,
});

function readDirectedConflictVector(coverageResult) {
  const rawC = coverageResult?.C && typeof coverageResult.C === 'object' ? coverageResult.C : {};
  const contradicted = clamp(finite(rawC.contradicted, 0));
  const corrected = clamp(finite(rawC.corrected, 0));
  const superseded = clamp(finite(rawC.superseded, 0));
  const total = clamp(finite(rawC.total, contradicted + corrected + superseded));
  return { contradicted, corrected, superseded, total };
}

/**
 * Compute bounded directed query-coverage lift and three-state conflict/supersession
 * modulation for shortlisted hybrid candidates.
 *
 * Mathematical guarantees:
 *   - Zero coverage (I(Q -> D) == 0) NEVER receives positive lift (preserves CRAG abstention).
 *   - Stale / superseded / pairwise-superseded candidates NEVER receive positive lift
 *     (preserves temporal & governance supersession).
 *   - Exact-symbol queries with zero symbol hit NEVER jump over symbol-bearing hits.
 *   - Additive rescue is multiplicatively gated by baseScore (bounded relative to
 *     Math.min(anchorScore, baseScore * maxRescueAnchorRatio)) and requires tight
 *     local window concentration on long passages so scattered hits cannot hijack Top-K.
 *   - Contradictions (C_con) are penalized independently of missing mass; explicit
 *     correction/supersession chains (C_cor, C_sup) are preserved as directional evolution
 *     evidence instead of being erased as missing.
 */
export function computeDirectedInheritanceLift(coverageResult, opts = {}) {
  const cfg = { ...DEFAULT_DIRECTED_INHERITANCE_FUSION_OPTS, ...(opts || {}) };
  const baseScore = Math.max(0, finite(opts.baseScore, 0));
  const rawAnchorScore = Math.max(baseScore, finite(opts.anchorScore, baseScore));
  const maxAnchorRatio = Math.max(1, finite(cfg.maxRescueAnchorRatio, 1.45));
  const effectiveAnchorScore = baseScore > 0
    ? Math.min(rawAnchorScore, baseScore * maxAnchorRatio)
    : 0;
  const coverage = clamp(finite(coverageResult?.coverage, 0));
  const asymmetry = finite(coverageResult?.asymmetry, 0);
  const asymmetryRescueGain = clamp(finite(coverageResult?.asymmetryRescueGain, 0));
  const conflictRate = clamp(finite(coverageResult?.conflictRate, 0));
  const C = readDirectedConflictVector(coverageResult);
  const hasPureContradiction = Boolean(coverageResult?.hasPureContradiction || C.contradicted > 0);
  const hasSupersessionOrCorrection = Boolean(
    coverageResult?.hasSupersessionOrCorrection || C.corrected > 0 || C.superseded > 0,
  );

  let state = 'missing';
  if (hasPureContradiction) state = 'contradicted';
  else if (C.superseded > 0) state = 'superseded';
  else if (C.corrected > 0) state = 'corrected';
  else if (coverage >= 0.92) state = 'supported';
  else if (coverage > 0) state = 'partial';

  const blockedBySuperseded = opts.superseded === true
    || opts.isStale === true
    || opts.temporalSuperseded === true
    || finite(opts.stalePenalty, 0) > 0
    || String(opts.status || '').trim().toLowerCase() === 'superseded'
    || opts.pairwiseSuperseded === true;
  const blockedByExactSymbol = opts.hasExactSymbols === true
    && finite(opts.exactSymbolCoverage, 0) <= 0
    && opts.promotedFromSupersede !== true;
  const blockedByGeneric = opts.onlyGenericHits === true && coverage < 0.75;

  const candidateCharLength = Math.max(0, finite(opts.candidateCharLength, 0));
  const hasWindowConcentration = opts.windowConcentration !== undefined && opts.windowConcentration !== null && Number.isFinite(Number(opts.windowConcentration));
  const windowConcentration = hasWindowConcentration ? clamp(Number(opts.windowConcentration), 0, 1) : 1.0;
  const isLongDocument = opts.isLongDocument === true || candidateCharLength > finite(cfg.longDocThresholdChars, 1200);
  const passesConcentrationGate = !isLongDocument || windowConcentration >= finite(cfg.minLongDocWindowConcentration, 0.60);
  const effectiveRescueMinCoverage = isLongDocument
    ? Math.max(cfg.rescueMinCoverage, finite(cfg.longDocRescueMinCoverage, 0.72))
    : cfg.rescueMinCoverage;

  let relativeLift = 0;
  let additiveRescue = 0;
  let conflictMultiplier = 1.0;
  let evolutionAware = false;

  if (!blockedBySuperseded && !blockedByExactSymbol && !blockedByGeneric && coverage >= cfg.minCoverage && !hasPureContradiction) {
    const concentrationScale = isLongDocument ? (0.35 + 0.65 * windowConcentration) : 1.0;
    relativeLift = Math.min(cfg.maxRelativeLift, cfg.coverageWeight * coverage * concentrationScale);
    if (
      passesConcentrationGate
      && coverage >= effectiveRescueMinCoverage
      && asymmetryRescueGain >= cfg.rescueMinGain
      && effectiveAnchorScore > 0
    ) {
      const rescueFactor = Math.min(
        cfg.maxAdditiveFactor,
        cfg.rescueAlpha * coverage * asymmetryRescueGain * (isLongDocument ? windowConcentration : 1.0),
      );
      additiveRescue = effectiveAnchorScore * rescueFactor;
    }
  }

  if (hasPureContradiction) {
    const contraWeight = C.contradicted > 0 ? C.contradicted : conflictRate;
    conflictMultiplier = clamp(1 - cfg.contradictionPenalty * contraWeight, 0.5, 1);
  } else if (hasSupersessionOrCorrection && !blockedBySuperseded) {
    evolutionAware = true;
    const temporalBias = String(opts.temporalBias || 'none');
    if ((temporalBias === 'latest' || temporalBias === 'transition') && !blockedByExactSymbol) {
      const evoMass = Math.min(1, C.corrected + C.superseded || conflictRate);
      relativeLift = Math.min(cfg.maxRelativeLift, relativeLift + cfg.evolutionBonus * evoMass);
    }
  }

  const relativeMultiplier = (1 + relativeLift) * conflictMultiplier;
  const rawAdjusted = baseScore * relativeMultiplier + additiveRescue;
  const adjustedScore = Number.isFinite(rawAdjusted) ? Math.max(0, rawAdjusted) : baseScore;
  const delta = adjustedScore - baseScore;

  return {
    applied: Math.abs(delta) > 1e-12 || hasPureContradiction || evolutionAware,
    coverage,
    asymmetry: Number.isFinite(asymmetry) ? asymmetry : 0,
    asymmetryRescueGain,
    conflictRate,
    C,
    state,
    relativeMultiplier,
    conflictMultiplier,
    additiveRescue,
    adjustedScore,
    delta,
    rescued: additiveRescue > 0,
    evolutionAware,
    blockedByStale: blockedBySuperseded,
    windowConcentration,
  };
}
