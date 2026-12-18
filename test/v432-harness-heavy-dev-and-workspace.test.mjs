import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { EventBus } from '../src/events/bus.mjs';
import { createPluginHost } from '../src/kernel/plugin-host.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { registerCoderTools } from '../src/harness/coder-tools.mjs';
import { registerSoulToolsBridge } from '../src/harness/soul-tools-bridge.mjs';
import {
  inspectWorkspace,
  validateWorkspacePath,
  runTestGate,
  runGitCheckpoint,
  checkCoreRestartReadiness,
  registerHeavyDevTools,
  HEAVY_DEV_TOOL_NAMES,
} from '../src/harness/heavy-dev-tools.mjs';
import { handleHarnessApi } from '../src/harness/http.mjs';
import { resolveGitBin } from '../src/harness/git-service.mjs';
import { isWriteToolCall } from '../src/harness/ptc-runtime.mjs';
import { SOCIAL_READONLY_DENY } from '../src/harness/presets.mjs';
import { CodexEngine } from '../src/team/codex-engine.mjs';
import { createSoulNativeAdapter } from '../plugins/soul-swarm/lib/adapters.mjs';
import { SwarmManager } from '../plugins/soul-swarm/lib/swarm-manager.mjs';

function makeTmpDir(prefix = 'agentsoul-v432-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmSafe(dir) {
  try {
    if (dir && fs.existsSync(dir)) fs.rmSync(dir, { recursive: true, force: true });
  } catch {}
}

