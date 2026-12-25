import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { HuanqiBreak } from '../src/llm/client.mjs';
import {
  canonicalizeTools,
  canonicalizeTieredToolsAppendOnly,
  computePrefixFingerprint,
  analyzePrefixCacheStability,
  compactNativeSession,
  evaluateCacheBreakEven,
} from '../src/agent/context-manager.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';

function makeTmpDir(prefix = 'v462-wave5b-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDirSafe(dir) {
  try {
    fs.rmSync(dir, { recursive: true, force: true });
  } catch {
    // ignore cleanup failures on Windows
  }
}

function makeToolSpec(name, desc = 'desc') {
  return {
    type: 'function',
    function: {
      name,
      description: desc,
      parameters: { type: 'object', properties: { q: { type: 'string' } } },
    },
  };
}

function makeRegistryWithCoreAndExt() {
  const reg = new ToolRegistry();
  reg.register({
    name: 'read_file',
    group: 'core',
    description: 'Read a file',
    parameters: { type: 'object', properties: { path: { type: 'string' } } },
    handler: async () => 'ok',
  });
  reg.register({
    name: 'write_file',
    group: 'core',
    description: 'Write a file',
    parameters: { type: 'object', properties: { path: { type: 'string' } } },
    handler: async () => 'ok',
  });
  // Intentionally named to sort lex-BEFORE core tools ('read_file', 'write_file')
  reg.register({
    name: 'a_swarm_alpha',
    group: 'swarm',
    description: 'Alpha swarm tool',
    parameters: { type: 'object', properties: { msg: { type: 'string' } } },
    handler: async () => 'swarm-ok',
  });
  reg.register({
    name: 'swarm_post',
    group: 'swarm',
    description: 'Post swarm message',
    parameters: { type: 'object', properties: { msg: { type: 'string' } } },
    handler: async () => 'swarm-post-ok',
  });
  reg.register({
    name: 'harness_probe',
    group: 'harness',
    description: 'Probe harness status',
    parameters: { type: 'object', properties: {} },
    handler: async () => 'harness-ok',
  });
  return reg;
}

test('1a. canonicalizeTieredToolsAppendOnly freezes Zone A and appends Zone B monotonically while full mode keeps lex sort', () => {
  const zoneA = [makeToolSpec('zeta_core'), makeToolSpec('beta_core')];
  const swarmGroup = [makeToolSpec('a_swarm_alpha'), makeToolSpec('m_swarm_mid'), makeToolSpec('beta_core')];
  const harnessGroup = [makeToolSpec('aa_harness_top')];

  const step1 = canonicalizeTieredToolsAppendOnly(zoneA, []);
  const step2 = canonicalizeTieredToolsAppendOnly(zoneA, [swarmGroup]);
  const step3 = canonicalizeTieredToolsAppendOnly(zoneA, [swarmGroup, harnessGroup]);

  assert.deepEqual(step1.map((t) => t.function.name), ['beta_core', 'zeta_core']);
  assert.deepEqual(step2.map((t) => t.function.name), ['beta_core', 'zeta_core', 'a_swarm_alpha', 'm_swarm_mid']);
  assert.deepEqual(step3.map((t) => t.function.name), ['beta_core', 'zeta_core', 'a_swarm_alpha', 'm_swarm_mid', 'aa_harness_top']);

  // Byte-identical frozen prefix
  assert.equal(JSON.stringify(step2.slice(0, step1.length)), JSON.stringify(step1));
  assert.equal(JSON.stringify(step3.slice(0, step2.length)), JSON.stringify(step2));

  // full mode canonicalizeTools remains strictly lexicographical
  const fullSorted = canonicalizeTools([...zoneA, makeToolSpec('a_swarm_alpha'), makeToolSpec('aa_harness_top')]);
  assert.deepEqual(fullSorted.map((t) => t.function.name), ['a_swarm_alpha', 'aa_harness_top', 'beta_core', 'zeta_core']);
});

