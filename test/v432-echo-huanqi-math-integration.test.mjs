// test/v432-echo-huanqi-math-integration.test.mjs
// ============================================================================
// ECHO x Huanqi Mathematical Kernel v4.3.2 Production Integration & Regression Suite
//   1. ECHO Hybrid Search: rescues short query buried in 1,000-unit document via
//      directed coverage I(Q -> D), keeps A0 (disableDirectedInheritance: true)
//      cleanly isolated, preserves exact-symbol precision & CRAG abstention.
//   2. Inheritance Context Packing: folds subsumed duplicates while strictly
//      preserving bitemporal supersession & contradiction chains atomically.
//   3. Huanqi Compaction Fidelity Gate: catches dropped file paths / metrics /
//      error codes / flipped decisions, restores Conservation Anchors with
//      primary source frame `seq` pointers, persists fidelity telemetry, and
//      leaves already-faithful summaries untouched.
//   4. Runtime Latency Budget: 24-candidate shortlist (incl. 1,000-unit doc)
//      completes strictly under 20ms (target < 15ms).
// ============================================================================

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { performance } from 'node:perf_hooks';

import { openMetaStore, buildSearchText } from '../src/db/index.mjs';
import {
  classifyQueryIntent,
  fuseHybridCandidates,
  echoHybridSearch,
  isDirectedInheritanceEnabled,
  applyDirectedInheritanceShortlistRerank,
  packEchoEvidenceWithInheritance,
  CRAG_STATES,
} from '../src/db/echo-hybrid-search.mjs';
import { computeDirectedInheritanceLift } from '../src/db/echo-adaptive-fusion.mjs';
import {
  CONSERVATION_ANCHORS_HEADER,
  isHuanqiFidelityGateEnabled,
  applyHuanqiCompactionFidelityGate,
  compactNativeSession,
  compactNativeSessionAsync,
} from '../src/agent/context-manager.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';

