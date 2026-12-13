// test/v4-w3-integration.test.mjs — End-to-End Integration Tests for Wave 3 (A1 + A2 + A3 + A4)
import test from 'node:test';
import assert from 'node:assert/strict';

import { openDatabase } from '../src/db/engine.mjs';
import { ensureGraphSchema } from '../src/db/echo-graph.mjs';
import {
  buildConflictSupersedeEdges,
  loadConflictSupersedeEdges,
  buildEchoGraphBridges,
  CONFLICT_EDGE_KIND,
  CONFLICT_RETIRE_KIND,
} from '../src/db/echo-graph-builder.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { supersedeLedgerEntry } from '../src/db/ledger-service.mjs';
import { buildBenchmarkEnv, createDeterministicEmbedder } from '../tools/echo-golden-benchmark.mjs';
import { clearVectorCacheAll } from '../src/db/echo-vector-cache.mjs';
import {
  assembleSixSlotMessages,
  packMemoryCandidatesForContext,
  computePrefixFingerprint,
} from '../src/agent/context-manager.mjs';
import { INFEASIBLE_HARD_BUDGET } from '../src/memory/huanqi/dsb-packer.mjs';

const T0 = '2026-10-01T00:00:00Z';

test('A1 integration: ge_conflict side-table isolates conflict edges from ge/HMM, uses independent watermark, and guards cross-source/append_only/retire', () => {
  const metaDb = openDatabase(':memory:');
  const graphDb = openDatabase(':memory:');
  try {
    ensureGraphSchema(graphDb);
    metaDb.exec([
      'CREATE TABLE echo_index_sources (echo_source_id TEXT PRIMARY KEY, namespace TEXT NOT NULL);',
      'CREATE TABLE echo_words (echo_source_id TEXT NOT NULL, word_ord INTEGER NOT NULL, session TEXT NOT NULL, seq INTEGER NOT NULL, t TEXT, text TEXT, PRIMARY KEY (echo_source_id, word_ord));',
      'CREATE TABLE mo_ledger (row_id INTEGER PRIMARY KEY, t TEXT, type TEXT, text TEXT, ref TEXT, feel TEXT);',
      'CREATE TABLE mo_ledger_supersede (id INTEGER PRIMARY KEY AUTOINCREMENT, old_mo_id INTEGER NOT NULL, new_mo_id INTEGER, reason TEXT DEFAULT \'\', valid_until TEXT, created_at TEXT);',
    ].join('\n'));

    metaDb.prepare('INSERT INTO echo_index_sources VALUES (?, ?)').run('src-a', 'v4log');
    metaDb.prepare('INSERT INTO echo_index_sources VALUES (?, ?)').run('src-b', 'v4log');
    // Unique single-source word at sess-1#seq=5
    metaDb.prepare('INSERT INTO echo_words VALUES (?, ?, ?, ?, ?, ?)').run('src-a', 1, 'sess-1', 5, T0, 'Legacy port 7300');
    // Ambiguous cross-source words sharing identical (v4log, sess-amb, seq=9)
    metaDb.prepare('INSERT INTO echo_words VALUES (?, ?, ?, ?, ?, ?)').run('src-a', 2, 'sess-amb', 9, T0, 'Source A text');
    metaDb.prepare('INSERT INTO echo_words VALUES (?, ?, ?, ?, ?, ?)').run('src-b', 3, 'sess-amb', 9, T0, 'Source B text');
    // Shared active anchor at sess-shared#seq=2
    metaDb.prepare('INSERT INTO echo_words VALUES (?, ?, ?, ?, ?, ?)').run('src-a', 4, 'sess-shared', 2, T0, 'Shared anchor');

    const insMo = metaDb.prepare('INSERT INTO mo_ledger VALUES (?, ?, ?, ?, ?, ?)');
    insMo.run(1, T0, 'fact', 'Old port 7300', 'v4log:sess-1#seq=5', '');
    insMo.run(2, T0, 'fact', 'New port 7310', 'v4log:sess-1#seq=20', '');
    insMo.run(3, T0, 'diary', 'Personal reflection append_only', 'v4log:sess-1#seq=6', '');
    insMo.run(4, T0, 'fact', 'Replacement attempt on diary', '', '');
    insMo.run(5, T0, 'fact', 'Ambiguous ref old', 'v4log:sess-amb#seq=9', '');
    insMo.run(6, T0, 'fact', 'Ambiguous ref new', '', '');
    insMo.run(7, T0, 'fact', 'Shared anchor old', 'v4log:sess-shared#seq=2', '');
    insMo.run(8, T0, 'fact', 'Shared anchor still active', 'v4log:sess-shared#seq=2', '');
    insMo.run(9, T0, 'fact', 'Purely retired fact', '', '');

    const insSup = metaDb.prepare('INSERT INTO mo_ledger_supersede (old_mo_id, new_mo_id, reason, valid_until, created_at) VALUES (?, ?, ?, ?, ?)');
    insSup.run(1, 2, 'port upgrade', T0, T0);
    insSup.run(3, 4, 'invalid diary overwrite', T0, T0);
    insSup.run(5, 6, 'ambiguous source test', T0, T0);
    insSup.run(7, 2, 'shared active anchor test', T0, T0);

    const buildRes = buildEchoGraphBridges(metaDb, graphDb, {
      enableMo: false,
      enableSemantic: false,
      enableCoEntity: false,
      enableConflictSupersede: true,
    });
    assert.equal(buildRes.ok, true);
    assert.equal(buildRes.conflictSupersede.skippedAppendOnly, 1, 'diary append_only row must be skipped');
    assert.equal(buildRes.conflictSupersede.skippedAmbiguousCrossSource, 1, 'ambiguous cross-source pointer must be skipped');
    assert.equal(buildRes.conflictSupersede.skippedSharedActiveAnchor, 1, 'shared active anchor word must be skipped');

    // Verify positive-edge table `ge` has ZERO conflict edges (physical HMM isolation)
    const geConflictRows = graphDb.prepare("SELECT COUNT(*) AS n FROM ge WHERE kind = 'conflict_supersede' OR kind = 'conflict_retire'").get();
    assert.equal(geConflictRows.n, 0, 'conflict edges must NEVER enter ordinary ge table');

    // Verify directed edges in `ge_conflict` are strictly new -> old (zero reverse edges)
    const edges = loadConflictSupersedeEdges(graphDb);
    assert.ok(edges.some((e) => e.src_node_id === 'mo:2' && e.dst_node_id === 'mo:1' && e.kind === CONFLICT_EDGE_KIND && e.weight > 0));
    assert.ok(edges.some((e) => e.src_node_id === 'mo:2' && e.dst_sid === 'src-a' && e.dst_node_id === 'w:1'));
    assert.ok(!edges.some((e) => e.src_node_id === 'mo:1' && e.dst_node_id === 'mo:2'), 'must NEVER write reverse edge old -> new');
    assert.ok(!edges.some((e) => e.dst_node_id === 'mo:3'), 'append_only mo:3 must never be targeted');
    assert.ok(!edges.some((e) => e.dst_node_id === 'w:2' || e.dst_node_id === 'w:3'), 'ambiguous cross-source words must never be targeted');
    assert.ok(!edges.some((e) => e.dst_node_id === 'w:4'), 'shared active anchor w:4 must never be targeted');

    // Independent watermark test: append a pure retirement (new_mo_id = NULL) without touching mo_ledger
    insSup.run(9, null, 'pure retirement', T0, T0);
    const incRes = buildConflictSupersedeEdges(metaDb, graphDb);
    assert.equal(incRes.skipped, false, 'independent supersede watermark must catch new supersede rows');
    assert.equal(incRes.pureRetirements, 1);
    const afterEdges = loadConflictSupersedeEdges(graphDb);
    const retireEdge = afterEdges.find((e) => e.dst_node_id === 'mo:9');
    assert.ok(retireEdge, 'pure retirement must be recorded');
    assert.equal(retireEdge.kind, CONFLICT_RETIRE_KIND);
    assert.equal(retireEdge.new_mo_id, null, 'pure retirement must NEVER fabricate a replacement node');
  } finally {
    metaDb.close();
    graphDb.close();
  }
});

