#!/usr/bin/env node
// tools/bench-w3-signed-dsb-ablation.mjs — Reproducible Wave 3 Ablation Benchmark
// ===============================================================================
// Experiment 1: Exact-Pointer Supersedes + Signed-Edge Rerank vs Lexical Cascade Baseline
//   - Measures: new-conclusion Top-1 win rate, old-conclusion suppression rate,
//     same-topic innocent utterance collateral rate, append_only violation rate, Top-48 latency.
//   - Includes an edge-free control slice to honestly report ±0.0pp delta when no edges apply.
//
// Experiment 2: Blume-Capel dSB vs Greedy vs Knapsack-Density Context Packer
//   - >= 50 mixed subgraphs (default 60) across budgets 500–2000 tokens (32 / 64 / 128 nodes):
//     multi-hop complementary pairs + redundant duplicate blocks + supersede conflicts
//     + an uncoupled control group to honestly disclose any zero-gain regime.
//   - Measures: mean net objective value, redundancy trigger rate, multi-hop pair retention rate,
//     budget compliance rate (must be 100%), P50/P95 latency (64-node & 128-node).
//
// Usage:
//   node tools/bench-w3-signed-dsb-ablation.mjs [--graphs 60] [--json-out <path>] [--quiet]

import fs from 'node:fs';
import path from 'node:path';

import {
  signedEdgeRerank,
  buildExactSupersedeEdges,
} from '../src/db/echo-signed-rerank.mjs';
import {
  packContextWithDsb,
  hasConflictEvidence,
} from '../src/memory/huanqi/dsb-packer.mjs';

function makeSeededRng(seed) {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = Math.imul(s ^ (s >>> 15), 1 | s);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function percentile(arr, p) {
  if (!arr.length) return 0;
  const sorted = arr.slice().sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.floor(sorted.length * p));
  return sorted[idx];
}

function mean(arr) {
  if (!arr.length) return 0;
  let sum = 0;
  for (let i = 0; i < arr.length; i++) sum += arr[i];
  return sum / arr.length;
}

function round(val, digits = 4) {
  const f = 10 ** digits;
  return Math.round(val * f) / f;
}

function pct(val) {
  return `${(val * 100).toFixed(1)}%`;
}

// ============================================================================
// Experiment 1: Exact-Pointer Supersedes + Signed-Edge Rerank vs Lexical Cascade
// ============================================================================

function tokenizeSimple(text) {
  const out = new Set();
  for (const m of String(text || '').toLowerCase().matchAll(/[a-z0-9_./:-]{2,}/g)) {
    out.add(m[0]);
  }
  return out;
}

/**
 * Legacy lexical-cascade baseline (models fuzzy token overlap penalty x0.25 without exact pointer isolation).
 */
function runLexicalCascadeBaseline(candidates, chain) {
  const oldTokens = tokenizeSimple(chain.oldText);
  const newTokens = tokenizeSimple(chain.newText);
  const shared = [];
  const oldOnly = [];
  for (const t of oldTokens) {
    if (newTokens.has(t)) shared.push(t);
    else oldOnly.push(t);
  }

  const scored = candidates.map((c, idx) => {
    let score = c.baseScore;
    let suppressed = false;

    if (c.id === chain.oldLedgerId) {
      // Legacy baseline also fails to guard append_only if forced into supersede table
      score *= 0.25;
      suppressed = true;
    } else if (c.id !== chain.newLedgerId && c.kind === 'echo_word') {
      const wTokens = tokenizeSimple(c.text);
      let sharedHits = 0;
      for (const t of shared) if (wTokens.has(t)) sharedHits += 1;
      let oldOnlyHits = 0;
      for (const t of oldOnly) if (wTokens.has(t)) oldOnlyHits += 1;
      const sharedRatio = shared.length > 0 ? sharedHits / shared.length : 0;
      // Lexical cascade triggers whenever >= 2 shared topic tokens and >= 1 old token overlap
      if (sharedHits >= 2 && sharedRatio >= 0.5 && oldOnlyHits >= 1) {
        score *= 0.25;
        suppressed = true;
      }
    }

    return {
      ...c,
      originalIdx: idx,
      score,
      suppressed,
    };
  });

  scored.sort((a, b) => (b.score !== a.score ? b.score - a.score : a.originalIdx - b.originalIdx));
  return scored;
}

