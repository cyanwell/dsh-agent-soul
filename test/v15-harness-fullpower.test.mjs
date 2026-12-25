import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { AgentLoop, DEFAULT_MAX_STEPS, HARD_SAFETY_CAP, resolveStepBudget } from '../src/agent/loop.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { registerSoulToolsBridge, HARNESS_ORCHESTRATION_TOOL_NAMES } from '../src/harness/soul-tools-bridge.mjs';
import { TOOLS as MCP_TOOLS } from '../src/adapters/mcp-tools.mjs';
import { createPluginHost } from '../src/kernel/plugin-host.mjs';
import { EventBus } from '../src/events/bus.mjs';
import { createServer } from '../src/web/server.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { createLedgerService, SYSTEM_SEED_SESSION_ID } from '../src/organs/ledger-service.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function makeBaseConfig(overrides = {}) {
  const cfg = structuredClone(DEFAULTS);
  cfg.huanqi = { processGuard: false };
  return { ...cfg, ...overrides };
}

function postSse(port, reqPath, body, token) {
  return new Promise((resolve, reject) => {
    const payload = Buffer.from(JSON.stringify(body), 'utf8');
    const headers = {
      'Content-Type': 'application/json',
      'Content-Length': payload.length,
    };
    if (token) headers['X-Soul-Token'] = token;

    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method: 'POST',
      headers,
      timeout: 15000,
    }, (res) => {
      let raw = '';
      res.setEncoding('utf8');
      res.on('data', (chunk) => { raw += chunk; });
      res.on('end', () => {
        const events = [];
        for (const block of raw.split('\n\n')) {
          for (const line of block.split('\n')) {
            if (line.startsWith('data: ')) {
              try { events.push(JSON.parse(line.slice(6))); } catch {}
            }
          }
        }
        resolve({ status: res.statusCode, headers: res.headers, raw, events });
      });
    });
    req.on('error', reject);
    req.on('timeout', () => { try { req.destroy(); } catch {} reject(new Error('SSE timeout')); });
    req.write(payload);
    req.end();
  });
}

test('1. 解除 12 步硬编码限制：20 步连续工具调用顺畅跑完不中断 + 三级优先级解析', async () => {
  assert.equal(DEFAULT_MAX_STEPS, 120);
  assert.equal(HARD_SAFETY_CAP, 500);
  assert.equal(DEFAULTS.harness.maxSteps, 120);

  // 三级优先级：turnOpts.maxSteps > config.harness.maxSteps > config.agent.maxSteps > 120
  assert.equal(resolveStepBudget({}, {}).maxSteps, 120);
  assert.equal(resolveStepBudget({}, { agent: { maxSteps: 60 } }).maxSteps, 60);
  assert.equal(resolveStepBudget({}, { agent: { maxSteps: 60 }, harness: { maxSteps: 200 } }).maxSteps, 200);
  assert.equal(resolveStepBudget({ maxSteps: 300 }, { agent: { maxSteps: 60 }, harness: { maxSteps: 200 } }).maxSteps, 300);
  assert.deepEqual(resolveStepBudget({ maxSteps: 0 }, { harness: { maxSteps: 200 } }), {
    unlimited: true,
    maxSteps: 0,
    stepCap: 500,
  });

  const dataDir = makeTmpDir('as-v15-20steps-');
  try {
    const store = new SessionStore(dataDir);
    const sid = store.create(dataDir, null, { id: 's_20steps' }).id;
    store.append(sid, FRAME.USER, { text: '连续执行 20 步工作流' });

    const tools = new ToolRegistry();
    let executed = 0;
    tools.register({
      name: 'step_worker',
      effect: 'read',
      description: '模拟多步开发工具',
      parameters: { type: 'object', properties: { idx: { type: 'integer' } } },
      digest: { kind: 'text', targetArgs: ['idx'], foldPolicy: 'turn-end' },
      handler: ({ idx }) => {
        executed++;
        return 'ok-step-' + idx;
      },
    });

    let callCount = 0;
    const mockLlm = {
      async chatRetry() {
        callCount++;
        if (callCount <= 20) {
          return {
            text: '',
            reasoning: '',
            toolCalls: [{ id: 'c_' + callCount, name: 'step_worker', args: { idx: callCount } }],
          };
        }
        return { text: '全部 20 步任务已圆满完成', reasoning: '', toolCalls: [] };
      },
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools, config: makeBaseConfig() });
    const stepEvents = [];
    const res = await loop.turn(sid, (ev) => {
      if (ev.kind === 'step') stepEvents.push(ev);
    });

    assert.equal(res.error, undefined);
    assert.equal(res.maxStepsReached, undefined);
    assert.equal(res.steps, 21);
    assert.equal(res.maxSteps, 120);
    assert.equal(res.text, '全部 20 步任务已圆满完成');
    assert.equal(executed, 20);
    assert.equal(stepEvents.length, 21);
    assert.equal(stepEvents[0].step, 1);
    assert.equal(stepEvents[20].step, 21);
    assert.equal(stepEvents[0].maxSteps, 120);
  } finally {
    rmDir(dataDir);
  }
});

