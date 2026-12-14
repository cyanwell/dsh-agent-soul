// test/v42-harness-watchdog-vctx.test.mjs
// AgentSoul v4.2.0-preview 支柱 2 综合验真单测：
//   1. Wave 6 Harness v4 真实后端持久化（SQLite WAL RunStore 跨重启保留 runs/reviews/worktrees/config + 真实 hooks/review + SOUL_READONLY fail-closed + 脱敏）
//   2. Issue #40 全过程行为监督（4-gram 相似报错归并 + 重复测试 3 模式 & TDD 零误报 + 命令归一化 + 写操作宽限 + 2 次轻推后硬刹车 + AgentLoop 遥测）
//   3. VCTX / dSB 三态记忆打包生产合流与六槽实时遥测透出（context-manager + /api/huanqi/panel + /api/sessions/:id/vitals + 99% 前缀复用边界）

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { EventEmitter } from 'node:events';
import { fileURLToPath } from 'node:url';

import { createServer } from '../src/web/server.mjs';
import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { FRAME } from '../src/session/frame.mjs';
import {
  prepareHarnessContext,
  computePrefixFingerprint,
  DEFAULT_CONTEXT_MANAGER_OPTS,
} from '../src/agent/context-manager.mjs';
import {
  createTaskWatchdog,
  normalizeBehaviorErrorText,
  normalizeCommandSignature,
  classifyBehaviorToolCall,
  grams,
  containment,
} from '../src/harness/watchdog.mjs';
import { createCodingController } from '../src/harness/coding-http.mjs';
import { handleContextApi } from '../src/adapters/context-http.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function makeTmpDir(prefix = 'as-v42-p2-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

function httpReq(port, method, reqPath, body = null, token = '') {
  return new Promise((resolve, reject) => {
    const payload = body !== null && body !== undefined
      ? (typeof body === 'string' ? body : JSON.stringify(body))
      : null;
    const headers = { Host: `127.0.0.1:${port}` };
    if (token) headers['X-Soul-Token'] = token;
    if (payload !== null) {
      headers['Content-Type'] = 'application/json; charset=utf-8';
      headers['Content-Length'] = Buffer.byteLength(payload);
    }
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      method,
      path: reqPath,
      headers,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { /* non-json */ }
        resolve({ status: res.statusCode, headers: res.headers, text, json });
      });
    });
    req.on('error', reject);
    if (payload !== null) req.write(payload);
    req.end();
  });
}

async function bootServerAt(dataDir, opts = {}) {
  fs.mkdirSync(dataDir, { recursive: true });
  const store = opts.store || new SessionStore(dataDir);
  const config = structuredClone(DEFAULTS);
  config.dataDir = dataDir;
  config.workspace = opts.repoRoot || REPO_ROOT;
  config.repoRoot = opts.repoRoot || REPO_ROOT;
  config.quiet = true;
  config.port = 0;

  const llm = opts.llm || new LlmClient(config.llm);
  const tools = opts.tools || new ToolRegistry();
  const loop = opts.loop || new AgentLoop({ store, llm, tools, config });

  const srv = createServer({
    store,
    loop,
    tools,
    config,
    llm,
    ...(opts.codingController ? { codingController: opts.codingController } : {}),
  });

  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const port = srv.address().port;
  const tokenPath = path.join(dataDir, 'token.txt');
  const token = fs.existsSync(tokenPath) ? fs.readFileSync(tokenPath, 'utf8').trim() : '';
  return {
    srv,
    port,
    token,
    store,
    loop,
    tools,
    config,
    async close() {
      try { srv.closeAllConnections?.(); } catch {}
      await new Promise((resolve) => srv.close(resolve));
    },
  };
}

// ============================================================================
// 1. Wave 6 Harness v4 真实后端持久化（告别内存假壳）+ SOUL_READONLY + 脱敏
// ============================================================================

