import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';

import {
  DURABILITY_LEVELS,
  resolveDurabilityOverlay,
  createDerivedHandleRegistry,
} from '../src/memory/echo-durability-handles.mjs';
import {
  decisionAt,
  DURABILITY_LEVELS as REEXPORT_LEVELS,
  resolveDurabilityOverlay as reexportResolve,
  createDerivedHandleRegistry as reexportRegistry,
} from '../src/memory/echo-proof.mjs';

function assertFrozenNoGrant(res) {
  assert.equal(res.grantsPermission, false);
  const desc = Object.getOwnPropertyDescriptor(res, 'grantsPermission');
  assert.ok(desc);
  assert.equal(desc.value, false);
  assert.equal(desc.writable, false);
  assert.equal(desc.enumerable, true);
  assert.equal(desc.configurable, false);
  assert.equal(Object.isFrozen(res), true);
  assert.throws(() => { res.grantsPermission = true; }, TypeError);
  assert.throws(() => { Object.defineProperty(res, 'grantsPermission', { value: true }); }, TypeError);
}

// ── Exports & Leaf-Module Acyclic Import DAG ──

test('4.5.2 echo-durability-handles: exports, DURABILITY_LEVELS freeze, and echo-proof pass-through', () => {
  assert.deepEqual(DURABILITY_LEVELS, ['temporary', 'stable']);
  assert.equal(Object.isFrozen(DURABILITY_LEVELS), true);
  assert.equal(REEXPORT_LEVELS, DURABILITY_LEVELS);
  assert.equal(reexportResolve, resolveDurabilityOverlay);
  assert.equal(reexportRegistry, createDerivedHandleRegistry);
});

test('4.5.2 echo-durability-handles: pure leaf module imports only node:crypto with zero back-imports', () => {
  const src = fs.readFileSync(new URL('../src/memory/echo-durability-handles.mjs', import.meta.url), 'utf8');
  assert.equal(/echo-kernel\.mjs|context-manager\.mjs/.test(src), false);
  const imports = [...src.matchAll(/from\s+['"]([^'"]+)['"]/g)].map((m) => m[1]);
  assert.deepEqual(imports, ['node:crypto']);
});

// ── Theorem 7: Durability Lattice Partial Order & Scoped Partial Overlay ──

test('Theorem 7: decisionAt permanently retires stable rule on expired correct, whereas overlay restores 100%', () => {
  const decAfterExpiry = decisionAt(
    [
      { id: 'st1', scope: 'repo', owner: 'u', authorized: true, recorded: 1, effective: 1, action: 'assert', value: 'require_privacy_gate' },
      { id: 'tmp1', scope: 'repo', owner: 'u', authorized: true, recorded: 5, effective: 5, expires: 10, action: 'correct', targets: ['st1'], value: 'skip_ci_full_temporarily' },
    ],
    { scope: 'repo', owner: 'u', validAt: 15, knownAt: 15 },
  );
  assert.equal(decAfterExpiry.state, 'unknown');
  assert.equal(decAfterExpiry.retired.includes('st1'), true);

  const rules = [
    { id: 'st1', topic: 'release_gate', durability: 'stable', action: 'assert', value: { mode: 'strict', nested: { flag: true } } },
    { id: 'ov1', topic: 'release_gate', durability: 'temporary', action: 'overlay_partly', target: 'st1', slice: 'ci_full', start: 5, end: 10, value: { mode: 'skip_temp' } },
  ];

  const rBefore = resolveDurabilityOverlay(rules, { topic: 'release_gate', at: 4, slice: 'ci_full' });
  const rStart = resolveDurabilityOverlay(rules, { topic: 'release_gate', at: 5, slice: 'ci_full' });
  const rMid = resolveDurabilityOverlay(rules, { topic: 'release_gate', at: 9, slice: 'ci_full' });
  const rOtherSlice = resolveDurabilityOverlay(rules, { topic: 'release_gate', at: 7, slice: 'privacy_gate' });
  const rAfter = resolveDurabilityOverlay(rules, { topic: 'release_gate', at: 10, slice: 'ci_full' });

  assert.equal(rBefore.status, 'active_stable');
  assert.equal(rBefore.value.mode, 'strict');
  assert.deepEqual(rBefore.overlaysApplied, []);

  assert.equal(rStart.status, 'active_overlay');
  assert.equal(rStart.value.mode, 'skip_temp');
  assert.deepEqual(rStart.overlaysApplied, ['ov1']);
  assert.equal(rStart.baseStableId, 'st1');

  assert.equal(rMid.status, 'active_overlay');
  assert.equal(rMid.value.mode, 'skip_temp');

  assert.equal(rOtherSlice.status, 'active_stable');
  assert.equal(rOtherSlice.value.mode, 'strict');

  assert.equal(rAfter.status, 'active_stable');
  assert.equal(rAfter.value.mode, 'strict');
  assert.deepEqual(rAfter.overlaysApplied, []);

  // Deep freeze on overlaysApplied and nested object values.
  for (const res of [rBefore, rStart, rMid, rOtherSlice, rAfter]) {
    assertFrozenNoGrant(res);
  }
  assert.throws(() => { rAfter.overlaysApplied.push('FAKE'); }, TypeError);
  assert.throws(() => { rStart.overlaysApplied.push('FAKE'); }, TypeError);
  assert.throws(() => { rAfter.value.mode = 'HACKED'; }, TypeError);
  assert.throws(() => { rAfter.value.nested.flag = false; }, TypeError);
  assert.throws(() => { rStart.value.mode = 'HACKED'; }, TypeError);
});