test('2. 近限温柔提醒 (remaining===3) + 结构化 step_limit 续跑回执 + maxSteps:0 无限续航与安全兜底', async () => {
  const dataDir = makeTmpDir('as-v15-limit-');
  try {
    const store = new SessionStore(dataDir);
    const sid = store.create(dataDir, null, { id: 's_step_limit' }).id;
    store.append(sid, FRAME.USER, { text: '跑一个受限步数任务' });

    const tools = new ToolRegistry();
    tools.register({
      name: 'probe_item',
      effect: 'read',
      description: '读取不同项',
      parameters: { type: 'object', properties: { n: { type: 'integer' } } },
      digest: { kind: 'text', targetArgs: ['n'], foldPolicy: 'turn-end' },
      handler: ({ n }) => 'val-' + n,
    });

    const seenSysPrompts = [];
    const seenTails = [];
    let callN = 0;
    const mockLlm = {
      async chatRetry(messages, _specs, _onDelta, _tries, callOpts) {
        callN++;
        seenSysPrompts.push(String(messages[0]?.content || ''));
        seenTails.push(String((callOpts && callOpts.runtimeTail && callOpts.runtimeTail.text) || ''));
        return {
          text: '阶段进度 ' + callN,
          reasoning: '',
          toolCalls: [{ id: 'tc_' + callN, name: 'probe_item', args: { n: callN } }],
        };
      },
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools, config: makeBaseConfig() });
    const events = [];
    const res = await loop.turn(sid, (ev) => events.push(ev), { maxSteps: 6 });

    // 第 3 步 remaining===3，应注入一次性近限温柔提醒（包尾改造：提醒进本次请求的包尾，不再拼进 system）
    assert.ok(seenTails[2].includes('当前回合还剩 3 步'), '第 3 步应在包尾注入近限轻提示');
    assert.ok(!seenTails[3].includes('当前回合还剩 3 步'), '近限轻提示应为一次性');
    assert.ok(seenSysPrompts.every((s) => !s.includes('当前回合还剩 3 步')), '近限提示不得进入 system（会打穿前缀缓存）');
    assert.ok(events.some((e) => e.kind === 'step_warning' && e.remaining === 3));

    // 第 6 步结束返回结构化 step_limit，而非报错中断
    assert.equal(res.maxStepsReached, true);
    assert.equal(res.canContinue, true);
    assert.equal(res.steps, 6);
    assert.equal(res.maxSteps, 6);
    assert.equal(res.error, undefined);
    const limitEv = events.find((e) => e.kind === 'step_limit');
    assert.ok(limitEv);
    assert.equal(limitEv.step, 6);
    assert.equal(limitEv.maxSteps, 6);
    assert.equal(limitEv.canContinue, true);

    const frames = store.recent(sid, 100);
    assert.ok(frames.some((f) => f.type === FRAME.EVENT && f.kind === 'step-limit'));
    assert.equal(frames.some((f) => f.type === FRAME.ERROR), false);

    // 无限续航模式 maxSteps: 0（突破 20 步顺利结束）
    const sidInf = store.create(dataDir, null, { id: 's_infinite_ok' }).id;
    store.append(sidInf, FRAME.USER, { text: '无限模式跑 18 步' });
    let infCall = 0;
    const infLlm = {
      async chatRetry() {
        infCall++;
        if (infCall <= 18) {
          return { text: '', reasoning: '', toolCalls: [{ id: 'inf_' + infCall, name: 'probe_item', args: { n: infCall } }] };
        }
        return { text: '无限模式 18 步顺利完成', reasoning: '', toolCalls: [] };
      },
    };
    const infLoop = new AgentLoop({ store, llm: infLlm, tools, config: makeBaseConfig() });
    const infEvents = [];
    const infRes = await infLoop.turn(sidInf, (e) => infEvents.push(e), { maxSteps: 0 });
    assert.equal(infRes.steps, 19);
    assert.equal(infRes.maxSteps, 0);
    assert.equal(infRes.text, '无限模式 18 步顺利完成');
    assert.equal(infEvents.find((e) => e.kind === 'step').unlimited, true);

    // 无限模式防失控兜底（用 hardSafetyCap=10 加速验证）
    const sidCap = store.create(dataDir, null, { id: 's_infinite_cap' }).id;
    store.append(sidCap, FRAME.USER, { text: '失控测试' });
    let capCall = 0;
    const capLlm = {
      async chatRetry() {
        capCall++;
        return { text: '', reasoning: '', toolCalls: [{ id: 'cap_' + capCall, name: 'probe_item', args: { n: capCall } }] };
      },
    };
    const capLoop = new AgentLoop({ store, llm: capLlm, tools, config: makeBaseConfig() });
    const capRes = await capLoop.turn(sidCap, () => {}, { maxSteps: 0, hardSafetyCap: 10 });
    assert.equal(capRes.maxStepsReached, true);
    assert.equal(capRes.canContinue, true);
    assert.equal(capRes.maxSteps, 0);
    assert.equal(capRes.safetyCap, 10);
    assert.equal(capRes.steps, 10);
  } finally {
    rmDir(dataDir);
  }
});

