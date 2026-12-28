import test from 'node:test';
import assert from 'node:assert/strict';
import { performance } from 'node:perf_hooks';
import {
  UNIT_STATUS,
  extractInformationUnits,
  computeInformationDensity,
  computeDirectedInheritance,
  scoreQueryCoverage,
  deduplicateContextByInheritance,
  auditHuanqiCompression,
  computeUnifiedEchoHuanqiScore,
} from '../src/memory/echo-information-inheritance.mjs';

test('Repeated clauses retain their positions, corrections and unit IDs within a pair', () => {
  const navigation = '引航员在 08:20 出发，值班员在 09:50 出发。';
  const version = 'Switch channel port 6011 -> 6102; queue_delay = 38ms.';
  const notes = 'relay disabled. relay enabled. 步道没有开放。';
  const other = 'C:\\station\\map.txt; ./relay/summary.mjs; call me Rowan.';
  const a = [notes, navigation, version, other, notes, version].join('\n');
  const b = [version, navigation, other, notes, navigation, 'port 6102 -> 6378'].join('\n');
  for (const opts of [{}, { equalWeights: true }, { skipReverse: true }, { maxTextChars: 150 }]) {
    // Text carriers run independent scans. Compare every field of both directions.
    for (const [x, y] of [[a,b],[b,a],[a,a]]) {
      assert.deepEqual(computeDirectedInheritance(x, y, opts),
        computeDirectedInheritance({ text: x }, { content: y }, opts));
    }
  }
  const noDigits = extractInformationUnits('档案室允许出入。档案室禁止出入。');
  assert.ok(noDigits.units.some(u => u.polarity === -1));
  const first = computeDirectedInheritance('port 6102', 'port 6102');
  assert.equal(first.inheritance, 1);
  assert.notEqual(computeDirectedInheritance('port 6102', 'port 6102 -> 6243').inheritance, 1);
});

test('A custom resolver sees complete indexes and independent term arrays even for identical inputs', () => {
  const text = 'src/coast/radio.mjs. port 6767. The winch is disabled.';
  let calls = 0;
  const score = computeDirectedInheritance(text, text, {
    supportResolver(unit, target, index) {
      for (const k of ['byKey','byTypeSubject','bySubject','byType','byTerm','byBasename']) {
        assert.ok(index[k] instanceof Map);
      }
      const counterpart = index.byKey.get(unit.key);
      assert.ok(target.units.includes(counterpart));
      assert.notEqual(unit, counterpart);
      assert.notEqual(unit.terms, counterpart.terms);
      assert.deepEqual(unit.terms, counterpart.terms);
      calls++;
      return { status: UNIT_STATUS.SUPPORTED, support: 1, matchedUnitId: counterpart.id };
    },
  });
  assert.ok(calls > 1);
  assert.equal(score.inheritance, 1);
});

test('Theorem 1 (Directional Asymmetry): exact 10-unit A subset of 100-unit B yields I(A->B)=100% and I(B->A)=10%', () => {
  // Build 100 completely distinct factual natural-language statements
  const statements = Array.from({ length: 100 }, (_, i) => {
    const idx = i + 1;
    return `metric_node_${idx} = ${1000 + idx}ms.`;
  });
  const textA = statements.slice(0, 10).join(' ');
  const textB = statements.join(' ');

  const res = computeDirectedInheritance(textA, textB);

  assert.equal(res.unitCountA, 10);
  assert.equal(res.unitCountB, 100);
  assert.equal(res.inheritance, 1.0, 'I(A -> B) must be 100%');
  assert.equal(res.reverseInheritance, 0.1, 'I(B -> A) must be 10%');
  assert.equal(res.asymmetry, 0.9, 'Asymmetry I(A->B) - I(B->A) must be 0.90');
  assert.equal(res.conflictRate, 0, 'Disjoint extra units must not trigger false conflicts');
  assert.equal(res.conflicts.length, 0);
  assert.equal(res.conservationSum, 1.0);
  // Symmetric cosine similarity is heavily diluted by the 90 extra units (~sqrt(10/100) ~ 0.316)
  assert.ok(res.symmetricCosine < 0.4, `Expected diluted symmetric cosine < 0.4, got ${res.symmetricCosine}`);
  assert.equal(res.symmetricCosine, 0.316228);
  assert.equal(res.symmetricJaccard, 0.1);
  assert.ok(res.inheritance - res.symmetricCosine > 0.6, 'Directed inheritance rescues asymmetric containment');
});

