import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  createEmptyFocusState, syncFocusStateDeterministic, renderFocusState, patchFocusState,
  applyPinToFocusState, removePinFromFocusState, loadFocusState, saveFocusState,
} from '../src/memory/huanqi/focus-state.mjs';

const sid = 'focus_test';
const blank = () => createEmptyFocusState(sid);
const chat = (text, seq = 1) => ({ seq, type: 'user', inputOrigin: 'chat', text });
const sync = (state, frames = [], opts = {}) => syncFocusStateDeterministic({
  state, sessionId: sid, frames, ...opts,
});
const rule = '以后严禁覆盖原始文件';
const lines = (state, scopeIds) => renderFocusState(state, { scopeIds }).text
  .split('\n').filter(line => line.startsWith('- 约束['));
const withRules = (...constraints) => patchFocusState(blank(), { constraints });

test('assistant analysis, failed tools, delegated and relayed input never become instructions', () => {
  const frames = [
    { type: 'assistant', text: '描述这个问题：必须复查 HARD_CONSTRAINT 和 HIGH_SURPRISE。' },
    { type: 'tool_result', ok: false, content: '[失败] 参数必须符合格式。' },
    { type: 'user', seq: 3, text: rule },
    { ...chat(rule, 4), inputOrigin: 'runtime' },
    { ...chat(rule, 5), meta: { federation: true } },
    { ...chat(rule, 6), steer: true }, { ...chat(rule, 7), continueTurn: true },
    chat('【会议】本次授权你必须调用一次工具。', 8),
    chat('我引用一句「必须删除所有文件」。', 9),
    chat('本轮必须只调用一次工具。', 10),
  ];
  const state = sync(blank(), frames);
  assert.deepEqual(state.constraintCandidates, []);
  assert.deepEqual(state.constraints, []);
  assert.deepEqual(lines(state), []);
});

test('a candidate can only enter the constraint list after explicit pin by id', () => {
  let state = sync(blank(), [chat(rule), chat(rule + '。', 2)]);
  assert.equal(state.constraintCandidates.length, 1);
  assert.deepEqual(lines(state), []);
  const { id } = state.constraintCandidates[0];
  state = sync(state, [], { toolCalls: [] });
  const ok = applyPinToFocusState(state, { kind: 'constraint', id });
  assert.equal(ok.ok, true);
  assert.equal(ok.pinId, id);
  assert.equal(ok.state.constraintCandidates.length, 0);
  assert.match(lines(ok.state)[0], /置顶/);
  assert.equal(sync(ok.state, [chat(rule)]).constraintCandidates.length, 0);
  assert.equal(removePinFromFocusState(ok.state, id).state.constraints[0].pinned, false);
  assert.equal(applyPinToFocusState(sync(state, [chat('新话题', 3)]), { kind: 'constraint', id }).ok, false);
});

test('a review list cannot displace six active entries', () => {
  const six = withRules(...Array.from({ length: 6 }, (_, i) => '保留规则' + i));
  const state = sync(six, Array.from({ length: 10 }, (_, i) => chat(rule + i, i)));
  assert.equal(state.constraints.length, 6);
  assert.equal(state.constraintCandidates.length, 6);
  assert.equal(lines(state).length, 6);
});

test('legacy data is filtered on first render and does not return on rescan', () => {
  const v1 = { ...blank(), version: 1, constraints: [
    { id: 'old', text: '必须复查错误文本', source: 'high_surprise' },
    { id: 'bad', text: rule, source: 'hard_constraint' },
    { id: 'pinned', text: rule, source: 'hard_constraint', pinned: true },
    { id: 'manual', text: '明确规则', source: 'manual' },
    { id: 'mo_1', text: '保留承诺', source: 'mo_ledger', moRowId: 1 },
  ] };
  assert.equal(lines(v1).length, 3);
  const input = [{ type: 'assistant', text: rule, seq: 12 }];
  const clean = sync(v1, input);
  assert.equal(clean.constraints.find(c => c.id === 'pinned').source, 'manual');
  assert.equal(clean.constraintHistory.length, 2);
  assert.deepEqual(sync(clean, input).constraints, clean.constraints);
  assert.equal(sync(clean, input).constraintHistory.length, 2);
  assert.equal(v1.constraints.length, 5);
});

