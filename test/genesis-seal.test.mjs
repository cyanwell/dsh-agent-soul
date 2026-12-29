import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import {
  createHoldoutSealLedger, evaluateLockedHoldoutOnce, RSI_PARAMETER_SPECS,
  sha256Hex, canonicalJson,
} from '../src/memory/echo-offline-rsi.mjs';

function temp(t) {
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-seal-'));
  t.after(() => fs.rmSync(dataDir, { recursive: true, force: true }));
  return dataDir;
}
const duplicate = { code: 'HOLDOUT_ALREADY_UNSEALED' };

test('read-only mode and an unreadable ledger never fall back to memory', t => {
  const dataDir = temp(t);
  const ledger = createHoldoutSealLedger({ dataDir });
  const file = path.join(dataDir, 'genesis', 'holdout.sqlite');
  assert.equal(ledger.size(), 0);
  const previous = process.env.AGENT_SOUL_READONLY;
  try {
    process.env.AGENT_SOUL_READONLY = '1';
    assert.throws(() => ledger.markUnsealed('one'), { code: 'HOLDOUT_READONLY' });
    assert.equal(fs.existsSync(file), false);
    process.env.AGENT_SOUL_READONLY = '0';
    ledger.markUnsealed('one');
    assert.throws(() => ledger.markUnsealed('one'), duplicate);
    fs.writeFileSync(file, 'damaged database');
    assert.throws(() => ledger.markUnsealed('two'), /not a database/i);
  } finally {
    if (previous === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = previous;
  }
});
const mod = new URL('../src/memory/echo-offline-rsi.mjs', import.meta.url).href;
async function attempt(dataDir, id, source) {
  const script = `
    import {createHoldoutSealLedger} from '${mod}';
    const ledger = createHoldoutSealLedger();
    try {
      ledger.markUnsealed(process.argv[1], {}, [process.argv[2]]);
      console.log('won');
    } catch (e) { console.log(e.code); }`;
  const { stdout } = await promisify(execFile)(process.execPath, ['--input-type=module', '-e', script, id, source],
    { env: { ...process.env, AGENT_SOUL_DATA: dataDir, AGENT_SOUL_READONLY: '0' } });
  return stdout.trim();
}

test('same data directory: one process wins, restart and renamed seals cannot reclaim a source', async t => {
  const dir = temp(t);
  const results = await Promise.all(['a','b','c','d'].map(id => attempt(dir, id, 'shared')));
  assert.deepEqual(results.sort(), Array(3).fill(duplicate.code).concat('won'));
  assert.equal(await attempt(dir, 'new-seed', 'shared'), duplicate.code);
  assert.equal(createHoldoutSealLedger({ dataDir: dir }).size(), 1);
});

test('claimed before evaluation, interruption consumes the seal, mixed overlap rolls back', async t => {
  const dataDir = temp(t);
  const ledger = () => createHoldoutSealLedger({ dataDir });
  const base = Object.fromEntries(Object.entries(RSI_PARAMETER_SPECS).map(([k,v]) => [k,v.default]));
  let calls = 0;
  const evaluate = (id, keys, k) => {
    const candidateParams = { ...base, rrfK: k };
    return evaluateLockedHoldoutOnce({
      holdoutSealId: id, lockedHoldout: keys.map(clusterId => ({ clusterId })),
      baselineParams: base, candidateParams,
      candidateConfigHash: sha256Hex(canonicalJson(candidateParams)),
      valGateResult: { promoted: true }, holdoutLedger: ledger(),
      evaluator() {
        calls++;
        assert.equal(ledger().getRecord(id)?.holdoutSealId, id);
        throw new Error('interrupted');
      },
    });
  };
  await assert.rejects(evaluate('one', ['a','b'], 30), /interrupted/);
  await assert.rejects(evaluate('two', ['b','a'], 40), duplicate);
  await assert.rejects(evaluate('three', ['fresh','a'], 40), duplicate);
  assert.equal(ledger().isUnsealed('three'), false);
  assert.equal(calls, 1);
  await assert.rejects(evaluate('four', ['fresh'], 40), /interrupted/);
  await assert.rejects(evaluate('empty', [], 30), { code: 'INSUFFICIENT_HOLDOUT' });
  assert.equal(ledger().size(), 2);
});
