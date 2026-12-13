// test/v4-w6-long-horizon-chaos.test.mjs
// Wave 6 (W6.6 / DS10): Automated verification of the 60-100 turn multi-seed
// long-horizon chaos & endurance benchmark, all 8 hard acceptance gates, and determinism.

import assert from 'node:assert/strict';
import test from 'node:test';

import {
  createSeededPrng,
  evaluateHardGates,
  runLongHorizonBenchmark,
  runSingleSeedChaos,
  validateOpenAIProtocolMessages,
} from '../tools/bench-harness-long-horizon.mjs';

test('DS10: seeded PRNG is strictly deterministic across repeated instantiations', () => {
  const a = createSeededPrng(41001);
  const b = createSeededPrng(41001);
  const seqA = Array.from({ length: 16 }, () => a.nextInt(1, 1000));
  const seqB = Array.from({ length: 16 }, () => b.nextInt(1, 1000));
  assert.deepEqual(seqA, seqB);

  const c = createSeededPrng(41002);
  const seqC = Array.from({ length: 16 }, () => c.nextInt(1, 1000));
  assert.notDeepEqual(seqA, seqC);
});

test('DS10: OpenAI protocol validator accepts paired tool calls and rejects orphans/truncations', () => {
  const valid = validateOpenAIProtocolMessages([
    { role: 'system', content: 'sys' },
    { role: 'user', content: 'go' },
    {
      role: 'assistant',
      content: null,
      tool_calls: [
        { id: 'c1', type: 'function', function: { name: 'read_file', arguments: '{}' } },
        { id: 'c2', type: 'function', function: { name: 'read_file', arguments: '{}' } },
      ],
    },
    { role: 'tool', tool_call_id: 'c1', content: 'ok1' },
    { role: 'tool', tool_call_id: 'c2', content: 'ok2' },
    { role: 'assistant', content: 'done' },
  ]);
  assert.equal(valid.ok, true, `expected valid messages, got: ${valid.errors.join('; ')}`);

  const orphan = validateOpenAIProtocolMessages([
    { role: 'user', content: 'hi' },
    { role: 'tool', tool_call_id: 'ghost', content: 'oops' },
  ]);
  assert.equal(orphan.ok, false);

  const truncated = validateOpenAIProtocolMessages([
    { role: 'user', content: 'hi' },
    {
      role: 'assistant',
      content: null,
      tool_calls: [{ id: 'c1', type: 'function', function: { name: 'read_file', arguments: '{}' } }],
    },
    { role: 'user', content: 'next turn without tool result' },
  ]);
  assert.equal(truncated.ok, false);
});

test('DS10: evaluateHardGates fails loudly if any single gate violates threshold', () => {
  const clean = {
    protocol400Errors: 0,
    toolLogLookupIntegrity: 1.0,
    toolLogOverwrites: 0,
    maxRepeatedFailureExecutions: 2,
    lateSettlementCorruptions: 0,
    lateSettlementObserved: 2,
    crashRecoveryRate: 1.0,
    crashInjections: 2,
    crashRecoveries: 2,
    reviewConvergenceRate: 1.0,
    reviewAttempts: 1,
    ownershipUnauthorizedWrites: 0,
    contextBounded: true,
    heapDeltaMB: 12.5,
    tempCleaned: true,
  };
  assert.equal(evaluateHardGates(clean).allGatesPassed, true);

  assert.equal(evaluateHardGates({ ...clean, protocol400Errors: 1 }).allGatesPassed, false);
  assert.equal(evaluateHardGates({ ...clean, toolLogLookupIntegrity: 0.99 }).allGatesPassed, false);
  assert.equal(evaluateHardGates({ ...clean, maxRepeatedFailureExecutions: 3 }).allGatesPassed, false);
  assert.equal(evaluateHardGates({ ...clean, lateSettlementCorruptions: 1 }).allGatesPassed, false);
  assert.equal(evaluateHardGates({ ...clean, crashRecoveryRate: 0.5 }).allGatesPassed, false);
  assert.equal(evaluateHardGates({ ...clean, reviewConvergenceRate: 0.0 }).allGatesPassed, false);
  assert.equal(evaluateHardGates({ ...clean, heapDeltaMB: 151 }).allGatesPassed, false);
  assert.equal(evaluateHardGates({ ...clean, tempCleaned: false }).allGatesPassed, false);
});

let cachedSeed41001 = null;

test('W6.6: 60 turns x 2 seeds chaos benchmark passes all 8 hard acceptance gates', async () => {
  const report = await runLongHorizonBenchmark({
    turns: 60,
    seeds: 2,
    baseSeed: 41001,
    parallelSeeds: true,
  });
  cachedSeed41001 = report.seeds[0];

  const a = report.aggregate;
  assert.equal(report.allGatesPassed, true, `failed gates: ${report.failedGates.join(', ')}`);
  assert.equal(report.passedCount, 8);
  assert.equal(a.totalTurns, 120);
  assert.equal(a.allRunsCompleted, true);

  // Explicit assertions for all 8 DS10 hard gates
  assert.equal(a.protocol400Errors, 0);
  assert.equal(a.toolLogLookupIntegrity, 1.0);
  assert.equal(a.toolLogOverwrites, 0);
  assert.ok(a.maxRepeatedFailureExecutions > 0 && a.maxRepeatedFailureExecutions <= 2);
  assert.equal(a.lateSettlementCorruptions, 0);
  assert.ok(a.lateSettlementObserved >= 4, 'expected fenced late settlements across 2 seeds');
  assert.equal(a.crashRecoveryRate, 1.0);
  assert.ok(a.crashInjections >= 4, 'expected 2 crash windows per seed');
  assert.ok(a.journalTailRepairs >= 4, 'expected truncated journal tail repairs');
  assert.ok(a.corruptCheckpointRollbacks >= 2, 'expected corrupt latest checkpoint rollback');
  assert.equal(a.reviewConvergenceRate, 1.0);
  assert.ok(a.reviewMalformedBlocked >= 2, 'expected malformed review blocking');
  assert.ok(a.ownershipConflictsBlocked >= 8, 'expected ownership guard rejections');
  assert.equal(a.ownershipUnauthorizedWrites, 0);
  assert.equal(a.worktreeCleanVerified, true);
  assert.equal(a.mainDraftIntact, true);
  assert.equal(a.contextBounded, true);
  assert.ok(a.compactionCount >= 4, 'expected multiple real context compactions');
  assert.ok(a.heapDeltaMB < 150, `heapDeltaMB too high: ${a.heapDeltaMB}`);
  assert.equal(a.tempCleaned, true);
  assert.equal(a.transportRetriesRecovered, a.transportRetriesObserved);
  assert.ok(a.transportRetriesObserved >= 8, 'expected real HTTP 429/503 retries across 2 seeds');
});

test('W6.6: identical seed runs produce identical deterministic chaos signatures', async () => {
  const runA = cachedSeed41001 || await runSingleSeedChaos({ seed: 41001, turns: 60 });
  const runB = await runSingleSeedChaos({ seed: 41001, turns: 60 });

  assert.equal(runA.tempCleaned, true);
  assert.equal(runB.tempCleaned, true);
  assert.deepEqual(
    runA.deterministicSignature,
    runB.deterministicSignature,
    'same seed must reproduce exact deterministic execution signature',
  );
});
