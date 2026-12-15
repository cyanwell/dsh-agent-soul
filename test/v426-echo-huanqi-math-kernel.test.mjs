import test from 'node:test';
import assert from 'node:assert/strict';
import { performance } from 'node:perf_hooks';
import {
  aggregateBelnapEvidence,
  aggregateTernaryEvidence,
  buildNormalizedLaplacianCSR,
  chebyshevHeatKernelDiffuse,
  coherentInterferenceRerank,
  decodeTernaryBase3,
  encodeTernaryBase3,
  encodeTernaryBitPlanes,
  evaluateTernaryCragGate,
  evolveSimplexWeightsSafe,
  kleeneAnd,
  kleeneNot,
  kleeneOr,
  precomputeChebyshevHeatCoefficients,
  quantizeToBalancedTernary,
  ternaryBatchTopK,
  ternaryBitPlaneDot,
} from '../src/db/echo-math-kernel.mjs';
import {
  packJointContext,
  resolveFoldedFrame,
  selectFramesToFoldToVctx,
  shouldTriggerHuanqi,
} from '../src/vctx/huanqi-math-packer.mjs';

function makeRng(seed) {
  let state = seed >>> 0;
  return () => {
    state ^= state << 13;
    state ^= state >>> 17;
    state ^= state << 5;
    return state >>> 0;
  };
}

function median(values) {
  const ordered = values.slice().sort((a, b) => a - b);
  return ordered[Math.floor(ordered.length / 2)];
}

function scalarDot(left, right) {
  let score = 0;
  for (let index = 0; index < left.length; index += 1) score += left[index] * right[index];
  return score;
}

function applyCsr(csr, vector) {
  const output = new Float64Array(csr.nodeCount);
  for (let row = 0; row < csr.nodeCount; row += 1) {
    for (let offset = csr.rowPtr[row]; offset < csr.rowPtr[row + 1]; offset += 1) {
      output[row] += csr.values[offset] * vector[csr.colIdx[offset]];
    }
  }
  return output;
}

function taylorHeatReference(csr, query, time, order = 72) {
  const output = Float64Array.from(query);
  let term = Float64Array.from(query);
  for (let degree = 1; degree <= order; degree += 1) {
    const laplacianTerm = applyCsr(csr, term);
    const scale = -time / degree;
    for (let index = 0; index < term.length; index += 1) {
      term[index] = laplacianTerm[index] * scale;
      output[index] += term[index];
    }
  }
  return output;
}

test('explicit deadzone quantization clips values and emits disjoint bit planes', () => {
  const packed = quantizeToBalancedTernary(new Float32Array([-3, -0.2, 0, 0.3, 4]), { deadzone: 0.25 });
  assert.deepEqual([...packed.trits], [-1, 0, 0, 1, 1]);
  assert.equal(packed.deadzone, 0.25);
  assert.deepEqual([...packed.posPlane], [0b11000]);
  assert.deepEqual([...packed.negPlane], [0b00001]);
  for (let word = 0; word < packed.posPlane.length; word += 1) {
    assert.equal(packed.posPlane[word] & packed.negPlane[word], 0);
  }
});

test('adaptive deadzone follows vector scale and rejects non-finite inputs', () => {
  const packed = quantizeToBalancedTernary(new Float32Array([-0.2, 0.5, 1]));
  assert.equal(packed.deadzone, 0.25);
  assert.deepEqual([...packed.trits], [0, 1, 1]);
  assert.throws(() => quantizeToBalancedTernary([0, Number.NaN]), /non-finite/);
  assert.throws(() => quantizeToBalancedTernary([1], { deadzone: 1 }), /deadzone/);
});

test('five-trit base-3 encoding round-trips deterministic vectors without loss', () => {
  const random = makeRng(0x426e);
  const trits = new Int8Array(103);
  for (let index = 0; index < trits.length; index += 1) trits[index] = (random() % 3) - 1;
  const encoded = encodeTernaryBase3(trits);
  assert.equal(encoded.bytes.length, Math.ceil(trits.length / 5));
  assert.ok([...encoded.bytes].every((byte) => byte < 243));
  assert.deepEqual(decodeTernaryBase3(encoded), trits);
});

test('base-3 decoder rejects malformed lengths and bytes outside the code space', () => {
  assert.throws(() => decodeTernaryBase3({ length: 6, bytes: new Uint8Array(1) }), /length/);
  assert.throws(() => decodeTernaryBase3({ length: 1, bytes: new Uint8Array([243]) }), /code space/);
  assert.throws(() => encodeTernaryBase3([0, 2]), /invalid trit/);
});