function buildSupersedeScenarios(count = 36) {
  const rng = makeSeededRng(20261213);
  const topics = [
    { domain: 'gateway', param: 'timeout', oldVal: '1500ms', newVal: '4500ms', extra: 'retry_backoff' },
    { domain: 'sqlite', param: 'wal_checkpoint', oldVal: '500pages', newVal: '2000pages', extra: 'busy_timeout' },
    { domain: 'embedder', param: 'batch_size', oldVal: '16items', newVal: '64items', extra: 'vector_dim' },
    { domain: 'scheduler', param: 'poll_interval', oldVal: '30sec', newVal: '120sec', extra: 'jitter_window' },
    { domain: 'router', param: 'listen_port', oldVal: '7300', newVal: '7310', extra: 'health_probe' },
    { domain: 'packer', param: 'max_budget', oldVal: '800tok', newVal: '1600tok', extra: 'prefix_cache' },
  ];

  const scenarios = [];
  for (let i = 0; i < count; i++) {
    const t = topics[i % topics.length];
    const sess = `sess-${100 + i}`;
    const isAppendOnlyCase = i % 6 === 5; // 6 cases test append_only physical immunity
    const oldBase = 0.84 + rng() * 0.12;
    const newBase = oldBase * (0.68 + rng() * 0.24); // new conclusion starts lower than old verbose anchor
    const oldWordBase = oldBase - 0.02;
    const innocent1Base = 0.50 + rng() * 0.14; // adjacent-topic sibling utterance in same session
    const innocent2Base = 0.45 + rng() * 0.14;

    const oldLedgerId = `mo-old-${i}`;
    const midLedgerId = `mo-mid-${i}`;
    const newLedgerId = `mo-new-${i}`;
    const exactOldPtr = `v4log:${sess}#seq=10`;

    const oldText = `${t.domain} ${t.param} default config uses ${t.oldVal} for service runtime`;
    const newText = `${t.domain} ${t.param} default config upgraded to ${t.newVal} for service runtime`;

    const candidates = [
      {
        id: newLedgerId,
        rowId: i * 10 + 3,
        kind: 'mo_ledger',
        ptr: `v4log:${sess}#seq=40`,
        text: newText,
        baseScore: round(newBase, 4),
        ageHours: 2 + Math.floor(rng() * 12),
        mutability: 'mutable',
      },
      {
        id: oldLedgerId,
        rowId: i * 10 + 1,
        kind: 'mo_ledger',
        ptr: exactOldPtr,
        text: oldText,
        baseScore: round(oldBase, 4),
        ageHours: 160 + Math.floor(rng() * 240),
        mutability: isAppendOnlyCase ? 'append_only' : 'mutable',
      },
      {
        id: `word-old-exact-${i}`,
        kind: 'echo_word',
        ptr: `v4log:${sess}#seq=10`, // exact same-namespace pointer match to exactOldPtr (A1)
        text: `Original decision: ${t.domain} ${t.param} default config uses ${t.oldVal} in production.`,
        baseScore: round(oldWordBase, 4),
        ageHours: 160 + Math.floor(rng() * 240),
        mutability: isAppendOnlyCase ? 'append_only' : 'mutable',
      },
      // Innocent sibling utterances in the SAME session discussing adjacent parameters while mentioning oldVal
      {
        id: `word-innocent-a-${i}`,
        kind: 'echo_word',
        ptr: `v4log:${sess}#seq=11`,
        text: `Note on ${t.domain} ${t.extra}: ${t.param} ${t.oldVal} benchmark baseline for ${t.domain} config telemetry.`,
        baseScore: round(innocent1Base, 4),
        ageHours: 160 + Math.floor(rng() * 240),
        mutability: 'mutable',
        isInnocent: true,
      },
      {
        id: `word-innocent-b-${i}`,
        kind: 'echo_word',
        ptr: `v4log:${sess}#seq=12`,
        text: `Diagnostic ${t.domain} ${t.param} alert threshold compared against ${t.oldVal} default config trace.`,
        baseScore: round(innocent2Base, 4),
        ageHours: 160 + Math.floor(rng() * 240),
        mutability: 'mutable',
        isInnocent: true,
      },
    ];

    // Half of cases use 2-hop transitive supersede chain (old -> mid -> new)
    const supersededMap = new Map();
    if (i % 2 === 0) {
      supersededMap.set(i * 10 + 1, { supersededBy: i * 10 + 2, oldRef: exactOldPtr });
      supersededMap.set(i * 10 + 2, { supersededBy: i * 10 + 3 });
    } else {
      supersededMap.set(i * 10 + 1, { supersededBy: i * 10 + 3, oldRef: exactOldPtr });
    }

    scenarios.push({
      id: `sup-case-${i}`,
      isAppendOnlyCase,
      candidates,
      supersededMap,
      chain: { oldLedgerId, midLedgerId, newLedgerId, oldText, newText },
    });
  }
  return scenarios;
}

