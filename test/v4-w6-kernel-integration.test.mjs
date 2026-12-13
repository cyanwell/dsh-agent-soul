// test/v4-w6-kernel-integration.test.mjs
// Wave 6 Harness v4.0 kernel integration tests:
//   - Audit Pitfall #1: ToolRegistry inner failure normalization -> outer ok:false
//   - Audit Pitfall #2: Timeout AbortSignal propagation + late settlement fence
//   - Audit Pitfall #3: 64-turn repeated call_1/call_2 -> 128/128 zero overwrite, 100% lossless lookup
//   - Watchdog 2-strike PIVOT_REQUIRED + 3rd-attempt pre-exec block inside AgentLoop
//   - TaskRunManager steps/checkpoints/abort + ToolPolicy + ProjectHooks inside AgentLoop
//   - builtin.mjs & jobs.mjs child-process integration (exit normalization + process-tree cleanup)
//   - Backwards compatibility for callers omitting Wave 6 options

import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

import { ToolRegistry } from '../src/tools/registry.mjs';
import {
  buildStableToolLogCallId,
  createInMemoryToolLogStub,
  createToolLogClient,
  isToolPtr,
} from '../src/tools/digest-protocol.mjs';
import { registerToolLogReadTool } from '../src/tools/tool-log-read.mjs';
import { registerBuiltins } from '../src/tools/builtin.mjs';
import { createJobManager, registerJobTools } from '../src/tools/jobs.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { createTaskWatchdog } from '../src/harness/watchdog.mjs';
import { createRunStore } from '../src/harness/run-store.mjs';
import { createTaskRunManager } from '../src/harness/task-run.mjs';
import { createProjectHooksEngine } from '../src/harness/project-hooks.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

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
// 1. Audit Pitfall #1: ToolRegistry inner failure normalization
// ============================================================================

test('Pitfall #1: ToolRegistry.execute 将内层失败形态统一归一化为外层 ok:false 并保留兼容字段', async () => {
  const reg = new ToolRegistry();
  reg.maxLogEntries = 5;

  reg.register({
    name: 'mock_norm',
    effect: 'read',
    handler: ({ mode }) => {
      if (mode === 'ok_false') return { ok: false, error: 'inner boom', code: 'E_INNER' };
      if (mode === 'success_false') return { success: false, message: 'not successful' };
      if (mode === 'is_error') return { isError: true, error: 'mcp error payload' };
      if (mode === 'nonzero_exit') return { exitCode: 2, stderr: 'syntax fail' };
      if (mode === 'json_false') return JSON.stringify({ ok: false, error: 'json wrapped failure' });
      return { ok: true, value: 42 };
    },
  });

  const r1 = await reg.execute('mock_norm', { mode: 'ok_false' });
  assert.equal(r1.ok, false);
  assert.equal(r1.error, 'inner boom');
  assert.equal(r1.errorCode, 'E_INNER');
  assert.deepEqual(JSON.parse(r1.content), { ok: false, error: 'inner boom', code: 'E_INNER' });
  assert.deepEqual(r1.rawResult, { ok: false, error: 'inner boom', code: 'E_INNER' });

  const r2 = await reg.execute('mock_norm', { mode: 'success_false' });
  assert.equal(r2.ok, false);
  assert.match(r2.error, /not successful/);

  const r3 = await reg.execute('mock_norm', { mode: 'is_error' });
  assert.equal(r3.ok, false);
  assert.match(r3.error, /mcp error payload/);

  const r4 = await reg.execute('mock_norm', { mode: 'nonzero_exit' });
  assert.equal(r4.ok, false);
  assert.equal(r4.exitCode, 2);
  assert.equal(r4.errorCode, 'NON_ZERO_EXIT');

  const r5 = await reg.execute('mock_norm', { mode: 'json_false' });
  assert.equal(r5.ok, false);
  assert.match(r5.error, /json wrapped failure/);
  assert.equal(JSON.parse(r5.content).ok, false);

  const r6 = await reg.execute('mock_norm', { mode: 'ok' });
  assert.equal(r6.ok, true);
  assert.equal(JSON.parse(r6.content).value, 42);

  // 有界环形日志缓冲区验证（DS7 W6-J）
  assert.equal(reg.log.length, 5, 'log 应严格遵守有界容量上限');
  assert.equal(reg.log[reg.log.length - 1].ok, true);
});

