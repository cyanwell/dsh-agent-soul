import test from 'node:test';
import assert from 'node:assert/strict';
import { performance } from 'node:perf_hooks';
import {
  createStructuralBm25fIndex,
  extractDocumentStructuralFields,
  extractFormulasFromMarkdown,
  extractScopedCitations,
  extractTableStructKeys,
  isSameCitationScope,
  parseFormulaDualChannel,
  reconstructOrderBeam2Opt,
} from '../src/db/echo-structural-anchors.mjs';
import { deterministicShuffle, kendallTau } from '../benchmarks/v4/v4-utils.mjs';

test('parseFormulaDualChannel preserves exact variables/subscripts while producing alpha-renamed AST skeletons', () => {
  const f1 = parseFormulaDualChannel('\\displaystyle \\mathcal{L}(\\theta) = \\sum_{i=1}^{N} \\alpha_i \\cdot \\ell\\left(y_i, \\hat{y}_i\\right)\\,');
  const f2 = parseFormulaDualChannel('J(\\phi) = \\sum_{k=1}^{M} w_k \\cdot g(z_k, \\hat{z}_k)');
  const fSame = parseFormulaDualChannel('\\mathcal{L}(\\theta)=\\sum_{i=1}^{N}\\alpha_i\\cdot\\ell(y_i,\\hat{y}_i)');

  // Channel 1: cosmetic whitespace & \left/\right/\,/\displaystyle normalized, variables/subscripts preserved
  assert.equal(f1.rawCanonical, fSame.rawCanonical);
  assert.ok(f1.rawCanonical.includes('\\mathcal{L}(\\theta)'));
  assert.ok(f1.rawCanonical.includes('\\sum_{i=1}^{N}'));
  assert.ok(f1.rawTokens.includes('f_atom:y_i'));
  assert.ok(f1.rawTokens.includes('f_cmd:\\sum'));
  assert.notEqual(f1.rawCanonical, f2.rawCanonical);

  // Channel 2: alpha-renaming produces identical structural skeleton for structurally isomorphic formulas
  assert.equal(f1.astSkeleton.alphaPattern, f2.astSkeleton.alphaPattern);
  assert.deepEqual(f1.astSkeleton.operators, f2.astSkeleton.operators);
  assert.equal(f1.astSkeleton.depths.sub >= 1, true);
  assert.equal(f1.astSkeleton.depths.sup >= 1, true);
  assert.ok(f1.astSkeleton.alphaPattern.includes('V0'));
  assert.ok(f1.astSkeleton.alphaPattern.includes('\\sum'));

  // \mathrm / \text unwrapping preserves symbol identity
  const fText = parseFormulaDualChannel('\\text{score}(q, d) = \\mathrm{IDF}(q) \\; + \\! \\frac{a_1}{b_1}');
  assert.equal(fText.rawCanonical, 'score(q,d)=IDF(q)+\\frac{a_1}{b_1}');
  assert.ok(fText.astSkeleton.operators.includes('\\frac'));
});

test('extractFormulasFromMarkdown extracts block, inline, bracket, paren, and bare math while ignoring prices/prose', () => {
  const md = [
    'The cloud bill was $120 per month for normal text.',
    'Block dollar: $$E = m c^2 + \\sqrt{p^2}$$',
    'Block bracket: \\[ \\nabla \\cdot E = \\frac{\\rho}{\\epsilon_0} \\]',
    'Inline dollar: $t_q > t_N$ and inline paren: \\(P_{ij} = \\frac{K_{ij}}{Z_i}\\).',
    'Bare assignment in prose: we set a_i = b_i + 1 and constraint K = V for key-value lookup.',
  ].join('\n');

  const extracted = extractFormulasFromMarkdown(md);
  const canons = extracted.map((f) => f.rawCanonical);

  assert.ok(canons.some((c) => c.includes('E=mc^2')));
  assert.ok(canons.some((c) => c.includes('\\nabla\\cdotE')));
  assert.ok(canons.some((c) => c === 't_q>t_N'));
  assert.ok(canons.some((c) => c.includes('P_{ij}=\\frac{K_{ij}}{Z_i}')));
  assert.ok(canons.some((c) => c === 'a_i=b_i+1'));
  assert.ok(canons.some((c) => c === 'K=V'));
  assert.equal(canons.some((c) => c.includes('120')), false, 'Must not treat currency "$120" as a formula');
});