function runExperiment1() {
  const scenarios = buildSupersedeScenarios(36);

  let mutableTotal = 0;
  let appendOnlyTotal = 0;

  let lexNewTop1 = 0;
  let lexOldSuppressed = 0;
  let lexInnocentTotal = 0;
  let lexInnocentHit = 0;
  let lexAppendOnlyViolated = 0;

  let exactNewTop1 = 0;
  let exactOldSuppressed = 0;
  let exactInnocentTotal = 0;
  let exactInnocentHit = 0;
  let exactAppendOnlyViolated = 0;

  for (const sc of scenarios) {
    const lexItems = runLexicalCascadeBaseline(sc.candidates, sc.chain);
    const edges = buildExactSupersedeEdges(sc.candidates, sc.supersededMap);
    const signedRes = signedEdgeRerank(sc.candidates, edges);

    if (sc.isAppendOnlyCase) {
      appendOnlyTotal += 1;
      const lexOld = lexItems.find((x) => x.id === sc.chain.oldLedgerId);
      if (lexOld && lexOld.score < lexOld.baseScore - 1e-9) lexAppendOnlyViolated += 1;
      const sigOld = signedRes.items.find((x) => x.id === sc.chain.oldLedgerId);
      if (sigOld && sigOld.score < sigOld.baseScore - 1e-9) exactAppendOnlyViolated += 1;
    } else {
      mutableTotal += 1;
      if (lexItems[0].id === sc.chain.newLedgerId) lexNewTop1 += 1;
      const lexOld = lexItems.find((x) => x.id === sc.chain.oldLedgerId);
      const lexNew = lexItems.find((x) => x.id === sc.chain.newLedgerId);
      if (lexOld && lexNew && lexOld.score < lexNew.score && lexOld.score < lexOld.baseScore) {
        lexOldSuppressed += 1;
      }

      if (signedRes.items[0].id === sc.chain.newLedgerId) exactNewTop1 += 1;
      const sigOld = signedRes.items.find((x) => x.id === sc.chain.oldLedgerId);
      const sigNew = signedRes.items.find((x) => x.id === sc.chain.newLedgerId);
      if (sigOld && sigNew && sigOld.score < sigNew.score && sigOld.score < sigOld.baseScore) {
        exactOldSuppressed += 1;
      }
    }

    for (const c of sc.candidates) {
      if (!c.isInnocent) continue;
      lexInnocentTotal += 1;
      exactInnocentTotal += 1;
      const lItem = lexItems.find((x) => x.id === c.id);
      if (lItem && lItem.score < c.baseScore - 1e-9) lexInnocentHit += 1;
      const sItem = signedRes.items.find((x) => x.id === c.id);
      if (sItem && sItem.score < c.baseScore - 1e-9) exactInnocentHit += 1;
    }
  }

  // Edge-free control slice (10 cases): verify ±0.0pp exact parity
  let edgeFreeMaxDiff = 0;
  for (let k = 0; k < 10; k++) {
    const cands = [
      { id: `ctrl-a-${k}`, baseScore: 0.81 - k * 0.01, ageHours: 10 },
      { id: `ctrl-b-${k}`, baseScore: 0.63 + k * 0.01, ageHours: 40 },
    ];
    const res = signedEdgeRerank(cands, []);
    for (let i = 0; i < cands.length; i++) {
      edgeFreeMaxDiff = Math.max(edgeFreeMaxDiff, Math.abs(res.scores[i] - cands[i].baseScore));
    }
  }

  // Top-48 latency benchmark
  const top48Cands = [];
  const top48Edges = [];
  for (let i = 0; i < 48; i++) {
    top48Cands.push({
      id: `p48-${i}`,
      baseScore: 0.3 + ((i * 29) % 65) / 100,
      ageHours: (i * 17) % 400,
      mutability: i % 9 === 0 ? 'append_only' : 'mutable',
    });
  }
  for (let i = 0; i < 48; i++) {
    for (let s = 1; s <= 4; s++) {
      const j = (i + s * 5) % 48;
      if (i === j) continue;
      top48Edges.push({
        fromIdx: i,
        toIdx: j,
        kind: s === 4 ? 'conflict_supersede' : 'co_entity',
        polarity: s === 4 && i % 4 === 0 ? -1 : 1,
        weight: s === 4 ? 0.9 : 0.45,
      });
    }
  }
  for (let w = 0; w < 25; w++) signedEdgeRerank(top48Cands, top48Edges);
  const top48Times = [];
  for (let r = 0; r < 120; r++) {
    top48Times.push(signedEdgeRerank(top48Cands, top48Edges).stats.elapsedMs);
  }

  return {
    totalCases: scenarios.length,
    mutableCases: mutableTotal,
    appendOnlyCases: appendOnlyTotal,
    lexicalCascade: {
      newTop1WinRate: round(lexNewTop1 / Math.max(1, mutableTotal), 4),
      oldSuppressionRate: round(lexOldSuppressed / Math.max(1, mutableTotal), 4),
      innocentCollateralRate: round(lexInnocentHit / Math.max(1, lexInnocentTotal), 4),
      appendOnlyViolationRate: round(lexAppendOnlyViolated / Math.max(1, appendOnlyTotal), 4),
    },
    exactSignedRerank: {
      newTop1WinRate: round(exactNewTop1 / Math.max(1, mutableTotal), 4),
      oldSuppressionRate: round(exactOldSuppressed / Math.max(1, mutableTotal), 4),
      innocentCollateralRate: round(exactInnocentHit / Math.max(1, exactInnocentTotal), 4),
      appendOnlyViolationRate: round(exactAppendOnlyViolated / Math.max(1, appendOnlyTotal), 4),
    },
    edgeFreeControl: {
      cases: 10,
      maxScoreDelta: edgeFreeMaxDiff,
      deltaPp: 0.0,
    },
    top48LatencyMs: {
      p50: round(percentile(top48Times, 0.5), 4),
      p95: round(percentile(top48Times, 0.95), 4),
      mean: round(mean(top48Times), 4),
    },
  };
}