test('A3 integration: echoHybridSearch avoids lexical collateral damage, isolates CRAG OOV evidence, and honors enableSignedRerank A/B switch', async (t) => {
  const env = await buildBenchmarkEnv({
    corpus: {
      words: [
        {
          id: 'w-exact-old',
          sessionId: 'cfg-sess',
          seq: 10,
          t: T0,
          text: 'GatewayProxy timeoutConfig default value is 1500ms for runtime workers.',
        },
        {
          id: 'w-innocent-sibling',
          sessionId: 'cfg-sess',
          seq: 11,
          t: T0,
          text: 'GatewayProxy timeoutConfig alert baseline compares 1500ms jitter metrics with dashboard probes.',
        },
      ],
      moLedger: [
        {
          id: 'old-cfg',
          type: 'fact',
          t: T0,
          ref: 'log:cfg-sess#seq=10',
          text: 'GatewayProxy timeoutConfig default value is 1500ms for runtime workers.',
        },
        {
          id: 'new-cfg',
          type: 'fact',
          t: '2026-10-02T00:00:00Z',
          ref: 'log:cfg-sess#seq=40',
          text: 'GatewayProxy timeoutConfig upgraded to 4500ms for runtime workers.',
        },
      ],
      supersedes: [
        { id: 'sup-1', olderId: 'old-cfg', newerId: 'new-cfg', reason: 'timeout upgrade' },
      ],
    },
  }, createDeterministicEmbedder());
  t.after(() => { clearVectorCacheAll(); env.cleanup(); });

  const query = 'GatewayProxy timeoutConfig default runtime';

  // 1. Default enableSignedRerank=true
  const resOn = await echoHybridSearch(env.db, query, { preferMetaOnly: true, limit: 10 });
  assert.equal(resOn.signedRerank.enabled, true);
  assert.equal(resOn.signedRerank.applied, true);
  assert.ok(resOn.signedRerank.negEdgesApplied >= 1);

  const newItem = resOn.results.find((r) => r.ptr === '墨:2');
  const oldLedgerItem = resOn.results.find((r) => r.ptr === '墨:1');
  const oldExactWord = resOn.results.find((r) => r.ptr === 'log:cfg-sess#seq=10');
  const innocentSibling = resOn.results.find((r) => r.ptr === 'log:cfg-sess#seq=11');

  assert.ok(newItem && !newItem.superseded, 'new ledger conclusion must be present and active');
  assert.ok(oldLedgerItem && oldLedgerItem.superseded, 'old ledger must be marked superseded');
  assert.ok(oldExactWord && oldExactWord.superseded, 'exact anchor word seq=10 must be marked superseded');
  assert.ok(innocentSibling, 'innocent sibling seq=11 must still be retrieved');
  assert.equal(innocentSibling.superseded, false, 'innocent sibling seq=11 must NEVER be collaterally superseded by lexical overlap');
  assert.ok(newItem.score > oldLedgerItem.score, 'new ledger must strictly outrank old ledger');
  assert.ok(newItem.score > oldExactWord.score, 'new ledger must strictly outrank exact superseded word');
  // A3 evidence isolation: signed rerank must never forge rerankProb or vectorScore
  assert.equal(newItem.rerankProb ?? null, null);
  assert.equal(newItem.reranked, false);

  // 2. A/B toggle enableSignedRerank=false disables graph rerank while keeping exact supersede protection intact
  const resOff = await echoHybridSearch(env.db, query, {
    preferMetaOnly: true,
    limit: 10,
    enableSignedRerank: false,
  });
  assert.equal(resOff.signedRerank.enabled, false);
  assert.equal(resOff.signedRerank.applied, false);
  const offNew = resOff.results.find((r) => r.ptr === '墨:2');
  const offOld = resOff.results.find((r) => r.ptr === '墨:1');
  const offExact = resOff.results.find((r) => r.ptr === 'log:cfg-sess#seq=10');
  const offInnocent = resOff.results.find((r) => r.ptr === 'log:cfg-sess#seq=11');
  assert.equal(offOld.superseded, true, 'exact supersede protection stays active when signed rerank is off');
  assert.equal(offExact.superseded, true);
  assert.equal(offInnocent.superseded, false);
  assert.ok(offNew.score > offOld.score);

  // 3. A3 OOV hard lock protection: positive signed graph edges can NEVER unlock CRAG OOV hard lock
  const oovRes = await echoHybridSearch(env.db, 'GatewayProxy Magnetosphere Cryostat Quasar', {
    preferMetaOnly: true,
    enableSignedRerank: true,
    returnAbstainedCandidates: true,
  });
  assert.equal(oovRes.crag.locks.oovLock, true, 'signed graph boost must NEVER release CRAG OOV hard lock');
  assert.equal(oovRes.verdict, 'abstain');
});