test('extractTableStructKeys extracts stable (header, rowLabel, cellValue, unit, sourceId) keys without flattening loss', () => {
  const md = [
    'Table 2: Latency and accuracy across retrieval configurations.',
    '| Method | Recall@5 | P95 Latency | Throughput |',
    '| --- | :---: | ---: | ---: |',
    '| BM25-Flat | 61.2% | 14.5 ms | 1200 tok/s |',
    '| Struct-BM25F | 93.8% | 11.2 ms | 1450 tok/s |',
  ].join('\n');

  const keys = extractTableStructKeys(md, 'bench-src');
  assert.equal(keys.length, 6);

  const recallRow = keys.find((k) => k.rowLabel === 'Struct-BM25F' && k.header === 'Recall@5');
  assert.ok(recallRow);
  assert.equal(recallRow.cellValue, '93.8');
  assert.equal(recallRow.unit, '%');
  assert.equal(recallRow.sourceId, 'bench-src');
  assert.equal(recallRow.tableLabel, 'Table 2');

  const latRow = keys.find((k) => k.rowLabel === 'BM25-Flat' && k.header === 'P95 Latency');
  assert.ok(latRow);
  assert.equal(latRow.cellValue, '14.5');
  assert.equal(latRow.unit, 'ms');
});

test('extractScopedCitations enforces same-document (sourceId, documentId) barrier with zero cross-doc bleed', () => {
  const docAText = [
    'As proven in Section 4.2 and summarized in Table 1, Eq. (2) improves convergence [12] and [1, 2].',
    'Prior work (Vaswani et al., 2017) and Smith et al. (2024) established attention scaling.',
    '[12] K. Author. Efficient Indexing. 2024.',
  ].join('\n');
  const docBText = 'In Section 4.2 and Table 1, Eq. (2) cites a completely unrelated source [12].';

  const citesA = extractScopedCitations(docAText, { sourceId: 'pool-1', documentId: 'doc-A' });
  const citesB = extractScopedCitations(docBText, { sourceId: 'pool-1', documentId: 'doc-B' });

  const keysA = new Set(citesA.map((c) => c.citationKey));
  assert.ok(keysA.has('ref:sec:4.2'));
  assert.ok(keysA.has('ref:tab:1'));
  assert.ok(keysA.has('ref:eq:2'));
  assert.ok(keysA.has('cite:num:12'));
  assert.ok(keysA.has('cite:num:1'));
  assert.ok(keysA.has('cite:num:2'));
  assert.ok(keysA.has('cite:auth:vaswani_2017'));
  assert.ok(keysA.has('cite:auth:smith_2024'));
  assert.ok(citesA.some((c) => c.citationKey === 'cite:num:12' && c.role === 'bibliography'));

  // Scoped keys for identical citation tokens in different documents MUST NEVER collide
  const scopedA = new Set(citesA.map((c) => c.scopedKey));
  const scopedB = new Set(citesB.map((c) => c.scopedKey));
  for (const sk of scopedA) {
    assert.equal(scopedB.has(sk), false, `Cross-document citation collision on ${sk}`);
  }

  // Dual-empty scopes MUST NEVER match
  assert.equal(isSameCitationScope({ sourceId: '', documentId: '' }, { sourceId: '', documentId: '' }), false);
  assert.equal(isSameCitationScope({ sourceId: 'pool-1', documentId: 'doc-A' }, { sourceId: 'pool-1', documentId: 'doc-A' }), true);
  assert.equal(isSameCitationScope({ sourceId: 'pool-1', documentId: 'doc-A' }, { sourceId: 'pool-1', documentId: 'doc-B' }), false);
});