test('3. 智能死循环守卫：同参无进展先温和提示后安全熔断；同参有新进展绝不误杀', async () => {
  const dataDir = makeTmpDir('as-v15-loopguard-');
  try {
    const store = new SessionStore(dataDir);
    const sid = store.create(dataDir, null, { id: 's_stuck_loop' }).id;
    store.append(sid, FRAME.USER, { text: '测试死循环守卫' });

    const tools = new ToolRegistry();
    tools.register({
      name: 'same_tool',
      effect: 'read',
      description: '固定返回',
      parameters: { type: 'object', properties: { a: { type: 'integer' }, b: { type: 'integer' } } },
      digest: { kind: 'text', targetArgs: ['a', 'b'], foldPolicy: 'turn-end' },
      handler: () => 'unchanged-output',
    });

    const seenSys = [];
    const seenTails = [];
    let n = 0;
    const stuckLlm = {
      async chatRetry(messages, _specs, _onDelta, _tries, callOpts) {
        n++;
        seenSys.push(String(messages[0]?.content || ''));
        seenTails.push(String((callOpts && callOpts.runtimeTail && callOpts.runtimeTail.text) || ''));
        // 交替打乱参数键顺序，验证 canonicalArgsHash 等价识别
        const args = n % 2 === 0 ? { b: 2, a: 1 } : { a: 1, b: 2 };
        return {
          text: '',
          reasoning: '',
          toolCalls: [{ id: 'st_' + n, name: 'same_tool', args }],
        };
      },
    };

    const loop = new AgentLoop({ store, llm: stuckLlm, tools, config: makeBaseConfig() });
    const events = [];
    const res = await loop.turn(sid, (e) => events.push(e), { maxSteps: 50, loopRepeatLimit: 4 });

    // 第 4 次触发温和提醒，第 5 步 systemPrompt 收到提醒，第 6 次 (4+2) 安全熔断
    assert.equal(res.loopGuardTriggered, true);
    assert.equal(res.repeatCount, 6);
    assert.equal(res.steps, 6);
    assert.ok(events.some((e) => e.kind === 'loop_repeat_warn' && e.repeatCount === 4));
    assert.ok(events.some((e) => e.kind === 'loop_guard' && e.repeatCount === 6));
    // 包尾改造：换策略提示进本次请求的包尾，不再拼进 system
    assert.ok(seenTails[4].includes('请立即更换检索词'), '第 5 步应在包尾收到温和换策略提示');
    assert.ok(seenSys.every((s) => !s.includes('请立即更换检索词')), '换策略提示不得进入 system（会打穿前缀缓存）');

    // 对照组：同参数但每次返回有新进展（如轮询后台进度）绝不误杀
    const sidProg = store.create(dataDir, null, { id: 's_progress_ok' }).id;
    store.append(sidProg, FRAME.USER, { text: '轮询进度' });
    let tick = 0;
    tools.register({
      name: 'poll_status',
      effect: 'read',
      description: '返回递增进度',
      parameters: { type: 'object', properties: { job: { type: 'string' } } },
      digest: { kind: 'text', targetArgs: ['job'], foldPolicy: 'turn-end' },
      handler: () => 'progress:' + (++tick) * 10 + '%',
    });
    let pn = 0;
    const progLlm = {
      async chatRetry() {
        pn++;
        if (pn <= 8) {
          return { text: '', reasoning: '', toolCalls: [{ id: 'p_' + pn, name: 'poll_status', args: { job: 'build' } }] };
        }
        return { text: '轮询完成', reasoning: '', toolCalls: [] };
      },
    };
    const progLoop = new AgentLoop({ store, llm: progLlm, tools, config: makeBaseConfig() });
    const progRes = await progLoop.turn(sidProg, () => {}, { maxSteps: 20, loopRepeatLimit: 4 });
    assert.equal(progRes.loopGuardTriggered, undefined);
    assert.equal(progRes.steps, 9);
    assert.equal(progRes.text, '轮询完成');
  } finally {
    rmDir(dataDir);
  }
});