test('A4 integration: context-manager optional packerMode hook preserves prefix stability, pins hard constraints, and surfaces INFEASIBLE_HARD_BUDGET', () => {
  const candidates = [
    {
      id: 'hard-policy',
      ptr: 'v4log:sys#seq=1',
      text: 'HARD RULE: Never leak credentials or run unverified external commands.',
      score: 1.0,
      tokenCost: 40,
      isHardConstraint: true,
    },
    {
      id: 'hop-1',
      ptr: 'v4log:s#seq=2',
      text: 'Adapter A translates request headers into normalized routing keys.',
      score: 0.45,
      tokenCost: 45,
    },
    {
      id: 'hop-2',
      ptr: 'v4log:s#seq=3',
      text: 'Router B consumes normalized routing keys to select upstream pools.',
      score: 0.45,
      tokenCost: 45,
    },
    {
      id: 'old-fact',
      ptr: 'v4log:s#seq=4',
      text: 'Legacy port 7300 was used in v2.',
      score: 0.25,
      tokenCost: 60,
      isSuperseded: true,
      supersededWarning: 'Port 7300 retired; use 7310.',
    },
  ];
  const couplings = [
    { uIdx: 1, vIdx: 2, weight: 0.8 },
  ];

  // Baseline without packerMode (default behavior unchanged)
  const baseOut = assembleSixSlotMessages({
    persona: 'Stable persona prompt.',
    manual: 'Stable manual rules.',
    historyMessages: [{ role: 'user', content: 'Hello' }, { role: 'assistant', content: 'Hi' }],
    input: 'Explain routing.',
    runtimeTail: true,
    maxTokens: 2000,
  });
  assert.equal(baseOut.memoryPacker, undefined);

  // With packerMode: 'dsb'
  const dsbOut = assembleSixSlotMessages({
    persona: 'Stable persona prompt.',
    manual: 'Stable manual rules.',
    historyMessages: [{ role: 'user', content: 'Hello' }, { role: 'assistant', content: 'Hi' }],
    input: 'Explain routing.',
    runtimeTail: true,
    maxTokens: 2000,
    packerMode: 'dsb',
    memoryCandidates: candidates,
    memoryCouplings: couplings,
    memoryBudget: 240,
  });
  assert.equal(dsbOut.systemPrefixHash, baseOut.systemPrefixHash, 'packerMode must NEVER alter stable system prefix hash');
  assert.equal(dsbOut.memoryPacker.ok, true);
  assert.equal(dsbOut.memoryPacker.mode, 'dsb');
  assert.ok(dsbOut.memoryPacker.usedTokens <= 240);
  assert.ok(dsbOut.runtimeTail.text.includes('HARD RULE:'), 'hard constraint must be rendered in runtimeTail');
  assert.ok(!dsbOut.droppedMaterials.includes('mem-full:hard-policy'), 'hard constraint must NEVER be dropped by generic material trimming');

  // Infeasible hard budget explicitly surfaced
  const infeasRes = packMemoryCandidatesForContext(candidates, couplings, {
    packerMode: 'dsb',
    budget: 30,
    envelopeTokens: 16,
  });
  assert.equal(infeasRes.ok, false);
  assert.equal(infeasRes.code, INFEASIBLE_HARD_BUDGET);
});