test('createStructuralBm25fIndex ranks exact formula above skeleton-only, enforces citation scope, and balances multi-anchor queries', () => {
  const docs = [
    {
      id: 'exact-eq',
      sourceId: 'src1',
      documentId: 'paper-X',
      text: '## 3.1 Objective\nWe minimize $$\\mathcal{L}(\\theta) = \\sum_{i=1}^{N} \\alpha_i \\cdot \\ell(y_i, \\hat{y}_i)$$ directly.',
    },
    {
      id: 'isomorphic-eq',
      sourceId: 'src1',
      documentId: 'paper-X',
      text: '## 3.2 Alternative\nAn isomorphic loss is $$J(\\phi) = \\sum_{k=1}^{M} w_k \\cdot g(z_k, \\hat{z}_k)$$ over batches.',
    },
    {
      id: 'cite-doc-x',
      sourceId: 'src1',
      documentId: 'paper-X',
      text: '## 1 Introduction\nOur key mechanism is detailed in Section 4.2 and compared against [12] in Table 1.',
    },
    {
      id: 'cite-doc-y-distractor',
      sourceId: 'src1',
      documentId: 'paper-Y',
      text: '## 1 Introduction\nUnrelated paper also mentions Section 4.2 and [12] in Table 1 repeatedly: Section 4.2, Table 1, [12].',
    },
    {
      id: 'sec-abstract',
      sourceId: 'src1',
      documentId: 'paper-X',
      text: '## Abstract\nCompact summary of memory indexing and retrieval.',
    },
    {
      id: 'sec-conclusion',
      sourceId: 'src1',
      documentId: 'paper-X',
      text: '## 6 Conclusion\nClosing remarks summarizing memory indexing gains.',
    },
  ];

  const fields = extractDocumentStructuralFields(docs[0]);
  assert.ok(fields.fields.formulas_raw.length > 0);
  assert.ok(fields.fields.formulas_skeleton.length > 0);

  const index = createStructuralBm25fIndex(docs);

  // 1. Exact formula strictly outranks alpha-isomorphic skeleton match; skeleton match still recalled
  const eqHits = index.scoreQuery('$$\\mathcal{L}(\\theta) = \\sum_{i=1}^{N} \\alpha_i \\cdot \\ell(y_i, \\hat{y}_i)$$', {
    sourceId: 'src1',
    documentId: 'paper-X',
    limit: 5,
  });
  assert.equal(eqHits[0].id, 'exact-eq');
  assert.ok(eqHits.some((h) => h.id === 'isomorphic-eq'), 'Skeleton channel should recall structurally isomorphic formula');
  assert.ok(eqHits[0].score > eqHits.find((h) => h.id === 'isomorphic-eq').score, 'Exact match MUST dominate skeleton-only match');

  // 2. Scoped citation barrier blocks cross-document paper-Y bleed even when paper-Y repeats the citation
  const citeHits = index.scoreQuery('Section 4.2 [12] Table 1', {
    sourceId: 'src1',
    documentId: 'paper-X',
    enforceScopeBarrier: true,
    strictDocumentFilter: true,
    limit: 5,
  });
  assert.equal(citeHits[0].id, 'cite-doc-x');
  assert.equal(citeHits.some((h) => h.id === 'cite-doc-y-distractor'), false, 'Cross-document distractor must be blocked');

  // 3. Multi-anchor cross-section query surfaces BOTH Abstract and 6 Conclusion in top-2
  const multiHits = index.scoreQuery('Abstract 6 Conclusion memory indexing', {
    sourceId: 'src1',
    documentId: 'paper-X',
    strictDocumentFilter: true,
    multiAnchor: true,
    limit: 2,
  });
  const top2Ids = new Set(multiHits.map((h) => h.id));
  assert.ok(top2Ids.has('sec-abstract'), 'Multi-anchor query must cover Abstract');
  assert.ok(top2Ids.has('sec-conclusion'), 'Multi-anchor query must cover 6 Conclusion');
});