test('4. 只读工具并发批处理（保持确定性顺序落帧与合并 tool_calls）+ 含写工具严格串行', async () => {
  const dataDir = makeTmpDir('as-v15-parallel-');
  try {
    const store = new SessionStore(dataDir);
    const sid = store.create(dataDir, null, { id: 's_parallel_ro' }).id;
    store.append(sid, FRAME.USER, { text: '并发读取三个文件' });

    const tools = new ToolRegistry();
    let inFlight = 0;
    let maxConcurrent = 0;
    let batchStart = 0;
    let batchEnd = 0;
    let sumToolDurationsMs = 0;
    tools.register({
      name: 'read_file',
      description: '模拟异步只读',
      parameters: { type: 'object', properties: { path: { type: 'string' }, delayMs: { type: 'integer' } } },
      digest: { kind: 'file-read', targetArgs: ['path'], foldPolicy: 'turn-end' },
      handler: async ({ path: p, delayMs }) => {
        const t0 = Date.now();
        if (!batchStart) batchStart = t0;
        inFlight++;
        if (inFlight > maxConcurrent) maxConcurrent = inFlight;
        try {
          await new Promise((r) => setTimeout(r, Number(delayMs) || 60));
          return 'content-of-' + p;
        } finally {
          inFlight--;
          const t1 = Date.now();
          sumToolDurationsMs += Math.max(0, t1 - t0);
          batchEnd = Math.max(batchEnd, t1);
        }
      },
    });
    const writeTimeline = [];
    tools.register({
      name: 'write_file',
      description: '模拟异步写',
      parameters: { type: 'object', properties: { path: { type: 'string' } } },
      digest: { kind: 'file-edit', targetArgs: ['path'], foldPolicy: 'turn-end' },
      handler: async ({ path: p }) => {
        writeTimeline.push('start:' + p);
        await new Promise((r) => setTimeout(r, 40));
        writeTimeline.push('end:' + p);
        return 'written:' + p;
      },
    });

    let round = 0;
    let secondRoundMsgs = null;
    const parLlm = {
      async chatRetry(messages) {
        round++;
        if (round === 1) {
          return {
            text: '',
            reasoning: '',
            toolCalls: [
              { id: 'r1', name: 'read_file', args: { path: 'a.txt', delayMs: 180 } },
              { id: 'r2', name: 'read_file', args: { path: 'b.txt', delayMs: 160 } },
              { id: 'r3', name: 'read_file', args: { path: 'c.txt', delayMs: 170 } },
            ],
          };
        }
        secondRoundMsgs = messages;
        return { text: '并发读取完毕', reasoning: '', toolCalls: [] };
      },
    };

    const loop = new AgentLoop({ store, llm: parLlm, tools, config: makeBaseConfig() });
    const res = await loop.turn(sid, () => {});
    const batchElapsed = batchEnd - batchStart;

    assert.equal(res.text, '并发读取完毕');
    assert.equal(maxConcurrent, 3, `期望 3 个只读工具真正并发执行（maxConcurrent=3），实际 ${maxConcurrent}`);
    // 真并发证明：批总耗时必须显著小于 3 个工具各自耗时之和（抗全仓高负载 CPU 抖动）
    assert.ok(
      batchElapsed > 0 && batchElapsed < sumToolDurationsMs * 0.75,
      `期望只读并发批耗时 (${batchElapsed}ms) 显著小于串行耗时之和 (${sumToolDurationsMs}ms)`
    );

    const frames = store.recent(sid, 50);
    const callFrames = frames.filter((f) => f.type === FRAME.TOOL_CALL);
    const resultFrames = frames.filter((f) => f.type === FRAME.TOOL_RESULT);
    assert.deepEqual(callFrames.map((f) => f.callId), ['r1', 'r2', 'r3']);
    assert.deepEqual(resultFrames.map((f) => f.callId), ['r1', 'r2', 'r3']);
    assert.deepEqual(resultFrames.map((f) => f.content), ['content-of-a.txt', 'content-of-b.txt', 'content-of-c.txt']);

    // 第二轮组装消息应将 3 个相邻 TOOL_CALL 合并进单条 assistant.tool_calls
    const assistantBatch = secondRoundMsgs.find((m) => m.role === 'assistant' && Array.isArray(m.tool_calls));
    assert.ok(assistantBatch);
    assert.equal(assistantBatch.tool_calls.length, 3);

    // 含写工具时必须严格串行
    const sidSer = store.create(dataDir, null, { id: 's_serial_write' }).id;
    store.append(sidSer, FRAME.USER, { text: '顺序写两个文件' });
    let sRound = 0;
    const serLlm = {
      async chatRetry() {
        sRound++;
        if (sRound === 1) {
          return {
            text: '',
            reasoning: '',
            toolCalls: [
              { id: 'w1', name: 'write_file', args: { path: 'first.txt' } },
              { id: 'w2', name: 'write_file', args: { path: 'second.txt' } },
            ],
          };
        }
        return { text: '串行写入完毕', reasoning: '', toolCalls: [] };
      },
    };
    const serLoop = new AgentLoop({ store, llm: serLlm, tools, config: makeBaseConfig() });
    await serLoop.turn(sidSer, () => {});
    assert.deepEqual(writeTimeline, ['start:first.txt', 'end:first.txt', 'start:second.txt', 'end:second.txt']);
  } finally {
    rmDir(dataDir);
  }
});