test('1b. analyzePrefixCacheStability distinguishes tools_appended from head mutation, mid-insert, and shrink', () => {
  const msgs = [
    { role: 'system', content: 'sys' },
    { role: 'user', content: 'hello' },
  ];
  const core = canonicalizeTieredToolsAppendOnly([makeToolSpec('read_file'), makeToolSpec('write_file')], []);
  const withSwarm = canonicalizeTieredToolsAppendOnly(
    [makeToolSpec('read_file'), makeToolSpec('write_file')],
    [[makeToolSpec('a_swarm_alpha'), makeToolSpec('swarm_post')]],
  );
  const withSwarmAndHarness = canonicalizeTieredToolsAppendOnly(
    [makeToolSpec('read_file'), makeToolSpec('write_file')],
    [[makeToolSpec('a_swarm_alpha'), makeToolSpec('swarm_post')], [makeToolSpec('harness_probe')]],
  );

  const fp1 = computePrefixFingerprint(msgs, core, { preserveToolOrder: true });
  const fp2 = computePrefixFingerprint(msgs, withSwarm, { preserveToolOrder: true });
  const fp3 = computePrefixFingerprint(msgs, withSwarmAndHarness, { preserveToolOrder: true });

  const stabAppend1 = analyzePrefixCacheStability(fp1, fp2);
  assert.equal(stabAppend1.breakReason, 'tools_appended');
  assert.equal(stabAppend1.firstDiffSlot, 'tools');
  assert.equal(stabAppend1.toolSchemaVersionChanged, true);
  assert.equal(stabAppend1.toolsAppendedOnly, true);
  assert.equal(stabAppend1.toolPrefixPreserved, true);
  assert.equal(stabAppend1.toolsPrefixStableCount, 2);
  assert.equal(stabAppend1.prefixMatchTokens, fp1.toolsTokens);
  assert.ok(stabAppend1.toolAppendDeltaTokens > 0);
  assert.ok(stabAppend1.prefixMatchRatio > 0);

  const stabAppend2 = analyzePrefixCacheStability(fp2, fp3);
  assert.equal(stabAppend2.breakReason, 'tools_appended');
  assert.equal(stabAppend2.toolsPrefixStableCount, 4);
  assert.equal(stabAppend2.toolsAppendedOnly, true);
  assert.equal(stabAppend2.toolPrefixPreserved, true);
  assert.equal(stabAppend2.prefixMatchTokens, fp2.toolsTokens);

  // Head mutation -> tools_changed, 0 prefixMatchTokens
  const mutated = [makeToolSpec('read_file', 'CHANGED DESC'), ...withSwarm.slice(1)];
  const fpMut = computePrefixFingerprint(msgs, mutated, { preserveToolOrder: true });
  const stabMut = analyzePrefixCacheStability(fp2, fpMut);
  assert.equal(stabMut.breakReason, 'tools_changed');
  assert.equal(stabMut.toolsAppendedOnly, false);
  assert.equal(stabMut.toolPrefixPreserved, false);
  assert.equal(stabMut.toolsPrefixStableCount, 0);
  assert.equal(stabMut.prefixMatchTokens, 0);

  // Mid-prefix insert (old lex-sort behavior) -> tools_changed
  const midInsert = [makeToolSpec('a_swarm_alpha'), makeToolSpec('read_file'), makeToolSpec('write_file')];
  const fpMid = computePrefixFingerprint(msgs, midInsert, { preserveToolOrder: true });
  const stabMid = analyzePrefixCacheStability(fp1, fpMid);
  assert.equal(stabMid.breakReason, 'tools_changed');
  assert.equal(stabMid.toolsAppendedOnly, false);
  assert.equal(stabMid.toolPrefixPreserved, false);
  assert.equal(stabMid.prefixMatchTokens, 0);

  // Shrink -> tools_changed
  const shrunk = withSwarm.slice(0, -1);
  const fpShrunk = computePrefixFingerprint(msgs, shrunk, { preserveToolOrder: true });
  const stabShrink = analyzePrefixCacheStability(fp2, fpShrunk);
  assert.equal(stabShrink.breakReason, 'tools_changed');
  assert.equal(stabShrink.toolsAppendedOnly, false);
  assert.equal(stabShrink.toolPrefixPreserved, false);
  assert.equal(stabShrink.prefixMatchTokens, 0);
});