test('Audit P0-1 regression: DB-level cross-source collision blocks unqualified supersede even under single-source echoSourceId filter', async (t) => {
  const env = await buildBenchmarkEnv({
    corpus: {
      words: [
        {
          id: 'w-a',
          sessionId: 's',
          seq: 10,
          t: T0,
          text: 'AlphaGateway timeoutSetting default 1500ms in source A.',
        },
      ],
      moLedger: [
        {
          id: 'old-mo',
          type: 'fact',
          t: T0,
          ref: 'log:s#seq=10', // unqualified pointer (no echoSourceId)
          text: 'AlphaGateway timeoutSetting default 1500ms.',
        },
        {
          id: 'new-mo',
          type: 'fact',
          t: '2026-10-02T00:00:00Z',
          ref: 'log:s#seq=99',
          text: 'AlphaGateway timeoutSetting updated to 4500ms.',
        },
      ],
      supersedes: [
        { id: 'sup-cross', olderId: 'old-mo', newerId: 'new-mo', reason: 'timeout upgrade' },
      ],
    },
  }, createDeterministicEmbedder());
  t.after(() => { clearVectorCacheAll(); env.cleanup(); });

  const baseSrc = env.db.prepare('SELECT echo_source_id FROM echo_index_sources LIMIT 1').get().echo_source_id;
  // Insert second distinct echo_source_id containing the exact same (namespace='log', session='s', seq=10)
  env.db.prepare(
    'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)' +
    ' SELECT ?, source_path || \'/b\', source_version, namespace, generation, state, cursor_seq, cursor_json, words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer' +
    ' FROM echo_index_sources WHERE echo_source_id = ?'
  ).run('src-b', baseSrc);
  env.db.prepare(
    'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)' +
    ' SELECT ?, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class' +
    ' FROM echo_words WHERE echo_source_id = ? AND session = ? AND seq = ?'
  ).run('src-b', baseSrc, 's', 10);

  for (const enableSignedRerank of [false, true]) {
    const res = await echoHybridSearch(env.db, 'AlphaGateway timeoutSetting default 1500ms', {
      preferMetaOnly: true,
      echoSourceId: baseSrc,
      enableSignedRerank,
      limit: 10,
    });
    const frame = res.results.find((r) => r.ptr === 'log:s#seq=10' && r.echoSourceId === baseSrc);
    assert.ok(frame, `enableSignedRerank=${enableSignedRerank}: original frame must be recalled`);
    assert.equal(
      frame.superseded,
      false,
      `P0-1 (enableSignedRerank=${enableSignedRerank}): single-source filtered query must NOT supersede DB-ambiguous cross-source frame`
    );
    assert.equal(frame.suppressedBy ?? null, null, 'must NOT be suppressed by a negative edge either');
  }
});