test('Theorem 2 (Weighted Generalization & Partial Support): exact 2/4=50% and weighted sum(w_i * e_i) / sum(w_i)', () => {
  // 2a. Equal-weight 2/4 = 50% exact test
  const fourFacts = [
    { key: 'alpha', type: 'identifier', value: 'alpha' },
    { key: 'beta', type: 'identifier', value: 'beta' },
    { key: 'gamma', type: 'identifier', value: 'gamma' },
    { key: 'delta', type: 'identifier', value: 'delta' },
  ];
  const twoFacts = [fourFacts[0], fourFacts[2]];

  const eqRes = computeDirectedInheritance(fourFacts, twoFacts, { equalWeights: true });
  assert.equal(eqRes.unitCountA, 4);
  assert.equal(eqRes.unitCountB, 2);
  assert.equal(eqRes.inheritance, 0.5, '2/4 equal-weight inheritance must equal 50%');
  assert.equal(eqRes.reverseInheritance, 1.0, 'Reverse 2/2 must equal 100%');
  assert.equal(eqRes.missingRate, 0.5);
  assert.equal(eqRes.conservationSum, 1.0);

  // 2b. Natural-language partial support (0 < e_i < 1):
  //   - file_path full path in A vs basename-only in B -> partial (0.7)
  //   - version v4.3.2 in A vs coarser v4.3 in B -> partial (0.65)
  //   - date 2026-12-18 in A vs exact 2026-12-18 in B -> supported (1.0)
  //   - metric latency = 4ms in A vs absent in B -> missing (0.0)
  const sourceA = 'File /workspace/agent-soul/src/memory/echo-kernel.mjs release v4.3.2 on 2026-12-18 with latency_p95 = 4ms.';
  const targetB = 'File echo-kernel.mjs release v4.3 on 2026-12-18.';
  const weightedRes = computeDirectedInheritance(sourceA, targetB);

  const byType = new Map(weightedRes.unitBreakdown.map((u) => [u.type, u]));
  assert.equal(byType.get('file_path').status, UNIT_STATUS.PARTIAL);
  assert.equal(byType.get('file_path').support, 0.7);
  assert.equal(byType.get('version').status, UNIT_STATUS.PARTIAL);
  assert.equal(byType.get('version').support, 0.65);
  assert.equal(byType.get('date').status, UNIT_STATUS.SUPPORTED);
  assert.equal(byType.get('date').support, 1.0);
  assert.equal(byType.get('metric').status, UNIT_STATUS.MISSING);
  assert.equal(byType.get('metric').support, 0.0);

  // Verify exact mathematical formula: sum(w_i * e_i) / sum(w_i)
  const expectedNumerator = weightedRes.unitBreakdown.reduce((acc, u) => acc + u.weight * u.support, 0);
  const expectedDenominator = weightedRes.unitBreakdown.reduce((acc, u) => acc + u.weight, 0);
  const expectedI = Math.round((expectedNumerator / expectedDenominator) * 1e6) / 1e6;
  assert.equal(weightedRes.inheritance, expectedI);
  assert.ok(weightedRes.inheritance > 0.5 && weightedRes.inheritance < 0.7);
  assert.equal(weightedRes.conservationSum, 1.0);

  // 2c. Direct structured unit weights exact numerical check
  const unitsA = [
    { id: 'u1', key: 'k1', weight: 4.0, value: 'v1' },
    { id: 'u2', key: 'k2', weight: 3.0, value: 'v2' },
    { id: 'u3', key: 'k3', weight: 2.0, value: 'v3' },
    { id: 'u4', key: 'k4', weight: 1.0, value: 'v4' },
  ];
  const unitsB = [
    { id: 'b1', key: 'k1', weight: 4.0, value: 'v1' }, // e = 1.0 -> 4.0
    { id: 'b2', key: 'k2', weight: 3.0, value: 'v2' }, // custom partial e = 0.5 -> 1.5
  ];
  const customRes = computeDirectedInheritance(unitsA, unitsB, {
    supportResolver(uA) {
      if (uA.key === 'k1') return { status: UNIT_STATUS.SUPPORTED, support: 1.0 };
      if (uA.key === 'k2') return { status: UNIT_STATUS.PARTIAL, support: 0.5 };
      if (uA.key === 'k3') return { status: UNIT_STATUS.CONTRADICTED, support: 0.0 };
      return { status: UNIT_STATUS.MISSING, support: 0.0 };
    },
  });
  // (4*1.0 + 3*0.5 + 2*0 + 1*0) / (4 + 3 + 2 + 1) = 5.5 / 10 = 0.55
  assert.equal(customRes.inheritance, 0.55);
  assert.equal(customRes.partialLossRate, 0.15); // 3 * 0.5 / 10
  assert.equal(customRes.conflictRate, 0.2);     // 2 / 10
  assert.equal(customRes.missingRate, 0.1);      // 1 / 10
  assert.equal(customRes.conservationSum, 1.0);

  const informationWeighted = extractInformationUnits([
    { key: 'rare_fact', type: 'identifier', value: 'rare_fact', selfInformation: Math.log(10), structuralEntropy: Math.log(2) },
  ], { weights: { identifier: 2 } });
  const expectedInformationWeight = 2 * (1 + 0.1 * Math.log(10) + 0.1 * Math.log(2));
  assert.ok(Math.abs(informationWeighted.units[0].weight - expectedInformationWeight) < 1e-6);
});