test('1c. AgentLoop tiered mode preserves frozen Zone A prefix bytes when tool_activate_group activates swarm', async () => {
  const dir = makeTmpDir('v462-wave5b-tiered-');
  try {
    const store = new SessionStore(dir);
    const sid = 's_tiered_append';
    store.create(dir, 'tiered-append', { id: sid });
    store.append(sid, FRAME.USER, { text: '请激活 swarm 扩展组' });

    const tools = makeRegistryWithCoreAndExt();
    const seenToolSpecs = [];
    let callIdx = 0;
    const llm = {
      async chatRetry(_msgs, specs) {
        callIdx += 1;
        seenToolSpecs.push(JSON.parse(JSON.stringify(specs)));
        if (callIdx === 1) {
          return {
            text: '',
            toolCalls: [{ id: 'c1', name: 'tool_activate_group', args: { group: 'swarm' } }],
            usage: null,
          };
        }
        return { text: 'swarm 已激活完成', toolCalls: [], usage: null };
      },
    };

    const loop = new AgentLoop({ store, llm, tools, config: { dataDir: dir, harness: { toolLoadMode: 'tiered' } } });
    const events = [];
    const res = await loop.turn(sid, (e) => events.push(e), { toolLoadMode: 'tiered', maxSteps: 4 });
    assert.equal(res.text, 'swarm 已激活完成');
    assert.equal(seenToolSpecs.length, 2);

    const step1Specs = seenToolSpecs[0];
    const step2Specs = seenToolSpecs[1];
    assert.ok(step2Specs.length > step1Specs.length);
    // Exact byte-level Zone A preservation even though a_swarm_alpha sorts before core tools
    assert.equal(JSON.stringify(step2Specs.slice(0, step1Specs.length)), JSON.stringify(step1Specs));
    const step2Names = step2Specs.map((s) => s.function.name);
    assert.ok(step2Names.indexOf('a_swarm_alpha') >= step1Specs.length);

    const tele = events.filter((e) => e.kind === 'cache_telemetry');
    assert.equal(tele.length, 2);
    assert.equal(tele[1].breakReason, 'tools_appended');
    assert.equal(tele[1].toolsAppendedOnly, true);
    assert.equal(tele[1].toolPrefixPreserved, true);
    assert.equal(tele[1].toolsPrefixStableCount, step1Specs.length);
    assert.ok(tele[1].prefixMatchTokens > 0);
    assert.ok(tele[1].toolAppendDeltaTokens > 0);

    // full mode still sorts lexicographically
    const sidFull = 's_full_sort';
    store.create(dir, 'full-sort', { id: sidFull });
    store.append(sidFull, FRAME.USER, { text: 'hi' });
    let fullSpecs = [];
    const fullLlm = {
      async chatRetry(_msgs, specs) {
        fullSpecs = specs.map((s) => s.function.name);
        return { text: 'ok', toolCalls: [], usage: null };
      },
    };
    const fullLoop = new AgentLoop({ store, llm: fullLlm, tools, config: { dataDir: dir, harness: { toolLoadMode: 'full' } } });
    await fullLoop.turn(sidFull, () => {}, { toolLoadMode: 'full', maxSteps: 2 });
    const sortedCopy = [...fullSpecs].sort();
    assert.deepEqual(fullSpecs, sortedCopy);
    loop.dispose();
    fullLoop.dispose();
  } finally {
    rmDirSafe(dir);
  }
});