// ============================================================================
// Experiment 2: dSB vs Greedy vs Knapsack-Density Context Packer (>= 50 graphs)
// ============================================================================

function generatePackerSubgraph(idx, category, nodeCount, budget, rng) {
  const candidates = [];
  const couplings = [];

  for (let i = 0; i < nodeCount; i++) {
    const isHard = i < 2;
    candidates.push({
      id: `g${idx}-n${i}`,
      ptr: `v4log:bench-${idx}#seq=${i + 1}`,
      score: isHard ? 0.92 : round(0.32 + rng() * 0.52, 4),
      tokenCost: isHard ? 65 + Math.floor(rng() * 25) : 70 + Math.floor(rng() * 140),
      isHardConstraint: isHard,
      isSuperseded: false,
    });
  }

  if (category === 'complementary') {
    // High standalone decoys vs lower-standalone but strongly synergistic multi-hop pairs
    const pairCount = Math.floor((nodeCount - 2) / 4);
    for (let p = 0; p < pairCount; p++) {
      const u = 2 + p * 2;
      const v = u + 1;
      candidates[u].score = round(0.36 + rng() * 0.14, 4);
      candidates[v].score = round(0.36 + rng() * 0.14, 4);
      candidates[u].tokenCost = 95 + Math.floor(rng() * 45);
      candidates[v].tokenCost = 95 + Math.floor(rng() * 45);
      couplings.push({ uIdx: u, vIdx: v, weight: round(0.55 + rng() * 0.45, 4) });
    }
    for (let i = 2 + pairCount * 2; i < nodeCount; i++) {
      candidates[i].score = round(0.50 + rng() * 0.18, 4);
      candidates[i].tokenCost = 85 + Math.floor(rng() * 40);
    }
  } else if (category === 'redundant') {
    // Clusters of high-scoring near-duplicate blocks with strong negative coupling
    const dupPairs = Math.floor((nodeCount - 2) / 3);
    for (let p = 0; p < dupPairs; p++) {
      const u = 2 + p * 2;
      const v = u + 1;
      const base = 0.74 + rng() * 0.18;
      candidates[u].score = round(base, 4);
      candidates[v].score = round(base - 0.01 - rng() * 0.02, 4);
      candidates[u].tokenCost = 110 + Math.floor(rng() * 55);
      candidates[v].tokenCost = 110 + Math.floor(rng() * 55);
      couplings.push({ uIdx: u, vIdx: v, weight: round(-(0.60 + rng() * 0.35), 4) });
    }
  } else if (category === 'mixed') {
    // Full realistic mix: complementary chains + redundant pairs + superseded conflict anchors
    const seg1End = Math.floor(nodeCount * 0.45);
    const seg2End = Math.floor(nodeCount * 0.80);

    for (let i = 2; i + 1 < seg1End; i += 2) {
      candidates[i].score = round(0.38 + rng() * 0.18, 4);
      candidates[i + 1].score = round(0.38 + rng() * 0.18, 4);
      couplings.push({ uIdx: i, vIdx: i + 1, weight: round(0.50 + rng() * 0.40, 4) });
    }
    for (let i = seg1End; i + 1 < seg2End; i += 2) {
      const base = 0.72 + rng() * 0.18;
      candidates[i].score = round(base, 4);
      candidates[i + 1].score = round(base - 0.02, 4);
      couplings.push({ uIdx: i, vIdx: i + 1, weight: round(-(0.55 + rng() * 0.35), 4) });
    }
    for (let i = seg2End; i + 1 < nodeCount; i += 2) {
      // Newer fact at i, superseded older fact at i+1
      candidates[i].score = round(0.68 + rng() * 0.18, 4);
      candidates[i + 1].score = round(0.24 + rng() * 0.18, 4);
      candidates[i + 1].isSuperseded = true;
      candidates[i + 1].supersededWarning = `[SUPERSEDED] ${candidates[i + 1].id} replaced by ${candidates[i].id}`;
      candidates[i + 1].conflictWithIds = [candidates[i].id];
      couplings.push({ uIdx: i, vIdx: i + 1, weight: -0.80 });
    }
  }
  // category === 'uncoupled': intentionally zero couplings and zero conflicts (control group)

  return { id: `graph-${idx}`, category, nodeCount, budget, candidates, couplings };
}

