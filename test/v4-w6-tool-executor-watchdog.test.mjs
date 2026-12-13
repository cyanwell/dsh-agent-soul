// test/v4-w6-tool-executor-watchdog.test.mjs
// Comprehensive tests for child-process, tool-policy, tool-executor, and watchdog.

import assert from 'node:assert/strict';
import test from 'node:test';
import {
  createChildProcessManager,
  runChildProcess,
} from '../src/harness/child-process.mjs';
import {
  classifyTool,
  DEFAULT_POLICY,
  evaluateToolPolicy,
  intersectPermissions,
  isConcurrencyEligible,
  partitionToolBatch,
  TOOL_EFFECTS,
} from '../src/harness/tool-policy.mjs';
import {
  computeChildExecKey,
  computeExecKey,
  createToolExecutor,
  normalizeToolOutcome,
} from '../src/harness/tool-executor.mjs';
import {
  computeFailureFingerprint,
  createTaskWatchdog,
} from '../src/harness/watchdog.mjs';
import { createRunStore } from '../src/harness/run-store.mjs';

function isPidAlive(pid) {
  if (!Number.isInteger(pid) || pid <= 0) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (err) {
    return Boolean(err && err.code === 'EPERM');
  }
}

// ============================================================================
// 1. child-process.mjs
// ============================================================================

test('child-process: 正常退出 ok=true，非零退出码归一化为 ok=false', async () => {
  const okRes = await runChildProcess(process.execPath, ['-e', 'process.stdout.write("hello-w6")']);
  assert.equal(okRes.ok, true);
  assert.equal(okRes.exitCode, 0);
  assert.equal(okRes.stdout, 'hello-w6');
  assert.equal(okRes.timedOut, false);
  assert.equal(okRes.aborted, false);

  const failRes = await runChildProcess(process.execPath, ['-e', 'process.stderr.write("bad"); process.exit(7)']);
  assert.equal(failRes.ok, false);
  assert.equal(failRes.exitCode, 7);
  assert.equal(failRes.errorCode, 'NON_ZERO_EXIT');
  assert.match(failRes.stderr, /bad/);
});

test('child-process: 有界输出上限截断且记录总字节数，防 OOM', async () => {
  const res = await runChildProcess(
    process.execPath,
    ['-e', 'process.stdout.write("A".repeat(4096))'],
    { maxStdoutBytes: 256 },
  );
  assert.equal(res.ok, true);
  assert.equal(res.stdoutTruncated, true);
  assert.equal(res.totalStdoutBytes, 4096);
  assert.ok(Buffer.byteLength(res.stdout, 'utf8') < 512, '保留输出必须严格有界');
  assert.match(res.stdout, /output truncated/);
});

test('child-process: AbortSignal 取消干净终止整个进程树（含孙进程），零孤儿进程泄漏', async () => {
  const manager = createChildProcessManager();
  const ac = new AbortController();
  let childPid = null;

  const script = [
    'const { spawn } = require("node:child_process");',
    'const sub = spawn(process.execPath, ["-e", "setInterval(() => {}, 1000)"], { stdio: "ignore" });',
    'process.stdout.write("SUBPID:" + sub.pid + "\\n");',
    'setInterval(() => {}, 1000);',
  ].join('');

  const runPromise = manager.run(process.execPath, ['-e', script], {
    signal: ac.signal,
    killGraceMs: 150,
    timeoutMs: 15_000,
    onStdout: (chunk) => {
      const m = chunk.toString('utf8').match(/SUBPID:(\d+)/);
      if (m && !childPid) {
        childPid = Number(m[1]);
        ac.abort('test_tree_cancel');
      }
    },
  });

  const res = await runPromise;
  assert.equal(res.ok, false);
  assert.equal(res.aborted, true);
  assert.equal(res.errorCode, 'ABORTED');
  assert.equal(manager.activeCount, 0, '活动进程表应清空');
  assert.ok(Number.isInteger(childPid) && childPid > 0, '应已捕获孙进程 PID');

  // Give OS a tiny tick to finalize exit status
  await new Promise((r) => setTimeout(r, 150));
  assert.equal(isPidAlive(res.pid), false, '父子进程必须已终止');
  assert.equal(isPidAlive(childPid), false, '孙进程必须随进程树一起终止，零孤儿进程');
});

// ============================================================================
// 2. tool-policy.mjs
// ============================================================================