function runGit(cwd, args) {
  const gitBin = resolveGitBin();
  return execFileSync(gitBin, args, {
    cwd,
    encoding: 'utf8',
    windowsHide: true,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
}

// ═══════════════════════════════════════════════════════════════════════════
// 1. soul-swarm 原生会话创建修复（SessionStore.create(cwd, preset, { id })）
// ═══════════════════════════════════════════════════════════════════════════
test('1. soul-swarm 原生分身使用真实 SessionStore.create(cwd, preset, opts.id) 精确落盘，零 ?v= hack', async () => {
  const tmpDir = makeTmpDir('agentsoul-v432-swarm-');
  const workDir = path.join(tmpDir, 'workspace');
  fs.mkdirSync(workDir, { recursive: true });

  try {
    // 确认主仓 soul-swarm 下没有任何残余 ?v= 手动版本号 hack
    const swarmFiles = [
      path.join(REPO_ROOT, 'plugins/soul-swarm/index.mjs'),
      path.join(REPO_ROOT, 'plugins/soul-swarm/lib/swarm-manager.mjs'),
      path.join(REPO_ROOT, 'plugins/soul-swarm/lib/adapters.mjs'),
    ];
    for (const f of swarmFiles) {
      const content = fs.readFileSync(f, 'utf8');
      assert.equal(/\?v=\d+/.test(content), false, `${path.basename(f)} 不应包含手动 ?v=N hack`);
    }

    const store = new SessionStore(path.join(tmpDir, 'data'));
    const recordedTurns = [];
    const fakeLoop = {
      async turn(sid, emit) {
        const loaded = store.load(sid);
        assert.ok(loaded, `runTurn 执行时必须能在真实 SessionStore 中加载到会话 ${sid}`);
        recordedTurns.push({ sid, header: loaded.header });
        const reply = 'soul ok from native session';
        store.append(sid, FRAME.ASSISTANT, { text: reply });
        if (emit) emit({ kind: 'assistant', text: reply });
        return { text: reply, steps: 1 };
      },
    };

    const runtime = createHarnessRuntime({
      store,
      loop: fakeLoop,
      tools: new ToolRegistry(),
      dataDir: path.join(tmpDir, 'data'),
    });

    const completed = [];
    const adapter = createSoulNativeAdapter({
      harnessRuntime: runtime,
      store,
      onTurnComplete: (ev) => completed.push(ev),
    });

    const explicitSid = 'swarm-sw_test_001-worker1';
    const spawnRes = await adapter.spawn({
      sessionId: explicitSid,
      cwd: workDir,
      preset: 'yanqing-coder',
      title: '[Swarm/worker1] 原生修复验证',
      prompt: '请回复 soul ok',
    });

    assert.equal(spawnRes.ok, true);
    assert.equal(spawnRes.sessionId, explicitSid);

    // 真实 SessionStore 必须按 exact sid 创建，不能把 sid 误当 cwd 生成随机 s_xxx！
    const loaded = store.load(explicitSid);
    assert.ok(loaded, 'SessionStore.load(explicitSid) 必须命中');
    assert.equal(loaded.header.id, explicitSid);
    assert.equal(loaded.header.cwd, workDir);
    assert.equal(loaded.header.persona, 'yanqing-coder');
    assert.equal(loaded.header.source, 'swarm');
    assert.equal(loaded.header.title, '[Swarm/worker1] 原生修复验证');

    // 等待异步回合完成
    for (let i = 0; i < 40 && completed.length === 0; i++) {
      await new Promise((r) => setTimeout(r, 20));
    }
    assert.equal(completed.length, 1);
    assert.equal(completed[0].ok, true);
    assert.equal(completed[0].sessionId, explicitSid);
    assert.match(completed[0].text, /soul ok/);

    // 通过完整 SwarmManager.addMember(host: 'soul') 端到端验证
    const manager = new SwarmManager({
      dataDir: path.join(tmpDir, 'swarm-data'),
      harnessRuntime: runtime,
      store,
      monitorIntervalMs: 0,
    });
    await manager.init();
    try {
      const created = await manager.createSwarm({ title: 'Soul Native Fix E2E' });
      assert.equal(created.ok, true);
      const addRes = await manager.addMember(created.swarmId, {
        name: 'soultest',
        role: 'engineer',
        host: 'soul',
        cwd: workDir,
        brief: '执行原生验证',
      });
      assert.equal(addRes.ok, true);
      assert.ok(addRes.member && addRes.member.sessionId);
      const swarmSession = store.load(addRes.member.sessionId);
      assert.ok(swarmSession, 'SwarmManager 派生的 soul 分身会话必须真实存在');
      assert.equal(swarmSession.header.id, addRes.member.sessionId);

      // 等待回合结束并切回 waiting、零报错
      for (let i = 0; i < 40; i++) {
        const st = manager.getStatus(created.swarmId);
        const m = st.roster.find((x) => x.name === 'soultest');
        if (m && m.status === 'waiting') break;
        await new Promise((r) => setTimeout(r, 25));
      }
      const finalSt = manager.getStatus(created.swarmId);
      const memberAfter = finalSt.roster.find((x) => x.name === 'soultest');
      assert.equal(memberAfter.status, 'waiting');
      assert.equal(memberAfter.lastError, null);
    } finally {
      await manager.dispose();
    }

    runtime.dispose();
  } finally {
    rmSafe(tmpDir);
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 2. PluginHost 真正穿透子模块的 ESM 热重载 + 旧 revision 缓存清理
// ═══════════════════════════════════════════════════════════════════════════
test('2. PluginHost 子模块穿透热重载：只改 ./lib/helper.mjs 与 ./lib/nested/deep.mjs 立即生效并清理旧缓存目录', async () => {
  const dataDir = makeTmpDir('agentsoul-v432-plugin-reload-');
  const pluginsDir = path.join(dataDir, 'plugins');
  const pluginDir = path.join(pluginsDir, 'multi-mod');
  const libDir = path.join(pluginDir, 'lib');
  const nestedDir = path.join(libDir, 'nested');
  fs.mkdirSync(nestedDir, { recursive: true });

  fs.writeFileSync(
    path.join(pluginDir, 'plugin.json'),
    JSON.stringify({
      id: 'multi-mod',
      name: '多模块热重载夹具',
      version: '1.0.0',
      main: 'index.mjs',
      capabilities: ['tool', 'route'],
    }, null, 2),
    'utf8',
  );

  // index.mjs 保持一字不改，全部逻辑来自深层相对子模块
  fs.writeFileSync(
    path.join(pluginDir, 'index.mjs'),
    [
      "import { computeAnswer } from './lib/helper.mjs';",
      'export function activate(ctx) {',
      '  ctx.registerTool({',
      "    name: 'multi_mod_probe',",
      "    description: '探针工具',",
      "    parameters: { type: 'object', properties: {} },",
      '    handler: async () => computeAnswer(),',
      '  });',
      "  ctx.registerRoute('GET', '/api/p/multi-mod/value', () => computeAnswer());",
      '}',
    ].join('\n'),
    'utf8',
  );

  fs.writeFileSync(
    path.join(libDir, 'helper.mjs'),
    [
      "import { DEEP_TAG } from './nested/deep.mjs';",
      'export function computeAnswer() {',
      "  return { helperVer: 'v1', deepTag: DEEP_TAG };",
      '}',
    ].join('\n'),
    'utf8',
  );

  fs.writeFileSync(
    path.join(nestedDir, 'deep.mjs'),
    "export const DEEP_TAG = 'deep-v1';\n",
    'utf8',
  );

  const tools = new ToolRegistry();
  const bus = new EventBus();
  const host = createPluginHost({ dataDir, tools, bus });

  try {
    const boot = await host.startAll();
    assert.deepEqual(boot.activated, ['multi-mod']);
    assert.equal(boot.scan.errors.length, 0);

    const r1 = await tools.execute('multi_mod_probe', {});
    assert.equal(r1.ok, true);
    assert.deepEqual(JSON.parse(r1.content), { helperVer: 'v1', deepTag: 'deep-v1' });

    const reloadCacheRoot = path.join(pluginsDir, '.reload-cache');
    assert.equal(fs.existsSync(reloadCacheRoot), true);
    const stageDirsRev1 = fs.readdirSync(reloadCacheRoot);
    assert.equal(stageDirsRev1.length, 1);

    // 仅修改子模块 helper.mjs 与深层 nested/deep.mjs（完全不改 index.mjs！）
    fs.writeFileSync(
      path.join(libDir, 'helper.mjs'),
      [
        "import { DEEP_TAG } from './nested/deep.mjs';",
        'export function computeAnswer() {',
        "  return { helperVer: 'v2-reloaded', deepTag: DEEP_TAG };",
        '}',
      ].join('\n'),
      'utf8',
    );
    fs.writeFileSync(
      path.join(nestedDir, 'deep.mjs'),
      "export const DEEP_TAG = 'deep-v2-penetrated';\n",
      'utf8',
    );

    // 确认 discover() 忽略 .reload-cache，不会报「插件目录名不符合 id 规范」
    const rescan = host.discover();
    assert.equal(rescan.errors.length, 0);

    const rel = await host.reload('multi-mod');
    assert.equal(rel.ok, true);
    assert.equal(rel.rev, 2);

    const r2 = await tools.execute('multi_mod_probe', {});
    assert.equal(r2.ok, true);
    assert.deepEqual(JSON.parse(r2.content), { helperVer: 'v2-reloaded', deepTag: 'deep-v2-penetrated' });

    // 旧 revision 暂存目录必须已被清理，只留当前 1 个活跃 staging 目录
    const stageDirsRev2 = fs.readdirSync(reloadCacheRoot);
    assert.equal(stageDirsRev2.length, 1);
    assert.notEqual(stageDirsRev2[0], stageDirsRev1[0]);

    // 故障熔断验证：把子模块改成语法错误再 reload -> 自动保留 v2 健康实例且清理坏 staging 目录
    fs.writeFileSync(path.join(libDir, 'helper.mjs'), 'export function computeAnswer( { SYNTAX BROKEN\n', 'utf8');
    const relBad = await host.reload('multi-mod');
    assert.equal(relBad.ok, false);
    assert.equal(relBad.rolledBack, true);

    const rStillV2 = await tools.execute('multi_mod_probe', {});
    assert.equal(rStillV2.ok, true);
    assert.deepEqual(JSON.parse(rStillV2.content), { helperVer: 'v2-reloaded', deepTag: 'deep-v2-penetrated' });
    assert.equal(fs.readdirSync(reloadCacheRoot).length, 1);

    // disposeAll 后清理本宿主全部 staging 目录
    await host.disposeAll();
    const cacheLeft = fs.existsSync(reloadCacheRoot) ? fs.readdirSync(reloadCacheRoot) : [];
    assert.equal(cacheLeft.length, 0);
  } finally {
    await host.disposeAll().catch(() => {});
    rmSafe(dataDir);
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 3. CodexTeamEngine ROLE_PRESETS 固定 ID 冲突与终态自动轮转修复
// ═══════════════════════════════════════════════════════════════════════════
test('3. codex-engine 终态与预设 ID 自动轮转（worker -> worker-2），同时严格拦截活跃运行态显式重名冲突', () => {
  const tmpDir = makeTmpDir('agentsoul-v432-codex-id-');
  const engine = new CodexEngine({ baseDir: tmpDir });

  try {
    // 首次用预设 worker -> 得到 'worker'
    const id1 = engine._allocateAgentId({ explicitId: '', presetBaseId: 'worker', idPrefix: 'ds' });
    assert.equal(id1, 'worker');

    // 模拟 worker 已跑完进入 done 终态
    engine.agents.set('worker', { id: 'worker', status: 'done', child: null, waiters: [] });

    // 第二次同预设 worker -> 自动轮转为 worker-2，不再报「子代理 ID 已存在: worker」
    const id2 = engine._allocateAgentId({ explicitId: '', presetBaseId: 'worker', idPrefix: 'ds' });
    assert.equal(id2, 'worker-2');

    // 模拟 worker-2 进入 error / aborted / stopped 终态，再拉第三次 -> worker-3
    engine.agents.set('worker-2', { id: 'worker-2', status: 'aborted', child: null, waiters: [] });
    const id3 = engine._allocateAgentId({ explicitId: '', presetBaseId: 'worker', idPrefix: 'ds' });
    assert.equal(id3, 'worker-3');

    // 模拟流水线 ['coder', 'auditor', 'coder']：即使 coder 正在运行，预设不显式锁 ID 也自动轮转不撞名
    engine.agents.set('coder', { id: 'coder', status: 'running', child: {}, waiters: [] });
    const idCoder2 = engine._allocateAgentId({ explicitId: '', presetBaseId: 'coder', idPrefix: 'gpt' });
    assert.equal(idCoder2, 'coder-2');

    // 用户显式指定 id='my-job' 且该任务处于活跃 running 状态 -> 必须严格拒绝！
    engine.agents.set('my-job', { id: 'my-job', status: 'running', child: {}, waiters: [] });
    assert.throws(
      () => engine._allocateAgentId({ explicitId: 'my-job', presetBaseId: '', idPrefix: 'gpt' }),
      /子代理 ID 已存在: my-job/,
    );

    // 一旦 my-job 进入终态 done/stopped，再次显式指定 id='my-job' 自动轮转为 my-job-2，保留历史记录
    engine.agents.set('my-job', { id: 'my-job', status: 'stopped', child: null, waiters: [] });
    const rotatedExplicit = engine._allocateAgentId({ explicitId: 'my-job', presetBaseId: '', idPrefix: 'gpt' });
    assert.equal(rotatedExplicit, 'my-job-2');
  } finally {
    engine.dispose();
    rmSafe(tmpDir);
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 4. harness_spawn_subtask 多轮 Steer 摘要保留（原任务答案不被末轮覆盖）
// ═══════════════════════════════════════════════════════════════════════════
test('4. harness_spawn_subtask 中途 steer 后 summary 同时保留首轮原任务答案与末轮 steer 回执', async () => {
  const tmpDir = makeTmpDir('agentsoul-v432-subtask-summary-');

  try {
    const store = new SessionStore(tmpDir);
    const parentSid = store.create(tmpDir, null, { id: 's_parent_steer_test' }).id;

    let step1DoneResolve;
    const step1Done = new Promise((r) => { step1DoneResolve = r; });
    let allowStep2Resolve;
    const allowStep2 = new Promise((r) => { allowStep2Resolve = r; });

    const multiTurnLoop = {
      async turn(sid, emit, turnOpts) {
        if (sid.includes('single')) {
          const singleAnswer = 'SYNC-OK # AgentSoul 单轮干净答复';
          store.append(sid, FRAME.ASSISTANT, { text: singleAnswer });
          return { text: singleAnswer, steps: 1 };
        }

        // 第 1 轮：完成原任务并写入 FRAME.ASSISTANT
        const firstAnswer = '原任务答复：README 第一行标题为 `# AgentSoul`（已核验）。';
        store.append(sid, FRAME.ASSISTANT, { text: firstAnswer, step: 1 });
        step1DoneResolve();

        // 等待外部 harness_steer 注入
        await allowStep2;
        const steers = typeof turnOpts.consumeSteers === 'function' ? turnOpts.consumeSteers() : [];
        for (const st of steers) {
          store.append(sid, FRAME.USER, { text: st.text, steer: true });
        }

        // 第 2 轮：回应 steer（仅返回末轮文本，模拟真实 AgentLoop 行为）
        const secondAnswer = '收到 Steer 注入，已确认。STEER-RECEIVED-1218';
        store.append(sid, FRAME.ASSISTANT, { text: secondAnswer, step: 2 });
        return { text: secondAnswer, steps: 2 };
      },
    };

    const runtime = createHarnessRuntime({
      store,
      loop: multiTurnLoop,
      tools: new ToolRegistry(),
      dataDir: tmpDir,
    });

    // 场景 A：后台派发 + 中途 steer
    const bg = runtime.spawnSubtask({
      parentSessionId: parentSid,
      sessionId: 's_child_steered',
      task: '读取 README 第一行标题',
      background: true,
    });
    assert.equal(bg.ok, true);

    await step1Done;
    const steerRes = runtime.steer(bg.sessionId, '【Steer 注入测试】请回复 STEER-RECEIVED-1218');
    assert.equal(steerRes.ok, true);
    assert.equal(steerRes.mode, 'injected');
    allowStep2Resolve();

    const finished = await bg.promise;
    assert.equal(finished.ok, true);
    assert.equal(finished.status, 'done');
    assert.equal(finished.steerCount, 1);
    assert.equal(finished.turnSummaries.length, 2);
    assert.match(finished.turnSummaries[0], /# AgentSoul/);
    assert.match(finished.turnSummaries[1], /STEER-RECEIVED-1218/);
    // 关键断言：复合 summary 同时保留原任务答案与 steer 回执！
    assert.match(finished.summary, /# AgentSoul/);
    assert.match(finished.summary, /STEER-RECEIVED-1218/);
    assert.ok(finished.summary.length <= 2000);

    const queried = runtime.getSubtask(bg.subtaskId);
    assert.equal(queried.turnSummaries.length, 2);
    assert.match(queried.summary, /# AgentSoul/);
    assert.match(queried.summary, /STEER-RECEIVED-1218/);

    // 场景 B：单轮无 steer 子任务保持原样干净 summary（不加 [轮次 1] 前缀）
    const single = await runtime.spawnSubtask({
      parentSessionId: parentSid,
      sessionId: 's_child_single',
      task: '同步测试',
      background: false,
    });
    assert.equal(single.ok, true);
    assert.equal(single.turnSummaries.length, 1);
    assert.equal(single.summary, 'SYNC-OK # AgentSoul 单轮干净答复');
    assert.equal(single.summary.startsWith('[轮次 1]'), false);

    runtime.dispose();
  } finally {
    rmSafe(tmpDir);
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 5. Heavy-Dev 工作区探测 + 安全测试门 + Git 检查点/安全回滚 + 核心排空就绪度
// ═══════════════════════════════════════════════════════════════════════════
test('5. Heavy-Dev 工程原语：真实 Git 工作区探测、安全测试门、无副作用 Git 检查点与确认回滚、核心排空就绪度', async () => {
  const repoDir = makeTmpDir('agentsoul-v432-heavydev-');
  const subDir = path.join(repoDir, 'packages', 'sub');
  const testDir = path.join(repoDir, 'test');
  fs.mkdirSync(subDir, { recursive: true });
  fs.mkdirSync(testDir, { recursive: true });

  try {
    // 搭建真实 Git 仓库 + package.json + 测试夹具
    runGit(repoDir, ['init']);
    runGit(repoDir, ['config', 'user.email', 'test@agentsoul.local']);
    runGit(repoDir, ['config', 'user.name', 'AgentSoul Test']);

    fs.writeFileSync(
      path.join(repoDir, 'package.json'),
      JSON.stringify({
        name: 'heavy-dev-fixture',
        version: '0.1.0',
        type: 'module',
        scripts: { test: 'node --test test/pass.test.mjs' },
      }, null, 2),
      'utf8',
    );
    fs.writeFileSync(path.join(repoDir, 'app.mjs'), 'export const VERSION = 1;\n', 'utf8');
    fs.writeFileSync(
      path.join(testDir, 'pass.test.mjs'),
      "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest('passes', () => { assert.equal(1 + 1, 2); });\n",
      'utf8',
    );
    fs.writeFileSync(
      path.join(testDir, 'fail.test.mjs'),
      "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest('fails', () => { assert.equal(1, 2); });\n",
      'utf8',
    );
    fs.writeFileSync(
      path.join(testDir, 'slow.test.mjs'),
      "import test from 'node:test';\ntest('slow', async () => { await new Promise((r) => setTimeout(r, 8000)); });\n",
      'utf8',
    );

    runGit(repoDir, ['add', '.']);
    runGit(repoDir, ['commit', '-m', 'chore: initial baseline']);

    // 制造真实工作区改动（已跟踪修改 + 未跟踪新文件）
    fs.writeFileSync(path.join(repoDir, 'app.mjs'), 'export const VERSION = 2;\n', 'utf8');
    fs.writeFileSync(path.join(repoDir, 'draft-note.txt'), 'untracked draft\n', 'utf8');

    // 5.1 validateWorkspacePath + inspectWorkspace（含子目录向上找 gitRoot！）
    const badPath = validateWorkspacePath(path.join(repoDir, 'does-not-exist'));
    assert.equal(badPath.ok, false);
    assert.equal(badPath.code, 'NOT_FOUND');

    const inspSub = inspectWorkspace(subDir);
    assert.equal(inspSub.ok, true);
    assert.equal(inspSub.git.isGitRepo, true);
    assert.equal(inspSub.git.source, 'git-cli');
    assert.equal(path.resolve(inspSub.git.gitRoot).toLowerCase(), path.resolve(repoDir).toLowerCase());
    assert.equal(inspSub.git.dirty, true);
    assert.ok(inspSub.git.dirtyCount >= 2);
    assert.equal(inspSub.git.recentCommits.length, 1);
    assert.match(inspSub.git.recentCommits[0].subject, /initial baseline/);

    const inspRoot = inspectWorkspace(repoDir);
    assert.equal(inspRoot.project.ecosystems.includes('node'), true);
    assert.equal(inspRoot.project.hasTestDir, true);
    assert.equal(inspRoot.project.testFileCount, 3);
    assert.equal(inspRoot.project.recommendedTestPreset, 'node-test');
    assert.equal(inspRoot.heavyDevReady.hasGitBaseline, true);
    assert.equal(inspRoot.heavyDevReady.hasTestGate, true);
    assert.equal(inspRoot.heavyDevReady.canCheckpoint, true);

    // 验证 coder-tools 的 workspace_status 同步获得了真实 git + project 能力
    const coderReg = new ToolRegistry();
    const disposeCoder = registerCoderTools(coderReg, { workspace: repoDir });
    try {
      const wsRes = await coderReg.execute('workspace_status', {});
      assert.equal(wsRes.ok, true);
      const wsJson = JSON.parse(wsRes.content);
      assert.equal(wsJson.git.isGitRepo, true);
      assert.equal(wsJson.git.dirty, true);
      assert.ok(wsJson.git.dirtyCount >= 2);
      assert.equal(wsJson.project.recommendedTestPreset, 'node-test');
    } finally {
      disposeCoder();
    }

    // 5.2 harness_run_test_gate（PASS / FAIL / TIMEOUT / 防命令注入）
    const gatePass = await runTestGate({ cwd: repoDir, preset: 'node-test', targets: ['test/pass.test.mjs'] });
    assert.equal(gatePass.ok, true);
    assert.equal(gatePass.verdict, 'PASS');
    assert.equal(gatePass.exitCode, 0);
    assert.ok(gatePass.parsed && gatePass.parsed.passed >= 1);

    const gateFail = await runTestGate({ cwd: repoDir, preset: 'node-test', targets: ['test/fail.test.mjs'] });
    assert.equal(gateFail.ok, false);
    assert.equal(gateFail.verdict, 'FAIL');
    assert.notEqual(gateFail.exitCode, 0);

    const gateTimeout = await runTestGate({
      cwd: repoDir,
      preset: 'node-test',
      targets: ['test/slow.test.mjs'],
      timeoutMs: 600,
    });
    assert.equal(gateTimeout.ok, false);
    assert.equal(gateTimeout.verdict, 'TIMEOUT');
    assert.equal(gateTimeout.timedOut, true);

    const gateInject = await runTestGate({ cwd: repoDir, command: 'node --test && echo injected' });
    assert.equal(gateInject.ok, false);
    assert.equal(gateInject.code, 'INVALID_TEST_COMMAND');

    // 5.3 harness_git_checkpoint（status / diff / create 无副作用 / list / restore 双重确认与安全回滚）
    const cpStatus = await runGitCheckpoint({ action: 'status', cwd: repoDir });
    assert.equal(cpStatus.ok, true);
    assert.equal(cpStatus.dirty, true);
    assert.ok(cpStatus.unstaged.includes('app.mjs'));
    assert.ok(cpStatus.untracked.includes('draft-note.txt'));

    const cpDiff = await runGitCheckpoint({ action: 'diff', cwd: repoDir });
    assert.equal(cpDiff.ok, true);
    assert.match(cpDiff.diff, /VERSION = 2/);

    const cpCreated = await runGitCheckpoint({ action: 'create', cwd: repoDir, label: 'before-refactor' });
    assert.equal(cpCreated.ok, true);
    assert.equal(cpCreated.workingTreeUntouched, true);
    assert.ok(cpCreated.ref.startsWith('refs/agentsoul/checkpoints/'));
    assert.ok(cpCreated.commitSha);
    // 工作区文件必须丝毫未动
    assert.equal(
      fs.readFileSync(path.join(repoDir, 'app.mjs'), 'utf8').replace(/\r\n/g, '\n'),
      'export const VERSION = 2;\n',
    );
    assert.equal(fs.readFileSync(path.join(repoDir, 'draft-note.txt'), 'utf8'), 'untracked draft\n');

    const cpList = await runGitCheckpoint({ action: 'list', cwd: repoDir });
    assert.equal(cpList.ok, true);
    assert.ok(cpList.checkpoints.some((c) => c.id === cpCreated.checkpointId));

    // 模拟重型编辑把 app.mjs 改坏了
    fs.writeFileSync(path.join(repoDir, 'app.mjs'), 'export const VERSION = 999; // broken!\n', 'utf8');

    // 不传 confirm: true -> 必须拦截并返回 preview，绝不擅自回滚
    const cpNoConfirm = await runGitCheckpoint({ action: 'restore', cwd: repoDir, ref: cpCreated.ref });
    assert.equal(cpNoConfirm.ok, false);
    assert.equal(cpNoConfirm.code, 'CONFIRMATION_REQUIRED');
    assert.equal(cpNoConfirm.requiresConfirmation, true);
    assert.match(fs.readFileSync(path.join(repoDir, 'app.mjs'), 'utf8'), /VERSION = 999/);

    // 显式传 confirm: true -> 先自动留存 pre-restore 备份再精确恢复到 VERSION = 2
    const cpRestored = await runGitCheckpoint({
      action: 'restore',
      cwd: repoDir,
      ref: cpCreated.ref,
      confirm: true,
    });
    assert.equal(cpRestored.ok, true);
    assert.ok(cpRestored.preRestoreCheckpoint && cpRestored.preRestoreCheckpoint.ref);
    assert.equal(
      fs.readFileSync(path.join(repoDir, 'app.mjs'), 'utf8').replace(/\r\n/g, '\n'),
      'export const VERSION = 2;\n',
    );

    // 5.4 核心健康与优雅重启排空（session-runtime + heavy-dev-tools + HTTP API + readonly 守卫）
    const store = new SessionStore(path.join(repoDir, '.soul-data'));
    const sid = store.create(repoDir, null, { id: 's_drain_test' }).id;
    let releaseTurn;
    const turnGate = new Promise((r) => { releaseTurn = r; });

    const blockingLoop = {
      async turn() {
        await turnGate;
        return { text: 'done before restart', steps: 1 };
      },
    };
    const runtime = createHarnessRuntime({
      store,
      loop: blockingLoop,
      tools: new ToolRegistry(),
      dataDir: path.join(repoDir, '.soul-data'),
    });

    const fakeWatchdogPluginHost = {
      view: () => ({ total: 2, active: 2, disabled: 0, faulted: 0 }),
      getService: (name) => (name === 'peer-watchdog'
        ? { status: () => ({ enabled: true, peers: { dsh: { ok: true } } }), healNow: async () => ({ ok: true }) }
        : null),
      hasMcpTool: () => false,
    };

    // 启动一个活跃回合
    const activeTurnPromise = runtime.runTurn(sid, '正在重型编码');
    await new Promise((r) => setTimeout(r, 20));

    const notReady = checkCoreRestartReadiness({
      harnessRuntime: runtime,
      pluginHost: fakeWatchdogPluginHost,
      workspace: repoDir,
    });
    assert.equal(notReady.safeToRestart, false);
    assert.equal(notReady.runtime.ready, false);
    assert.equal(notReady.runtime.activeTurnsCount, 1);
    assert.equal(notReady.watchdog.dualcoreHealAvailable, true);

    // 进入安全排空，排空期间拒绝新回合，待旧回合自然结束后立即返回 drained: true
    const drainPromise = runtime.drainForRestart({ timeoutMs: 3000, reason: 'upgrade-v432' });
    await new Promise((r) => setTimeout(r, 20));

    const blockedNew = await runtime.runTurn('s_other_session', '新请求');
    assert.equal(blockedNew.ok, false);
    assert.equal(blockedNew.code, 'RUNTIME_DRAINING');

    releaseTurn();
    await activeTurnPromise;
    const drainRes = await drainPromise;
    assert.equal(drainRes.ok, true);
    assert.equal(drainRes.drained, true);
    assert.equal(drainRes.readiness.ready, true);

    // 取消排空后恢复正常
    const cancelRes = runtime.cancelDrain();
    assert.equal(cancelRes.ok, true);
    assert.equal(cancelRes.draining, false);

    // 验证 HTTP /api/harness/readiness、/api/harness/workspace 与 /api/harness/drain
    const server = http.createServer((req, res) => {
      const pathname = new URL(req.url, 'http://127.0.0.1').pathname;
      handleHarnessApi(req, res, pathname, {
        harnessRuntime: runtime,
        pluginHost: fakeWatchdogPluginHost,
        workspace: repoDir,
      }).catch((err) => {
        if (!res.writableEnded) {
          res.writeHead(500, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: false, error: String(err) }));
        }
      });
    });
    await new Promise((r) => server.listen(0, '127.0.0.1', r));
    const baseUrl = `http://127.0.0.1:${server.address().port}`;
    try {
      const rReady = await fetch(`${baseUrl}/api/harness/readiness`).then((r) => r.json());
      assert.equal(rReady.ok, true);
      assert.equal(rReady.safeToRestart, true);
      assert.equal(rReady.watchdog.dualcoreHealAvailable, true);

      const rWs = await fetch(`${baseUrl}/api/harness/workspace`).then((r) => r.json());
      assert.equal(rWs.ok, true);
      assert.equal(rWs.git.isGitRepo, true);

      const rDrain = await fetch(`${baseUrl}/api/harness/drain`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ timeoutMs: 500 }),
      }).then((r) => r.json());
      assert.equal(rDrain.ok, true);
      assert.equal(rDrain.drained, true);
    } finally {
      await new Promise((r) => server.close(r));
    }

    // 5.5 工具桥接与安全只读红线验证
    const roTools = new ToolRegistry();
    const roReg = registerHeavyDevTools(roTools, {
      workspace: repoDir,
      harnessRuntime: runtime,
      pluginHost: fakeWatchdogPluginHost,
      readonly: true,
    });
    assert.deepEqual(roReg.registered, [...HEAVY_DEV_TOOL_NAMES]);

    // 只读模式：status/readiness 放行，run_test_gate / git_checkpoint(create) 被拒
    const roStatus = await roTools.execute('harness_git_checkpoint', { action: 'status' });
    assert.equal(roStatus.ok, true);
    assert.equal(JSON.parse(roStatus.content).ok, true);

    const roReady = await roTools.execute('harness_core_readiness', {});
    assert.equal(roReady.ok, true);
    assert.equal(JSON.parse(roReady.content).ok, true);

    const roGate = await roTools.execute('harness_run_test_gate', { preset: 'node-test' });
    assert.match(roGate.content, /readonly|只读|rejected/i);

    const roCreate = await roTools.execute('harness_git_checkpoint', { action: 'create' });
    assert.match(roCreate.content, /readonly|只读|rejected/i);

    // 验证 PTC 写分类 & SOCIAL_READONLY_DENY 红线
    assert.equal(isWriteToolCall('harness_run_test_gate', {}), true);
    assert.equal(isWriteToolCall('harness_git_checkpoint', { action: 'create' }), true);
    assert.equal(isWriteToolCall('harness_git_checkpoint', { action: 'restore' }), true);
    assert.equal(isWriteToolCall('harness_git_checkpoint', { action: 'status' }), false);
    assert.equal(SOCIAL_READONLY_DENY.includes('harness_run_test_gate'), true);
    assert.equal(SOCIAL_READONLY_DENY.includes('harness_git_checkpoint'), true);

    // 验证 registerSoulToolsBridge 自动注册 3 个重型开发工具且不影响 registeredHarnessTools
    const bridgeTools = new ToolRegistry();
    const bridge = registerSoulToolsBridge(bridgeTools, {
      harnessRuntime: runtime,
      workspace: repoDir,
    });
    assert.deepEqual(bridge.registeredHeavyDevTools, [...HEAVY_DEV_TOOL_NAMES]);
    bridge.dispose();

    roReg.dispose();
    runtime.dispose();
  } finally {
    rmSafe(repoDir);
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 6. Wave 11 红队安全回归：严格 (binary, subcommand) 白名单 + cmd.exe 防御
//    + allowedRoots 强制边界 + PluginHost 内部目录符号链接环路免疫
// ═══════════════════════════════════════════════════════════════════════════
test('6. Wave 11 安全回归：严拒危险命令/元字符/越界 cwd，且 PluginHost 免疫内部目录 symlink 环路', async () => {
  const wsDir = makeTmpDir('agentsoul-v432-sec-ws-');
  const outsideDir = makeTmpDir('agentsoul-v432-sec-out-');
  const testDir = path.join(wsDir, 'test');
  fs.mkdirSync(testDir, { recursive: true });

  try {
    runGit(wsDir, ['init']);
    runGit(wsDir, ['config', 'user.email', 'sec@agentsoul.local']);
    runGit(wsDir, ['config', 'user.name', 'AgentSoul Sec']);
    fs.writeFileSync(
      path.join(wsDir, 'package.json'),
      JSON.stringify({
        name: 'sec-fixture',
        version: '0.1.0',
        type: 'module',
        scripts: { test: 'node --test test/ok.test.mjs' },
      }, null, 2),
      'utf8',
    );
    fs.writeFileSync(
      path.join(testDir, 'ok.test.mjs'),
      "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest('ok', () => { assert.equal(2 + 2, 4); });\n",
      'utf8',
    );
    runGit(wsDir, ['add', '.']);
    runGit(wsDir, ['commit', '-m', 'chore: baseline']);

    // 6.1 严格 (binary, subcommand) + cmd.exe 元字符拒绝清单
    const forbiddenCommands = [
      'node -e "process.exit(0)"',
      'node --eval="1+1"',
      'node --test --eval="1+1"',
      'node --test -e "1+1"',
      'node --test -p "1+1"',
      'node --test --print "1+1"',
      'node --test -r ./evil.js',
      'node --test --require=./evil.js',
      'node --test --import=./evil.mjs',
      'node --test --loader=./evil.mjs',
      'node --test --experimental-loader=./evil.mjs',
      'node --test -c test/ok.test.mjs',
      'node --test --check test/ok.test.mjs',
      'node test/ok.test.mjs',
      'python -c "print(1)"',
      'python3 -c "print(1)"',
      'python evil.py',
      'python -m http.server',
      'npx mocha',
      'cargo run',
      'cargo build',
      'go run .',
      'go generate ./...',
      'go test -exec sh ./...',
      'npm exec evil-pkg',
      'npm install evil-pkg',
      'npm run ../bad',
      'npm test --scripts-prepend-node-path=true',
      'pnpm exec sh',
      'yarn dlx evil',
      'pytest -o addopts=--version',
      'node --test %OS%',
      'node --test ^test/ok.test.mjs',
      'node --test (test/ok.test.mjs)',
      'node --test\necho pwned',
    ];

    for (const cmd of forbiddenCommands) {
      const res = await runTestGate({ cwd: wsDir, command: cmd, allowedRoots: [wsDir] });
      assert.equal(res.ok, false, `必须拒绝危险命令: ${cmd}`);
      assert.equal(res.code, 'INVALID_TEST_COMMAND', `命令 ${cmd} 必须返回 INVALID_TEST_COMMAND，实际: ${res.code}`);
    }

    // 合法命令（node --test 与 npm test）正常放行
    const okNode = await runTestGate({ cwd: wsDir, command: 'node --test test/ok.test.mjs', allowedRoots: [wsDir] });
    assert.equal(okNode.ok, true);
    assert.equal(okNode.verdict, 'PASS');

    const okNpm = await runTestGate({ cwd: wsDir, command: 'npm test', allowedRoots: [wsDir] });
    assert.equal(okNpm.ok, true);
    assert.equal(okNpm.verdict, 'PASS');

    // 6.2 P1 #1：向工具层传入 workspace 外 cwd，绝不可禁用 allowedRoots 绕过边界！
    const reg = new ToolRegistry();
    const heavy = registerHeavyDevTools(reg, { workspace: wsDir });
    try {
      const escapedGate = await reg.execute('harness_run_test_gate', {
        cwd: outsideDir,
        preset: 'node-test',
      });
      const gateObj = JSON.parse(escapedGate.content);
      assert.equal(gateObj.ok, false);
      assert.equal(gateObj.code, 'OUTSIDE_ALLOWED_ROOTS');

      const escapedGit = await reg.execute('harness_git_checkpoint', {
        action: 'status',
        cwd: outsideDir,
      });
      const gitObj = JSON.parse(escapedGit.content);
      assert.equal(gitObj.ok, false);
      assert.equal(gitObj.code, 'OUTSIDE_ALLOWED_ROOTS');

      // 合法子目录 cwd 仍正常放行
      const insideGit = await reg.execute('harness_git_checkpoint', {
        action: 'status',
        cwd: testDir,
      });
      const insideObj = JSON.parse(insideGit.content);
      assert.equal(insideObj.ok, true);
    } finally {
      heavy.dispose();
    }

    // 6.3 P1 #2：PluginHost staging 免疫内部祖先目录符号链接环路（sub/loop -> ..）
    const pDataDir = makeTmpDir('agentsoul-v432-symlink-loop-');
    const pluginDir = path.join(pDataDir, 'plugins', 'loop-plug');
    const subDir = path.join(pluginDir, 'sub');
    fs.mkdirSync(subDir, { recursive: true });
    fs.writeFileSync(
      path.join(pluginDir, 'plugin.json'),
      JSON.stringify({
        id: 'loop-plug',
        name: '环路防护夹具',
        version: '1.0.0',
        main: 'index.mjs',
        capabilities: ['tool'],
      }, null, 2),
      'utf8',
    );
    fs.writeFileSync(
      path.join(pluginDir, 'index.mjs'),
      [
        'export function activate(ctx) {',
        '  ctx.registerTool({',
        "    name: 'loop_plug_ping',",
        "    description: 'ping',",
        "    parameters: { type: 'object', properties: {} },",
        "    handler: async () => ({ pong: true }),",
        '  });',
        '}',
      ].join('\n'),
      'utf8',
    );
    const loopLink = path.join(subDir, 'loop');
    fs.symlinkSync(pluginDir, loopLink, process.platform === 'win32' ? 'junction' : 'dir');

    const pTools = new ToolRegistry();
    const pBus = new EventBus();
    const pHost = createPluginHost({ dataDir: pDataDir, tools: pTools, bus: pBus });
    try {
      const boot = await pHost.startAll();
      assert.deepEqual(boot.activated, ['loop-plug']);
      const rel = await pHost.reload('loop-plug');
      assert.equal(rel.ok, true);
      const ping = await pTools.execute('loop_plug_ping', {});
      assert.equal(ping.ok, true);
      assert.deepEqual(JSON.parse(ping.content), { pong: true });
    } finally {
      await pHost.disposeAll().catch(() => {});
      try { fs.unlinkSync(loopLink); } catch {}
      rmSafe(pDataDir);
    }
  } finally {
    rmSafe(wsDir);
    rmSafe(outsideDir);
  }
});
