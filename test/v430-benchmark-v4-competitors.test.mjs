import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {
  DEFAULT_CORPUS_ROOT,
  chainTokensEqual,
  normChainToken,
} from '../benchmarks/v4/v4-utils.mjs';
import {
  COMPETITOR_ARMS,
  buildFourTuple,
  normalizeArmId,
  parseArmsOption,
  parseTracksOption,
  probePythonEnvironment,
  runPythonBridge,
  verifyCompetitorReportInvariants,
} from '../benchmarks/v4/competitors/arm-registry.mjs';
import {
  alignAndVerifyBridgeResults,
  gradeT3ChainQuestion,
  gradeT4Golden80,
  gradeT6Structured54,
} from '../benchmarks/v4/competitors/track-runners.mjs';
import {
  parseCompetitorCliArgs,
  runV4CompetitorsBenchmark,
  formatCompetitorReport,
} from '../benchmarks/v4/run-v4-competitors.mjs';

test('CLI & arm registry parse tracks, aliases, and reject unknown arms/tracks', () => {
  assert.deepEqual(parseTracksOption('t3,t4,t6'), ['t3', 't4', 't6']);
  assert.deepEqual(parseTracksOption('T6,t3,t6'), ['t6', 't3']);
  assert.throws(() => parseTracksOption('t99'), /Unsupported offline track/);

  assert.equal(normalizeArmId('echo'), 'echo_v43');
  assert.equal(normalizeArmId('mem0'), 'mem0_local');
  assert.equal(normalizeArmId('hybrid-rrf'), 'hybrid_rrf');
  assert.deepEqual(
    parseArmsOption('bm25,dense,hybrid_rrf,mem0_local,sliding_window,echo'),
    ['bm25', 'dense', 'hybrid_rrf', 'mem0_local', 'sliding_window', 'echo_v43'],
  );
  assert.throws(() => parseArmsOption('bm25,nonexistent_arm'), /Unknown competitor arm/);

  const tmpOutPath = path.join(DEFAULT_CORPUS_ROOT, 'reports', 'tmp-check.json');
  const cli = parseCompetitorCliArgs([
    '--tracks=t4,t6',
    '--arms=bm25,mem0_local,echo_v43',
    '--embedder=deterministic',
    `--out=${tmpOutPath}`,
  ]);
  assert.deepEqual(cli.tracks, ['t4', 't6']);
  assert.deepEqual(cli.arms, ['bm25', 'mem0_local', 'echo_v43']);
  assert.equal(cli.embedderMode, 'deterministic');

  // Honest offline protocol disclosure for mem0_local
  assert.equal(COMPETITOR_ARMS.mem0_local.offlineMode, 'local_offline_infer_false');
  assert.match(COMPETITOR_ARMS.mem0_local.protocolDisclosure, /requires_llm_key/);
});

test('Four-tuple & anti-cheat invariant gate blocks cross-track averages, missing tuples, hash drift, and path leaks', () => {
  const ts = '2026-12-16T15:00:00.000Z';
  const hash = 'a'.repeat(64);
  const validArmFt = buildFourTuple({
    corpusHash: hash,
    trackId: 'T4_Local_Governance_80',
    denominator: 80,
    armId: 'bm25',
    judgeProtocol: 'golden80_5cat_deterministic',
    timestamp: ts,
    costAndLatency: { topK: 10, p95LatencyMs: 1.2 },
  });

  const baseReport = {
    protocolRules: {
      forbidCrossTrackArithmeticMean: true,
      forbidLocomoCorePlusCat5Sum: true,
    },
    fourTuple: {
      corpusHash: hash,
      judgeProtocol: 'mechanical_zero_llm',
      retrievalProtocol: 'same_ruler',
      timestamp: ts,
    },
    tracks: {
      T4_Local_Governance_80: {
        denominator: 80,
        arms: {
          bm25: { denominator: 80, fourTuple: validArmFt },
        },
      },
    },
  };

  assert.equal(verifyCompetitorReportInvariants(baseReport).ok, true);

  // Reject forbidden cross-track arithmetic average (both top-level AND nested anywhere in tree, P1-16)
  const withAvg = { ...baseReport, crossTrackMean: 0.75 };
  const rAvg = verifyCompetitorReportInvariants(withAvg);
  assert.equal(rAvg.ok, false);
  assert.ok(rAvg.errors.some((e) => e.includes('Cross-track arithmetic average')));

  const withNestedAvg = structuredClone(baseReport);
  withNestedAvg.tracks.T4_Local_Governance_80.summary = { overallAverage: 0.88 };
  const rNestedAvg = verifyCompetitorReportInvariants(withNestedAvg);
  assert.equal(rNestedAvg.ok, false);
  assert.ok(rNestedAvg.errors.some((e) => e.includes('overallAverage')));

  // Reject missing forbidLocomoCorePlusCat5Sum (P1-16)
  const missingLocomoRule = structuredClone(baseReport);
  missingLocomoRule.protocolRules.forbidLocomoCorePlusCat5Sum = false;
  assert.equal(verifyCompetitorReportInvariants(missingLocomoRule).ok, false);

  // Reject corpusHash drift inside arm
  const withDrift = structuredClone(baseReport);
  withDrift.tracks.T4_Local_Governance_80.arms.bm25.fourTuple.corpusHash = 'b'.repeat(64);
  const rDrift = verifyCompetitorReportInvariants(withDrift);
  assert.equal(rDrift.ok, false);
  assert.ok(rDrift.errors.some((e) => e.includes('corpusHash mismatch')));

  // Reject local path leak in report payload (both backslash and forward-slash) & ensure error does NOT echo sensitive text
  const withLeak = structuredClone(baseReport);
  withLeak.leakedNote = ['C:', 'Users', 'private_sample', 'secret', 'data.json'].join('\\');
  const rLeak = verifyCompetitorReportInvariants(withLeak);
  assert.equal(rLeak.ok, false);
  assert.ok(rLeak.errors.some((e) => e.includes('Privacy/local-path leak')));
  assert.equal(rLeak.errors.join(' ').includes('private_sample'), false, 'Error message must not echo sensitive path');
});