test('Audit P0-2 regression: append_only diary/immutable entry and its referenced original frame stay completely immune with signed rerank OFF and ON', async (t) => {
  // Case A: standard benchmark schema extended with explicit `mutability = 'append_only'` column
  const env = await buildBenchmarkEnv({
    corpus: {
      words: [
        {
          id: 'w-diary-ref',
          sessionId: 'diary-sess',
          seq: 5,
          t: T0,
          text: 'StarlightJournal reflection note about autumn observatory visit.',
        },
      ],
      moLedger: [],
    },
  }, createDeterministicEmbedder());
  t.after(() => { clearVectorCacheAll(); env.cleanup(); });

  env.db.exec("ALTER TABLE mo_ledger ADD COLUMN mutability TEXT NOT NULL DEFAULT 'mutable'");
  env.db.prepare(
    'INSERT INTO mo_ledger (row_id, t, type, text, by, ref, feel, by_user, mutability) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)'
  ).run(1, T0, 'fact', 'StarlightJournal reflection note about autumn observatory visit.', 'self', 'log:diary-sess#seq=5', 'warm', 0, 'append_only');
  env.db.prepare(
    'INSERT INTO mo_ledger (row_id, t, type, text, by, ref, feel, by_user, mutability) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)'
  ).run(2, '2026-10-02T00:00:00Z', 'fact', 'StarlightJournal updated summary record.', 'self', 'log:diary-sess#seq=99', '', 0, 'mutable');
  supersedeLedgerEntry(env.db, { oldMoId: 1, newMoId: 2, reason: 'attempted append_only overwrite', validUntil: '2026-10-02T00:00:00Z' });

  const resOff = await echoHybridSearch(env.db, 'StarlightJournal reflection autumn observatory', {
    preferMetaOnly: true,
    enableSignedRerank: false,
    limit: 10,
  });
  const resOn = await echoHybridSearch(env.db, 'StarlightJournal reflection autumn observatory', {
    preferMetaOnly: true,
    enableSignedRerank: true,
    limit: 10,
  });

  for (const [label, res] of [['OFF', resOff], ['ON', resOn]]) {
    const diaryMo = res.results.find((r) => r.ptr === '墨:1');
    const diaryWord = res.results.find((r) => r.ptr === 'log:diary-sess#seq=5');
    assert.ok(diaryMo, `${label}: append_only ledger entry must remain recalled`);
    assert.ok(diaryWord, `${label}: append_only referenced original frame must remain recalled`);
    assert.equal(diaryMo.superseded, false, `P0-2 (${label}): append_only ledger entry must NEVER be marked superseded`);
    assert.equal(diaryWord.superseded, false, `P0-2 (${label}): append_only referenced original frame must NEVER be marked superseded`);
    assert.equal(diaryMo.suppressedBy ?? null, null, `P0-2 (${label}): append_only entry must NEVER have suppressedBy`);
    assert.equal(diaryWord.suppressedBy ?? null, null, `P0-2 (${label}): append_only original frame must NEVER have suppressedBy`);
  }
  const wordOff = resOff.results.find((r) => r.ptr === 'log:diary-sess#seq=5');
  const wordOn = resOn.results.find((r) => r.ptr === 'log:diary-sess#seq=5');
  assert.ok(wordOn.score >= wordOff.score, 'P0-2: append_only original frame must NEVER lose score under signed rerank');

  // Case B: schema allowing literal type='diary' without mutability column
  const diaryDb = openDatabase(':memory:');
  t.after(() => diaryDb.close());
  diaryDb.exec([
    'CREATE TABLE mo_ledger (row_id INTEGER PRIMARY KEY, t TEXT, type TEXT, text TEXT, by TEXT, ref TEXT, feel TEXT, by_user INTEGER DEFAULT 0);',
    'CREATE TABLE mo_ledger_supersede (id INTEGER PRIMARY KEY AUTOINCREMENT, old_mo_id INTEGER NOT NULL, new_mo_id INTEGER, reason TEXT DEFAULT \'\', valid_until TEXT, created_at TEXT);',
  ].join('\n'));
  diaryDb.prepare('INSERT INTO mo_ledger VALUES (1, ?, ?, ?, ?, ?, ?, 0)').run(T0, 'diary', 'MoonlightDiary personal experience entry.', 'self', 'log:d#seq=1', 'peaceful');
  diaryDb.prepare('INSERT INTO mo_ledger VALUES (2, ?, ?, ?, ?, ?, ?, 0)').run('2026-10-02T00:00:00Z', 'fact', 'MoonlightDiary replacement note.', 'self', 'log:d#seq=9', '');
  diaryDb.prepare('INSERT INTO mo_ledger_supersede (old_mo_id, new_mo_id, reason, valid_until, created_at) VALUES (1, 2, ?, ?, ?)').run('overwrite diary', '2026-10-02T00:00:00Z', '2026-10-02T00:00:00Z');
  for (const enableSignedRerank of [false, true]) {
    const dRes = await echoHybridSearch(diaryDb, 'MoonlightDiary personal experience', {
      preferMetaOnly: true,
      enableSignedRerank,
      limit: 10,
    });
    const dItem = dRes.results.find((r) => r.ptr === '墨:1');
    assert.ok(dItem, `diary Case B (signed=${enableSignedRerank}): diary row must be recalled`);
    assert.equal(dItem.superseded, false, `P0-2 Case B (signed=${enableSignedRerank}): type='diary' must NEVER be superseded`);
    assert.equal(dItem.suppressedBy ?? null, null);
  }
});