// ============================================================================
// 2. Audit Pitfall #2: Timeout AbortSignal + settled fence
// ============================================================================

test('Pitfall #2: ToolRegistry.execute 超时触发 AbortSignal 并通过 settled 栅栏阻断迟到结果污染', async () => {
  const reg = new ToolRegistry();
  let observedAbort = false;
  let releaseLate;

  reg.register({
    name: 'slow_tool',
    effect: 'read',
    timeoutMs: 40,
    handler: async (_args, ctx) => {
      assert.ok(ctx && ctx.signal instanceof AbortSignal, 'handler 必须收到有效 AbortSignal');
      ctx.signal.addEventListener('abort', () => { observedAbort = true; });
      return new Promise((resolve) => {
        releaseLate = () => resolve({ ok: true, poisoned: true });
      });
    },
  });

  const res = await reg.execute('slow_tool', {}, { sessionId: 's_timeout' });
  assert.equal(res.ok, false);
  assert.equal(res.timeout, true);
  assert.equal(res.errorCode, 'TIMEOUT');
  assert.equal(observedAbort, true, '超时必须立刻触发传给 handler 的 AbortSignal');
  assert.equal(reg.log.length, 1);
  assert.equal(reg.log[0].timeout, true);

  // 让顽固 handler 在超时后迟到返回
  releaseLate();
  await new Promise((r) => setTimeout(r, 30));

  assert.equal(reg.log.length, 1, '迟到返回绝不得再写入 log 或篡改已有终态');
  assert.equal(reg.lateSettlements.length, 1, '应记录被栅栏丢弃的迟到 settlement');
  assert.equal(reg.lateSettlements[0].name, 'slow_tool');

  // 外部 AbortSignal 立即中止
  const ac = new AbortController();
  ac.abort('caller_cancelled');
  const abortedRes = await reg.execute('slow_tool', {}, { signal: ac.signal });
  assert.equal(abortedRes.ok, false);
  assert.equal(abortedRes.aborted, true);
  assert.equal(abortedRes.timeout, false);
});

// ============================================================================
// 3. Audit Pitfall #3: 64-turn repeated call_1/call_2 -> 128/128 zero overwrite
// ============================================================================