test('Theorem 3 (Independent Conflict/Correction/Supersession): NEVER collapses flips or updates into missing', () => {
  // 3a. Explicit port correction (English arrow & Chinese)
  const portOld = 'port 7310.';
  const portCorrected = 'port 7310 -> changed to 8080.';
  const rPortCorr = computeDirectedInheritance(portOld, portCorrected);
  assert.equal(rPortCorr.inheritance, 0);
  assert.equal(rPortCorr.missingRate, 0, 'Corrected port must NOT be classified as missing');
  assert.equal(rPortCorr.conflictRate, 1.0);
  assert.equal(rPortCorr.conflicts.length, 1);
  assert.equal(rPortCorr.conflicts[0].status, UNIT_STATUS.CORRECTED);
  assert.equal(rPortCorr.conflicts[0].sourceValue, '7310');
  assert.equal(rPortCorr.conflicts[0].targetValue, '8080');
  assert.equal(rPortCorr.C.corrected, 1.0);
  assert.equal(rPortCorr.C.contradicted, 0);
  assert.equal(rPortCorr.C.superseded, 0);
  assert.equal(rPortCorr.C.total, 1.0);

  const rPortZh = computeDirectedInheritance('端口 7310。', '端口从 7310 改为 8080。');
  assert.equal(rPortZh.conflicts.length, 1);
  assert.equal(rPortZh.conflicts[0].status, UNIT_STATUS.CORRECTED);
  assert.equal(rPortZh.conflictRate, 1.0);
  assert.equal(rPortZh.missingRate, 0);

  // 3b. Silent port contradiction (no change cue)
  const rPortContra = computeDirectedInheritance('port 7310.', 'port 9090.');
  assert.equal(rPortContra.conflicts.length, 1);
  assert.equal(rPortContra.conflicts[0].status, UNIT_STATUS.CONTRADICTED);
  assert.equal(rPortContra.conflictRate, 1.0);

  // 3c. Explicit deprecation / supersession: enabled -> disabled / deprecated
  const rSup = computeDirectedInheritance(
    'Hopfield reranker is enabled.',
    'Hopfield reranker: enabled -> disabled / deprecated.',
  );
  assert.equal(rSup.conflicts.length, 1);
  assert.equal(rSup.conflicts[0].status, UNIT_STATUS.SUPERSEDED);
  assert.equal(rSup.conflictRate, 1.0);
  assert.equal(rSup.missingRate, 0);
  assert.equal(rSup.C.superseded, 1.0);
  assert.equal(rSup.C.corrected, 0);

  const rSupZh = computeDirectedInheritance('自动同步已开启。', '自动同步已废弃并停用。');
  assert.ok(rSupZh.conflicts.length >= 1);
  assert.ok(rSupZh.conflicts.every((conflict) => conflict.status === UNIT_STATUS.SUPERSEDED));
  assert.equal(rSupZh.conflictRate, 1.0);

  // 3d. Identity rename: call me Xiaolu -> renamed to Ayao (EN + ZH)
  const rNameEn = computeDirectedInheritance('Call me Xiaolu.', 'call me Xiaolu -> renamed to Ayao.');
  assert.equal(rNameEn.conflicts.length, 1);
  assert.equal(rNameEn.conflicts[0].status, UNIT_STATUS.CORRECTED);
  assert.equal(rNameEn.conflicts[0].sourceValue, 'xiaolu');
  assert.equal(rNameEn.conflicts[0].targetValue, 'ayao');
  assert.equal(rNameEn.missingRate, 0);

  const rNameZh = computeDirectedInheritance('以后叫我小鹿。', '原名小鹿，现改名为阿瑶。');
  assert.equal(rNameZh.conflicts.length, 1);
  assert.equal(rNameZh.conflicts[0].status, UNIT_STATUS.CORRECTED);
  assert.equal(rNameZh.conflicts[0].sourceValue, '小鹿');
  assert.equal(rNameZh.conflicts[0].targetValue, '阿瑶');

  // 3e. Negation rule flip (silent contradiction)
  const rNeg = computeDirectedInheritance(
    'Never swallow errors silently in echo-kernel.mjs.',
    'Allow swallowing errors silently in echo-kernel.mjs.',
  );
  assert.ok(rNeg.conflicts.length >= 1, 'Expected negation flip to be flagged as conflict');
  assert.equal(rNeg.conflicts[0].status, UNIT_STATUS.CONTRADICTED);
});

