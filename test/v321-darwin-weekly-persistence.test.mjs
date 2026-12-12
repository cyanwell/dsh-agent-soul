import { fingerprintDarwinDataset, getDarwinApprovalBinding, darwinApprovalPayload } from '../src/db/echo-evolution.mjs';
import { createHash } from 'node:crypto';
// test/v321-darwin-weekly-persistence.test.mjs —— Darwin-ECHO 每周自动进化持久化与跨关机到期调度回归测试
// 全程只在 os.tmpdir() 隔离目录运行，绝不触碰生产数据，绝不发起任何外部网络调用。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import {
  createEchoMemoryKernel,
  getDarwinPolicyFilePath,
} from '../src/memory/echo-kernel.mjs';
import {
  DEFAULT_ECHO_GENOME,
  saveActiveGenome,
} from '../src/db/echo-evolution.mjs';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';

// The test harness provides evaluation provenance and a verifier across the release boundary.
const TEST_PROVENANCE = {
  ...fingerprintDarwinDataset({ corpus: { words: [{ text: 'Review staging turnover records.' }] },
    queries: [{ query: 'Which staging task finished?' }] }),
  embedderBackend: 'onnx',
  embedderSha256: createHash('sha256').update('fixture-model-artifact').digest('hex'),
};
function signTestTicket(binding) {
  const approver = 'release-test-operator';
  const payload = darwinApprovalPayload(approver, binding);
  return { schema: 'echo-darwin-release/1', approver, ...binding,
    signature: createHash('sha256').update('isolated-verifier:' + payload).digest('hex') };
}
function verifyTestTicket(ticket, binding) {
  return ticket.signature === signTestTicket(binding).signature;
}
function approvalFor(genome) {
  return { promoteApproved: true, evaluationProvenance: TEST_PROVENANCE, verifyApprovalTicket: verifyTestTicket,
    approvalTicket: signTestTicket(getDarwinApprovalBinding(genome, TEST_PROVENANCE)) };
}



const DAY_MS = 24 * 60 * 60 * 1000;

function makeTmpDir(prefix = 'echo-darwin-weekly-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function cleanupDir(dir) {
  if (!dir || !fs.existsSync(dir)) return;
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function makeFastMockEvaluator(counterObj) {
  return async (g) => {
    if (counterObj) counterObj.evalCalls += 1;
    const bonus = Math.max(0, 1 - Math.abs((g.exactSymbolBoost || 0.65) - 0.80));
    return {
      metrics: {
        RecallAt5: Math.min(1, 0.72 + 0.25 * bonus),
        MRRAt10: Math.min(1, 0.68 + 0.28 * bonus),
        StaleFactSuppressionRate: 1,
        NegationTop1Acc: 1,
        AbstainPrecision: 1,
        P95LatencyMs: 8,
      },
      diagnostics: { FalseAbstainRate: 0 },
    };
  };
}

async function waitFor(predicate, { timeoutMs = 3000, pollMs = 20 } = {}) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (predicate()) return true;
    await new Promise((r) => setTimeout(r, pollMs));
  }
  return Boolean(predicate());
}