test('1. Harness v4 真实后端: RunStore SQLite WAL 跨 server 重建完整保留 runs/reviews/worktrees/config，且 SOUL_READONLY 严格拒写', async () => {
  const prevRo = process.env.AGENT_SOUL_READONLY;
  delete process.env.AGENT_SOUL_READONLY;
  const tmpHome = makeTmpDir('as-v42-persist-');
  const dataDir = path.join(tmpHome, 'data');

  let createdRunId = '';
  let createdReviewId = '';
  let createdWorktreeId = '';

  try {
    // ── 实例 #1：写入 runs / pause / resume / review / worktree / config / real hook test ──
    const app1 = await bootServerAt(dataDir);
    try {
      const sqliteFile = path.join(dataDir, 'harness', 'runs.sqlite');
      assert.equal(fs.existsSync(sqliteFile), true, '应在 <dataDir>/harness/runs.sqlite 创建 SQLite WAL 持久库');

      // 1a. 更新配置（乐观锁 revision 1 -> 2）
      const cfgUp = await httpReq(app1.port, 'PUT', '/api/coding/config', {
        expectedRevision: 1,
        preferences: { maxConcurrentSubtasks: 6 },
        review: { reviewUntilClean: true, maxFixRounds: 6 },
      }, app1.token);
      assert.equal(cfgUp.status, 200);
      assert.equal(cfgUp.json.config.revision, 2);

      // 1b. 创建持久工程任务 -> 暂停（写 checkpoint）-> 恢复（冷启动对账）
      const runRes = await httpReq(app1.port, 'POST', '/api/coding/runs', {
        title: 'Wave 6 Durable Backend Verification',
        branch: 'v4-dev',
        steps: [
          { stepId: 'plan', title: '架构拆解', ownerAgentId: 'lead', status: 'done' },
          { stepId: 'build', title: 'SQLite 装配', ownerAgentId: 'worker-1', dependsOn: ['plan'], status: 'running' },
        ],
      }, app1.token);
      assert.equal(runRes.status, 201);
      assert.equal(runRes.json.run.persistence, 'sqlite-wal');
      assert.ok(runRes.json.run.checkpointsCount >= 1, '创建任务应写入初始检查点');
      createdRunId = runRes.json.run.id;

      const pauseRes = await httpReq(app1.port, 'POST', `/api/coding/runs/${createdRunId}/pause`, {}, app1.token);
      assert.equal(pauseRes.status, 200);
      assert.equal(pauseRes.json.run.status, 'paused');
      assert.ok(pauseRes.json.run.checkpointsCount >= 2, '暂停应追加 pause checkpoint');

      const resumeRes = await httpReq(app1.port, 'POST', `/api/coding/runs/${createdRunId}/resume`, {}, app1.token);
      assert.equal(resumeRes.status, 200);
      assert.equal(resumeRes.json.run.status, 'running');

      // 1c. 触发真实 ReviewEngine（含真实 SHA-256 snapshotHash 与 receipt）
      const revRes = await httpReq(app1.port, 'POST', '/api/coding/review/trigger', {
        trigger: 'afterWaveComplete',
        targetRef: 'HEAD',
        idempotencyKey: 'v42-real-review-idem-1',
      }, app1.token);
      assert.equal(revRes.status, 200);
      assert.equal(revRes.json.ok, true);
      assert.ok(typeof revRes.json.run.snapshotHash === 'string' && revRes.json.run.snapshotHash.length >= 16);
      assert.ok(revRes.json.run.receipt && typeof revRes.json.run.receipt.digest === 'string');
      createdReviewId = revRes.json.run.id;

      // 1d. 创建 worktree 记录（持久落盘）
      const wtRes = await httpReq(app1.port, 'POST', '/api/coding/worktrees', {
        branch: 'feat/v42-durable-wt',
        baseRef: 'HEAD',
        taskId: createdRunId,
      }, app1.token);
      assert.equal(wtRes.status, 201);
      createdWorktreeId = wtRes.json.worktree.id;

      // 1e. 真实执行内置 ProjectHooksEngine（告别 12ms 假回执）
      const hookRes = await httpReq(app1.port, 'POST', '/api/coding/hooks/test', {
        id: 'privacy-preflight',
      }, app1.token);
      assert.equal(hookRes.status, 200);
      assert.equal(hookRes.json.ok, true);
      assert.ok(typeof hookRes.json.scanner === 'string' && hookRes.json.scanner.length > 0, '必须走真实隐私扫描器而非内存假壳');
      assert.ok(Number.isInteger(hookRes.json.checkedFiles), '必须返回真实检查文件数');
    } finally {
      await app1.close();
    }

    // ── 实例 #2：彻底重建 server，验证全部 runs / reviews / worktrees / config 100% 持久读回 ──
    const app2 = await bootServerAt(dataDir);
    try {
      const cfgAfter = await httpReq(app2.port, 'GET', '/api/coding/config');
      assert.equal(cfgAfter.status, 200);
      assert.equal(cfgAfter.json.config.revision, 2);
      assert.equal(cfgAfter.json.config.preferences.maxConcurrentSubtasks, 6);
      assert.equal(cfgAfter.json.config.review.reviewUntilClean, true);

      const runsAfter = await httpReq(app2.port, 'GET', '/api/coding/runs');
      assert.equal(runsAfter.status, 200);
      assert.equal(runsAfter.json.persistence, 'sqlite-wal');
      assert.ok(runsAfter.json.runs.some((r) => r.id === createdRunId), '重建 server 后必须读回历史 run');

      const singleRun = await httpReq(app2.port, 'GET', `/api/coding/runs/${createdRunId}`);
      assert.equal(singleRun.status, 200);
      assert.equal(singleRun.json.run.status, 'running');
      assert.equal(singleRun.json.run.steps.length, 2);
      assert.ok(singleRun.json.run.checkpointsCount >= 2);

      const reviewsAfter = await httpReq(app2.port, 'GET', '/api/coding/review/runs');
      assert.equal(reviewsAfter.status, 200);
      assert.ok(reviewsAfter.json.runs.some((r) => r.id === createdReviewId), '重建 server 后必须读回历史 review');

      // 幂等键跨重启依然生效
      const revDup = await httpReq(app2.port, 'POST', '/api/coding/review/trigger', {
        trigger: 'afterWaveComplete',
        targetRef: 'HEAD',
        idempotencyKey: 'v42-real-review-idem-1',
      }, app2.token);
      assert.equal(revDup.status, 200);
      assert.equal(revDup.json.idempotent, true);
      assert.equal(revDup.json.run.id, createdReviewId);

      const wtsAfter = await httpReq(app2.port, 'GET', '/api/coding/worktrees');
      assert.equal(wtsAfter.status, 200);
      assert.ok(wtsAfter.json.worktrees.some((w) => w.id === createdWorktreeId), '重建 server 后必须读回历史 worktree');

      // ── SOUL_READONLY=1 严格 fail-closed 拒写（且 GET 仍可读） ──
      process.env.AGENT_SOUL_READONLY = '1';
      const roActions = [
        { method: 'POST', path: '/api/coding/runs', body: { title: 'Should Block' } },
        { method: 'POST', path: '/api/coding/worktrees', body: { branch: 'feat/ro-block' } },
        { method: 'POST', path: '/api/coding/hooks/test', body: { id: 'privacy-preflight' } },
        { method: 'POST', path: `/api/coding/worktrees/${createdWorktreeId}/integrate`, body: {} },
        { method: 'POST', path: '/api/coding/review/trigger', body: { trigger: 'manual' } },
      ];
      for (const act of roActions) {
        const res = await httpReq(app2.port, act.method, act.path, act.body, app2.token);
        assert.equal(res.status, 403, `${act.method} ${act.path} 在只读模式下必须返回 403`);
        assert.equal(res.json.code, 'SOUL_READONLY');
      }

      const roRead = await httpReq(app2.port, 'GET', `/api/coding/runs/${createdRunId}`);
      assert.equal(roRead.status, 200);
      assert.equal(roRead.json.run.id, createdRunId);
    } finally {
      await app2.close();
    }

    // ── 脱敏守卫：凭据 / 私钥 / 本机绝对路径绝不透出 ──
    delete process.env.AGENT_SOUL_READONLY;
    const fakeWinPath = ['C:', 'Users', 'alice_secret', 'repo', 'key.mjs'].join('\\');
    const fakePrivKeyHeader = ['-----BEGIN', 'RSA PRIVATE', 'KEY-----'].join(' ');
    const fakeBearer = ['Bearer', 'secretToken1234567890'].join(' ');
    const fakeSk = ['sk', 'liveSecretKey999999'].join('-');
    const ctrl = createCodingController({
      reviewExecutor: async () => ({
        status: 'changes_requested',
        counts: { P0: 1, P1: 0, P2: 0, P3: 0 },
        findings: [{
          id: 'sec-1',
          severity: 'P0',
          file: fakeWinPath,
          line: 9,
          title: `Leaked ${fakePrivKeyHeader} and ${fakeBearer} and ${fakeSk}`,
        }],
      }),
    });
    const revSec = await ctrl.triggerReview({ trigger: 'manual' });
    const serialized = JSON.stringify(revSec);
    assert.equal(serialized.includes(fakePrivKeyHeader), false, '不得泄露私钥头部');
    assert.equal(serialized.includes('secretToken1234567890'), false, '不得泄露 Bearer token');
    assert.equal(serialized.includes(fakeSk), false, '不得泄露 API key');
    assert.equal(serialized.includes('alice_secret'), false, '不得泄露绝对路径中的用户名');
    ctrl.close();
  } finally {
    if (prevRo === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevRo;
    rmDir(tmpHome);
  }
});

// ============================================================================
// 2. Issue #40 全过程行为监督能力（TaskWatchdog + AgentLoop）
// ============================================================================

test('2a. TaskWatchdog: 相似报错 4-gram 模糊归并（剥离耗时与行列号防绕过）与命令语义归一化', () => {
  const e1 = normalizeBehaviorErrorText('TypeError: Cannot read properties of undefined (reading "id") at src/app.mjs:44:12 in 12ms');
  const e2 = normalizeBehaviorErrorText('TypeError: Cannot read properties of undefined (reading "id") at src/app.mjs:98:3 in 1.4s');
  assert.equal(e1, e2, '仅行列号与耗时不同的报错归一化后应完全等价');
  assert.ok(containment(grams(e1), grams(e2)) >= 0.78);

  // 命令/脚本语义归一化：提取 command/CommandLine/cmd/code/script，清洗空白与 10-13 位时间戳
  const sig1 = normalizeCommandSignature('run_shell', { command: 'node   --test  test/a.test.mjs  --seed=1734123456789' });
  const sig2 = normalizeCommandSignature('run_shell', { CommandLine: 'node --test test/a.test.mjs --seed=1799999999999' });
  assert.equal(sig1, sig2, '空白与 13 位时间戳差异必须归一化为同一签名');
  assert.equal(classifyBehaviorToolCall('run_shell', { cmd: 'node --test foo.test.mjs' }).isTest, true);
  assert.equal(classifyBehaviorToolCall('run_code', { script: 'fs.writeFileSync("a.txt", "ok")' }).isWrite, true);

  // 连续 3 次不同行号/耗时的相似报错触发 error_loop
  let now = 1_700_000_000_000;
  const wd = createTaskWatchdog({ now: () => now });
  const v1 = wd.observeToolOutcome({
    toolName: 'run_shell',
    args: { command: 'node script.mjs' },
    ok: false,
    output: 'TypeError: Cannot read properties of undefined (reading "id") at src/app.mjs:44:12 took 12ms',
    step: 1,
  });
  assert.equal(v1.triggered, false);

  const v2 = wd.observeToolOutcome({
    toolName: 'run_shell',
    args: { command: 'node script.mjs' },
    ok: false,
    output: 'TypeError: Cannot read properties of undefined (reading "id") at src/app.mjs:62:7 took 1.4s',
    step: 2,
  });
  assert.equal(v2.triggered, false);

  const v3 = wd.observeToolOutcome({
    toolName: 'run_shell',
    args: { command: 'node script.mjs' },
    ok: false,
    output: 'TypeError: Cannot read properties of undefined (reading "id") at src/app.mjs:108:21 took 845ms',
    step: 3,
  });
  assert.equal(v3.triggered, true);
  assert.equal(v3.action, 'NUDGE');
  assert.equal(v3.primary.kind, 'error_loop');
  assert.ok(v3.primary.evidence.similarity >= 0.78);
});

test('2b. TaskWatchdog: redundant_testing 3 种模式全覆盖 + 正常 TDD 改→测→改→测零误报', () => {
  // 模式 1: test_without_edit（未改代码连续跑同一测试，即使时间戳/空白不同）
  {
    const wd = createTaskWatchdog();
    const r1 = wd.observeToolOutcome({
      toolName: 'run_shell',
      args: { command: 'node --test test/a.test.mjs --ts=1734123456789' },
      ok: true,
      output: 'ℹ pass 3\nℹ fail 0',
      step: 1,
    });
    assert.equal(r1.triggered, false);
    const r2 = wd.observeToolOutcome({
      toolName: 'run_shell',
      args: { command: 'node   --test  test/a.test.mjs --ts=1734999999999' },
      ok: true,
      output: 'ℹ pass 3\nℹ fail 0',
      step: 2,
    });
    assert.equal(r2.triggered, true);
    assert.equal(r2.primary.kind, 'redundant_testing');
    assert.equal(r2.primary.subkind, 'test_without_edit');
  }

  // 模式 2: over_testing_after_pass（测绿后未改代码仍换着命令追加 2 轮测试）
  {
    const wd = createTaskWatchdog({ maxAnyTestWithoutEdit: 5 });
    wd.observeToolOutcome({ toolName: 'run_shell', args: { command: 'node --test test/a.test.mjs' }, ok: true, output: 'all 5 tests passed', step: 1 });
    const extra1 = wd.observeToolOutcome({ toolName: 'run_shell', args: { command: 'node --test test/b.test.mjs' }, ok: true, output: 'all 2 tests passed', step: 2 });
    assert.equal(extra1.triggered, false);
    const extra2 = wd.observeToolOutcome({ toolName: 'run_shell', args: { command: 'node --test test/c.test.mjs' }, ok: true, output: 'all 4 tests passed', step: 3 });
    assert.equal(extra2.triggered, true);
    assert.equal(extra2.primary.kind, 'redundant_testing');
    assert.equal(extra2.primary.subkind, 'over_testing_after_pass');
  }

  // 模式 3: repeated_test_failure（即便中间改了代码，同类测试连续 3 次同样报错仍被精准捕获）
  {
    const wd = createTaskWatchdog();
    for (let i = 1; i <= 3; i++) {
      wd.observeToolOutcome({ toolName: 'edit_file', args: { path: 'src/a.mjs', round: i }, ok: true, output: 'edited', step: i * 2 - 1 });
      const tRes = wd.observeToolOutcome({
        toolName: 'run_shell',
        args: { command: 'node --test test/a.test.mjs' },
        ok: false,
        output: `AssertionError: expected 200 to equal 500 at test/a.test.mjs:${10 + i}:5 (${10 * i}ms)`,
        step: i * 2,
      });
      if (i < 3) {
        assert.equal(tRes.triggered, false);
      } else {
        assert.equal(tRes.triggered, true);
        assert.ok(tRes.signals.some((s) => s.kind === 'redundant_testing' && s.subkind === 'repeated_test_failure'));
      }
    }
  }

  // 正常 TDD（改→测[不同报错]→改→测[pass]→改→测[pass]）：严格零误报！
  {
    const wd = createTaskWatchdog();
    const tddSteps = [
      { toolName: 'edit_file', args: { path: 'src/calc.mjs', v: 1 }, ok: true, output: 'updated' },
      { toolName: 'run_shell', args: { command: 'node --test test/calc.test.mjs' }, ok: false, output: 'ReferenceError: add is not defined at src/calc.mjs:1:1' },
      { toolName: 'edit_file', args: { path: 'src/calc.mjs', v: 2 }, ok: true, output: 'updated' },
      { toolName: 'run_shell', args: { command: 'node --test test/calc.test.mjs' }, ok: false, output: 'AssertionError: multiply returned NaN instead of 42 at src/calc.mjs:8:2' },
      { toolName: 'edit_file', args: { path: 'src/calc.mjs', v: 3 }, ok: true, output: 'updated' },
      { toolName: 'run_shell', args: { command: 'node --test test/calc.test.mjs' }, ok: true, output: 'ℹ pass 4\nℹ fail 0' },
      { toolName: 'edit_file', args: { path: 'src/calc.mjs', v: 4 }, ok: true, output: 'refactored' },
      { toolName: 'run_shell', args: { command: 'node --test test/calc.test.mjs' }, ok: true, output: 'ℹ pass 4\nℹ fail 0' },
    ];
    tddSteps.forEach((s, idx) => {
      const verdict = wd.observeToolOutcome({ ...s, step: idx + 1 });
      assert.equal(verdict.triggered, false, `正常 TDD 第 ${idx + 1} 步绝不误报`);
    });
  }
});

test('2c. TaskWatchdog: 活跃写操作宽限 (+5 步) + 渐进冷却轻推 (60s/3步) + 2 次轻推后硬刹车 breakTurn', () => {
  // 1) 活跃写操作宽限（activeWriteStepBonus = 5）
  const wdNoWrite = createTaskWatchdog({ noProgressStepLimit: 4, activeWriteStepBonus: 5 });
  for (let i = 0; i < 4; i++) wdNoWrite.recordProgress({ kind: 'noop', summary: 'idle' });
  assert.equal(wdNoWrite.checkHealth().status, 'stop', '无写操作时达到基础上限 4 即应停机');

  const wdWithWrite = createTaskWatchdog({ noProgressStepLimit: 4, activeWriteStepBonus: 5 });
  wdWithWrite.observeToolOutcome({ toolName: 'write_file', args: { path: 'a.mjs' }, ok: true, output: 'ok', step: 1 });
  for (let i = 0; i < 8; i++) wdWithWrite.recordProgress({ kind: 'noop', summary: 'working' });
  assert.equal(wdWithWrite.checkHealth().status, 'healthy', '有活跃写操作时享有 +5 步宽限（总阈值 9），第 8 步仍健康');
  wdWithWrite.recordProgress({ kind: 'noop', summary: 'working' });
  assert.equal(wdWithWrite.checkHealth().status, 'stop', '超过 4+5=9 步后正常硬停');

  // 2) 冷却防刷屏 + 2 次轻推后硬刹车 breakTurn
  let now = 1_700_000_000_000;
  const wd = createTaskWatchdog({
    now: () => now,
    cooldownMs: 60_000,
    cooldownMinSteps: 3,
    maxNudges: 2,
  });

  // Step 1: 首次跑测正常
  wd.observeToolOutcome({ toolName: 'run_shell', args: { command: 'node --test a.mjs' }, ok: true, output: 'all tests passed', step: 1 });
  // Step 2: 未改代码第 2 次跑同一测试 -> 第 1 次轻推 (nudgeCount = 1)
  const n1 = wd.observeToolOutcome({ toolName: 'run_shell', args: { command: 'node --test a.mjs' }, ok: true, output: 'all tests passed', step: 2 });
  assert.equal(n1.action, 'NUDGE');
  assert.equal(n1.nudgeCount, 1);
  assert.equal(n1.breakTurn, false);

  // Step 3 (仅过 5s 且只推进 1 步): 处于冷却期 -> COOLDOWN 不刷屏
  now += 5_000;
  const cd = wd.observeToolOutcome({ toolName: 'run_shell', args: { command: 'node --test a.mjs' }, ok: true, output: 'all tests passed', step: 3 });
  assert.equal(cd.action, 'COOLDOWN');
  assert.equal(cd.inCooldown, true);
  assert.equal(cd.nudgeCount, 1);

  // Step 5 (已推进 >= 3 步): 冷却解除 -> 第 2 次轻推 (nudgeCount = 2)
  const n2 = wd.observeToolOutcome({ toolName: 'run_shell', args: { command: 'node --test a.mjs' }, ok: true, output: 'all tests passed', step: 5 });
  assert.equal(n2.action, 'NUDGE');
  assert.equal(n2.nudgeCount, 2);
  assert.equal(n2.breakTurn, false);

  // Step 6 但时间推进 61s (>= cooldownMs): 已满 2 次轻推 -> 硬刹车 breakTurn!
  now += 61_000;
  const brk = wd.observeToolOutcome({ toolName: 'run_shell', args: { command: 'node --test a.mjs' }, ok: true, output: 'all tests passed', step: 6 });
  assert.equal(brk.action, 'BREAK_TURN');
  assert.equal(brk.breakTurn, true);
  assert.equal(brk.stopped, true);
  assert.equal(brk.stopReason, 'watchdog_behavior_break');
  assert.equal(wd.getStats().nudgeCount, 2);
  assert.equal(wd.getStats().behaviorBroken, true);
});

test('2d. AgentLoop 集成: 行为监督轻推注入包尾、2 次轻推后硬刹车，并透出实时 watchdog 遥测', async () => {
  const tmpDir = makeTmpDir('as-v42-loop-wd-');
  try {
    const store = new SessionStore(tmpDir);
    const sid = store.create({ id: 'sess-wd-behavior', title: 'wd test' }).id;
    store.append(sid, FRAME.USER, { text: '请执行测试验证' });

    const tools = new ToolRegistry();
    tools.register({
      name: 'run_shell',
      description: 'mock shell',
      effect: 'read',
      parameters: { type: 'object', properties: { command: { type: 'string' } } },
      handler: async () => ({ ok: true, content: 'ℹ pass 3\nℹ fail 0' }),
    });

    let callNum = 0;
    const seenTails = [];
    const mockLlm = {
      provider: 'mock',
      model: 'mock-model',
      ready: () => true,
      async chatRetry(_msgs, _specs, _onDelta, _retries, callOpts) {
        callNum += 1;
        seenTails.push(callOpts && callOpts.runtimeTail ? String(callOpts.runtimeTail.text || '') : '');
        return {
          text: '',
          toolCalls: [{ id: `tc-${callNum}`, name: 'run_shell', args: { command: 'node --test test/demo.test.mjs' } }],
          usage: { prompt_tokens: 120, completion_tokens: 20 },
        };
      },
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools, config: { dataDir: tmpDir, quiet: true } });
    const events = [];
    const wd = createTaskWatchdog({ cooldownMs: 0, cooldownMinSteps: 1, maxNudges: 2 });

    const out = await loop.turn(sid, (ev) => events.push(ev), {
      watchdog: wd,
      maxSteps: 10,
      toolPolicy: { allowRead: true, allowWrite: true, allowExec: true },
    });

    assert.equal(out.watchdogStopped, true, '2 次轻推后必须触发 Watchdog 硬刹车停止回合');
    assert.equal(out.breakTurn, true);
    assert.equal(out.stopReason, 'watchdog_behavior_break');
    assert.equal(events.filter((e) => e.type === 'watchdog_nudge').length, 2, '应发射 2 次 watchdog_nudge 事件');
    assert.equal(events.filter((e) => e.type === 'watchdog_behavior_break').length, 1, '应发射 1 次 watchdog_behavior_break 事件');
    assert.ok(seenTails.some((t) => t.includes('[WATCHDOG_NUDGE')), '轻推指令应经 runtimeTail 包尾注入');

    const snap = loop.getSessionEngineSnapshot(sid);
    assert.ok(snap && snap.watchdog, 'engine snapshot 必须透出 watchdog 遥测');
    assert.equal(snap.watchdog.nudgeCount, 2);
  } finally {
    rmDir(tmpDir);
  }
});