test('Theorem 4 (Information Density rho(X) & Huanqi Compaction Gate): separates dense facts from filler & catches drops/flips', () => {
  const denseTech = [
    'File src/memory/echo-information-inheritance.mjs v4.3.2 on 2026-12-18.',
    'AgentSoul port 7310, latency_p95 = 4ms, cache enabled.',
  ].join(' ');

  const verboseFiller = [
    '嗯，那个，其实吧，我就是想随便聊聊，说实话大概也就是那么一回事儿，',
    'basically I just really wanted to mention that, you know, generally speaking,',
    'actually it is kind of nice and we should probably maybe look into things anyway,',
    '总而言之换句话说基本上差不多就是这样啦，哈哈哈哈，谢谢大家。',
    'File src/memory/echo-information-inheritance.mjs v4.3.2 on 2026-12-18.',
    'AgentSoul port 7310, latency_p95 = 4ms, cache enabled.',
  ].join(' ');

  const repeatedBloat = `${denseTech} ${denseTech} ${denseTech} ${denseTech}`;

  const dDense = extractInformationUnits(denseTech);
  const dVerbose = extractInformationUnits(verboseFiller);
  const dRepeated = extractInformationUnits(repeatedBloat);

  assert.ok(dDense.density > dVerbose.density * 2.0,
    `Dense technical rho (${dDense.density}) must strongly exceed verbose filler rho (${dVerbose.density})`);
  assert.ok(dDense.density > dRepeated.density * 2.5,
    `Deduplicated unique mass means repeating text 4x must drop rho (${dRepeated.density} vs ${dDense.density})`);

  // 4a. Good Huanqi compaction: distills verboseFiller -> denseTech
  const goodAudit = auditHuanqiCompression(verboseFiller, denseTech);
  assert.equal(goodAudit.pass, true, `Expected good summary to pass, reasons=${goodAudit.reasons}`);
  assert.ok(goodAudit.retention >= 0.85, `Expected high retention, got ${goodAudit.retention}`);
  assert.equal(goodAudit.criticalRetention, 1.0);
  assert.ok(goodAudit.densityGain > 2.0, `Expected strong density gain, got ${goodAudit.densityGain}`);
  assert.ok(goodAudit.netEfficiency > 2.0);
  assert.equal(goodAudit.conflicts.length, 0);
  assert.equal(goodAudit.missingCritical.length, 0);

  // 4b. Bad compaction #1: drops file path & metric
  const droppedSummary = 'Release v4.3.2 on 2026-12-18. AgentSoul port 7310, cache enabled.';
  const dropAudit = auditHuanqiCompression(verboseFiller, droppedSummary);
  assert.equal(dropAudit.pass, false, 'Summary dropping critical file path & metric must fail');
  const droppedTypes = new Set(dropAudit.missingCritical.map((u) => u.type));
  assert.ok(droppedTypes.has('file_path'), 'Must catch dropped file_path');
  assert.ok(droppedTypes.has('metric'), 'Must catch dropped metric');

  // 4c. Bad compaction #2: hallucinated boolean flip (enabled -> disabled)
  const flippedSummary = [
    'File src/memory/echo-information-inheritance.mjs v4.3.2 on 2026-12-18.',
    'AgentSoul port 7310, latency_p95 = 4ms, cache disabled.',
  ].join(' ');
  const flipAudit = auditHuanqiCompression(verboseFiller, flippedSummary);
  assert.equal(flipAudit.pass, false, 'Summary with hallucinated boolean flip must fail');
  assert.ok(flipAudit.conflicts.length >= 1);
  assert.equal(flipAudit.conflicts[0].status, UNIT_STATUS.CONTRADICTED);
  assert.ok(flipAudit.reasons.some((r) => r.startsWith('conflicts_detected:')));
  const negationAudit = auditHuanqiCompression(
    'Never swallow errors silently in echo-kernel.mjs.',
    'Allow swallowing errors silently in echo-kernel.mjs.',
  );
  assert.equal(negationAudit.pass, false);
  assert.ok(negationAudit.conflicts.some((conflict) => conflict.status === UNIT_STATUS.CONTRADICTED));
  assert.ok(dropAudit.restoreRequired.some((u) => u.type === 'file_path'));
  assert.ok(dropAudit.restoreRequired.some((u) => u.type === 'metric'));

  const density = computeInformationDensity(denseTech);
  assert.equal(density.rho, dDense.density);
  assert.equal(density.unitCount, dDense.units.length);
});