test('Pitfall #3: 64 轮跨轮复用 call_1/call_2 实现 128/128 零覆写与 100% 无损历史回查 + turnId 统一', async (t) => {
  const dir = makeTmpDir('as-w6-64turns-');
  t.after(() => rmDir(dir));

  const stub = createInMemoryToolLogStub();
  assert.equal(stub.durable, false, '内存工具日志桩必须显式声明 durable:false');
  const toolLogClient = createToolLogClient({ getKernel: () => null, fallbackStub: stub });
  assert.equal(toolLogClient.durable, false);

  // 先测裸调用（不传 turnId/step）重复 10 次 call_1 也绝不覆写
  const barePtrs = [];
  for (let i = 1; i <= 10; i++) {
    const rec = await stub.put({
      sessionId: 's_bare',
      callId: 'call_1',
      toolName: 'read_file',
      ok: true,
      rawArgsJson: JSON.stringify({ n: i }),
      rawOutput: `BARE_UNIQUE_BODY_${i}`,
    });
    assert.equal(rec.ok, true);
    assert.equal(isToolPtr(rec.ptr), true);
    barePtrs.push(rec.ptr);
  }
  assert.equal(new Set(barePtrs).size, 10, '无作用域重复 call_1 写入必须生成 10 个唯一 ptr');
  for (let i = 1; i <= 10; i++) {
    const got = await stub.get({ ptr: barePtrs[i - 1] });
    assert.equal(got.ok, true);
    assert.equal(got.record.rawOutput, `BARE_UNIQUE_BODY_${i}`);
  }

  // 稳定复合键确定性检查
  const sk1 = buildStableToolLogCallId({ sessionId: 's1', turnId: 't1', step: 1, callId: 'call_1' });
  const sk2 = buildStableToolLogCallId({ sessionId: 's1', turnId: 't2', step: 1, callId: 'call_1' });
  assert.notEqual(sk1, sk2);

  // 真实 64 轮 AgentLoop 测试：每轮 2 个并行读取，刻意每轮都复用 call_1 与 call_2
  const store = new SessionStore(dir);
  const sid = store.create(dir, null, { id: 's_64_turns' }).id;
  const tools = new ToolRegistry();
  registerToolLogReadTool(tools, { getClient: () => toolLogClient, store });
  tools.register({
    name: 'read_file',
    effect: 'read',
    digest: { kind: 'file-read', targetArgs: ['path'], foldPolicy: 'turn-end' },
    handler: ({ path: p }) => {
      const filler = Array.from({ length: 18 }, (_, i) => `row_${i}=${p}`).join('\n');
      return `HEADER_${p}\n${filler}\nFOOTER_${p}`;
    },
  });

  let activeTurnNo = 0;
  let stepInTurn = 0;
  const mockLlm = {
    protocol: 'openai',
    async chatRetry() {
      stepInTurn += 1;
      if (stepInTurn === 1) {
        return {
          text: '',
          reasoning: '',
          toolCalls: [
            { id: 'call_1', name: 'read_file', args: { path: `/mock/ws/t${activeTurnNo}_a.mjs` } },
            { id: 'call_2', name: 'read_file', args: { path: `/mock/ws/t${activeTurnNo}_b.mjs` } },
          ],
        };
      }
      return { text: `turn ${activeTurnNo} ok`, reasoning: '', toolCalls: [] };
    },
  };

  const loop = new AgentLoop({
    store,
    llm: mockLlm,
    tools,
    config: { huanqi: { processGuard: false }, persona: { files: [] } },
  });
  loop.__toolLogClient = toolLogClient;

  for (let turnNo = 1; turnNo <= 64; turnNo++) {
    activeTurnNo = turnNo;
    stepInTurn = 0;
    const expectedTurnId = `runtime_turn_${turnNo}`;
    store.append(sid, FRAME.USER, { text: `Turn ${turnNo}` });
    const res = await loop.turn(sid, () => {}, { turnId: expectedTurnId, autoCompact: false });
    assert.equal(res.text, `turn ${turnNo} ok`);
  }

  const allFrames = store.load(sid).frames;
  const toolResultFrames = allFrames.filter((f) => f.type === FRAME.TOOL_RESULT);
  assert.equal(toolResultFrames.length, 128, '64 轮 × 2 次工具调用应产生 128 条 TOOL_RESULT 帧');

  // 校验所有 64 轮的 turnId 与调用方传入值 100% 一致
  const distinctTurnIds = new Set(toolResultFrames.map((f) => f.turnId));
  assert.equal(distinctTurnIds.size, 64);
  for (let turnNo = 1; turnNo <= 64; turnNo++) {
    assert.equal(distinctTurnIds.has(`runtime_turn_${turnNo}`), true);
  }

  // 校验所有 128 条 toolPtr 唯一且 100% 无损回查到各自原始输出
  const distinctPtrs = new Set(toolResultFrames.map((f) => f.toolPtr));
  assert.equal(distinctPtrs.size, 128, '128 次跨轮复用 call_1/call_2 必须生成 128 个唯一 toolPtr（0 覆写）');

  let losslessHits = 0;
  for (let idx = 0; idx < toolResultFrames.length; idx++) {
    const f = toolResultFrames[idx];
    const turnNo = Math.floor(idx / 2) + 1;
    const slot = idx % 2 === 0 ? 'a' : 'b';
    const expectedMarker = `HEADER_/mock/ws/t${turnNo}_${slot}.mjs`;
    assert.equal(isToolPtr(f.toolPtr), true);
    const got = await toolLogClient.get({ ptr: f.toolPtr });
    assert.equal(got.ok, true, `ptr ${f.toolPtr} 回查失败`);
    assert.ok(got.record.rawOutput.includes(expectedMarker), `轮次 ${turnNo}${slot} 回查错位`);
    losslessHits += 1;
  }
  assert.equal(losslessHits, 128, '128/128 历史指针回查必须 100% 准确无损');

  // 通过 tool_log_read 验证首轮和末轮都能无损读回
  const firstRead = await tools.execute('tool_log_read', { ptr: toolResultFrames[0].toolPtr, mode: 'slice', startLine: 1, limit: 2 });
  assert.equal(firstRead.ok, true);
  assert.match(firstRead.rawResult.text, /HEADER_\/mock\/ws\/t1_a\.mjs/);
  const lastRead = await tools.execute('tool_log_read', { ptr: toolResultFrames[127].toolPtr, mode: 'slice', startLine: 1, limit: 2 });
  assert.equal(lastRead.ok, true);
  assert.match(lastRead.rawResult.text, /HEADER_\/mock\/ws\/t64_b\.mjs/);
});