test('Audit P0-4 regression: strong signed positive edge NEVER unlocks CRAG OOV hard-lock or flips abstain to high', async (t) => {
  const words = [];
  for (let i = 0; i < 14; i++) {
    words.push({
      id: `w-${i}`,
      sessionId: 'oov-sess',
      seq: i + 1,
      t: T0,
      text: i === 12
        ? 'GatewayProxy Magnetosphere Cryostat Quasar calibration log entry 12.'
        : `GatewayProxy generic status heartbeat message ${i} without special terms.`,
    });
  }
  const env = await buildBenchmarkEnv({ corpus: { words, moLedger: [] } }, createDeterministicEmbedder());
  t.after(() => { clearVectorCacheAll(); env.cleanup(); });

  const query = 'GatewayProxy Magnetosphere Cryostat Quasar';
  // Reranker gives candidate containing OOV terms (seq=13, index 12) a low 0.12 score and others 0.65
  const rerankerFn = async (_, cands) => cands.map((c) => (c.ptr === 'log:oov-sess#seq=13' ? 0.12 : 0.65));

  const resOff = await echoHybridSearch(env.db, query, {
    preferMetaOnly: true,
    forceRerank: true,
    rerankerFn,
    enableSignedRerank: false,
    returnAbstainedCandidates: true,
    limit: 15,
  });
  const oovIdx = (resOff.rawCandidates || resOff.results).findIndex((c) => c.ptr === 'log:oov-sess#seq=13');
  assert.ok(oovIdx >= 3, `expected OOV candidate below Top-3 before signed rerank, got index ${oovIdx}`);
  assert.equal(resOff.crag.locks.oovLock, true, 'baseline with signed rerank OFF must trigger oovLock');
  assert.equal(resOff.verdict, 'abstain');

  // Inject an extreme positive edge 0 -> oovIdx (w=100, lambdaPos=10) that lifts OOV candidate into Top-2
  const resOn = await echoHybridSearch(env.db, query, {
    preferMetaOnly: true,
    forceRerank: true,
    rerankerFn,
    enableSignedRerank: true,
    signedPositiveEdges: [{ fromIdx: 0, toIdx: oovIdx, kind: 'semantic_bridge', polarity: 1, weight: 100 }],
    signedRerankOpts: { lambdaPos: 10 },
    returnAbstainedCandidates: true,
    limit: 15,
  });

  // P0-4 STRICT A3 INVARIANT: CRAG verdict, oovLock, abstained, and confidence MUST be identical to OFF
  assert.equal(resOn.crag.locks.oovLock, resOff.crag.locks.oovLock, 'P0-4: signed graph boost must NEVER unlock oovLock');
  assert.equal(resOn.verdict, resOff.verdict, 'P0-4: signed graph boost must NEVER flip abstain to high');
  assert.equal(resOn.abstained, resOff.abstained);
  assert.strictEqual(resOn.confidence, resOff.confidence);
});

