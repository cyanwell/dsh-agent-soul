import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { DatabaseSync } from 'node:sqlite';

import {
  classify,
  relativeDays,
  independentIntervals,
  readTurns,
  mineFrames,
  inspectDialogue,
  proposeCompletion,
  extractAuthorizedDialogueTurns,
} from '../src/memory/echo-dialogue-constraints.mjs';
import {
  treeCosts,
  makeChainDeltaLedger,
  chances,
  beginSweep,
  peel,
} from '../src/memory/echo-pulse-math.mjs';
import {
  createProofSupportIndex,
  scoreBoundedReplay,
  evaluateAsideSurfaceValue,
} from '../src/memory/echo-proof.mjs';
import { projectTopicCard, buildTopicCardFromLedger } from '../src/memory/echo-topic-card.mjs';
import { diagnoseEventSidecar, eventDiagnosticsForRecall } from '../src/memory/echo-event-sidecar.mjs';
import { createColdSweepCursor } from '../src/memory/echo-cold-review.mjs';
import { planPulseEvidenceTree, coverageForecast } from '../src/memory/echo-pulse-review.mjs';
import {
  formatReflexTailSection,
  selectNaturalAside,
  ECHO_ASIDE_MARKER,
} from '../src/memory/echo-kernel.mjs';
import { createEchoGraphHmmTracker } from '../src/db/echo-graph-hmm.mjs';

// ── 1. Codex Issue 02: Dialogue Constraints & Minimum Events ──

test('Codex 02: classify guards Infinity<=Infinity and enforces m <= m_apart <= m+1', () => {
  const infRes = classify(Infinity, Infinity, Infinity);
  assert.equal(infRes.state, 'conflict');
  const eqRes = classify(2, 3, 2);
  assert.equal(eqRes.state, 'same');
  const ambRes = classify(2, 3, 3);
  assert.equal(ambRes.state, 'ambiguous');
  const apartRes = classify(Infinity, 2, 3);
  assert.equal(apartRes.state, 'apart');
});

test('Codex 02: inspectDialogue resolves repeat vs resend with count & recipient constraints', () => {
  const exchange = [
    ['甲', '我把这版片头私发给小岚了。'],
    ['乙', '封面呢？'],
    ['甲', '还在改。'],
    ['甲', '这版片头我私发给小岚了。'],
    ['乙', '这版片头你还私发给谁了？'],
    ['甲', '小树。'],
    ['乙', '这版片头你一共私发了几次？'],
    ['甲', '就两次。'],
  ];
  const res = inspectDialogue(exchange);
  assert.equal(res.state, 'conditional');
  assert.equal(res.realWorld, 'unverified');
  assert.equal(res.write, false);
  assert.equal(res.comparison.state, 'same');
  assert.equal(res.comparison.minSame, 2);
  assert.equal(res.comparison.minApart, 3);
  assert.equal(res.scenarios.literalAdjacent, 'same');
  assert.equal(res.scenarios.noCount, 'ambiguous');
  assert.equal(res.scenarios.noRecipient, 'ambiguous');
  assert.equal(res.scenarios.namesPossiblyAliases, 'ambiguous');
  // Undated mentions must strip synthetic speechDay/eventDay from witnesses.
  for (const w of res.comparison.together.witness) {
    assert.equal('speechDay' in w, false);
    assert.equal('eventDay' in w, false);
  }
});