test('tool-policy: 五类副作用分类与未知工具 fail-closed（绝不静默放行）', () => {
  assert.equal(classifyTool('read_file').effect, TOOL_EFFECTS.READ);
  assert.equal(classifyTool('write_file').effect, TOOL_EFFECTS.WRITE);
  assert.equal(classifyTool('run_command').effect, TOOL_EFFECTS.EXEC);
  assert.equal(classifyTool('fetch_url').effect, TOOL_EFFECTS.NETWORK);
  assert.equal(classifyTool('delete_file').effect, TOOL_EFFECTS.DESTRUCTIVE);

  const unknownCls = classifyTool('mystery_unregistered_tool');
  assert.equal(unknownCls.isUnknown, true);
  assert.equal(unknownCls.effect, TOOL_EFFECTS.UNKNOWN);
  assert.equal(unknownCls.concurrentSafe, false);
  assert.equal(unknownCls.replaySafe, false);

  const evalDefault = evaluateToolPolicy('mystery_unregistered_tool', {}, DEFAULT_POLICY);
  assert.equal(evalDefault.allowed, false);
  assert.equal(evalDefault.decision, 'require_approval');
  assert.equal(evalDefault.code, 'POLICY_UNKNOWN_TOOL_APPROVAL_REQUIRED');

  const evalStrict = evaluateToolPolicy('mystery_unregistered_tool', {}, { ...DEFAULT_POLICY, strictDenyUnknown: true });
  assert.equal(evalStrict.allowed, false);
  assert.equal(evalStrict.decision, 'deny');
  assert.equal(evalStrict.code, 'POLICY_UNKNOWN_TOOL_DENIED');

  // Destructive tools require approval by default
  const evalDestructive = evaluateToolPolicy('delete_file', {}, DEFAULT_POLICY);
  assert.equal(evalDestructive.allowed, false);
  assert.equal(evalDestructive.decision, 'require_approval');
});

test('tool-policy: 权限交集单调收缩（子权限绝不能扩大父权限）', () => {
  const parent = {
    allowedEffects: ['read', 'write'],
    allowWrite: true,
    allowExec: false,
    allowNetwork: false,
    allowTools: ['read_file', 'grep', 'write_file'],
    denyTools: ['delete_file'],
    maxConcurrency: 4,
  };
  // Malicious/over-eager child tries to enable exec, network, unknown, higher concurrency, extra tools
  const childAttempt = {
    allowedEffects: ['read', 'write', 'exec', 'network', 'destructive'],
    allowWrite: false, // narrows write -> false
    allowExec: true,
    allowNetwork: true,
    allowUnknown: true,
    allowTools: ['read_file', 'run_command', 'write_file'],
    denyTools: ['grep'],
    maxConcurrency: 32,
  };

  const eff = intersectPermissions(parent, childAttempt);
  assert.equal(eff.allowWrite, false, '子策略关闭 write 必须生效');
  assert.equal(eff.allowExec, false, '子策略不能重新开启父禁用的 exec');
  assert.equal(eff.allowNetwork, false, '子策略不能重新开启父禁用的 network');
  assert.equal(eff.allowUnknown, false, '子策略不能开启未知工具静默放行');
  assert.equal(eff.maxConcurrency, 4, '并发上限必须取交集最小值');
  assert.deepEqual(eff.allowTools, ['read_file', 'write_file']);
  assert.ok(eff.denyTools.includes('delete_file') && eff.denyTools.includes('grep'));

  assert.equal(evaluateToolPolicy('read_file', {}, eff).allowed, true);
  assert.equal(evaluateToolPolicy('write_file', {}, eff).allowed, false);
  assert.equal(evaluateToolPolicy('grep', {}, eff).allowed, false);
  assert.equal(evaluateToolPolicy('run_command', {}, eff).allowed, false);
});

test('tool-policy: 并发安全资格与混合读写批次保序切分', () => {
  assert.equal(isConcurrencyEligible('read_file'), true);
  assert.equal(isConcurrencyEligible('grep'), true);
  assert.equal(isConcurrencyEligible('write_file'), false);
  assert.equal(isConcurrencyEligible('run_command'), false);
  assert.equal(isConcurrencyEligible('unknown_tool'), false);

  const waves = partitionToolBatch([
    { name: 'read_file', args: { path: 'a.mjs' } },
    { name: 'grep', args: { q: 'x' } },
    { name: 'write_file', args: { path: 'b.mjs' } },
    { name: 'read_file', args: { path: 'c.mjs' } },
    { name: 'read_file', args: { path: 'd.mjs' } },
    { name: 'read_file', args: { path: 'e.mjs' } },
  ], { maxConcurrency: 2 });

  assert.equal(waves.length, 4);
  assert.equal(waves[0].mode, 'parallel');
  assert.deepEqual(waves[0].items.map((x) => x.index), [0, 1]);
  assert.equal(waves[1].mode, 'serial');
  assert.deepEqual(waves[1].items.map((x) => x.index), [2]);
  assert.equal(waves[2].mode, 'parallel');
  assert.deepEqual(waves[2].items.map((x) => x.index), [3, 4]);
  assert.equal(waves[3].mode, 'parallel');
  assert.deepEqual(waves[3].items.map((x) => x.index), [5]);
});

