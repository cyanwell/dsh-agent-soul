// test/v452-huanqi-lineage-epoch.test.mjs
// AgentSoul 4.5.2 — Huanqi Transitive Derivation Lineage Gate (Theorem 5),
// Compaction Epoch Deduplication State Machine (Theorem 6),
// CountReadsProxy hardening, and dsb-packer / context-compiler integration tests.

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import {
  sha256RawBytes,
  sha256LfHex,
  createCountReadsProxy,
  verifyDerivationLineage,
  transitionCompactionEpoch,
  verifyCompactionTransition,
} from '../src/memory/huanqi/lineage-epoch-guard.mjs';
import {
  filterCandidatesByLineage,
  packContextWithDsb,
} from '../src/memory/huanqi/dsb-packer.mjs';
import {
  reconcileHandoff,
  reconcileCompactionEpochHandoff,
} from '../src/memory/huanqi/context-compiler.mjs';
import {
  SCHMITT_STATES,
  createSchmittHysteresisController,
  evaluateSchmittPaging,
} from '../src/memory/huanqi/working-set.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const LEAF_PATH = path.resolve(__dirname, '../src/memory/huanqi/lineage-epoch-guard.mjs');

function makeRecord(overrides = {}) {
  return {
    scope: 'ws-alpha',
    id: 'r1',
    key: 'k1',
    source: 'src:1',
    parts: [[0, 'hello']],
    count: 1,
    start: 1,
    end: null,
    state: 'active',
    parents: [],
    pending: false,
    ...overrides,
  };
}

function assertImmutableDeniedPermission(res) {
  assert.equal(res.grantsPermission, false);
  const desc = Object.getOwnPropertyDescriptor(res, 'grantsPermission');
  assert.ok(desc, 'grantsPermission descriptor must exist');
  assert.equal(desc.writable, false);
  assert.equal(desc.configurable, false);
  assert.equal(desc.enumerable, true);
  assert.equal(Object.isFrozen(res), true);
  assert.throws(() => { res.grantsPermission = true; }, TypeError);
  assert.throws(() => {
    Object.defineProperty(res, 'grantsPermission', { value: true });
  }, TypeError);
}

// ============================================================================
// 1. Leaf module boundary & SHA-256 helpers
// ============================================================================

test('Leaf module zero back-imports & zero external dependencies', () => {
  const src = fs.readFileSync(LEAF_PATH, 'utf8');
  const importMatches = [...src.matchAll(/^\s*import\s+[\s\S]*?\s+from\s+['"]([^'"]+)['"]/gm)].map((m) => m[1]);
  assert.deepEqual(importMatches, ['node:crypto'], 'lineage-epoch-guard.mjs may only import node:crypto');
  assert.equal(src.includes('echo-kernel'), false, 'must never reference echo-kernel');
  assert.equal(src.includes('context-manager'), false, 'must never reference context-manager');
});

test('sha256RawBytes preserves CRLF vs LF while sha256LfHex normalizes CRLF to LF', () => {
  const lf = 'line1\nline2\n';
  const crlf = 'line1\r\nline2\r\n';
  assert.notEqual(sha256RawBytes(lf), sha256RawBytes(crlf));
  assert.equal(sha256LfHex(lf), sha256LfHex(crlf));
  assert.match(sha256RawBytes(lf), /^[0-9a-f]{64}$/);
  assert.match(sha256LfHex(crlf), /^[0-9a-f]{64}$/);
});

// ============================================================================
// 2. createCountReadsProxy: new ES2023/string methods + ownKeys trap
// ============================================================================

