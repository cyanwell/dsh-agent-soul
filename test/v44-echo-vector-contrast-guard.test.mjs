import test from 'node:test';
import assert from 'node:assert/strict';
import { guardVectorContrast } from '../src/memory/echo-evidence-policy.mjs';
import {
  fuseHybridCandidates,
  classifyQueryIntent,
  evaluateTextOverlap,
  evaluateCragGate,
  extractQueryDomainTerms,
} from '../src/db/echo-hybrid-search.mjs';
import { extractTemporalQuerySpec } from '../src/db/echo-temporal.mjs';

test('guardVectorContrast demotes narrow-cone anisotropic vector shortlist to proposal', () => {
  const plan = { route: 'adaptive', role: 'hybrid', reason: 'long-context-ambiguity', constrained: false, historical: false };
  // Typical narrow-cone small-model cosine distribution (mean ~0.68, top1-top10 = 0.025, relGap = 0.034)
  const narrowVecs = [0.728, 0.722, 0.719, 0.715, 0.712, 0.710, 0.708, 0.706, 0.704, 0.703]
    .map((score, i) => ({ key: `v${i}`, vectorScore: score }));
  const out = guardVectorContrast(plan, narrowVecs);
  assert.equal(out.role, 'proposal');
  assert.equal(out.reason, 'low-vector-contrast');
  assert.equal(out.route, 'adaptive');
});

test('guardVectorContrast preserves hybrid for high-contrast isotropic vector shortlist', () => {
  const plan = { route: 'adaptive', role: 'hybrid', reason: 'long-context-ambiguity', constrained: false, historical: false };
  // Typical well-spread embedding distribution (top1=0.57, top10=0.43, gap=0.14, relGap=0.246)
  const spreadVecs = [0.572, 0.531, 0.504, 0.489, 0.471, 0.460, 0.452, 0.445, 0.438, 0.432]
    .map((score, i) => ({ key: `v${i}`, vectorScore: score }));
  const out = guardVectorContrast(plan, spreadVecs);
  assert.equal(out.role, 'hybrid');
  assert.equal(out.reason, 'long-context-ambiguity');
});

test('guardVectorContrast does not override explicit hybrid route or non-long-context reasons', () => {
  const explicitHybrid = { route: 'hybrid', role: 'hybrid', reason: 'compatibility' };
  const fuzzyAdaptive = { route: 'adaptive', role: 'hybrid', reason: 'fuzzy-recall' };
  const narrowVecs = [0.70, 0.698, 0.696, 0.695, 0.694, 0.693].map((score, i) => ({ key: `v${i}`, vectorScore: score }));
  assert.equal(guardVectorContrast(explicitHybrid, narrowVecs).role, 'hybrid');
  assert.equal(guardVectorContrast(fuzzyAdaptive, narrowVecs).role, 'hybrid');
});

test('fuseHybridCandidates applies vector contrast guard so narrow-cone noise cannot outvote exact lexical hit', () => {
  const query = 'Where did Elena store the blue ceramic teapot from Kyoto?';
  const intent = classifyQueryIntent(query);
  const exactDoc = 'Elena placed the blue ceramic teapot from Kyoto on the top pantry shelf.';
  const noiseDocs = Array.from({ length: 8 }, (_, i) => `General kitchen conversation about tea cups and shelves #${i}.`);
  const ftsItems = [
    { key: 'exact', ptr: 'log:s#seq=1', text: exactDoc, bm25: -12.4, overlap: evaluateTextOverlap(exactDoc, intent) },
    { key: 'n0', ptr: 'log:s#seq=2', text: noiseDocs[0], bm25: -2.1, overlap: evaluateTextOverlap(noiseDocs[0], intent) },
  ];
  const vectorItems = noiseDocs.map((text, i) => ({
    key: `n${i}`, ptr: `log:s#seq=${i + 2}`, text, vectorScore: 0.725 - i * 0.003,
    overlap: evaluateTextOverlap(text, intent),
  }));
  const fused = fuseHybridCandidates({
    evidencePlan: { route: 'adaptive', role: 'hybrid', reason: 'long-context-ambiguity', constrained: false, historical: false },
    ftsItems,
    vectorItems,
    intent,
    query,
    selectionLimit: 5,
  });
  assert.equal(fused[0].key, 'exact');
});