test('P0-12 & P0-13: T3 Chinese normalization preserves CJK, blocks empty matches, and rejects cross-doc seq collision', () => {
  // P0-12 counterexamples
  assert.equal(normChainToken('代码评审意见'), '代码评审意见');
  assert.equal(chainTokensEqual('代码评审意见', '完全错误'), false);
  assert.equal(chainTokensEqual('代码评审意见', '代码评审意见'), true);
  assert.equal(chainTokensEqual('', ''), false);
  assert.equal(chainTokensEqual('!!!', '???'), false);

  const reasonQ = {
    id: 'T3-TEST-REASON',
    category: '缘由',
    doc: '猎户项目',
    docId: 'A1',
    subject: '猎户项目',
    slot: '函数签名',
    question: '猎户项目 的函数签名为什么在第 39 次提交被修改？',
    answer: { value: '代码评审意见', state: 'active', at_seq: 39 },
  };
  const wrongReasonRes = gradeT3ChainQuestion(reasonQ, [
    { doc: '猎户项目', cid: '猎户项目#39', seq: 39, text: '猎户项目 的函数签名调整为 sync(key)，起因是完全错误。' },
  ]);
  assert.equal(wrongReasonRes.evidenceHit, true);
  assert.equal(wrongReasonRes.mechanicalCorrect, false, 'Wrong Chinese reason must NEVER grade true');

  const rightReasonRes = gradeT3ChainQuestion(reasonQ, [
    { doc: '猎户项目', cid: '猎户项目#39', seq: 39, text: '猎户项目 的函数签名调整为 sync(key)，起因是代码评审意见。' },
  ]);
  assert.equal(rightReasonRes.evidenceHit, true);
  assert.equal(rightReasonRes.mechanicalCorrect, true);

  // P0-13 counterexample: asking 猎户项目 seq=1, returning ONLY 流明项目 seq=1 MUST fail evidenceHit & mechanicalCorrect!
  const crossDocQ = {
    id: 'T3-TEST-CROSSDOC',
    category: '历史',
    doc: '猎户项目',
    docId: 'A1',
    subject: '猎户项目',
    slot: '依赖名',
    question: '在第 1 次提交时，猎户项目 的依赖名是什么值？',
    answer: { value: 'redis', state: 'active', at_seq: 1 },
  };
  const crossDocRes = gradeT3ChainQuestion(crossDocQ, [
    { doc: '流明项目', cid: '流明项目#1', seq: 1, text: '流明项目 的依赖名首次确立为 redis。' },
  ]);
  assert.equal(crossDocRes.evidenceHit, false, 'Cross-document seq=1 collision MUST return evidenceHit === false');
  assert.equal(crossDocRes.mechanicalCorrect, false, 'Cross-document seq=1 collision MUST return mechanicalCorrect === false');
});

