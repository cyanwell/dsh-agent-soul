#!/usr/bin/env node
// Zero-dependency, in-memory numerical illustrations for the four research notes.
// These are synthetic demonstrations of stated assumptions, not production tests.

function line(title) {
  console.log(`\n${title}`);
}

function fmt(value, digits = 4) {
  return Number(value).toFixed(digits);
}

function experimentA() {
  line('A. Asymmetric containment under long-document expansion');
  console.log('source\ttarget\tcosine\tJaccard\tI(A->B)\tI(B->A)');
  for (const targetSize of [10, 50, 100, 500, 1000]) {
    const overlap = 10;
    const cosine = overlap / Math.sqrt(overlap * targetSize);
    const jaccard = overlap / targetSize;
    const forward = overlap / overlap;
    const reverse = overlap / targetSize;
    console.log(`10\t${targetSize}\t${fmt(cosine)}\t${fmt(jaccard)}\t${fmt(forward)}\t${fmt(reverse)}`);
  }
  console.log('Interpretation: exact source containment stays 100% forward while symmetric overlap and reverse coverage shrink.');
}

function experimentB() {
  line('B. Recursive compaction decay versus anchored high-weight recovery');
  const anchoredMass = 0.4;
  const residualPerHop = 0.9;
  const tokenRatioPerHop = 0.7;
  console.log('hop\tnaive_retention\tanchored_retention\tnaive_density_x\tanchored_density_x\ttoken_ratio');
  for (let k = 1; k <= 8; k += 1) {
    const naive = residualPerHop ** k;
    const anchored = anchoredMass + (1 - anchoredMass) * naive;
    const tokenRatio = tokenRatioPerHop ** k;
    console.log(`${k}\t${fmt(naive)}\t${fmt(anchored)}\t${fmt(naive / tokenRatio)}\t${fmt(anchored / tokenRatio)}\t${fmt(tokenRatio)}`);
  }
  console.log(`Assumptions: each hop retains ${fmt(residualPerHop)} of unanchored original mass; ${fmt(anchoredMass)} is pinned and fully resolvable; tokens shrink by ${fmt(tokenRatioPerHop)} per hop.`);
  console.log('Interpretation: the constant floor is conditional on live exact anchors; density ratios can grow mechanically as tokens shrink and are not quality scores by themselves.');
}

function makeCoverageItems() {
  const weights = [5, 4, 4, 3, 3, 2];
  return [
    { id: 'D1', cost: 4, score: 15, atoms: [0, 1], chain: [], members: ['D1'] },
    { id: 'D2', cost: 4, score: 14, atoms: [0, 1], chain: [], members: ['D2'] },
    { id: 'D3(old)', cost: 3, score: 10, atoms: [2, 3], chain: [], members: ['D3(old)'] },
    { id: 'D4', cost: 3, score: 9, atoms: [4], chain: [], members: ['D4'] },
    { id: 'D5(new)', cost: 2, score: 5, atoms: [5], chain: [], members: ['D5(new)'] },
  ].map(item => ({ ...item, weights }));
}

function coverage(items, chosen) {
  const best = new Map();
  for (const item of chosen) {
    for (const atom of item.atoms) best.set(atom, 1);
  }
  let mass = 0;
  for (const atom of best.keys()) mass += items[0].weights[atom];
  return mass / items[0].weights.reduce((a, b) => a + b, 0);
}

function chainRecall(chosen) {
  const members = new Set(chosen.flatMap(item => item.members ?? [item.id]));
  return members.has('D3(old)') && members.has('D5(new)') ? 1 : 0;
}