test('bit-plane dot equals scalar trit dot exactly across partial and full words', () => {
  const random = makeRng(0x51a7e);
  for (const length of [1, 31, 32, 33, 2048, 4099]) {
    const left = new Int8Array(length);
    const right = new Int8Array(length);
    for (let index = 0; index < length; index += 1) {
      left[index] = (random() % 3) - 1;
      right[index] = (random() % 3) - 1;
    }
    const a = encodeTernaryBitPlanes(left);
    const b = encodeTernaryBitPlanes(right);
    assert.equal(ternaryBitPlaneDot(a.posPlane, a.negPlane, b.posPlane, b.negPlane), scalarDot(left, right));
    assert.equal(ternaryBitPlaneDot(a, b), scalarDot(left, right));
  }
});

test('bit-plane scoring has a reproducible measured speedup over scalar trit scoring', (context) => {
  const dimensions = 4096;
  const corpusCount = 192;
  const rounds = 7;
  const random = makeRng(0x144f00d);
  const query = new Int8Array(dimensions);
  const corpus = Array.from({ length: corpusCount }, () => new Int8Array(dimensions));
  for (let index = 0; index < dimensions; index += 1) query[index] = (random() % 3) - 1;
  for (const vector of corpus) {
    for (let index = 0; index < dimensions; index += 1) vector[index] = (random() % 3) - 1;
  }
  const queryPlanes = encodeTernaryBitPlanes(query);
  const corpusPlanes = corpus.map(encodeTernaryBitPlanes);
  const runScalar = () => {
    let sum = 0;
    for (let round = 0; round < rounds; round += 1) {
      for (const vector of corpus) sum += scalarDot(query, vector);
    }
    return sum;
  };
  const runPacked = () => {
    let sum = 0;
    for (let round = 0; round < rounds; round += 1) {
      for (const vector of corpusPlanes) {
        sum += ternaryBitPlaneDot(queryPlanes.posPlane, queryPlanes.negPlane, vector.posPlane, vector.negPlane);
      }
    }
    return sum;
  };
  const expectedChecksum = runScalar();
  assert.equal(expectedChecksum, runPacked());
  runScalar();
  runPacked();
  const scalarTimes = [];
  const packedTimes = [];
  for (let repeat = 0; repeat < 7; repeat += 1) {
    const firstPacked = (repeat & 1) === 1;
    for (const packed of [firstPacked, !firstPacked]) {
      const started = performance.now();
      const checksum = packed ? runPacked() : runScalar();
      const elapsed = performance.now() - started;
      assert.equal(checksum, expectedChecksum);
      (packed ? packedTimes : scalarTimes).push(elapsed);
    }
  }
  const scalarMs = median(scalarTimes);
  const packedMs = median(packedTimes);
  const speedup = scalarMs / Math.max(packedMs, 1e-9);
  context.diagnostic(`bit-plane speedup ${speedup.toFixed(2)}x, scalar ${scalarMs.toFixed(3)} ms, packed ${packedMs.toFixed(3)} ms`);
  assert.ok(speedup > 1, `expected a measured bit-plane speedup, observed ${speedup.toFixed(2)}x`);
});

test('fixed-capacity heap Top-K matches stable full-sort ranking exactly', () => {
  const random = makeRng(0x9912);
  const dimension = 259;
  const query = new Int8Array(dimension);
  for (let index = 0; index < dimension; index += 1) query[index] = (random() % 3) - 1;
  const vectors = Array.from({ length: 193 }, () => {
    const value = new Int8Array(dimension);
    for (let index = 0; index < dimension; index += 1) value[index] = (random() % 3) - 1;
    return value;
  });
  const queryPlanes = encodeTernaryBitPlanes(query);
  const corpusPlanes = vectors.map(encodeTernaryBitPlanes);
  for (const k of [0, 1, 17, 193, 250]) {
    const expected = vectors.map((vector, index) => ({ index, score: scalarDot(query, vector) }))
      .sort((a, b) => b.score - a.score || a.index - b.index).slice(0, k);
    assert.deepEqual(ternaryBatchTopK(queryPlanes, corpusPlanes, k), expected);
  }
  assert.throws(() => ternaryBatchTopK(queryPlanes, corpusPlanes, -1), /k must/);
});