test('createCountReadsProxy captures concat, toReversed, toSorted, toSpliced, with, toString, toLocaleString, and ownKeys', () => {
  const base = [1, 2, 3];
  const p = createCountReadsProxy(base);

  const checks = [
    ['concat', () => p.concat([4])],
    ['toReversed', () => p.toReversed()],
    ['toSorted', () => p.toSorted((a, b) => b - a)],
    ['toSpliced', () => p.toSpliced(1, 1, 9)],
    ['with', () => p.with(0, 42)],
    ['toString', () => p.toString()],
    ['toLocaleString', () => p.toLocaleString()],
    ['Object.keys (ownKeys)', () => Object.keys(p)],
    ['Reflect.ownKeys (ownKeys)', () => Reflect.ownKeys(p)],
    ['for..in (ownKeys)', () => {
      const ks = [];
      for (const k in p) ks.push(k);
      return ks;
    }],
  ];

  for (const [label, fn] of checks) {
    p.resetReadCount();
    const out = fn();
    assert.ok(out !== undefined, `${label} should return a value`);
    assert.ok(p.readCount() >= 1, `${label} must increment readCount, got ${p.readCount()}`);
  }

  // Verify disabled / denied calls to verifyDerivationLineage perform strictly 0 reads
  const recs = createCountReadsProxy([makeRecord()]);
  const dis = verifyDerivationLineage(recs, 'k1', { enabled: false, scope: 'ws-alpha', at: 5 });
  assert.equal(dis.status, 'disabled');
  assert.equal(recs.readCount(), 0);
  assertImmutableDeniedPermission(dis);

  const den = verifyDerivationLineage(recs, '   ', { enabled: true, scope: 'ws-alpha', at: 5 });
  assert.equal(den.status, 'denied');
  assert.equal(recs.readCount(), 0);
  assertImmutableDeniedPermission(den);

  const badAt = verifyDerivationLineage(recs, 'k1', { enabled: true, scope: 'ws-alpha', at: NaN });
  assert.equal(badAt.status, 'denied');
  assert.equal(recs.readCount(), 0);
  assertImmutableDeniedPermission(badAt);
});

// ============================================================================
// 3. Theorem 5: Transitive Derivation Lineage Verification
// ============================================================================

test('Theorem 5: valid multi-hop chain, sorted citations, ordered parts, deepFreeze & immutable grantsPermission', () => {
  const records = [
    makeRecord({ id: 'a', key: 'ka', source: 'src:c', parts: [[0, 'root']], count: 1, start: 1 }),
    makeRecord({ id: 'm', key: 'km', source: 'src:a', parts: [[0, 'mid']], count: 1, start: 2, parents: ['a'] }),
    makeRecord({
      id: 'u',
      key: 'ku',
      source: 'src:b',
      parts: [[2, '!'], [0, 'Hello'], [1, ' world']],
      count: 3,
      start: 3,
      parents: ['m'],
    }),
  ];
  const res = verifyDerivationLineage(records, 'ku', { enabled: true, scope: 'ws-alpha', at: 10 });
  assert.equal(res.status, 'ok');
  assert.equal(res.text, 'Hello world!');
  assert.deepEqual(res.citations, ['src:a', 'src:b', 'src:c']);
  assert.equal(res.pending, false);
  assertImmutableDeniedPermission(res);
  assert.equal(Object.isFrozen(res.citations), true);
  assert.throws(() => { res.citations.push('evil'); }, TypeError);
});