test('Audit P1-6 regression: ge_conflict purges stale edges when a cycle forms on both incremental and force rebuild', () => {
  const metaDb = openDatabase(':memory:');
  const graphDb = openDatabase(':memory:');
  try {
    ensureGraphSchema(graphDb);
    metaDb.exec([
      'CREATE TABLE mo_ledger (row_id INTEGER PRIMARY KEY, t TEXT, type TEXT, text TEXT, ref TEXT, feel TEXT);',
      'CREATE TABLE mo_ledger_supersede (id INTEGER PRIMARY KEY AUTOINCREMENT, old_mo_id INTEGER NOT NULL, new_mo_id INTEGER, reason TEXT DEFAULT \'\', valid_until TEXT, created_at TEXT);',
    ].join('\n'));
    metaDb.prepare('INSERT INTO mo_ledger VALUES (?, ?, ?, ?, ?, ?)').run(1, T0, 'fact', 'Fact 1', '', '');
    metaDb.prepare('INSERT INTO mo_ledger VALUES (?, ?, ?, ?, ?, ?)').run(2, T0, 'fact', 'Fact 2', '', '');

    const insSup = metaDb.prepare('INSERT INTO mo_ledger_supersede (old_mo_id, new_mo_id, reason, valid_until, created_at) VALUES (?, ?, ?, ?, ?)');
    // Build 1: acyclic 1 -> 2
    insSup.run(1, 2, 'step 1', T0, T0);
    const b1 = buildConflictSupersedeEdges(metaDb, graphDb);
    assert.equal(b1.directedEdgesUpserted, 1);
    assert.equal(loadConflictSupersedeEdges(graphDb).length, 1);

    // Append 2 -> 1 to form a cycle (1 -> 2 -> 1)
    insSup.run(2, 1, 'forms cycle', T0, T0);
    const b2 = buildConflictSupersedeEdges(metaDb, graphDb);
    assert.ok(b2.purgedInvalidEdges >= 1, 'P1-6: incremental build must purge stale edge belonging to newly formed cycle');
    assert.equal(loadConflictSupersedeEdges(graphDb).length, 0, 'P1-6: zero cyclic edges may remain in ge_conflict after incremental build');

    // Force rebuild must also leave zero edges
    const b3 = buildConflictSupersedeEdges(metaDb, graphDb, { forceRebuild: true });
    assert.equal(b3.directedEdgesUpserted, 0);
    assert.equal(loadConflictSupersedeEdges(graphDb).length, 0, 'P1-6: zero cyclic edges after forceRebuild');
  } finally {
    metaDb.close();
    graphDb.close();
  }
});

