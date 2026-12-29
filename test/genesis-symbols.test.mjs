import test from 'node:test';
import assert from 'node:assert/strict';
import { buildSymbolIndex } from '../src/memory/genesis-symbols.mjs';

test('spoken forms resolve to exact symbols in this dictionary only', () => {
  const entries = ['ECHO_VECTOR_STALE', 'computeEffectiveContextBudget', '--remap-path-prefix'];
  const { match } = buildSymbolIndex([...entries, entries[0]]);
  const q = '查 Echo vector stale、compute effective context budget 和 remap path prefix 参数';
  assert.deepEqual(match(q), { symbols: entries, reason: null });
  assert.deepEqual(match('Check echo vector stale.').symbols, [entries[0]]);
  assert.deepEqual(match('echo. vector stale').symbols, []);
  assert.deepEqual(buildSymbolIndex([]).match(q).symbols, []);
  for (const s of ['ECHO_VECTOR_STALE', 'xecho vector stale', 'echo，vector stale', 'echo vector stale2']) {
    assert.deepEqual(match(s).symbols, []);
  }
});

test('a collision, generic phrase or limit cancels the entire expansion', () => {
  const { match } = buildSymbolIndex(['ABC_DEF', 'AbcDef', 'ECHO_VECTOR_STALE',
    'checkStatus', 'USER_ID', 'run-time']);
  const prefix = 'echo vector stale ';
  assert.deepEqual(match(prefix + 'abc def'), { symbols: [], reason: 'ambiguous' });
  for (const phrase of ['check status', 'user id', 'run time']) {
    assert.deepEqual(match(prefix + phrase), { symbols: [], reason: 'generic' });
  }
  assert.deepEqual(match(prefix.repeat(20)), { symbols: [], reason: 'match_limit' });
  assert.deepEqual(match(prefix.repeat(300)), { symbols: [], reason: 'query_limit' });
});