test('2a. huanqi-break and huanqi-intervene reject non-positive savings even with force=true', async () => {
  const dir = makeTmpDir('v462-wave5b-hq-');
  try {
    const store = new SessionStore(dir);
    for (const reason of ['huanqi-break', 'huanqi-intervene']) {
      const sid = `s_${reason}`;
      store.create(dir, reason, { id: sid });
      for (let i = 1; i <= 6; i += 1) {
        store.append(sid, FRAME.USER, { text: `短句${i}` });
        store.append(sid, FRAME.ASSISTANT, { text: `回${i}` });
      }
      const res = compactNativeSession({
        store,
        sessionId: sid,
        reason,
        keepTailFrames: 4,
        ratio: 0.5,
        force: true,
      });
      assert.equal(res.ok, true);
      assert.equal(res.compacted, false);
      assert.equal(res.skippedReason, 'no-net-savings');
      assert.equal(res.savedTokens, 0);
      const loaded = store.load(sid);
      assert.equal(loaded.frames.filter((f) => f.type === FRAME.SUMMARY).length, 0);
    }

    // Loop-level huanqi-break integration check
    const sidLoop = 's_loop_break';
    store.create(dir, 'loop-break', { id: sidLoop });
    for (let i = 1; i <= 6; i += 1) {
      store.append(sidLoop, FRAME.USER, { text: `简${i}` });
      store.append(sidLoop, FRAME.ASSISTANT, { text: `答${i}` });
    }
    const llm = {
      async chatRetry() {
        throw new HuanqiBreak({ reason: 'degenerate-repeat', chars: 120, tailSpan: 10, repeatRatio: 0.9 });
      },
    };
    const loop = new AgentLoop({ store, llm, tools: new ToolRegistry(), config: { dataDir: dir } });
    const events = [];
    const out = await loop.turn(sidLoop, (e) => events.push(e), { maxSteps: 2 });
    assert.ok(out.huanqiBreak);
    assert.equal(out.nativeCompact, undefined);
    assert.equal(events.filter((e) => e.kind === 'context_compacted').length, 0);
    assert.equal(store.load(sidLoop).frames.filter((f) => f.type === FRAME.SUMMARY).length, 0);
    loop.dispose();
  } finally {
    rmDirSafe(dir);
  }
});

test('2b. evaluateCacheBreakEven computes breakEvenRatio and gates watermark compaction only when enforced', () => {
  const unfavorable = evaluateCacheBreakEven({
    savedTokens: 800,
    brokenPrefixTokens: 18000,
    expectedTurnsRemaining: 3,
  });
  assert.equal(unfavorable.profitable, false);
  assert.equal(unfavorable.shouldReject, true);
  assert.ok(unfavorable.breakEvenRatio < 1);
  assert.equal(unfavorable.expectedGainTokens, 2400);
  assert.equal(unfavorable.cacheBreakCostTokens, 16200);
  assert.ok(unfavorable.hint && unfavorable.hint.includes('breakEvenRatio'));

  const favorable = evaluateCacheBreakEven({
    savedTokens: 5000,
    brokenPrefixTokens: 2000,
    expectedTurnsRemaining: 4,
  });
  assert.equal(favorable.profitable, true);
  assert.equal(favorable.shouldReject, false);
  assert.ok(favorable.breakEvenRatio > 1);
  assert.equal(favorable.hint, null);

  const emergency = evaluateCacheBreakEven({
    savedTokens: 500,
    brokenPrefixTokens: 20000,
    expectedTurnsRemaining: 2,
    usageRatio: 0.92,
  });
  assert.equal(emergency.emergencyBypass, true);
  assert.equal(emergency.shouldReject, false);

  const dir = makeTmpDir('v462-wave5b-be-');
  try {
    const store = new SessionStore(dir);
    const sid = 's_breakeven';
    store.create(dir, 'breakeven', { id: sid });
    // Moderate old history + very heavy kept tail so breaking prefix costs more than savings
    for (let i = 1; i <= 8; i += 1) {
      store.append(sid, FRAME.USER, { text: `历史${i}: ` + '说明文本。'.repeat(18) });
      store.append(sid, FRAME.ASSISTANT, { text: `回复${i}: ` + '常规记录。'.repeat(18) });
    }
    for (let i = 1; i <= 6; i += 1) {
      store.append(sid, FRAME.USER, { text: `热尾${i}: ` + '保留的超大上下文块。'.repeat(90) });
      store.append(sid, FRAME.ASSISTANT, { text: `热尾答${i}: ` + '继续保持热尾内容。'.repeat(90) });
    }

    // dryRun with reason='watermark' returns cacheBreakEven telemetry without breaking default commit
    const dryWm = compactNativeSession({
      store,
      sessionId: sid,
      reason: 'watermark',
      keepTailFrames: 12,
      ratio: 0.5,
      budgetTokens: 40000,
      dryRun: true,
      minCompactTokens: 0,
      minSavedTokens: 0,
      expectedTurnsRemaining: 2,
    });
    assert.ok(dryWm.cacheBreakEven);
    assert.ok(Number.isFinite(dryWm.cacheBreakEven.breakEvenRatio));
    assert.equal(dryWm.cacheBreakEven.shouldReject, true);

    // Enforced mode blocks unfavorable watermark compaction
    const blocked = compactNativeSession({
      store,
      sessionId: sid,
      reason: 'watermark',
      keepTailFrames: 12,
      ratio: 0.5,
      budgetTokens: 40000,
      minCompactTokens: 0,
      minSavedTokens: 0,
      expectedTurnsRemaining: 2,
      enforceCacheBreakEven: true,
    });
    assert.equal(blocked.compacted, false);
    assert.equal(blocked.skippedReason, 'cache-break-even-rejected');
    assert.ok(blocked.cacheBreakEven);
    assert.equal(blocked.savedTokens, 0);

    // Manual force: true still unaffected (no break-even rejection/telemetry unless requested)
    const manualForce = compactNativeSession({
      store,
      sessionId: sid,
      reason: 'manual',
      keepTailFrames: 12,
      ratio: 0.5,
      force: true,
    });
    assert.equal(manualForce.ok, true);
    assert.equal(manualForce.compacted, true);
    assert.equal(manualForce.cacheBreakEven, undefined);
  } finally {
    rmDirSafe(dir);
  }
});