test('1. 默认严格关闭、HTTP POST /api/echo/darwin/policy 原子落盘、模拟 Core 重启自动恢复并挂起调度器', async () => {
  const tmpDir = makeTmpDir();
  const policyFile = getDarwinPolicyFilePath(tmpDir);

  let kernel1 = createEchoMemoryKernel({
    dataDir: tmpDir,
    darwinScheduler: { startupDelayMs: 60_000, checkIntervalMs: 3_600_000 },
  });

  // 1a. 新装用户严格默认关闭，且未显式操作前不落盘、不挂调度器
  const initSnap = kernel1.getDarwinSnapshot();
  assert.equal(initSnap.policy.autoWeeklyEnabled, false);
  assert.equal(initSnap.policy.weeklyIntervalDays, 7);
  assert.equal(initSnap.policy.schedulerActive, false);
  assert.equal(fs.existsSync(policyFile), false, '新装默认关闭不应主动写盘');

  // 1b. 通过 HTTP POST /api/echo/darwin/policy 开启每周自动进化
  const server1 = http.createServer(async (req, res) => {
    const handled = await handleEchoQueryHttp(req, res, {
      config: { dataDir: tmpDir },
      echoKernel: kernel1,
      auth: { check: () => true, needsAuth: () => false },
      readonly: false,
    });
    if (!handled) {
      res.writeHead(404);
      res.end('not found');
    }
  });
  await new Promise((resolve) => server1.listen(0, '127.0.0.1', resolve));
  const base1 = `http://127.0.0.1:${server1.address().port}`;

  let kernel2 = null;
  let server2 = null;
  try {
    const postRes = await fetch(`${base1}/api/echo/darwin/policy`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        autoWeeklyEnabled: true,
        weeklyIntervalDays: 7,
        maxJudgeCases: 12,
      }),
    }).then((r) => r.json());

    assert.equal(postRes.ok, true);
    assert.equal(postRes.policy.autoWeeklyEnabled, true);
    assert.equal(postRes.policy.weeklyIntervalDays, 7);
    assert.equal(postRes.policy.maxJudgeCases, 12);
    assert.equal(postRes.policy.schedulerActive, true);
    assert.ok(postRes.policy.autoEnabledAt, '开启开关时应记录 autoEnabledAt');

    // 验证已原子落盘到 <dataDir>/echo-darwin-policy.json
    assert.equal(fs.existsSync(policyFile), true, '开启后必须落盘 echo-darwin-policy.json');
    const disk1 = JSON.parse(fs.readFileSync(policyFile, 'utf8'));
    assert.equal(disk1.autoWeeklyEnabled, true);
    assert.equal(disk1.weeklyIntervalDays, 7);
    assert.equal(disk1.maxJudgeCases, 12);

    // 1c. 关闭旧 kernel 与 HTTP 服务，模拟 Core 重启
    await new Promise((resolve) => server1.close(resolve));
    kernel1.close();
    kernel1 = null;

    kernel2 = createEchoMemoryKernel({
      dataDir: tmpDir,
      darwinScheduler: { startupDelayMs: 60_000, checkIntervalMs: 3_600_000 },
    });
    const snapAfterRestart = kernel2.getDarwinSnapshot();
    assert.equal(snapAfterRestart.policy.autoWeeklyEnabled, true, '重启后 autoWeeklyEnabled 必须保持 true');
    assert.equal(snapAfterRestart.policy.weeklyIntervalDays, 7);
    assert.equal(snapAfterRestart.policy.maxJudgeCases, 12);
    assert.equal(snapAfterRestart.policy.schedulerActive, true, '重启后调度器必须自动挂载');

    // 通过重启后的 GET /api/echo/darwin/status 核验 UI 读数一致
    server2 = http.createServer(async (req, res) => {
      const handled = await handleEchoQueryHttp(req, res, {
        config: { dataDir: tmpDir },
        echoKernel: kernel2,
        auth: { check: () => true, needsAuth: () => false },
        readonly: false,
      });
      if (!handled) {
        res.writeHead(404);
        res.end('not found');
      }
    });
    await new Promise((resolve) => server2.listen(0, '127.0.0.1', resolve));
    const base2 = `http://127.0.0.1:${server2.address().port}`;
    const statusAfterRestart = await fetch(`${base2}/api/echo/darwin/status`).then((r) => r.json());
    assert.equal(statusAfterRestart.ok, true);
    assert.equal(statusAfterRestart.policy.autoWeeklyEnabled, true);
    assert.equal(statusAfterRestart.policy.schedulerActive, true);
  } finally {
    if (server2) await new Promise((resolve) => server2.close(resolve));
    if (kernel1) kernel1.close();
    if (kernel2) kernel2.close();
    cleanupDir(tmpDir);
  }
});