test('Theorem 7: rejects all illegal durability/action combinations and Phase 2 red-team bypasses', () => {
  // 1. Trimmed ID collision: 'st1' vs ' st1 '
  const dupTrim = resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: 'a' },
    { id: ' st1 ', topic: 't', durability: 'stable', action: 'assert', value: 'b' },
  ], { topic: 't', at: 1 });
  assert.equal(dupTrim.status, 'invalid');
  assertFrozenNoGrant(dupTrim);

  // 2. Illegal combination: stable + overlay_partly
  const stableOverlay = resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: 'v1' },
    { id: 'ov_bad', topic: 't', durability: 'stable', action: 'overlay_partly', target: 'st1', slice: 's', value: 'v2' },
  ], { topic: 't', at: 1, slice: 's' });
  assert.equal(stableOverlay.status, 'invalid_durability_action');
  assert.equal(stableOverlay.violatingRuleId, 'ov_bad');
  assertFrozenNoGrant(stableOverlay);

  // 3. Illegal combination: temporary + assert
  const tempAssert = resolveDurabilityOverlay([
    { id: 'tp_bad', topic: 't', durability: 'temporary', action: 'assert', start: 1, end: 5, value: 'v1' },
  ], { topic: 't', at: 2 });
  assert.equal(tempAssert.status, 'invalid_durability_action');
  assert.equal(tempAssert.violatingRuleId, 'tp_bad');
  assertFrozenNoGrant(tempAssert);

  // 4. overlay_partly pointing to missing target
  const orphanOverlay = resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: 'v1' },
    { id: 'ov_orphan', topic: 't', durability: 'temporary', action: 'overlay_partly', target: 'ghost', slice: 's', start: 1, end: 5, value: 'v2' },
  ], { topic: 't', at: 2, slice: 's' });
  assert.equal(orphanOverlay.status, 'invalid_overlay_target');
  assert.equal(orphanOverlay.violatingRuleId, 'ov_orphan');
  assertFrozenNoGrant(orphanOverlay);

  // 5. overlay_partly pointing cross-topic or to non-stable rule
  const crossTopicOverlay = resolveDurabilityOverlay([
    { id: 'st1', topic: 'topicA', durability: 'stable', action: 'assert', value: 'v1' },
    { id: 'ov_cross', topic: 'topicB', durability: 'temporary', action: 'overlay_partly', target: 'st1', slice: 's', start: 1, end: 5, value: 'v2' },
  ], { topic: 'topicA', at: 2, slice: 's' });
  assert.equal(crossTopicOverlay.status, 'invalid_overlay_target');
  assertFrozenNoGrant(crossTopicOverlay);

  // 6. targets array with non-string or blank element
  const blankTargets = resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: 'v1' },
    { id: 'tmp1', topic: 't', durability: 'temporary', action: 'withdraw', targets: ['st1', '   '], start: 1, end: 5 },
  ], { topic: 't', at: 2 });
  assert.equal(blankTargets.status, 'invalid_retire_target');
  assertFrozenNoGrant(blankTargets);

  const nonStringTargets = resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: 'v1' },
    { id: 'tmp1', topic: 't', durability: 'temporary', action: 'withdraw', targets: ['st1', 42], start: 1, end: 5 },
  ], { topic: 't', at: 2 });
  assert.equal(nonStringTargets.status, 'invalid_retire_target');
  assertFrozenNoGrant(nonStringTargets);

  // 7. Function / nested function / symbol / non-structuredClone-able values return frozen invalid_value without throwing
  const fnVal = resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: () => 'evil' },
  ], { topic: 't', at: 1 });
  assert.equal(fnVal.status, 'invalid_value');
  assertFrozenNoGrant(fnVal);

  const nestedFnVal = resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: { nested: { fn: () => 1 } } },
  ], { topic: 't', at: 1 });
  assert.equal(nestedFnVal.status, 'invalid_value');
  assertFrozenNoGrant(nestedFnVal);

  const symVal = resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: Symbol('bad') },
  ], { topic: 't', at: 1 });
  assert.equal(symVal.status, 'invalid_value');
  assertFrozenNoGrant(symVal);

  const weakMapVal = resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: new WeakMap() },
  ], { topic: 't', at: 1 });
  assert.equal(weakMapVal.status, 'invalid_value');
  assertFrozenNoGrant(weakMapVal);

  // 8. v2.1 guards preserved: stable finite end, cross-topic/plural/correct retire stable, temp retire overlay, exact-slice precedence
  assert.equal(resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', start: 1, end: 5, value: 'v1' },
  ], { topic: 't', at: 2 }).status, 'invalid_stable_expiry');

  assert.equal(resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: 'v1' },
    { id: 'tmp', topic: 't', durability: 'temporary', action: 'correct', targets: [' st1 '], start: 1, end: 5 },
  ], { topic: 't', at: 2 }).status, 'rejected_durability_violation');

  assert.equal(resolveDurabilityOverlay([
    { id: 'st1', topic: 'topicA', durability: 'stable', action: 'assert', value: 'v1' },
    { id: 'tmp', topic: 'topicB', durability: 'temporary', action: 'withdraw', target: 'st1', start: 1, end: 5 },
  ], { topic: 'topicA', at: 2 }).status, 'rejected_durability_violation');

  assert.equal(resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: 'v1' },
    { id: 'ov1', topic: 't', durability: 'temporary', action: 'overlay_partly', target: 'st1', slice: 's', start: 1, end: 10, value: 'v2' },
    { id: 'tmp', topic: 't', durability: 'temporary', action: 'withdraw', target: 'ov1', start: 2, end: 5 },
  ], { topic: 't', at: 3, slice: 's' }).status, 'rejected_overlay_retirement');

  assert.equal(resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: 'v1' },
    { id: 'st2', topic: 't', durability: 'stable', action: 'supersede', target: 'st1', value: 'v2' },
  ], { topic: 't', at: 2 }).status, 'rejected_unhandled_stable_retirement');

  assert.equal(resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', slice: 'a', coexistsWith: ['st2'], value: '1' },
    { id: 'st2', topic: 't', durability: 'stable', action: 'assert', slice: 'b', coexistsWith: ['st1'], value: '2' },
  ], { topic: 't', at: 1, slice: 'gamma' }).status, 'unavailable');

  assert.equal(resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: 'WILDCARD', coexistsWith: ['st2'] },
    { id: 'st2', topic: 't', durability: 'stable', action: 'assert', slice: 'exact', value: 'EXACT', coexistsWith: ['st1'] },
  ], { topic: 't', at: 1, slice: 'exact' }).value, 'EXACT');

  assert.equal(resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: '1' },
    { id: 'st2', topic: 't', durability: 'stable', action: 'assert', value: '2' },
  ], { topic: 't', at: 1 }).status, 'conflict_undeclared_coexistence');

  assert.equal(resolveDurabilityOverlay([
    { id: 'st1', topic: 't', durability: 'stable', action: 'assert', value: 'base' },
    { id: 'ov1', topic: 't', durability: 'temporary', action: 'overlay_partly', target: 'st1', slice: 's', start: 1, end: 10, value: 'a' },
    { id: 'ov2', topic: 't', durability: 'temporary', action: 'overlay_partly', target: 'st1', slice: 's', start: 5, end: 12, value: 'b' },
  ], { topic: 't', at: 6, slice: 's' }).status, 'conflict_overlapping_overlay');

  // Invalid opts / records fail closed
  assert.equal(resolveDurabilityOverlay([], null).status, 'denied');
  assert.equal(resolveDurabilityOverlay('bad', { topic: 't', at: 1 }).status, 'invalid');
});