test('Codex 02: relativeDays calendar exclusion, budget cap, and independentIntervals', () => {
  // First mention says today (0), later mention says day-before-yesterday (-2).
  // Under nondecreasing speech dates, event2 = d2 - 2 can match event1 = d1 + 0 only if d2 - d1 == 2.
  const sameOk = relativeDays(
    [{ to: '小岚', delta: 0 }, { to: '小岚', delta: -2 }],
    [0, 1],
    { bound: 1 },
  );
  assert.equal(sameOk.state, 'same');
  assert.equal(sameOk.together.witness[1].speechDay - sameOk.together.witness[0].speechDay, 2);

  // First mention says yesterday (-1), later mention says today (0): since d2 >= d1, d2 + 0 > d1 - 1, cannot be same day!
  const apartOnly = relativeDays(
    [{ to: '小岚', delta: -1 }, { to: '小岚', delta: 0 }],
    [0, 1],
    { bound: 2 },
  );
  assert.equal(apartOnly.state, 'apart');
  assert.equal(apartOnly.minSame, Infinity);
  assert.equal(apartOnly.minApart, 2);

  // Budget overflow fails closed with incomplete.
  const overflow = relativeDays(
    [{ to: '小岚', delta: 0 }, { to: '小岚', delta: -1 }],
    [0, 1],
    { budget: 1 },
  );
  assert.equal(overflow.state, 'incomplete');

  const ivDisjoint = independentIntervals(
    [{ to: '小岚', lo: 1, hi: 2 }, { to: '小岚', lo: 4, hi: 5 }],
    [0, 1],
    { bound: 2 },
  );
  assert.equal(ivDisjoint.state, 'apart');
});

test('Codex 02: mineFrames learns only from original full answers and marks completions derived', () => {
  const history = [
    ['乙', '你把雾灯捎给谁了？'],
    ['甲', '我把雾灯捎给青禾了。'],
    ['乙', '你把雾灯捎给谁了？'],
    ['甲', '我把雾灯捎给苏川了。'],
  ];
  const frames = mineFrames(history);
  assert.equal(frames.length, 1);
  assert.equal(frames[0].status, 'lexical-proposal');
  assert.deepEqual(frames[0].values, ['青禾', '苏川']);

  const completion = proposeCompletion(history, ['乙', '你把雾灯捎给谁了？'], ['甲', '小树']);
  assert.equal(completion.write, false);
  assert.equal(completion.proposals.length, 1);
  assert.equal(completion.proposals[0].tentative, '我把雾灯捎给小树了');
  assert.equal(completion.proposals[0].sourceKind, 'derived-reading');
  assert.equal(completion.proposals[0].allowedAsOriginal, false);

  // Suspended correction pauses dialogue inspection into review.
  const revised = readTurns([
    ['甲', '我把这版片头私发给小岚了。'],
    ['甲', '刚才说错了，我没发。'],
  ]);
  assert.equal(revised.suspended.length, 1);
  assert.equal(inspectDialogue([
    ['甲', '我把这版片头私发给小岚了。'],
    ['甲', '刚才说错了，我没发。'],
  ]).state, 'review');
});

test('Codex 02: extractAuthorizedDialogueTurns & diagnoseEventSidecar preserve pi_1(R,M)=R', () => {
  const records = [
    { id: 'w1', echoSourceId: 'src-a', session: 's1', seq: 1, speaker: '甲', text: '我把这版片头私发给小岚了。', allowed: true },
    { id: 'w2', echoSourceId: 'src-a', session: 's1', seq: 2, speaker: '甲', text: '这版片头我私发给小岚了。', allowed: true },
    { id: 'w3', echoSourceId: 'src-a', session: 's1', seq: 3, speaker: '乙', text: '这版片头你还私发给谁了？', allowed: true },
    { id: 'w4', echoSourceId: 'src-a', session: 's1', seq: 4, speaker: '甲', text: '小树。', allowed: true },
    { id: 'w5', echoSourceId: 'src-a', session: 's1', seq: 5, speaker: '乙', text: '这版片头你一共私发了几次？', allowed: true },
    { id: 'w6', echoSourceId: 'src-a', session: 's1', seq: 6, speaker: '甲', text: '就两次。', allowed: true },
  ];
  const turns = extractAuthorizedDialogueTurns(records);
  assert.equal(turns.length, 6);

  // Mixed sources must not be merged.
  const mixed = extractAuthorizedDialogueTurns([
    ...records.slice(0, 2),
    { id: 'w9', echoSourceId: 'src-b', session: 's1', seq: 9, speaker: '甲', text: '我把这版片头私发给小岚了。', allowed: true },
  ]);
  assert.equal(mixed.length, 0);

  const recall = { results: records };
  const snapshotBefore = JSON.stringify(recall.results);
  const wrapped = eventDiagnosticsForRecall(recall);
  assert.equal(JSON.stringify(recall.results), snapshotBefore);
  assert.equal(wrapped.eventDiagnostics.readOnly, true);
  assert.equal(wrapped.eventDiagnostics.affectsRecall, false);
  assert.equal(wrapped.eventDiagnostics.dialogueConstraints?.state, 'conditional');
  assert.equal(wrapped.eventDiagnostics.dialogueConstraints?.comparison?.state, 'same');

  // Any denied record suppresses dialogueConstraints fail-closed.
  const deniedDiag = diagnoseEventSidecar([
    ...records,
    { id: 'w7', echoSourceId: 'src-a', session: 's1', seq: 7, speaker: '甲', text: '私密', allowed: false },
  ]);
  assert.equal(deniedDiag.dialogueConstraints, null);
});