test('2. 跨关机满 7 天场景：lastEvolutionAt 为 8 天前，重启启动到期检查自动触发进化并落盘更新 lastEvolutionAt', async () => {
  const tmpDir = makeTmpDir();
  const policyFile = getDarwinPolicyFilePath(tmpDir);
  const eightDaysAgoIso = new Date(Date.now() - 8 * DAY_MS).toISOString();

  // 写入持久化状态：用户曾开启每周自动进化，上次进化发生在 8 天前（期间经历多次关机）
  fs.writeFileSync(policyFile, JSON.stringify({
    schemaVersion: 1,
    updatedAt: eightDaysAgoIso,
    autoWeeklyEnabled: true,
    weeklyIntervalDays: 7,
    maxJudgeCases: 20,
    lastEvolutionAt: eightDaysAgoIso,
    lastEvolutionSummary: null,
  }, null, 2), 'utf8');

  const stats = { evalCalls: 0 };
  const kernel = createEchoMemoryKernel({
    dataDir: tmpDir,
    darwinScheduler: {
      startupDelayMs: 25,
      checkIntervalMs: 60_000,
      evolveOptions: {
        generations: 2,
        populationSize: 4,
        seed: 19,
        evaluateGenomeFn: makeFastMockEvaluator(stats),
      },
    },
  });

  let kernelRestarted = null;
  try {
    const beforeSnap = kernel.getDarwinSnapshot();
    assert.equal(beforeSnap.policy.autoWeeklyEnabled, true);
    assert.equal(beforeSnap.policy.schedulerActive, true);
    assert.equal(beforeSnap.policy.lastEvolutionAt, eightDaysAgoIso);

    // 等待启动延迟检查自动触发离线进化并落盘更新 lastEvolutionAt
    const triggered = await waitFor(() => {
      const snap = kernel.getDarwinSnapshot();
      return snap.policy.lastEvolutionAt !== eightDaysAgoIso && !snap.policy.running;
    }, { timeoutMs: 4000, pollMs: 20 });

    assert.equal(triggered, true, '跨关机满 7 天后启动到期检查必须自动触发进化');
    assert.ok(stats.evalCalls > 0, '自动进化应真实执行评估器');

    const afterSnap = kernel.getDarwinSnapshot();
    const updatedMs = Date.parse(afterSnap.policy.lastEvolutionAt);
    assert.ok(Number.isFinite(updatedMs) && updatedMs > Date.parse(eightDaysAgoIso), 'lastEvolutionAt 必须更新为最新时间');
    assert.equal(afterSnap.policy.lastEvolutionSummary.usedLlmJudge, false, '自动每周进化默认不依赖 LLM API Key');

    // 校验磁盘文件已同步原子更新 lastEvolutionAt
    const disk = JSON.parse(fs.readFileSync(policyFile, 'utf8'));
    assert.equal(disk.autoWeeklyEnabled, true);
    assert.equal(disk.lastEvolutionAt, afterSnap.policy.lastEvolutionAt);

    // 再次模拟 Core 重启：由于刚刚跑完未满 7 天，启动检查不应重复触发
    kernel.close();
    const stats2 = { evalCalls: 0 };
    kernelRestarted = createEchoMemoryKernel({
      dataDir: tmpDir,
      darwinScheduler: {
        startupDelayMs: 25,
        checkIntervalMs: 60_000,
        evolveOptions: {
          generations: 2,
          populationSize: 4,
          evaluateGenomeFn: makeFastMockEvaluator(stats2),
        },
      },
    });
    await new Promise((r) => setTimeout(r, 120));
    assert.equal(stats2.evalCalls, 0, '未满 7 天再次重启时不应重复触发自动进化');
    assert.equal(kernelRestarted.getDarwinSnapshot().policy.autoWeeklyEnabled, true);
  } finally {
    kernel.close();
    if (kernelRestarted) kernelRestarted.close();
    cleanupDir(tmpDir);
  }
});

test('3. 关闭开关立即清理定时器并持久化回 false，重启后即使超期也绝不再触发', async () => {
  const tmpDir = makeTmpDir();
  const policyFile = getDarwinPolicyFilePath(tmpDir);
  const tenDaysAgoIso = new Date(Date.now() - 10 * DAY_MS).toISOString();

  const kernel1 = createEchoMemoryKernel({
    dataDir: tmpDir,
    darwinScheduler: { startupDelayMs: 60_000, checkIntervalMs: 3_600_000 },
  });

  let kernel2 = null;
  try {
    // 先开启，再关闭
    const onPolicy = kernel1.setAutoWeeklyPolicy({ enabled: true });
    assert.equal(onPolicy.autoWeeklyEnabled, true);
    assert.equal(onPolicy.schedulerActive, true);

    const offPolicy = kernel1.setAutoWeeklyPolicy({ enabled: false });
    assert.equal(offPolicy.autoWeeklyEnabled, false);
    assert.equal(offPolicy.schedulerActive, false, '关闭开关必须立即清理定时器');

    // 验证磁盘已持久化为 false，再把 lastEvolutionAt 改成 10 天前模拟重启
    const disk = JSON.parse(fs.readFileSync(policyFile, 'utf8'));
    assert.equal(disk.autoWeeklyEnabled, false);
    disk.lastEvolutionAt = tenDaysAgoIso;
    fs.writeFileSync(policyFile, JSON.stringify(disk, null, 2), 'utf8');

    kernel1.close();

    const stats = { evalCalls: 0 };
    kernel2 = createEchoMemoryKernel({
      dataDir: tmpDir,
      darwinScheduler: {
        startupDelayMs: 20,
        checkIntervalMs: 60_000,
        evolveOptions: {
          generations: 2,
          populationSize: 4,
          evaluateGenomeFn: makeFastMockEvaluator(stats),
        },
      },
    });

    const snap2 = kernel2.getDarwinSnapshot();
    assert.equal(snap2.policy.autoWeeklyEnabled, false);
    assert.equal(snap2.policy.schedulerActive, false);

    await new Promise((r) => setTimeout(r, 120));
    assert.equal(stats.evalCalls, 0, '关闭开关重启后绝不应触发自动进化');
  } finally {
    kernel1.close();
    if (kernel2) kernel2.close();
    cleanupDir(tmpDir);
  }
});

