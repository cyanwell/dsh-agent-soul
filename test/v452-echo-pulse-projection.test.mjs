import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

import {
  MAX_VISIBLE_NODES,
  MAX_QUADRANT_SLOTS,
  QUADRANTS,
  EPISTEMIC_STATES,
  OFF_SCREEN_REASONS,
  EDGE_FAMILIES,
  isValidProofKey,
  canonicalDigest,
  directedEdgeKey,
  slotToCoords,
  projectEchoPulseAtlas,
  verifyEchoPulseProjection,
} from '../src/memory/echo-pulse-projection.mjs';

import { computeDirectedInheritance } from '../src/memory/echo-information-inheritance.mjs';
import {
  compileWorlds,
  projectRole,
  nextRead,
  buildReadOnlyEvolutionTimeline,
} from '../src/memory/echo-event-worlds.mjs';
import {
  createProofSupportIndex,
  decisionAt,
  minimumProof,
  proofKey,
} from '../src/memory/echo-proof.mjs';
import {
  treeCosts,
  makeChainDeltaLedger,
  peel,
  chances,
} from '../src/memory/echo-pulse-math.mjs';
import { runEchoRelationalOperator } from '../src/db/echo-relational-operator.mjs';

const __dirname = dirname(fileURLToPath(import.meta.url));
const LEAF_PATH = resolve(__dirname, '../src/memory/echo-pulse-projection.mjs');