test('Codex 02 + #144 §5: formatReflexTailSection enforces <=2 structured aside lines and incremental mutual exclusion', () => {
  // Case A: Without evolution timeline, dialogue constraint 'same' is emitted cleanly (<= 180 chars).
  const singleRes = formatReflexTailSection({
    stage: 'L1',
    verdict: 'high',
    confidence: 0.85,
    ms: 12,
    results: [
      { ptr: 'v4log:s1#seq=1', score: 0.9, snippet: '我把这版片头私发给小岚了。', echoSourceId: 'src-a' },
    ],
    eventDiagnostics: {
      dialogueConstraints: {
        state: 'conditional',
        comparison: { state: 'same', minSame: 2, minApart: 3, minAny: 2 },
        suspended: [],
      },
    },
  });
  assert.ok(singleRes && singleRes.text.includes('[对话约束旁注 · 只读]'));
  const dcLineA = singleRes.text.split('\n').find((l) => l.includes('[对话约束旁注 · 只读]'));
  assert.ok(dcLineA.length <= 180);

  // Case B: With [时序演进旁注 · 只读], 'same' is suppressed (mutual exclusion), while 'conflict' is allowed (total <= 2 lines).
  const evoItems = [
    { ptr: 'v4log:s1#seq=1', score: 0.92, ts: 1000, snippet: '初期方案确立使用方案A', echoSourceId: 'src-a' },
    { ptr: 'v4log:s1#seq=2', score: 0.88, ts: 2000, snippet: '后来已改为使用方案B', echoSourceId: 'src-a' },
  ];
  const withEvoSame = formatReflexTailSection({
    stage: 'L1',
    verdict: 'high',
    confidence: 0.9,
    ms: 10,
    results: evoItems,
    eventDiagnostics: {
      dialogueConstraints: {
        state: 'conditional',
        comparison: { state: 'same', minSame: 2, minApart: 3, minAny: 2 },
        suspended: [],
      },
    },
  });
  assert.ok(withEvoSame.text.includes('[时序演进旁注 · 只读]'));
  assert.equal(withEvoSame.text.includes('[对话约束旁注 · 只读]'), false);

  const withEvoConflict = formatReflexTailSection({
    stage: 'L1',
    verdict: 'high',
    confidence: 0.9,
    ms: 10,
    results: evoItems,
    eventDiagnostics: {
      dialogueConstraints: {
        state: 'conditional',
        comparison: { state: 'conflict', minSame: Infinity, minApart: Infinity, minAny: Infinity },
        suspended: [],
      },
    },
  });
  const metaLines = withEvoConflict.text.split('\n').filter(
    (l) => l.includes('[时序演进旁注 · 只读]') || l.includes('[对话约束旁注 · 只读]'),
  );
  assert.equal(metaLines.length, 2);
  for (const line of metaLines) assert.ok(line.length <= 180);
});