test('4. 边界保护：首次开启不瞬间阻塞、对齐离线基因组时间戳、只读模式零写盘、评估器异常不崩溃', async () => {
  const tmpDir = makeTmpDir();
  const policyFile = getDarwinPolicyFilePath(tmpDir);
  const nineDaysAgoIso = new Date(Date.now() - 9 * DAY_MS).toISOString();

  // 4a. 已有离线基因组文件但无策略文件时，启动自动对齐 lastEvolutionAt
  saveActiveGenome(tmpDir, {
    ...approvalFor(DEFAULT_ECHO_GENOME),
    generation: 1,
    promotedAt: nineDaysAgoIso,
    genome: DEFAULT_ECHO_GENOME,
    note: 'offline-cli-run',
  });

  const statsFirst = { evalCalls: 0 };
  const kernelA = createEchoMemoryKernel({
    dataDir: tmpDir,
    darwinScheduler: {
      startupDelayMs: 25,
      checkIntervalMs: 60_000,
      evolveOptions: {
        generations: 1,
        populationSize: 4,
        evaluateGenomeFn: makeFastMockEvaluator(statsFirst),
      },
    },
  });

  let kernelReadonly = null;
  let kernelErr = null;
  try {
    const snapA = kernelA.getDarwinSnapshot();
    assert.equal(snapA.policy.autoWeeklyEnabled, false);
    assert.equal(snapA.policy.lastEvolutionAt, nineDaysAgoIso, '无策略文件时应从 echo-genome.json 对齐最近进化时间戳');

    // 4b. 只读模式下严格零写盘且不挂载自动进化调度器
    kernelReadonly = createEchoMemoryKernel({
      dataDir: tmpDir,
      readonly: true,
      config: { echo: { darwin: { autoWeeklyEnabled: true } } },
      darwinScheduler: {
        startupDelayMs: 20,
        checkIntervalMs: 60_000,
        evolveOptions: { evaluateGenomeFn: makeFastMockEvaluator(statsFirst) },
      },
    });
    assert.equal(kernelReadonly.getDarwinSnapshot().policy.schedulerActive, false, '只读模式不得挂载自动进化调度器');
    assert.equal(fs.existsSync(policyFile), false, '只读模式严格零写盘');
    kernelReadonly.setAutoWeeklyPolicy({ enabled: true });
    assert.equal(fs.existsSync(policyFile), false, '只读模式调用 setAutoWeeklyPolicy 仍必须零写盘');

    // 4c. 无 API Key / 评估器异常时自动触发优雅降级并记录 lastAutoError，绝不崩溃
    const errDir = makeTmpDir('echo-darwin-err-');
    try {
      const errPolicyFile = getDarwinPolicyFilePath(errDir);
      fs.writeFileSync(errPolicyFile, JSON.stringify({
        schemaVersion: 1,
        autoWeeklyEnabled: true,
        weeklyIntervalDays: 7,
        lastEvolutionAt: nineDaysAgoIso,
      }, null, 2), 'utf8');

      kernelErr = createEchoMemoryKernel({
        dataDir: errDir,
        darwinScheduler: {
          startupDelayMs: 20,
          checkIntervalMs: 60_000,
          evolveOptions: {
            evaluateGenomeFn: async () => {
              throw new Error('SIMULATED_EVAL_FAILURE_NO_KEY');
            },
          },
        },
      });
      const handled = await waitFor(() => Boolean(kernelErr.getDarwinSnapshot().policy.lastAutoError), {
        timeoutMs: 2000,
        pollMs: 20,
      });
      assert.equal(handled, true, '自动触发异常必须被优雅捕获并记录 lastAutoError');
      assert.ok(kernelErr.getDarwinSnapshot().policy.lastAutoError.includes('SIMULATED_EVAL_FAILURE_NO_KEY'));
      const errDisk = JSON.parse(fs.readFileSync(errPolicyFile, 'utf8'));
      assert.ok(String(errDisk.lastAutoError || '').includes('SIMULATED_EVAL_FAILURE_NO_KEY'));
    } finally {
      if (kernelErr) kernelErr.close();
      cleanupDir(errDir);
    }
  } finally {
    kernelA.close();
    if (kernelReadonly) kernelReadonly.close();
    cleanupDir(tmpDir);
  }
});