function experimentC() {
  line('C. Greedy coverage packing versus score Top-K under a fixed token budget');
  const items = makeCoverageItems();
  const budget = 9;
  const topK = [];
  let topCost = 0;
  for (const item of [...items].sort((a, b) => b.score - a.score)) {
    if (topCost + item.cost <= budget) {
      topK.push(item);
      topCost += item.cost;
    }
  }

  // The linked old/new evidence is an indivisible choice in the constrained
  // packer. Plain Top-K still sees the individual passages and can split them.
  const greedyItems = [
    ...items.filter(item => item.id !== 'D3(old)' && item.id !== 'D5(new)'),
    {
      id: 'D3+D5 contradiction bundle',
      cost: 5,
      score: 15,
      atoms: [2, 3, 5],
      chain: ['v1->v2'],
      members: ['D3(old)', 'D5(new)'],
      weights: items[0].weights,
    },
  ];
  const greedy = [];
  let greedyCost = 0;
  const remaining = new Set(greedyItems);
  while (true) {
    let best = null;
    let bestRatio = -1;
    const currentAtoms = new Set(greedy.flatMap(item => item.atoms));
    for (const item of remaining) {
      if (greedyCost + item.cost > budget) continue;
      const marginal = item.atoms
        .filter(atom => !currentAtoms.has(atom))
        .reduce((sum, atom) => sum + items[0].weights[atom], 0);
      const ratio = marginal / item.cost;
      if (ratio > bestRatio) {
        best = item;
        bestRatio = ratio;
      }
    }
    if (!best || bestRatio <= 0) break;
    greedy.push(best);
    greedyCost += best.cost;
    remaining.delete(best);
  }

  console.log('method\tselected\ttokens\teffective_coverage\tcontradiction_chain_retention');
  console.log(`Top-K\t${topK.map(x => x.id).join(' + ')}\t${topCost}\t${fmt(coverage(items, topK))}\t${fmt(chainRecall(topK))}`);
  console.log(`submodular-greedy\t${greedy.map(x => x.id).join(' + ')}\t${greedyCost}\t${fmt(coverage(items, greedy))}\t${fmt(chainRecall(greedy))}`);
  console.log('The linked old+new evidence is an atomic action for the constrained packer. Chain retention is reported separately. This ratio-greedy toy does not claim the knapsack 1-1/e guarantee.');
}

function runSession({ kind, adaptive, capacity = 1000, blockTokens = 60, blocks = 24 }) {
  const isCode = kind === 'high-density code';
  const massPerBlock = isCode ? 22 : 5;
  const retention = isCode ? 0.94 : 0.82;
  const compressionRatio = isCode ? 0.55 : 0.40;
  const threshold = adaptive ? (isCode ? 0.84 : 0.60) : 0.72;
  let tokens = 0;
  let effectiveMass = 0;
  let cacheablePrefixTokens = 0;
  let cacheEvents = 0;
  let compressions = 0;
  for (let i = 0; i < blocks; i += 1) {
    tokens += blockTokens;
    effectiveMass += massPerBlock;
    if (tokens > threshold * capacity) {
      const prefix = Math.min(tokens, Math.floor(capacity * 0.25));
      const suffixTokens = Math.max(0, tokens - prefix);
      const suffixFraction = tokens > 0 ? suffixTokens / tokens : 0;
      cacheablePrefixTokens += prefix;
      cacheEvents += 1;
      effectiveMass *= 1 - suffixFraction * (1 - retention);
      tokens = prefix + suffixTokens * compressionRatio;
      compressions += 1;
    }
  }
  return { tokens, effectiveMass, cacheablePrefixTokens, cacheEvents, compressions, threshold };
}

function experimentD() {
  line('D. Fixed versus density-aware Huanqi waterline');
  console.log('session\tpolicy\tthreshold\teffective_mass\tfinal_tokens\tprefix_cache_hit_tokens\tcompactions');
  for (const kind of ['high-density code', 'low-density chat']) {
    for (const adaptive of [false, true]) {
      const result = runSession({ kind, adaptive });
      const policy = adaptive ? 'density-aware' : 'fixed';
      console.log(`${kind}\t${policy}\t${fmt(result.threshold, 2)}\t${fmt(result.effectiveMass, 2)}\t${fmt(result.tokens, 2)}\t${result.cacheablePrefixTokens}\t${result.compressions}`);
    }
  }
  console.log('Cache metric: unchanged 25%-capacity prefix tokens reused at each compaction event. This is a toy event model, not a measured provider cache hit rate.');
  console.log('Interpretation: the adaptive policy protects dense code and compacts low-value chat earlier under the stated synthetic retention and compression assumptions.');
}

console.log('ECHO × Huanqi mathematical simulation (synthetic, deterministic, zero external dependencies)');
experimentA();
experimentB();
experimentC();
experimentD();