// ============================================================================
// 3. tool-executor.mjs (GPT 审计 3 大暗坑验证)
// ============================================================================

test('tool-executor 暗坑 #1: 内层 {ok:false} / 非零 exitCode / isError / JSON 字符串一律归一化为 ok:false', async () => {
  assert.equal(normalizeToolOutcome({ ok: false, error: 'inner fail' }).ok, false);
  assert.equal(normalizeToolOutcome({ success: false, message: 'nope' }).ok, false);
  assert.equal(normalizeToolOutcome({ isError: true, error: 'mcp err' }).ok, false);
  assert.equal(normalizeToolOutcome({ exitCode: 2, stderr: 'syntax error' }).ok, false);
  assert.equal(normalizeToolOutcome('{"ok":false,"error":"json wrapped"}').ok, false);
  assert.equal(normalizeToolOutcome({ ok: true, exitCode: 0, stdout: 'clean' }).ok, true);

  const executor = createToolExecutor();
  executor.register({
    name: 'read_file',
    effect: 'read',
    handler: async (args) => {
      if (args.mode === 'inner_false') return { ok: false, error: 'ENOENT: missing' };
      if (args.mode === 'nonzero_exit') return { exitCode: 1, stderr: 'command failed' };
      if (args.mode === 'json_false') return JSON.stringify({ ok: false, error: 'wrapped fail' });
      return { ok: true, content: 'good' };
    },
  });

  const r1 = await executor.execute('read_file', { mode: 'inner_false' }, { runId: 'r1', turnId: 't1', step: 1, callId: 'c1' });
  assert.equal(r1.ok, false);
  assert.equal(r1.phase, 'failed');
  assert.match(r1.error, /ENOENT/);

  const r2 = await executor.execute('read_file', { mode: 'nonzero_exit' }, { runId: 'r1', turnId: 't1', step: 2, callId: 'c2' });
  assert.equal(r2.ok, false);
  assert.equal(r2.exitCode, 1);
  assert.equal(r2.errorCode, 'NON_ZERO_EXIT');

  const r3 = await executor.execute('read_file', { mode: 'json_false' }, { runId: 'r1', turnId: 't1', step: 3, callId: 'c3' });
  assert.equal(r3.ok, false);
  assert.match(r3.error, /wrapped fail/);
});

test('tool-executor 暗坑 #2: 超时触发 AbortSignal 并阻断迟到结果污染 RunStore 与回调', async () => {
  const store = createRunStore({ dbPath: ':memory:' });
  store.createRun({ runId: 'run-late', status: 'running' });

  const projected = [];
  let observedSignalAborted = false;
  let resolveLateHandler;

  const executor = createToolExecutor({
    runStore: store,
    onProject: (receipt) => { projected.push(receipt); },
  });

  executor.register({
    name: 'read_file',
    effect: 'read',
    handler: async (_args, ctx) => {
      ctx.signal.addEventListener('abort', () => { observedSignalAborted = true; });
      // Handler stubbornly ignores AbortSignal and resolves later!
      return new Promise((resolve) => {
        resolveLateHandler = () => resolve({ ok: true, content: 'LATE_POISON_DATA' });
      });
    },
  });

  const receipt = await executor.execute(
    'read_file',
    { path: 'slow.txt' },
    { runId: 'run-late', turnId: 't1', step: 1, callId: 'c1', timeoutMs: 40 },
  );

  assert.equal(receipt.ok, false);
  assert.equal(receipt.timedOut, true);
  assert.equal(receipt.phase, 'timed_out');
  assert.equal(observedSignalAborted, true, '超时必须立刻触发 handler 收到的 AbortSignal');
  assert.equal(projected.length, 1);

  // Now let the rogue handler resolve AFTER timeout!
  resolveLateHandler();
  await new Promise((r) => setTimeout(r, 30));

  assert.equal(executor.lateSettlements.length, 1, '应记录并丢弃迟到 settlement');
  assert.equal(projected.length, 1, '迟到结果绝不能再次触发投影回调');

  const stored = store.getToolExecution(receipt.execKey);
  assert.equal(stored.phase, 'timed_out', 'RunStore 中的终态绝不能被迟到结果覆盖');
  assert.equal(stored.ok, false);
  store.close();
});