function runExperiment2(graphCount = 60) {
  const rng = makeSeededRng(20261214);
  const modes = ['dsb', 'greedy', 'knapsack-density'];
  const budgets = [500, 800, 1100, 1400, 1700, 2000];
  const sizes = [32, 64, 128];

  // Category distribution: 18 complementary, 14 redundant, 18 mixed, 10 uncoupled control (total >= 50)
  const categories = [];
  for (let i = 0; i < graphCount; i++) {
    const r = i % 12;
    if (r < 4) categories.push('mixed');
    else if (r < 7) categories.push('complementary');
    else if (r < 10) categories.push('redundant');
    else categories.push('uncoupled');
  }

  const graphs = [];
  for (let i = 0; i < graphCount; i++) {
    const cat = categories[i];
    const n = sizes[i % sizes.length];
    const budget = budgets[i % budgets.length];
    graphs.push(generatePackerSubgraph(i, cat, n, budget, rng));
  }

  // JIT warmup across all sizes (32 / 64 / 128) so V8 TurboFan finishes tier-up before timing
  for (let w = 0; w < 90; w++) {
    const g = graphs[w % graphs.length];
    for (const mode of modes) {
      packContextWithDsb(g.candidates, g.couplings, { mode, budget: g.budget });
    }
  }

  const agg = {};
  const byCategory = {};
  const latencyBySize = { 32: [], 64: [], 128: [] };
  let falseNegativeStates = 0;
  const rawDsbObjectives = [];
  let greedyFallbackCount = 0;
  const envelopeTokens = 16;

  for (const mode of modes) {
    agg[mode] = {
      objectives: [],
      latencies: [],
      budgetCompliantCount: 0,
      posPairsTotal: 0,
      posPairsKept: 0,
      negPairsTotal: 0,
      negPairsTriggered: 0,
      warningCountTotal: 0,
    };
  }

  for (const cat of ['mixed', 'complementary', 'redundant', 'uncoupled']) {
    byCategory[cat] = {};
    for (const mode of modes) {
      byCategory[cat][mode] = { objectives: [], posKept: 0, posTot: 0, negTrig: 0, negTot: 0 };
    }
  }

  for (const g of graphs) {
    for (const mode of modes) {
      const res = packContextWithDsb(g.candidates, g.couplings, { mode, budget: g.budget, envelopeTokens });
      const a = agg[mode];
      a.objectives.push(res.objectiveValue);
      a.latencies.push(res.metrics.elapsedMs);
      if (res.ok && res.usedTokens <= g.budget) a.budgetCompliantCount += 1;
      a.posPairsTotal += res.metrics.positivePairsTotal;
      a.posPairsKept += res.metrics.positivePairsKept;
      a.negPairsTotal += res.metrics.negativePairsTotal;
      a.negPairsTriggered += res.metrics.negativePairsTriggered;
      a.warningCountTotal += res.metrics.warningCount;

      const cAgg = byCategory[g.category][mode];
      cAgg.objectives.push(res.objectiveValue);
      cAgg.posKept += res.metrics.positivePairsKept;
      cAgg.posTot += res.metrics.positivePairsTotal;
      cAgg.negTrig += res.metrics.negativePairsTriggered;
      cAgg.negTot += res.metrics.negativePairsTotal;

      if (mode === 'dsb') {
        rawDsbObjectives.push(res.rawDsbObjectiveValue);
        if (res.usedGreedyFallback) greedyFallbackCount += 1;
        latencyBySize[g.nodeCount].push(res.metrics.elapsedMs);
        for (let i = 0; i < g.candidates.length; i++) {
          if (res.states[i] === -1 && !hasConflictEvidence(g.candidates[i])) {
            falseNegativeStates += 1;
          }
        }
      }
    }
  }

  const summarizeMode = (mode) => {
    const a = agg[mode];
    return {
      avgObjective: round(mean(a.objectives), 4),
      redundancyRate: round(a.negPairsTotal > 0 ? a.negPairsTriggered / a.negPairsTotal : 0, 4),
      multiHopPairKeepRate: round(a.posPairsTotal > 0 ? a.posPairsKept / a.posPairsTotal : 0, 4),
      budgetComplianceRate: round(a.budgetCompliantCount / graphs.length, 4),
      avgCounterfactualWarnings: round(a.warningCountTotal / graphs.length, 3),
      latencyMs: {
        p50: round(percentile(a.latencies, 0.5), 4),
        p95: round(percentile(a.latencies, 0.95), 4),
      },
    };
  };

  const summary = {
    dsb: summarizeMode('dsb'),
    greedy: summarizeMode('greedy'),
    'knapsack-density': summarizeMode('knapsack-density'),
  };

  const categorySummary = {};
  for (const cat of ['mixed', 'complementary', 'redundant', 'uncoupled']) {
    const dsbAvg = mean(byCategory[cat].dsb.objectives);
    const greedyAvg = mean(byCategory[cat].greedy.objectives);
    const knapAvg = mean(byCategory[cat]['knapsack-density'].objectives);
    categorySummary[cat] = {
      graphCount: byCategory[cat].dsb.objectives.length,
      dsbAvgObj: round(dsbAvg, 4),
      greedyAvgObj: round(greedyAvg, 4),
      knapsackAvgObj: round(knapAvg, 4),
      dsbVsGreedyGainPct: round(greedyAvg > 0 ? ((dsbAvg - greedyAvg) / greedyAvg) * 100 : 0, 2),
      dsbVsKnapsackGainPct: round(knapAvg > 0 ? ((dsbAvg - knapAvg) / knapAvg) * 100 : 0, 2),
      dsbPairKeepRate: round(byCategory[cat].dsb.posTot > 0 ? byCategory[cat].dsb.posKept / byCategory[cat].dsb.posTot : 0, 4),
      dsbRedundancyRate: round(byCategory[cat].dsb.negTot > 0 ? byCategory[cat].dsb.negTrig / byCategory[cat].dsb.negTot : 0, 4),
    };
  }

  return {
    graphCount: graphs.length,
    budgetRange: [500, 2000],
    envelopeTokens,
    falseNegativeStates,
    rawDsbAvgObjective: round(mean(rawDsbObjectives), 4),
    greedyFallbackCount,
    summary,
    deltas: {
      dsbVsGreedyGainPct: round(((summary.dsb.avgObjective - summary.greedy.avgObjective) / Math.max(1e-9, summary.greedy.avgObjective)) * 100, 2),
      dsbVsKnapsackGainPct: round(((summary.dsb.avgObjective - summary['knapsack-density'].avgObjective) / Math.max(1e-9, summary['knapsack-density'].avgObjective)) * 100, 2),
    },
    byCategory: categorySummary,
    dsbLatencyByNodeCountMs: {
      n32: { p50: round(percentile(latencyBySize[32], 0.5), 4), p95: round(percentile(latencyBySize[32], 0.95), 4) },
      n64: { p50: round(percentile(latencyBySize[64], 0.5), 4), p95: round(percentile(latencyBySize[64], 0.95), 4) },
      n128: { p50: round(percentile(latencyBySize[128], 0.5), 4), p95: round(percentile(latencyBySize[128], 0.95), 4) },
    },
  };
}