test('Kleene operators and Belnap aggregation preserve unknown and contradiction', () => {
  assert.equal(kleeneNot(0), 0);
  assert.equal(kleeneAnd(1, 0), 0);
  assert.equal(kleeneAnd(0, -1), -1);
  assert.equal(kleeneOr(-1, 0), 0);
  assert.equal(kleeneOr(0, 1), 1);
  const empty = aggregateBelnapEvidence([]);
  const conflict = aggregateBelnapEvidence([1, -1]);
  assert.deepEqual(empty, { support: false, refute: false, conflict: false, value: 0 });
  assert.deepEqual(conflict, { support: true, refute: true, conflict: true, value: 0 });
  assert.equal(aggregateTernaryEvidence([1, -1]).conflict, true);
  assert.equal(evaluateTernaryCragGate({ evidence: [-1, -1, -1, 1] }).value, 0);
  assert.equal(evaluateTernaryCragGate({
    evidence: [{ value: -1, verified: true }, { value: -1, verified: true }, { value: -1, verified: true }, 1],
  }).value, -1);
});

test('CRAG accepts calibrated support, returns verified refutation, and abstains honestly', () => {
  assert.equal(evaluateTernaryCragGate({ support: 0.92, refute: 0.03 }).value, 1);
  assert.equal(evaluateTernaryCragGate({ support: 0.05, refute: 0.91, verifiedConflict: true }).value, -1);
  assert.equal(evaluateTernaryCragGate({ support: 0.05, refute: 0.91 }).value, 0);
  assert.equal(evaluateTernaryCragGate({ support: 0.92, refute: 0.42, verifiedConflict: true }).abstain, true);
  assert.equal(evaluateTernaryCragGate({ evidence: [1, -1] }).abstain, true);
});

test('normalized graph uses sparse sorted CSR storage with isolated-node convention', () => {
  const graph = buildNormalizedLaplacianCSR(['alpha', 'beta', 'gamma', 'isolated'], [
    { u: 'alpha', v: 'beta', weight: 2 },
    { u: 'beta', v: 'gamma', weight: 1 },
  ]);
  assert.equal(graph.nodeCount, 4);
  assert.equal(graph.rowPtr.length, 5);
  assert.equal(graph.values.length, graph.colIdx.length);
  assert.equal(graph.values.length, 7);
  assert.equal(graph.degree[3], 0);
  for (let row = 0; row < graph.nodeCount; row += 1) {
    const columns = [...graph.colIdx.slice(graph.rowPtr[row], graph.rowPtr[row + 1])];
    assert.deepEqual(columns, columns.slice().sort((a, b) => a - b));
  }
  assert.equal(Object.hasOwn(graph, 'matrix'), false);
  assert.equal(graph.spectralRadiusBound, 2);
});

test('Chebyshev heat diffusion matches a converged exponential series below 1e-12', (context) => {
  const size = 31;
  const edges = Array.from({ length: size - 1 }, (_, index) => ({ u: index, v: index + 1, weight: 1 }));
  const graph = buildNormalizedLaplacianCSR(size, edges);
  const query = new Float64Array(size);
  query[3] = 1;
  query[23] = -0.35;
  const time = 0.9;
  const order = 22;
  const coefficientPlan = precomputeChebyshevHeatCoefficients(time, order, { samples: 512 });
  const actual = chebyshevHeatKernelDiffuse(graph, query, { t: time, order, coefficients: coefficientPlan });
  const reference = taylorHeatReference(graph, query, time, 72);
  let maxError = 0;
  for (let index = 0; index < size; index += 1) maxError = Math.max(maxError, Math.abs(actual[index] - reference[index]));
  context.diagnostic(`Chebyshev heat max absolute error ${maxError.toExponential(4)}`);
  assert.ok(maxError < 1e-12, `heat-kernel error was ${maxError}`);
  assert.deepEqual(
    chebyshevHeatKernelDiffuse(graph, query, { t: time, order, coefficients: coefficientPlan }),
    actual,
  );
});

test('signed edges require explicit mode and preserve finite diffusion values', () => {
  const graph = buildNormalizedLaplacianCSR(3, [
    { u: 0, v: 1, weight: 1 },
    { u: 1, v: 2, weight: -0.5 },
  ]);
  assert.equal(graph.hasSignedEdges, true);
  assert.throws(() => chebyshevHeatKernelDiffuse(graph, [1, 0, 0], { t: 0.6, order: 18 }), /signedEdges/);
  const diffuse = chebyshevHeatKernelDiffuse(graph, [1, 0, 0], { t: 0.6, order: 18, signedEdges: true });
  assert.ok([...diffuse].every(Number.isFinite));
});