// ── 2. Codex Issue 03: Pulse Math, Cold Sweep, Pulse Review, Graph HMM ──

test('Codex 03: treeCosts picks cheapest dormant chain and rejects cycles/shared-root conflicts', () => {
  const bags = [
    { keys: ['scope'], facts: [{ id: 'T1', revision: 'r1', allowed: true, current: true, cost: 2, values: ['s1'] }] },
    {
      keys: ['scope', 'name'],
      facts: [
        { id: 'P1', revision: 'r1', allowed: true, current: true, cost: 3, values: ['s1', '小树'] },
        { id: 'P2', revision: 'r1', allowed: true, current: true, cost: 3, values: ['s1', '青禾'] },
      ],
    },
    {
      keys: ['name'],
      facts: [
        { id: 'D_cold', revision: 'r1', allowed: true, current: true, cost: 1, values: ['小树'] },
        { id: 'D_hot', revision: 'r1', allowed: true, current: true, cost: 9, values: ['青禾'] },
      ],
    },
  ];
  const res = treeCosts(bags, [[0, 1], [1, 2]]);
  assert.equal(res.status, 'candidate');
  assert.equal(res.minimum, 6);
  assert.deepEqual(res.plan, ['T1', 'P1', 'D_cold']);
  assert.equal(res.through.get('D_cold'), 6);
  assert.equal(res.through.get('D_hot'), 14);
  assert.equal(res.conclusion, 'unverified');
  assert.equal(res.write, false);

  // Cycle (3 edges on 3 bags) must fail closed.
  const cyc = treeCosts(bags, [[0, 1], [1, 2], [2, 0]]);
  assert.equal(cyc.status, 'requires-joint-check');

  // Shared root ID with conflicting revision across bags must fail closed.
  const conflictBags = [
    { keys: ['x'], facts: [{ id: 'dup', revision: 'r1', allowed: true, current: true, cost: 1, values: ['a'] }] },
    { keys: ['x'], facts: [{ id: 'dup', revision: 'r2', allowed: true, current: true, cost: 1, values: ['a'] }] },
  ];
  assert.equal(treeCosts(conflictBags, [[0, 1]]).status, 'shared-root-or-revision');
});

test('Codex 03 + #144 §3: makeChainDeltaLedger tracks BigInt routes, tombstones, quarantine, and memory caps', () => {
  const ledger = makeChainDeltaLedger('scope-1', { maxRoots: 4, maxBuckets: 2, maxUnpairedPerKey: 2 });
  assert.equal(ledger.update({ scope: 'scope-1', id: 'p1', rev: 1, current: true, allowed: true, role: 'P', name: '小树' }).state, 'updated');
  assert.equal(ledger.route('小树').unpairedP, 1n);
  assert.equal(ledger.update({ scope: 'scope-1', id: 'd1', rev: 1, current: true, allowed: true, role: 'D', name: '小树' }).state, 'updated');
  assert.equal(ledger.update({ scope: 'scope-1', id: 't1', rev: 1, current: true, allowed: true, role: 'T' }).state, 'candidate');
  assert.equal(ledger.status().chains, 1n);

  // Withdraw d1 -> tombstone prevents stale rev=1 replay.
  assert.equal(ledger.update({ scope: 'scope-1', id: 'd1', rev: 2, current: false, allowed: true }).state, 'reopen');
  assert.equal(ledger.update({ scope: 'scope-1', id: 'd1', rev: 1, current: true, allowed: true, role: 'D', name: '小树' }).state, 'stale');

  // Bucket cap (maxBuckets=2): add bucket 2, then bucket 3 hits incomplete without unbounded growth.
  ledger.update({ scope: 'scope-1', id: 'p2', rev: 1, current: true, allowed: true, role: 'P', name: '青禾' });
  const overBucket = ledger.update({ scope: 'scope-1', id: 'p3', rev: 1, current: true, allowed: true, role: 'P', name: '苏川' });
  assert.equal(overBucket.state, 'incomplete');
  assert.equal(ledger.stats().buckets <= 2, true);

  // Same-revision disagreement freezes ledger fail-closed.
  const conflict = ledger.update({ scope: 'scope-1', id: 't1', rev: 1, current: false, allowed: true });
  assert.equal(conflict.state, 'review');
  assert.equal(ledger.status().state, 'review');
});