// ============================================================================
// 3. VCTX / dSB 三态记忆打包生产合流 + 6 槽遥测 + HTTP 透出
// ============================================================================

test('3a. context-manager: 默认启用 dSB 三态记忆打包，生成 +1/0/-1 决策摘要与六槽遥测且不破坏前缀指纹', () => {
  assert.equal(DEFAULT_CONTEXT_MANAGER_OPTS.packerMode, 'dsb', 'packerMode 应默认安全启用 dsb');

  const tmpDir = makeTmpDir('as-v42-vctx-');
  try {
    const store = new SessionStore(tmpDir);
    const sid = store.create({ id: 'sess-dsb-slots', title: 'dsb slots test' }).id;
    store.append(sid, FRAME.USER, { text: '请帮我核对端口配置与最新架构约束' });
    store.append(sid, FRAME.ASSISTANT, { text: '好的，我先查看上下文与记忆锚点。' });
    store.append(sid, FRAME.USER, { text: '继续检查当前状态' });

    const toolsSpec = [
      { type: 'function', function: { name: 'read_file', description: 'read file', parameters: { type: 'object', properties: { path: { type: 'string' } } } } },
    ];

    const candidatesA = [
      { id: 'hard-rule-1', ptr: 'v4log:s#seq=10', text: '禁止读取或打印任何 API Key 与私钥', score: 0.98, tokenCost: 48, isHardConstraint: true },
      { id: 'fact-port', ptr: 'v4log:s#seq=22', text: 'AgentSoul Core 生产监听端口为 7310', score: 0.85, tokenCost: 44 },
      { id: 'old-port', ptr: 'v4log:s#seq=3', text: '早期测试端口 7300 已废弃', score: 0.25, tokenCost: 90, isSuperseded: true, supersededWarning: '端口 7300 已废弃，请统一使用 7310。' },
      { id: 'tail-note-1', ptr: 'v4log:s#seq=50', text: '一般背景说明条目，预算紧张时自动折卷为门牌指针。'.repeat(6), score: 0.22, tokenCost: 180 },
      { id: 'tail-note-2', ptr: 'v4log:s#seq=51', text: '次要背景说明条目，预算紧张时自动折卷为门牌指针。'.repeat(6), score: 0.20, tokenCost: 180 },
    ];
    const couplingsA = [{ uIdx: 2, vIdx: 1, weight: -0.85 }];

    const p1 = prepareHarnessContext({
      store,
      sessionId: sid,
      persona: '你是长期运行的工程助手。',
      manual: '核心工具说明书。',
      index: '常驻骨架索引。',
      tools: toolsSpec,
      maxTokens: 12000,
      memoryCandidates: candidatesA,
      memoryCouplings: couplingsA,
      memoryBudget: 200,
      runtimeTail: true,
    });

    // 校验 dSB 决策摘要 (+1 全文 / 0 门牌指针 / -1 冲突警示)
    assert.ok(p1.dsbDecisionSummary, '必须生成 dsbDecisionSummary');
    assert.equal(p1.dsbDecisionSummary.ok, true);
    assert.equal(p1.dsbDecisionSummary.mode, 'dsb');
    assert.equal(p1.dsbDecisionSummary.zeroSilentDrop, true);
    assert.ok(p1.dsbDecisionSummary.triStateCounts['+1'] >= 2, '应包含 +1 全文注入项');
    assert.ok(p1.dsbDecisionSummary.triStateCounts['0'] >= 1, '应包含 0 门牌指针折叠项');
    assert.ok(p1.dsbDecisionSummary.triStateCounts['-1'] >= 1, '应包含 -1 冲突警示项');
    assert.ok(Array.isArray(p1.dsbDecisionSummary.decisions) && p1.dsbDecisionSummary.decisions.length === candidatesA.length);

    // 校验六槽（system / tools / staticSkeleton / history / dynamicTail / memory）与 Prefix Cache 锁死边界
    assert.ok(p1.sixSlots, '必须生成 sixSlots 遥测快照');
    for (const slotName of ['system', 'tools', 'staticSkeleton', 'history', 'dynamicTail', 'memory']) {
      assert.ok(p1.sixSlots.slots[slotName], `sixSlots.slots 必须包含 ${slotName}`);
      assert.equal(typeof p1.sixSlots.tokens[slotName], 'number');
      assert.equal(typeof p1.sixSlots.ratios[slotName], 'number');
    }
    assert.ok(p1.sixSlots.tokens.tools > 0, 'tools 槽应统计规范化工具 schema token');
    assert.ok(p1.sixSlots.tokens.memory > 0, 'memory 槽应统计 dSB 记忆占用 token');
    assert.equal(p1.sixSlots.prefixCacheBoundary.boundarySlot, 'staticSkeleton');
    assert.equal(p1.sixSlots.prefixCacheBoundary.dynamicTailExcludedFromPrefix, true);
    assert.ok(p1.sixSlots.vctxArbitration && p1.sixSlots.vctxArbitration.overflow === false);

    // 99% 前缀复用边界：更换不同 memoryCandidates 不得改变正文 messages 的 prefixFingerprint！
    const p2 = prepareHarnessContext({
      store,
      sessionId: sid,
      persona: '你是长期运行的工程助手。',
      manual: '核心工具说明书。',
      index: '常驻骨架索引。',
      tools: toolsSpec,
      maxTokens: 12000,
      memoryCandidates: [candidatesA[0]],
      memoryBudget: 200,
      runtimeTail: true,
    });
    const fp1 = computePrefixFingerprint(p1.messages, toolsSpec);
    const fp2 = computePrefixFingerprint(p2.messages, toolsSpec);
    assert.equal(fp1.fullHash, fp2.fullHash, 'dSB 记忆打包走 runtimeTail，正文前缀指纹必须 100% 逐字节不变');
  } finally {
    rmDir(tmpDir);
  }
});