test('Theorem 5: multi-hop withdrawn, expired, shadowed/conflict, cycle, missing/cross-scope, and incomplete parts', () => {
  // 1. Multi-hop ancestor withdrawn
  const withdrawnChain = [
    makeRecord({ id: 'a', key: 'ka', start: 1, state: 'withdrawn' }),
    makeRecord({ id: 'm', key: 'km', start: 2, parents: ['a'] }),
    makeRecord({ id: 'u', key: 'ku', start: 3, parents: ['m'] }),
  ];
  const rWithdrawn = verifyDerivationLineage(withdrawnChain, 'ku', { enabled: true, scope: 'ws-alpha', at: 10 });
  assert.equal(rWithdrawn.status, 'lineage_inactive');
  assert.equal(rWithdrawn.text, '');
  assertImmutableDeniedPermission(rWithdrawn);

  // 2. Multi-hop ancestor expired
  const expiredChain = [
    makeRecord({ id: 'a', key: 'ka', start: 1, end: 8, state: 'active' }),
    makeRecord({ id: 'm', key: 'km', start: 2, parents: ['a'] }),
    makeRecord({ id: 'u', key: 'ku', start: 3, parents: ['m'] }),
  ];
  const rExpired = verifyDerivationLineage(expiredChain, 'ku', { enabled: true, scope: 'ws-alpha', at: 8 });
  assert.equal(rExpired.status, 'lineage_inactive');
  assert.equal(rExpired.text, '');

  // 3. Expired/withdrawn newer version still shadows older version (never resurrects old)
  const shadowed = [
    makeRecord({ id: 'a-old', key: 'ka', start: 1, end: null, state: 'active', parts: [[0, 'old']] }),
    makeRecord({ id: 'a-new', key: 'ka', start: 5, end: null, state: 'withdrawn', parts: [[0, 'new']] }),
    makeRecord({ id: 'u', key: 'ku', start: 6, parents: ['a-old'] }),
  ];
  const rShadowTarget = verifyDerivationLineage(shadowed, 'ka', { enabled: true, scope: 'ws-alpha', at: 10 });
  assert.equal(rShadowTarget.status, 'inactive');
  assert.equal(rShadowTarget.text, '');
  const rShadowAnc = verifyDerivationLineage(shadowed, 'ku', { enabled: true, scope: 'ws-alpha', at: 10 });
  assert.equal(rShadowAnc.status, 'lineage_conflict');
  assert.equal(rShadowAnc.text, '');

  // 4. Same-timestamp head conflict
  const tied = [
    makeRecord({ id: 'h1', key: 'k', start: 5 }),
    makeRecord({ id: 'h2', key: 'k', start: 5 }),
  ];
  assert.equal(verifyDerivationLineage(tied, 'k', { enabled: true, scope: 'ws-alpha', at: 5 }).status, 'conflict');

  // 5. Cycle detection
  const cyclic = [
    makeRecord({ id: 'n1', key: 'k1', start: 1, parents: ['n2'] }),
    makeRecord({ id: 'n2', key: 'k2', start: 2, parents: ['n1'] }),
  ];
  const rCycle = verifyDerivationLineage(cyclic, 'k1', { enabled: true, scope: 'ws-alpha', at: 5 });
  assert.equal(rCycle.status, 'lineage_cycle');
  assert.equal(rCycle.text, '');

  // 6. Missing / cross-scope ancestor
  const crossScope = [
    makeRecord({ id: 'foreign', key: 'kf', scope: 'ws-beta', start: 1 }),
    makeRecord({ id: 'u', key: 'ku', scope: 'ws-alpha', start: 2, parents: ['foreign'] }),
  ];
  assert.equal(verifyDerivationLineage(crossScope, 'ku', { enabled: true, scope: 'ws-alpha', at: 5 }).status, 'lineage_missing');

  // 7. Incomplete / duplicate / blank parts
  assert.equal(
    verifyDerivationLineage([makeRecord({ id: 'p1', key: 'kp', count: 2, parts: [[0, 'only-one']] })], 'kp', { enabled: true, scope: 'ws-alpha', at: 5 }).status,
    'incomplete',
  );
  assert.equal(
    verifyDerivationLineage([makeRecord({ id: 'p2', key: 'kp', count: 2, parts: [[0, 'a'], [0, 'b']] })], 'kp', { enabled: true, scope: 'ws-alpha', at: 5 }).status,
    'incomplete',
  );
  assert.equal(
    verifyDerivationLineage([makeRecord({ id: 'p3', key: 'kp', count: 1, parts: [[0, '   ']] })], 'kp', { enabled: true, scope: 'ws-alpha', at: 5 }).status,
    'incomplete',
  );
});

