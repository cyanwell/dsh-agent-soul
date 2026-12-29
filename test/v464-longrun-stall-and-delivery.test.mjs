// test/v464-longrun-stall-and-delivery.test.mjs
// Deterministic CI-safe tests for AgentSoul 4.6.4 stability follow-up items #2 and #5.

import test from 'node:test';
import assert from 'node:assert/strict';

import {
  createStallMonitor,
  runStallStressVerification,
  runDeliveryVerification,
} from '../tools/verify-v464-stall-and-delivery.mjs';

test('v464 #2: concurrent index sync, worker reads, compaction, streaming, and receipts preserve integrity', async () => {
  const report = await runStallStressVerification({
    rounds: 6,
    stallThresholdMs: 100,
  });

  assert.equal(report.ok, true, JSON.stringify(report.integrity));
  assert.equal(report.integrity.forcedExits, 0);
  assert.equal(report.integrity.duplicateDeliveries, 0);
  assert.equal(report.integrity.jsonlCorruptLines, 0);
  assert.equal(report.integrity.prefixIntact, true);
  assert.equal(report.integrity.protectedConstraintPreserved, true);
  assert.equal(report.integrity.draftsMatch, true);
  assert.equal(report.integrity.deliveredReceipts, 6);
  assert.equal(report.integrity.syncInsertedTotal, 6);
  assert.ok(report.integrity.workerReadTotal >= 1);
  assert.ok(report.integrity.workerAuditCount >= 1);
  assert.equal(report.integrity.delivererView.delivered, 6);
  assert.equal(report.integrity.delivererView.alreadyDone, 6);
  assert.equal(report.integrity.delivererView.pendingChains, 0);

  // Event-loop and IO telemetry populated
  assert.ok(Number.isFinite(report.eventLoop.histogram.p50Ms));
  assert.ok(Number.isFinite(report.eventLoop.histogram.p95Ms));
  assert.ok(Number.isFinite(report.eventLoop.histogram.maxMs));
  assert.ok(report.io.writeOps > 0 && report.io.readOps > 0);
  assert.ok(report.queues.peakSyncQueue >= 1);
  assert.ok(report.queues.peakReadQueue >= 1);
});

test('v464 #2: stall monitor captures JS stack trace and snapshot when event-loop lag exceeds 100ms', async () => {
  const monitor = createStallMonitor({
    thresholdMs: 100,
    probeIntervalMs: 20,
    getSnapshot: () => ({ phase: 'synthetic-stall-probe' }),
  });

  await new Promise((resolve) => setTimeout(resolve, 35));
  const end = performance.now() + 135;
  while (performance.now() < end) {
    // Intentional synchronous spin to exercise lag > 100ms stack capture
  }
  await new Promise((resolve) => setTimeout(resolve, 45));

  const summary = monitor.stop();
  assert.ok(summary.lagOverThresholdCount >= 1, `expected lagOverThresholdCount >= 1, got ${summary.lagOverThresholdCount}`);
  assert.ok(summary.stackCaptures.length >= 1);
  assert.ok(summary.stackCaptures[0].lagMs > 100);
  assert.ok(summary.stackCaptures[0].stack.includes('event-loop-lag>100ms'));
  assert.equal(summary.stackCaptures[0].snapshot.phase, 'synthetic-stall-probe');
  assert.ok(summary.maxLagRecoveryMs >= 0);
});

test('v464 #5: isolated loopback authorized receiver covers disconnect, idempotency, delayed ACK, reconnect, and mid-flight cancel', async () => {
  const report = await runDeliveryVerification();

  assert.equal(report.loopbackOnly, true);
  assert.equal(report.scenarios.postToolDisconnect.ok, true, JSON.stringify(report.scenarios.postToolDisconnect));
  assert.equal(report.scenarios.duplicateAckIdempotency.ok, true, JSON.stringify(report.scenarios.duplicateAckIdempotency));
  assert.equal(report.scenarios.duplicateAckIdempotency.concurrentInflightDeduped, true);
  assert.equal(report.scenarios.duplicateAckIdempotency.concurrentReceiverHits, 1);
  assert.equal(report.scenarios.delayedAck.ok, true, JSON.stringify(report.scenarios.delayedAck));
  assert.equal(report.scenarios.reconnectRecovery.ok, true, JSON.stringify(report.scenarios.reconnectRecovery));
  assert.equal(report.scenarios.midFlightCancel.ok, true, JSON.stringify(report.scenarios.midFlightCancel));
  assert.equal(report.scenarios.midFlightCancel.hasExplicitPendingOrUnconfirmedInTurn, true);
  assert.equal(report.scenarios.midFlightCancel.preToolCancelUnchanged, true);
  assert.equal(report.findings.length, 0, JSON.stringify(report.findings));
  assert.equal(report.ok, true, JSON.stringify(report.scenarios));
});