test('3b. HTTP 遥测透出: /api/sessions/:id/vitals、/api/context/vitals 与 /api/huanqi/panel（含外层 context-http）透出 sixSlots 与 dsbDecisionSummary', async () => {
  const tmpHome = makeTmpDir('as-v42-http-vctx-');
  const dataDir = path.join(tmpHome, 'data');

  const store = new SessionStore(dataDir);
  const sid = store.create({ id: 'sess-telemetry-live', title: 'telemetry live test' }).id;
  store.append(sid, FRAME.USER, { text: '核对实时遥测六槽和 dSB 三态决策' });

  const mockLlm = {
    provider: 'mock-v42',
    model: 'mock-v42-chat',
    ready: () => true,
    async chatRetry() {
      return {
        text: '已核对完毕。',
        toolCalls: [],
        usage: { prompt_tokens: 320, completion_tokens: 18, prompt_cache_hit_tokens: 280 },
      };
    },
  };

  const app = await bootServerAt(dataDir, { store, llm: mockLlm });
  try {
    // 跑一次带 memoryCandidates 的真实 turn，让 loop.__sessionEngineSnapshots 落入完整采样
    await app.loop.turn(sid, () => {}, {
      memoryCandidates: [
        { id: 'm-hard', ptr: 'v4log:s#seq=1', text: '安全硬红线约束', score: 0.99, tokenCost: 30, isHardConstraint: true },
        { id: 'm-old', ptr: 'v4log:s#seq=2', text: '过时配置项', score: 0.2, tokenCost: 80, isSuperseded: true, supersededWarning: '旧配置已废弃' },
        { id: 'm-fold', ptr: 'v4log:s#seq=3', text: '长背景材料'.repeat(25), score: 0.25, tokenCost: 190 },
      ],
      memoryBudget: 160,
    });

    // 1) GET /api/sessions/:id/vitals
    const rSessVitals = await httpReq(app.port, 'GET', `/api/sessions/${encodeURIComponent(sid)}/vitals`);
    assert.equal(rSessVitals.status, 200);
    assert.equal(rSessVitals.json.ok, true);
    assert.equal(rSessVitals.json.sessionId, sid);
    assert.ok(rSessVitals.json.sixSlots && rSessVitals.json.sixSlots.slots.memory, '/api/sessions/:id/vitals 必须透出 sixSlots');
    assert.ok(rSessVitals.json.prefixCacheBoundary && rSessVitals.json.prefixCacheBoundary.boundarySlot === 'staticSkeleton');
    assert.ok(rSessVitals.json.dsbDecisionSummary, '/api/sessions/:id/vitals 必须透出 dsbDecisionSummary');
    assert.equal(rSessVitals.json.dsbDecisionSummary.mode, 'dsb');
    assert.ok(rSessVitals.json.dsbDecisionSummary.triStateCounts['+1'] >= 1);

    // 2) GET /api/context/vitals（向后兼容已有字段 + 增量 sixSlots / dsbDecisionSummary）
    const rCtxVitals = await httpReq(app.port, 'GET', `/api/context/vitals?sessionId=${encodeURIComponent(sid)}`);
    assert.equal(rCtxVitals.status, 200);
    assert.equal(rCtxVitals.json.ok, true);
    assert.ok(rCtxVitals.json.workingSet, '必须保留原有 workingSet 字段');
    assert.ok(rCtxVitals.json.sixSlots, '必须增量附加 sixSlots');
    assert.ok(rCtxVitals.json.dsbDecisionSummary, '必须增量附加 dsbDecisionSummary');

    // 3) GET /api/huanqi/panel（server.mjs 兜底路由）
    const rPanel = await httpReq(app.port, 'GET', `/api/huanqi/panel?sessionId=${encodeURIComponent(sid)}`);
    assert.equal(rPanel.status, 200);
    assert.equal(rPanel.json.ok, true);
    assert.ok(rPanel.json.sixSlots && rPanel.json.sixSlots.tokens.memory > 0, '/api/huanqi/panel 必须透出 sixSlots');
    assert.ok(rPanel.json.dsbDecisionSummary && rPanel.json.dsbDecisionSummary.triStateCounts['-1'] >= 1, '/api/huanqi/panel 必须透出 dsbDecisionSummary');

    // 4) 外层 context-http.mjs 的 handleContextApi('/api/huanqi/panel') 同样透出 sixSlots 与 dsbDecisionSummary
    const fakeReq = new EventEmitter();
    fakeReq.method = 'GET';
    fakeReq.url = `/api/huanqi/panel?sessionId=${encodeURIComponent(sid)}`;
    fakeReq.headers = {};
    let outerStatus = 0;
    let outerBody = '';
    const fakeRes = {
      writeHead(code) { outerStatus = code; },
      end(chunk = '') { outerBody += String(chunk || ''); },
    };
    const handledOuter = await handleContextApi(fakeReq, fakeRes, {
      dispatch: { candidates: async () => ({ ok: true, items: [] }) },
      loop: app.loop,
      store: app.store,
      tools: app.tools,
      config: app.config,
      llm: mockLlm,
    });
    assert.equal(handledOuter, true);
    assert.equal(outerStatus, 200);
    const outerJson = JSON.parse(outerBody);
    assert.equal(outerJson.ok, true);
    assert.ok(outerJson.sixSlots && outerJson.sixSlots.slots.system);
    assert.ok(outerJson.dsbDecisionSummary && outerJson.dsbDecisionSummary.mode === 'dsb');
  } finally {
    await app.close();
    rmDir(tmpHome);
  }
});