test('coherent reranker reports constructive gains while preserving evidence scores', () => {
  const size = 21;
  const graph = buildNormalizedLaplacianCSR(size,
    Array.from({ length: size - 1 }, (_, index) => ({ u: index, v: index + 1 })));
  const candidates = [{ id: 'center', node: 10, score: 0.4, evidenceScore: 0.75 }];
  const result = coherentInterferenceRerank(candidates, graph, {
    t: 0.9,
    order: 22,
    seeds: [{ node: 8, phase: 0 }, { node: 12, phase: 0 }],
  });
  assert.equal(result.length, 1);
  assert.ok(result[0].constructiveGain > 0);
  assert.equal(result[0].destructivePenalty, 0);
  assert.ok(result[0].score > candidates[0].score);
  assert.equal(result[0].evidenceScore, candidates[0].evidenceScore);
  assert.equal(result[0].spectralRadiusBound, 2);
});

test('opposite-phase verified conflict destructively cancels at the symmetric target', () => {
  const size = 21;
  const graph = buildNormalizedLaplacianCSR(size,
    Array.from({ length: size - 1 }, (_, index) => ({ u: index, v: index + 1 })));
  const result = coherentInterferenceRerank([{ id: 'center', node: 10, score: 1 }], graph, {
    t: 0.9,
    order: 22,
    seeds: [{ node: 8, phase: 0 }, { node: 12, phase: Math.PI, verifiedConflict: true }],
  });
  assert.ok(result[0].destructivePenalty > 0);
  assert.ok(result[0].coherentScore < result[0].incoherentScore * 1e-20);
  assert.ok(result[0].score < 1);
});

test('joint packer locks prefix bytes, respects budget, and suppresses superseded facts', () => {
  const prefix = Buffer.from('{"role":"system","content":"stable 前缀"}', 'utf8');
  const frames = [
    { id: 'current', cost: 3, privateValue: 2, features: ['budget', 'current'], text: 'current evidence' },
    { id: 'duplicate', cost: 3, privateValue: 0.2, features: ['budget'], text: 'duplicate evidence' },
    { id: 'decision', cost: 4, privateValue: 2, features: ['decision'], text: 'decision evidence' },
    { id: 'old-conflict', cost: 1, privateValue: 100, superseded: true, features: ['old'], text: 'superseded evidence' },
  ];
  const result = packJointContext(frames, 7, {
    lockedPrefixBytes: prefix,
    lambdaRed: 0.1,
    conflicts: [{ u: 'current', v: 'old-conflict', weight: 100 }],
  });
  assert.ok(result.usedTokens <= 7);
  assert.deepEqual(result.contextBytes.subarray(0, prefix.length), prefix);
  assert.equal(result.prefixByteStability, 1.0);
  assert.ok(!result.selectedIds.includes('old-conflict'));
  assert.ok(result.suppressedFrames.some((entry) => entry.id === 'old-conflict'));
  assert.ok(result.selectedIds.includes('current'));
});

test('Huanqi trigger uses waterline, diminishing marginal information, and cache cost', () => {
  assert.equal(shouldTriggerHuanqi({ tokenRatio: 0.8, marginalEntropyDensity: 0.04, prefixChurnCost: 0.02 }), true);
  assert.equal(shouldTriggerHuanqi({ tokenRatio: 0.71, marginalEntropyDensity: 0.04, prefixChurnCost: 0.02 }), false);
  assert.equal(shouldTriggerHuanqi({ tokenRatio: 0.9, marginalEntropyDensity: 0.4, prefixChurnCost: 0.02 }), false);
  assert.equal(shouldTriggerHuanqi({ tokenRatio: 0.9, marginalEntropyDensity: 0.04, prefixChurnCost: 0.3 }), false);
});

test('VCTX folding preserves the protected prefix and round-trips original bytes by pointer', () => {
  const sourceText = '原始对话帧：决策与时间范围';
  const frames = [
    { id: 'prefix', tokenCost: 2, text: 'fixed' },
    { id: 'redundant', tokenCost: 10, pointer: 'corpus:session#p=17', originalText: sourceText, features: ['shared'], conditionalMutualInformation: 0 },
    { id: 'anchor', tokenCost: 10, pointer: 'corpus:session#p=18', originalText: 'unique high value anchor', features: ['unique'], conditionalMutualInformation: 8 },
  ];
  const result = selectFramesToFoldToVctx(frames, 13, { preservePrefixCount: 1, pointerTokenCost: 1 });
  assert.equal(result.budgetSatisfied, true);
  assert.deepEqual(result.preservedPrefix, [frames[0]]);
  assert.deepEqual(result.foldedPointers, ['corpus:session#p=17']);
  assert.ok(result.foldedFrames[0].sha256.match(/^[a-f0-9]{64}$/));
  assert.equal(result.reversible, true);
  const restored = resolveFoldedFrame(result.foldedFrames[0], (pointer) => {
    assert.equal(pointer, frames[1].pointer);
    return Buffer.from(sourceText, 'utf8');
  });
  assert.equal(restored.toString('utf8'), sourceText);
});