test('P1-14, P1-17, P1-18: D1 reversed order fails, missing bridge queryId throws, and abstention Recall/Precision are separated', () => {
  // P1-14 counterexample: D1 reversed order (100% recall, tau=-1) MUST fail
  const ptrMap = new Map([
    ['log:p#seq=1', { chunkId: 'p#c001', paperId: '2410.10813v2' }],
    ['log:p#seq=2', { chunkId: 'p#c002', paperId: '2410.10813v2' }],
    ['log:p#seq=3', { chunkId: 'p#c003', paperId: '2410.10813v2' }],
  ]);
  const d1Q = [{
    id: 'T6-D1-TEST',
    dimension: 'D1_section_reorder',
    paperId: '2410.10813v2',
    expectedChunkIds: ['p#c001', 'p#c002', 'p#c003'],
    shouldAbstain: false,
  }];
  const reversedD1 = gradeT6Structured54(d1Q, [{
    items: [
      { ptr: 'log:p#seq=3', text: 'chunk 3' },
      { ptr: 'log:p#seq=2', text: 'chunk 2' },
      { ptr: 'log:p#seq=1', text: 'chunk 1' },
    ],
    abstained: false,
  }], ptrMap);
  assert.equal(reversedD1.overallPassRate, 0, 'D1 reversed order MUST fail even with 100% recall');

  const orderedD1 = gradeT6Structured54(d1Q, [{
    items: [
      { ptr: 'log:p#seq=1', text: 'chunk 1' },
      { ptr: 'log:p#seq=2', text: 'chunk 2' },
      { ptr: 'log:p#seq=3', text: 'chunk 3' },
    ],
    abstained: false,
  }], ptrMap);
  assert.equal(orderedD1.overallPassRate, 1);

  // P1-17 counterexample: missing/duplicate/extra queryId MUST throw (never synthesize abstained=true)
  assert.throws(
    () => alignAndVerifyBridgeResults('bm25', ['q1', 'q2'], [{ queryId: 'q1', hits: [], abstained: false }]),
    /queryId mismatch/,
  );
  assert.throws(
    () => alignAndVerifyBridgeResults('bm25', ['q1', 'q2'], [
      { queryId: 'q1', hits: [], abstained: false },
      { queryId: 'q1', hits: [], abstained: false },
    ]),
    /duplicate queryId/,
  );

  // P1-18 counterexample: separate abstentionRecall (TP/(TP+FN)) vs true abstentionPrecision (TP/(TP+FP)) with null on zero denom
  const t4Qs = [
    { id: 'pos1', category: 'exact_symbol', expectedIds: ['d1'], shouldAbstain: false },
    { id: 'pos2', category: 'exact_symbol', expectedIds: ['d2'], shouldAbstain: false },
    { id: 'neg1', category: 'negative_abstain', expectedIds: [], shouldAbstain: true },
    { id: 'neg2', category: 'negative_abstain', expectedIds: [], shouldAbstain: true },
  ];
  // 0 abstentions total -> TP=0, FP=0, FN=2 -> recall=0, precision=null!
  const zeroAbs = gradeT4Golden80(t4Qs, [
    { hits: [{ id: 'd1' }], abstained: false, latencyMs: 1 },
    { hits: [{ id: 'd2' }], abstained: false, latencyMs: 1 },
    { hits: [{ id: 'd1' }], abstained: false, latencyMs: 1 },
    { hits: [{ id: 'd2' }], abstained: false, latencyMs: 1 },
  ], ['exact_symbol', 'negative_abstain']);
  assert.equal(zeroAbs.metrics.abstentionRecall, 0);
  assert.equal(zeroAbs.metrics.abstentionPrecision, null, 'Zero TP+FP denominator MUST report abstentionPrecision === null');

  // TP=1, FP=1, FN=1 -> recall=0.5, precision=0.5
  const mixedAbs = gradeT4Golden80(t4Qs, [
    { hits: [], abstained: true, latencyMs: 1 }, // FP
    { hits: [{ id: 'd2' }], abstained: false, latencyMs: 1 }, // TN
    { hits: [], abstained: true, latencyMs: 1 }, // TP
    { hits: [{ id: 'd2' }], abstained: false, latencyMs: 1 }, // FN
  ], ['exact_symbol', 'negative_abstain']);
  assert.equal(mixedAbs.metrics.abstentionRecall, 0.5);
  assert.equal(mixedAbs.metrics.abstentionPrecision, 0.5);
});