test('Codex 03: chances, beginSweep (<=4096 cap & recheck), and peel', () => {
  const c = chances(4096, 64, 3, 32);
  assert.ok(Math.abs(c.independentReset - 0.0001165) < 1e-6);
  assert.ok(Math.abs(c.disjointKeep - 0.1249084) < 1e-6);
  assert.ok(Math.abs(c.anyDoor - 0.8750916) < 1e-5);
  assert.equal(c.roundsForFullSweep, 64);

  const origins = Array.from({ length: 5000 }, (_, i) => ({
    id: `r${i}`,
    revision: 'g1',
    allowed: true,
    current: true,
  }));
  const sweep = beginSweep(origins, 'g1', { maxOrigins: 99999 });
  assert.equal(sweep.stats().total, 4096);
  assert.equal(sweep.stats().truncated, true);

  const step1 = sweep.step(16, 'g1', (id) => ({ id, revision: 'g1', allowed: true, current: true }));
  assert.equal(step1.state, 'pending');
  assert.equal(step1.examined, 16);
  assert.equal(sweep.recheck(['r0'], 'g1', (id) => ({ id, revision: 'g1', allowed: true, current: true })).state, 'check-content');
  // Epoch change immediately invalidates.
  assert.equal(sweep.recheck(['r0'], 'g2', (id) => ({ id, revision: 'g2', allowed: true, current: true })).state, 'invalidated');

  // Monotone peel extracts exact minimal support {3, 17, 42}.
  const needed = new Set([3, 17, 42]);
  const peeled = peel(64, (keep) => [...needed].every((id) => keep(id)), { monotone: true });
  assert.equal(peeled.state, 'candidate');
  assert.deepEqual(peeled.answer, [3, 17, 42]);
  assert.equal(peeled.automaticPush, false);
  assert.equal(peel(64, () => true, { monotone: false }).state, 'unsupported');
});