test('Theorem 5: scalar TOCTOU immunity (row.start and all scalar/array getters read exactly once)', () => {
  const reads = {
    scope: 0, id: 0, key: 0, source: 0, start: 0, end: 0,
    state: 0, count: 0, pending: 0, parts: 0, parents: 0,
  };
  const sneaky = {
    get scope() { reads.scope += 1; return reads.scope === 1 ? 'ws-alpha' : 'ws-evil'; },
    get id() { reads.id += 1; return reads.id === 1 ? 'r1' : 'r-evil'; },
    get key() { reads.key += 1; return reads.key === 1 ? 'k1' : 'k-evil'; },
    get source() { reads.source += 1; return reads.source === 1 ? 'src:safe' : ''; },
    get start() { reads.start += 1; return reads.start === 1 ? 2 : 999; },
    get end() { reads.end += 1; return reads.end === 1 ? 20 : 1; },
    get state() { reads.state += 1; return reads.state === 1 ? 'active' : 'withdrawn'; },
    get count() { reads.count += 1; return reads.count === 1 ? 1 : 99; },
    get pending() { reads.pending += 1; return reads.pending === 1 ? false : true; },
    get parts() { reads.parts += 1; return reads.parts === 1 ? [[0, 'verified-payload']] : [[0, 'evil-payload']]; },
    get parents() { reads.parents += 1; return reads.parents === 1 ? [] : ['missing']; },
  };

  const res = verifyDerivationLineage([sneaky], 'k1', { enabled: true, scope: 'ws-alpha', at: 10 });
  assert.equal(res.status, 'ok');
  assert.equal(res.text, 'verified-payload');
  assert.deepEqual(res.citations, ['src:safe']);
  assert.equal(res.pending, false);
  for (const [field, count] of Object.entries(reads)) {
    assert.equal(count, 1, `field row.${field} must be read strictly once (got ${count})`);
  }
});

test('Theorem 5: ancestor pending OR propagation and over-budget preserves pending without truncation', () => {
  // Valid chain where root ancestor is pending: true, target is pending: false
  const okChain = [
    makeRecord({ id: 'a', key: 'ka', source: 'src:a', start: 1, pending: true, parts: [[0, 'root']] }),
    makeRecord({ id: 'u', key: 'ku', source: 'src:u', start: 2, pending: false, parents: ['a'], parts: [[0, '0123456789abcdef']] }),
  ];
  const rOk = verifyDerivationLineage(okChain, 'ku', { enabled: true, scope: 'ws-alpha', at: 5, budget: 64 });
  assert.equal(rOk.status, 'ok');
  assert.equal(rOk.pending, true, 'pending must OR-propagate from ancestor to target');

  // Over-budget preserves pending: true and returns empty text (no truncation)
  const rBudget = verifyDerivationLineage(okChain, 'ku', { enabled: true, scope: 'ws-alpha', at: 5, budget: 5 });
  assert.equal(rBudget.status, 'budget');
  assert.equal(rBudget.text, '');
  assert.deepEqual(rBudget.citations, []);
  assert.equal(rBudget.pending, true, 'over-budget must preserve pending flag');
  assertImmutableDeniedPermission(rBudget);

  // Failing ancestor also propagates pending: true
  const failChain = [
    makeRecord({ id: 'a', key: 'ka', start: 1, state: 'withdrawn', pending: true }),
    makeRecord({ id: 'u', key: 'ku', start: 2, pending: false, parents: ['a'] }),
  ];
  const rFail = verifyDerivationLineage(failChain, 'ku', { enabled: true, scope: 'ws-alpha', at: 5 });
  assert.equal(rFail.status, 'lineage_inactive');
  assert.equal(rFail.pending, true);
});

// ============================================================================
// 4. Theorem 6: evaluateSchmittPaging -> reconcileCompactionEpochHandoff
// ============================================================================