function makeTmpDir(prefix = 'as-v432-math-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function cleanupDir(dir) {
  if (!dir || !fs.existsSync(dir)) return;
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

function buildThousandUnitDocument(needleSentence, needlePosition = 500) {
  const units = Array.from({ length: 1000 }, (_, i) => `aux_channel_${i + 1} = ${200 + i}kb.`);
  units[needlePosition] = needleSentence;
  return units.join(' ');
}

function insertWordRow(db, { echoSourceId, wordOrd, session, seq, t, role = 'assistant', text }) {
  const built = buildSearchText(text);
  const hash = createHash('sha256').update(String(text), 'utf8').digest('hex');
  const info = db.prepare(`
    INSERT INTO echo_words (
      echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,
      role, kind, len, truncated, text, content_hash, content_class
    ) VALUES (?, ?, ?, ?, ?, '/mock/ws/agent-soul', ?, 1, 'v432.jsonl', ?, 'message', ?, 0, ?, ?, 'dialogue')
  `).run(echoSourceId, wordOrd, wordOrd + 1, t, session, seq, role, text.length, text, hash);
  db.prepare(
    'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)',
  ).run(Number(info.lastInsertRowid), built.searchText, text, echoSourceId, wordOrd, session, seq);
}

// ─── Test 1: ECHO Hybrid Search Directed Coverage Rescue + A0 Ablation + CRAG Abstention ──

test('1. ECHO hybrid search rescues short query buried in 1,000-unit doc, isolates A0, and preserves CRAG abstention', async () => {
  assert.equal(isDirectedInheritanceEnabled({}), true, 'v4.3.2 production default must be ON');
  assert.equal(isDirectedInheritanceEnabled({ disableDirectedInheritance: true }), false);
  assert.equal(isDirectedInheritanceEnabled({ enableDirectedInheritance: false }), false);

  const query = 'AgentSoul release v4.3.2 cache enabled timeout = 30s';
  const intent = classifyQueryIntent(query);
  const needle = 'Production note: AgentSoul release v4.3.2 runs with cache enabled and timeout = 30s.';
  const long1000UnitDoc = buildThousandUnitDocument(needle, 500);

  // 1a. Controlled fusion comparison: short partial distractors share the exact symbol (v4.3.2)
  // and rank ahead in raw FTS/Vector due to length dilution, while the 1,000-unit doc holds all facts.
  const ftsItems = [
    ...Array.from({ length: 10 }, (_, idx) => ({
      key: `short-partial-${idx + 1}`,
      ptr: `log:sess_a#seq=${idx + 1}`,
      text: `AgentSoul release v4.3.2 planning memo #${idx + 1} without runtime cache or timeout details.`,
      bm25: -22.5 + idx * 0.8,
      channelScore: 9.5 - idx * 0.3,
    })),
    {
      key: 'long-1000-needle',
      ptr: 'log:sess_b#seq=42',
      text: long1000UnitDoc,
      bm25: -1.8,
      channelScore: 1.2,
    },
  ];
  const vectorItems = [
    ...Array.from({ length: 10 }, (_, idx) => ({
      key: `short-partial-${idx + 1}`,
      ptr: `log:sess_a#seq=${idx + 1}`,
      text: ftsItems[idx].text,
      vectorScore: 0.78 - idx * 0.01,
    })),
    { key: 'long-1000-needle', ptr: 'log:sess_b#seq=42', text: long1000UnitDoc, vectorScore: 0.39 },
  ];

  const a0Summary = {};
  const a0Fused = fuseHybridCandidates({
    ftsItems,
    vectorItems,
    intent,
    query,
    disableDirectedInheritance: true,
    directedInheritanceSummaryOut: a0Summary,
  });
  assert.equal(a0Summary.enabled, false, 'A0 baseline must disable directed inheritance');
  assert.equal(a0Fused[0].key, 'short-partial-1', 'Under A0 dilution, short partial doc outranks 1000-unit needle doc');
  assert.equal(a0Fused[0].directedCoverage, undefined, 'A0 output must not attach directedCoverage');

  const v432Summary = {};
  const v432Fused = fuseHybridCandidates({
    ftsItems,
    vectorItems,
    intent,
    query,
    directedInheritanceSummaryOut: v432Summary,
  });
  assert.equal(v432Summary.enabled, true);
  assert.equal(v432Summary.applied, true);
  assert.ok(v432Summary.rescuedCount >= 1, 'Expected at least 1 asymmetric long-doc rescue');
  assert.equal(v432Fused[0].key, 'long-1000-needle', 'v4.3.2 directed coverage must rescue 1,000-unit doc to Rank #1');
  assert.equal(v432Fused[0].directedCoverage, 1.0);
  assert.ok(v432Fused[0].directedRescueGain > 0.65, `Expected strong rescue gain, got ${v432Fused[0].directedRescueGain}`);
  assert.equal(v432Fused[0].directedRescued, true);

  // 1b. Three-state conflict awareness: pure contradiction is penalized while explicit correction chain is preserved
  const contraLift = computeDirectedInheritanceLift(
    {
      coverage: 0.4,
      asymmetry: 0.2,
      asymmetryRescueGain: 0.1,
      conflictRate: 0.6,
      C: { contradicted: 0.6, corrected: 0, superseded: 0, total: 0.6 },
      hasPureContradiction: true,
      hasSupersessionOrCorrection: false,
    },
    { baseScore: 0.02, anchorScore: 0.02 },
  );
  assert.equal(contraLift.state, 'contradicted');
  assert.ok(contraLift.adjustedScore < 0.02, 'Pure contradiction must be penalized rather than lifted');

  const corrLift = computeDirectedInheritanceLift(
    {
      coverage: 0.4,
      asymmetry: 0.3,
      asymmetryRescueGain: 0.15,
      conflictRate: 0.6,
      C: { contradicted: 0, corrected: 0.6, superseded: 0, total: 0.6 },
      hasPureContradiction: false,
      hasSupersessionOrCorrection: true,
    },
    { baseScore: 0.02, anchorScore: 0.02, temporalBias: 'latest' },
  );
  assert.equal(corrLift.state, 'corrected');
  assert.equal(corrLift.evolutionAware, true);
  assert.ok(corrLift.adjustedScore >= 0.02, 'Explicit correction evolution chain must NOT be erased like contradiction');

  // 1c. End-to-end SQLite echoHybridSearch: 1,000-unit needle rescue + A0 isolation + CRAG abstention
  const tmpDir = makeTmpDir('as-v432-search-');
  let store = null;
  try {
    store = openMetaStore({ path: path.join(tmpDir, 'meta.sqlite'), mode: 'readwrite' });
    store.migrate();
    const db = store.db;
    const srcId = 'src-v432-math';
    const srcHash = createHash('sha256').update('v432-math-src', 'utf8').digest('hex');
    db.prepare(`
      INSERT INTO echo_index_sources (
        echo_source_id, source_path, source_version, namespace, generation, state,
        cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,
        source_sha256, source_bytes, built_at, imported_at, importer
      ) VALUES (?, '/mock/ws/v432.jsonl', 'v4', 'log', 1, 'committed', 20, '{}', 11, 0, 11, ?, 4096, '2026-12-18T00:00:00Z', '2026-12-18T00:00:00Z', 'test')
    `).run(srcId, srcHash);

    const distractorPrefixes = [
      'Architecture review note',
      'Weekly standup recap',
      'Deployment dry-run checklist',
      'Release readiness summary',
      'Performance triage outline',
      'QA signoff memo',
      'Rollback drill protocol',
      'Cluster telemetry digest',
      'Storage upgrade schedule',
      'Observability dashboard note',
    ];
    for (let i = 1; i <= 10; i += 1) {
      insertWordRow(db, {
        echoSourceId: srcId,
        wordOrd: i,
        session: `sess-short-${i}`,
        seq: i,
        t: `2026-12-18T10:${String(i).padStart(2, '0')}:00Z`,
        text: `${distractorPrefixes[i - 1]} (#${i}): AgentSoul release v4.3.2 telemetry enabled, retry_limit = 30s, cache timeout review.`,
      });
    }
    insertWordRow(db, {
      echoSourceId: srcId,
      wordOrd: 11,
      session: 'sess-long-needle',
      seq: 42,
      t: '2026-12-18T10:30:00Z',
      text: long1000UnitDoc,
    });

    // Simulate diluted dense vector scores where long doc is heavily diluted vs short distractors
    const mockVectorSearchFn = async () => ({
      available: true,
      items: [
        ...Array.from({ length: 10 }, (_, idx) => {
          const i = idx + 1;
          const txt = `${distractorPrefixes[idx]} (#${i}): AgentSoul release v4.3.2 telemetry enabled, retry_limit = 30s, cache timeout review.`;
          return {
            key: `w:${srcId}:${i}`,
            kind: 'echo_word',
            surface: 'windows',
            ptr: `log:sess-short-${i}#seq=${i}`,
            echoSourceId: srcId,
            wordOrd: i,
            session: `sess-short-${i}`,
            seq: i,
            t: `2026-12-18T10:${String(i).padStart(2, '0')}:00Z`,
            text: txt,
            snippet: txt,
            vectorScore: 0.80 - idx * 0.01,
            rawScore: 0.80 - idx * 0.01,
          };
        }),
        {
          key: `w:${srcId}:11`,
          kind: 'echo_word',
          surface: 'windows',
          ptr: 'log:sess-long-needle#seq=42',
          echoSourceId: srcId,
          wordOrd: 11,
          session: 'sess-long-needle',
          seq: 42,
          t: '2026-12-18T10:30:00Z',
          text: long1000UnitDoc,
          snippet: long1000UnitDoc.slice(0, 280),
          vectorScore: 0.39,
          rawScore: 0.39,
        },
      ],
    });

    const resA0 = await echoHybridSearch(db, query, {
      limit: 5,
      disableDirectedInheritance: true,
      vectorSearchFn: mockVectorSearchFn,
    });
    assert.equal(resA0.abstained, false);
    assert.equal(resA0.directedInheritance.enabled, false);
    assert.ok(resA0.results[0].ptr.startsWith('log:sess-short-'),
      `A0 baseline must rank a short distractor #1 instead of the 1,000-unit doc, got ${resA0.results[0].ptr}`);

    const resV432 = await echoHybridSearch(db, query, {
      limit: 5,
      vectorSearchFn: mockVectorSearchFn,
    });
    assert.equal(resV432.abstained, false);
    assert.equal(resV432.directedInheritance.enabled, true);
    assert.ok(resV432.directedInheritance.rescuedCount >= 1);
    assert.equal(resV432.results[0].ptr, 'log:sess-long-needle#seq=42', 'v4.3.2 rescues 1,000-unit doc to #1 end-to-end');
    assert.equal(resV432.results[0].directedCoverage, 1);

    // Zero-match / OOV abstention query MUST still be strictly rejected by CRAG
    const abstainRes = await echoHybridSearch(db, 'QuantumFluxStabilizer ZetaChamber999', {
      limit: 5,
      enableVector: false,
    });
    assert.equal(abstainRes.abstained, true, 'Zero-match query must remain strictly abstained');
    assert.equal(abstainRes.results.length, 0);
    assert.equal(abstainRes.cragState, CRAG_STATES.ABSTAIN_NO_EVIDENCE);

    // Generic noise / OOV query with weak vector noise must ALSO stay abstained
    const noiseAbstain = await echoHybridSearch(db, 'HyperionPlasmaInjector CryoValve77', {
      limit: 5,
      vectorSearchFn: async () => ({
        available: true,
        items: [
          {
            key: `w:${srcId}:1`,
            kind: 'echo_word',
            surface: 'windows',
            ptr: 'log:sess-short-1#seq=1',
            echoSourceId: srcId,
            wordOrd: 1,
            session: 'sess-short-1',
            seq: 1,
            text: 'Quick mention of src/db/echo-hybrid-search.mjs in refactor notes.',
            snippet: 'Quick mention of src/db/echo-hybrid-search.mjs in refactor notes.',
            vectorScore: 0.35,
            rawScore: 0.35,
          },
        ],
      }),
    });
    assert.equal(noiseAbstain.abstained, true, 'Unrelated weak vector hit must still be rejected by CRAG');
    assert.equal(noiseAbstain.results.length, 0);
  } finally {
    store?.close?.();
    cleanupDir(tmpDir);
  }
});

// ─── Test 2: Bitemporal Supersession & Contradiction Chain Preservation in Context Packing ──

test('2. Inheritance context packing folds subsumed duplicates while preserving bitemporal & contradiction chains atomically', () => {
  const candidates = [
    {
      id: 'dup_old',
      ptr: 'log:s1#seq=1',
      ts: 1000,
      text: 'File src/memory/echo-kernel.mjs listens on port 7310.',
    },
    {
      id: 'superset_new',
      ptr: 'log:s1#seq=2',
      ts: 2000,
      text: 'File src/memory/echo-kernel.mjs listens on port 7310 with latency_p95 = 4ms and release v4.3.2.',
    },
    {
      id: 'bitemp_old',
      ptr: 'mo:101',
      ts: 1500,
      superseded: true,
      supersededBy: 'bitemp_new',
      text: 'Cache policy remains enabled for workspace reads.',
    },
    {
      id: 'bitemp_new',
      ptr: 'mo:102',
      ts: 2500,
      supersedesId: 'bitemp_old',
      text: 'Cache policy remains enabled for workspace reads with latency_p95 = 4ms.',
    },
    {
      id: 'contra_old',
      ptr: 'log:s2#seq=5',
      ts: 1600,
      text: 'Call me Xiaolu.',
    },
    {
      id: 'contra_new',
      ptr: 'log:s2#seq=9',
      ts: 2600,
      text: 'call me Xiaolu -> renamed to Ayao.',
    },
  ];

  // A0 baseline: no folding
  const packedA0 = packEchoEvidenceWithInheritance(candidates, { disableDirectedInheritance: true });
  assert.equal(packedA0.enabled, false);
  assert.equal(packedA0.kept.length, 6);
  assert.equal(packedA0.folded.length, 0);

  // v4.3.2 enabled: folds dup_old -> superset_new, preserves BOTH bitemporal & contradiction chains!
  const packed = packEchoEvidenceWithInheritance(candidates, { threshold: 0.85 });
  assert.equal(packed.enabled, true);
  assert.equal(packed.folded.length, 1, 'Only clean zero-conflict subset dup_old should be folded');
  assert.equal(packed.folded[0].foldedId, 'dup_old');
  assert.equal(packed.folded[0].intoId, 'superset_new');

  const keptIds = new Set(packed.kept.map((item) => item.id));
  assert.equal(keptIds.has('dup_old'), false);
  assert.equal(keptIds.has('superset_new'), true);
  assert.equal(keptIds.has('bitemp_old'), true, 'Bitemporal superseded entry must NEVER be falsely folded');
  assert.equal(keptIds.has('bitemp_new'), true);
  assert.equal(keptIds.has('contra_old'), true, 'Contradiction/correction source entry must NEVER be folded');
  assert.equal(keptIds.has('contra_new'), true);
  assert.ok(packed.supersessionChains.length >= 2, 'Both bitemporal and semantic correction chains must be tracked');
  assert.ok(packed.stats.tokensSaved > 0, 'Folding duplicate must save tokens');
  assert.ok(packed.stats.atomicChainsPreserved >= 2, 'Atomic conflict/supersession chains must be preserved');

  // Tight token budget: must keep or drop conflict chains ATOMICALLY (never split a conflict pair in half!)
  const tightPack = packEchoEvidenceWithInheritance([
    { id: 'pair_a', ts: 1000, text: 'Call me Xiaolu. ' + 'detail '.repeat(12) },
    { id: 'pair_b', ts: 2000, text: 'call me Xiaolu -> renamed to Ayao. ' + 'detail '.repeat(12) },
  ], { tokenBudget: 25 });
  // Neither half may survive alone when pair exceeds tight budget
  assert.equal(tightPack.kept.length, 0, 'Tight budget must never split a contradiction chain in half');
  assert.equal(tightPack.droppedByBudget.length, 2);
});

// ─── Test 3: Huanqi Compaction Fidelity Gate (Unit + End-to-End Native Compaction) ──

test('3. Huanqi compaction fidelity gate catches dropped facts/flipped decisions, restores Conservation Anchors with seq pointers, and persists telemetry', async () => {
  assert.equal(isHuanqiFidelityGateEnabled({}), true, 'v4.3.2 Huanqi fidelity gate default must be ON');
  assert.equal(isHuanqiFidelityGateEnabled({ disableFidelityGate: true }), false);

  const sourceFrames = [
    {
      seq: 11,
      type: FRAME.USER,
      text: '嗯，随便聊聊，其实我想确认一下核心实现路径 src/memory/echo-kernel.mjs 在版本 v4.3.2 上有没有变动。',
    },
    {
      seq: 12,
      type: FRAME.ASSISTANT,
      text: '确认核心文件 src/memory/echo-kernel.mjs 监听端口 7310，性能要求 latency_p95 = 4ms，并且 cache enabled。',
    },
    {
      seq: 13,
      type: FRAME.TOOL_RESULT,
      name: 'run_check',
      content: 'Audit check: ERR_SQLITE_BUSY must never be swallowed silently.',
    },
  ];

  // 3a. Bad summary: drops file_path, metric, error code AND flips cache enabled -> cache disabled
  const badSummary = 'Release v4.3.2, port 7310, cache disabled.';
  const repaired = applyHuanqiCompactionFidelityGate({
    frames: sourceFrames,
    summaryText: badSummary,
    sessionId: 'sess_huanqi_gate',
    coveredFromSeq: 11,
    coveredToSeq: 13,
  });

  assert.equal(repaired.enabled, true);
  assert.equal(repaired.applied, true);
  assert.equal(repaired.fidelity.prePass, false, 'Bad summary must fail pre-gate audit');
  assert.ok(repaired.fidelity.preMissingCriticalCount >= 2, 'Must detect dropped file_path / metric / error code');
  assert.ok(repaired.fidelity.preConflictCount >= 1, 'Must detect flipped boolean state (cache enabled -> disabled)');
  assert.ok(repaired.summaryText.includes(CONSERVATION_ANCHORS_HEADER), 'Must append Conservation Anchors block');
  assert.ok(repaired.summaryText.includes('src/memory/echo-kernel.mjs'), 'Must restore dropped file path');
  assert.ok(repaired.summaryText.includes('latency_p95 = 4ms'), 'Must restore dropped metric');
  assert.ok(repaired.summaryText.includes('ERR_SQLITE_BUSY'), 'Must restore dropped error code identifier');
  assert.ok(repaired.summaryText.includes('v4log:sess_huanqi_gate#seq=11') || repaired.summaryText.includes('v4log:sess_huanqi_gate#seq=12'),
    'Restored anchors must cite primary source frame seq pointers');
  assert.ok(repaired.summaryText.includes('v4log:sess_huanqi_gate#seq=13'),
    'Error code anchor must point directly to seq=13');
  assert.ok(repaired.fidelity.retention > repaired.fidelity.preRetention,
    `Post-gate retention (${repaired.fidelity.retention}) must rise above pre-gate (${repaired.fidelity.preRetention})`);
  assert.ok(repaired.fidelity.retention >= 0.75, `Post-gate retention must be >= 0.75, got ${repaired.fidelity.retention}`);
  assert.equal(repaired.fidelity.criticalRetention, 1.0, 'All critical units must be conserved post-gate');
  assert.equal(repaired.fidelity.conflictCount, 0, 'Flipped decision must be resolved by restored original anchor');
  assert.equal(repaired.fidelity.pass, true, `Post-gate audit must pass, reasons=${repaired.fidelity.reasons}`);

  // 3b. Already-faithful summary MUST remain completely untouched!
  const faithfulSummary = [
    '确认核心文件 src/memory/echo-kernel.mjs 在版本 v4.3.2 监听端口 7310，性能要求 latency_p95 = 4ms，并且 cache enabled。',
    'Audit check: ERR_SQLITE_BUSY must never be swallowed silently.',
  ].join('\n');
  const untouched = applyHuanqiCompactionFidelityGate({
    frames: sourceFrames,
    summaryText: faithfulSummary,
    sessionId: 'sess_huanqi_gate',
    coveredFromSeq: 11,
    coveredToSeq: 13,
  });
  assert.equal(untouched.applied, false, 'Already-faithful summary must NOT be modified');
  assert.equal(untouched.summaryText, faithfulSummary, 'Summary text must stay byte-identical');
  assert.equal(untouched.fidelity.restoredAnchors, 0);
  assert.equal(untouched.fidelity.pass, true);

  // 3c. A0 toggle disables gate cleanly
  const a0Gate = applyHuanqiCompactionFidelityGate({
    frames: sourceFrames,
    summaryText: badSummary,
    sessionId: 'sess_huanqi_gate',
    opts: { disableFidelityGate: true },
  });
  assert.equal(a0Gate.enabled, false);
  assert.equal(a0Gate.applied, false);
  assert.equal(a0Gate.summaryText, badSummary);

  // 3d. End-to-end native compaction on real SessionStore (sync + async with lossy LLM)
  const tmpDir = makeTmpDir('as-v432-huanqi-');
  try {
    const store = new SessionStore(tmpDir);
    const sid = store.create(tmpDir, 'v432-fidelity-test', { id: 's_v432_fidelity' }).id;

    // Populate session with critical facts (file path, port, metric, error code, decision) + hot tail
    store.append(sid, FRAME.USER, {
      text: '决定修改 src/db/echo-hybrid-search.mjs，确保端口 7310，latency_p95 = 4ms，cache enabled。遇到 ERR_SQLITE_BUSY 禁止静默吞错。',
    });
    store.append(sid, FRAME.ASSISTANT, {
      text: '已记录全部约束：src/db/echo-hybrid-search.mjs，端口 7310，latency_p95 = 4ms，cache enabled。ERR_SQLITE_BUSY 绝不静默吞错。',
    });
    for (let i = 0; i < 6; i += 1) {
      store.append(sid, FRAME.USER, { text: `继续第 ${i + 1} 轮讨论细节与排查进展。` });
      store.append(sid, FRAME.ASSISTANT, { text: `收到第 ${i + 1} 轮更新，继续跟进。` });
    }

    // Lossy mock LLM omits the path/metric/error code and flips cache state
    const lossyLlm = {
      ready: () => true,
      chat: async () => ({
        text: JSON.stringify({
          episodes: [
            { episodeId: 'E1', kind: '决定', decider: '用户', fact: '讨论端口7310，cache disabled', relation: '' },
          ],
        }),
      }),
    };

    const asyncRes = await compactNativeSessionAsync({
      store,
      sessionId: sid,
      reason: 'v432-fidelity-check',
      keepTailFrames: 4,
      ratio: 0.65,
      force: true,
      llm: lossyLlm,
      checkpointOpts: { modelFill: true },
    });

    assert.equal(asyncRes.ok, true);
    assert.equal(asyncRes.compacted, true);
    assert.ok(asyncRes.fidelity && asyncRes.fidelity.enabled === true);
    assert.ok(asyncRes.telemetry.restoredAnchors >= 1, 'Fidelity gate must restore dropped/flipped critical facts');
    assert.ok(Number.isFinite(asyncRes.telemetry.retention) && asyncRes.telemetry.retention >= 0.75,
      `Expected post-gate retention >= 0.75, got ${asyncRes.telemetry.retention}`);
    assert.ok(Number.isFinite(asyncRes.telemetry.densityGain));
    assert.equal(asyncRes.telemetry.conflictCount, 0);

    const savedFrames = store.load(sid).frames;
    const summaryFrame = savedFrames.find((f) => f.seq === asyncRes.summarySeq);
    const eventFrame = savedFrames.find((f) => f.seq === asyncRes.eventSeq);
    assert.ok(summaryFrame && summaryFrame.text.includes(CONSERVATION_ANCHORS_HEADER));
    assert.ok(summaryFrame.text.includes('src/db/echo-hybrid-search.mjs'));
    assert.ok(summaryFrame.text.includes('latency_p95 = 4ms'));
    assert.ok(summaryFrame.text.includes('ERR_SQLITE_BUSY'));
    assert.ok(summaryFrame.text.includes(`v4log:${sid}#seq=`), 'Persisted summary must contain primary seq pointers');
    assert.ok(summaryFrame.compactionFidelity && summaryFrame.compactionFidelity.restoredAnchors >= 1);
    assert.ok(eventFrame && eventFrame.telemetry && eventFrame.telemetry.retention === asyncRes.telemetry.retention);
    assert.ok(eventFrame.compactionFidelity && eventFrame.compactionFidelity.densityGain === asyncRes.telemetry.densityGain);

    // Verify sync compactNativeSession supports disableFidelityGate: true (A0 ablation)
    const sidA0 = store.create(tmpDir, 'v432-a0-test', { id: 's_v432_a0' }).id;
    for (let i = 0; i < 6; i += 1) {
      store.append(sidA0, FRAME.USER, { text: `Round ${i}: inspect src/memory/echo-kernel.mjs latency_p95 = 4ms.` });
      store.append(sidA0, FRAME.ASSISTANT, { text: `Acknowledged round ${i}.` });
    }
    const syncA0 = compactNativeSession({
      store,
      sessionId: sidA0,
      reason: 'a0-ablation',
      keepTailFrames: 4,
      ratio: 0.6,
      force: true,
      checkpointOpts: { disableFidelityGate: true },
    });
    assert.equal(syncA0.compacted, true);
    assert.equal(syncA0.fidelity.enabled, false);
    assert.equal(syncA0.telemetry.restoredAnchors, 0);
  } finally {
    cleanupDir(tmpDir);
  }
});

// ─── Test 4: Shortlist Runtime Latency Budget (< 20ms for 24 candidates incl. 1,000-unit doc) ──

test('4. Latency budget: 24-candidate shortlist including 1,000-unit document runs in < 20ms', (t) => {
  const query = 'src/db/echo-hybrid-search.mjs port 7310 latency_p95 = 4ms';
  const intent = classifyQueryIntent(query);
  const needle = 'Production server src/db/echo-hybrid-search.mjs listens on port 7310 with latency_p95 = 4ms.';
  const long1000Doc = buildThousandUnitDocument(needle, 500);

  const candidates = [
    ...Array.from({ length: 12 }, (_, i) => ({
      key: `cand-top-${i}`,
      ptr: `log:s#seq=${i + 1}`,
      score: 0.016 - i * 0.0003,
      rrfScore: 0.016 - i * 0.0003,
      text: `Candidate ${i} mentions module_${i}.mjs with retry_limit = ${i + 2} and cache enabled.`,
      overlap: { lexicalCoverage: 0.2, weightedLexicalCoverage: 0.2, exactSymbolCoverage: 0.3, onlyGenericHits: false },
    })),
    {
      key: 'cand-1000-needle',
      ptr: 'log:s#seq=99',
      score: 0.009,
      rrfScore: 0.009,
      text: long1000Doc,
      overlap: { lexicalCoverage: 0.9, weightedLexicalCoverage: 0.9, exactSymbolCoverage: 1.0, onlyGenericHits: false },
    },
    ...Array.from({ length: 11 }, (_, i) => ({
      key: `cand-tail-${i}`,
      ptr: `log:s#seq=${i + 20}`,
      score: 0.008 - i * 0.0002,
      rrfScore: 0.008 - i * 0.0002,
      text: `Background log ${i} on service_aux_${i} v4.3.2 without relevant port or metric.`,
      overlap: { lexicalCoverage: 0.1, weightedLexicalCoverage: 0.1, exactSymbolCoverage: 0, onlyGenericHits: false },
    })),
  ];
  assert.equal(candidates.length, 24);

  // Warm up JIT
  for (let w = 0; w < 5; w += 1) {
    applyDirectedInheritanceShortlistRerank(candidates, query, intent, { topN: 24 });
  }

  const runs = 10;
  let totalMs = 0;
  let maxMs = 0;
  let lastOut = null;
  for (let r = 0; r < runs; r += 1) {
    const t0 = performance.now();
    lastOut = applyDirectedInheritanceShortlistRerank(candidates, query, intent, { topN: 24 });
    const dt = performance.now() - t0;
    totalMs += dt;
    if (dt > maxMs) maxMs = dt;
  }
  const avgMs = totalMs / runs;

  assert.equal(lastOut.candidates[0].key, 'cand-1000-needle', '1,000-unit doc must still be rescued to #1');
  assert.equal(lastOut.summary.shortlistCount, 24);
  assert.ok(avgMs < 20, `Expected average 24-candidate shortlist rerank < 20ms, measured ${avgMs.toFixed(2)}ms (max=${maxMs.toFixed(2)}ms)`);
  t.diagnostic(`24-candidate shortlist (incl. 1,000-unit doc) directed inheritance avg=${avgMs.toFixed(2)}ms, max=${maxMs.toFixed(2)}ms`);
});

// ─── Test 5: Stale/Pairwise Supersession Protection & Long-Doc Window Concentration Gate ──

test('5. Stale/pairwise-superseded candidates receive zero positive lift and scattered long-doc noise cannot hijack Top-K', () => {
  const highCov = {
    coverage: 0.95,
    asymmetry: 0.85,
    asymmetryRescueGain: 0.75,
    conflictRate: 0,
    C: { contradicted: 0, corrected: 0, superseded: 0, total: 0 },
    hasPureContradiction: false,
    hasSupersessionOrCorrection: false,
  };

  // 5a. Every stale/superseded flag strictly blocks positive directed lift
  for (const staleFlag of [
    { superseded: true },
    { isStale: true },
    { stalePenalty: 0.25 },
    { temporalSuperseded: true },
    { status: 'superseded' },
    { pairwiseSuperseded: true },
  ]) {
    const res = computeDirectedInheritanceLift(highCov, {
      baseScore: 0.02,
      anchorScore: 0.05,
      ...staleFlag,
    });
    assert.equal(res.delta, 0, `Expected zero positive lift for ${JSON.stringify(staleFlag)}, got ${res.delta}`);
    assert.equal(res.rescued, false);
    assert.equal(res.blockedByStale, true);
  }

  // 5b. Pairwise supersession inside shortlist protects active newer record over older wording
  const qLatest = '流式日志同步器遇到尾部不完整半帧时现在如何处理游标？';
  const intentLatest = classifyQueryIntent(qLatest);
  const reranked = applyDirectedInheritanceShortlistRerank([
    {
      key: 'new-active',
      ptr: 'log:sess-v2#seq=4',
      t: '2026-11-15T14:30:00.000Z',
      score: 0.022,
      text: '防丢帧最新定案：流式日志同步器遇到尾部不完整半帧时不再推进 tail_offset，改将 tail_state 标记为 open 等待续读完整帧。',
    },
    {
      key: 'old-stale',
      ptr: 'log:sess-v1#seq=4',
      t: '2026-07-23T14:30:00.000Z',
      score: 0.020,
      text: '流式日志同步器遇到尾部不完整半帧时处理游标方式：记录警告并直接推进 tail_offset 跳过该行。',
    },
  ], qLatest, intentLatest);
  assert.equal(reranked.candidates[0].key, 'new-active', 'Active newer record must remain #1 over older superseded record');
  const oldAfter = reranked.candidates.find((c) => c.key === 'old-stale');
  assert.equal(oldAfter.directedLift, 0, 'Pairwise-superseded older candidate must receive zero positive lift');
  assert.ok(reranked.summary.pairwiseSupersededCount >= 1);

  // 5c. Scattered long-document hits fail window concentration gate and are bounded by baseScore
  const scatteredLongLift = computeDirectedInheritanceLift(
    {
      coverage: 0.65,
      asymmetry: 0.60,
      asymmetryRescueGain: 0.60,
      conflictRate: 0,
      C: { contradicted: 0, corrected: 0, superseded: 0, total: 0 },
      hasPureContradiction: false,
      hasSupersessionOrCorrection: false,
    },
    {
      baseScore: 0.010,
      anchorScore: 0.040,
      candidateCharLength: 2400,
      windowConcentration: 0.25,
    },
  );
  assert.equal(scatteredLongLift.rescued, false, 'Scattered long-doc hits must not trigger additive rescue');
  assert.ok(scatteredLongLift.adjustedScore < 0.012, `Low-concentration long doc should stay tightly bounded, got ${scatteredLongLift.adjustedScore}`);
});