// ============================================================================
// 4. Watchdog 2-strike PIVOT_REQUIRED + 3rd-attempt pre-exec block in loop.mjs
// ============================================================================

test('Watchdog 集成进 AgentLoop: 连续 2 次相同失败注入 PIVOT_REQUIRED，第 3 次执行前阻断且不破坏前缀缓存', async (t) => {
  const dir = makeTmpDir('as-w6-watchdog-loop-');
  t.after(() => rmDir(dir));

  const store = new SessionStore(dir);
  const sid = store.create(dir, null, { id: 's_wd_loop' }).id;
  const tools = new ToolRegistry();

  let handlerRuns = 0;
  tools.register({
    name: 'edit_file',
    effect: 'write',
    digest: { kind: 'file-edit', targetArgs: ['path'], foldPolicy: 'turn-end' },
    handler: ({ path: p, anchor }) => {
      handlerRuns += 1;
      if (anchor === 'broken_anchor') {
        return { ok: false, errorCode: 'PATCH_MISMATCH', error: `anchor not found in ${p}` };
      }
      return { ok: true, path: p, replaced: 1 };
    },
  });

  const watchdogEvents = [];
  const watchdog = createTaskWatchdog({
    repeatFailureThreshold: 2,
    onEvent: (ev) => watchdogEvents.push(ev),
  });

  const capturedCalls = [];
  let llmStep = 0;
  const mockLlm = {
    protocol: 'openai',
    async chatRetry(messages, _specs, _onDelta, _retries, callOpts) {
      llmStep += 1;
      capturedCalls.push({
        step: llmStep,
        systemContent: messages[0] && messages[0].role === 'system' ? messages[0].content : '',
        runtimeTailText: callOpts && callOpts.runtimeTail ? callOpts.runtimeTail.text : '',
      });
      if (llmStep <= 3) {
        return {
          text: '',
          reasoning: '',
          toolCalls: [{ id: `c_bad_${llmStep}`, name: 'edit_file', args: { path: 'app.mjs', anchor: 'broken_anchor' } }],
        };
      }
      if (llmStep === 4) {
        // 收到 PIVOT_REQUIRED 后更换参数成功
        return {
          text: '',
          reasoning: '',
          toolCalls: [{ id: 'c_good_4', name: 'edit_file', args: { path: 'app.mjs', anchor: 'valid_anchor' } }],
        };
      }
      return { text: 'pivoted and succeeded', reasoning: '', toolCalls: [] };
    },
  };

  const loop = new AgentLoop({
    store,
    llm: mockLlm,
    tools,
    config: { huanqi: { processGuard: false }, persona: { files: [] } },
  });

  const loopEvents = [];
  store.append(sid, FRAME.USER, { text: '请修改 app.mjs' });
  const res = await loop.turn(sid, (ev) => loopEvents.push(ev), { watchdog });

  assert.equal(res.text, 'pivoted and succeeded');
  // 关键断言：前 2 次失败各执行 1 次，第 3 次相同调用被 Watchdog 执行前拦截（handler 不运行），第 4 次换参执行 1 次 -> 总计 3 次！
  assert.equal(handlerRuns, 3, '第 3 次相同失败调用必须在执行前被拦截，handler 只能运行 3 次而非 4 次');
  assert.ok(loopEvents.some((e) => e.kind === 'watchdog_pivot' && e.signal === 'PIVOT_REQUIRED'), '应发出 watchdog_pivot 事件');
  assert.ok(loopEvents.some((e) => e.kind === 'watchdog_blocked'), '第 3 次应发出 watchdog_blocked 事件');
  assert.ok(watchdogEvents.some((e) => e.type === 'watchdog.pivot'));
  assert.ok(watchdogEvents.some((e) => e.type === 'watchdog.rejected_frozen'));

  // 验证第 3 步请求的包尾注入了 PIVOT_REQUIRED，同时 system 正文 100% 逐字节稳定（保护 Prefix Cache）
  assert.match(capturedCalls[2].runtimeTailText, /PIVOT_REQUIRED/);
  assert.equal(capturedCalls[0].systemContent, capturedCalls[1].systemContent);
  assert.equal(capturedCalls[1].systemContent, capturedCalls[2].systemContent);

  // 验证落盘 TOOL_CALL 与 TOOL_RESULT 帧严格 1:1 配对
  const frames = store.load(sid).frames;
  const tcFrames = frames.filter((f) => f.type === FRAME.TOOL_CALL);
  const trFrames = frames.filter((f) => f.type === FRAME.TOOL_RESULT);
  assert.equal(tcFrames.length, 4);
  assert.equal(trFrames.length, 4);
  assert.deepEqual(tcFrames.map((f) => f.callId), trFrames.map((f) => f.callId));
});