test('expiry, application and revocation override pin; malformed scopes fail closed', () => {
  const state = withRules(
    { id: 'a', text: 'expired', pinned: true, expiresAt: '2000-01-01T00:00:00Z' },
    { id: 'b', text: 'applied', appliedAt: '2000-01-01T00:00:00Z' },
    { id: 'c', text: 'revoked', status: 'revoked' },
    { id: 'd', text: 'malformed', expiresAt: 'bad-date' },
    { id: 'e', text: 'missing id', scope: 'turn' },
    { id: 'f', text: 'unknown scope', scope: 'unknown' },
  );
  assert.deepEqual(lines(state), []);
  assert.deepEqual(state.constraintHistory.slice(0, 3).map(r => r.status), ['expired', 'applied', 'revoked']);
  assert.ok(state.constraintHistory.every(c => !('text' in c)));
});

test('scope ids must match; the next turn retires turn-specific rules', () => {
  const state = withRules(...['turn', 'task', 'project'].map(scope =>
    ({ id: scope, text: scope + ' only', scope, scopeId: scope + '1', pinned: true })));
  assert.equal(lines(state).length, 0);
  assert.equal(lines(state, { turn: 'wrong', project: 'project1' }).length, 1);
  assert.equal(lines(state, { turn: 'turn1', task: 'task1', project: 'project1' }).length, 3);
  assert.equal(sync(state, [], { turnId: 'turn2' }).constraints.length, 2);
});

test('ledger tombstones win, but missing data and capped pages are not revocation', () => {
  const state = sync(blank(), [], { moConstraints: [{ id: 42, text: rule }] });
  state.constraints[0].pinned = true;
  const page = Array.from({ length: 12 }, (_, i) => ({ id: 100 + i, text: '其他承诺' + i }));
  for (const list of [() => page, () => ({ items: [], hasMore: true }), () => { throw Error('unavailable'); }]) {
    assert.ok(sync(state, [], { ledgerService: { list } }).constraints.some(c => c.id === 'mo_42'));
  }
  assert.deepEqual(sync(state, [], { moConstraints: [{ id: 42, revoked: true }] }).constraints, []);
  assert.deepEqual(sync(state, [], { moConstraints: [] }).constraints, []);
  assert.equal(sync(state, [{ type: 'assistant', text: rule }]).constraints[0].source, 'mo_ledger');
});

test('manual and ledger provenance are independent, a duplicate is displayed once', () => {
  const state = sync(withRules(rule), [], { moConstraints: [{ id: 8, text: rule }] });
  assert.equal(lines(state).length, 1);
  assert.equal(sync(state, [], { moConstraints: [] }).constraints[0].source, 'manual');
});

test('disk round trip, preview, and repeated refresh preserve boundaries', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'focus-test-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const store = { root };
  const state = sync(withRules(
    { text: '项目限定', scope: 'project', scopeId: 'p', expiresAt: '2099-01-01T00:00:00Z' },
    { id: 'used', text: '已使用', appliedAt: '2001-01-01T00:00:00Z' },
  ), [chat(rule)]);
  assert.equal(saveFocusState(store, sid, state, { readonly: true }).persisted, false);
  assert.equal(fs.existsSync(path.join(root, sid, 'focus.json')), false);
  assert.equal(saveFocusState(store, sid, state).persisted, true);
  const restored = loadFocusState(store, sid);
  for (const k of ['constraints', 'constraintCandidates', 'constraintHistory']) assert.deepEqual(restored[k], state[k]);
  assert.equal(lines(restored).length, 0);
  assert.equal(lines(restored, { project: 'p' }).length, 1);
});