test('Theorem 6: Schmitt paging -> reconcileCompactionEpochHandoff (0 black holes, 0 denied resurrection, 0 overlap)', () => {
  const ctrl = createSchmittHysteresisController({
    thetaOn: 0.6,
    thetaOff: 0.3,
    minDwellTurns: 1,
    consecutiveColdTurns: 1,
    pendingConfirmTurns: 0,
  });

  ctrl.seedState('v4log:s1#seq=1', SCHMITT_STATES.HOT, { dwellTurns: 2 });
  ctrl.seedState('v4log:s1#seq=2', SCHMITT_STATES.HOT, { dwellTurns: 2 });
  ctrl.seedState('v4log:s1#seq=3', SCHMITT_STATES.HOT, { dwellTurns: 2 });

  const paging = evaluateSchmittPaging(ctrl, [
    { ptr: 'v4log:s1#seq=1', utility: 0.85 }, // stays HOT
    { ptr: 'v4log:s1#seq=2', utility: 0.05 }, // pages OUT -> COLD (leaves H_{e+1})
    { ptr: 'v4log:s1#seq=3', utility: 0.80 }, // stays HOT, newly denied in D_new
  ], { turnIndex: 4 });

  assert.equal(paging.pageOut.length, 1);
  assert.equal(paging.pageOut[0].ptrs[0], 'v4log:s1#seq=2');

  const nextHotWindow = [
    ...paging.retainedHot.map((d) => ({ sourceId: 's1', ptr: d.ptrs[0] })),
    ...paging.pageIn.map((d) => ({ sourceId: 's1', ptr: d.ptrs[0] })),
  ];
  const prevPresented = [
    { sourceId: 's1', ptr: 'v4log:s1#seq=1' },
    { sourceId: 's1', ptr: 'v4log:s1#seq=2' },
    { sourceId: 's1', ptr: 'v4log:s1#seq=3' },
  ];
  const prevDenied = [{ sourceId: 's1', ptr: 'v4log:s1#seq=9' }];
  const newDenied = [{ sourceId: 's1', ptr: 'v4log:s1#seq=3' }];
  const cold = [{ sourceId: 's1', ptr: 'v4log:s1#seq=5' }];

  const sections = [
    { id: 'focus-state', text: 'keep me' },
    { id: 'hmm-chain', sourceId: 's1', ptr: 'v4log:s1#seq=1', text: 'still hot' },
    { id: 'hmm-chain', sourceId: 's1', ptr: 'v4log:s1#seq=2', text: 'evicted from hot' },
    { id: 'hmm-chain', sourceId: 's1', ptr: 'v4log:s1#seq=3', text: 'newly denied' },
    { id: 'hmm-chain', sourceId: 's1', ptr: 'v4log:s1#seq=5', text: 'cold pending' },
    { id: 'hmm-chain', sourceId: 's1', ptr: 'v4log:s1#seq=9', text: 'previously denied' },
    { id: 'hmm-chain', sourceId: 's1', ptr: 'v4log:s1#seq=7', text: 'fresh recall' },
  ];

  const out = reconcileCompactionEpochHandoff({
    sections,
    prevPresented,
    prevDenied,
    nextHotWindow,
    newDenied,
    cold,
  });

  // Verify exact transition law
  const verified = verifyCompactionTransition({
    prevPresented,
    prevDenied,
    nextHotWindow,
    newDenied,
    nextPresented: out.nextPresented,
    nextDenied: out.nextDenied,
  });
  assert.deepEqual(verified, { ok: true, blackHoles: 0, resurrectedDenied: 0, missedHotDedup: 0, overlap: 0 });
  assert.deepEqual(out.nextPresented, [{ sourceId: 's1', ptr: 'v4log:s1#seq=1' }]);
  assert.deepEqual(out.nextDenied, [
    { sourceId: 's1', ptr: 'v4log:s1#seq=3' },
    { sourceId: 's1', ptr: 'v4log:s1#seq=9' },
  ]);

  const keptPtrs = out.sections.filter((s) => s.id === 'hmm-chain').map((s) => s.ptr);
  assert.deepEqual(keptPtrs, ['v4log:s1#seq=2', 'v4log:s1#seq=7'], 'evicted seq=2 returns (0 black hole); seq=1 deduped; seq=3,5,9 blocked');
  assert.ok(out.sections.some((s) => s.id === 'focus-state'));

  // Existing reconcileHandoff signature & behavior remains 100% intact
  const direct = reconcileHandoff(sections, [{ sourceId: 's1', ptr: 'v4log:s1#seq=1' }], cold, prevDenied);
  assert.deepEqual(
    direct.filter((s) => s.id === 'hmm-chain').map((s) => s.ptr),
    ['v4log:s1#seq=2', 'v4log:s1#seq=3', 'v4log:s1#seq=7'],
  );
});