// ============================================================================
// 5. TaskRunManager + ToolPolicy + ProjectHooks inside AgentLoop
// ============================================================================

test('TaskRunManager + ToolPolicy + ProjectHooks 集成进 AgentLoop（步骤/检查点/权限/钩子/AbortSignal）', async (t) => {
  const dir = makeTmpDir('as-w6-taskrun-loop-');
  t.after(() => rmDir(dir));

  const runStore = createRunStore({ dbPath: ':memory:' });
  t.after(() => runStore.close());
  const taskRunManager = createTaskRunManager({ store: runStore, checkpointEverySteps: 2 });
  const runSnap = taskRunManager.startRun({ runId: 'run_w6_int', sessionId: 's_w6_run', goal: 'verify loop wiring' });
  assert.equal(runSnap.status, 'running');

  const store = new SessionStore(dir);
  const sid = store.create(dir, null, { id: 's_w6_run' }).id;
  const tools = new ToolRegistry();

  let writeInvoked = 0;
  let readInvoked = 0;
  tools.register({
    name: 'read_file',
    effect: 'read',
    handler: ({ path: p }) => { readInvoked += 1; return `content:${p}`; },
  });
  tools.register({
    name: 'write_file',
    effect: 'write',
    handler: () => { writeInvoked += 1; return 'written'; },
  });

  const postHookAudits = [];
  const projectHooks = createProjectHooksEngine({ repoRoot: dir });
  projectHooks.registerHook({
    id: 'block-secret-read',
    events: ['pre-tool'],
    handler: (ctx) => {
      if (ctx.toolArgs && ctx.toolArgs.path === 'secret.env') {
        return { decision: 'block', reason: 'secret file blocked by pre-tool hook' };
      }
      return { decision: 'allow' };
    },
  });
  projectHooks.registerHook({
    id: 'record-post',
    events: ['post-tool'],
    handler: (ctx) => {
      postHookAudits.push({ toolName: ctx.toolName, ok: ctx.ok });
      return { decision: 'allow' };
    },
  });

  let stepN = 0;
  const mockLlm = {
    protocol: 'openai',
    async chatRetry() {
      stepN += 1;
      if (stepN === 1) {
        return {
          text: '',
          toolCalls: [
            { id: 'c1', name: 'write_file', args: { path: 'a.txt', content: 'x' } }, // blocked by read-only toolPolicy
            { id: 'c2', name: 'read_file', args: { path: 'secret.env' } },           // blocked by pre-tool hook
            { id: 'c3', name: 'read_file', args: { path: 'ok.txt' } },               // allowed
          ],
        };
      }
      if (stepN === 2) {
        return {
          text: '',
          toolCalls: [{ id: 'c4', name: 'read_file', args: { path: 'ok2.txt' } }],
        };
      }
      return { text: 'all guarded steps done', toolCalls: [] };
    },
  };

  const loop = new AgentLoop({
    store,
    llm: mockLlm,
    tools,
    config: { huanqi: { processGuard: false }, persona: { files: [] } },
  });

  store.append(sid, FRAME.USER, { text: '执行受控任务' });
  const out = await loop.turn(sid, () => {}, {
    taskRunManager,
    runId: 'run_w6_int',
    toolPolicy: { allowedEffects: ['read'], allowWrite: false, allowExec: false, allowNetwork: false },
    projectHooks,
  });

  assert.equal(out.text, 'all guarded steps done');
  assert.equal(writeInvoked, 0, '只读 toolPolicy 必须拦截 write_file');
  assert.equal(readInvoked, 2, 'secret.env 被 pre-tool hook 拦截，仅 ok.txt 与 ok2.txt 实际执行');
  assert.equal(postHookAudits.length, 2, 'post-tool 钩子应对实际执行的 2 次工具调用做审计');

  const trackedSteps = runStore.getSteps('run_w6_int');
  assert.ok(trackedSteps.length >= 3, 'TaskRunManager 应记录全部回合步骤');
  const trackedExecs = runStore.listToolExecutions('run_w6_int');
  assert.equal(trackedExecs.length, 2, 'RunStore 应记录已放行工具的 intent 与 outcome');
  const checkpoints = runStore.listCheckpoints('run_w6_int');
  assert.ok(checkpoints.length >= 1, '满足 checkpointEverySteps 后应自动创建校验检查点');

  // 验证 taskRunManager.abortRun 通过 AbortSignal 中止回合
  const run2 = taskRunManager.startRun({ runId: 'run_w6_abort', sessionId: sid, goal: 'abort test' });
  assert.equal(run2.status, 'running');
  taskRunManager.abortRun('run_w6_abort', 'test_cancel');
  const abortedOut = await loop.turn(sid, () => {}, {
    taskRunManager,
    runId: 'run_w6_abort',
  });
  assert.equal(abortedOut.aborted, true);
});