test('Audit P0-5, P1-7 & P1-8 regressions: serialized ptr budget enforcement, null memoryBudget derivation, and prefix fingerprint invariance under budget pressure', () => {
  // P0-5: maxTokens=512, memoryBudget=100, runtimeTail=true, hard rule with short body + 600-rep 'long ' ptr
  const hugePtrRes = assembleSixSlotMessages({
    persona: 'Stable persona.',
    manual: 'Stable manual.',
    historyMessages: [{ role: 'user', content: 'Hi' }, { role: 'assistant', content: 'Hello' }],
    input: 'Check rule.',
    runtimeTail: true,
    maxTokens: 512,
    packerMode: 'dsb',
    memoryBudget: 100,
    memoryCandidates: [
      {
        id: 'hard-huge-ptr',
        ptr: 'long '.repeat(600),
        text: 'HARD RULE',
        score: 1.0,
        isHardConstraint: true,
      },
    ],
  });
  assert.equal(hugePtrRes.memoryPacker.ok, false, 'P0-5: must NOT report ok=true when rendered [ptr] HARD RULE exceeds budget');
  assert.equal(hugePtrRes.memoryPacker.code, INFEASIBLE_HARD_BUDGET);
  assert.ok(hugePtrRes.totalTokens <= 512, `P0-5: final assembled message must stay <= 512 tokens, got ${hugePtrRes.totalTokens}`);

  // P1-7: omitting memoryBudget (defaults to null) must derive remaining budget rather than coercing Number(null) === 0
  const autoBudgetRes = assembleSixSlotMessages({
    persona: 'Stable persona.',
    manual: 'Stable manual.',
    historyMessages: [{ role: 'user', content: 'Hi' }, { role: 'assistant', content: 'Hello' }],
    input: 'Question.',
    runtimeTail: true,
    maxTokens: 2000,
    packerMode: 'dsb',
    // memoryBudget intentionally omitted (null)
    memoryCandidates: [
      {
        id: 'hard-short',
        ptr: 'v4log:s#seq=1',
        text: 'HARD RULE: Keep outputs verified.',
        score: 1.0,
        isHardConstraint: true,
      },
      {
        id: 'normal-1',
        ptr: 'v4log:s#seq=2',
        text: 'Helpful context note for the current turn.',
        score: 0.8,
      },
    ],
  });
  assert.equal(autoBudgetRes.memoryPacker.ok, true, 'P1-7: omitted memoryBudget must auto-derive remaining budget and succeed');
  assert.ok(autoBudgetRes.memoryPacker.budget > 0);
  assert.ok(autoBudgetRes.totalTokens <= 2000);

  // P1-8: 30-turn history (2 parallel tool calls/turn) + maxTokens=512 + explicit 64-tok dSB budget + 1 short hard rule
  //       History trim count AND computePrefixFingerprint MUST remain bit-identical to baseline without dSB!
  const parallelHistory = [];
  for (let turn = 0; turn < 30; turn++) {
    parallelHistory.push({ role: 'user', content: `Turn ${turn}: run dual diagnostic checks.` });
    parallelHistory.push({
      role: 'assistant',
      content: '',
      tool_calls: [
        { id: `call_${turn}_a`, type: 'function', function: { name: 'probe_a', arguments: `{"turn":${turn}}` } },
        { id: `call_${turn}_b`, type: 'function', function: { name: 'probe_b', arguments: `{"turn":${turn}}` } },
      ],
    });
    parallelHistory.push({ role: 'tool', tool_call_id: `call_${turn}_a`, content: `ok_a_${turn}` });
    parallelHistory.push({ role: 'tool', tool_call_id: `call_${turn}_b`, content: `ok_b_${turn}` });
  }
  const tools = [
    { type: 'function', function: { name: 'probe_a', parameters: { type: 'object' } } },
    { type: 'function', function: { name: 'probe_b', parameters: { type: 'object' } } },
  ];

  const baseTight = assembleSixSlotMessages({
    persona: 'P',
    manual: 'M',
    historyMessages: parallelHistory,
    input: 'Summarize.',
    runtimeTail: true,
    maxTokens: 512,
  });
  const dsbTight = assembleSixSlotMessages({
    persona: 'P',
    manual: 'M',
    historyMessages: parallelHistory,
    input: 'Summarize.',
    runtimeTail: true,
    maxTokens: 512,
    packerMode: 'dsb',
    memoryBudget: 64,
    memoryCandidates: [
      {
        id: 'short-hard',
        ptr: 'v4log:r#seq=1',
        text: 'SHORT HARD RULE',
        score: 1.0,
        isHardConstraint: true,
      },
    ],
  });

  const baseFp = computePrefixFingerprint(baseTight.messages, tools);
  const dsbFp = computePrefixFingerprint(dsbTight.messages, tools);
  assert.equal(
    dsbTight.droppedHistoryMessages,
    baseTight.droppedHistoryMessages,
    'P1-8: enabling dSB must NEVER increase droppedHistoryMessages under budget pressure'
  );
  assert.strictEqual(
    dsbFp.fullHash,
    baseFp.fullHash,
    'P1-8: computePrefixFingerprint must remain 100% bit-identical when dSB packs dynamic tail memory'
  );
  assert.ok(dsbTight.totalTokens <= 512, `P1-8: totalTokens must stay <= 512, got ${dsbTight.totalTokens}`);
});