test('5. 首次开启从未跑过（无历史进化）：点击瞬间不阻塞主线程，跨关机满 7 天必触发 + 兼容 config.echo.darwin 启动配置', async () => {
  const tmpDir = makeTmpDir('echo-darwin-first-');
  const policyFile = getDarwinPolicyFilePath(tmpDir);
  const stats1 = { evalCalls: 0 };

  const kernel1 = createEchoMemoryKernel({
    dataDir: tmpDir,
    darwinScheduler: {
      startupDelayMs: 20,
      checkIntervalMs: 60_000,
      evolveOptions: {
        generations: 1,
        populationSize: 4,
        evaluateGenomeFn: makeFastMockEvaluator(stats1),
      },
    },
  });

  let kernel2 = null;
  let kernelCfg = null;
  try {
    // 5a. 从未跑过进化，刚打开开关：等待短延迟也不应立刻跑重型进化卡住主线程
    const p = kernel1.setAutoWeeklyPolicy({ enabled: true });
    assert.equal(p.autoWeeklyEnabled, true);
    assert.equal(p.lastEvolutionAt, null);
    assert.ok(p.autoEnabledAt);
    await new Promise((r) => setTimeout(r, 100));
    assert.equal(stats1.evalCalls, 0, '首次刚开启开关不应立刻阻塞触发');
    kernel1.close();

    // 5b. 模拟每天关机直到第 8 天开机（autoEnabledAt 为 8 天前，lastEvolutionAt 仍为 null）
    const disk = JSON.parse(fs.readFileSync(policyFile, 'utf8'));
    disk.autoEnabledAt = new Date(Date.now() - 8 * DAY_MS).toISOString();
    fs.writeFileSync(policyFile, JSON.stringify(disk, null, 2), 'utf8');

    const stats2 = { evalCalls: 0 };
    kernel2 = createEchoMemoryKernel({
      dataDir: tmpDir,
      darwinScheduler: {
        startupDelayMs: 20,
        checkIntervalMs: 60_000,
        evolveOptions: {
          generations: 1,
          populationSize: 4,
          evaluateGenomeFn: makeFastMockEvaluator(stats2),
        },
      },
    });
    const ran = await waitFor(() => Boolean(kernel2.getDarwinSnapshot().policy.lastEvolutionAt), {
      timeoutMs: 3000,
      pollMs: 20,
    });
    assert.equal(ran, true, '首次开启后跨关机满 7 天必须触发首次自动进化并落盘 lastEvolutionAt');
    assert.ok(stats2.evalCalls > 0);
    const diskAfter = JSON.parse(fs.readFileSync(policyFile, 'utf8'));
    assert.ok(diskAfter.lastEvolutionAt, '首次自动进化完成后必须持久化 lastEvolutionAt');

    // 5c. 无持久化文件时兼容 config.echo.darwin.autoWeeklyEnabled: true 启动读取并自动挂起调度器
    const cfgDir = makeTmpDir('echo-darwin-cfg-');
    try {
      kernelCfg = createEchoMemoryKernel({
        dataDir: cfgDir,
        config: { echo: { darwin: { autoWeeklyEnabled: true, weeklyIntervalDays: 14, maxJudgeCases: 10 } } },
        darwinScheduler: { startupDelayMs: 60_000, checkIntervalMs: 3_600_000 },
      });
      const snapCfg = kernelCfg.getDarwinSnapshot();
      assert.equal(snapCfg.policy.autoWeeklyEnabled, true);
      assert.equal(snapCfg.policy.weeklyIntervalDays, 14);
      assert.equal(snapCfg.policy.maxJudgeCases, 10);
      assert.equal(snapCfg.policy.schedulerActive, true);
    } finally {
      if (kernelCfg) kernelCfg.close();
      cleanupDir(cfgDir);
    }
  } finally {
    kernel1.close();
    if (kernel2) kernel2.close();
    cleanupDir(tmpDir);
  }
});