// ============================================================================
// 6. builtin.mjs & jobs.mjs child-process integration
// ============================================================================

test('builtin.mjs & jobs.mjs: run_shell 退出码归一化 + 运行期 ctx.workspace + 进程树干净清理零孤儿', async (t) => {
  const ws1 = makeTmpDir('as-w6-ws1-');
  const ws2 = makeTmpDir('as-w6-ws2-');
  t.after(() => { rmDir(ws1); rmDir(ws2); });

  fs.writeFileSync(path.join(ws1, 'a.txt'), 'from-ws1', 'utf8');
  fs.writeFileSync(path.join(ws2, 'a.txt'), 'from-ws2', 'utf8');

  const reg = new ToolRegistry();
  registerBuiltins(reg, { workspace: ws1, shellTimeoutMs: 10000 });
  const jobMgr = registerJobTools(reg, { workspace: ws1 });
  t.after(async () => { await jobMgr.killAllAsync('test_cleanup'); });

  // 运行期 ctx.workspace 覆盖
  const rWs1 = await reg.execute('read_file', { path: 'a.txt' });
  assert.equal(rWs1.ok, true);
  assert.equal(rWs1.content, 'from-ws1');
  const rWs2 = await reg.execute('read_file', { path: 'a.txt' }, { workspace: ws2 });
  assert.equal(rWs2.ok, true);
  assert.equal(rWs2.content, 'from-ws2');

  // run_shell: 0 退出码 -> ok:true；非零退出码 -> 外层 ok:false & exitCode=3
  const shOk = await reg.execute('run_shell', { command: 'echo hello_w6' });
  assert.equal(shOk.ok, true);
  assert.match(shOk.content, /hello_w6/);

  const shFail = await reg.execute('run_shell', { command: 'exit /b 3' });
  assert.equal(shFail.ok, false, '非零退出码必须归一化为外层 ok:false');
  assert.equal(shFail.exitCode, 3);

  // jobs.mjs: 启动派生孙进程的后台任务，job_kill 彻底终止整棵进程树（零孤儿）
  const pidFile = path.join(ws1, 'sub.pid');
  const spawnScriptPath = path.join(ws1, 'spawn-tree.cjs');
  const nodeExe = process.execPath;
  fs.writeFileSync(spawnScriptPath, [
    'const fs = require("node:fs");',
    'const { spawn } = require("node:child_process");',
    'const sub = spawn(process.execPath, ["-e", "setInterval(()=>{}, 1000)"], { stdio: "ignore" });',
    `fs.writeFileSync(${JSON.stringify(pidFile)}, String(sub.pid));`,
    'setInterval(()=>{}, 1000);',
  ].join('\n'), 'utf8');

  const startRes = await reg.execute('job_start', {
    command: `${nodeExe} spawn-tree.cjs`,
    timeoutMs: 30000,
  }, { runId: 'run_job_1' });
  assert.equal(startRes.ok, true);
  const started = JSON.parse(startRes.content);
  assert.equal(started.runId, 'run_job_1');

  // 等待孙进程 PID 落盘
  let subPid = null;
  const deadline = Date.now() + 5000;
  while (Date.now() < deadline) {
    if (fs.existsSync(pidFile)) {
      const txt = fs.readFileSync(pidFile, 'utf8').trim();
      if (/^\d+$/.test(txt)) {
        subPid = Number(txt);
        break;
      }
    }
    await new Promise((r) => setTimeout(r, 50));
  }
  assert.ok(Number.isInteger(subPid) && subPid > 0, '应已捕获后台任务的孙进程 PID');

  const killRes = await reg.execute('job_kill', { jobId: started.jobId });
  assert.equal(killRes.ok, true);
  await new Promise((r) => setTimeout(r, 150));
  assert.equal(isPidAlive(started.pid), false, '后台 job 父进程必须已终止');
  assert.equal(isPidAlive(subPid), false, '后台 job 孙进程必须随进程树一起终止，零孤儿泄漏');
});

