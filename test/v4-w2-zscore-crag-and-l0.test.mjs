import test from 'node:test';
import assert from 'node:assert/strict';
import { evaluateCragGate } from '../src/db/echo-hybrid-search.mjs';
import { createReflexArcEngine } from '../src/db/echo-reflex.mjs';
import { buildBenchmarkEnv, createDeterministicEmbedder } from '../tools/echo-golden-benchmark.mjs';

const geometry = { mode: 'softwhite', noiseMean: 0.01, noiseStd: 0.05 };
function gate(query, overrides, g = geometry) {
  return evaluateCragGate({ query, geometry: g, candidates: [{
    score: 0.016, channels: ['vector'], text: '常驻约定，端口 8731', vectorScore: 0.94, ...overrides,
  }] });
}

test('Lock 1 requires real domain coverage or Cross-Encoder probability', () => {
  const query = 'AtlasShard Magnetosphere Cryostat port 8731';
  const card = { text: 'AtlasShard 常驻约定，端口 8731', kind: 'mo_ledger',
    overlap: { lexicalCoverage: 1, exactSymbolCoverage: 1 }, rerankScore: 0.99 };
  for (const mode of [geometry, { mode: 'raw' }]) {
    const r = gate(query, card, mode);
    assert.equal(r.verdict, 'abstain');
    assert.equal(r.locks.oovLock, true);
    assert.equal(r.signals.top3DomainMissing, 2);
    assert.equal(gate(query, { ...card, reranked: true, rerankProb: 0.849 }, mode).locks.oovLock, true);
    assert.equal(gate(query, { ...card, reranked: true, rerankProb: 0.85 }, mode).verdict, 'high');
  }
  assert.equal(gate('Magnetosphere Cryostat 8731', {}).locks.oovLock, true);
});

test('Lock 2 uses main-channel Z and a separate reranker floor', () => {
  const low = gate('配置', { vectorScore: 0.11 });
  assert.equal(low.verdict, 'abstain');
  assert.deepEqual(low.locks, { oovLock: false, geometryZLock: true, rerankLock: false, topZScore: 2, geometryMode: 'softwhite' });
  assert.equal(gate('配置', { zScore: 2.6 }).verdict, 'ambiguous');
  assert.equal(gate('配置', { zScore: 4.49 }).verdict, 'ambiguous');
  assert.equal(gate('配置', { zScore: 4.5 }).verdict, 'high');
  const weak = gate('配置', { reranked: true, rerankProb: 0.09 });
  assert.equal(weak.locks.rerankLock, true);
  assert.equal(weak.verdict, 'abstain');
  assert.equal(gate('配置', { reranked: true, rerankScore: 0.09 }).locks.rerankLock, true);
  assert.equal(gate('配置', { reranked: true, rerankProb: 0.10 }).locks.rerankLock, false);
  assert.equal(gate('配置', { vectorScore: 0.11 }, { mode: 'raw' }).locks.geometryZLock, false);
  const mixed = evaluateCragGate({ query: '配置', geometry, candidates: [
    { score: 0.01, channels: ['fts'] }, { score: 0.009, channels: ['vector'], zScore: 3 },
    { score: 0.008, channels: ['hopfield'], zScore: 99 },
  ] });
  assert.equal(mixed.locks.topZScore, 3);
  assert.equal(mixed.locks.geometryZLock, false);
});

test('boost_only admits better semantic evidence, preserves warnings and honors explicit bypass', async t => {
  const date = '2026-11-01T00:00:00Z';
  const env = await buildBenchmarkEnv({ corpus: {
    words: [{ id: 'w', sessionId: 'unit', seq: 2, t: date, text: 'CachePivot 恢复快照步骤' }],
    moLedger: [{ id: 'old', t: date, text: 'CachePivot 历史配置' }, { id: 'new', t: date, text: '现行配置' }],
    supersedes: [{ id: 'replacement', olderId: 'old', newerId: 'new', reason: '升级' }],
  } }, createDeterministicEmbedder());
  const text = '禁止修改 CachePivot';
  const engine = createReflexArcEngine({ db: env.db, extraRules: [{ id: 'rule', text, hardConstraint: true }] });
  t.after(() => { engine.dispose(); env.cleanup(); });
  const query = 'CachePivot 如何恢复快照';
  let calls = 0;
  const options = { echoSourceId: 'echo-golden-bench-src', vectorSearchFn: () => {
    calls++;
    return [{ wordOrd: 0, ptr: 'log:unit#seq=2', text: 'CachePivot 恢复快照步骤', score: 0.96 }];
  } };
  const deterministic = await engine.evokeMemory(query, options);
  assert.equal(deterministic.levelUsed, 'L1');
  assert.equal(deterministic.items[0].ptr, 'log:unit#seq=2');
  assert.equal(calls, 0, 'Complete typed evidence can skip the vector search');
  const result = await engine.evokeMemory(query, {...options,evidenceRoute:'hybrid'});
  assert.ok(result.l0Hits.some(h => h.score > 0.72));
  assert.equal(result.levelUsed, 'L1');
  assert.equal(result.trace.l0Bypassed, false);
  assert.equal(result.l0BoostApplied, true);
  assert.equal(result.items[0].ptr, 'log:unit#seq=2');
  assert.ok(result.items.some(h => h.ptr === 'rule' && h.l0Boost > 0));
  assert.ok(result.supersededWarning?.triggered);
  assert.deepEqual(result.l1.supersededWarning, result.supersededWarning);
  assert.equal(result.supersededWarning.items[0].newText, '现行配置');
  assert.equal((await engine.evokeMemory(query, { ...options, l0Mode: 'bypass' })).l0Bypassed, true);
  assert.equal((await engine.evokeMemory(text, options)).l0Bypassed, true);
  const times = [];
  for (let i = 0; i < 100; i++) {
    const only = await engine.evokeMemory(query, { ...options, mode: 'reflex-only' });
    assert.equal(only.levelUsed, 'L0');
    assert.equal(only.l1, null);
    assert.equal(only.l0BoostApplied, false);
    times.push(only.trace.totalMs);
  }
  assert.equal(calls, 1);
  assert.ok(times.sort((a, b) => a - b)[49] < 1);
});