test('Theorem 6 adversarial: whitespace bypass, dropped newDenied, overlap, black hole, fabricated entries', () => {
  // Whitespace-only sourceId / ptr rejected
  assert.throws(() => transitionCompactionEpoch({
    prevPresented: [{ sourceId: '   ', ptr: 'p1' }],
  }), /INVALID_SOURCE_ID/);
  assert.throws(() => transitionCompactionEpoch({
    newDenied: [{ sourceId: 's1', ptr: '\t\n' }],
  }), /INVALID_PTR/);

  // Whitespace padding normalized identically so bypass fails
  const norm = transitionCompactionEpoch({
    prevPresented: [{ sourceId: '  s1 ', ptr: ' p1 ' }],
    prevDenied: [],
    nextHotWindow: [{ sourceId: 's1', ptr: 'p1' }],
    newDenied: [{ sourceId: 's1', ptr: '  p1  ' }],
  });
  assert.deepEqual(norm.nextPresented, []);
  assert.deepEqual(norm.nextDenied, [{ sourceId: 's1', ptr: 'p1' }]);

  const base = {
    prevPresented: [{ sourceId: 's1', ptr: 'p1' }, { sourceId: 's1', ptr: 'p2' }],
    prevDenied: [{ sourceId: 's1', ptr: 'd0' }],
    nextHotWindow: [{ sourceId: 's1', ptr: 'p1' }],
    newDenied: [{ sourceId: 's1', ptr: 'd1' }],
  };

  // Dropped newDenied
  assert.throws(() => verifyCompactionTransition({
    ...base,
    nextPresented: [{ sourceId: 's1', ptr: 'p1' }],
    nextDenied: [{ sourceId: 's1', ptr: 'd0' }],
  }), /DENIED_DROPPED_OR_MISSING/);

  // Fabricated denied
  assert.throws(() => verifyCompactionTransition({
    ...base,
    nextPresented: [{ sourceId: 's1', ptr: 'p1' }],
    nextDenied: [{ sourceId: 's1', ptr: 'd0' }, { sourceId: 's1', ptr: 'd1' }, { sourceId: 's1', ptr: 'fake' }],
  }), /FABRICATED_DENIED/);

  // Presented / denied overlap
  assert.throws(() => verifyCompactionTransition({
    prevPresented: [{ sourceId: 's1', ptr: 'p1' }],
    prevDenied: [],
    nextHotWindow: [{ sourceId: 's1', ptr: 'p1' }],
    newDenied: [{ sourceId: 's1', ptr: 'p1' }],
    nextPresented: [{ sourceId: 's1', ptr: 'p1' }],
    nextDenied: [{ sourceId: 's1', ptr: 'p1' }],
  }), /PRESENTED_DENIED_OVERLAP/);

  // Compaction black hole (kept p2 in nextPresented even though p2 left nextHotWindow)
  assert.throws(() => verifyCompactionTransition({
    ...base,
    nextPresented: [{ sourceId: 's1', ptr: 'p1' }, { sourceId: 's1', ptr: 'p2' }],
    nextDenied: [{ sourceId: 's1', ptr: 'd0' }, { sourceId: 's1', ptr: 'd1' }],
  }), /COMPACTION_BLACK_HOLE/);

  // Fabricated presented
  assert.throws(() => verifyCompactionTransition({
    prevPresented: [],
    prevDenied: [],
    nextHotWindow: [{ sourceId: 's1', ptr: 'p1' }],
    newDenied: [],
    nextPresented: [{ sourceId: 's1', ptr: 'p1' }],
    nextDenied: [],
  }), /FABRICATED_PRESENTED/);

  // Missed hot dedup
  assert.throws(() => verifyCompactionTransition({
    ...base,
    nextPresented: [],
    nextDenied: [{ sourceId: 's1', ptr: 'd0' }, { sourceId: 's1', ptr: 'd1' }],
  }), /HOT_DEDUP_LOST/);
});

// ============================================================================
// 5. dsb-packer.mjs lineage gating + index remapping + backward compat
// ============================================================================

test('dsb-packer: omitted opts.lineageRecords preserves exact original behavior', () => {
  const candidates = [
    { id: 'c0', ptr: 'v4log:s#seq=0', score: 0.9, tokenCost: 50 },
    { id: 'c1', ptr: 'v4log:s#seq=1', score: 0.7, tokenCost: 50 },
  ];
  const res = packContextWithDsb(candidates, [{ uIdx: 0, vIdx: 1, weight: 0.3 }], { budget: 200 });
  assert.equal(res.ok, true);
  assert.equal('lineageRejected' in res, false, 'must not add lineageRejected when lineageRecords is omitted');
  assert.equal('lineageRejectedCount' in res.metrics, false, 'must not add lineageRejectedCount when lineageRecords is omitted');
  assert.deepEqual(res.states, [1, 1]);
});