test('tool-executor 暗坑 #3: 稳定 execKey 防止跨轮复用同名 callId 覆写旧执行日志', async () => {
  const k1 = computeExecKey({ runId: 'r1', turnId: 'turn-1', step: 1, callId: 'call_1', attempt: 1 });
  const k2 = computeExecKey({ runId: 'r1', turnId: 'turn-2', step: 1, callId: 'call_1', attempt: 1 });
  const k3 = computeExecKey({ runId: 'r1', turnId: 'turn-1', step: 1, callId: 'call_1', attempt: 2 });
  assert.equal(k1.length, 64);
  assert.notEqual(k1, k2, '不同 turnId 复用同名 callId 必须产生不同 execKey');
  assert.notEqual(k1, k3, '不同 attempt 必须产生不同 execKey');
  assert.notEqual(computeChildExecKey(k1, 0), computeChildExecKey(k1, 1));

  const store = createRunStore({ dbPath: ':memory:' });
  store.createRun({ runId: 'run-reuse', status: 'running' });

  let invocations = 0;
  const executor = createToolExecutor({ runStore: store });
  executor.register({
    name: 'read_file',
    effect: 'read',
    handler: async (args) => {
      invocations += 1;
      return { ok: true, turn: args.turn, invocations };
    },
  });

  const turn1Res = await executor.execute(
    'read_file',
    { turn: 1 },
    { runId: 'run-reuse', turnId: 'turn-1', step: 1, callId: 'call_1', attempt: 1 },
  );
  const turn2Res = await executor.execute(
    'read_file',
    { turn: 2 },
    { runId: 'run-reuse', turnId: 'turn-2', step: 1, callId: 'call_1', attempt: 1 },
  );

  assert.notEqual(turn1Res.execKey, turn2Res.execKey);
  assert.equal(invocations, 2);

  // Re-executing exact same execKey hits idempotent store cache without re-running handler
  const replayRes = await executor.execute(
    'read_file',
    { turn: 1 },
    { runId: 'run-reuse', turnId: 'turn-1', step: 1, callId: 'call_1', attempt: 1 },
  );
  assert.equal(replayRes.replayedFromStore, true);
  assert.equal(invocations, 2);

  const allExecs = store.listToolExecutions('run-reuse');
  assert.equal(allExecs.length, 2, '两轮同名 callId 的记录必须同时完整保留');
  store.close();
});

// ============================================================================
// 4. watchdog.mjs + tool-executor 联合守卫
// ============================================================================

