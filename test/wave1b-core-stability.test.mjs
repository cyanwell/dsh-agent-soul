import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { prepareHarnessContext, analyzePrefixCacheStability } from '../src/agent/context-manager.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { clampInt } from '../src/util/clamp-int.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { DEFAULT_POLICY } from '../src/harness/tool-policy.mjs';
import { createChannelLeaseManager } from '../src/presence/lease.mjs';
import { createLedgerService } from '../src/organs/ledger-service.mjs';

test('200+ frame history retains its first frame and stable prefix across 1M token budget turns', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wave1b-context-'));
  try {
    const store = new SessionStore(dir);
    const sid = 'wave1b-long-session';
    store.create(dir, 'test', { id: sid });
    for (let i = 0; i < 105; i += 1) {
      store.append(sid, FRAME.USER, { text: `history-user-${i} ` + 'persistent context '.repeat(8) });
      store.append(sid, FRAME.ASSISTANT, { text: `history-assistant-${i} ` + 'continued context '.repeat(8) });
    }
    const firstSeq = store.recent(sid, 1000).find((frame) => frame.type === FRAME.USER).seq;
    let previous = null;
    for (let i = 0; i < 5; i += 1) {
      store.append(sid, FRAME.USER, { text: `followup-${i}` });
      store.append(sid, FRAME.ASSISTANT, { text: `reply-${i}` });
      const built = prepareHarnessContext({
        store, sessionId: sid, maxFrames: 60, maxTokens: 1_000_000,
        compactWatermarkRatio: 0.72, autoCompact: true, tools: [],
      });
      assert.equal(built.frames[0].seq, firstSeq);
      if (previous) assert.equal(analyzePrefixCacheStability(previous, built.prefixFingerprint).prefixStable, true);
      previous = built.prefixFingerprint;
    }
    assert.ok(store.recent(sid, 1000).length > 200);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('clampInt has stable table-driven bounds for missing, invalid, infinite, negative and oversized values', () => {
  const cases = [
    [null, 8, 1, 10, 8], [undefined, 8, 1, 10, 8], ['', 8, 1, 10, 8],
    ['NaN', 8, 1, 10, 8], [Infinity, 8, 1, 10, 8], ['-4', 8, 1, 10, 1],
    ['4.9', 8, 1, 10, 4], ['99', 8, 1, 10, 10], ['0', 8, 0, 10, 0],
  ];
  for (const [raw, fallback, min, max, expected] of cases) {
    assert.equal(clampInt(raw, fallback, min, max), expected, `raw=${String(raw)}`);
  }
});

test('plugin tool effect defaults preserve provenance and missing approval denies synchronously', async () => {
  const registry = new ToolRegistry();
  registry.register({ name: 'plugin_read_compat', handler: () => 'ok' });
  registry.register({ name: 'plugin_network_declared', effect: 'network', handler: () => 'ok' });
  registry.register({ name: 'plugin_danger_declared', effect: 'destructive', handler: () => 'ok' });
  assert.equal(registry.tools.get('plugin_read_compat').effectDeclared, false);
  assert.equal(registry.tools.get('plugin_read_compat').mutating, false);
  assert.equal(registry.tools.get('plugin_read_compat').external, false);
  assert.equal(registry.classifyTool('plugin_read_compat').effect, 'read');
  assert.equal(registry.classifyTool('plugin_network_declared').effect, 'network');
  assert.equal(registry.classifyTool('plugin_danger_declared').effect, 'destructive');
  const verdict = await registry.evaluatePolicy('plugin_danger_declared', {}, { toolPolicy: DEFAULT_POLICY });
  assert.equal(verdict.allowed, false);
  assert.equal(verdict.decision, 'require_approval');
  const execRes = await registry.execute('plugin_danger_declared', {}, { toolPolicy: DEFAULT_POLICY });
  assert.equal(execRes.ok, false);
  assert.equal(execRes.denied, true);
  assert.equal(execRes.requiresApproval, true);
  assert.equal(execRes.code, 'TOOL_APPROVAL_REQUIRED');
});

test('same runtime and instance can rotate a mismatched lease handle without changing its epoch', () => {
  const manager = createChannelLeaseManager({ persist: false });
  const owner = { channelId: 'wave1b', runtime: 'rust_connector', instanceId: 'instance-local' };
  const first = manager.acquire(owner);
  const recovered = manager.acquire({ ...owner, leaseEpoch: first.leaseEpoch, leaseHandle: '0'.repeat(48), recoverMismatchedHandle: true });
  assert.equal(recovered.ok, true);
  assert.equal(recovered.recovered, true);
  assert.equal(recovered.leaseEpoch, first.leaseEpoch);
  assert.equal(recovered.instanceId, owner.instanceId);
  assert.notEqual(recovered.leaseHandle, first.leaseHandle);
  const mismatch = manager.renew({ ...owner, leaseEpoch: first.leaseEpoch, leaseHandle: first.leaseHandle });
  assert.equal(mismatch.code, 'LEASE_OWNERSHIP_MISMATCH');
  assert.equal(mismatch.expectedEpoch, first.leaseEpoch);
  assert.equal(typeof mismatch.expectedInstancePrefix, 'string');
  assert.equal(Object.hasOwn(mismatch, 'expectedLeaseHandle'), false);
});

test('ledger listPage reports total, returned count and explicit truncation', async () => {
  const service = createLedgerService({ dbPath: ':memory:' });
  try {
    const seeded = await service.ensureFirstInstallSeed();
    assert.equal(seeded.ok, true);
    const page = service.listPage({ limit: 1 });
    assert.equal(page.totalCount, 2);
    assert.equal(page.returnedCount, 1);
    assert.equal(page.truncated, true);
    assert.equal(page.items.length, 1);
    const full = service.listPage({ limit: 10 });
    assert.equal(full.returnedCount, full.totalCount);
    assert.equal(full.truncated, false);
  } finally { service.close(); }
});
