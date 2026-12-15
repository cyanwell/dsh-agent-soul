import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { performance } from 'node:perf_hooks';

import { openMetaStore } from '../src/db/index.mjs';
import { supersedeLedgerEntry } from '../src/db/ledger-service.mjs';
import { createEchoVectorTopK } from '../src/db/echo-vector-cache.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';

const compareVectorCandidates = (a, b) => b.score - a.score
  || a.echoSourceId.localeCompare(b.echoSourceId)
  || a.ptr.localeCompare(b.ptr);

function heapTopK(values, limit) {
  const heap = createEchoVectorTopK(limit, compareVectorCandidates);
  for (const value of values) heap.push(value);
  return heap.toArray();
}

function median(values) {
  const ordered = values.slice().sort((a, b) => a - b);
  return ordered[Math.floor(ordered.length / 2)];
}

test('ECHO fixed-capacity Top-K matches stable full sorting and speeds up large candidate scans', (t) => {
  const count = 120_000;
  const limit = 32;
  const values = Array.from({ length: count }, (_, index) => ({
    echoSourceId: `source-${index % 13}`,
    ptr: `ptr-${(index * 17) % 45_000}`,
    score: ((index * 7_919) % 2_003) / 2_003,
    ordinal: index,
  }));
  const expected = values.slice().sort(compareVectorCandidates).slice(0, limit);
  const actual = heapTopK(values, limit);
  assert.deepEqual(actual, expected);
  assert.deepEqual(heapTopK(values, limit), expected, 'repeated scans must keep the same stable tie order');

  const small = values.slice(0, 12_000);
  heapTopK(small, limit);
  small.slice().sort(compareVectorCandidates).slice(0, limit);
  const heapTimes = [];
  const sortTimes = [];
  for (let run = 0; run < 3; run += 1) {
    let startedAt = performance.now();
    heapTopK(values, limit);
    heapTimes.push(performance.now() - startedAt);
    startedAt = performance.now();
    values.slice().sort(compareVectorCandidates).slice(0, limit);
    sortTimes.push(performance.now() - startedAt);
  }
  const heapMedianMs = median(heapTimes);
  const sortMedianMs = median(sortTimes);
  t.diagnostic(`120k candidates, K=${limit}: heap ${heapMedianMs.toFixed(2)}ms, sort ${sortMedianMs.toFixed(2)}ms, ${(sortMedianMs / heapMedianMs).toFixed(2)}x`);
  assert.ok(heapMedianMs < sortMedianMs * 0.75,
    `expected a clear Top-K speedup, heap=${heapMedianMs.toFixed(2)}ms sort=${sortMedianMs.toFixed(2)}ms`);
});

function buildSupersedeFixture() {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v426-math-'));
  const store = openMetaStore({ path: path.join(directory, 'meta.sqlite'), mode: 'readwrite' });
  store.migrate();
  const sessionId = '00000000-0000-4000-8000-000000000426';
  const oldFact = store.appendLedger({
    type: 'fact',
    text: '服务默认监听端口为 7000。',
    t: '2025-01-01T10:00:00.000Z',
    byUser: false,
  }, { sessionId });
  const currentFact = store.appendLedger({
    type: 'fact',
    text: '服务默认监听端口现已调整为 7310。',
    t: '2026-12-10T09:00:00.000Z',
    ref: `墨:${oldFact.rowId}`,
    byUser: false,
  }, { sessionId });
  supersedeLedgerEntry(store.db, {
    oldMoId: oldFact.rowId,
    newMoId: currentFact.rowId,
    reason: '端口配置已更新',
    validUntil: '2026-12-10T09:00:00.000Z',
  });
  return { directory, store, oldRowId: oldFact.rowId, currentRowId: currentFact.rowId };
}

test('hybrid search emits math provenance without changing CRAG, evidence scores, or old-fact priority', async (t) => {
  const fixture = buildSupersedeFixture();
  t.after(() => {
    fixture.store.close();
    fs.rmSync(fixture.directory, { recursive: true, force: true });
  });

  const query = '服务默认监听端口 7000 7310';
  const baseOptions = { enableVector: false, enableSignedRerank: true, limit: 10 };
  const baseline = await echoHybridSearch(fixture.store.db, query, {
    ...baseOptions,
    enableMathKernelRerank: false,
  });
  const light = await echoHybridSearch(fixture.store.db, query, baseOptions);
  const enabled = await echoHybridSearch(fixture.store.db, query, {
    ...baseOptions,
    enableMathKernelRerank: true,
    mathKernelTopN: 10,
    mathKernelRankAll: true,
  });

  assert.equal(light.mathKernelProvenance.enabled, true);
  assert.equal(light.mathKernelProvenance.applied, true);
  assert.equal(light.mathKernelProvenance.orderingMode, 'diagnostics_only');
  assert.deepEqual(light.results.map((item) => item.rowId), baseline.results.map((item) => item.rowId));
  assert.equal(enabled.ok, true);
  assert.equal(enabled.mathKernelProvenance.enabled, true);
  assert.equal(enabled.mathKernelProvenance.applied, true);
  assert.equal(enabled.mathKernelProvenance.orderingMode, 'full_shortlist');
  assert.ok(enabled.mathKernelProvenance.edgeCount > 0);
  assert.deepEqual(enabled.crag, baseline.crag, 'post-CRAG math ranking must not alter the CRAG decision');
  assert.equal(enabled.verdict, baseline.verdict);
  assert.equal(enabled.abstained, baseline.abstained);

  const active = enabled.results.find((item) => item.rowId === fixture.currentRowId);
  const historical = enabled.results.find((item) => item.rowId === fixture.oldRowId);
  assert.ok(active && historical, 'both current and historical facts should remain auditable');
  assert.ok(enabled.results.indexOf(active) < enabled.results.indexOf(historical));
  assert.equal(active.superseded, false);
  assert.equal(historical.superseded, true);
  assert.ok(active.mathKernelProvenance);
  assert.ok(Number.isFinite(active.mathKernelProvenance.constructiveGain));
  assert.ok(Number.isFinite(active.mathKernelProvenance.destructivePenalty));
  assert.ok(Number.isFinite(historical.mathKernelProvenance.destructivePenalty));

  const baselineByRowId = new Map(baseline.results.map((item) => [item.rowId, item]));
  for (const item of enabled.results) {
    const original = baselineByRowId.get(item.rowId);
    if (!original) continue;
    assert.equal(item.score, original.score);
    assert.equal(item.evidenceScore, original.evidenceScore);
  }
});