test('Unified scoring merges query inheritance once and preserves bitemporal fold vetoes', () => {
  const base = computeUnifiedEchoHuanqiScore({
    query: 'port 7310',
    document: 'AgentSoul port 7310 with latency_p95 = 4ms.',
    graph: { W_j: 0.2, I_j: 0.3, R_j: 0.4 },
  });
  assert.equal(base.graphComponents.queryCoverage, 1);
  assert.equal(base.graphComponents.mergedInheritance, 1);
  assert.equal(base.graphRaw, 1.2);
  assert.equal(base.graphScore, 0.6);
  assert.equal(base.score, 0.6);

  const temporal = computeUnifiedEchoHuanqiScore({
    graph: { W_j: 0.2, I_j: 0.3, R_j: 0.4 },
    temporal: { direction: 'latest', C: { superseded: 0.5 } },
    oldDocument: 'File src/db/echo-hybrid-search.mjs listens on port 7310.',
    newDocument: 'File src/db/echo-hybrid-search.mjs listens on port 7310 with latency_p95 = 4ms.',
  });
  assert.equal(temporal.temporal.C.superseded, 0.5);
  assert.equal(temporal.contextFold.eligible, false,
    'Bitemporal supersession metadata must veto context folding even when text is contained');
  assert.ok(temporal.score < base.score);
});