// ============================================================================
// 7. Backwards compatibility when Wave 6 options are omitted
// ============================================================================

test('向后兼容: 省略全部 Wave 6 选项时 AgentLoop.turn 与 ToolRegistry.execute 保持原有默认行为', async (t) => {
  const dir = makeTmpDir('as-w6-compat-');
  t.after(() => rmDir(dir));

  const store = new SessionStore(dir);
  const sid = store.create(dir, null, { id: 's_compat' }).id;
  const tools = new ToolRegistry();
  tools.register({
    name: 'legacy_echo',
    effect: 'read',
    handler: ({ msg }) => `echo:${msg}`,
  });

  let callCount = 0;
  const mockLlm = {
    protocol: 'openai',
    async chatRetry() {
      callCount += 1;
      if (callCount === 1) {
        return { text: '', toolCalls: [{ id: 'leg_1', name: 'legacy_echo', args: { msg: 'hi' } }] };
      }
      return { text: 'compat-done', toolCalls: [] };
    },
  };

  const loop = new AgentLoop({
    store,
    llm: mockLlm,
    tools,
    config: { huanqi: { processGuard: false }, persona: { files: [] } },
  });

  store.append(sid, FRAME.USER, { text: 'hello' });
  const res = await loop.turn(sid, () => {});
  assert.equal(res.text, 'compat-done');
  assert.equal(res.steps, 2);
  assert.equal(loop.getToolOutput(sid, 'leg_1')?.content, 'echo:hi');
});

