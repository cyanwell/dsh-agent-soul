import test from 'node:test';
import assert from 'node:assert/strict';
import { classifyRanks, compareQuery, fuseRanks, runGenesisLab } from '../src/memory/genesis-lab.mjs';
import { buildSymbolIndex } from '../src/memory/genesis-symbols.mjs';
import { getDefaultEchoGenome } from '../src/db/echo-hybrid-search.mjs';

test('RRF can displace a correct first result and break a correct refusal', () => {
  const q = { expectedIds: ['A'] };
  const before = ['A','B'];
  const after = fuseRanks(before, ['B']);
  assert.deepEqual(after, ['B','A']);
  assert.equal(classifyRanks(q, before, after), 'regressed');
  assert.equal(classifyRanks(q, after, before), 'rescued');
  assert.equal(classifyRanks({ shouldAbstain: true }, [], after), 'regressed');
  assert.equal(classifyRanks({}, [], []), 'unscored');
});

test('original query survives expansion failure and dense matches', async () => {
  const index = buildSymbolIndex(['ECHO_VECTOR_STALE']);
  const calls = [];
  const search = async query => {
    calls.push(query);
    if (query === 'ECHO_VECTOR_STALE') throw new Error('unavailable');
    return { results: [{ docId: 'A' }] };
  };
  const query = '查 echo vector stale ';
  const failed = await compareQuery(query, index, search);
  assert.equal(failed.reason, 'expansion_failed');
  assert.deepEqual(failed.after, ['A']);
  const dense = await compareQuery(query.repeat(20), index, search);
  assert.deepEqual(dense.after, ['A']);
  assert.deepEqual(calls, [query, 'ECHO_VECTOR_STALE', query.repeat(20)]);
});

test('manual lab refuses external paths, replay inputs and read-only execution', async () => {
  for (const options of [{ db: {} }, { fixturePath: 'other' }, { replay: true }, { unlockHoldout: true }]) {
    await assert.rejects(runGenesisLab(options), /built-in/);
  }
  const prev = process.env.AGENT_SOUL_READONLY;
  try {
    process.env.AGENT_SOUL_READONLY = '1';
    await assert.rejects(runGenesisLab(), { code: 'READ_ONLY' });
  } finally {
    if (prev === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prev;
  }
});

test('isolated replay keeps held-out sources out and never activates a genome', async () => {
  const original = getDefaultEchoGenome();
  const run = await runGenesisLab();
  assert.equal(run.promoted, false);
  assert.equal(run.sources, 55);
  assert.equal(run.rows.length, 61);
  assert.equal(new Set(run.rows.map(row => row.sourceId)).size, 55);
  assert.ok(run.rows.every(row => row.sourceId !== 'Q-EX-12'));
  assert.equal(run.groups.abstain.regressed, 0);
  assert.ok(run.rows.filter(row => row.group === 'spoken').every(row => row.symbols.length === 1));
  const stable = result => result.rows.map(({ elapsedMs, ...row }) => row);
  assert.deepEqual(stable(await runGenesisLab()), stable(run));
  assert.deepEqual(getDefaultEchoGenome(), original);
});