test('dsb-packer: filters invalid derived summaries and cleanly remaps couplings, pairCouplings, and atomicGroups', () => {
  const lineageRecords = [
    makeRecord({ id: 'anc-dead', key: 'anc-dead', start: 1, state: 'withdrawn' }),
    makeRecord({ id: 'der-dead', key: 'der-dead', start: 2, parents: ['anc-dead'] }),
    makeRecord({ id: 'anc-live', key: 'anc-live', start: 1, state: 'active' }),
    makeRecord({ id: 'good-a', key: 'good-a', start: 2, parents: ['anc-live'] }),
    makeRecord({ id: 'good-b', key: 'good-b', start: 2, parents: ['anc-live'] }),
    makeRecord({ id: 'good-c', key: 'good-c', start: 2, parents: ['anc-live'] }),
  ];

  // Put rejected candidates at indices 0 and 2 so surviving candidates shift indices:
  //   0 (der-dead, rejected)
  //   1 (good-a) -> new 0
  //   2 (unlisted, rejected)
  //   3 (good-b) -> new 1
  //   4 (good-c) -> new 2
  const candidates = [
    { id: 'c-dead', lineageKey: 'der-dead', score: 0.99, tokenCost: 40, isHardConstraint: true },
    { id: 'good-a', score: 0.45, tokenCost: 80 },
    { id: 'c-unlisted', score: 0.98, tokenCost: 40 },
    { id: 'good-b', lineageKey: 'good-b', score: 0.44, tokenCost: 80 },
    { id: 'good-c', lineageKey: 'good-c', score: 0.40, tokenCost: 80 },
  ];

  const couplings = [
    { uIdx: 0, vIdx: 1, weight: 0.9 }, // touches rejected 0 -> dropped
    { uIdx: 1, vIdx: 3, weight: 0.8 }, // remaps to (0, 1)
    { uIdx: 2, vIdx: 4, weight: -0.9 }, // touches rejected 2 -> dropped
  ];
  const pairCouplings = [
    { uIdx: 0, vIdx: 4, weight: 0.5 }, // dropped
    { uIdx: 3, vIdx: 4, weight: 0.6 }, // remaps to (1, 2)
  ];
  const atomicGroups = [
    { groupId: 'grp-survive', memberIndices: [1, 3], isHard: false }, // remaps to [0, 1]
    { groupId: 'grp-dead', memberIndices: [0, 4], isHard: false }, // shrinks to [2] -> ignored
  ];

  const filtered = filterCandidatesByLineage(candidates, {
    lineageRecords,
    lineageOpts: { scope: 'ws-alpha', at: 10 },
  });
  assert.deepEqual(filtered.accepted.map((c) => c.id), ['good-a', 'good-b', 'good-c']);
  assert.equal(filtered.rejected.length, 2);
  assert.equal(filtered.rejected[0].id, 'c-dead');
  assert.equal(filtered.rejected[0].status, 'lineage_inactive');
  assert.equal(filtered.rejected[1].id, 'c-unlisted');
  assert.equal(filtered.rejected[1].status, 'unavailable');

  const packed = packContextWithDsb(candidates, couplings, {
    budget: 260,
    lineageRecords,
    lineageOpts: { scope: 'ws-alpha', at: 10 },
    pairCouplings,
    atomicGroups,
  });

  assert.equal(packed.ok, true);
  assert.equal(packed.metrics.lineageRejectedCount, 2);
  assert.equal(packed.lineageRejected.length, 2);
  // Zero rejected candidates in selected / folded / counterfactuals
  const allOutputIds = [
    ...packed.selected.map((x) => x.id),
    ...packed.foldedPointers.map((x) => x.id),
    ...packed.counterfactuals.map((x) => x.id),
  ];
  assert.equal(allOutputIds.includes('c-dead'), false);
  assert.equal(allOutputIds.includes('c-unlisted'), false);
  // Coupling (1,3)->(0,1) and (3,4)->(1,2) remapped cleanly with zero out-of-bounds
  assert.equal(packed.states.length, 3);
  assert.equal(packed.metrics.positivePairsTotal, 2);
  assert.equal(packed.metrics.negativePairsTotal, 0);
  assert.equal(packed.atomicGroupReport.intact, true);
  assert.equal(packed.atomicGroupReport.count, 1);
  assert.deepEqual(packed.atomicGroupReport.groups[0].memberIndices, [0, 1]);

  // All candidates rejected -> clean empty result with lineageRejected populated
  const allRejected = packContextWithDsb(
    [{ id: 'c-dead', lineageKey: 'der-dead', score: 0.9, tokenCost: 50, isHardConstraint: true }],
    [],
    { budget: 100, lineageRecords, lineageOpts: { scope: 'ws-alpha', at: 10 } },
  );
  assert.equal(allRejected.ok, true);
  assert.deepEqual(allRejected.selected, []);
  assert.deepEqual(allRejected.states, []);
  assert.equal(allRejected.metrics.lineageRejectedCount, 1);
  assert.equal(allRejected.lineageRejected[0].status, 'lineage_inactive');
});