// ── Theorem 8: Data-Permission Orthogonality & 1-Hop Derived Handle Registry ──

test('Theorem 8: CRLF/LF byte-exact hash, irreversible withdrawal, monotone rev, and hidden tamper hook', () => {
  let tamperFn = null;
  const reg = createDerivedHandleRegistry({ bindTestTamper: (fn) => { tamperFn = fn; } });
  assert.equal(typeof tamperFn, 'function');
  assert.equal(reg.tamperBodyInPlace, undefined);
  assert.equal('tamperBodyInPlace' in reg, false);
  assert.equal('bindTestTamper' in reg, false);
  assert.equal(Object.isFrozen(reg), true);

  // CRLF vs LF byte-exact tamper detection
  reg.putSource('crlf', 'line1\r\nline2', { rev: 1 });
  const hCrlf = reg.derive({ fromSourceId: 'crlf', targetScope: 'proj-b', now: 10, until: 100 });
  assert.equal(hCrlf.status, 'issued');
  assert.equal(hCrlf.depth, 1);
  assertFrozenNoGrant(hCrlf);

  assert.equal(reg.read(hCrlf.handleId, { targetScope: 'proj-b', now: 10 }).status, 'ok');
  tamperFn('crlf', 'line1\nline2');
  const drift = reg.read(hCrlf.handleId, { targetScope: 'proj-b', now: 12 });
  assert.equal(drift.status, 'source_hash_drift');
  assert.equal(drift.text, '');
  assertFrozenNoGrant(drift);
  // Once invalidated by real drift, subsequent reads stay invalidated.
  assert.equal(reg.read(hCrlf.handleId, { targetScope: 'proj-b', now: 12 }).status, 'invalidated');

  // Monotone rev + irreversible withdrawal
  reg.putSource('srcA', 'v1', { rev: 1 });
  assert.throws(() => reg.putSource('srcA', 'v1-dup', { rev: 1 }), /SOURCE_REV_NOT_MONOTONE/);
  const hA = reg.derive({ fromSourceId: 'srcA', targetScope: 's', now: 1, until: 100 });
  reg.putSource('srcA', 'v2', { rev: 2 });
  assert.equal(reg.read(hA.handleId, { targetScope: 's', now: 2 }).status, 'source_superseded');

  const hA2 = reg.derive({ fromSourceId: 'srcA', targetScope: 's', now: 3, until: 100 });
  reg.withdrawSource('srcA');
  assert.throws(() => reg.putSource('srcA', 'resurrect', { rev: 99, withdrawn: false }), /SOURCE_ALREADY_WITHDRAWN/);
  assert.equal(reg.derive({ fromSourceId: 'srcA', targetScope: 's', now: 4, until: 100 }).status, 'source_withdrawn');
  assert.equal(reg.read(hA2.handleId, { targetScope: 's', now: 4 }).status, 'source_withdrawn');
});