test('proposalVectorScore attaches read-only only to FTS entries in proposal mode and never in off mode', () => {
  const query = 'Where did Elena store the blue ceramic teapot from Kyoto?';
  const intent = classifyQueryIntent(query);
  const exactDoc = 'Elena placed the blue ceramic teapot from Kyoto on the top pantry shelf.';
  const noiseDocs = Array.from({ length: 8 }, (_, i) => `General kitchen conversation about tea cups and shelves #${i}.`);
  const ftsItems = [
    { key: 'exact', ptr: 'log:s#seq=1', echoSourceId: 's', text: exactDoc, bm25: -12.4, overlap: evaluateTextOverlap(exactDoc, intent) },
  ];
  const vectorItems = [
    { key: 'exact-alias', ptr: 'log:s#seq=1', echoSourceId: 's', text: exactDoc, vectorScore: 0.728, overlap: evaluateTextOverlap(exactDoc, intent) },
    ...noiseDocs.map((text, i) => ({
      key: `n${i}`, ptr: `log:s#seq=${i + 2}`, echoSourceId: 's', text, vectorScore: 0.725 - i * 0.003,
      overlap: evaluateTextOverlap(text, intent),
    })),
  ];

  // Narrow-cone demotes hybrid -> proposal: exact FTS entry gets read-only proposalVectorScore via canonical ptr match
  const proposalFused = fuseHybridCandidates({
    evidencePlan: { route: 'adaptive', role: 'hybrid', reason: 'long-context-ambiguity', constrained: false, historical: false },
    ftsItems,
    vectorItems,
    intent,
    query,
    selectionLimit: 5,
  });
  const baselineNoVec = fuseHybridCandidates({
    evidencePlan: { route: 'adaptive', role: 'off', reason: 'lexical-only', constrained: false, historical: false },
    ftsItems,
    vectorItems,
    intent,
    query,
    selectionLimit: 5,
  });
  const exactEntry = proposalFused.find((c) => c.key === 'exact');
  assert.ok(exactEntry);
  assert.equal(exactEntry.proposalVectorScore, 0.728);
  assert.deepEqual(exactEntry.channels, ['fts']);
  assert.equal(exactEntry.vectorScore, null);
  assert.equal(exactEntry.rrfScore, baselineNoVec[0].rrfScore, 'proposalVectorScore must carry 0 ranking weight');
  assert.equal(exactEntry.score, baselineNoVec[0].score, 'proposalVectorScore must not alter final score');

  const vecOnlyProposal = proposalFused.find((c) => c.key === 'n0');
  assert.ok(vecOnlyProposal);
  assert.equal(vecOnlyProposal.proposalVectorScore, null, 'vector-only semantic proposals must never carry proposalVectorScore');

  // Role === off must NEVER attach proposalVectorScore
  assert.equal(baselineNoVec[0].proposalVectorScore, null);
});

