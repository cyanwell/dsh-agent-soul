// test/v4-w6-task-run-checkpoint.test.mjs
// Comprehensive tests for run-store, checkpoint, cold-start reconciliation, and task-run.

import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import {
  appendJournalRecordSync,
  createRunStore,
} from '../src/harness/run-store.mjs';
import {
  createCheckpoint,
  loadLatestValidCheckpoint,
  reconcileOnColdStart,
  repairTruncatedJournal,
  verifyCheckpoint,
} from '../src/harness/checkpoint.mjs';
import {
  createTaskRunManager,
  isSuccessfulRun,
  RUN_STATUS,
  STOP_REASONS,
} from '../src/harness/task-run.mjs';
import { createTaskWatchdog } from '../src/harness/watchdog.mjs';

function makeTempDir(prefix = 'w6-harness-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

// ============================================================================
// 1. run-store.mjs (SQLite WAL + synchronous=FULL + 乐观锁 + 持久化)
// ============================================================================

test('run-store: 磁盘 SQLite WAL + synchronous=FULL 跨重启完整持久化与乐观锁校验', () => {
  const dir = makeTempDir();
  const dbPath = path.join(dir, 'harness.sqlite');
  try {
    const store1 = createRunStore({ dbPath, journalDir: path.join(dir, 'journals') });
    const syncMode = store1.db.prepare('PRAGMA synchronous').get().synchronous;
    assert.equal(syncMode, 2, '磁盘库必须开启 PRAGMA synchronous = FULL (2)');

    const run = store1.createRun({
      runId: 'run-persist-1',
      goal: 'verify durable persistence',
      status: 'queued',
      steps: [
        { stepId: 's1', title: 'Read config' },
        { stepId: 's2', title: 'Patch module' },
      ],
    });
    assert.equal(run.revision, 1);

    // Optimistic lock conflict test
    assert.throws(
      () => store1.updateRun('run-persist-1', { status: 'running' }, { expectedRevision: 99 }),
      (err) => err.code === 'REVISION_CONFLICT',
    );

    const { run: updated } = store1.updateRun(
      'run-persist-1',
      { status: 'running' },
      { expectedRevision: 1, eventType: 'run.started' },
    );
    assert.equal(updated.revision, 2);

    // Record tool execution intent & outcome; terminal outcome resists late overwrite
    store1.recordToolIntent({
      execKey: 'exec-abc',
      runId: 'run-persist-1',
      toolName: 'write_file',
      effect: 'write',
      preHash: 'hash-before',
      expectedPostHash: 'hash-after',
    });
    const out1 = store1.recordToolOutcome('exec-abc', { phase: 'timed_out', ok: false, error: { code: 'TIMEOUT' } });
    assert.equal(out1.updated, true);
    const outLate = store1.recordToolOutcome('exec-abc', { phase: 'completed', ok: true });
    assert.equal(outLate.updated, false);
    assert.equal(outLate.reason, 'already_terminal');

    // Atomic snapshot write leaves no temp files behind
    const snapPath = path.join(dir, 'snap.json');
    store1.writeAtomicSnapshot(snapPath, 'run-persist-1');
    const filesInDir = fs.readdirSync(dir);
    assert.equal(filesInDir.some((f) => f.includes('.tmp.')), false);
    store1.close();

    // Cold reopen from disk
    const store2 = createRunStore({ dbPath });
    const reopened = store2.getRun('run-persist-1');
    assert.equal(reopened.status, 'running');
    assert.equal(reopened.revision, 2);
    assert.equal(store2.getSteps('run-persist-1').length, 2);
    assert.equal(store2.getToolExecution('exec-abc').phase, 'timed_out');
    store2.close();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ============================================================================
// 2. checkpoint.mjs (SHA-256 校验、脱敏、留存 3 份、损坏回退、尾帧截断、冷启动对账)
// ============================================================================

test('checkpoint: SHA-256 校验、敏感/推理字段剥离、保留最近 3 份以及损坏自动回退前一个有效检查点', () => {
  const store = createRunStore({ dbPath: ':memory:' });
  store.createRun({
    runId: 'run-cp',
    status: 'running',
    goal: 'test checkpoints',
    metadata: {
      note: 'safe metadata',
      reasoning_content: 'internal chain of thought should never be persisted',
      apiKey: 'mock-secret-placeholder-value',
    },
  });

  // Create 5 checkpoints -> only latest 3 valid checkpoints retained
  const createdIds = [];
  for (let i = 1; i <= 5; i += 1) {
    store.appendEvent('run-cp', 'step.tick', { tick: i });
    const { checkpoint } = createCheckpoint(store, 'run-cp', { reason: `cp-${i}`, keepCount: 3 });
    createdIds.push(checkpoint.checkpointId);
  }

  const allCps = store.listCheckpoints('run-cp', { validOnly: true });
  assert.equal(allCps.length, 3, '默认仅保留最近 3 个有效检查点');
  assert.equal(allCps[0].checkpointId, createdIds[4]);

  // Verify sensitive/reasoning fields were stripped
  const parsedNewest = JSON.parse(allCps[0].stateJson);
  assert.equal(parsedNewest.run.metadata.note, 'safe metadata');
  assert.equal(parsedNewest.run.metadata.reasoning_content, undefined);
  assert.equal(parsedNewest.run.metadata.apiKey, undefined);
  assert.equal(verifyCheckpoint(allCps[0]).valid, true);

  // Corrupt the newest checkpoint directly in DB -> loadLatestValidCheckpoint rolls back to previous valid
  store.db.prepare('UPDATE run_checkpoints SET state_json = ? WHERE checkpoint_id = ?').run(
    allCps[0].stateJson.replace('safe metadata', 'TAMPERED'),
    allCps[0].checkpointId,
  );

  const loaded = loadLatestValidCheckpoint(store, 'run-cp');
  assert.equal(loaded.checkpoint.checkpointId, createdIds[3], '最新检查点校验失败必须自动回退到前一个有效检查点');
  assert.equal(loaded.rolledBackCount, 1);
  assert.deepEqual(loaded.invalidCheckpointIds, [createdIds[4]]);
  store.close();
});

test('checkpoint: 损坏尾帧 JSONL 事务日志自动截断修复，保留全部有效前缀帧', () => {
  const dir = makeTempDir('w6-journal-');
  const journalPath = path.join(dir, 'run-tail.journal.jsonl');
  try {
    appendJournalRecordSync(journalPath, { seq: 1, eventType: 'run.created' });
    appendJournalRecordSync(journalPath, { seq: 2, eventType: 'run.started' });
    const goodSize = fs.statSync(journalPath).size;

    // Simulate power-loss half-written tail frame
    fs.appendFileSync(journalPath, '{"seq":3,"eventType":"tool.intent","partial":tru', 'utf8');
    assert.ok(fs.statSync(journalPath).size > goodSize);

    const repair = repairTruncatedJournal(journalPath);
    assert.equal(repair.repaired, true);
    assert.equal(repair.validLines, 2);
    assert.ok(repair.truncatedBytes > 0);
    assert.equal(repair.corruptMiddleLines.length, 0);
    assert.equal(fs.statSync(journalPath).size, goodSize, '截断后文件长度应严格回到最后合法帧边界');

    // Second pass should be clean no-op
    const verifyPass = repairTruncatedJournal(journalPath);
    assert.equal(verifyPass.repaired, false);
    assert.equal(verifyPass.validLines, 2);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('checkpoint: 冷启动对账覆盖只读重放、写入哈希补记成功、未确认外部操作禁止盲目重试并阻塞、恢复 Watchdog 与投影补齐', async () => {
  const store = createRunStore({ dbPath: ':memory:' });
  store.createRun({ runId: 'run-reconcile', status: 'running', goal: 'cold start reconcile' });
  createCheckpoint(store, 'run-reconcile', { reason: 'pre-crash' });

  // 1. In-flight read tool -> REPLAY_SAFE
  store.recordToolIntent({
    execKey: 'ek-read',
    runId: 'run-reconcile',
    toolName: 'read_file',
    effect: 'read',
  });
  store.markToolRunning('ek-read');

  // 2. Write tool interrupted after disk write succeeded -> COMMIT_OBSERVED_SUCCESS
  store.recordToolIntent({
    execKey: 'ek-write-done',
    runId: 'run-reconcile',
    toolName: 'write_file',
    effect: 'write',
    preHash: 'h-old',
    expectedPostHash: 'h-new',
  });
  store.markToolRunning('ek-write-done');

  // 3. Write tool interrupted before disk write -> CONDITIONAL_RETRY
  store.recordToolIntent({
    execKey: 'ek-write-untouched',
    runId: 'run-reconcile',
    toolName: 'write_file',
    effect: 'write',
    preHash: 'h-before-2',
    expectedPostHash: 'h-after-2',
  });

  // 4. External network call with unknown remote status -> BLOCKED_OUTCOME_UNKNOWN (no blind retry!)
  store.recordToolIntent({
    execKey: 'ek-net-unknown',
    runId: 'run-reconcile',
    toolName: 'git_push',
    effect: 'network',
  });
  store.markToolRunning('ek-net-unknown');

  // 5. Already-completed tool missing SessionStore projection
  store.recordToolIntent({
    execKey: 'ek-unprojected',
    runId: 'run-reconcile',
    toolName: 'grep',
    effect: 'read',
  });
  store.recordToolOutcome('ek-unprojected', { phase: 'completed', ok: true, result: { content: 'hits' } });

  // 6. Frozen error counter persisted before crash
  const wdBefore = createTaskWatchdog({ store, runId: 'run-reconcile', repeatFailureThreshold: 2 });
  wdBefore.recordToolFailure({ toolName: 'edit_file', args: { f: 'x.mjs' }, errorCode: 'ERR', errorHead: 'boom' });
  wdBefore.recordToolFailure({ toolName: 'edit_file', args: { f: 'x.mjs' }, errorCode: 'ERR', errorHead: 'boom' });

  // Cold-start reconciliation with fresh watchdog instance
  const wdAfter = createTaskWatchdog({ store, runId: 'run-reconcile', repeatFailureThreshold: 2 });
  const projectedKeys = [];

  const report = await reconcileOnColdStart(store, 'run-reconcile', {
    watchdog: wdAfter,
    hashFile: async (ex) => {
      if (ex.execKey === 'ek-write-done') return 'h-new';
      if (ex.execKey === 'ek-write-untouched') return 'h-before-2';
      return null;
    },
    queryExternalStatus: async () => null, // remote outcome unknown
    onProject: async (ex) => {
      projectedKeys.push(ex.execKey);
      return { seq: 100 };
    },
  });

  assert.equal(report.ok, false, '存在未确认外部副作用时应阻塞');
  assert.equal(report.nextStatus, 'blocked');
  assert.equal(report.blockedReasons.length, 1);

  const byKey = new Map(report.actions.map((a) => [a.execKey, a.action]));
  assert.equal(byKey.get('ek-read'), 'REPLAY_SAFE');
  assert.equal(byKey.get('ek-write-done'), 'COMMIT_OBSERVED_SUCCESS');
  assert.equal(byKey.get('ek-write-untouched'), 'CONDITIONAL_RETRY');
  assert.equal(byKey.get('ek-net-unknown'), 'BLOCKED_OUTCOME_UNKNOWN');

  assert.equal(store.getToolExecution('ek-write-done').phase, 'completed');
  assert.equal(store.getToolExecution('ek-net-unknown').phase, 'outcome_unknown');

  // Watchdog restored frozen failure state across restart!
  assert.equal(
    wdAfter.beforeToolCall({ toolName: 'edit_file', args: { f: 'x.mjs' } }).allow,
    false,
    '重启后已冻结的失败操作仍须保持冻结',
  );

  // Missed projections backfilled idempotently (ek-unprojected + newly reconciled ek-write-done + ek-net-unknown)
  assert.ok(projectedKeys.includes('ek-unprojected'));
  assert.ok(projectedKeys.includes('ek-write-done'));

  // Re-running reconciliation with same file hash probe should NOT project already-projected records again
  const secondProjected = [];
  await reconcileOnColdStart(store, 'run-reconcile', {
    hashFile: async (ex) => {
      if (ex.execKey === 'ek-write-done') return 'h-new';
      if (ex.execKey === 'ek-write-untouched') return 'h-before-2';
      return null;
    },
    onProject: async (ex) => {
      secondProjected.push(ex.execKey);
      return { seq: 101 };
    },
  });
  assert.equal(secondProjected.length, 0, '幂等投影绝不重复追加');
  store.close();
});

// ============================================================================
// 3. task-run.mjs (状态机、暂停/续跑、每 5 步检查点、父子预算继承、级联取消、事件订阅)
// ============================================================================

test('task-run: 状态机转换、非 completed 停止原因不计入成功、暂停自动建点与乐观锁续跑', async () => {
  const store = createRunStore({ dbPath: ':memory:' });
  const mgr = createTaskRunManager({ store, checkpointEverySteps: 5 });

  // Start in queued then transition to running
  const queued = mgr.startRun({
    runId: 'run-sm',
    goal: 'implement feature',
    autoStart: false,
    steps: [
      { stepId: 's1', title: 'step 1' },
      { stepId: 's2', title: 'step 2' },
      { stepId: 's3', title: 'step 3' },
      { stepId: 's4', title: 'step 4' },
      { stepId: 's5', title: 'step 5' },
    ],
  });
  assert.equal(queued.status, RUN_STATUS.QUEUED);
  assert.equal(isSuccessfulRun(queued), false);

  const running = mgr.transition('run-sm', RUN_STATUS.RUNNING);
  assert.equal(running.status, RUN_STATUS.RUNNING);
  const sigBeforePause = mgr.getSignal('run-sm');
  assert.equal(sigBeforePause.aborted, false);

  // Completing 5 steps triggers automatic periodic checkpoint
  for (let i = 1; i <= 5; i += 1) {
    mgr.startStep('run-sm', `s${i}`, 'agent-1');
    const res = mgr.completeStep('run-sm', `s${i}`, { evidence: { passed: true } });
    if (i < 5) assert.equal(res.checkpoint, null);
    else assert.ok(res.checkpoint !== null, '每满 5 个完成步骤应自动生成完整检查点');
  }

  // Pause aborts live signal & creates checkpoint
  const paused = mgr.pauseRun('run-sm', 'waiting_for_review');
  assert.equal(paused.status, RUN_STATUS.PAUSED);
  assert.equal(sigBeforePause.aborted, true);
  assert.ok(paused.checkpoint);

  // Resume with wrong expectedRevision fails with REVISION_CONFLICT
  await assert.rejects(
    () => mgr.resumeRun('run-sm', paused.revision - 1),
    (err) => err.code === 'REVISION_CONFLICT',
  );

  // Resume with exact revision moves recovering -> running and bumps leaseEpoch
  const resumed = await mgr.resumeRun('run-sm', paused.revision);
  assert.equal(resumed.status, RUN_STATUS.RUNNING);
  assert.equal(resumed.leaseEpoch, 2);
  assert.equal(mgr.getSignal('run-sm').aborted, false);

  // Complete -> only completed counts as success
  const done = mgr.completeRun('run-sm', 'all green');
  assert.equal(done.status, RUN_STATUS.COMPLETED);
  assert.equal(isSuccessfulRun(done), true);

  // Terminal run rejects further transitions
  assert.throws(
    () => mgr.transition('run-sm', RUN_STATUS.RUNNING),
    (err) => err.code === 'INVALID_TRANSITION',
  );

  // Non-completed stop reasons (step_limit / loop_guard / timeout) NEVER count as success
  const failedRun = mgr.startRun({ runId: 'run-limit', goal: 'hit limit' });
  const failed = mgr.failRun(failedRun.runId, STOP_REASONS.STEP_LIMIT, 'reached max steps');
  assert.equal(failed.status, RUN_STATUS.FAILED);
  assert.equal(failed.stopReason, STOP_REASONS.STEP_LIMIT);
  assert.equal(isSuccessfulRun(failed), false);
  store.close();
});

test('task-run: 父子任务预算单调继承、消耗向上冒泡与级联取消（cascade=true）', () => {
  const store = createRunStore({ dbPath: ':memory:' });
  const mgr = createTaskRunManager({ store });

  const parent = mgr.startRun({
    runId: 'parent-1',
    goal: 'parent orchestration',
    budget: { maxSteps: 10, maxToolCalls: 20, maxTokens: 10_000 },
    policy: { allowedEffects: ['read', 'write'], allowExec: false },
  });

  // Parent uses 4 steps before spawning child -> remaining maxSteps = 6
  const c1 = mgr.consumeBudget(parent.runId, { steps: 4, toolCalls: 5 });
  assert.equal(c1.ok, true);

  // Child asks for maxSteps=100, allowExec=true -> attenuated to parent remaining (6) and allowExec=false!
  const child = mgr.startRun({
    runId: 'child-1',
    parentRunId: parent.runId,
    goal: 'child worker',
    budget: { maxSteps: 100, maxToolCalls: 8 },
    policy: { allowedEffects: ['read', 'write', 'exec'], allowExec: true },
  });
  assert.equal(child.budget.maxSteps, 6, '子任务预算不得超过父任务剩余预算');
  assert.equal(child.budget.maxToolCalls, 8, '子任务更小的预算应保留');
  assert.equal(child.policy.allowExec, false, '子任务权限不得突破父任务权限交集');

  // Grandchild under child
  const grandchild = mgr.startRun({
    runId: 'grandchild-1',
    parentRunId: child.runId,
    goal: 'grandchild worker',
  });
  const childSignal = mgr.getSignal(child.runId);
  const grandSignal = mgr.getSignal(grandchild.runId);

  // Grandchild budget consumption rolls up to child and parent
  const c2 = mgr.consumeBudget(grandchild.runId, { steps: 3, toolCalls: 4 });
  assert.equal(c2.ok, true);
  assert.equal(mgr.getRunSnapshot(parent.runId).usage.steps, 7);
  assert.equal(mgr.getRunSnapshot(child.runId).usage.steps, 3);

  // Exceeding child toolCalls limit triggers budget violation
  const c3 = mgr.consumeBudget(child.runId, { toolCalls: 6 });
  assert.equal(c3.ok, false);
  assert.equal(c3.stopReason, STOP_REASONS.BUDGET_EXHAUSTED);

  // Cascade abort on parent cancels child and grandchild and fires their AbortSignals
  const aborted = mgr.abortRun(parent.runId, 'operator_stop', { cascade: true });
  assert.equal(aborted.status, RUN_STATUS.CANCELLED);
  assert.deepEqual(aborted.cancelledDescendants.sort(), ['child-1', 'grandchild-1']);
  assert.equal(mgr.getRunSnapshot(child.runId).status, RUN_STATUS.CANCELLED);
  assert.equal(mgr.getRunSnapshot(child.runId).stopReason, STOP_REASONS.PARENT_CANCELLED);
  assert.equal(mgr.getRunSnapshot(grandchild.runId).status, RUN_STATUS.CANCELLED);
  assert.equal(childSignal.aborted, true);
  assert.equal(grandSignal.aborted, true);
  store.close();
});

test('task-run: subscribeRun(runId, afterSeq) 重放历史事件并实时推送至终态', async () => {
  const store = createRunStore({ dbPath: ':memory:' });
  const mgr = createTaskRunManager({ store });

  mgr.startRun({ runId: 'run-sub', goal: 'stream events' });

  const received = [];
  const consumer = (async () => {
    for await (const ev of mgr.subscribeRun('run-sub', 0)) {
      received.push(ev.eventType);
    }
  })();

  await new Promise((r) => setTimeout(r, 20));
  mgr.transition('run-sub', RUN_STATUS.VERIFYING);
  mgr.completeRun('run-sub', 'done');

  await consumer;
  assert.ok(received.includes('run.created'));
  assert.ok(received.includes('run.started'));
  assert.ok(received.includes('run.verifying'));
  assert.ok(received.includes('run.completed'));
  store.close();
});