test('Isolated Python competitor environment exposes authentic rank-bm25, numpy, qdrant-client, and mem0ai offline', async () => {
  const env = await probePythonEnvironment({ corpusRoot: DEFAULT_CORPUS_ROOT });
  assert.ok(env.pythonVersion && env.pythonVersion.startsWith('3.12'), `Expected Python 3.12, got ${env.pythonVersion}`);
  assert.ok(env.packages['rank-bm25'], 'rank-bm25 must be installed');
  assert.ok(env.packages.numpy, 'numpy must be installed');
  assert.ok(env.packages['qdrant-client'], 'qdrant-client must be installed');
  assert.ok(env.packages.mem0ai, 'mem0ai must be installed');
  assert.equal(env.bm25Ready, true);
  assert.equal(env.qdrantLocalReady, true);
  assert.equal(env.mem0OfflineReady, true, `mem0 offline probe failed: ${env.mem0OfflineDetail}`);
});

test('Python bridge runs bm25, dense, hybrid_rrf, mem0_local, and sliding_window deterministically with identical scopeMode across all arms', async () => {
  const payload = {
    command: 'evaluate_retrieval',
    track: 'smoke',
    scopeMode: 'scoped_to_target_doc',
    arms: ['bm25', 'dense', 'hybrid_rrf', 'mem0_local', 'sliding_window'],
    dimension: 4,
    defaultTopK: 2,
    documents: [
      { id: 'doc-alpha', scope: 'projA', text: 'ECHO_VECTOR_STALE error occurs when vector schema version mismatches v2.6.1', vector: [1, 0, 0, 0] },
      { id: 'doc-beta', scope: 'projA', text: 'PostgreSQL connection pool tuning guide for staging cluster', vector: [0, 1, 0, 0] },
      { id: 'doc-gamma', scope: 'projB', text: 'ECHO_VECTOR_STALE mentioned in unrelated project B notes', vector: [0.95, 0.05, 0, 0] },
    ],
    queries: [
      { id: 'q1', scope: 'projA', query: 'ECHO_VECTOR_STALE v2.6.1', topK: 2, vector: [0.99, 0.01, 0, 0] },
      { id: 'q2', scope: 'projA', query: 'QuantumHamiltonianUnseenToken999', topK: 2, vector: [0, 0, 1, 0] },
    ],
  };

  const run1 = await runPythonBridge(payload, { corpusRoot: DEFAULT_CORPUS_ROOT });
  const run2 = await runPythonBridge(payload, { corpusRoot: DEFAULT_CORPUS_ROOT });

  for (const armId of payload.arms) {
    assert.ok(run1.arms[armId], `Missing arm result: ${armId}`);
    assert.deepEqual(
      run1.arms[armId].results.map((r) => r.hits.map((h) => h.id)),
      run2.arms[armId].results.map((r) => r.hits.map((h) => h.id)),
      `Arm ${armId} must be 100% deterministic across repeated runs`,
    );
    // P0-13: Under scoped_to_target_doc, EVERY arm must isolate projA from projB (never return doc-gamma)
    const q1Ids = run1.arms[armId].results[0].hits.map((h) => h.id);
    assert.ok(!q1Ids.includes('doc-gamma'), `Arm ${armId} leaked cross-scope doc-gamma: ${JSON.stringify(q1Ids)}`);
  }

  // Exact match top-1 on q1 for bm25, dense, hybrid_rrf, and mem0_local
  assert.equal(run1.arms.bm25.results[0].hits[0].id, 'doc-alpha');
  assert.equal(run1.arms.dense.results[0].hits[0].id, 'doc-alpha');
  assert.equal(run1.arms.hybrid_rrf.results[0].hits[0].id, 'doc-alpha');
  assert.equal(run1.arms.mem0_local.results[0].hits[0].id, 'doc-alpha');

  // bm25 abstains on completely unmatched vocabulary query
  assert.equal(run1.arms.bm25.results[1].abstained, true);

  // sliding_window returns tail items in projA scope
  assert.equal(run1.arms.sliding_window.results[0].hits[0].id, 'doc-beta');
});