test('ECHO Retrieval Integration: scoreQueryCoverage rescues short query buried in long passage', () => {
  const query = 'echo-hybrid-search.mjs port 7310 latency_p95 = 4ms';
  const fillerFacts = Array.from({ length: 60 }, (_, i) => `module_aux_${i + 1} = ${200 + i}kb.`).join(' ');
  const longPassage = `${fillerFacts} Production notes: src/db/echo-hybrid-search.mjs serves on port 7310 with latency_p95 = 4ms. ${fillerFacts}`;

  const score = scoreQueryCoverage(query, longPassage);
  assert.equal(score.coverage, 1.0, 'All query units are contained in long passage -> coverage = 100%');
  assert.ok(score.symmetricCosine < 0.35, `Symmetric cosine should be diluted (<0.35), got ${score.symmetricCosine}`);
  assert.ok(score.asymmetryRescueGain > 0.65, `Expected huge asymmetry rescue gain, got ${score.asymmetryRescueGain}`);
  assert.equal(score.effectiveScore, 1.0);
  assert.equal(score.hasConflicts, false);

  // Conflict-aware query check: query asks about old port 7310, doc says changed to 8080
  const updatedDoc = `${fillerFacts} Changelog: port 7310 -> changed to 8080 in src/db/echo-hybrid-search.mjs.`;
  const conflictScore = scoreQueryCoverage('echo-hybrid-search.mjs port 7310', updatedDoc);
  assert.equal(conflictScore.hasConflicts, true);
  assert.equal(conflictScore.hasSupersessionOrCorrection, true);
  assert.equal(conflictScore.conflicts[0].status, UNIT_STATUS.CORRECTED);
});

test('Context Packing Integration: deduplicateContextByInheritance folds subsumed duplicates but preserves conflicts/supersessions', () => {
  const passages = [
    {
      id: 'p_old_dup',
      ts: 1000,
      text: 'File src/memory/echo-kernel.mjs listens on port 7310.',
    },
    {
      id: 'p_new_superset',
      ts: 2000,
      text: 'File src/memory/echo-kernel.mjs listens on port 7310 with latency_p95 = 4ms and v4.3.2.',
    },
    {
      id: 'p_old_name',
      ts: 1500,
      text: 'Call me Xiaolu.',
    },
    {
      id: 'p_new_rename',
      ts: 3000,
      text: 'call me Xiaolu -> renamed to Ayao.',
    },
  ];

  const dedup = deduplicateContextByInheritance(passages, { threshold: 0.85 });

  // p_old_dup should be folded into p_new_superset (zero conflicts, I = 1.0)
  assert.equal(dedup.folded.length, 1);
  assert.equal(dedup.folded[0].foldedId, 'p_old_dup');
  assert.equal(dedup.folded[0].intoId, 'p_new_superset');
  assert.equal(dedup.folded[0].inheritance, 1.0);

  // p_old_name & p_new_rename MUST BOTH be kept because of correction conflict!
  const keptIds = new Set(dedup.kept.map((k) => k.id));
  assert.equal(keptIds.has('p_old_dup'), false);
  assert.equal(keptIds.has('p_new_superset'), true);
  assert.equal(keptIds.has('p_old_name'), true, 'Conflicting/superseded old record must NOT be silently folded');
  assert.equal(keptIds.has('p_new_rename'), true);

  const supersetEntry = dedup.kept.find((k) => k.id === 'p_new_superset');
  assert.deepEqual(supersetEntry.foldedIds, ['p_old_dup']);

  // Supersession chain metadata must be preserved
  assert.equal(dedup.supersessionChains.length, 1);
  assert.equal(dedup.supersessionChains[0].oldId, 'p_old_name');
  assert.equal(dedup.supersessionChains[0].newId, 'p_new_rename');
  assert.equal(dedup.supersessionChains[0].relation, UNIT_STATUS.CORRECTED);

  const bitemporal = deduplicateContextByInheritance([
    { id: 'old-row', ts: 1000, superseded: true, supersededBy: 'new-row', text: 'Cache remains enabled.' },
    { id: 'new-row', ts: 2000, supersedesId: 'old-row', text: 'Cache remains enabled with latency_p95 = 4ms.' },
  ]);
  assert.equal(bitemporal.kept.length, 2);
  assert.equal(bitemporal.folded.length, 0);
  assert.equal(bitemporal.supersessionChains[0].relation, UNIT_STATUS.SUPERSEDED);
});