test('Codex 03 integration: createColdSweepCursor, planPulseEvidenceTree, and EchoGraphHmmTracker', () => {
  const db = new DatabaseSync(':memory:');
  db.exec(`
    CREATE TABLE echo_index_sources(echo_source_id TEXT PRIMARY KEY, state TEXT, generation INTEGER, namespace TEXT, source_sha256 TEXT);
    CREATE TABLE echo_words(echo_source_id TEXT, session TEXT, word_ord INTEGER, seq INTEGER, role TEXT, truncated INTEGER, content_class TEXT, text TEXT);
  `);
  db.prepare(`INSERT INTO echo_index_sources VALUES('src-1','committed',1,'v4log','sha-aaa')`).run();
  for (let i = 1; i <= 5; i++) {
    db.prepare(`INSERT INTO echo_words VALUES('src-1',?, ?, ?, 'user', 0, 'dialogue', ?)`).run(
      i <= 3 ? 'sess-a' : 'sess-b',
      i,
      i,
      `正常用户原话 ${i}`,
    );
  }
  const fakeStore = {
    db,
    echoOpen(ptr, { echoSourceId }) {
      const m = /^v4log:([^#]+)#seq=(\d+)$/.exec(ptr);
      if (!m) throw new Error('bad ptr');
      const row = db.prepare('SELECT * FROM echo_words WHERE echo_source_id=? AND session=? AND seq=?').get(echoSourceId, m[1], Number(m[2]));
      if (!row) throw new Error('missing');
      return {
        kind: 'word',
        ptr,
        source: { echoSourceId },
        word: { session: row.session, role: row.role, truncated: Boolean(row.truncated), kind: 'human', text: row.text },
      };
    },
  };

  const cursor = createColdSweepCursor(fakeStore, { sourceId: 'src-1', batchSize: 3 });
  const s1 = cursor.step(3);
  assert.equal(s1.ok, true);
  assert.equal(s1.examined, 3);
  assert.equal(s1.state, 'pending');
  const s2 = cursor.step(3);
  assert.equal(s2.ok, true);
  assert.equal(s2.examined, 2);
  assert.equal(s2.state, 'covered');
  assert.equal(cursor.recheck(['v4log:sess-a#seq=1']).ok, true);

  // Generation bump invalidates sweep fail-closed.
  db.prepare(`UPDATE echo_index_sources SET generation=2 WHERE echo_source_id='src-1'`).run();
  assert.equal(cursor.recheck(['v4log:sess-a#seq=1']).ok, false);
  db.close();

  // Two-stage planPulseEvidenceTree + coverageForecast.
  const planned = planPulseEvidenceTree(
    [
      { keys: ['k'], facts: [{ id: 'u1', revision: 'r1', allowed: true, current: true, cost: 2, values: ['x'] }] },
      { keys: ['k'], facts: [{ id: 'u2', revision: 'r1', allowed: true, current: true, cost: 3, values: ['x'] }] },
    ],
    [[0, 1]],
    {
      requirements: ['reqA', 'reqB'],
      sharedUnits: [
        { id: 'u1', available: true, cost: 2, covers: ['reqA'] },
        { id: 'u2', available: true, cost: 3, covers: ['reqB'] },
      ],
    },
  );
  assert.equal(planned.status, 'candidate');
  assert.equal(planned.proof?.complete, true);
  assert.equal(planned.proof?.cost, 5);
  assert.ok(coverageForecast(64, 8, 2, 4)?.disjointKeep > 0);

  // EchoGraphHmmTracker bounded structural delta + bridge + cold sweep + reset cleanup.
  const tracker = createEchoGraphHmmTracker();
  const d1 = tracker.recordStructuralDelta({ sessionId: 's-hmm', scope: 'sc', id: 'p1', rev: 1, role: 'P', name: '小树' });
  assert.equal(d1.ok, true);
  assert.equal(d1.automaticPush, false);
  const b1 = tracker.planStructuralBridge({
    sessionId: 's-hmm',
    bags: [
      { keys: ['x'], facts: [{ id: 'a', revision: '1', allowed: true, current: true, cost: 1, values: ['k'] }] },
      { keys: ['x'], facts: [{ id: 'b', revision: '1', allowed: true, current: true, cost: 2, values: ['k'] }] },
      { keys: ['x'], facts: [{ id: 'c', revision: '1', allowed: true, current: true, cost: 3, values: ['k'] }] },
    ],
    edges: [[0, 1], [1, 2]],
  });
  assert.equal(b1.ok, true);
  assert.equal(b1.structuralBridgeCandidates.length, 2); // Capped <= 2
  assert.equal(b1.automaticPush, false);
  assert.equal(tracker.resetSession('s-hmm').ok, true);
});

// ── 3. Codex Issue 07: Reverse Proof Invalidation, Bounded Replay, Five-Layer Topic Card, L_m Aside ──

test('Codex 07: createProofSupportIndex propagates invalidation only along affected proofs and rejects cycles', () => {
  const idx = createProofSupportIndex({
    claimSingle: [['rootA', 'rootB']],
    claimDual: [['rootA'], ['rootC']],
    claimOther: [['rootD']],
  });
  const t1 = idx.invalidate('rootA');
  assert.deepEqual(t1, { claimDual: 'other-proof', claimSingle: 'review' });
  assert.equal(idx.isSupported('claimSingle'), false);
  assert.equal(idx.isSupported('claimDual'), true);
  assert.deepEqual(idx.surviving('claimDual'), [['rootC']]);
  assert.equal(idx.isSupported('claimOther'), true);

  assert.throws(() => createProofSupportIndex({ a: [['b']], b: [['a']] }), /cyclic proof support/);
  assert.throws(() => createProofSupportIndex({ a: [] }), /empty proof/);
});

test('Codex 07: scoreBoundedReplay matches revision.md §7 worst-single-group lower bound & Ville barrier', () => {
  const g10 = Array(10).fill(1);
  const r10 = scoreBoundedReplay(g10, { stake: 0.5, candidateIndex: 1, alphaBudget: 0.05 });
  assert.ok(Math.abs(r10.raw - 57.6650390625) < 1e-9);
  assert.ok(Math.abs(r10.lower - 19.2216796875) < 1e-9);
  assert.equal(r10.threshold, 40);
  assert.equal(r10.allowed, false);
  assert.equal(r10.state, 'hold');

  const g12 = Array(12).fill(1);
  const r12 = scoreBoundedReplay(g12, { stake: 0.5, candidateIndex: 1, alphaBudget: 0.05 });
  assert.ok(Math.abs(r12.lower - 43.248779296875) < 1e-9);
  assert.equal(r12.allowed, true);
  assert.equal(r12.state, 'eligible-for-sandbox');
  assert.equal(r12.automaticFactWrite, false);

  const r12Idx2 = scoreBoundedReplay(g12, { stake: 0.5, candidateIndex: 2, alphaBudget: 0.05 });
  assert.equal(r12Idx2.threshold, 120);
  assert.equal(r12Idx2.allowed, false);
});

test('Codex 07: topic card five-layer separation and reverse root invalidation never revive withdrawn assertions', () => {
  const rows = [
    { rowId: 1, topic: '发布策略', text: '撤回：仅发内部版', status: 'withdrawn', ref: 'v4log:s1#seq=1' },
    { rowId: 2, topic: '发布策略', text: '等正式版一起发布', status: 'active', ref: 'v4log:s1#seq=2', scope: 'release', proofRoots: ['v4log:s1#seq=2'] },
  ];
  const activeCard = projectTopicCard(rows, { authorized: true });
  assert.equal(activeCard.ok, true);
  assert.equal(activeCard.items[0].state, 'active');
  assert.equal(activeCard.items[0].layers.conditions.scope, 'release');
  assert.equal(activeCard.items[0].layers.conditions.network, null);
  assert.equal(activeCard.items[0].layers.usageDecision.action, 'single');

  // Withdrawing the only active proof root drops state to unresolved (does NOT revive row 1).
  const invalidated = buildTopicCardFromLedger(rows, {
    authorized: true,
    withdrawnRoots: ['v4log:s1#seq=2'],
  });
  assert.equal(invalidated.items[0].state, 'unresolved');
  assert.equal(invalidated.items[0].layers.rule.proofStatus, 'review');
  assert.equal(invalidated.items[0].layers.usageDecision.action, 'review');
});

test('Codex 07 §9: evaluateAsideSurfaceValue and selectNaturalAside enforce quiet/contrast/hard pre-filter', () => {
  // Disputed r=1, d=0 -> contrast (L_pair = 1 > 0), single/foreground/cache excluded!
  const sDisputed = evaluateAsideSurfaceValue({
    relevance: 1,
    interval: [0.2, 0.8],
    disturbance: 0,
    available: ['foreground', 'cache', 'contrast'],
    disputed: true,
  });
  assert.equal(sDisputed.choice, 'contrast');
  assert.equal(sDisputed.bounds.contrast, 1);
  assert.equal('foreground' in sDisputed.bounds, false);
  assert.equal('cache' in sDisputed.bounds, false);

  // Off-topic r=0.2 -> quiet wins (L_pair = -0.6 < 0).
  const sQuiet = evaluateAsideSurfaceValue({
    relevance: 0.2,
    interval: [0.2, 0.8],
    disturbance: 0,
    available: ['foreground', 'cache', 'contrast'],
    disputed: true,
  });
  assert.equal(sQuiet.choice, 'quiet');

  // Resolved [0.9, 1], r=1, d=0 -> cache (2.0 > contrast 1.0).
  const sResolved = evaluateAsideSurfaceValue({
    relevance: 1,
    interval: [0.9, 1],
    disturbance: 0,
    available: ['foreground', 'cache', 'contrast'],
    disputed: false,
  });
  assert.equal(sResolved.choice, 'cache');
  assert.ok(Math.abs(sResolved.bounds.cache - 2) < 1e-9);

  // selectNaturalAside: unauthorized/withdrawn filtered out even with high score.
  const blocked = selectNaturalAside({
    stage: 'L1',
    verdict: 'high',
    confidence: 0.95,
    results: [
      { ptr: 'v4log:s1#seq=1', score: 0.99, snippet: '私密', allowed: false },
      { ptr: 'v4log:s1#seq=2', score: 0.98, snippet: '已撤回规则', withdrawn: true },
    ],
  });
  assert.equal(blocked, null);

  // Disputed selectNaturalAside emits exclusive [双侧对照旁注 · 只读] when r=1 and >=2 valid originals.
  const contrastAside = selectNaturalAside({
    stage: 'L1',
    verdict: 'high',
    confidence: 0.9,
    topicCard: { state: 'conflict' },
    results: [
      { ptr: 'v4log:s1#seq=1', echoSourceId: 'src-a', score: 0.9, snippet: '旧版联网读取前台工作区' },
      { ptr: 'v4log:s1#seq=2', echoSourceId: 'src-b', score: 0.85, snippet: '新版离线优先读取本地缓存' },
    ],
  }, { relevance: 1, disturbance: 0 });
  assert.ok(contrastAside);
  assert.equal(contrastAside.contrastAside, true);
  assert.ok(contrastAside.text.includes('[双侧对照旁注 · 只读]'));
  assert.ok(contrastAside.text.includes(ECHO_ASIDE_MARKER));
  assert.equal(contrastAside.text.includes('[对话约束旁注 · 只读]'), false);

  // Disputed with low relevance returns null (quiet).
  const quietAside = selectNaturalAside({
    stage: 'L1',
    verdict: 'high',
    confidence: 0.9,
    topicCard: { state: 'conflict' },
    results: [
      { ptr: 'v4log:s1#seq=1', echoSourceId: 'src-a', score: 0.9, snippet: '旧版联网读取前台工作区' },
      { ptr: 'v4log:s1#seq=2', echoSourceId: 'src-b', score: 0.85, snippet: '新版离线优先读取本地缓存' },
    ],
  }, { relevance: 0.2, disturbance: 0 });
  assert.equal(quietAside, null);
});

// ── 4. #144 §3 Acyclic Import DAG Guard ──

test('#144 §3: leaf math modules have zero back-imports to echo-kernel or context-manager', () => {
  const leafFiles = [
    new URL('../src/memory/echo-proof.mjs', import.meta.url),
    new URL('../src/memory/echo-pulse-math.mjs', import.meta.url),
    new URL('../src/memory/echo-dialogue-constraints.mjs', import.meta.url),
    new URL('../src/memory/echo-topic-card.mjs', import.meta.url),
  ];
  for (const url of leafFiles) {
    const src = fs.readFileSync(url, 'utf8');
    assert.equal(/echo-kernel\.mjs|context-manager\.mjs/.test(src), false, `Forbidden back-import in ${url.pathname}`);
  }
});