test('5. AbortSignal 优雅中止 + 实时 Steer 纠偏注入（真 AgentLoop + harnessRuntime 联调）', async () => {
  const dataDir = makeTmpDir('as-v15-steer-abort-');
  try {
    const store = new SessionStore(dataDir);
    const tools = new ToolRegistry();
    let releaseStep1;
    const step1Ready = new Promise((r) => { releaseStep1 = r; });
    let allowStep1Finish;
    const step1Gate = new Promise((r) => { allowStep1Finish = r; });

    tools.register({
      name: 'slow_step',
      effect: 'read',
      description: '慢步骤工具',
      digest: { kind: 'text', targetArgs: [], foldPolicy: 'turn-end' },
      handler: async () => {
        releaseStep1();
        await step1Gate;
        return 'step1-done';
      },
    });

    const observedMessages = [];
    let callN = 0;
    const steerLlm = {
      async chatRetry(messages) {
        callN++;
        observedMessages.push(messages);
        if (callN === 1) {
          return { text: '', reasoning: '', toolCalls: [{ id: 's1', name: 'slow_step', args: {} }] };
        }
        return { text: '已按实时纠偏完成任务', reasoning: '', toolCalls: [] };
      },
    };

    const loop = new AgentLoop({ store, llm: steerLlm, tools, config: makeBaseConfig() });
    const runtime = createHarnessRuntime({ store, loop, tools });
    const sid = store.create(dataDir, null, { id: 's_real_steer' }).id;

    const events = [];
    const turnPromise = runtime.runTurn(sid, '开始长任务', {
      maxSteps: 30,
      onEvent: (ev) => events.push(ev),
    });

    await step1Ready;
    // 验证 /api/harness/status 数据源 view() 实时观测到 steps 与 maxSteps
    const snap = runtime.view();
    assert.equal(snap.activeCount, 1);
    assert.equal(snap.activeTurns[0].steps, 1);
    assert.equal(snap.activeTurns[0].maxSteps, 30);

    // 第 1 步执行期间注入实时 Steer
    const stRes = runtime.steer(sid, '改用极简 JSON 输出');
    assert.equal(stRes.ok, true);
    assert.equal(stRes.mode, 'injected');
    allowStep1Finish();

    const turnRes = await turnPromise;
    assert.equal(turnRes.ok, true);
    assert.equal(turnRes.steps, 2);
    assert.equal(turnRes.appliedSteers.length, 1);

    // 验证 steer_applied 事件带 count 与 texts，且第 2 步上下文真的拿到了纠偏内容
    const steerEv = events.find((e) => e.kind === 'steer_applied');
    assert.ok(steerEv);
    assert.equal(steerEv.count, 1);
    assert.deepEqual(steerEv.texts, ['改用极简 JSON 输出']);
    const step2Str = JSON.stringify(observedMessages[1]);
    assert.ok(step2Str.includes('改用极简 JSON 输出'));

    // 验证 AbortSignal 优雅中止（在 LLM 等待期间触发 abort）
    const sidAbort = store.create(dataDir, null, { id: 's_real_abort' }).id;
    let notifyLlmStarted;
    const llmStarted = new Promise((r) => { notifyLlmStarted = r; });
    const hangingLlm = {
      async chatRetry(_m, _s, _d, _t, opts) {
        notifyLlmStarted(opts?.signal);
        return new Promise(() => {});
      },
    };
    const abortLoop = new AgentLoop({ store, llm: hangingLlm, tools, config: makeBaseConfig() });
    const abortRuntime = createHarnessRuntime({ store, loop: abortLoop, tools });
    const abortEvents = [];
    const abortTurnPromise = abortRuntime.runTurn(sidAbort, '一个很慢的请求', {
      onEvent: (ev) => abortEvents.push(ev),
    });

    const sig = await llmStarted;
    assert.ok(sig);
    const abRes = abortRuntime.abort(sidAbort, 'user_stop_now');
    assert.equal(abRes.ok, true);
    assert.equal(abRes.aborted, true);

    const abTurn = await abortTurnPromise;
    assert.equal(abTurn.ok, false);
    assert.equal(abTurn.aborted, true);
    assert.equal(abTurn.reason, 'user_stop_now');
    assert.equal(sig.aborted, true);

    const abortFrames = store.recent(sidAbort, 30);
    assert.ok(abortFrames.some((f) => f.type === FRAME.EVENT && (f.kind === 'turn-aborted' || f.kind === 'harness-abort')));
    assert.equal(abortFrames.some((f) => f.type === FRAME.ERROR), false);
  } finally {
    rmDir(dataDir);
  }
});