// ============================================================================
// 8. P1-2 Regression: Default fail-closed policy for unclassified unknown tools
// ============================================================================

test('P1-2 回归: 未声明 effect 的未知工具在默认无 toolPolicy 时经 ToolRegistry.execute 与 AgentLoop 均 fail-closed（handler 零执行）', async (t) => {
  const dir = makeTmpDir('as-w6-p1-failclosed-');
  t.after(() => rmDir(dir));

  const tools = new ToolRegistry();
  let handlerInvocations = 0;
  tools.register({
    name: 'mysterious_unclassified_tool',
    handler: () => {
      handlerInvocations += 1;
      return { ok: true, secret: 'should-never-run-unapproved' };
    },
  });

  // 1) 直接调用 ToolRegistry.execute（不传 policy / approved）：必须默认 fail-closed
  const directRes = await tools.execute('mysterious_unclassified_tool', { target: 'x' });
  assert.equal(directRes.ok, false);
  assert.equal(directRes.requiresApproval, true);
  assert.equal(directRes.code, 'TOOL_APPROVAL_REQUIRED');
  assert.equal(directRes.effect, 'unknown');
  assert.equal(handlerInvocations, 0, '未授权未知工具在 ToolRegistry.execute 中 handler 绝不得运行');

  // 2) 通过 AgentLoop.turn（不传 turnOpts.toolPolicy）：必须同样默认 fail-closed，handler 绝不运行，且保持配对
  const store = new SessionStore(dir);
  const sid = store.create(dir, null, { id: 's_p1_failclosed' }).id;
  let stepN = 0;
  const mockLlm = {
    protocol: 'openai',
    async chatRetry() {
      stepN += 1;
      if (stepN === 1) {
        return {
          text: '',
          toolCalls: [{ id: 'c_unk_1', name: 'mysterious_unclassified_tool', args: { target: 'y' } }],
        };
      }
      return { text: 'unknown tool was blocked', toolCalls: [] };
    },
  };

  const loop = new AgentLoop({
    store,
    llm: mockLlm,
    tools,
    config: { huanqi: { processGuard: false }, persona: { files: [] } },
  });

  const loopEvents = [];
  store.append(sid, FRAME.USER, { text: '尝试调用未知工具' });
  const turnRes = await loop.turn(sid, (ev) => loopEvents.push(ev));
  assert.equal(turnRes.text, 'unknown tool was blocked');
  assert.equal(handlerInvocations, 0, '未传 turnOpts.toolPolicy 时 AgentLoop 也必须 fail-closed，handler 绝不得运行');
  const blockedEv = loopEvents.find((e) => e.kind === 'policy_blocked');
  assert.ok(blockedEv, 'AgentLoop 应发出 policy_blocked 事件');
  assert.equal(blockedEv.code, 'TOOL_APPROVAL_REQUIRED');
  assert.equal(blockedEv.effect, 'unknown');

  const frames = store.load(sid).frames;
  const tcFrames = frames.filter((f) => f.type === FRAME.TOOL_CALL);
  const trFrames = frames.filter((f) => f.type === FRAME.TOOL_RESULT);
  assert.equal(tcFrames.length, 1);
  assert.equal(trFrames.length, 1);
  assert.equal(trFrames[0].ok, false);
  assert.equal(tcFrames[0].callId, trFrames[0].callId);

  // 3) 显式审批回调或 opt-in policy 授权后方可放行
  const approvedDirect = await tools.execute('mysterious_unclassified_tool', { target: 'z' }, {
    approveTool: ({ name }) => name === 'mysterious_unclassified_tool',
  });
  assert.equal(approvedDirect.ok, true);
  assert.equal(handlerInvocations, 1);

  stepN = 0;
  store.append(sid, FRAME.USER, { text: '显式放行后再次调用' });
  const approvedTurn = await loop.turn(sid, () => {}, {
    toolPolicy: { allowUnknown: true },
  });
  assert.equal(approvedTurn.text, 'unknown tool was blocked');
  assert.equal(handlerInvocations, 2);
});