test('proposalVectorScore rescues grounded narrow-cone FTS positive while blocking stem, cross-cand, and single-term false passes', () => {
  // 1. Positive rescue: 6-term English query, FTS top-1 hits 2 exact domain terms (33.3% < 35% OOV lock) with strong proposalVectorScore
  const posQ = 'Which harbor warehouse stored the Kyoto ceramic teapot shipment before autumn?';
  const posIntent = classifyQueryIntent(posQ);
  const posText = 'The Kyoto ceramic teapot crates were moved to dockside storage.';
  const posCrag = evaluateCragGate({
    evidenceRoute: 'adaptive',
    query: posQ,
    intent: posIntent,
    candidates: [
      {
        key: 'pos-1',
        ptr: 'log:s#seq=1',
        score: 0.016,
        channels: ['fts'],
        vectorScore: null,
        proposalVectorScore: 0.71,
        text: posText,
        overlap: evaluateTextOverlap(posText, posIntent),
      },
    ],
  });
  assert.equal(posCrag.locks.oovLock, false, 'grounded FTS hit with exact terms + proposalVectorScore >= 0.60 must rescue');
  assert.equal(posCrag.abstained, false);

  // 2. Anti-false-pass (a): pure English stem-only match (exactAsciiMatched === 0) MUST stay locked
  const stemQ = 'Which ceramic teapots were shipped from Kyoto warehouses?';
  const stemIntent = classifyQueryIntent(stemQ);
  const stemCrag = evaluateCragGate({
    evidenceRoute: 'adaptive',
    query: stemQ,
    intent: stemIntent,
    candidates: [
      {
        key: 'stem-1',
        ptr: 'log:s#seq=2',
        score: 0.014,
        channels: ['fts'],
        vectorScore: null,
        proposalVectorScore: 0.69,
        text: 'General shipping notes about pottery.',
        overlap: {
          exactSymbolCoverage: 0,
          lexicalCoverage: 0.30,
          weightedLexicalCoverage: 0.36,
          exactAsciiMatched: 0,
          stemAsciiMatched: 2,
          onlyGenericHits: false,
        },
      },
    ],
  });
  assert.equal(stemCrag.locks.oovLock, true, 'stem-only English hit must never bypass oovLock via proposalVectorScore');
  assert.equal(stemCrag.abstained, true);

  // 3. Anti-false-pass (b): cross-candidate borrowing blocked (cand 0 has proposalVectorScore but 0 own domain terms)
  const borrowQ = 'What agenda did Crystal discuss at the Montserrat Writers Festival with Michael?';
  const borrowIntent = classifyQueryIntent(borrowQ);
  const borrowCrag = evaluateCragGate({
    evidenceRoute: 'adaptive',
    query: borrowQ,
    intent: borrowIntent,
    candidates: [
      {
        key: 'b-0',
        ptr: 'log:s#seq=10',
        score: 0.015,
        channels: ['fts'],
        vectorScore: null,
        proposalVectorScore: 0.72,
        text: 'Notes from a routine Tuesday catch-up call about general logistics.',
        overlap: {
          exactSymbolCoverage: 0,
          lexicalCoverage: 0.25,
          weightedLexicalCoverage: 0.36,
          exactAsciiMatched: 1,
          stemAsciiMatched: 0,
          onlyGenericHits: false,
        },
      },
      {
        key: 'b-1',
        ptr: 'log:s#seq=11',
        score: 0.012,
        channels: ['fts'],
        vectorScore: null,
        proposalVectorScore: null,
        text: 'Crystal mentioned the Montserrat weather once.',
        overlap: evaluateTextOverlap('Crystal mentioned the Montserrat weather once.', borrowIntent),
      },
    ],
  });
  assert.equal(borrowCrag.locks.oovLock, true, 'candidate without own domain coverage must not borrow top3DomainBestCov');
  assert.equal(borrowCrag.abstained, true);

  // 4. Anti-false-pass (c): 4+ domain term query with only 1 matched term & weightedLex < 0.35 MUST stay locked
  const oneHitText = 'Michael joined the call briefly.';
  const oneHitCrag = evaluateCragGate({
    evidenceRoute: 'adaptive',
    query: borrowQ,
    intent: borrowIntent,
    candidates: [
      {
        key: 'one-1',
        ptr: 'log:s#seq=12',
        score: 0.015,
        channels: ['fts'],
        vectorScore: null,
        proposalVectorScore: 0.66,
        text: oneHitText,
        overlap: {
          exactSymbolCoverage: 0,
          lexicalCoverage: 0.20,
          weightedLexicalCoverage: 0.26,
          exactAsciiMatched: 1,
          stemAsciiMatched: 0,
          onlyGenericHits: false,
        },
      },
    ],
  });
  assert.equal(oneHitCrag.locks.oovLock, true, '4+ term query with single term hit and weightedLex < 0.35 must stay locked');
  assert.equal(oneHitCrag.abstained, true);

  // 5. Anti-false-pass (d): selectorSupport.conflict blocks proposalVectorScore endorsement
  const conflictCrag = evaluateCragGate({
    evidenceRoute: 'adaptive',
    query: posQ,
    intent: posIntent,
    candidates: [
      {
        key: 'conf-1',
        ptr: 'log:s#seq=13',
        score: 0.016,
        channels: ['fts'],
        vectorScore: null,
        proposalVectorScore: 0.74,
        selectorSupport: { matched: 0, conflict: 1 },
        text: posText,
        overlap: evaluateTextOverlap(posText, posIntent),
      },
    ],
  });
  assert.equal(conflictCrag.abstained, true, 'selector conflict must block proposalVectorScore rescue');
});