test('6. 全能力桥接：42 个 soul_*/qq_* + 4 个 harness_* + 热重载插件动态透传 + 安全双闸门', async () => {
  const tmpDir = makeTmpDir('as-v15-bridge-');
  const prevLedgerSvc = globalThis.__ledgerService;
  let ledgerSvc = null;
  let pluginHost = null;
  let bridge = null;
  try {
    const store = new SessionStore(tmpDir);
    const tools = new ToolRegistry();
    const bus = new EventBus({ store });

    // 初始化临时 SQLite meta.sqlite & LedgerService 以实测 soul_ledger_append 双闸门
    const dbPath = path.join(tmpDir, 'meta.sqlite');
    const stInit = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
    stInit.close();
    ledgerSvc = createLedgerService({ dbPath, readonly: false, defaultSessionId: SYSTEM_SEED_SESSION_ID });
    globalThis.__ledgerService = ledgerSvc;

    const mockLlm = {
      async chatRetry() {
        return { text: '子任务已完成', reasoning: '', toolCalls: [] };
      },
    };
    const loop = new AgentLoop({ store, llm: mockLlm, tools, config: makeBaseConfig() });
    const harnessRuntime = createHarnessRuntime({ store, loop, tools });
    pluginHost = createPluginHost({ dataDir: tmpDir, tools, loop, bus });

    bridge = registerSoulToolsBridge(tools, { pluginHost, harnessRuntime });

    // 1) 全部 MCP 灵魂工具 100% 注册进 ToolRegistry（原 43 + soul_echo_topic_card + soul_echo_pulse 共 45 个）
    assert.equal(MCP_TOOLS.length, 45);
    for (const added of ['soul_echo_topic_card', 'soul_echo_pulse', 'soul_companion_bus']) {
      assert.ok(MCP_TOOLS.some((t) => t.name === added), `missing expected MCP tool: ${added}`);
    }
    assert.equal(bridge.registeredSoulTools.length, MCP_TOOLS.length);
    for (const t of MCP_TOOLS) {
      assert.equal(tools.tools.has(t.name), true, `内置 ToolRegistry 缺少灵魂工具: ${t.name}`);
    }

    // 2) 4 个原生多会话编排工具全部注册并实测派生 + 列举子任务
    assert.deepEqual(bridge.registeredHarnessTools, [...HARNESS_ORCHESTRATION_TOOL_NAMES]);
    const parentSid = store.create(tmpDir, null, { id: 's_parent_orch' }).id;
    const spawnRes = await tools.execute('harness_spawn_subtask', {
      task: '执行子研究任务',
      brief: '只做分析',
    }, { sessionId: parentSid });
    assert.equal(spawnRes.ok, true, spawnRes.error);
    const spawnObj = JSON.parse(spawnRes.content);
    assert.equal(spawnObj.ok, true);
    assert.equal(spawnObj.status, 'done');
    assert.equal(spawnObj.summary, '子任务已完成');

    const listRes = await tools.execute('harness_list_subtasks', { parentSessionId: parentSid });
    assert.equal(listRes.ok, true);
    const listObj = JSON.parse(listRes.content);
    assert.equal(listObj.subtasks.length, 1);
    assert.equal(listObj.subtasks[0].id, spawnObj.id);

    // 3) 安全闸门验证：soul_ledger 写被永久锁定 LEDGER_AUTH_REQUIRED；soul_ledger_append 未人签 promise 被硬拒
    const ledgerDeny = await tools.execute('soul_ledger', { action: 'write', type: 'fact', text: 'illegal-write' });
    assert.equal(ledgerDeny.ok, false);
    const ledgerDenyObj = JSON.parse(ledgerDeny.content);
    assert.equal(ledgerDenyObj.status, 'rejected');
    assert.equal(ledgerDenyObj.code, 'LEDGER_AUTH_REQUIRED');

    const promiseDeny = await tools.execute('soul_ledger_append', { type: 'promise', text: '越权承诺' });
    assert.equal(promiseDeny.ok, false);
    const promiseDenyObj = JSON.parse(promiseDeny.content);
    assert.equal(promiseDenyObj.ok, false);
    assert.equal(promiseDenyObj.code, 'PROMISE_HUMAN_REQUIRED');

    // 合法 fact 写入通过并可被 soul_ledger_trace 读回
    const factOk = await tools.execute('soul_ledger_append', { type: 'fact', text: '桥接写入验证通过' });
    assert.equal(factOk.ok, true);
    const factObj = JSON.parse(factOk.content);
    assert.equal(factObj.ok, true);
    assert.ok(factObj.row.rowId > 0);

    // 4) 热重载插件工具动态透传（零重启即时出现在 specs() 并随 reload 更新、disable 摘除）
    const sc = await pluginHost.scaffoldPlugin({
      id: 'hot-bridge',
      name: '热重载桥接插件',
      template: 'mcp',
      activate: true,
    });
    assert.equal(sc.ok, true);

    const specsAfterAdd = tools.specs().map((s) => s.function.name);
    assert.ok(specsAfterAdd.includes('plugin_hot_bridge_info'), '插件 MCP 工具应实时进入 ToolRegistry.specs()');
    assert.ok(specsAfterAdd.includes('plugin_hot_bridge_ping'), '插件 Agent 工具应实时进入 ToolRegistry.specs()');

    const r1 = await tools.execute('plugin_hot_bridge_info', {});
    assert.equal(r1.ok, true);
    assert.equal(JSON.parse(r1.content).plugin, 'hot-bridge');

    // 修改插件源码并热重载
    const entryPath = path.join(tmpDir, 'plugins', 'hot-bridge', 'index.mjs');
    const oldSrc = fs.readFileSync(entryPath, 'utf8');
    fs.writeFileSync(entryPath, oldSrc.replaceAll("uptimeMs: Date.now() - startedAt,", "uptimeMs: Date.now() - startedAt, hotTag: 'v2-live',"), 'utf8');
    const rel = await pluginHost.reload('hot-bridge');
    assert.equal(rel.ok, true);

    const r2 = await tools.execute('plugin_hot_bridge_info', {});
    assert.equal(r2.ok, true);
    assert.equal(JSON.parse(r2.content).hotTag, 'v2-live');

    // 停用插件后零残留
    await pluginHost.disable('hot-bridge');
    const specsAfterDisable = tools.specs().map((s) => s.function.name);
    assert.equal(specsAfterDisable.includes('plugin_hot_bridge_info'), false);
    assert.equal(specsAfterDisable.includes('plugin_hot_bridge_ping'), false);

    // 5) 只读模式下写类桥接工具与编排工具一律按 write-manifest 拒绝
    const roRegistry = new ToolRegistry();
    const roBridge = registerSoulToolsBridge(roRegistry, { harnessRuntime, readonly: true });
    const roWrite = await roRegistry.execute('soul_index', { session: 'x', type: 'user', text: 'blocked' });
    assert.equal(roWrite.ok, false);
    assert.equal(JSON.parse(roWrite.content).code, 'SOUL_READONLY');
    const roSpawn = await roRegistry.execute('harness_spawn_subtask', { task: 'blocked' });
    assert.equal(JSON.parse(roSpawn.content).code, 'SOUL_READONLY');
    roBridge.dispose();
  } finally {
    try { if (bridge) bridge.dispose(); } catch {}
    try { if (pluginHost) await pluginHost.disposeAll(); } catch {}
    try { if (ledgerSvc) ledgerSvc.close(); } catch {}
    globalThis.__ledgerService = prevLedgerSvc;
    rmDir(tmpDir);
  }
});