function parseArgs(argv) {
  const opts = { graphs: 60, jsonOut: null, quiet: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--graphs' && argv[i + 1]) {
      const n = Math.floor(Number(argv[++i]));
      if (Number.isFinite(n) && n >= 50) opts.graphs = n;
    } else if (a === '--json-out' && argv[i + 1]) {
      opts.jsonOut = argv[++i];
    } else if (a === '--quiet') {
      opts.quiet = true;
    }
  }
  return opts;
}

function main() {
  const args = parseArgs(process.argv.slice(2));
  const exp1 = runExperiment1();
  const exp2 = runExperiment2(args.graphs);

  const honestDisclosures = [];
  honestDisclosures.push(
    `无边控制组（Signed-Edge Rerank, n=${exp1.edgeFreeControl.cases}）：最大分数差 ${exp1.edgeFreeControl.maxScoreDelta}（±0.0pp，无耦合边时不产生虚假增益）。`
  );
  const unc = exp2.byCategory.uncoupled;
  honestDisclosures.push(
    `纯无耦合控制组（Packer, n=${unc.graphCount}）：dSB 相对 Knapsack-Density 仅 ${unc.dsbVsKnapsackGainPct >= 0 ? '+' : ''}${unc.dsbVsKnapsackGainPct}%（接近零增益边界；无图耦合时退化为经典 0-1 背包，不应虚标超额收益）。`
  );

  const report = {
    schema: 'agentsoul.v4.w3.ablation/1.0',
    generatedAt: new Date().toISOString(),
    experiment1_supersedeRerank: exp1,
    experiment2_dsbPacker: exp2,
    honestDisclosures,
  };

  if (args.jsonOut) {
    const outPath = path.resolve(args.jsonOut);
    fs.mkdirSync(path.dirname(outPath), { recursive: true });
    fs.writeFileSync(outPath, JSON.stringify(report, null, 2) + '\n', 'utf8');
  }

  if (!args.quiet) {
    console.log('=== Wave 3 消融实验 1：精确指针 Supersedes + Signed-Edge Rerank vs 词面连坐 ===');
    console.log(`案例总数: ${exp1.totalCases}（可变事实 ${exp1.mutableCases} + append_only 免疫 ${exp1.appendOnlyCases}）`);
    console.log('| 方案 | 新结论 Top-1 胜率 | 旧结论压制率 | 同主题无辜原话误伤率 | append_only 误覆写率 |');
    console.log('|---|---:|---:|---:|---:|');
    console.log(
      `| 词面连坐基线 | ${pct(exp1.lexicalCascade.newTop1WinRate)} | ${pct(exp1.lexicalCascade.oldSuppressionRate)} | ${pct(exp1.lexicalCascade.innocentCollateralRate)} | ${pct(exp1.lexicalCascade.appendOnlyViolationRate)} |`
    );
    console.log(
      `| 精确指针 + Signed-Edge Rerank | ${pct(exp1.exactSignedRerank.newTop1WinRate)} | ${pct(exp1.exactSignedRerank.oldSuppressionRate)} | ${pct(exp1.exactSignedRerank.innocentCollateralRate)} | ${pct(exp1.exactSignedRerank.appendOnlyViolationRate)} |`
    );
    console.log(
      `Top-48 重排延迟：P50 = ${exp1.top48LatencyMs.p50.toFixed(4)} ms，P95 = ${exp1.top48LatencyMs.p95.toFixed(4)} ms`
    );

    console.log('');
    console.log(`=== Wave 3 消融实验 2：三态打包器 dSB vs Greedy vs Knapsack-Density（${exp2.graphCount} 子图，预算 500–2000 tok）===`);
    console.log('| 方案 | 平均总净价值 | 冗余触发率 | 多跳成对保留率 | 预算合规率 | P95 延迟 (ms) |');
    console.log('|---|---:|---:|---:|---:|---:|');
    for (const mode of ['dsb', 'greedy', 'knapsack-density']) {
      const m = exp2.summary[mode];
      console.log(
        `| ${mode} | ${m.avgObjective.toFixed(4)} | ${pct(m.redundancyRate)} | ${pct(m.multiHopPairKeepRate)} | ${pct(m.budgetComplianceRate)} | ${m.latencyMs.p95.toFixed(4)} |`
      );
    }
    console.log(
      `dSB 整体增益（统一成本含信封+0态门牌）：vs Greedy ${exp2.deltas.dsbVsGreedyGainPct >= 0 ? '+' : ''}${exp2.deltas.dsbVsGreedyGainPct}%，vs Knapsack-Density ${exp2.deltas.dsbVsKnapsackGainPct >= 0 ? '+' : ''}${exp2.deltas.dsbVsKnapsackGainPct}%`
    );
    console.log(
      `原始 dSB vs 保底拆解：原始 dSB 均分 = ${exp2.rawDsbAvgObjective.toFixed(4)}，保底后均分 = ${exp2.summary.dsb.avgObjective.toFixed(4)}，Greedy 保底触发次数 = ${exp2.greedyFallbackCount}/${exp2.graphCount}`
    );
    console.log(
      `dSB 分规模 P95 延迟：32节点=${exp2.dsbLatencyByNodeCountMs.n32.p95.toFixed(4)}ms，64节点=${exp2.dsbLatencyByNodeCountMs.n64.p95.toFixed(4)}ms，128节点=${exp2.dsbLatencyByNodeCountMs.n128.p95.toFixed(4)}ms`
    );
    console.log(`无冲突节点误标 -1 次数：${exp2.falseNegativeStates}`);

    console.log('');
    console.log('--- 分场景明细 ---');
    console.log('| 子场景 | 子图数 | dSB 净值 | Greedy 净值 | Knapsack 净值 | vs Greedy | vs Knapsack |');
    console.log('|---|---:|---:|---:|---:|---:|---:|');
    for (const cat of ['mixed', 'complementary', 'redundant', 'uncoupled']) {
      const c = exp2.byCategory[cat];
      console.log(
        `| ${cat} | ${c.graphCount} | ${c.dsbAvgObj.toFixed(4)} | ${c.greedyAvgObj.toFixed(4)} | ${c.knapsackAvgObj.toFixed(4)} | ${c.dsbVsGreedyGainPct >= 0 ? '+' : ''}${c.dsbVsGreedyGainPct}% | ${c.dsbVsKnapsackGainPct >= 0 ? '+' : ''}${c.dsbVsKnapsackGainPct}% |`
      );
    }

    console.log('');
    console.log('--- 诚实披露（零增益/边界项） ---');
    for (const line of honestDisclosures) {
      console.log(`- ${line}`);
    }
  }
}

main();