test('End-to-end frozen corpus smoke run across T3, T4, T6 with deterministic shared embedder passes all invariants', async t => {
  const manifestPath = path.join(DEFAULT_CORPUS_ROOT, 'manifest.v4.json');
  if (process.env.AGENT_SOUL_PUBLIC_CHECKOUT === '1' && !fs.existsSync(manifestPath)) return t.skip('The frozen 3,000-question corpus is external to the public checkout');
  assert.ok(fs.existsSync(manifestPath), 'Provision the frozen corpus before running integration checks');

  const report = await runV4CompetitorsBenchmark({
    corpusRoot: DEFAULT_CORPUS_ROOT,
    tracks: ['t3', 't4', 't6'],
    arms: ['bm25', 'dense', 'hybrid_rrf', 'mem0_local', 'sliding_window', 'echo_v43'],
    embedderMode: 'deterministic',
  });

  const check = verifyCompetitorReportInvariants(report);
  assert.equal(check.ok, true, `Invariant errors: ${check.errors.join('; ')}`);

  assert.equal(report.tracks.T3_CN_CausalChain_208.denominator, 208);
  assert.equal(report.tracks.T3_CN_CausalChain_208.scopeMode, 'scoped_to_target_doc');
  assert.equal(report.tracks.T4_Local_Governance_80.denominator, 80);
  assert.equal(report.tracks.T6_Paper_Reconstruct_54.denominator, 54);
  assert.equal(report.tracks.T6_Whole_Paper_ZeroFile_Reconstruct.primaryPaper.chunkCount, 36);
  assert.equal(report.tracks.T6_Whole_Paper_ZeroFile_Reconstruct.antiCheatVerified.zeroSourceFileReads, true);
  assert.equal(report.tracks.T6_Whole_Paper_ZeroFile_Reconstruct.antiCheatVerified.opaquePtrOnlyForCompetitors, true);
  assert.equal(report.tracks.T6_Whole_Paper_ZeroFile_Reconstruct.antiCheatVerified.groundTruthIsolatedInEvaluatorClosure, true);

  // P0-17: T3 ECHO honestly reports no vector execution; T4 ECHO reports production_full_stack
  const t3EchoFt = report.tracks.T3_CN_CausalChain_208.arms.echo_v43.fourTuple.system_config;
  assert.equal(t3EchoFt.usesVector, false, 'T3 ECHO adapter does not run vector search and must not overclaim usesVector=true');
  assert.equal(t3EchoFt.embedder, null);
  assert.equal(t3EchoFt.executionRole, 'track_adapter');
  assert.equal(report.tracks.T4_Local_Governance_80.arms.echo_v43.fourTuple.system_config.executionRole, 'production_full_stack');

  // P0-15: Sliding window whole-paper executes once and steps match real bridge result length (1)
  assert.equal(report.tracks.T6_Whole_Paper_ZeroFile_Reconstruct.arms.sliding_window.telemetry.retrievalSteps, 1);

  // Verify mem0_local honest offline disclosure in per-arm fourTuple
  assert.equal(
    report.tracks.T4_Local_Governance_80.arms.mem0_local.fourTuple.model_and_judge.llmFactExtraction,
    'requires_llm_key',
  );
  assert.equal(
    report.tracks.T4_Local_Governance_80.arms.mem0_local.fourTuple.system_config.offlineMode,
    'local_offline_infer_false',
  );

  // Verify ECHO v4.3 outperforms naive baselines on governance & whole-paper reconstruction
  const t4Echo = report.tracks.T4_Local_Governance_80.arms.echo_v43.metrics;
  const t4Bm25 = report.tracks.T4_Local_Governance_80.arms.bm25.metrics;
  assert.equal(t4Echo.abstentionRecall, 1, 'ECHO must retain 100% T4 abstention recall');
  assert.equal(t4Echo.abstentionPrecision, 1, 'All 16 fixed no-answer examples must abstain without silencing answerable ones');
  assert.ok(t4Echo.StaleFactSuppressionRate > t4Bm25.StaleFactSuppressionRate, 'ECHO must outperform BM25 on StaleFactSuppressionRate');
  assert.ok(t4Echo.abstentionRecall > t4Bm25.abstentionRecall, 'ECHO must outperform BM25 on abstentionRecall');
  assert.ok(t4Echo.abstentionPrecision === null || t4Echo.abstentionPrecision > 0);

  const t6wEcho = report.tracks.T6_Whole_Paper_ZeroFile_Reconstruct.arms.echo_v43.compositeFiveDim;
  const t6wBm25 = report.tracks.T6_Whole_Paper_ZeroFile_Reconstruct.arms.bm25.compositeFiveDim;
  assert.ok(t6wEcho > t6wBm25, `ECHO whole-paper composite (${t6wEcho}) must exceed BM25 (${t6wBm25})`);

  const formatted = formatCompetitorReport(report);
  assert.ok(formatted.includes('[Track T3]'));
  assert.ok(formatted.includes('[Track T4]'));
  assert.ok(formatted.includes('[Track T6-54Q]'));
  assert.ok(formatted.includes('[Track T6-WholePaper]'));
});
