import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createDefaultDarwinEvaluator } from '../src/memory/darwin-evaluator.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { DEFAULT_ECHO_GENOME as genome } from '../src/db/echo-evolution.mjs';

function tiny(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'genesis-test-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const fixture = JSON.parse(fs.readFileSync(new URL('./fixtures/echo-golden-benchmark.json', import.meta.url)));
  fixture.queries = fixture.queries.slice(0, 2);
  const fixturePath = path.join(dir, 'tiny.json');
  fs.writeFileSync(fixturePath, JSON.stringify(fixture));
  return { dir, fixturePath };
}

test('empty holdout cannot reuse development questions or return an empty score', async t => {
  const { fixturePath } = tiny(t);
  const e = await createDefaultDarwinEvaluator({ fixturePath });
  t.after(() => e.cleanup());
  assert.equal(e.holdoutCount, 0);
  assert.equal((await e.evaluateDev(genome)).perQuery.length, 2);
  await assert.rejects(e.evaluateHoldout(genome), { code: 'INSUFFICIENT_HOLDOUT' });
  await assert.rejects(e.evaluateGenome(genome, { split: 'holdout' }), { code: 'INSUFFICIENT_HOLDOUT' });
});

test('default evolution refuses insufficient evidence and releases the run lock', async t => {
  const { dir, fixturePath } = tiny(t);
  let now = Date.now();
  const mockEmbedder = {
    modelId: 'BAAI/bge-small-zh-v1.5',
    dimension: 128,
    modelSpec: {
      modelId: 'BAAI/bge-small-zh-v1.5',
      revision: 'r1',
      modelSha256: 'a'.repeat(64),
      tokenizerSpec: 'tok-v1',
      preprocessSpec: '{}',
      poolingSpec: 'cls',
      normalize: true,
      dimension: 128,
      maxSeqLength: 512,
    },
    async embedQuery() { return new Float32Array(128).fill(0.088); },
    async embedDocument() { return new Float32Array(128).fill(0.088); },
  };
  const kernel = createEchoMemoryKernel({
    dataDir: dir, metaDbPath: path.join(dir, 'meta.sqlite'),
    embedder: mockEmbedder,
    verifyDarwinApprovalTicket: () => ({ ok: true }),
    darwinScheduler: { nowFn: () => now, startupDelayMs: 60000, evolveOptions: { fixturePath } },
  });
  t.after(() => kernel.close());
  for (const dryRun of [false, true]) {
    const r = await kernel.evolveNow({ fixturePath, dryRun, generations: 1, populationSize: 4 });
    assert.equal(r.code, 'INSUFFICIENT_HOLDOUT');
    assert.equal(r.ok, false);
    assert.equal(r.promoted, false);
    assert.equal(fs.existsSync(path.join(dir, 'echo-genome.json')), false);
  }
  kernel.setAutoWeeklyPolicy({ enabled: true });
  now += 9 * 86400000;
  const auto = await kernel.checkAndRunDueAutoEvolution();
  assert.equal(auto.triggered, false);
  assert.equal(auto.code, 'INSUFFICIENT_HOLDOUT');
  assert.match(kernel.getDarwinSnapshot().policy.lastAutoError, /留出题为空/);
});

test('nonempty holdout stays separate from development for both entry points', async t => {
  const e = await createDefaultDarwinEvaluator({ fixturePath: 'builtin-mini' });
  t.after(() => e.cleanup());
  const ids = x => x.perQuery.map(q => q.id);
  const dev = new Set(ids(await e.evaluateDev(genome)));
  const held = ids(await e.evaluateHoldout(genome));
  assert.ok(held.length > 0);
  assert.equal(held.length, e.holdoutCount);
  assert.ok(held.every(id => !dev.has(id)));
  assert.deepEqual(ids(await e.evaluateGenome(genome, { split: 'holdout' })), held);
});