test('watchdog: 同类失败 2 次发出 PIVOT_REQUIRED 并冻结，第 3 次执行前拒绝（handler 不运行）', async () => {
  const fpA = computeFailureFingerprint({
    toolName: 'edit_file',
    args: { b: 2, a: 1, timestamp: 111 },
    errorCode: 'PATCH_MISMATCH',
    errorHead: 'Cannot find target block at 2026-12-13T03:00:00Z',
    workspaceHash: 'ws-abc',
  });
  const fpB = computeFailureFingerprint({
    toolName: 'edit_file',
    args: { a: 1, b: 2, timestamp: 999 },
    errorCode: 'patch_mismatch',
    errorHead: 'Cannot find target block at 2026-12-13T04:15:22Z',
    workspaceHash: 'ws-abc',
  });
  assert.equal(fpA, fpB, '键顺序与时间戳差异不应改变失败指纹');

  const events = [];
  const watchdog = createTaskWatchdog({
    repeatFailureThreshold: 2,
    onEvent: (ev) => events.push(ev),
  });

  let handlerCalls = 0;
  const executor = createToolExecutor({ watchdog });
  executor.register({
    name: 'edit_file',
    effect: 'write',
    handler: async () => {
      handlerCalls += 1;
      return { ok: false, errorCode: 'PATCH_MISMATCH', error: 'target block not found' };
    },
  });

  const baseCtx = { runId: 'r-wd', turnId: 't1', workspaceHash: 'ws-1' };

  // 1st failure: allowed 1 retry
  const r1 = await executor.execute('edit_file', { file: 'a.mjs' }, { ...baseCtx, step: 1, callId: 'c1' });
  assert.equal(r1.ok, false);
  assert.equal(r1.watchdog.action, 'ALLOW_RETRY');
  assert.equal(r1.watchdog.pivotRequired, false);
  assert.equal(handlerCalls, 1);

  // 2nd identical failure: emits PIVOT_REQUIRED & freezes operation
  const r2 = await executor.execute('edit_file', { file: 'a.mjs' }, { ...baseCtx, step: 2, callId: 'c2' });
  assert.equal(r2.ok, false);
  assert.equal(r2.watchdog.action, 'PIVOT_REQUIRED');
  assert.equal(r2.watchdog.pivotRequired, true);
  assert.equal(r2.watchdog.frozen, true);
  assert.equal(handlerCalls, 2);
  assert.ok(events.some((e) => e.type === 'watchdog.pivot' && e.signal === 'PIVOT_REQUIRED'));

  // 3rd identical call: rejected BEFORE handler executes!
  const r3 = await executor.execute('edit_file', { file: 'a.mjs' }, { ...baseCtx, step: 3, callId: 'c3' });
  assert.equal(r3.ok, false);
  assert.equal(r3.denied, true);
  assert.equal(r3.errorCode, 'WATCHDOG_FROZEN_FAILURE');
  assert.equal(handlerCalls, 2, '第 3 次相同失败调用必须在执行前拦截，实际 handler 不得再次运行');

  // Transport 429 retries are isolated and never pollute business failure counters
  watchdog.recordTransportRetry({ provider: 'openai', statusCode: 429, attempt: 1 });
  watchdog.recordTransportRetry({ provider: 'openai', statusCode: 503, attempt: 2 });
  assert.equal(watchdog.getStats().transportRetryCount, 2);
  assert.equal(watchdog.getStats().trackedFingerprints, 1);
});

test('watchdog: 90s 无进展响亮告警、180s 强制停止；伪进展不重置计时，超时产出 4 步有序事件', () => {
  let fakeNow = 1_000_000;
  const events = [];
  let stopTriggered = false;

  const wd = createTaskWatchdog({
    now: () => fakeNow,
    noProgressWarnMs: 90_000,
    noProgressStopMs: 180_000,
    onEvent: (ev) => events.push(ev),
    onStop: () => { stopTriggered = true; },
  });

  // Heartbeat & duplicate_log do NOT count as real progress
  fakeNow += 50_000;
  assert.equal(wd.recordProgress({ kind: 'heartbeat' }).counted, false);
  assert.equal(wd.recordProgress({ kind: 'duplicate_log', summary: 'still waiting' }).counted, false);
  assert.equal(wd.checkHealth().status, 'healthy');

  // Reach 95s without real progress -> loud warning
  fakeNow += 45_000;
  const warnHealth = wd.checkHealth();
  assert.equal(warnHealth.status, 'warn');
  assert.equal(warnHealth.event.type, 'watchdog.stall_warning');

  // Real progress resets the stall timer
  assert.equal(wd.recordProgress({ kind: 'file_patched', summary: 'updated core' }).counted, true);
  assert.equal(wd.checkHealth().status, 'healthy');

  // Advance 185s with no progress -> hard stop
  fakeNow += 185_000;
  const stopHealth = wd.checkHealth();
  assert.equal(stopHealth.status, 'stop');
  assert.equal(stopHealth.stopReason, 'timeout');
  assert.equal(stopTriggered, true);
  assert.equal(wd.stopped, true);

  // Ordered DS7 timeout event sequence for side-effect vs clean cancellation
  const cleanReport = wd.reportTimeout({
    target: 'tool',
    toolName: 'read_file',
    execKey: 'ek-1',
    elapsedMs: 30_000,
    hasSideEffect: false,
    cancelledCleanly: true,
  });
  assert.deepEqual(
    cleanReport.events.map((e) => e.type),
    ['watchdog.timeout', 'tool.cancel_requested', 'tool.cancelled', 'run.recovering'],
  );

  const unknownReport = wd.reportTimeout({
    target: 'tool',
    toolName: 'git_push',
    execKey: 'ek-2',
    elapsedMs: 60_000,
    hasSideEffect: true,
    cancelledCleanly: false,
  });
  assert.deepEqual(
    unknownReport.events.map((e) => e.type),
    ['watchdog.timeout', 'tool.cancel_requested', 'tool.outcome_unknown', 'run.blocked'],
  );
});