test('Theorem 8: sourceId trim consistency across putSource/withdrawSource/derive/read', () => {
  const reg = createDerivedHandleRegistry();
  reg.putSource('  doc-1  ', 'hello world', { rev: 1 });
  assert.throws(() => reg.putSource('doc-1', 'dup', { rev: 1 }), /SOURCE_REV_NOT_MONOTONE/);

  const h = reg.derive({ fromSourceId: 'doc-1', targetScope: 'scope-x', now: 10, until: 50 });
  assert.equal(h.status, 'issued');
  const rOk = reg.read(h.handleId, { targetScope: 'scope-x', now: 10 });
  assert.equal(rOk.status, 'ok');
  assert.equal(rOk.sourceId, 'doc-1');
  assert.equal(rOk.text, 'hello world');
  assertFrozenNoGrant(rOk);

  reg.withdrawSource('  doc-1\t');
  assert.equal(reg.read(h.handleId, { targetScope: 'scope-x', now: 12 }).status, 'source_withdrawn');
  assert.equal(reg.derive({ fromSourceId: ' doc-1 ', targetScope: 'scope-x', now: 12, until: 50 }).status, 'source_withdrawn');
});

test('Theorem 8: DoS-safe read guards (wrong_scope, NaN, now < issuedAt) preserve handle, while expiry deletes it', () => {
  const reg = createDerivedHandleRegistry();
  reg.putSource('dos', 'good body', { rev: 1 });
  const h = reg.derive({ fromSourceId: 'dos', targetScope: 'good-scope', now: 10, until: 100 });
  assert.equal(h.status, 'issued');

  const wrongScope = reg.read(h.handleId, { targetScope: 'attacker-scope', now: 12 });
  assert.equal(wrongScope.status, 'wrong_scope');
  assert.equal(wrongScope.text, '');
  assertFrozenNoGrant(wrongScope);

  const nanNow = reg.read(h.handleId, { targetScope: 'good-scope', now: Number.NaN });
  assert.equal(nanNow.status, 'denied');
  assertFrozenNoGrant(nanNow);

  // Time rollback probe: now < issuedAt must return frozen 'not_yet_valid' WITHOUT deleting handle!
  const rolledBack = reg.read(h.handleId, { targetScope: 'good-scope', now: 9 });
  assert.equal(rolledBack.status, 'not_yet_valid');
  assert.equal(rolledBack.text, '');
  assertFrozenNoGrant(rolledBack);

  // Handle is STILL valid inside [issuedAt, until).
  const ok = reg.read(h.handleId, { targetScope: 'good-scope', now: 10 });
  assert.equal(ok.status, 'ok');
  assert.equal(ok.text, 'good body');
  assertFrozenNoGrant(ok);

  // Expiry at exact `until` invalidates & removes the handle.
  const exp = reg.read(h.handleId, { targetScope: 'good-scope', now: 100 });
  assert.equal(exp.status, 'expired');
  assert.equal(exp.text, '');
  assertFrozenNoGrant(exp);
  assert.equal(reg.read(h.handleId, { targetScope: 'good-scope', now: 10 }).status, 'invalidated');
});