test('VCTX folding refuses a digest mismatch and never folds protected or locked frames', () => {
  const frames = [
    { id: 'protected', tokenCost: 8, pointer: 'ptr:protected', text: 'fixed', originalText: 'fixed' },
    { id: 'locked', tokenCost: 8, pointer: 'ptr:locked', text: 'locked', originalText: 'locked', locked: true },
  ];
  const result = selectFramesToFoldToVctx(frames, 4, { preservePrefixCount: 1 });
  assert.equal(result.budgetSatisfied, false);
  assert.deepEqual(result.foldedFrames, []);
  assert.deepEqual(result.preservedPrefix, [frames[0]]);
  assert.throws(() => selectFramesToFoldToVctx([
    { tokenCost: 8, pointer: 'ptr:bad', text: 'actual', sha256: '0'.repeat(64) },
  ], 1), /digest mismatch/);
  assert.throws(() => resolveFoldedFrame({ pointer: 'ptr:wrong', sha256: '0'.repeat(64) }, () => 'changed bytes'), /SHA-256/);
});

test('PAC-Bayes evolver rejects train overfit and keeps baseline weights', () => {
  const baseline = [0.9, 0.1];
  const proposal = [0.1, 0.9];
  const result = evolveSimplexWeightsSafe([{ weights: proposal }],
    (weights) => weights[1],
    (weights) => weights[1] > 0.5
      ? { accuracy: 0.35, sampleCount: 1000, falsePositives: 150, negatives: 500 }
      : { accuracy: 0.8, sampleCount: 1000, falsePositives: 0, negatives: 500 },
    { baselineWeights: baseline, delta: 0.05, maxFalsePositiveRate: 0.05 });
  assert.equal(result.accepted, false);
  assert.deepEqual(result.weights, baseline);
  assert.equal(result.evaluations[0].safe, false);
  assert.equal(result.evaluations[0].falsePositiveSafe, false);
});

test('PAC-Bayes evolver rejects out-of-simplex proposals and preserves baseline weights', () => {
  const baseline = [0.9, 0.1];
  const result = evolveSimplexWeightsSafe([{ id: 'invalid', weights: [1.1, -0.1] }],
    (weights) => weights[0],
    () => ({ accuracy: 0.8, sampleCount: 1000, falsePositives: 0, negatives: 500 }),
    { baselineWeights: baseline, delta: 0.05, maxFalsePositiveRate: 0.05 });
  assert.equal(result.accepted, false);
  assert.deepEqual(result.weights, baseline);
  assert.equal(result.rejectedCandidates[0].reason, 'outside_simplex');
  assert.equal(result.evaluations[0].safe, false);
});

test('PAC-Bayes evolver rejects an improved accuracy candidate when its false-positive bound crosses redline', () => {
  const baseline = [0.9, 0.1];
  const proposal = [0.1, 0.9];
  const result = evolveSimplexWeightsSafe([{ weights: proposal }],
    (weights) => weights[1],
    (weights) => weights[1] > 0.5
      ? { accuracy: 0.98, sampleCount: 2000, falsePositives: 40, negatives: 1000 }
      : { accuracy: 0.75, sampleCount: 2000, falsePositives: 0, negatives: 1000 },
    { baselineWeights: baseline, delta: 0.05, maxFalsePositiveRate: 0.02 });
  assert.equal(result.accepted, false);
  assert.deepEqual(result.weights, baseline);
  assert.ok(result.evaluations[0].holdout.accuracyLowerBound > result.baselineHoldout.accuracyLowerBound);
  assert.equal(result.evaluations[0].falsePositiveSafe, false);
});

test('PAC-Bayes evolver accepts a real holdout improvement that clears both hard gates', () => {
  const baseline = [0.9, 0.1];
  const proposal = [0.1, 0.9];
  const result = evolveSimplexWeightsSafe([{ weights: proposal }],
    (weights) => weights[1],
    (weights) => weights[1] > 0.5
      ? { accuracy: 0.96, sampleCount: 2000, falsePositives: 0, negatives: 1200 }
      : { accuracy: 0.7, sampleCount: 2000, falsePositives: 0, negatives: 1200 },
    { baselineWeights: baseline, delta: 0.05, maxFalsePositiveRate: 0.01 });
  assert.equal(result.accepted, true);
  assert.deepEqual(result.weights, proposal);
  assert.ok(result.selectedHoldout.accuracyLowerBound > result.baselineHoldout.accuracyLowerBound);
  assert.ok(result.selectedHoldout.falsePositiveUpperBound <= 0.01);
});