test('Chinese multi-choice status enumeration stripping preserves single-state queries and blocks single-entity collapse', () => {
  // 1. Single-state query MUST retain "已撤销" even with stripFraming=true
  const singleStateQ = '星辰网关的限流策略是否已撤销？';
  const singleBase = extractQueryDomainTerms(singleStateQ, null, { stripFraming: false }).map((t) => t.term);
  const singleStrip = extractQueryDomainTerms(singleStateQ, null, { stripFraming: true }).map((t) => t.term);
  assert.ok(singleBase.some((t) => t.includes('撤销')), 'baseline must retain 撤销');
  assert.ok(singleStrip.some((t) => t.includes('撤销')), 'single-state query must retain 撤销 even when stripFraming=true');

  // 2. Multi-choice status enumeration strips bilingual status labels down to entity + slot (2 terms) and rescues grounded T3 hit
  const multiChoiceQ = '顾九 立场 截至第 30 章，顾九 的立场处于什么状态？（现行 active / 退役 retired / 未决 unresolved / 不存在 absent）';
  const mcIntent = classifyQueryIntent(multiChoiceQ);
  const mcBase = extractQueryDomainTerms(multiChoiceQ, mcIntent, { stripFraming: false });
  const mcStrip = extractQueryDomainTerms(multiChoiceQ, mcIntent, { stripFraming: true }).map((t) => t.term);
  assert.ok(mcBase.length >= 8, 'default stripFraming=false stays monotone unchanged');
  assert.deepEqual(mcStrip, ['顾九', '立场']);

  const mcCrag = evaluateCragGate({
    evidenceRoute: 'adaptive',
    query: multiChoiceQ,
    intent: mcIntent,
    temporalSpec: extractTemporalQuerySpec(multiChoiceQ),
    candidates: [
      {
        key: 't3-1',
        ptr: 'log:s#seq=18',
        seq: 18,
        score: 0.029,
        channels: ['fts', 'vector'],
        vectorScore: 0.67,
        rawScore: 0.67,
        text: '第18章：顾九在议事会上公开表态，其立场转向支持北线守军。',
        overlap: evaluateTextOverlap('第18章：顾九在议事会上公开表态，其立场转向支持北线守军。', mcIntent),
      },
    ],
  });
  assert.equal(mcCrag.locks.oovLock, false, 'multi-choice status enum with entity+slot hit must not false-abstain');
  assert.equal(mcCrag.abstained, false);

  // 3. Adversarial single-entity collapse: after stripping status enum + generic "策略", only 1 entity remains -> MUST NOT rescue unrelated intro doc
  const collapseQ = '青岚系统的策略是生效中还是已撤销还是悬而未决？';
  const collapseIntent = classifyQueryIntent(collapseQ);
  const collapseStrip = extractQueryDomainTerms(collapseQ, collapseIntent, { stripFraming: true }).map((t) => t.term);
  assert.equal(collapseStrip.length, 1, 'should collapse to single entity after status enum + generic stripping');
  const collapseCrag = evaluateCragGate({
    evidenceRoute: 'adaptive',
    query: collapseQ,
    intent: collapseIntent,
    candidates: [
      {
        key: 'col-1',
        ptr: 'log:s#seq=1',
        score: 0.025,
        channels: ['fts', 'vector'],
        vectorScore: 0.62,
        rawScore: 0.62,
        text: '青岚系统简介：用于内部文档归档的轻量工具。',
        overlap: {
          exactSymbolCoverage: 0,
          lexicalCoverage: 0.14,
          weightedLexicalCoverage: 0.14,
          exactAsciiMatched: 0,
          stemAsciiMatched: 0,
          onlyGenericHits: false,
        },
      },
    ],
  });
  assert.equal(collapseCrag.locks.oovLock, true, 'single entity remaining after status-enum stripping must never unlock framingCalibratedRescue');
  assert.equal(collapseCrag.abstained, true);

  // 4. proposalDensePoolDualSupport requires calibratedTerms >= 2 && matched >= 2 && cov >= 0.50 on top1 itself
  const propDenseQ = '沈砚 位置 截至第 30 章，沈砚 的位置当前是什么值？（请给出值、状态，以及该值生效的序号）';
  const propDenseIntent = classifyQueryIntent(propDenseQ);
  const propDenseTemporal = extractTemporalQuerySpec(propDenseQ);
  const propDensePass = evaluateCragGate({
    evidenceRoute: 'adaptive',
    query: propDenseQ,
    intent: propDenseIntent,
    temporalSpec: propDenseTemporal,
    candidates: [
      {
        key: 'pd-1',
        ptr: 'log:s#seq=22',
        seq: 22,
        score: 0.021,
        channels: ['fts'],
        vectorScore: null,
        proposalVectorScore: 0.66,
        text: '第22章：沈砚当前位置已迁至南港驿站。',
        overlap: evaluateTextOverlap('第22章：沈砚当前位置已迁至南港驿站。', propDenseIntent),
      },
    ],
  });
  assert.equal(propDensePass.locks.oovLock, false, 'proposal dense dual support with >=2 calibrated terms & >=50% cov must rescue');
  assert.equal(propDensePass.abstained, false);

  const propDenseBlock = evaluateCragGate({
    evidenceRoute: 'adaptive',
    query: propDenseQ,
    intent: propDenseIntent,
    temporalSpec: propDenseTemporal,
    candidates: [
      {
        key: 'pd-2',
        ptr: 'log:s#seq=2',
        seq: 2,
        score: 0.018,
        channels: ['fts'],
        vectorScore: null,
        proposalVectorScore: 0.66,
        text: '第2章：沈砚在茶馆与友人闲聊往事。',
        overlap: {
          exactSymbolCoverage: 0,
          lexicalCoverage: 0.15,
          weightedLexicalCoverage: 0.15,
          exactAsciiMatched: 0,
          stemAsciiMatched: 0,
          onlyGenericHits: false,
        },
      },
    ],
  });
  assert.equal(propDenseBlock.locks.oovLock, true, 'proposal dense dual support must reject single-term match (< 2 matched)');
  assert.equal(propDenseBlock.abstained, true);
});
