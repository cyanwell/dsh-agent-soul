/*
 * Wanwo R002, bounded block contrasts. This is a local diagnostic projection
 * of tools/wanwo/trials.py. No raw question, receipt, answer or label is sent
 * to the model. Any study entered in the UI stays provisional.
 */
const fractions = [0.125, 0.25, 0.5, 0.75, 0.95];
const cutoff = 20;
const stages = [
  [['S', 0.03], ['h', -0.05]],
  [['D_F', 0], ['D_T', 0]],
  [['I', 0.02], ['A', 0]],
  [['J', 0.02], ['J_plus', 0], ['A_K', 0]],
];
const disqualifiers = new Set([
  'leakage', 'invalid_judge', 'changed_denominator', 'unauthorized_intervention',
  'mutable_test_suite', 'cross_arm_state', 'broken_blinding', 'same_family_self_judge', 'scorer_drift',
]);
const columns = new Set(stages.flat().map(([key]) => key));
const blockKeys = new Set(['cluster', 'infra_missing', ...columns]);
function requireSample(valid) {
  if (!valid) throw new RangeError('INVALID_BLOCK_STUDY');
}
function assertRecord(value) {
  requireSample(value && typeof value === 'object' && !Array.isArray(value));
}

// H0: E[X | history] <= margin, X in [-1, 1]. Each bet uses the same
// independent source blocks. Compare the mixture, never the best single bet.
export function contrast(values, margin) {
  requireSample(Array.isArray(values) && values.length > 0 && values.length <= 4096);
  requireSample(Number.isFinite(margin) && -1 < margin && margin < 1);
  let sum = 0;
  for (const value of values) {
    requireSample(Number.isFinite(value) && Math.abs(value) <= 1);
    sum += value;
  }
  const logs = fractions.map(fraction => {
    let log = 0;
    for (const value of values) log += Math.log1p(fraction * (value - margin) / (1 + margin));
    return log;
  });
  const peak = Math.max(...logs);
  const logE = peak + Math.log(logs.reduce((n, x) => n + Math.exp(x - peak), 0)) - Math.log(logs.length);
  return {n:values.length, mean:sum/values.length, margin, logE,
    e:Math.exp(Math.min(700, logE)), passed:logE >= Math.log(cutoff)};
}

export function pairedRetentionLoss(pairs) {
  requireSample(Array.isArray(pairs) && pairs.length > 0 && pairs.length <= 4096);
  let lost = 0;
  for (const pair of pairs) {
    requireSample(Array.isArray(pair) && pair.length === 2 &&
      [0,1].includes(pair[0]) && [0,1].includes(pair[1]));
    if (pair[0] === 1 && pair[1] === 0) lost++;
  }
  return lost / pairs.length;
}

export function evaluateTrialBlocks({blocks, integrity = {}} = {}) {
  requireSample(Array.isArray(blocks) && blocks.length > 0 && blocks.length <= 4096);
  assertRecord(integrity);
  for (const [key, value] of Object.entries(integrity)) {
    requireSample(disqualifiers.has(key) && typeof value === 'boolean');
  }
  const invalid = [...disqualifiers].filter(key => integrity[key] === true);
  const seen = new Set();
  let missing = 0;
  for (const block of blocks) {
    assertRecord(block);
    requireSample(typeof block.cluster === 'string' && block.cluster.length <= 72);
    const id = block.cluster.normalize('NFKC').trim().toLowerCase();
    requireSample(id && !seen.has(id) && !/[\u0000-\u001f\u007f]/.test(id));
    seen.add(id);
    requireSample(Object.keys(block).every(key => blockKeys.has(key)));
    requireSample(block.infra_missing === undefined || typeof block.infra_missing === 'boolean');
    if (block.infra_missing) {
      requireSample(![...columns].some(key => Object.hasOwn(block, key)));
      missing++;
      continue;
    }
    requireSample(Object.hasOwn(block, 'S') && Object.hasOwn(block, 'h'));
    for (const key of columns) if (Object.hasOwn(block, key)) {
      const value = block[key];
      requireSample(Number.isFinite(value) && value >= (key === 'h' ? 0 : -1) && value <= 1);
    }
  }
  const result = {
    schema:'agentsoul.wanwo-blocks/1', count:seen.size, missing, invalid, gates:[],
    status:invalid.length ? 'invalid' : 'provisional', highestPassedGate:'NONE',
    applied:false, grantsPermission:false, autoPublish:false,
  };
  if (invalid.length) return result;
  // Infrastructure failures remain in the denominator with the least
  // favorable contrast. Missing later panels cannot be inferred from G1.
  let open = true;
  for (let i = 0; i < stages.length; i++) {
    const id = 'G' + (i + 1);
    const metrics = {};
    const complete = stages[i].every(([key]) =>
      blocks.every(block => block.infra_missing || Object.hasOwn(block, key)));
    const state = !open ? 'blocked' : !complete ? 'missing' : 'measured';
    if (state === 'measured') {
      for (const [key, margin] of stages[i]) {
        const values = blocks.map(b => b.infra_missing ? -1 : (key === 'h' ? -b[key] : b[key]));
        metrics[key] = contrast(values, margin);
      }
    }
    const passed = state === 'measured' && Object.values(metrics).every(test => test.passed);
    result.gates.push({id, state, passed, metrics});
    if (passed) result.highestPassedGate = id;
    open = passed;
  }
  return result;
}
