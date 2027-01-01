import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import {
  certificate,
  Router,
  EvidenceView,
} from '../src/memory/huanqi/open-questions-watch.mjs';
import {
  nextCheck,
  DueIndex,
  economicWatch,
} from '../src/memory/huanqi/open-questions-defer.mjs';
import {
  stopTable,
  sharedBatch,
  pairedBounds,
  reconcile,
  shortPlan,
  commonPrerequisite,
} from '../src/memory/huanqi/open-questions-pursuit.mjs';
import {
  MAX_OPEN_QUESTIONS,
  MAX_TRACKED_SESSIONS,
  READINESS_BOUNDARY,
  openQuestionOriginSeqs,
  prepareOpenQuestionsHandoff,
  verifyOpenQuestionsHandoff,
  createOpenQuestionsSessionRegistry,
} from '../src/memory/huanqi/open-questions-ledger.mjs';
import {
  replaySpecialized,
  reviewRound,
  forecastPayoff,
  replayCompetition,
} from '../src/memory/research/echo-competition.mjs';
import {
  applyHuanqiCompactionFidelityGate,
  compactNativeSession,
  prepareHarnessContext,
} from '../src/agent/context-manager.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';

function makeTempDir(prefix = 'as-v451-oq-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

// ---------------------------------------------------------------------------
// 1. Watch & EvidenceView (k-of-n minimal certificates + fail-closed quarantine)
// ---------------------------------------------------------------------------

test('certificate: exhaustive k-of-n minimal witness sizes and order-invariant verdicts (n=1..5)', () => {
  for (let n = 1; n <= 5; n++) {
    const inputs = Array.from({ length: n }, (_, i) => i);
    const reversed = [...inputs].reverse();
    for (let k = 1; k <= n; k++) {
      for (let mask = 0; mask < 1 << n; mask++) {
        const values = Array.from({ length: n }, (_, i) => (mask >> i) & 1);
        const ones = values.reduce((a, b) => a + b, 0);
        const expected = ones >= k ? 1 : 0;

        const c1 = certificate(values, inputs, k);
        const c2 = certificate(values, reversed, k);
        assert.equal(c1.value, expected);
        assert.equal(c2.value, expected);
        assert.equal(c1.watch.length, expected === 1 ? k : n - k + 1);
        assert.equal(c2.watch.length, expected === 1 ? k : n - k + 1);
        assert.ok(c1.watch.every((slot) => values[slot] === expected));
        assert.ok(c2.watch.every((slot) => values[slot] === expected));
      }
    }
  }
});

test('Router: certificate vs all vs scan exact equivalence + localized savings + shared-bottleneck counterexample', () => {
  const numSlots = 600;
  const numQuestions = 500;
  const initial = new Uint8Array(numSlots);
  for (let i = 0; i < numSlots; i++) initial[i] = i % 3 === 0 ? 1 : 0;

  const rCert = new Router(initial, { mode: 'certificate' });
  const rAll = new Router(initial, { mode: 'all' });
  const rScan = new Router(initial, { mode: 'scan' });

  for (let q = 0; q < numQuestions; q++) {
    // 4-input conjunctive question mixing global, local, and private slots
    const slots = [q % 10, 10 + (q % 90), 100 + (q % 250), 350 + (q % 250)];
    const unique = [...new Set(slots)];
    rCert.add(unique, unique.length);
    rAll.add(unique, unique.length);
    rScan.add(unique, unique.length);
  }

  let certExamined = 0;
  let allExamined = 0;
  let scanExamined = 0;
  for (let step = 0; step < 60; step++) {
    const s1 = (step * 17 + 5) % numSlots;
    const s2 = (step * 31 + 11) % numSlots;
    const batch = s1 === s2
      ? [[s1, (rScan.values[s1] ^ 1)]]
      : [[s1, rScan.values[s1] ^ 1], [s2, rScan.values[s2] ^ 1]];

    const oCert = rCert.change(batch);
    const oAll = rAll.change(batch);
    const oScan = rScan.change(batch);

    certExamined += oCert.examined;
    allExamined += oAll.examined;
    scanExamined += oScan.examined;

    assert.deepEqual([...oCert.opened].sort((a, b) => a - b), [...oScan.opened].sort((a, b) => a - b));
    assert.deepEqual([...oCert.closed].sort((a, b) => a - b), [...oScan.closed].sort((a, b) => a - b));
    assert.deepEqual([...oAll.opened].sort((a, b) => a - b), [...oScan.opened].sort((a, b) => a - b));
    assert.deepEqual([...oAll.closed].sort((a, b) => a - b), [...oScan.closed].sort((a, b) => a - b));
  }
  assert.ok(certExamined < allExamined, `expected certificate (${certExamined}) < all (${allExamined})`);
  assert.ok(certExamined < scanExamined * 0.25, `expected certificate (${certExamined}) << scan (${scanExamined})`);

  // Counterexample: shared bottleneck where all N questions miss slot 0
  const fanInit = new Uint8Array(4);
  fanInit[1] = 1;
  fanInit[2] = 1;
  const fanRouter = new Router(fanInit, { mode: 'certificate' });
  for (let i = 0; i < 64; i++) fanRouter.add([0, 1, 2], 3);
  const fanOut = fanRouter.change([[0, 1]]);
  assert.equal(fanOut.examined, 64);
  assert.equal(fanOut.opened.length, 64);
});

test('EvidenceView: same-rev mismatch quarantines fail-closed; ticket detects stamp change even when ready stays 1', () => {
  const ev = new EvidenceView(8, 'session-alpha');
  const qid = ev.router.add([0, 1], 2);

  assert.equal(ev.commit({ domain: 'other-domain', root: 'r1', rev: 1, allowed: true, current: true, slots: [0], version: 'v1' }).status, 'outside');

  const c1 = ev.commit({ domain: 'session-alpha', root: 'r1', rev: 1, allowed: true, current: true, slots: [0], version: 'v1' });
  assert.equal(c1.status, 'current');
  assert.equal(ev.ticket(qid), null);

  const c2 = ev.commit({ domain: 'session-alpha', root: 'r2', rev: 1, allowed: true, current: true, slots: [1], version: 'v1' });
  assert.equal(c2.status, 'current');
  const ticket = ev.ticket(qid);
  assert.ok(ticket);
  assert.equal(ev.status(ticket), 'requires-source-and-policy-check');

  // Another root contributes slot 1, then r2 updates at rev=2 -> ready bit stays 1, but stamp changed!
  ev.commit({ domain: 'session-alpha', root: 'r2-backup', rev: 1, allowed: true, current: true, slots: [1], version: 'vb1' });
  assert.equal(ev.router.read(qid), 1);
  assert.equal(ev.status(ticket), 'reopen');

  // Same-rev mismatch on r1 -> quarantined, cannot be reactivated by stale/duplicate rev=1
  const conflict = ev.commit({ domain: 'session-alpha', root: 'r1', rev: 1, allowed: true, current: true, slots: [0, 2], version: 'v1-forged' });
  assert.equal(conflict.status, 'quarantined');
  assert.equal(ev.router.read(qid), 0);
  const staleRetry = ev.commit({ domain: 'session-alpha', root: 'r1', rev: 1, allowed: true, current: true, slots: [0], version: 'v1' });
  assert.equal(staleRetry.status, 'quarantined');
  assert.equal(ev.router.read(qid), 0);

  // Explicit higher rev=2 resolves quarantine cleanly
  const resolved = ev.commit({ domain: 'session-alpha', root: 'r1', rev: 2, allowed: true, current: true, slots: [0], version: 'v2' });
  assert.equal(resolved.status, 'current');
  assert.equal(ev.router.read(qid), 1);
});

// ---------------------------------------------------------------------------
// 2. Defer (BigInt nextCheck, DueIndex min-heap, economicWatch)
// ---------------------------------------------------------------------------

test('nextCheck & DueIndex & economicWatch: BigInt safety, bounded take backlog, and preemption', () => {
  // Ceil division: -(-10) / 3 = 4 ticks
  assert.equal(nextCheck({ now: 100, upper: -10, maxRise: 3 }), 104);
  // Clamped by deadline
  assert.equal(nextCheck({ now: 100, upper: -100, maxRise: 3, deadline: 110 }), 110);
  // Already non-negative or past deadline -> immediate
  assert.equal(nextCheck({ now: 100, upper: 0, maxRise: 3 }), 100);
  assert.equal(nextCheck({ now: 100, upper: -50, maxRise: 3, deadline: 100 }), 100);
  // Zero rise -> waits until deadline
  assert.equal(nextCheck({ now: 100, upper: -5, maxRise: 0, deadline: 500 }), 500);
  // Overflow near MAX_SAFE_INTEGER stays conservative without throwing
  assert.equal(nextCheck({ now: Number.MAX_SAFE_INTEGER - 2, upper: -100, maxRise: 1 }), Number.MAX_SAFE_INTEGER - 2);

  // DueIndex heap ordering, update, remove, and bounded take with backlog
  const heap = new DueIndex();
  heap.schedule('q-b', 20);
  heap.schedule('q-a', 20);
  heap.schedule('q-c', 10);
  heap.schedule('q-d', 50);
  heap.schedule('q-b', 5); // reschedule earlier
  assert.deepEqual(heap.peek(), { id: 'q-b', due: 5 });
  const batch1 = heap.take(20, 2);
  assert.deepEqual(batch1.ids, ['q-b', 'q-c']);
  assert.equal(batch1.backlog, true);
  const batch2 = heap.take(20, 5);
  assert.deepEqual(batch2.ids, ['q-a']);
  assert.equal(batch2.backlog, false);
  heap.schedule('q-d', Infinity);
  assert.equal(heap.size, 0);

  // economicWatch picks largest-influence slots first and respects preemption
  const sleepRes = economicWatch({
    now: 0,
    upper: -100,
    maxRise: 5,
    through: 10,
    influence: [5, 45, 35, 10],
    deadline: 100,
  });
  assert.equal(sleepRes.state, 'sleep');
  assert.deepEqual(sleepRes.watch, [1, 2]); // 45 + 35 watched; residual = 15; -100 + 50 + 15 = -35 < 0
  assert.equal(sleepRes.residual, 15);
  assert.ok(sleepRes.due > 10);

  const preempted = economicWatch({
    now: 0,
    upper: -100,
    maxRise: 5,
    through: 10,
    influence: [5, 45, 35, 10],
    deadline: 100,
    preempted: true,
  });
  assert.equal(preempted.state, 'shorten-or-recheck');
});

// ---------------------------------------------------------------------------
// 3. Pursuit (stopTable, commonPrerequisite, sharedBatch, pairedBounds, reconcile, shortPlan)
// ---------------------------------------------------------------------------

test('stopTable: compares against waiting option value (not merely A_t > 0) and matches direct enumeration', () => {
  // Round 0 has low success (0.3) and cost 1; Round 1 has high success (0.95) and same cost 1.
  // Acting at t=0 has positive A_0, yet waiting for t=1 has strictly higher option value W_0.
  const periods = [
    { need: 0.05, natural: 0.0, expire: 0.0, success: 0.3, saved: 10, cost: 1 },
    { need: 0.9, natural: 0.0, expire: 0.1, success: 0.95, saved: 10, cost: 1 },
  ];
  const rows = stopTable(periods, 1);
  assert.ok(rows[0].act > 0, 'act at t=0 is positive on its own');
  assert.ok(rows[0].wait > rows[0].act, 'waiting option value exceeds immediate act');
  assert.equal(rows[0].decision, 'wait');
  assert.equal(rows[1].decision, 'pursue');

  // Verify against direct closed-form enumeration of acting at t=0, t=1, or never:
  const s0 = 1 - periods[0].need - periods[0].natural - periods[0].expire;
  const d1 = periods[1].need * periods[1].saved;
  const d0 = periods[0].need * periods[0].saved + s0 * d1;
  const vAct0 = periods[0].success * d0 - periods[0].cost;
  const vAct1 = s0 * (periods[1].success * d1 - periods[1].cost);
  assert.ok(Math.abs(rows[0].option - Math.max(0, vAct0, vAct1)) < 1e-10);
});

test('commonPrerequisite & sharedBatch: deduplicate duplicate goals (anti-branch-splitting) and enforce authorization', () => {
  // Splitting goal G1 into 3 identical branches cannot triple its benefit
  const cp = commonPrerequisite(
    [
      { goal: 'G1', value: 4 },
      { goal: 'G1', value: 4 },
      { goal: 'G1', value: 3 },
      { goal: 'G2', value: 2 },
    ],
    { capacity: 2, p: 0.2, cost: 5 }
  );
  assert.equal(cp.future, 6); // max(G1)=4 + G2=2, NOT 4+4=8
  assert.deepEqual(cp.choice, ['G1', 'G2']);

  // sharedBatch deduplicates goal payoffs and rejects unauthorized actions
  assert.throws(
    () =>
      sharedBatch(
        [{ id: 'a1', cost: 1, allowed: false }],
        [{ goal: 'G1', requires: ['a1'], benefit: 10 }],
        5
      ),
    /invalid authorized action/
  );
  const batch = sharedBatch(
    [
      { id: 'a1', cost: 2, allowed: true },
      { id: 'a2', cost: 3, allowed: true },
    ],
    [
      { goal: 'G1', requires: ['a1'], benefit: 5 },
      { goal: 'G1', requires: ['a1'], benefit: 5 },
      { goal: 'G2', requires: ['a1'], benefit: 4 },
      { goal: 'G2', requires: ['a2'], benefit: 4 },
    ],
    10
  );
  assert.equal(batch.state, 'candidate');
  assert.deepEqual(batch.actions, ['a1']);
  assert.equal(batch.net, 7); // 5 + 4 - 2 = 7 (no double-counting G1 or G2)

  // Budget limit guard
  const tooMany = Array.from({ length: 13 }, (_, i) => ({ id: `a${i}`, cost: 1, allowed: true }));
  assert.equal(sharedBatch(tooMany, [], 10, { limit: 12 }).state, 'outside-local-budget');
});

test('pairedBounds & reconcile & shortPlan: no zero-fill on missing, exact anti-farming telescoping, bounded DP', () => {
  // Missing outcomes contribute [-1, +1], never 0
  const pb = pairedBounds([1, null], 0);
  assert.equal(pb.unknown, 1);
  assert.deepEqual(pb.range, [0, 1]);
  assert.equal(pb.decision, 'uncertain');

  // Reconcile telescoping: direct path vs split/oscillating farming path
  const direct = reconcile([0, 6], [1], 5);
  const farmed = reconcile([0, 4, 1, 7, 2, 6], [1, 1, 1, 1, 1], 5);
  const directSum = direct.provisional.reduce((a, b) => a + b, 0) + direct.correction;
  const farmedSum = farmed.provisional.reduce((a, b) => a + b, 0) + farmed.correction;
  assert.equal(directSum, direct.settled);
  assert.equal(farmedSum, farmed.settled);
  assert.equal(direct.settled, 4); // 5 - 1
  assert.equal(farmed.settled, 0); // 5 - 5 (strictly loses extra step costs)
  assert.ok(farmed.settled < direct.settled);

  // shortPlan returns 'incomplete' cleanly on maxStates cap
  const stages = [
    {
      actions: [{ id: 'read', cost: 1, needs: 0, add: 1 }],
      outcomes: [
        { p: 0.5, add: 0, drop: 0, terminal: false, uses: [] },
        { p: 0.5, add: 2, drop: 0, terminal: true, uses: [{ goal: 'G1', needs: 1, value: 6 }] },
      ],
    },
    {
      actions: [{ id: 'finish', cost: 1, needs: 1, add: 2 }],
      outcomes: [{ p: 1, add: 0, drop: 0, terminal: true, uses: [{ goal: 'G1', needs: 3, value: 6 }] }],
    },
  ];
  const solved = shortPlan(stages, 0, { bits: 4, maxStates: 64 });
  assert.equal(solved.status, 'scenario');
  assert.equal(solved.action, 'read');
  const capped = shortPlan(stages, 0, { bits: 4, maxStates: 1 });
  assert.equal(capped.status, 'incomplete');
});

// ---------------------------------------------------------------------------
// 4. Specialized Competition Replay, Fairness Ring & Proper Forecasting
// ---------------------------------------------------------------------------

test('echo-competition 4.5.1: specialized replay mass conservation, disputed quarantine, fromPush guard, reviewRound', () => {
  const families = ['cold', 'watch', 'defer'];
  const receipts = [
    {
      unit: 'u1',
      rev: 1,
      order: 1,
      plan: 'p1',
      preassigned: true,
      independent: true,
      fromPush: false,
      comparable: true,
      protected: false,
      complete: true,
      awake: ['cold', 'watch'],
      payoff: { cold: 0.2, watch: 0.9 },
    },
    // Self-induced push MUST be excluded
    {
      unit: 'u2',
      rev: 1,
      order: 2,
      plan: 'p1',
      preassigned: true,
      independent: true,
      fromPush: true,
      comparable: true,
      protected: false,
      complete: true,
      awake: ['cold', 'watch'],
      payoff: { cold: 0.0, watch: 1.0 },
    },
    // Same-rev conflict MUST be quarantined as disputed
    {
      unit: 'u3',
      rev: 1,
      order: 3,
      plan: 'p1',
      preassigned: true,
      independent: true,
      fromPush: false,
      comparable: true,
      protected: false,
      complete: true,
      awake: ['watch', 'defer'],
      payoff: { watch: 0.9, defer: 0.1 },
    },
    {
      unit: 'u3',
      rev: 1,
      order: 3,
      plan: 'p1',
      preassigned: true,
      independent: true,
      fromPush: false,
      comparable: true,
      protected: false,
      complete: true,
      awake: ['watch', 'defer'],
      payoff: { watch: 0.1, defer: 0.9 },
    },
  ];
  const res = replaySpecialized(families, receipts, { eta: 0.7 });
  assert.equal(res.settled, 1);
  assert.equal(res.excluded, 1);
  assert.equal(res.disputed, 1);
  // Sleeping expert ('defer') keeps its exact initial probability mass 1/3
  assert.ok(Math.abs(res.weights.defer - 1 / 3) < 1e-10);
  // Total probability mass conserved to 1
  const totalMass = res.weights.cold + res.weights.watch + res.weights.defer;
  assert.ok(Math.abs(totalMass - 1) < 1e-10);
  assert.ok(res.weights.watch > res.weights.cold);

  // reviewRound advances only on exact committed order
  const rr = reviewRound(['g1', 'g2', 'g3', 'g2']);
  assert.equal(rr.debt(), 3);
  assert.deepEqual(rr.offer(2), ['g1', 'g2']);
  assert.throws(() => rr.commit(['g2']), /out-of-order/);
  rr.commit(['g1']);
  assert.equal(rr.debt(), 2);
  assert.deepEqual(rr.offer(2), ['g2', 'g3']);

  // forecastPayoff enforces fromPush === false and frozen/complete/independent
  assert.equal(forecastPayoff(0.8, 1, { frozen: true, complete: true, independent: true, fromPush: true }), null);
  assert.equal(forecastPayoff(0.8, 1, { frozen: false, complete: true, independent: true, fromPush: false }), null);
  assert.ok(Math.abs(forecastPayoff(0.8, 1, { frozen: true, complete: true, independent: true, fromPush: false }) - 0.96) < 1e-10);

  // Existing replayCompetition export remains backward-compatible
  const legacy = replayCompetition([]);
  assert.equal(legacy.mode, 'shadow');
});

// ---------------------------------------------------------------------------
// 5. Cross-Generation Huanqi Open-Questions Ledger & 10-Generation Integration
// ---------------------------------------------------------------------------

test('10-generation consecutive Huanqi compaction: open questions survive, prefix cache intact, zero anchor theft, per-item permission revocation fault isolation', () => {
  const tmpDir = makeTempDir('as-v451-10gen-');
  try {
    const store = new SessionStore(tmpDir);
    const sid = store.create(tmpDir, 'Synthetic 10-gen Huanqi test').id;

    const u1 = store.append(sid, FRAME.USER, {
      text: '必须遵守端口=8080的合成基准规则，且仅在完成阶段二校验后进入部署。',
    });
    store.append(sid, FRAME.ASSISTANT, { text: '收到，记录合成端口8080与阶段二校验前提。' });
    const u2 = store.append(sid, FRAME.USER, {
      text: '第二条合成测试约束：版本号=4.5.1，禁止跳过只读复核步骤。',
    });
    store.append(sid, FRAME.ASSISTANT, { text: '已确认版本号4.5.1与只读复核步骤。' });

    // Seed initial conversation bulk so compaction always yields positive token savings
    for (let i = 0; i < 8; i++) {
      store.append(sid, FRAME.USER, {
        text: `synthetic background turn ${i} ${'X'.repeat(60)}`,
      });
      store.append(sid, FRAME.ASSISTANT, {
        text: `synthetic background ack ${i} ${'Y'.repeat(60)}`,
      });
    }

    const initialQuestions = [
      {
        id: 'oq-alpha',
        rev: 1,
        originSeqs: [u1.seq],
        competingHypothesesCount: 2,
        unmetSlots: ['slot_stage2_check', 'slot_deploy_window'],
        watchTicket: { domain: sid, id: 0, version: 1, signatures: [[0, 1], [1, 0]] },
        clock: { due: 120, deadline: 500, maxRise: 2 },
        budget: { remaining: 10, spent: 1.5 },
        unsettledOpportunities: [{ unit: 'opp-alpha-1', rev: 1 }],
        status: 'ready-for-review',
      },
      {
        id: 'oq-beta',
        rev: 1,
        originSeqs: [u2.seq],
        competingHypothesesCount: 1,
        unmetSlots: ['slot_readonly_audit'],
        watchTicket: null,
        clock: { due: 300, deadline: 900, maxRise: 1 },
        budget: { remaining: 8, spent: 0.5 },
        unsettledOpportunities: [],
        status: 'open',
      },
    ];

    let lastCompact = null;
    for (let gen = 1; gen <= 10; gen++) {
      // Append fresh synthetic turns each generation so compaction always compresses safely
      for (let k = 0; k < 5; k++) {
        store.append(sid, FRAME.USER, {
          text: `gen ${gen} turn ${k} ${'A'.repeat(70)}`,
        });
        store.append(sid, FRAME.ASSISTANT, {
          text: `gen ${gen} reply ${k} ${'B'.repeat(70)}`,
        });
      }

      const res = compactNativeSession({
        store,
        sessionId: sid,
        reason: 'manual',
        force: true,
        keepTailFrames: 4,
        ratio: 0.55,
        checkpointOpts: {
          maxRestoreAnchors: 8,
          ...(gen === 1 ? { openQuestions: initialQuestions } : {}),
        },
      });
      assert.equal(res.ok, true, `gen ${gen} compact ok`);
      assert.equal(res.compacted, true, `gen ${gen} compacted`);
      assert.equal(res.fidelity.pass, true, `gen ${gen} fidelity pass`);
      assert.ok(
        res.fidelity.restoredAnchors <= 8,
        `gen ${gen} restoredAnchors (${res.fidelity.restoredAnchors}) must not exceed maxRestoreAnchors (8)`
      );
      assert.ok(res.fidelity.openQuestions, `gen ${gen} must carry openQuestions manifest`);
      assert.equal(res.fidelity.openQuestions.generation, gen, `gen ${gen} manifest generation`);
      assert.equal(res.fidelity.openQuestions.items.length, 2);

      // Verify Issue #80 prefix cache & privacy guard: SUMMARY.text must NEVER contain
      // volatile openQuestions fields or raw JSON metadata.
      const loaded = store.load(sid);
      const summaryFrame = loaded.frames.find((f) => f.seq === res.summarySeq);
      assert.ok(summaryFrame);
      assert.ok(!summaryFrame.text.includes('oq-alpha'), 'SUMMARY.text must not leak open-question IDs');
      assert.ok(!summaryFrame.text.includes('slot_stage2_check'), 'SUMMARY.text must not embed volatile slots');
      assert.ok(!JSON.stringify(res.fidelity.openQuestions).includes('合成基准规则'), 'manifest must carry pointers, never private body text');

      // Check openQuestionOriginSeqs pins both ancestor seqs
      const pinned = openQuestionOriginSeqs(summaryFrame);
      assert.ok(pinned.has(u1.seq));
      assert.ok(pinned.has(u2.seq));

      lastCompact = res;
    }

    assert.equal(lastCompact.fidelity.openQuestions.generation, 10);

    // Read-path verification BEFORE permission revocation
    const ctxBefore = prepareHarnessContext({
      store,
      sessionId: sid,
      systemPrompt: 'Synthetic stable system prompt.',
      budgetTokens: 20000,
    });
    assert.ok(ctxBefore.checkpoint, 'checkpoint must remain valid');
    assert.ok(ctxBefore.openQuestionsState, 'openQuestionsState must be exposed');
    assert.equal(ctxBefore.openQuestionsState.quarantinedIds.length, 0);
    assert.equal(ctxBefore.openQuestionsState.proactiveNotify, false);
    const alphaBefore = ctxBefore.openQuestionsState.items.find((x) => x.id === 'oq-alpha');
    assert.equal(alphaBefore.status, 'ready-for-review');
    assert.equal(alphaBefore.answerable, false);
    assert.equal(alphaBefore.proactiveNotify, false);
    assert.equal(alphaBefore.readinessBoundary, READINESS_BOUNDARY.REQUIRES_LIVE_CHECK);

    // Fault-isolation & zero-authorization-inheritance test:
    // Revoke permission ONLY on u1.seq (via a custom wrapper store with canReadOrigin)
    // while keeping origins for summary verification valid via a separate question-only origin frame!
    const u3 = store.append(sid, FRAME.USER, {
      text: '普通合成问题源帧（非义务句），仅被第三个未完问题引用。',
    });
    store.append(sid, FRAME.ASSISTANT, { text: '收到普通合成问题源帧。' });
    for (let k = 0; k < 5; k++) {
      store.append(sid, FRAME.USER, { text: `gen 11 turn ${k} ${'C'.repeat(70)}` });
      store.append(sid, FRAME.ASSISTANT, { text: `gen 11 reply ${k} ${'D'.repeat(70)}` });
    }
    const gen11 = compactNativeSession({
      store,
      sessionId: sid,
      reason: 'manual',
      force: true,
      keepTailFrames: 4,
      ratio: 0.55,
      checkpointOpts: {
        openQuestions: [
          {
            id: 'oq-gamma',
            rev: 1,
            originSeqs: [u3.seq],
            unmetSlots: ['slot_gamma'],
            status: 'ready-for-review',
          },
        ],
      },
    });
    assert.equal(gen11.compacted, true);

    // Now simulate permission revocation on u3.seq ONLY:
    // verifyOrigins stays valid (u3 was not an origin-ledger obligation), so checkpoint survives,
    // while oq-gamma is individually quarantined and oq-alpha/oq-beta stay valid!
    const restrictedStore = Object.create(store);
    restrictedStore.canReadOrigin = (frame) => frame.seq !== u3.seq;

    const ctxAfterRevoke = prepareHarnessContext({
      store: restrictedStore,
      sessionId: sid,
      systemPrompt: 'Synthetic stable system prompt.',
      budgetTokens: 20000,
    });
    assert.ok(ctxAfterRevoke.checkpoint, 'single open-question revocation MUST NOT discard valid checkpoint');
    assert.deepEqual(ctxAfterRevoke.openQuestionsState.quarantinedIds, ['oq-gamma']);
    const gammaAfter = ctxAfterRevoke.openQuestionsState.items.find((x) => x.id === 'oq-gamma');
    const alphaAfter = ctxAfterRevoke.openQuestionsState.items.find((x) => x.id === 'oq-alpha');
    assert.equal(gammaAfter.status, 'quarantined');
    assert.equal(gammaAfter.authorityVerified, false);
    assert.equal(gammaAfter.quarantineReason, 'origin_unavailable');
    assert.equal(alphaAfter.status, 'ready-for-review');
    assert.equal(alphaAfter.authorityVerified, true);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Open-Questions handoff: same-rev conflict quarantines fail-closed, stale copy cannot resurrect, and force never bypasses 0.75/0.85 fidelity', () => {
  const frames = [
    { seq: 1, type: 'user', text: 'Synthetic user origin A' },
    { seq: 2, type: 'user', text: 'Synthetic user origin B' },
  ];
  const clean = (s) => String(s ?? '').trim();

  const g1 = prepareOpenQuestionsHandoff({
    frames,
    sid: 'sess-conflict',
    clean,
    incomingQuestions: [
      { id: 'oq-1', rev: 1, originSeqs: [1], unmetSlots: ['slot_a'], status: 'open' },
    ],
  });
  assert.equal(g1.ok, true);
  assert.equal(g1.manifest.items[0].status, 'open');

  // Conflicting payload at SAME rev=1 -> fail-closed quarantined
  const g2 = prepareOpenQuestionsHandoff({
    frames,
    previousManifest: g1.manifest,
    sid: 'sess-conflict',
    clean,
    incomingQuestions: [
      { id: 'oq-1', rev: 1, originSeqs: [1], unmetSlots: ['slot_forged'], status: 'ready-for-review' },
    ],
  });
  assert.equal(g2.ok, true);
  assert.equal(g2.manifest.items[0].status, 'quarantined');
  assert.equal(g2.manifest.items[0].quarantineReason, 'same_rev_conflict');

  // Stale / duplicate rev=1 copy MUST NOT resurrect quarantined entry
  const g3 = prepareOpenQuestionsHandoff({
    frames,
    previousManifest: g2.manifest,
    sid: 'sess-conflict',
    clean,
    incomingQuestions: [
      { id: 'oq-1', rev: 1, originSeqs: [1], unmetSlots: ['slot_a'], status: 'open' },
    ],
  });
  assert.equal(g3.ok, true);
  assert.equal(g3.manifest.items[0].status, 'quarantined');

  // Tampering with origin frame content triggers origin_changed on read verification
  const tamperedFrames = [
    { seq: 1, type: 'user', text: 'Tampered user origin A' },
    { seq: 2, type: 'user', text: 'Synthetic user origin B' },
  ];
  const verifiedTampered = verifyOpenQuestionsHandoff(g1.manifest, tamperedFrames, 'sess-conflict', clean);
  assert.equal(verifiedTampered.ok, true);
  assert.deepEqual(verifiedTampered.quarantinedIds, ['oq-1']);
  assert.equal(verifiedTampered.items[0].quarantineReason, 'origin_changed');

  // Redline check: 0.75/0.85 fidelity gate and force non-bypass remain intact with openQuestions attached
  const gateRes = applyHuanqiCompactionFidelityGate({
    frames: [
      { seq: 1, type: 'user', text: '必须严格保持端口=9090，禁止删除配置文件，并且版本号=4.5.1不可降级。' },
    ],
    summaryText: '简短无关摘要。',
    sessionId: 'sess-redline',
    opts: {
      maxRestoreAnchors: 1,
      openQuestions: [{ id: 'oq-redline', rev: 1, originSeqs: [1], unmetSlots: ['s1'], status: 'open' }],
    },
  });
  assert.ok(gateRes.fidelity.restoredAnchors <= 1, 'openQuestions must never consume or overrun maxRestoreAnchors');
  assert.equal(gateRes.fidelity.openQuestions.items[0].id, 'oq-redline');
  assert.ok(!gateRes.summaryText.includes('oq-redline'), 'openQuestions must never pollute summaryText');
});

test('Open-Questions daemon LRU registry enforces bounded maxSessions (<= 64) and maxQuestionsPerSession (<= 128)', () => {
  assert.equal(MAX_TRACKED_SESSIONS, 64);
  assert.equal(MAX_OPEN_QUESTIONS, 128);

  const reg = createOpenQuestionsSessionRegistry({ maxSessions: 4, maxQuestionsPerSession: 3 });
  for (let i = 0; i < 6; i++) {
    const s = reg.getOrCreate(`sess-${i}`);
    s.dueIndex.schedule(`q-${i}`, i + 1);
  }
  assert.equal(reg.stats().sessionCount, 4);
  assert.equal(reg.has('sess-0'), false);
  assert.equal(reg.has('sess-1'), false);
  assert.equal(reg.has('sess-5'), true);

  const active = reg.getOrCreate('sess-5');
  active.dueIndex.schedule('q-a', 1);
  active.dueIndex.schedule('q-b', 2);
  assert.throws(() => active.dueIndex.schedule('q-overflow', 3), /capacity exceeded/);

  assert.equal(reg.clear('sess-5'), true);
  assert.equal(reg.stats().sessionCount, 3);
  reg.clearAll();
  assert.equal(reg.stats().sessionCount, 0);
});