test('reconstructOrderBeam2Opt reconstructs heading-less shuffled documents significantly better than random and ignores decoy chunkOrd', () => {
  // Completely heading-less 8-fragment technical document relying ONLY on:
  // acronym introduction -> reuse, numbered tables/steps, explicit back-reference, and tail-to-head lexical continuity.
  const goldFragments = [
    {
      id: 'frag-0',
      chunkOrd: 999, // Deliberate misleading decoy — MUST be completely ignored!
      text: 'In this paper we introduce Adaptive Spectral Routing (ASR) to stabilize sparse retrieval pipelines. Our initial step defines the token budget ledger.',
    },
    {
      id: 'frag-1',
      chunkOrd: 777,
      text: 'The token budget ledger tracks active pages using hysteresis thresholds. Step 1 initializes the cold-page queue and assigns base weights.',
    },
    {
      id: 'frag-2',
      chunkOrd: 555,
      text: 'Step 2 propagates ASR scores along acyclic dependency edges while pruning redundant neighbors. We refer to this sparse graph filter as GraphPrune.',
    },
    {
      id: 'frag-3',
      chunkOrd: 333,
      text: 'Step 3 evaluates GraphPrune on synthetic stress benchmarks and logs precision in Table 1 below. Specifically, we compare latency across shard sizes.',
    },
    {
      id: 'frag-4',
      chunkOrd: 111,
      text: 'Table 1: Shard latency comparison for ASR and GraphPrune.\n| Shards | ASR Latency | Recall |\n| --- | --- | --- |\n| 4 | 3.1 ms | 94.2% |',
    },
    {
      id: 'frag-5',
      chunkOrd: 222,
      text: 'Following the shard latency results, we next inspect memory footprint in Table 2. Moreover, ASR remains bounded under cache pressure.',
    },
    {
      id: 'frag-6',
      chunkOrd: 444,
      text: 'Table 2: Memory footprint of ASR under sustained cache pressure.\n| Mode | Peak RAM | Churn |\n| --- | --- | --- |\n| ASR-Hysteresis | 42 MB | 1.2% |',
    },
    {
      id: 'frag-7',
      chunkOrd: 0,
      text: 'In summary, ASR with GraphPrune achieves low peak RAM and minimal churn without sacrificing recall. Ultimately, these bounds generalize to arbitrary graphs.',
    },
  ];

  const goldIds = goldFragments.map((f) => f.id);
  const shuffled = deterministicShuffle(goldFragments, 2026);
  const shuffledTau = kendallTau(shuffled.map((f) => f.id), goldIds);

  const t0 = performance.now();
  const res = reconstructOrderBeam2Opt(shuffled, { beamWidth: 8 });
  const elapsedMs = performance.now() - t0;

  const predTau = kendallTau(res.orderedIds, goldIds);
  assert.equal(res.orderedIds.length, goldIds.length);
  assert.equal(res.violatedHardConstraints, 0, 'Must satisfy all acyclic hard constraints');
  assert.ok(predTau.tau > shuffledTau.tau + 0.35, `Expected large Kendall-tau gain: pred=${predTau.tau}, shuffled=${shuffledTau.tau}`);
  assert.ok(predTau.normalized >= 0.85, `Expected heading-less reconstruction normalized tau >= 0.85, got ${predTau.normalized} (order=${JSON.stringify(res.orderedIds)})`);
  assert.ok(elapsedMs < 200, `Expected millisecond-grade runtime, got ${elapsedMs.toFixed(2)}ms`);

  // Verify it truly ignored decoy chunkOrd (if it used chunkOrd, frag-7 would be first and frag-0 last -> tau < 0)
  assert.notEqual(res.orderedIds[0], 'frag-7', 'Must NOT use decoy chunkOrd=0');
});

test('reconstructOrderBeam2Opt handles cyclic references gracefully and completes n=40 in milliseconds', () => {
  const fragments = [];
  for (let i = 1; i <= 40; i += 1) {
    const sec = Math.ceil(i / 4);
    const sub = ((i - 1) % 4) + 1;
    // Inject deliberate mutual cross-references to verify cycle safety
    const refTarget = sec < 10 ? sec + 1 : 1;
    fragments.push({
      id: `p-${i}`,
      text: `## ${sec}.${sub} Topic ${sec}.${sub}\nAs discussed in Section ${refTarget}, concept_${i} builds on concept_${Math.max(1, i - 1)} and transitions to concept_${i + 1}.`,
    });
  }
  const goldIds = fragments.map((f) => f.id);
  const shuffled = deterministicShuffle(fragments, 99);

  const t0 = performance.now();
  const res = reconstructOrderBeam2Opt(shuffled, { beamWidth: 8 });
  const elapsedMs = performance.now() - t0;

  const tau = kendallTau(res.orderedIds, goldIds);
  assert.equal(res.orderedIds.length, 40);
  assert.equal(res.violatedHardConstraints, 0);
  assert.equal(tau.normalized, 1, `Expected exact order recovery for 40 numbered subsections, got ${tau.normalized}`);
  assert.ok(elapsedMs < 500, `Expected fast O(B_w * n^2) execution for n=40, got ${elapsedMs.toFixed(2)}ms`);
});