test('7. HTTP 端到端：POST /api/turn 走 harnessRuntime + maxSteps + continueTurn:true 无缝续跑', async () => {
  const dataDir = makeTmpDir('as-v15-http-turn-');
  let server = null;
  try {
    const store = new SessionStore(dataDir);
    const tools = new ToolRegistry();
    tools.register({
      name: 'counter_tool',
      effect: 'read',
      description: '计数工具',
      parameters: { type: 'object', properties: { n: { type: 'integer' } } },
      digest: { kind: 'text', targetArgs: ['n'], foldPolicy: 'turn-end' },
      handler: ({ n }) => 'counted-' + n,
    });

    let llmCalls = 0;
    const mockLlm = {
      ready: () => true,
      protocol: 'openai',
      baseUrl: 'http://127.0.0.1:0',
      stats: () => ({ ready: true, calls: llmCalls, failures: 0 }),
      async chatRetry() {
        llmCalls++;
        // 前 5 步持续调工具，第 6 步输出最终结果
        if (llmCalls <= 5) {
          return {
            text: '阶段进度 #' + llmCalls,
            reasoning: '',
            toolCalls: [{ id: 'http_tc_' + llmCalls, name: 'counter_tool', args: { n: llmCalls } }],
          };
        }
        return { text: '续跑后任务已全部完成', reasoning: '', toolCalls: [] };
      },
    };

    const config = makeBaseConfig({ dataDir, host: '127.0.0.1', port: 0, quiet: true });
    const loop = new AgentLoop({ store, llm: mockLlm, tools, config });
    const harnessRuntime = createHarnessRuntime({ store, loop, tools });

    // 验证 /api/turn 确实经由 harnessRuntime.runTurn 驱动
    let runTurnInvocations = 0;
    const origRunTurn = harnessRuntime.runTurn;
    harnessRuntime.runTurn = async (...args) => {
      runTurnInvocations++;
      return origRunTurn(...args);
    };

    server = createServer({
      store,
      loop,
      tools,
      config,
      llm: mockLlm,
      harnessRuntime,
    });

    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const port = server.address().port;
    const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();
    const sid = store.create(dataDir, null, { id: 's_http_continue' }).id;

    // 第一段：带 maxSteps: 3 触发阶段上限
    const r1 = await postSse(port, '/api/turn', { sessionId: sid, text: '执行 5 步任务', maxSteps: 3 }, token);
    assert.equal(r1.status, 200);
    assert.equal(runTurnInvocations, 1, 'POST /api/turn 必须经由 harnessRuntime.runTurn 驱动');

    const stepEvs1 = r1.events.filter((e) => e.kind === 'step');
    assert.equal(stepEvs1.length, 3);
    assert.equal(stepEvs1[2].step, 3);
    assert.equal(stepEvs1[2].maxSteps, 3);
    const limEv = r1.events.find((e) => e.kind === 'step_limit');
    assert.ok(limEv, '第 1 段应收到 step_limit 事件');
    assert.equal(limEv.canContinue, true);
    const endEv1 = r1.events.find((e) => e.kind === 'end');
    assert.equal(endEv1.maxStepsReached, true);
    assert.equal(endEv1.canContinue, true);

    // 第二段：continueTurn: true 且不传 text，一键无缝续跑完成剩余步骤！
    const r2 = await postSse(port, '/api/turn', { sessionId: sid, continueTurn: true, maxSteps: 10 }, token);
    assert.equal(r2.status, 200);
    assert.equal(runTurnInvocations, 2);

    const textEv = r2.events.find((e) => e.kind === 'text' && String(e.text || '').includes('续跑后任务已全部完成'));
    assert.ok(textEv, '续跑后应产出最终完成文本');
    const endEv2 = r2.events.find((e) => e.kind === 'end');
    assert.equal(endEv2.maxStepsReached, false);
    assert.equal(endEv2.aborted, false);
  } finally {
    if (server) {
      server.closeAllConnections?.();
      await new Promise((resolve) => server.close(resolve));
    }
    rmDir(dataDir);
  }
});