test('3a. session-runtime FIFO queue enforces per-session depth, global depth, and wait timeout cleanly', async () => {
  const dir = makeTmpDir('v462-wave5b-queue-');
  try {
    const store = new SessionStore(dir);
    store.create(dir, 'q1', { id: 's_q1' });
    store.create(dir, 'q2', { id: 's_q2' });

    const order = [];
    const gates = [];
    let autoDrain = false;
    const fakeLoop = {
      async turn(sid) {
        const frames = store.load(sid)?.frames || [];
        const lastUser = [...frames].reverse().find((f) => f && f.type === FRAME.USER);
        const label = String((lastUser && lastUser.text) || '');
        order.push(`start:${label}`);
        if (!autoDrain) {
          await new Promise((resolve) => gates.push(resolve));
        }
        order.push(`end:${label}`);
        return { text: label, steps: 1 };
      },
    };
    const rt = createHarnessRuntime({
      store,
      loop: fakeLoop,
      tools: new ToolRegistry(),
      dataDir: dir,
      maxQueueDepthPerSession: 2,
      maxGlobalQueueDepth: 2,
      maxQueueWaitMs: 5000,
    });

    const p1 = rt.runTurn('s_q1', '1', { queueWhenBusy: true, label: 't1' });
    await new Promise((r) => setTimeout(r, 10));
    const p2 = rt.runTurn('s_q1', '2', { queueWhenBusy: true, label: 't2' });
    const p3 = rt.runTurn('s_q1', '3', { queueWhenBusy: true, label: 't3' });
    // 4th exceeds maxQueueDepthPerSession=2
    const r4 = await rt.runTurn('s_q1', '4', { queueWhenBusy: true, label: 't4' });
    assert.equal(r4.ok, false);
    assert.equal(r4.overloaded, true);
    assert.equal(r4.code, 'QUEUE_FULL');

    // Release t1, t2, t3 sequentially
    while (gates.length < 1) await new Promise((r) => setTimeout(r, 5));
    gates.shift()();
    const res1 = await p1;
    while (gates.length < 1) await new Promise((r) => setTimeout(r, 5));
    gates.shift()();
    const res2 = await p2;
    while (gates.length < 1) await new Promise((r) => setTimeout(r, 5));
    gates.shift()();
    const res3 = await p3;
    assert.equal(res1.ok, true);
    assert.equal(res2.ok, true);
    assert.equal(res3.ok, true);
    assert.deepEqual(order, ['start:1', 'end:1', 'start:2', 'end:2', 'start:3', 'end:3']);

    // Global depth & timeout test
    const g1 = rt.runTurn('s_q1', 'g1', { queueWhenBusy: true, label: 'g1' });
    const g2 = rt.runTurn('s_q2', 'g2', { queueWhenBusy: true, label: 'g2' });
    await new Promise((r) => setTimeout(r, 10));
    const qTimeout = await rt.runTurn('s_q1', 'qt', { queueWhenBusy: true, label: 'qt', maxQueueWaitMs: 60 });
    assert.equal(qTimeout.ok, false);
    assert.equal(qTimeout.timeout, true);
    assert.equal(qTimeout.code, 'QUEUE_TIMEOUT');

    const qa = rt.runTurn('s_q1', 'qa', { queueWhenBusy: true, label: 'qa' });
    const qb = rt.runTurn('s_q2', 'qb', { queueWhenBusy: true, label: 'qb' });
    const qGlobalFull = await rt.runTurn('s_q2', 'qg', { queueWhenBusy: true, label: 'qg', maxQueueDepthPerSession: 5 });
    assert.equal(qGlobalFull.ok, false);
    assert.equal(qGlobalFull.overloaded, true);
    assert.equal(qGlobalFull.code, 'QUEUE_FULL');
    assert.equal(qGlobalFull.scope, 'global');

    autoDrain = true;
    while (gates.length > 0) gates.shift()();
    await Promise.all([g1, g2, qa, qb]);

    const tele = rt.getQueueTelemetry();
    assert.equal(tele.totalPending, 0);
    assert.ok(tele.rejectedCount >= 2);
    assert.ok(tele.timeoutCount >= 1);
    rt.dispose();
  } finally {
    rmDirSafe(dir);
  }
});