function mulberry32(seed) {
  let a = seed >>> 0;
  return () => {
    a |= 0;
    a = (a + 0x6D2B79F5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function shuffled(arr, rng) {
  const out = arr.slice();
  for (let i = out.length - 1; i > 0; i -= 1) {
    const j = Math.floor(rng() * (i + 1));
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}

test('leaf module isolation: imports only node:crypto and zero back-imports', () => {
  const src = readFileSync(LEAF_PATH, 'utf8');
  const importMatches = [...src.matchAll(/^\s*import\s+[^'"]*['"]([^'"]+)['"]/gm)].map((m) => m[1]);
  assert.deepEqual(importMatches, ['node:crypto']);
  assert.ok(!src.includes('echo-kernel'));
  assert.ok(!src.includes('context-manager'));

  assert.equal(MAX_VISIBLE_NODES, 32);
  assert.equal(MAX_QUADRANT_SLOTS, 8);
  assert.equal(Object.isFrozen(QUADRANTS), true);
  assert.equal(QUADRANTS.length, 4);
  assert.equal(Object.isFrozen(EPISTEMIC_STATES), true);
  assert.equal(Object.isFrozen(OFF_SCREEN_REASONS), true);
  assert.equal(Object.isFrozen(EDGE_FAMILIES), true);
  assert.equal(typeof isValidProofKey, 'function');
  assert.equal(typeof canonicalDigest, 'function');
  assert.equal(typeof directedEdgeKey, 'function');
  assert.equal(typeof slotToCoords, 'function');
  assert.equal(typeof projectEchoPulseAtlas, 'function');
  assert.equal(typeof verifyEchoPulseProjection, 'function');
});

test('Theorem 1: projection conservation and round-trip reconstruction yield zero false missing', () => {
  const sourceText = 'Service binds port 7310, stores mo_ledger in SQLite, exposes 42 MCP tools, runs ECHO v4.5.2.';
  const items = [
    {
      id: 'doc_01_kept',
      group: 0,
      epistemicState: 'active',
      proofKey: proofKey({ sourceId: 's1', ptr: 'log:1#seq=1', revision: 'r1' }),
      anchored: true,
      text: 'Service binds port 7310.',
    },
    {
      id: 'doc_02_kept',
      group: 0,
      epistemicState: 'active',
      proofKey: proofKey({ sourceId: 's1', ptr: 'log:1#seq=2', revision: 'r1' }),
      anchored: true,
      text: 'It runs ECHO v4.5.2.',
    },
    {
      id: 'doc_03_cut_budget',
      group: 0,
      epistemicState: 'active',
      proofKey: proofKey({ sourceId: 's1', ptr: 'log:1#seq=3', revision: 'r1' }),
      reason: 'budget_cut',
      text: 'It stores mo_ledger in SQLite.',
    },
    {
      id: 'doc_04_cut_perm',
      group: 0,
      epistemicState: 'gated_pending',
      proofKey: proofKey({ sourceId: 's1', ptr: 'log:1#seq=4', revision: 'r1' }),
      allowed: false,
      reason: 'permission_denied',
      text: 'It exposes 42 MCP tools.',
    },
    {
      id: 'doc_05_cut_temp',
      group: 2,
      epistemicState: 'historical',
      proofKey: proofKey({ sourceId: 's1', ptr: 'log:1#seq=5', revision: 'r1' }),
      reason: 'temporal_hidden',
      text: 'Legacy draft reference note.',
    },
  ];
  for (let i = 0; i < 9; i += 1) {
    items.push({
      id: `doc_cap_${String(i).padStart(2, '0')}`,
      group: 0,
      epistemicState: 'active',
      proofKey: proofKey({ sourceId: 's1', ptr: `log:1#seq=${10 + i}`, revision: 'r1' }),
      text: `Auxiliary record ${i}.`,
    });
  }

  const fullScopeText = items.map((x) => x.text).join(' ');
  const proj = projectEchoPulseAtlas({ items });
  const ver = verifyEchoPulseProjection(proj);
  assert.equal(ver.ok, true);
  assert.equal(ver.gatesPassed, 20);

  const visibleOnlyText = proj.nodes.map((n) => n.text).join(' ');
  const conservedRoundTripText = [...proj.nodes, ...proj.supplement].map((n) => n.text).join(' ');

  const inhFull = computeDirectedInheritance(sourceText, fullScopeText);
  const inhVisibleOnly = computeDirectedInheritance(sourceText, visibleOnlyText);
  const inhConservedRoundTrip = computeDirectedInheritance(sourceText, conservedRoundTripText);

  const deltaMSilent = Number((inhVisibleOnly.missingRate - inhFull.missingRate).toFixed(6));
  const deltaMConserved = Number((inhConservedRoundTrip.missingRate - inhFull.missingRate).toFixed(6));

  assert.ok(deltaMSilent > 0, `expected silent truncation to inflate missingRate, got ${deltaMSilent}`);
  assert.equal(deltaMConserved, 0);
  assert.ok(Math.abs(inhFull.conservationSum - 1) < 1e-9);
  assert.equal(proj.coverage.totalScope, items.length);
  assert.equal(proj.coverage.displayed, 8);
  assert.equal(proj.coverage.supplemented, 6);
  assert.equal(proj.coverage.truncationFalseMissing, 0);
});

test('Theorem 2: 100-trial permutation invariance, same-quadrant lock, cross-quadrant evolution, and lossless multiedges', () => {
  const rng = mulberry32(20261224);
  const baseItems = [];
  for (let g = 0; g < 4; g += 1) {
    for (let i = 0; i < 6; i += 1) {
      baseItems.push({
        id: `ent_g${g}_${i}`,
        group: g,
        epistemicState: g === 2 ? 'historical' : g === 1 ? 'relational_support' : g === 3 ? 'conflict' : 'active',
        proofKey: proofKey({ sourceId: 's2', ptr: `v4log:${g}#seq=${i}`, revision: 'r1' }),
        anchored: g === 0 && i >= 4,
      });
    }
  }
  const refProj = projectEchoPulseAtlas({ items: baseItems });
  assert.equal(refProj.nodes.find((n) => n.group === 0 && n.slot === 0).id, 'ent_g0_4');
  assert.equal(refProj.nodes.find((n) => n.group === 0 && n.slot === 1).id, 'ent_g0_5');

  const refPos = new Map(refProj.nodes.map((n) => [n.id, `${n.group}:${n.slot}:${n.coords.join(',')}`]));
  let maxDrift = 0;
  for (let trial = 0; trial < 100; trial += 1) {
    const p = projectEchoPulseAtlas({ items: shuffled(baseItems, rng) });
    for (const n of p.nodes) {
      if (refPos.get(n.id) !== `${n.group}:${n.slot}:${n.coords.join(',')}`) maxDrift += 1;
    }
  }
  assert.equal(maxDrift, 0);

  // Commutative/associative duplicate directed-edge merge
  const dupEdgeA = [
    { from: 'ent_g0_4', to: 'ent_g1_0', kind: 'supports', weight: 0.2, proofKey: 'pk2' },
    { from: 'ent_g0_4', to: 'ent_g1_0', kind: 'supports', weight: 0.9, proofKey: 'pk1' },
  ];
  const dupEdgeB = [dupEdgeA[1], dupEdgeA[0]];
  const pEdgeA = projectEchoPulseAtlas({ items: baseItems, edges: dupEdgeA });
  const pEdgeB = projectEchoPulseAtlas({ items: baseItems, edges: dupEdgeB });
  assert.deepEqual(pEdgeA.edges, pEdgeB.edges);
  assert.equal(pEdgeA.edges[0].weight, 0.9);
  assert.equal(pEdgeA.edges[0].proofKey, 'pk1');

  // \u0000-collision-free JSON.stringify directed edge keys
  assert.notEqual(
    directedEdgeKey({ from: 'a\u0000b', to: 'c', kind: 'supports' }),
    directedEdgeKey({ from: 'a', to: 'b\u0000c', kind: 'supports' }),
  );

  // Same-quadrant lock + canonical cross-quadrant bitemporal transitions via decisionAt & buildReadOnlyEvolutionTimeline
  const events = [
    { id: 'ev1', scope: 'svc', owner: 'hexii', authorized: true, recorded: 10, effective: 10, action: 'assert', value: 'v4.3' },
    { id: 'ev2', scope: 'svc', owner: 'hexii', authorized: true, recorded: 20, effective: 20, action: 'correct', targets: ['ev1'], value: 'v4.5' },
  ];
  const timeline = buildReadOnlyEvolutionTimeline([
    { echoSourceId: 's2', ptr: 'log:s2#seq=1', text: 'version set to v4.3', seq: 1 },
    { echoSourceId: 's2', ptr: 'log:s2#seq=2', text: 'version updated to v4.5', seq: 2 },
  ]);
  const d1 = decisionAt(events, { scope: 'svc', owner: 'hexii', validAt: 15, knownAt: 15 });
  const d2 = decisionAt(events, { scope: 'svc', owner: 'hexii', validAt: 25, knownAt: 25 });
  const d3 = decisionAt(
    [...events, { id: 'ev3', scope: 'svc', owner: 'hexii', authorized: true, recorded: 30, effective: 30, action: 'withdraw', targets: ['ev2'] }],
    { scope: 'svc', owner: 'hexii', validAt: 35, knownAt: 35 },
  );
  assert.equal(d1.state, 'active');
  assert.equal(d2.retired.includes('ev1'), true);
  assert.equal(d3.state, 'withdrawn');

  const s1 = projectEchoPulseAtlas({
    slice: { validAt: 15, knownAt: 15 },
    items: [
      { id: 'alpha', group: 0, epistemicState: 'active', proofKey: proofKey({ sourceId: 's2', ptr: 'ev1', revision: 'r1' }), anchored: true },
      { id: 'beta', group: 0, epistemicState: 'active', proofKey: proofKey({ sourceId: 's2', ptr: 'ev2', revision: 'r1' }), anchored: true },
    ],
  });
  const s2 = projectEchoPulseAtlas({
    slice: { validAt: 25, knownAt: 25 },
    items: [
      { id: 'alpha', group: 2, epistemicState: 'historical', proofKey: proofKey({ sourceId: 's2', ptr: 'ev1', revision: 'r1' }), meta: { timelineStatus: timeline.entries[0].status } },
      { id: 'beta', group: 0, epistemicState: 'active', proofKey: proofKey({ sourceId: 's2', ptr: 'ev2', revision: 'r2' }), anchored: true, meta: { timelineStatus: timeline.entries[1].status } },
    ],
    edges: [{ from: 'beta', to: 'alpha', kind: 'supersedes', weight: 1 }],
  }, { prevSlotMap: s1.slotMap });
  const s3 = projectEchoPulseAtlas({
    slice: { validAt: 35, knownAt: 35 },
    items: [
      { id: 'alpha', group: 2, epistemicState: 'historical', proofKey: proofKey({ sourceId: 's2', ptr: 'ev1', revision: 'r1' }) },
      { id: 'beta', group: 3, epistemicState: 'conflict', pulseTag: 'review', proofKey: proofKey({ sourceId: 's2', ptr: 'ev2', revision: 'r3' }) },
    ],
  }, { prevSlotMap: s2.slotMap });

  assert.equal(s1.slotMap.get('beta').slot, s2.slotMap.get('beta').slot);
  assert.equal(s2.slotMap.get('alpha').slot, s3.slotMap.get('alpha').slot);
  assert.equal(s2.nodes.find((n) => n.id === 'alpha').group, 2);
  assert.equal(s3.nodes.find((n) => n.id === 'beta').group, 3);

  // Asymmetric directed multiedges preserved without undirected collapse
  const asym = computeDirectedInheritance(
    'Port 7310 and SQLite mo_ledger.',
    'Port 7310 and SQLite mo_ledger, plus 42 MCP tools, Swarm v2, and ION theme.',
  );
  const multiedges = [
    { from: 'alpha', to: 'beta', kind: 'supports', weight: asym.inheritance },
    { from: 'beta', to: 'alpha', kind: 'inherits', weight: asym.reverseInheritance },
    { from: 'alpha', to: 'beta', kind: 'contradicts', weight: 1 },
  ];
  const projMulti = projectEchoPulseAtlas({
    items: s2.nodes.map((n) => ({ ...n, allowed: true })),
    edges: multiedges,
  });
  verifyEchoPulseProjection(projMulti);
  assert.equal(projMulti.edges.length, 3);
  assert.equal(projMulti.supplementEdges.length, 0);
  assert.throws(() => slotToCoords(-1, 0), /INVALID_GROUP/);
  assert.throws(() => slotToCoords(0, 8), /INVALID_SLOT/);
});

test('Theorem 3: 1 root invalidates 80 public conclusions + 1 permission_denied with zero miss and zero leak', () => {
  const alternatives = {};
  for (let i = 0; i < 50; i += 1) {
    alternatives[`rev_${String(i).padStart(2, '0')}`] = [['origin-0']];
  }
  for (let i = 0; i < 30; i += 1) {
    alternatives[`alt_${String(i).padStart(2, '0')}`] = [['origin-0'], [`backup-${i}`]];
  }
  const psi = createProofSupportIndex(alternatives);
  const transitions = psi.invalidate('origin-0');

  const items = Object.entries(transitions).map(([id, tr]) => ({
    id,
    group: 3,
    epistemicState: tr === 'review' ? 'conflict' : 'relational_support',
    pulseTag: tr,
    proofKey: proofKey({ sourceId: 'proof', ptr: id, revision: 'r1' }),
  }));
  items.push({
    id: 'secret_rev_99',
    group: 3,
    epistemicState: 'conflict',
    pulseTag: 'review',
    allowed: false,
    proofKey: proofKey({ sourceId: 'secret', ptr: 's99', revision: 'r1' }),
  });

  const proj = projectEchoPulseAtlas({ items });
  const ver = verifyEchoPulseProjection(proj);
  assert.equal(ver.ok, true);

  const visibleReview = proj.nodes.filter((n) => n.pulseTag === 'review').map((n) => n.id);
  const spilloverReview = proj.pulseSummary.spilloverReviewIds;

  assert.equal(visibleReview.length, 8);
  assert.equal(proj.pulseSummary.spilloverReviewCount, 42);
  assert.equal(proj.pulseSummary.spilloverOtherProofCount, 30);
  assert.equal(proj.pulseSummary.redactedReviewCount, 1);
  assert.equal(spilloverReview.includes('secret_rev_99'), false);
  assert.equal(proj.supplement.find((s) => s.id === 'secret_rev_99').reason, 'permission_denied');
  assert.equal(visibleReview.length + spilloverReview.length + proj.pulseSummary.redactedReviewCount, 51);
  assert.equal(proj.pulseSummary.spilloverDigest, canonicalDigest(spilloverReview));
  assert.equal(proj.pulseSummary.failClosed, true);
});

test('Theorem 4: multi-hop anchor dual bounds distinguish visible vs recoverable fidelity', () => {
  const items = [];
  const weights = new Map();
  for (let i = 0; i < 12; i += 1) {
    const id = `h_${String(i).padStart(2, '0')}`;
    weights.set(id, 5);
    items.push({ id, group: 0, epistemicState: 'active', anchored: true, proofKey: proofKey({ sourceId: 't4', ptr: id, revision: 'r1' }) });
  }
  for (let i = 0; i < 8; i += 1) {
    const id = `u_${String(i).padStart(2, '0')}`;
    weights.set(id, 5);
    items.push({ id, group: 1, epistemicState: 'relational_support', proofKey: proofKey({ sourceId: 't4', ptr: id, revision: 'r1' }) });
  }

  const proj = projectEchoPulseAtlas({ items });
  verifyEchoPulseProjection(proj);

  const totalW = [...weights.values()].reduce((a, b) => a + b, 0);
  const wOn = proj.nodes.filter((n) => n.anchored).reduce((s, n) => s + weights.get(n.id), 0);
  const wOff = proj.supplement.filter((n) => n.id.startsWith('h_')).reduce((s, n) => s + weights.get(n.id), 0);
  const betaOn = wOn / totalW;
  const betaOff = wOff / totalW;
  const beta = betaOn + betaOff;

  const survProd = 0.7 ** 4;
  const visLB = betaOn + (1 - beta) * survProd;
  const recLB = beta + (1 - beta) * survProd;

  assert.equal(betaOn, 0.4);
  assert.equal(betaOff, 0.2);
  assert.equal(Number((recLB - visLB).toFixed(6)), Number(betaOff.toFixed(6)));
  assert.ok(recLB > visLB);
});

test('End-to-end 4-quadrant integration with all real ECHO primitives and live ledgerFrozen binding', () => {
  const worlds = compileWorlds({
    mentions: [
      { id: 'm1', atom: { scope: 'cfg', key: 'port' }, occurred: [100, 100], timeBasis: 'certified' },
      { id: 'm2', atom: { scope: 'cfg', key: 'port' }, occurred: [100, 100], timeBasis: 'certified' },
    ],
  });
  const roleProj = projectRole(worlds, 'm1', 'port', [
    { root: 'c1', mention: 'm1', role: 'port', value: 7310, status: 'asserted', allowed: true },
    { root: 'c2', mention: 'm2', role: 'port', value: 7320, status: 'asserted', allowed: true },
  ]);
  const offer = nextRead(
    [
      { answer: '7310', outcomes: { read_cfg: ['7310'] } },
      { answer: '7320', outcomes: { read_cfg: ['7320'] } },
    ],
    [{ id: 'read_cfg', allowed: true, cost: 1 }],
  );
  const rel = runEchoRelationalOperator({
    nodes: [
      { id: 'anchor_0', score: 0.95, scope: 'echo' },
      { id: 'bp_1', score: 0.05, scope: 'echo' },
      { id: 'bp_2', score: 0.0, scope: 'echo' },
    ],
    edges: [
      { from: 'anchor_0', to: 'bp_1', weight: 0.85, scope: 'echo' },
      { from: 'bp_1', to: 'bp_2', weight: 0.75, scope: 'echo' },
    ],
    budget: { maxSlots: 3 },
  });
  const tc = treeCosts(
    [
      { keys: ['x'], facts: [{ id: 'f1', revision: 'r1', values: ['a'], cost: 2, allowed: true, current: true }] },
      { keys: ['x', 'y'], facts: [{ id: 'f2', revision: 'r1', values: ['a', 'b'], cost: 3, allowed: true, current: true }] },
    ],
    [[0, 1]],
  );
  const pl = peel(6, (keep) => keep(1) && keep(4), { monotone: true });
  const mp = minimumProof(['a', 'b'], [
    { id: 'u1', available: true, cost: 2, covers: ['a'] },
    { id: 'u2', available: true, cost: 3, covers: ['b'] },
    { id: 'u3', available: true, cost: 4, covers: ['a', 'b'] },
  ]);
  const sweepStats = chances(32, 8, 2, 2);
  assert.ok(sweepStats.disjointReset >= 0);

  const ledger = makeChainDeltaLedger('echo-atlas');
  ledger.update({ scope: 'echo-atlas', id: 'd1', rev: 1, current: true, allowed: true, role: 'T' });
  const freezeRes = ledger.update({ scope: 'echo-atlas', id: 'd1', rev: 1, current: true, allowed: false, role: 'T' });
  const ledgerFrozenLive = ledger.stats().frozen;
  assert.equal(freezeRes.state, 'review');
  assert.equal(ledgerFrozenLive, true);
  assert.ok(roleProj.state);

  const items = [
    { id: 'anchor_0', group: 0, epistemicState: 'active', anchored: true, protectedSeat: true, proofKey: proofKey({ sourceId: 'e4', ptr: 'f1', revision: 'r1' }) },
    { id: 'mp_bundle', group: 0, epistemicState: 'active', anchored: true, inAtomicGroup: true, proofKey: proofKey({ sourceId: 'e4', ptr: mp.selected[0], revision: 'r1' }) },
    ...rel.ranked.filter((r) => r.retrievalRole === 'relational_support').map((r) => ({
      id: r.id,
      group: 1,
      epistemicState: 'relational_support',
      proofKey: proofKey({ sourceId: 'e4', ptr: r.id, revision: 'r1' }),
    })),
    { id: 'old_v43', group: 2, epistemicState: 'historical', pulseTag: 'superseded', proofKey: proofKey({ sourceId: 'e4', ptr: 'log:v43#seq=1', revision: 'r0' }) },
    { id: 'conflict_port', group: 3, epistemicState: 'conflict', pulseTag: 'review', proofKey: proofKey({ sourceId: 'e4', ptr: 'c1', revision: 'r1' }) },
    { id: 'next_read_cfg', group: 3, epistemicState: 'relational_support', pulseTag: 'next_read', proofKey: proofKey({ sourceId: 'e4', ptr: offer.id, revision: 'r1' }) },
  ];
  const edges = [
    { from: 'anchor_0', to: 'bp_1', kind: 'propagates', weight: 0.85 },
    { from: 'bp_1', to: 'bp_2', kind: 'propagates', weight: 0.75 },
    { from: 'anchor_0', to: 'old_v43', kind: 'supersedes', weight: 1 },
    { from: 'conflict_port', to: 'next_read_cfg', kind: 'requires', weight: 1 },
  ];

  const proj = projectEchoPulseAtlas({
    items,
    edges,
    ledgerFrozen: ledgerFrozenLive,
    nextReadOffer: offer,
    bundles: [{ id: 'min-proof', selected: mp.selected, cost: mp.cost, peelCore: pl.answer, treeMinCost: tc.minimum }],
  });
  const ver = verifyEchoPulseProjection(proj, { expectedLedgerFrozen: ledgerFrozenLive });
  assert.equal(ver.ok, true);
  assert.equal(proj.pulseSummary.failClosed, true);
  for (let g = 0; g < 4; g += 1) {
    assert.ok(proj.nodes.some((n) => n.group === g), `expected quadrant ${g} to be populated`);
  }
});

test('projectEchoPulseAtlas rejects malformed inputs and downgrades unproven active nodes', () => {
  assert.throws(() => projectEchoPulseAtlas({ items: [] }, { maxVisible: 0 }), /INVALID_OPTION_MAX_VISIBLE/);
  assert.throws(() => projectEchoPulseAtlas({ items: [] }, { maxVisible: 33 }), /INVALID_OPTION_MAX_VISIBLE/);
  assert.throws(() => projectEchoPulseAtlas({ items: [] }, { maxPerQuadrant: 9 }), /INVALID_OPTION_MAX_PER_QUADRANT/);
  assert.throws(() => projectEchoPulseAtlas({ items: [{ id: '  ', group: 0, epistemicState: 'active' }] }), /INVALID_ITEM_ID/);
  assert.throws(() => projectEchoPulseAtlas({
    items: [
      { id: 'dup', group: 0, epistemicState: 'active', proofKey: 'pk1' },
      { id: 'dup', group: 0, epistemicState: 'active', proofKey: 'pk2' },
    ],
  }), /DUPLICATE_ITEM_ID/);
  assert.throws(() => projectEchoPulseAtlas({ items: [{ id: 'a', group: 4, epistemicState: 'active' }] }), /INVALID_GROUP/);
  assert.throws(() => projectEchoPulseAtlas({ items: [{ id: 'a', group: 0, epistemicState: 'bogus' }] }), /INVALID_EPISTEMIC_STATE/);
  assert.throws(() => projectEchoPulseAtlas({ items: [{ id: 'a', group: 0, epistemicState: 'active', reason: 'bogus' }] }), /INVALID_REASON/);
  assert.throws(() => projectEchoPulseAtlas({
    items: [
      { id: 'a', group: 0, epistemicState: 'active', proofKey: 'pk1' },
      { id: 'b', group: 0, epistemicState: 'active', proofKey: 'pk2' },
    ],
    edges: [{ from: 'a', to: 'b', kind: 'unknown_kind' }],
  }), /UNKNOWN_EDGE_KIND/);
  assert.throws(() => projectEchoPulseAtlas({
    items: [
      { id: 'a', group: 0, epistemicState: 'active', proofKey: 'pk1' },
      { id: 'b', group: 0, epistemicState: 'active', proofKey: 'pk2' },
    ],
    edges: [{ from: 'a', to: 'b', kind: 'supports', weight: -0.5 }],
  }), /INVALID_EDGE_WEIGHT/);

  const proj = projectEchoPulseAtlas({
    items: [
      { id: 'unproven', group: 0, epistemicState: 'active', proofKey: 'missing' },
      { id: 'valid', group: 0, epistemicState: 'active', proofKey: 'pk:valid:1' },
    ],
    edges: [
      { from: 'valid', to: 'ghost', kind: 'supports' },
      { from: 'valid', to: 'valid', kind: 'supports' },
    ],
  });
  verifyEchoPulseProjection(proj);
  assert.equal(proj.auditMeta.downgradedUnprovenActive, 1);
  assert.equal(proj.auditMeta.rejectedDanglingEdges, 1);
  assert.equal(proj.auditMeta.rejectedSelfLoopEdges, 1);
  assert.equal(proj.nodes.some((n) => n.id === 'unproven'), false);
  assert.equal(proj.supplement.find((s) => s.id === 'unproven').reason, 'unverified_pending');
});

test('25+ adversarial Fail-Closed negative gates including limits tampering and spilloverReviewIds order violation', () => {
  const validSnapshot = {
    items: [
      { id: 'n0', group: 0, epistemicState: 'active', proofKey: 's:n0:r1', anchored: true },
      { id: 'n1', group: 1, epistemicState: 'relational_support', proofKey: 's:n1:r1' },
      { id: 'n2', group: 2, epistemicState: 'historical', proofKey: 's:n2:r1' },
      { id: 'r0', group: 3, epistemicState: 'conflict', pulseTag: 'review', proofKey: 's:r0:r1' },
      { id: 'sec_rev', group: 3, epistemicState: 'conflict', pulseTag: 'review', allowed: false, proofKey: 's:sec:r1' },
      ...Array.from({ length: 10 }, (_, i) => ({
        id: `r_ov_${i}`,
        group: 3,
        epistemicState: 'conflict',
        pulseTag: 'review',
        proofKey: `s:r_ov_${i}:r1`,
      })),
    ],
    edges: [
      { from: 'n0', to: 'n1', kind: 'propagates' },
      { from: 'n0', to: 'n2', kind: 'supersedes' },
      { from: 'r_ov_8', to: 'r_ov_9', kind: 'supersedes' },
    ],
  };

  const baseProj = projectEchoPulseAtlas(validSnapshot);
  assert.equal(verifyEchoPulseProjection(baseProj).ok, true);

  // Omitting limits entirely falls back cleanly to MAX_VISIBLE_NODES / MAX_QUADRANT_SLOTS
  const noLimits = structuredClone(baseProj);
  delete noLimits.limits;
  assert.equal(verifyEchoPulseProjection(noLimits).ok, true);

  const ledgerOnlyProj = projectEchoPulseAtlas({
    items: [{ id: 'a0', group: 0, epistemicState: 'active', proofKey: 's:a0:r1', anchored: true }],
    ledgerFrozen: true,
  });
  const visConflictOnlyProj = projectEchoPulseAtlas({
    items: [{ id: 'c0', group: 3, epistemicState: 'conflict', proofKey: 's:c0:r1' }],
  });
  const offConflictOnlyProj = projectEchoPulseAtlas({
    items: [{ id: 'c1', group: 3, epistemicState: 'conflict', allowed: false, proofKey: 's:c1:r1' }],
  });

  const negatives = [
    ['G00_null_projection', null, () => {}, {}, 'GATE_00_INVALID_PROJECTION'],
    ['G00_missing_fields', baseProj, (p) => { delete p.coverage.reasonCounts; }, {}, 'GATE_00_MISSING_FIELDS'],
    ['G01_limits_null', baseProj, (p) => { p.limits = null; }, {}, 'GATE_01_INVALID_LIMITS'],
    ['G01_limits_array', baseProj, (p) => { p.limits = [32, 8]; }, {}, 'GATE_01_INVALID_LIMITS'],
    ['G01_limits_maxVisible_zero', baseProj, (p) => { p.limits = { maxVisible: 0, maxPerQuadrant: 8 }; }, {}, 'GATE_01_INVALID_LIMITS'],
    ['G01_limits_maxVisible_overflow', baseProj, (p) => { p.limits = { maxVisible: 33, maxPerQuadrant: 8 }; }, {}, 'GATE_01_INVALID_LIMITS'],
    ['G01_limits_maxVisible_float', baseProj, (p) => { p.limits = { maxVisible: 16.5, maxPerQuadrant: 8 }; }, {}, 'GATE_01_INVALID_LIMITS'],
    ['G01_limits_maxVisible_string', baseProj, (p) => { p.limits = { maxVisible: '32', maxPerQuadrant: 8 }; }, {}, 'GATE_01_INVALID_LIMITS'],
    ['G01_limits_maxPerQuad_zero', baseProj, (p) => { p.limits = { maxVisible: 32, maxPerQuadrant: 0 }; }, {}, 'GATE_01_INVALID_LIMITS'],
    ['G01_limits_maxPerQuad_overflow', baseProj, (p) => { p.limits = { maxVisible: 32, maxPerQuadrant: 9 }; }, {}, 'GATE_01_INVALID_LIMITS'],
    ['G01_visible_overflow', baseProj, (p) => {
      for (let i = 0; i < 25; i += 1) p.nodes.push({ id: `x_${i}`, label: `x_${i}`, group: 0, slot: 0, coords: [0, 0], epistemicState: 'active', proofKey: 's:x:1' });
    }, {}, 'GATE_01_VISIBLE_OVERFLOW'],
    ['G02_coords_tamper', baseProj, (p) => { p.nodes[0].coords = [99999, -99999]; }, {}, 'GATE_02_COORDS_MISMATCH'],
    ['G02_slot_collision', baseProj, (p) => {
      p.nodes[1].group = p.nodes[0].group;
      p.nodes[1].slot = p.nodes[0].slot;
      p.nodes[1].coords = [...p.nodes[0].coords];
    }, {}, 'GATE_02_SLOT_COLLISION'],
    ['G03_duplicate_id', baseProj, (p) => { p.supplement[0].id = p.nodes[0].id; }, {}, 'GATE_03_DUPLICATE_ID'],
    ['G04_stateCounts_negative_sum_preserving', baseProj, (p) => {
      p.coverage.stateCounts.active += 50;
      p.coverage.stateCounts.conflict -= 50;
    }, {}, 'GATE_04_STATE_BUCKET_MISMATCH'],
    ['G04_false_missing_tamper', baseProj, (p) => { p.coverage.truncationFalseMissing = 1; }, {}, 'GATE_04_FALSE_MISSING_NONZERO'],
    ['G05_invalid_state', baseProj, (p) => { p.nodes[0].epistemicState = 'hallucinated_ok'; }, {}, 'GATE_05_INVALID_STATE'],
    ['G06_reasonCounts_tamper', baseProj, (p) => { p.coverage.reasonCounts.fake_reason = 99; }, {}, 'GATE_06_REASON_COUNTS_KEYS_MISMATCH'],
    ['G07_dead_proof_key_active', baseProj, (p) => { p.nodes[0].proofKey = ''; }, {}, 'GATE_07_DEAD_PROOF_KEY_ON_ACTIVE'],
    ['G07_gated_pending_on_screen', baseProj, (p) => {
      const prev = p.nodes[0].epistemicState;
      p.nodes[0].epistemicState = 'gated_pending';
      p.coverage.stateCounts[prev] -= 1;
      p.coverage.stateCounts.gated_pending += 1;
    }, {}, 'GATE_07_UNVERIFIED_PROMOTED_ON_SCREEN'],
    ['G08_edge_family_spoof', baseProj, (p) => {
      p.edges.push({ from: 'n2', to: 'n0', kind: 'supersedes', family: 'pos', weight: 1, proofKey: '' });
      p.allEdgesCount += 1;
    }, {}, 'GATE_08_EDGE_FAMILY_MISMATCH'],
    ['G08_supplement_edge_misplaced', baseProj, (p) => {
      const moved = p.edges.pop();
      p.supplementEdges.push(moved);
    }, {}, 'GATE_08_SUPPLEMENT_EDGE_MISPLACED'],
    ['G09_offscreen_evolution_cycle', baseProj, (p) => {
      p.supplementEdges.push({ from: 'r_ov_9', to: 'r_ov_8', kind: 'supersedes', family: 'evo', weight: 1, proofKey: '' });
      p.allEdgesCount += 1;
    }, {}, 'GATE_09_EVOLUTION_CYCLE'],
    ['G10_permission_denied_id_leak', baseProj, (p) => { p.pulseSummary.spilloverReviewIds.push('sec_rev'); }, {}, 'GATE_10_PERMISSION_DENIED_ID_LEAK'],
    ['G10_spillover_order_reversed', baseProj, (p) => { p.pulseSummary.spilloverReviewIds.reverse(); }, {}, 'GATE_10_SPILLOVER_ORDER_VIOLATION'],
    ['G10_spillover_order_swapped', baseProj, (p) => {
      const arr = p.pulseSummary.spilloverReviewIds;
      assert.ok(arr.length >= 2);
      [arr[0], arr[1]] = [arr[1], arr[0]];
    }, {}, 'GATE_10_SPILLOVER_ORDER_VIOLATION'],
    ['G10_other_proof_count_tamper', baseProj, (p) => { p.pulseSummary.spilloverOtherProofCount = 999; }, {}, 'GATE_10_OTHER_PROOF_COUNT_MISMATCH'],
    ['G10_redacted_count_tamper', baseProj, (p) => { p.pulseSummary.redactedReviewCount = 0; }, {}, 'GATE_10_REDACTED_COUNT_MISMATCH'],
    ['G11_spillover_digest_tamper', baseProj, (p) => { p.pulseSummary.spilloverDigest = 'deadbeef'.repeat(8); }, {}, 'GATE_11_SPILLOVER_DIGEST_MISMATCH'],
    ['G12_spillover_conflict_count_tamper', baseProj, (p) => { p.pulseSummary.spilloverConflictCount = 999; }, {}, 'GATE_12_SPILLOVER_CONFLICT_MISMATCH'],
    ['G12_ledgerFrozen_snapshot_tamper', ledgerOnlyProj, (p) => {
      p.pulseSummary.ledgerFrozen = false;
      p.pulseSummary.failClosed = false;
    }, { expectedLedgerFrozen: true }, 'GATE_12_LEDGER_FROZEN_TAMPER'],
    ['G12_failClosed_branch_visible_conflict', visConflictOnlyProj, (p) => { p.pulseSummary.failClosed = false; }, {}, 'GATE_12_FAIL_CLOSED_VIOLATION'],
    ['G12_failClosed_branch_offscreen_conflict', offConflictOnlyProj, (p) => { p.pulseSummary.failClosed = false; }, {}, 'GATE_12_FAIL_CLOSED_VIOLATION'],
    ['G12_failClosed_branch_ledger_frozen', ledgerOnlyProj, (p) => { p.pulseSummary.failClosed = false; }, {}, 'GATE_12_FAIL_CLOSED_VIOLATION'],
  ];

  for (const [name, src, mutate, vOpts, expectedCode] of negatives) {
    const p = src === null ? null : structuredClone(src);
    mutate(p);
    assert.throws(
      () => verifyEchoPulseProjection(p, vOpts),
      (err) => err instanceof Error && err.message.startsWith(expectedCode),
      `${name}: expected error starting with ${expectedCode}`,
    );
  }
});