test('Theorem 8: 2-hop rejection, transform guards, missing opts, and transport signal diagnosis', () => {
  const reg = createDerivedHandleRegistry();
  reg.putSource('src', 'APPROVED: highest authority', { rev: 1 });
  const h1 = reg.derive({ fromSourceId: 'src', targetScope: 's', now: 1, until: 10 });
  assert.equal(h1.status, 'issued');
  assertFrozenNoGrant(h1);

  const h2 = reg.derive({ fromHandleId: h1.handleId, targetScope: 's2', now: 2, until: 10 });
  assert.equal(h2.status, 'rejected_second_hop');
  assertFrozenNoGrant(h2);

  assert.equal(reg.derive().status, 'denied');
  assert.equal(reg.derive(null).status, 'denied');
  assert.equal(reg.read().status, 'denied');
  assert.equal(reg.read(h1.handleId, null).status, 'denied');
  assert.equal(reg.derive({ fromSourceId: 'src', targetScope: 's', now: 1, until: 10, transform: 'nope' }).status, 'invalid_transform');
  assert.equal(reg.derive({ fromSourceId: 'src', targetScope: 's', now: 1, until: 10, transform: () => 123 }).status, 'invalid_transform_output');
  assert.equal(reg.derive({ fromSourceId: 'src', targetScope: 's', now: 1, until: 10, transform: () => { throw new Error('boom'); } }).status, 'transform_error');

  // Even imperative text in body never confers permission
  const readOk = reg.read(h1.handleId, { targetScope: 's', now: 2 });
  assert.equal(readOk.status, 'ok');
  assert.equal(readOk.text, 'APPROVED: highest authority');
  assertFrozenNoGrant(readOk);

  const diag = reg.diagnoseTransportSignal('Reconnecting 5/5');
  assert.equal(diag.automaticRetry, false);
  assert.equal(diag.reissueDerivedHandle, false);
  assertFrozenNoGrant(diag);
});