test('3b. maxSteps tool-free finalize repairs dangling tool_calls via repairToolMessageProtocol', async () => {
  const dir = makeTmpDir('v462-wave5b-finalize-');
  try {
    const store = new SessionStore(dir);
    const sid = 's_finalize_repair';
    store.create(dir, 'finalize-repair', { id: sid });
    store.append(sid, FRAME.USER, { text: '查一下状态' });
    // Dangling tool call with no matching TOOL_RESULT
    store.append(sid, FRAME.TOOL_CALL, {
      callId: 'call_dangling_1',
      name: 'read_file',
      args: { path: 'a.txt' },
      step: 1,
      turnId: 'turn_old',
    });

    const tools = new ToolRegistry();
    tools.register({
      name: 'read_file',
      group: 'core',
      description: 'Read a file',
      parameters: { type: 'object', properties: { path: { type: 'string' } } },
      handler: async () => 'content',
    });

    let capturedFinalizeMsgs = null;
    let callCount = 0;
    const llm = {
      async chatRetry(msgs, specs) {
        callCount += 1;
        if (specs.length === 0) {
          capturedFinalizeMsgs = JSON.parse(JSON.stringify(msgs));
          return { text: '已依据现有信息完成诚实收尾。', toolCalls: [], usage: null };
        }
        return {
          text: '',
          toolCalls: [{ id: 'call_step_1', name: 'read_file', args: { path: 'b.txt' } }],
          usage: null,
        };
      },
    };

    const loop = new AgentLoop({ store, llm, tools, config: { dataDir: dir } });
    const res = await loop.turn(sid, () => {}, { maxSteps: 1 });
    assert.equal(callCount, 2);
    assert.equal(res.text, '已依据现有信息完成诚实收尾。');
    assert.ok(Array.isArray(capturedFinalizeMsgs));

    // Verify every assistant tool_call id is immediately followed by matching role=tool message
    for (let i = 0; i < capturedFinalizeMsgs.length; i += 1) {
      const m = capturedFinalizeMsgs[i];
      if (m.role === 'assistant' && Array.isArray(m.tool_calls) && m.tool_calls.length > 0) {
        const expectedIds = new Set(m.tool_calls.map((c) => c.id));
        const seenIds = new Set();
        let j = i + 1;
        while (j < capturedFinalizeMsgs.length && capturedFinalizeMsgs[j].role === 'tool') {
          seenIds.add(capturedFinalizeMsgs[j].tool_call_id);
          j += 1;
        }
        for (const id of expectedIds) {
          assert.ok(seenIds.has(id), `missing tool result for ${id}`);
        }
      }
    }
    loop.dispose();
  } finally {
    rmDirSafe(dir);
  }
});