test('Edge Cases & Performance Benchmark: finite outputs on degenerate inputs and < 5ms per typical ECHO pair', (t) => {
  // Degenerate / empty / null / punctuation inputs
  for (const bad of ['', '   ', null, undefined, '。。。!!!???']) {
    const r = computeDirectedInheritance(bad, 'port 7310');
    assert.equal(r.inheritance, 0);
    assert.ok(Number.isFinite(r.densityA) && Number.isFinite(r.densityB));
    assert.ok(Number.isFinite(r.conflictRate));
  }

  const noiseDensity = computeInformationDensity('!@#$%^&*()!!!???');
  assert.equal(noiseDensity.density, 0);
  assert.ok(Number.isFinite(noiseDensity.rho));

  const oversized = extractInformationUnits('metric_pressure = 7ms. '.repeat(9000), { maxTextChars: 10_000 });
  assert.ok(Number.isFinite(oversized.density));
  assert.ok(Number.isFinite(oversized.estimatedTokens));
  assert.ok(oversized.estimatedTokens <= 10_000);

  const allConflict = computeDirectedInheritance(
    [{ key: 'metric:pressure', type: 'metric', subject: 'pressure', value: '7', weight: 1 }],
    [{ key: 'metric:pressure', type: 'metric', subject: 'pressure', value: '9', weight: 1 }],
    { supportResolver: () => ({ status: UNIT_STATUS.CONTRADICTED, support: 0 }) },
  );
  assert.equal(allConflict.inheritance, 0);
  assert.equal(allConflict.missingRate, 0);
  assert.equal(allConflict.C.contradicted, 1);
  assert.equal(allConflict.conservationSum, 1);

  // Typical bilingual ECHO window (~700 chars each)
  const windowA = [
    '在 2026-12-18 的 AgentSoul v4.3.2 架构评审中，确定了核心文件路径 /workspace/agent-soul/src/db/echo-hybrid-search.mjs。',
    '服务监听端口 7310，延迟要求 latency_p95 < 5ms，默认开启 Hopfield 检索开关，禁止静默吞错。',
    '换气压缩门牌 v4log:sess_99#seq=12-40 必须完整保留，budget = 1200tokens，retention >= 0.85。',
    '此外，所有双时态废止链必须通过 computeBitemporalConflictProvenance 进行确定性校验。',
  ].join('\n');

  const windowB = [
    windowA,
    "Additional packed evidence: metric_ingest = 13ms, retry_budget = 4, owner = graph-runtime.",
    "The wider window also preserves v4log:session_204#seq=81-96 and a 2026-12-17 audit marker.",
  ].join(String.fromCharCode(10));

  // Warm up JIT
  for (let i = 0; i < 10; i++) computeDirectedInheritance(windowA, windowB);

  const iterations = 100;
  const t0 = performance.now();
  let lastRes = null;
  for (let i = 0; i < iterations; i++) {
    lastRes = computeDirectedInheritance(windowA, windowB);
  }
  const elapsedMs = performance.now() - t0;
  const avgMs = elapsedMs / iterations;

  assert.ok(lastRes.inheritance >= 0.85, `Expected high inheritance on real ECHO window, got ${lastRes.inheritance}`);
  assert.ok(avgMs < 5.0, `Expected < 5ms per pair, measured ${avgMs.toFixed(3)}ms`);
  t.diagnostic(`directed comparison average ${avgMs.toFixed(3)}ms over ${iterations} iterations (${elapsedMs.toFixed(2)}ms total)`);
});