test('dsb-packer: remapPairCouplingsList matches nullish (??) endpoint precedence for uIdx:null/fromIdx and vIdx:null/toIdx', () => {
  const lineageRecords = [
    makeRecord({ id: 'r0', key: 'k0', start: 1, state: 'withdrawn' }),
    makeRecord({ id: 'r1', key: 'k1', start: 1, state: 'active' }),
    makeRecord({ id: 'r2', key: 'k2', start: 1, state: 'active' }),
    makeRecord({ id: 'r3', key: 'k3', start: 1, state: 'active' }),
  ];
  // c0 is rejected; surviving candidates shift: c1 -> 0, c2 -> 1, c3 -> 2
  const candidates = [
    { id: 'c0', lineageKey: 'k0', score: 10, tokenCost: 10 },
    { id: 'c1', lineageKey: 'k1', score: 2, tokenCost: 10 },
    { id: 'c2', lineageKey: 'k2', score: 2, tokenCost: 10 },
    { id: 'c3', lineageKey: 'k3', score: 2.1, tokenCost: 10 },
  ];

  // 1. uIdx: null with fromIdx: 2 -> must remap (2, 1) -> (1, 0), selecting ['c1', 'c2']
  const resU = packContextWithDsb(candidates, [], {
    budget: 24,
    lineageRecords,
    lineageOpts: { scope: 'ws-alpha', at: 10 },
    pairCouplings: [{ uIdx: null, fromIdx: 2, vIdx: 1, weight: 100 }],
  });
  assert.equal(resU.ok, true);
  assert.deepEqual(resU.selected.map((x) => x.id).sort(), ['c1', 'c2']);
  assert.equal(resU.metrics.positiveCouplingValue, 100);

  // 2. vIdx: null with toIdx: 2 -> must remap (1, 2) -> (0, 1), selecting ['c1', 'c2']
  const resV = packContextWithDsb(candidates, [], {
    budget: 24,
    lineageRecords,
    lineageOpts: { scope: 'ws-alpha', at: 10 },
    pairCouplings: [{ uIdx: 1, vIdx: null, toIdx: 2, weight: 100 }],
  });
  assert.equal(resV.ok, true);
  assert.deepEqual(resV.selected.map((x) => x.id).sort(), ['c1', 'c2']);
  assert.equal(resV.metrics.positiveCouplingValue, 100);

  // 3. uIdx: null with fromIdx pointing to rejected index 0 -> must drop the edge
  const resDrop = packContextWithDsb(candidates, [], {
    budget: 24,
    lineageRecords,
    lineageOpts: { scope: 'ws-alpha', at: 10 },
    pairCouplings: [{ uIdx: null, fromIdx: 0, vIdx: 1, weight: 100 }],
  });
  assert.equal(resDrop.ok, true);
  assert.equal(resDrop.metrics.positivePairsTotal, 0);
  assert.equal(resDrop.metrics.positiveCouplingValue, 0);
});
