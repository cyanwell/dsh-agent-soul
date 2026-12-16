import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';

import {
  getDeepSeekPricingStatus,
  estimateAgentCost,
  summarizePoolSavings,
} from '../src/team/codex-cost-radar.mjs';
import { getRepoDiffSummary, getFileDiff, resolveGitExe } from '../src/team/codex-git-diff.mjs';
import { scanCodexSessions } from '../src/team/codex-sessions.mjs';
import {
  createCodexEngine,
  classifyTaskTier,
  ROLE_PRESETS,
  PIPELINE_PRESETS,
} from '../src/team/codex-engine.mjs';
import { createTeamHub, TEAM_KINDS } from '../src/team/team-hub.mjs';
import { handleTeamHttp } from '../src/team/team-http.mjs';
import { createServer } from '../src/web/server.mjs';
import { EventBus } from '../src/events/bus.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { registerTeamTools, TEAM_TOOL_NAMES, TEAM_WRITE_TOOL_NAMES } from '../src/tools/team-tools.mjs';
import { SOCIAL_READONLY_DENY, BUILTIN_PRESETS } from '../src/harness/presets.mjs';
import { isWriteToolCall, PTC_WRITE_TOOLS } from '../src/harness/ptc-runtime.mjs';
import { HTTP_WRITE_ROUTES, classifyHttp } from '../src/security/write-manifest.mjs';
import { createCodexAdapter } from '../plugins/soul-swarm/lib/adapters.mjs';

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function cleanupTempDir(dir) {
  try {
    fs.rmSync(dir, { recursive: true, force: true, maxRetries: 8, retryDelay: 120 });
  } catch {}
}

function readToken(dataDir) {
  return fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();
}

async function reqJson(baseUrl, method, urlPath, { body = null, token = null } = {}) {
  const headers = {};
  let payload = undefined;
  if (token) headers['x-soul-token'] = token;
  if (body !== null) {
    payload = JSON.stringify(body);
    headers['content-type'] = 'application/json';
  }
  const resp = await fetch(baseUrl + urlPath, { method, headers, body: payload });
  const text = await resp.text();
  let json = null;
  try { json = JSON.parse(text); } catch {}
  return { status: resp.status, json, text };
}

function writeMockCodexCli(dir, sessionsDir) {
  const scriptPath = path.join(dir, 'mock-codex-cli.mjs');
  const code = `
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

const args = process.argv.slice(2);
const isResume = args[0] === 'exec' && args[1] === 'resume';

const sepIdx = args.indexOf('--');
const optArgs = sepIdx >= 0 ? args.slice(0, sepIdx) : args;
const posArgs = sepIdx >= 0 ? args.slice(sepIdx + 1) : [];

if (isResume) {
  const forbidden = ['--color', '-C', '--cd', '-s', '--sandbox', '--add-dir'];
  for (const flag of forbidden) {
    if (optArgs.includes(flag)) {
      console.error('error: unexpected argument ' + flag + ' found for codex exec resume');
      process.exit(2);
    }
  }
}

let lastMsgFile = null;
let cwd = process.cwd();
let provider = 'openai';
for (let i = 0; i < optArgs.length; i++) {
  if (optArgs[i] === '-o' && optArgs[i + 1]) lastMsgFile = optArgs[i + 1];
  if (optArgs[i] === '-C' && optArgs[i + 1]) cwd = optArgs[i + 1];
  if (optArgs[i] === '-c' && optArgs[i + 1] && optArgs[i + 1].startsWith('model_provider=')) {
    provider = optArgs[i + 1].split('=')[1].replace(/^"|"$/g, '');
  }
}
const resumeSid = isResume ? (posArgs[0] || null) : null;
const prompt = isResume ? posArgs.slice(1).join(' ') : posArgs.join(' ');
const sid = resumeSid || crypto.randomUUID();
const sessionsRoot = ${JSON.stringify(sessionsDir)};

function appendRollout(events) {
  const now = new Date();
  const dir = path.join(
    sessionsRoot,
    String(now.getFullYear()),
    String(now.getMonth() + 1).padStart(2, '0'),
    String(now.getDate()).padStart(2, '0')
  );
  fs.mkdirSync(dir, { recursive: true });
  const fp = path.join(dir, 'rollout-' + sid + '.jsonl');
  const lines = events.map((e) => JSON.stringify({ timestamp: new Date().toISOString(), ...e })).join('\\n') + '\\n';
  fs.appendFileSync(fp, lines, 'utf8');
}

console.log('session id: ' + sid);
const envLeakCheck = {
  provider,
  hasSsllKey: Boolean(process.env.SSLL_API_KEY),
  hasDsKey: Boolean(process.env.SSLL_DEEPSEEK_API_KEY),
  hasOpenaiKey: Boolean(process.env.OPENAI_API_KEY),
};
console.log('ENV_CHECK:' + JSON.stringify(envLeakCheck));

if (prompt.includes('MOCK_STALL')) {
  setTimeout(() => {
    console.log('woke up after stall');
    if (lastMsgFile) fs.writeFileSync(lastMsgFile, 'stall done', 'utf8');
    process.exit(0);
  }, 6000);
} else if (prompt.includes('MOCK_SLEEP')) {
  setTimeout(() => {
    process.exit(0);
  }, 15000);
} else if (prompt.includes('MOCK_BUDGET_BLOWUP')) {
  appendRollout([
    { type: 'session_meta', payload: { session_id: sid, cwd, model_provider: provider } },
    { type: 'event_msg', payload: { type: 'task_started' } },
    {
      type: 'event_msg',
      payload: {
        type: 'token_count',
        info: {
          total_token_usage: {
            input_tokens: 1000,
            cached_input_tokens: 500,
            output_tokens: 9999,
            reasoning_output_tokens: 200,
            total_tokens: 10999,
          },
        },
      },
    },
  ]);
  setTimeout(() => process.exit(0), 8000);
} else if (prompt.includes('MOCK_DS_429') && provider === 'ssll_deepseek') {
  console.error('HTTP 429 Too Many Requests from upstream');
  process.exit(1);
} else if (prompt.includes('MOCK_OFFICIAL_QUOTA') && provider === 'openai') {
  console.error("You've reached your usage limit for Codex");
  process.exit(1);
} else if (prompt.includes('MOCK_EXIT_FAIL')) {
  console.error('simulated non-zero failure without reply');
  process.exit(1);
} else {
  const secretEcho = prompt.includes('MOCK_SECRET_LEAK')
    ? ' leaked=' + (process.env.SSLL_API_KEY || process.env.SSLL_DEEPSEEK_API_KEY || 'sk-fakeSecretToken1234567890')
    : '';
  const summary = (isResume ? 'RESUMED:' : 'OK:') + provider + ':' + prompt.slice(0, 180) + secretEcho;
  appendRollout([
    { type: 'session_meta', payload: { session_id: sid, cwd, model_provider: provider } },
    { type: 'turn_context', payload: { model: provider === 'ssll_deepseek' ? 'deepseek-v4.1-flash' : 'gpt-5.4', effort: 'high' } },
    { type: 'event_msg', payload: { type: 'task_started' } },
    { type: 'response_item', payload: { type: 'function_call', name: 'shell', arguments: '{"cmd":"echo hi"}' } },
    {
      type: 'event_msg',
      payload: {
        type: 'token_count',
        info: {
          total_token_usage: {
            input_tokens: 200000,
            cached_input_tokens: 150000,
            output_tokens: 25000,
            reasoning_output_tokens: 5000,
            total_tokens: 225000,
          },
        },
      },
    },
    { type: 'event_msg', payload: { type: 'task_complete', last_agent_message: summary } },
  ]);
  console.log('RESULT:' + summary);
  if (lastMsgFile) fs.writeFileSync(lastMsgFile, summary, 'utf8');
  setTimeout(() => process.exit(0), 60);
}
`;
  fs.writeFileSync(scriptPath, code, 'utf8');
  return scriptPath;
}

function makeMinimalServerDeps(tmpDir, extra = {}) {
  const bus = extra.bus || new EventBus();
  const store = new SessionStore(path.join(tmpDir, 'sessions'));
  const tools = new ToolRegistry();
  const config = {
    host: '127.0.0.1',
    port: 0,
    dataDir: tmpDir,
    quiet: true,
    llm: { provider: 'openai', model: 'gpt-test', apiKey: '' },
    web: { allowedHosts: [] },
    ...(extra.config || {}),
  };
  const loop = {
    getToolOutput: () => null,
    listToolOutputs: () => [],
    turn: async () => ({ text: 'ok', steps: 1 }),
  };
  return {
    store,
    loop,
    tools,
    config,
    bus,
    sched: { stop() {} },
    persona: null,
    autonomy: null,
    ledger: null,
    control: null,
    degradation: null,
    ...extra,
  };
}

test('1. 电价雷达 UTC+8 分时判定 + 三池成本估算与省钱汇总', () => {
  // 2026-12-16 为周三（工作日）
  // 北京时间 10:30 = UTC 02:30 -> 早间高峰 1x
  const peakMorning = getDeepSeekPricingStatus(new Date('2026-12-16T02:30:00Z'));
  assert.equal(peakMorning.tier, 'peak');
  assert.equal(peakMorning.multiplier, 1.0);
  assert.equal(peakMorning.label, '高峰 1x');
  assert.match(peakMorning.nextSwitchText, /午间闲时/);

  // 北京时间 12:30 = UTC 04:30 -> 午间闲时 0.5x
  const offpeakNoon = getDeepSeekPricingStatus(new Date('2026-12-16T04:30:00Z'));
  assert.equal(offpeakNoon.tier, 'offpeak');
  assert.equal(offpeakNoon.multiplier, 0.5);
  assert.match(offpeakNoon.nextSwitchText, /下午高峰/);

  // 北京时间 15:00 = UTC 07:00 -> 下午高峰 1x
  const peakAfternoon = getDeepSeekPricingStatus(new Date('2026-12-16T07:00:00Z'));
  assert.equal(peakAfternoon.tier, 'peak');
  assert.equal(peakAfternoon.multiplier, 1.0);
  assert.match(peakAfternoon.nextSwitchText, /夜间闲时/);

  // 北京时间 22:00 = UTC 14:00 -> 夜间闲时 0.5x
  const offpeakNight = getDeepSeekPricingStatus(new Date('2026-12-16T14:00:00Z'));
  assert.equal(offpeakNight.tier, 'offpeak');
  assert.equal(offpeakNight.multiplier, 0.5);

  // 2026-12-19 为周六 北京时间 10:00 = UTC 02:00 -> 周末全天闲时 0.5x
  const weekendMorning = getDeepSeekPricingStatus(new Date('2026-12-19T02:00:00Z'));
  assert.equal(weekendMorning.tier, 'offpeak');
  assert.equal(weekendMorning.multiplier, 0.5);
  assert.match(weekendMorning.nextSwitchText, /周末全天闲时/);

  // 三池成本与省钱额计算
  const tokens = { input: 1_000_000, cachedInput: 800_000, output: 100_000 };
  const ssllCost = estimateAgentCost({ provider: 'ssll', tokens });
  assert.equal(ssllCost.cacheHitPct, 80);
  // 0.8*1.2 + 0.2*12 + 0.1*48 = 0.96 + 2.4 + 4.8 = 8.16
  assert.equal(ssllCost.costCny, 8.16);
  assert.equal(ssllCost.savedCny, 0);

  const officialCost = estimateAgentCost({ provider: 'official', tokens });
  assert.equal(officialCost.costCny, 0);
  assert.equal(officialCost.savedCny, 8.16);

  const dsOffpeak = estimateAgentCost({
    provider: 'deepseek',
    tokens,
    startedAt: Date.parse('2026-12-16T14:00:00Z'),
  });
  // 0.8*0.02 + 0.2*1.0 + 0.1*4.0 = 0.016 + 0.2 + 0.4 = 0.616
  assert.equal(dsOffpeak.costCny, 0.616);
  assert.equal(dsOffpeak.savedCny, Number((8.16 - 0.616).toFixed(4)));
  assert.equal(dsOffpeak.pricingWindow, 'offpeak');

  const summary = summarizePoolSavings([
    { provider: 'official', status: 'done', tokens, startedAt: Date.parse('2026-12-16T14:00:00Z') },
    { provider: 'deepseek', status: 'running', tokens, startedAt: Date.parse('2026-12-16T14:00:00Z') },
  ]);
  assert.equal(summary.totals.totalAgents, 2);
  assert.equal(summary.totals.runningAgents, 1);
  assert.equal(summary.pools.deepseek.active, 1);
  assert.ok(summary.totals.totalSavedCny > 15);
});

test('2. 三池智能路由、限额冷却、单向容灾 DAG、凭据最小隔离与脱敏', async () => {
  const tmpDir = makeTempDir('soul-v428-route-');
  const sessionsDir = path.join(tmpDir, 'codex-sessions');
  const mockBin = writeMockCodexCli(tmpDir, sessionsDir);

  const fakeSsllKey = 'sk-test-ssll-key-1234567890abcdef';
  const fakeDsKey = 'sk-test-deepseek-key-fedcba0987654321';

  const engine = createCodexEngine({
    dataDir: tmpDir,
    codexBinOverride: mockBin,
    sessionsDir,
    pollIntervalMs: 120,
    envOverride: {
      SSLL_API_KEY: fakeSsllKey,
      SSLL_DEEPSEEK_API_KEY: fakeDsKey,
      OPENAI_API_KEY: 'sk-test-should-never-leak-99999999',
    },
  });

  try {
    // 启发式难度判定
    assert.equal(classifyTaskTier({ prompt: '帮我补一批单元测试和注释' }).tier, 'light');
    assert.equal(classifyTaskTier({ prompt: '重构底层核心引擎架构并做红队并发审计' }).tier, 'heavy');

    // smart 模式下轻量走 deepseek，重型走 official
    assert.equal(engine.resolveProvider('auto', { prompt: '批量重命名并补单测' }), 'deepseek');
    assert.equal(engine.resolveProvider('auto', { prompt: '系统架构重构与竞态排查' }), 'official');

    // 官方 5h 额度达到 98% 后自动切 ssll；clearCooldown 后恢复 official
    engine._ingestRateLimits(
      { primary: { used_percent: 99, resets_at: Math.floor(Date.now() / 1000) + 1800 } },
      Date.now(),
      { emit: false, allowTrigger: true }
    );
    assert.equal(engine.resolveProvider('auto', { prompt: '架构重构' }), 'ssll');
    engine.setPoolConfig({ clearCooldown: true, autoThresholdPct: 95, routingMode: 'smart' });
    assert.equal(engine.resolveProvider('auto', { prompt: '架构重构' }), 'official');

    // 池配置持久化重读校验
    const poolCfgPath = path.join(tmpDir, 'codex-deck', 'pool-config.json');
    assert.ok(fs.existsSync(poolCfgPath));
    const savedCfg = JSON.parse(fs.readFileSync(poolCfgPath, 'utf8'));
    assert.equal(savedCfg.autoThresholdPct, 95);

    // 验证凭据最小隔离 + 全量脱敏（DeepSeek 子进程只见 DS Key，不见 SSLL/OpenAI Key，且输出脱敏）
    const dsAgent = engine.spawnAgent({
      name: 'secret-test',
      provider: 'deepseek',
      cwd: tmpDir,
      prompt: 'MOCK_SECRET_LEAK check env',
    });
    const dsRes = await engine.waitForAgent(dsAgent.id, { timeoutMs: 8000 });
    assert.equal(dsRes.summary.status, 'done');
    assert.match(dsRes.summary.outputTail, /"hasDsKey":true/);
    assert.match(dsRes.summary.outputTail, /"hasSsllKey":false/);
    assert.match(dsRes.summary.outputTail, /"hasOpenaiKey":false/);
    assert.ok(!dsRes.summary.lastMessage.includes(fakeDsKey));
    assert.ok(dsRes.summary.lastMessage.includes('[REDACTED]'));

    // 单向容灾 DAG：DeepSeek 遇 429 自动升级 GPT（official）
    const dsFail = engine.spawnAgent({
      name: 'ds-429-test',
      provider: 'deepseek',
      cwd: tmpDir,
      prompt: 'MOCK_DS_429 task',
    });
    const dsFailRes = await engine.waitForAgent(dsFail.id, { timeoutMs: 10000, followFailover: true });
    assert.equal(dsFailRes.summary.status, 'done');
    assert.equal(dsFailRes.summary.provider, 'official');
    assert.equal(dsFailRes.failedOverFrom, dsFail.id);
    assert.equal(engine.getAgent(dsFail.id).status, 'failover');

    // 单向容灾 DAG：Official 遇 usage limit 自动切 ssll
    const offFail = engine.spawnAgent({
      name: 'official-quota-test',
      provider: 'official',
      cwd: tmpDir,
      prompt: 'MOCK_OFFICIAL_QUOTA task',
    });
    const offFailRes = await engine.waitForAgent(offFail.id, { timeoutMs: 10000, followFailover: true });
    assert.equal(offFailRes.summary.status, 'done');
    assert.equal(offFailRes.summary.provider, 'ssll');
    assert.equal(offFailRes.failedOverFrom, offFail.id);
  } finally {
    engine.dispose();
    cleanupTempDir(tmpDir);
  }
});

test('3. Mock CLI 全生命周期：steer 多轮 resume / stop / switch-provider / council / pipeline / 看门狗 / 预算熔断 / 台账持久化', async () => {
  const tmpDir = makeTempDir('soul-v428-life-');
  const sessionsDir = path.join(tmpDir, 'codex-sessions');
  const mockBin = writeMockCodexCli(tmpDir, sessionsDir);

  const engine = createCodexEngine({
    dataDir: tmpDir,
    codexBinOverride: mockBin,
    sessionsDir,
    pollIntervalMs: 100,
    envOverride: {
      SSLL_API_KEY: 'sk-test-ssll-1111111111111111',
      SSLL_DEEPSEEK_API_KEY: 'sk-test-ds-2222222222222222',
    },
  });

  try {
    // 1) spawn + steer 多轮 resume
    const a1 = engine.spawnAgent({
      name: 'multi-turn',
      rolePreset: 'coder',
      cwd: tmpDir,
      prompt: 'first turn work',
    });
    const r1 = await engine.waitForAgent(a1.id, { timeoutMs: 8000 });
    assert.equal(r1.summary.status, 'done');
    assert.ok(r1.summary.sessionId);
    assert.equal(r1.summary.tokens.output, 25000);
    assert.equal(r1.summary.cacheHitPct, 75);

    const steered = engine.steerAgent(a1.id, 'second turn followup');
    assert.equal(steered.status, 'running');
    const r2 = await engine.waitForAgent(a1.id, { timeoutMs: 8000 });
    assert.equal(r2.summary.status, 'done');
    assert.match(r2.summary.lastMessage, /RESUMED:/);

    // 2) 手动跨池热切 switchAgentProvider
    const switched = engine.switchAgentProvider(a1.id, 'deepseek', { extraInstruction: 'switch to ds' });
    assert.equal(switched.provider, 'deepseek');
    const swRes = await engine.waitForAgent(switched.id, { timeoutMs: 8000 });
    assert.equal(swRes.summary.status, 'done');
    assert.equal(engine.getAgent(a1.id).status, 'failover');

    // 3) 停止运行中的子进程 stopAgent
    const sleeper = engine.spawnAgent({
      name: 'sleeper',
      provider: 'official',
      cwd: tmpDir,
      prompt: 'MOCK_SLEEP',
    });
    assert.equal(sleeper.status, 'running');
    const stopped = engine.stopAgent(sleeper.id);
    assert.equal(stopped.status, 'stopped');
    assert.equal(stopped.phase, 'stopped');

    // 4) 卡顿看门狗触发 stallWarning
    const stallEvents = [];
    const onState = (s) => {
      if (s.name === 'stall-watch' && s.stallWarning) stallEvents.push(s);
    };
    engine.on('state', onState);
    const stallAgent = engine.spawnAgent({
      name: 'stall-watch',
      provider: 'deepseek',
      cwd: tmpDir,
      prompt: 'MOCK_STALL',
      stallWarnSec: 1,
    });
    const stallDeadline = Date.now() + 4500;
    while (Date.now() < stallDeadline && stallEvents.length === 0) {
      await new Promise((r) => setTimeout(r, 120));
    }
    engine.off('state', onState);
    assert.ok(stallEvents.length >= 1, '卡顿看门狗应触发 stallWarning');
    assert.equal(stallEvents[0].stallWarning, true);
    assert.ok(stallEvents[0].stallSeconds >= 1);
    engine.stopAgent(stallAgent.id);

    // 5) 输出预算熔断 budgetExceeded
    const budgetAgent = engine.spawnAgent({
      name: 'budget-blow',
      provider: 'deepseek',
      cwd: tmpDir,
      prompt: 'MOCK_BUDGET_BLOWUP',
      maxOutputTokens: 500,
    });
    const budgetRes = await engine.waitForAgent(budgetAgent.id, { timeoutMs: 8000 });
    assert.equal(budgetRes.summary.budgetExceeded, true);
    assert.equal(budgetRes.summary.phase, 'budget_exceeded');
    assert.equal(budgetRes.summary.status, 'error');

    // 6) 红蓝对抗议会（含 3 席）
    const council = engine.startCouncil({
      topic: '设计高并发任务队列',
      cwd: tmpDir,
      includeResearcher: true,
    });
    assert.ok(council.councilId.startsWith('council-'));
    assert.equal(council.agents.length, 3);
    for (const m of council.agents) {
      const mr = await engine.waitForAgent(m.id, { timeoutMs: 8000 });
      assert.equal(mr.summary.status, 'done');
      assert.equal(mr.summary.councilId, council.councilId);
    }

    // 7) 串联流水线 + 安全单遍替换（防 $& / {{prev_diff}} 二次注入）
    const pipe = engine.startPipeline({
      name: 'safe-replace-pipe',
      cwd: tmpDir,
      stages: [
        { title: '阶段1', provider: 'official', prompt: 'stage1 emit $& and {{prev_diff}} marker' },
        { title: '阶段2', provider: 'deepseek', prompt: 'stage2 got={{prev_output}} | diff={{prev_diff}}' },
      ],
    });
    assert.ok(pipe.id.startsWith('pipe-'));
    const deadline = Date.now() + 25000;
    let finalPipe = null;
    while (Date.now() < deadline) {
      finalPipe = engine.listPipelines().find((p) => p.id === pipe.id);
      if (finalPipe && finalPipe.status !== 'running') break;
      await new Promise((r) => setTimeout(r, 120));
    }
    assert.equal(finalPipe.status, 'completed');
    assert.equal(finalPipe.stages[0].status, 'done');
    assert.equal(finalPipe.stages[1].status, 'done');
    const stage2Agent = engine.getAgent(finalPipe.stages[1].effectiveAgentId);
    assert.ok(stage2Agent.lastMessage.includes('$&'), '单遍替换不应破坏 $&');

    // 8) Markdown 战报 + 历史台账原子落盘与重载
    const md = engine.buildMarkdownReport();
    assert.match(md, /AgentSoul Codex 专家台战报/);
    engine._saveHistoryNow();
    const historyPath = path.join(tmpDir, 'codex-deck', 'agents-history.json');
    assert.ok(fs.existsSync(historyPath));
    const reloaded = createCodexEngine({
      dataDir: tmpDir,
      codexBinOverride: mockBin,
      sessionsDir,
      envOverride: { SSLL_API_KEY: 'sk-test-ssll-1111111111111111' },
    });
    assert.ok(reloaded.listAgents().length >= 5);
    reloaded.dispose();
  } finally {
    engine.dispose();
    cleanupTempDir(tmpDir);
  }
});

test('4. Git Diff 摘要（中文路径）与安全防路径穿越/参数注入/脱敏 + 历史会话扫描', async () => {
  const tmpDir = makeTempDir('soul-v428-diff-');
  const repoDir = path.join(tmpDir, 'repo');
  const outsideFile = path.join(tmpDir, 'outside-secret.txt');
  fs.mkdirSync(repoDir, { recursive: true });
  fs.writeFileSync(outsideFile, 'TOP_SECRET_OUTSIDE', 'utf8');

  const git = resolveGitExe();
  const runGitSync = (args) =>
    execFileSync(git, args, { cwd: repoDir, windowsHide: true, encoding: 'utf8' });

  try {
    runGitSync(['init']);
    runGitSync(['config', 'user.email', 'test@example.com']);
    runGitSync(['config', 'user.name', 'Test User']);

    fs.writeFileSync(path.join(repoDir, '中文说明.md'), '第一行\n第二行\n', 'utf8');
    runGitSync(['add', '.']);
    runGitSync(['commit', '-m', 'init']);

    // 修改中文文件 + 新增未跟踪含密钥文件
    fs.writeFileSync(path.join(repoDir, '中文说明.md'), '第一行\n第二行修改\n第三行新增\n', 'utf8');
    fs.writeFileSync(
      path.join(repoDir, 'new-untracked.txt'),
      'hello untracked\ntoken=sk-FakeSecretLeak1234567890abcdef\n',
      'utf8'
    );

    const summary = await getRepoDiffSummary(repoDir);
    assert.equal(summary.isRepo, true);
    assert.equal(summary.changedFiles, 2);
    assert.ok(summary.files.some((f) => f.path === '中文说明.md'));
    assert.ok(summary.files.some((f) => f.path === 'new-untracked.txt'));
    assert.ok(summary.insertions >= 2);

    // 正常读取修改中文文件与未跟踪文件 + 脱敏
    const cnDiff = await getFileDiff(repoDir, '中文说明.md');
    assert.equal(cnDiff.ok, true);
    assert.match(cnDiff.diff, /第二行修改/);

    const untrackedDiff = await getFileDiff(repoDir, 'new-untracked.txt', (s) =>
      s.replace(/sk-[A-Za-z0-9_-]{16,}/g, '[REDACTED]')
    );
    assert.equal(untrackedDiff.ok, true);
    assert.match(untrackedDiff.diff, /hello untracked/);
    assert.ok(!untrackedDiff.diff.includes('sk-FakeSecretLeak'));
    assert.ok(untrackedDiff.diff.includes('[REDACTED]'));

    // 安全防穿越 & 参数注入
    const traversal = await getFileDiff(repoDir, '../outside-secret.txt');
    assert.equal(traversal.ok, false);
    assert.equal(traversal.code, 'PATH_TRAVERSAL_DENIED');

    const absPathRes = await getFileDiff(repoDir, outsideFile);
    assert.equal(absPathRes.ok, false);
    assert.equal(absPathRes.code, 'PATH_TRAVERSAL_DENIED');

    const flagInject = await getFileDiff(repoDir, '--cached');
    assert.equal(flagInject.ok, false);
    assert.equal(flagInject.code, 'PATH_TRAVERSAL_DENIED');

    // 历史会话扫描
    const sessionsDir = path.join(tmpDir, 'sessions');
    const now = new Date();
    const dayDir = path.join(
      sessionsDir,
      String(now.getFullYear()),
      String(now.getMonth() + 1).padStart(2, '0'),
      String(now.getDate()).padStart(2, '0')
    );
    fs.mkdirSync(dayDir, { recursive: true });
    const sid1 = crypto.randomUUID();
    const fp1 = path.join(dayDir, `rollout-2026-12-16-${sid1}.jsonl`);
    fs.writeFileSync(
      fp1,
      [
        JSON.stringify({
          timestamp: now.toISOString(),
          type: 'session_meta',
          payload: { session_id: sid1, cwd: repoDir, model_provider: 'ssll_deepseek' },
        }),
        JSON.stringify({
          type: 'turn_context',
          payload: { model: 'deepseek-v4.1-flash' },
        }),
        JSON.stringify({
          type: 'event_msg',
          payload: { type: 'user_message', message: '帮我审计 sk-FakePromptKey1234567890abcdef 这个接口' },
        }),
        JSON.stringify({
          type: 'event_msg',
          payload: { type: 'token_count', info: { total_token_usage: { total_tokens: 12345, output_tokens: 2345 } } },
        }),
        JSON.stringify({
          type: 'event_msg',
          payload: { type: 'task_complete', last_agent_message: '审计完成，发现 0 阻塞项' },
        }),
      ].join('\n') + '\n',
      'utf8'
    );

    const scanned = scanCodexSessions({ sessionsDir, days: 7, limit: 20, query: '审计' });
    assert.equal(scanned.length, 1);
    assert.equal(scanned[0].sessionId, sid1);
    assert.equal(scanned[0].providerGuess, 'deepseek');
    assert.equal(scanned[0].totalTokens, 12345);
    assert.ok(!scanned[0].firstPrompt.includes('sk-FakePromptKey'));
    assert.ok(scanned[0].firstPrompt.includes('[REDACTED]'));
    assert.equal(scanned[0].filePath, fp1);
  } finally {
    cleanupTempDir(tmpDir);
  }
});

test('5. /api/team/overview 聚合 + /api/team/codex/* 全量 HTTP 路由 + 鉴权/只读门禁 + Swarm codex 适配器', async () => {
  const tmpDir = makeTempDir('soul-v428-http-');
  const sessionsDir = path.join(tmpDir, 'codex-sessions');
  const mockBin = writeMockCodexCli(tmpDir, sessionsDir);

  // 初始化临时 git 仓库以测试 /agents/:id/diff
  const repoDir = path.join(tmpDir, 'ws');
  fs.mkdirSync(repoDir, { recursive: true });
  const git = resolveGitExe();
  execFileSync(git, ['init'], { cwd: repoDir, windowsHide: true });
  execFileSync(git, ['config', 'user.email', 'a@b.c'], { cwd: repoDir, windowsHide: true });
  execFileSync(git, ['config', 'user.name', 'Tester'], { cwd: repoDir, windowsHide: true });
  fs.writeFileSync(path.join(repoDir, 'app.js'), 'console.log(1);\n', 'utf8');
  execFileSync(git, ['add', '.'], { cwd: repoDir, windowsHide: true });
  execFileSync(git, ['commit', '-m', 'init'], { cwd: repoDir, windowsHide: true });
  fs.writeFileSync(path.join(repoDir, 'app.js'), 'console.log(2);\n', 'utf8');

  const codexEngine = createCodexEngine({
    dataDir: tmpDir,
    codexBinOverride: mockBin,
    sessionsDir,
    pollIntervalMs: 100,
    envOverride: {
      SSLL_API_KEY: ['dummy', 'ssll', 'placeholder', '0001'].join('_'),
      SSLL_DEEPSEEK_API_KEY: ['dummy', 'deepseek', 'placeholder', '0002'].join('_'),
    },
  });

  const bus = new EventBus();
  const deps = makeMinimalServerDeps(tmpDir, { bus });
  const teamHub = createTeamHub({
    dataDir: tmpDir,
    store: deps.store,
    bus,
    codexEngine,
    autoInitNative: false,
  });

  const server = createServer({ ...deps, teamHub });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const baseUrl = `http://127.0.0.1:${port}`;
  const token = readToken(tmpDir);

  try {
    assert.deepEqual(TEAM_KINDS, ['swarm', 'committee', 'codex']);

    // 1) 未带 token 写请求必须 401
    const unauth = await reqJson(baseUrl, 'POST', '/api/team/codex/spawn', {
      body: { name: 'no-auth', cwd: repoDir, prompt: 'hi' },
    });
    assert.equal(unauth.status, 401);
    assert.ok(['UNAUTHORIZED', 'AUTH_REQUIRED'].includes(unauth.json.code));

    // 2) GET /api/team/overview & /api/team/codex/overview & /api/team/codex/pool
    const ov = await reqJson(baseUrl, 'GET', '/api/team/overview');
    assert.equal(ov.status, 200);
    assert.equal(ov.json.engines.codexReady, true);
    assert.equal(ov.json.codexPool.available, true);
    assert.equal(ov.json.codexPool.codexBinaryFound, true);
    assert.ok(ov.json.codexPool.deepseekPricing.label);
    assert.equal(ov.json.summary.codexTotal, 0);

    const cxOv = await reqJson(baseUrl, 'GET', '/api/team/codex/overview');
    assert.equal(cxOv.status, 200);
    assert.equal(cxOv.json.ok, true);
    assert.deepEqual(Object.keys(cxOv.json.roles).sort(), Object.keys(ROLE_PRESETS).sort());
    assert.deepEqual(Object.keys(cxOv.json.pipelines).sort(), Object.keys(PIPELINE_PRESETS).sort());

    const poolGet = await reqJson(baseUrl, 'GET', '/api/team/codex/pool');
    assert.equal(poolGet.status, 200);
    assert.equal(poolGet.json.pool.routingMode, 'smart');

    // 3) POST /api/team/codex/pool
    const poolSet = await reqJson(baseUrl, 'POST', '/api/team/codex/pool', {
      token,
      body: { routingMode: 'auto', autoThresholdPct: 92, clearCooldown: true },
    });
    assert.equal(poolSet.status, 200);
    assert.equal(poolSet.json.pool.routingMode, 'auto');
    assert.equal(poolSet.json.pool.autoThresholdPct, 92);

    // 4) POST /api/team/codex/spawn
    const spawned = await reqJson(baseUrl, 'POST', '/api/team/codex/spawn', {
      token,
      body: { name: 'http-coder', rolePreset: 'coder', cwd: repoDir, prompt: 'hello http codex' },
    });
    assert.equal(spawned.status, 200);
    assert.equal(spawned.json.ok, true);
    const agentId = spawned.json.agent.id;
    await codexEngine.waitForAgent(agentId, { timeoutMs: 8000 });

    // 5) /api/team/instances?kind=codex & /api/team/instances/codex/:id
    const instList = await reqJson(baseUrl, 'GET', '/api/team/instances?kind=codex');
    assert.equal(instList.status, 200);
    assert.equal(instList.json.instances.length, 1);
    assert.equal(instList.json.instances[0].kind, 'codex');
    assert.equal(instList.json.instances[0].id, agentId);

    const instDetail = await reqJson(baseUrl, 'GET', `/api/team/instances/codex/${agentId}`);
    assert.equal(instDetail.status, 200);
    assert.equal(instDetail.json.agent.id, agentId);

    // 6) POST /api/team/codex/agents/:id/steer
    const steered = await reqJson(baseUrl, 'POST', `/api/team/codex/agents/${agentId}/steer`, {
      token,
      body: { message: 'continue via http' },
    });
    assert.equal(steered.status, 200);
    assert.equal(steered.json.ok, true);
    await codexEngine.waitForAgent(agentId, { timeoutMs: 8000 });

    // 7) GET /api/team/codex/agents/:id/diff?file=... + 路径穿越保护
    const diffRes = await reqJson(baseUrl, 'GET', `/api/team/codex/agents/${agentId}/diff?file=app.js`);
    assert.equal(diffRes.status, 200);
    assert.equal(diffRes.json.summary.changedFiles, 1);
    assert.match(diffRes.json.fileDiff.diff, /console\.log\(2\)/);

    const badDiff = await reqJson(baseUrl, 'GET', `/api/team/codex/agents/${agentId}/diff?file=..%2F..%2Fetc%2Fpasswd`);
    assert.equal(badDiff.status, 400);
    assert.equal(badDiff.json.code, 'PATH_TRAVERSAL_DENIED');

    // 8) POST /api/team/codex/agents/:id/switch-provider
    const swRes = await reqJson(baseUrl, 'POST', `/api/team/codex/agents/${agentId}/switch-provider`, {
      token,
      body: { targetProvider: 'deepseek' },
    });
    assert.equal(swRes.status, 200);
    assert.equal(swRes.json.agent.provider, 'deepseek');
    await codexEngine.waitForAgent(swRes.json.agent.id, { timeoutMs: 8000 });

    // 9) POST /api/team/codex/council
    const councilRes = await reqJson(baseUrl, 'POST', '/api/team/codex/council', {
      token,
      body: { topic: '评审 HTTP 路由', cwd: repoDir, includeResearcher: true },
    });
    assert.equal(councilRes.status, 200);
    assert.equal(councilRes.json.agents.length, 3);
    for (const a of councilRes.json.agents) {
      await codexEngine.waitForAgent(a.id, { timeoutMs: 8000 });
    }

    // 10) POST /api/team/codex/pipeline
    const pipeRes = await reqJson(baseUrl, 'POST', '/api/team/codex/pipeline', {
      token,
      body: { preset: 'build_audit_fix', goal: '优化路由层', cwd: repoDir },
    });
    assert.equal(pipeRes.status, 200);
    assert.equal(pipeRes.json.pipeline.stages.length, 3);
    const pipeDeadline = Date.now() + 25000;
    while (Date.now() < pipeDeadline) {
      const p = codexEngine.listPipelines().find((x) => x.id === pipeRes.json.pipeline.id);
      if (p && p.status !== 'running') break;
      await new Promise((r) => setTimeout(r, 100));
    }

    // 11) GET /api/team/codex/sessions & POST /api/team/codex/sessions/resume
    const sessRes = await reqJson(baseUrl, 'GET', '/api/team/codex/sessions?days=7&limit=20');
    assert.equal(sessRes.status, 200);
    assert.ok(sessRes.json.sessions.length >= 1);
    const resumeSid = sessRes.json.sessions[0].sessionId;
    const resumed = await reqJson(baseUrl, 'POST', '/api/team/codex/sessions/resume', {
      token,
      body: { sessionId: resumeSid, prompt: 'resume check', cwd: repoDir, provider: 'official' },
    });
    assert.equal(resumed.status, 200);
    assert.equal(resumed.json.agent.sessionId, resumeSid);
    await codexEngine.waitForAgent(resumed.json.agent.id, { timeoutMs: 8000 });

    // 12) GET /api/team/codex/report
    const repRes = await reqJson(baseUrl, 'GET', '/api/team/codex/report');
    assert.equal(repRes.status, 200);
    assert.match(repRes.json.markdown, /AgentSoul Codex 专家台战报/);

    // 13) POST /api/team/codex/agents/:id/stop & POST /api/team/codex/clear
    const sleepSpawn = await reqJson(baseUrl, 'POST', '/api/team/codex/spawn', {
      token,
      body: { name: 'to-stop', provider: 'official', cwd: repoDir, prompt: 'MOCK_SLEEP' },
    });
    const stopRes = await reqJson(baseUrl, 'POST', `/api/team/codex/agents/${sleepSpawn.json.agent.id}/stop`, {
      token,
      body: {},
    });
    assert.equal(stopRes.status, 200);
    assert.equal(stopRes.json.agent.status, 'stopped');

    const clearRes = await reqJson(baseUrl, 'POST', '/api/team/codex/clear', { token, body: {} });
    assert.equal(clearRes.status, 200);
    assert.ok(clearRes.json.removed >= 1);

    // 14) 只读模式、鉴权拦截与非回环门禁直测 handleTeamHttp
    {
      const callDirect = async ({ remoteAddress = '127.0.0.1', readonly = false, auth = null } = {}) => {
        let statusCode = 0;
        let raw = '';
        const fakeReq = {
          method: 'POST',
          url: '/api/team/codex/spawn',
          socket: { remoteAddress },
          headers: {},
          body: { prompt: 'x' },
          on() {},
        };
        const fakeRes = {
          headersSent: false,
          writableEnded: false,
          writeHead(c) { statusCode = c; this.headersSent = true; },
          end(b) { raw = String(b || ''); this.writableEnded = true; },
        };
        await handleTeamHttp(fakeReq, fakeRes, new URL('http://127.0.0.1/api/team/codex/spawn'), {
          teamHub,
          readonly,
          auth,
        });
        return { statusCode, json: JSON.parse(raw) };
      };

      const ro = await callDirect({ readonly: true });
      assert.equal(ro.statusCode, 403);
      assert.equal(ro.json.code, 'SOUL_READONLY');

      const noAuthDirect = await callDirect({ auth: { ok: () => false } });
      assert.equal(noAuthDirect.statusCode, 401);
      assert.equal(noAuthDirect.json.code, 'AUTH_REQUIRED');

      const nonLoop = await callDirect({ remoteAddress: '10.0.0.8' });
      assert.equal(nonLoop.statusCode, 403);
      assert.equal(nonLoop.json.code, 'LOOPBACK_ONLY');
    }

    // 15) plugins/soul-swarm/lib/adapters.mjs createCodexAdapter
    const offlineAdapter = createCodexAdapter({ teamHub: { codexEngine: null } });
    assert.equal(offlineAdapter.isOnline(), false);
    const offlineSpawn = await offlineAdapter.spawn({ prompt: 'test' });
    assert.equal(offlineSpawn.ok, false);
    assert.equal(offlineSpawn.code, 'CODEX_UNAVAILABLE');

    const liveAdapter = createCodexAdapter({ teamHub });
    assert.equal(liveAdapter.isOnline(), true);
    const adSpawn = await liveAdapter.spawn({ title: 'swarm-codex-seat', cwd: repoDir, prompt: 'hello from swarm adapter' });
    assert.equal(adSpawn.ok, true);
    assert.equal(adSpawn.host, 'codex');
    await codexEngine.waitForAgent(adSpawn.sessionId, { timeoutMs: 8000 });
    const adStatus = await liveAdapter.probeStatus({ sessionId: adSpawn.sessionId });
    assert.equal(adStatus.ok, true);
    assert.equal(adStatus.status, 'done');
  } finally {
    await teamHub.dispose();
    await new Promise((resolve) => server.close(resolve));
    cleanupTempDir(tmpDir);
  }
});

test('6. v4.2.8-preview.2: _buildCliArgs(resume) 严格参数守卫 + 多轮 messages 持久化流 + POST /api/team/soul/spawn', async () => {
  const tmpDir = makeTempDir('soul-v428-p2-');
  const sessionsDir = path.join(tmpDir, 'codex-sessions');
  const mockBin = writeMockCodexCli(tmpDir, sessionsDir);

  const codexEngine = createCodexEngine({
    dataDir: tmpDir,
    codexBinOverride: mockBin,
    sessionsDir,
    pollIntervalMs: 80,
    envOverride: {
      SSLL_API_KEY: 'sk-test-ssll-p2-1234567890abcdef',
      SSLL_DEEPSEEK_API_KEY: 'sk-test-ds-p2-fedcba0987654321',
    },
  });

  // 1) _buildCliArgs({ subMode: 'resume', ... }) 严格校验
  const fakeSid = '11111111-2222-3333-4444-555555555555';
  const lastMsgOut = path.join(tmpDir, 'last-msg.txt');
  const resumeArgsSandboxed = codexEngine._buildCliArgs({
    subMode: 'resume',
    sessionId: fakeSid,
    cwd: tmpDir,
    lastMsgFile: lastMsgOut,
    provider: 'official',
    model: 'gpt-5.4',
    reasoningEffort: 'high',
    reasoningSummary: 'detailed',
    serviceTier: 'priority',
    leanContext: false,
    perm: {
      bypassAll: false,
      sandbox: 'read-only',
      approvalPolicy: 'never',
      addDirs: [tmpDir],
    },
    devInstructions: ['test-instruction'],
    prompt: '-leading-dash followup prompt',
  });

  const sepIdx = resumeArgsSandboxed.indexOf('--');
  assert.ok(sepIdx >= 0, 'resume 参数应包含 -- 分隔位置参数');
  const optsPart = resumeArgsSandboxed.slice(0, sepIdx);
  assert.equal(optsPart[0], 'exec');
  assert.equal(optsPart[1], 'resume');
  assert.ok(optsPart.includes('--skip-git-repo-check'));
  assert.ok(optsPart.includes('--trust'));
  assert.ok(!optsPart.includes('--ignore-user-config'));
  for (const forbidden of ['--color', '-C', '--cd', '-s', '--sandbox', '--add-dir']) {
    assert.ok(!optsPart.includes(forbidden), `codex exec resume 严禁传入 ${forbidden}`);
  }
  assert.ok(optsPart.includes('-o') && optsPart[optsPart.indexOf('-o') + 1] === lastMsgOut);
  assert.ok(optsPart.includes('-m') && optsPart[optsPart.indexOf('-m') + 1] === 'gpt-5.4');
  assert.ok(optsPart.includes('sandbox_mode="read-only"'), 'resume 非 bypassAll 时应通过 -c sandbox_mode 传递');
  assert.ok(optsPart.includes('approval_policy="never"'), 'resume 非 bypassAll 时应通过 -c approval_policy 传递');
  assert.deepEqual(
    resumeArgsSandboxed.slice(sepIdx),
    ['--', fakeSid, '-leading-dash followup prompt'],
    'sessionId 与 prompt 必须按顺序置于最末尾'
  );

  const resumeArgsLeanBypass = codexEngine._buildCliArgs({
    subMode: 'resume',
    sessionId: fakeSid,
    cwd: tmpDir,
    lastMsgFile: lastMsgOut,
    provider: 'deepseek',
    model: 'deepseek-v4.1-flash',
    leanContext: true,
    perm: { bypassAll: true, sandbox: 'danger-full-access', approvalPolicy: 'never', addDirs: [tmpDir] },
    prompt: 'continue deepseek',
  });
  assert.ok(resumeArgsLeanBypass.includes('--ignore-user-config'));
  assert.ok(!resumeArgsLeanBypass.includes('--trust'));
  assert.ok(resumeArgsLeanBypass.includes('--dangerously-bypass-approvals-and-sandbox'));
  for (const forbidden of ['--color', '-C', '--cd', '-s', '--sandbox', '--add-dir']) {
    assert.ok(!resumeArgsLeanBypass.includes(forbidden), `deepseek resume 严禁传入 ${forbidden}`);
  }

  // 2) 多轮 spawn + steer 消息流 user -> assistant -> user -> assistant + 失败 system 提示 + 持久化重载 + 旧记录兜底
  const multi = codexEngine.spawnAgent({
    name: 'chat-multi-turn',
    provider: 'official',
    cwd: tmpDir,
    prompt: '第一轮问题 with sk-test-ssll-p2-1234567890abcdef',
  });
  assert.equal(multi.messages.length, 1);
  assert.equal(multi.messages[0].role, 'user');
  assert.equal(multi.messages[0].turnIndex, 1);
  assert.ok(!multi.messages[0].text.includes('sk-test-ssll-p2'));
  assert.ok(multi.messages[0].text.includes('[REDACTED]'));

  const turn1 = await codexEngine.waitForAgent(multi.id, { timeoutMs: 8000 });
  assert.equal(turn1.summary.status, 'done');
  assert.equal(turn1.summary.messages.length, 2);
  assert.deepEqual(
    turn1.summary.messages.map((m) => [m.role, m.turnIndex]),
    [['user', 1], ['assistant', 1]]
  );

  const steerSnap = codexEngine.steerAgent(multi.id, '第二轮追问');
  assert.equal(steerSnap.messages.length, 3);
  assert.equal(steerSnap.messages[2].role, 'user');
  assert.equal(steerSnap.messages[2].turnIndex, 2);
  const turn2 = await codexEngine.waitForAgent(multi.id, { timeoutMs: 8000 });
  assert.equal(turn2.summary.status, 'done');
  assert.match(turn2.summary.lastMessage, /RESUMED:/);
  assert.equal(turn2.summary.messages.length, 4, '同一轮不应重复压入 assistant 消息');
  assert.deepEqual(
    turn2.summary.messages.map((m) => [m.role, m.turnIndex]),
    [['user', 1], ['assistant', 1], ['user', 2], ['assistant', 2]]
  );

  // 第 3 轮触发非零退出无答复 -> 追加一条 role: 'system' 报错提示
  codexEngine.steerAgent(multi.id, 'MOCK_EXIT_FAIL');
  const turn3 = await codexEngine.waitForAgent(multi.id, { timeoutMs: 8000 });
  assert.equal(turn3.summary.status, 'error');
  assert.equal(turn3.summary.messages.length, 6);
  assert.equal(turn3.summary.messages[4].role, 'user');
  assert.equal(turn3.summary.messages[4].turnIndex, 3);
  assert.equal(turn3.summary.messages[5].role, 'system');
  assert.equal(turn3.summary.messages[5].turnIndex, 3);
  assert.match(turn3.summary.messages[5].text, /异常退出/);

  // 持久化落盘与重载验证
  codexEngine._saveHistoryNow();
  const reloadedEngine = createCodexEngine({
    dataDir: tmpDir,
    codexBinOverride: mockBin,
    sessionsDir,
    envOverride: { SSLL_API_KEY: 'sk-test-ssll-p2-1234567890abcdef' },
  });
  const restored = reloadedEngine.getAgent(multi.id);
  assert.ok(restored);
  assert.equal(restored.messages.length, 6);
  assert.deepEqual(
    restored.messages.map((m) => m.role),
    ['user', 'assistant', 'user', 'assistant', 'user', 'system']
  );

  // 旧历史记录无 messages 时 getSummary 自动合成 1~2 条兜底消息
  const legacySynthetic = reloadedEngine.getSummary({
    id: 'legacy-agent',
    name: 'legacy',
    provider: 'official',
    model: 'gpt-5.4',
    reasoningEffort: 'high',
    permissionPreset: 'full',
    cwd: tmpDir,
    status: 'done',
    phase: 'done',
    startedAt: Date.now() - 1000,
    finishedAt: Date.now(),
    prompt: 'legacy prompt',
    originalPrompt: 'legacy prompt',
    lastMessage: 'legacy answer',
    tokens: { input: 0, cachedInput: 0, output: 0, reasoningOutput: 0, total: 0 },
    timeline: [],
    messages: [],
  });
  assert.equal(legacySynthetic.messages.length, 2);
  assert.equal(legacySynthetic.messages[0].role, 'user');
  assert.equal(legacySynthetic.messages[0].text, 'legacy prompt');
  assert.equal(legacySynthetic.messages[1].role, 'assistant');
  assert.equal(legacySynthetic.messages[1].text, 'legacy answer');
  reloadedEngine.dispose();

  // 3) POST /api/team/soul/spawn 完整 HTTP 路由 + 401/403 门禁 + 建群与复用群 + GET /api/team/instances/swarm/:id 发言可见
  const { SwarmManager } = await import('../plugins/soul-swarm/lib/swarm-manager.mjs');
  const bus = new EventBus();
  const deps = makeMinimalServerDeps(tmpDir, { bus });
  const activeTurns = new Set();
  const mockHarnessRuntime = {
    async runTurn(sid, prompt) {
      activeTurns.add(sid);
      await new Promise((r) => setTimeout(r, 25));
      activeTurns.delete(sid);
      return {
        ok: true,
        aborted: false,
        sessionId: sid,
        text: `Soul本体专家已完成调研：${String(prompt || '').slice(0, 60)}`,
        steps: 2,
        durationMs: 25,
      };
    },
    steer() { return { ok: true }; },
    abort() { return { ok: true, aborted: true }; },
    view() { return { activeTurns: [...activeTurns].map((sessionId) => ({ sessionId })) }; },
  };

  const swarmManager = new SwarmManager({
    dataDir: path.join(tmpDir, 'swarm-data'),
    harnessRuntime: mockHarnessRuntime,
    store: deps.store,
    monitorIntervalMs: 0,
  });
  await swarmManager.init();

  const teamHub = createTeamHub({
    dataDir: tmpDir,
    store: deps.store,
    bus,
    swarmManager,
    codexEngine,
    autoInitNative: false,
  });

  const server = createServer({ ...deps, teamHub });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const baseUrl = `http://127.0.0.1:${port}`;
  const token = readToken(tmpDir);

  try {
    // 未带 token 必须返回 401
    const unauth = await reqJson(baseUrl, 'POST', '/api/team/soul/spawn', {
      body: { prompt: '请审查后端接口', role: 'auditor' },
    });
    assert.equal(unauth.status, 401);
    assert.ok(['UNAUTHORIZED', 'AUTH_REQUIRED'].includes(unauth.json.code));

    // 只读模式必须返回 403 SOUL_READONLY
    {
      let statusCode = 0;
      let raw = '';
      await handleTeamHttp(
        {
          method: 'POST',
          url: '/api/team/soul/spawn',
          socket: { remoteAddress: '127.0.0.1' },
          headers: {},
          body: { prompt: 'readonly check' },
          on() {},
        },
        {
          headersSent: false,
          writableEnded: false,
          writeHead(c) { statusCode = c; this.headersSent = true; },
          end(b) { raw = String(b || ''); this.writableEnded = true; },
        },
        new URL('http://127.0.0.1/api/team/soul/spawn'),
        { teamHub, readonly: true, auth: { ok: () => true } }
      );
      assert.equal(statusCode, 403);
      assert.equal(JSON.parse(raw).code, 'SOUL_READONLY');
    }

    // 首次唤起（不传 swarmId）：自动建群并拉起 host: 'soul' 专家
    const firstSpawn = await reqJson(baseUrl, 'POST', '/api/team/soul/spawn', {
      token,
      body: {
        title: 'Soul 原生架构讨论组',
        role: 'architect',
        prompt: '请从第一性原理评审团队群聊架构',
        workspace: tmpDir,
      },
    });
    assert.equal(firstSpawn.status, 200);
    assert.equal(firstSpawn.json.ok, true);
    assert.equal(firstSpawn.json.host, 'soul');
    assert.ok(firstSpawn.json.swarmId && firstSpawn.json.swarmId.startsWith('sw_'));
    assert.equal(firstSpawn.json.memberName, 'soul-architect');
    assert.equal(firstSpawn.json.member.host, 'soul');

    const swarmId = firstSpawn.json.swarmId;

    // 向同一个 swarmId 追加第二个同角色成员：自动防重名
    const secondSpawn = await reqJson(baseUrl, 'POST', '/api/team/soul/spawn', {
      token,
      body: {
        swarmId,
        role: 'architect',
        prompt: '补充核对边界条件',
      },
    });
    assert.equal(secondSpawn.status, 200);
    assert.equal(secondSpawn.json.ok, true);
    assert.equal(secondSpawn.json.swarmId, swarmId);
    assert.equal(secondSpawn.json.host, 'soul');
    assert.notEqual(secondSpawn.json.memberName, firstSpawn.json.memberName);
    assert.match(secondSpawn.json.memberName, /^soul-architect-[0-9a-f]{4}$/);

    // 等待 Soul 回合自动完成汇报后，检查 GET /api/team/instances/swarm/:id
    const waitDeadline = Date.now() + 3000;
    let swDetailRes = null;
    while (Date.now() < waitDeadline) {
      swDetailRes = await reqJson(baseUrl, 'GET', `/api/team/instances/swarm/${swarmId}`);
      const w1 = swDetailRes.json?.workers?.find((w) => w.name === 'soul-architect');
      if (w1 && w1.status === 'waiting' && w1.lastMessage) break;
      await new Promise((r) => setTimeout(r, 30));
    }
    assert.equal(swDetailRes.status, 200);
    assert.equal(swDetailRes.json.ok, true);
    assert.equal(swDetailRes.json.workers.length, 2);
    const w1 = swDetailRes.json.workers.find((w) => w.name === 'soul-architect');
    assert.ok(w1, '应返回 soul-architect 成员');
    assert.equal(w1.host, 'soul');
    assert.match(w1.lastMessage, /Soul本体专家已完成调研/);
    assert.ok(
      swDetailRes.json.board.some((b) => b.agent === 'soul-architect' && String(b.text).includes('Soul本体专家已完成调研')),
      'board 应实时包含 Soul 本体专家的回复'
    );
  } finally {
    await teamHub.dispose();
    await swarmManager.dispose();
    await new Promise((resolve) => server.close(resolve));
    cleanupTempDir(tmpDir);
  }
});

test('7. 双引擎联合作战 POST /api/team/dual-spawn + linkedCodexAgents 视图 + 双边 steer + 持久化重载', async () => {
  const tmpDir = makeTempDir('soul-v428-dual-');
  const sessionsDir = path.join(tmpDir, 'codex-sessions');
  const mockBin = writeMockCodexCli(tmpDir, sessionsDir);

  const codexEngine = createCodexEngine({
    dataDir: tmpDir,
    codexBinOverride: mockBin,
    sessionsDir,
    pollIntervalMs: 80,
    envOverride: {
      SSLL_API_KEY: ['dummy', 'ssll', 'dual', '0001'].join('_'),
      SSLL_DEEPSEEK_API_KEY: ['dummy', 'deepseek', 'dual', '0002'].join('_'),
    },
  });

  const { SwarmManager } = await import('../plugins/soul-swarm/lib/swarm-manager.mjs');
  const bus = new EventBus();
  const deps = makeMinimalServerDeps(tmpDir, { bus });
  const activeTurns = new Set();
  const mockHarnessRuntime = {
    async runTurn(sid, prompt) {
      activeTurns.add(sid);
      await new Promise((r) => setTimeout(r, 25));
      activeTurns.delete(sid);
      return {
        ok: true,
        aborted: false,
        sessionId: sid,
        text: `Soul联合作战回复：${String(prompt || '').slice(0, 50)}`,
        steps: 1,
        durationMs: 25,
      };
    },
    steer() { return { ok: true }; },
    abort() { return { ok: true, aborted: true }; },
    view() { return { activeTurns: [...activeTurns].map((sessionId) => ({ sessionId })) }; },
  };

  const swarmManager = new SwarmManager({
    dataDir: path.join(tmpDir, 'swarm-data'),
    harnessRuntime: mockHarnessRuntime,
    store: deps.store,
    monitorIntervalMs: 0,
  });
  await swarmManager.init();

  const teamHub = createTeamHub({
    dataDir: tmpDir,
    store: deps.store,
    bus,
    swarmManager,
    codexEngine,
    autoInitNative: false,
  });

  const server = createServer({ ...deps, teamHub });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const baseUrl = `http://127.0.0.1:${port}`;
  const token = readToken(tmpDir);

  try {
    // 1) 未鉴权 401
    const unauth = await reqJson(baseUrl, 'POST', '/api/team/dual-spawn', {
      body: { goal: '无令牌请求', cwd: tmpDir },
    });
    assert.equal(unauth.status, 401);
    assert.ok(['UNAUTHORIZED', 'AUTH_REQUIRED'].includes(unauth.json.code));

    // 2) 只读模式 403 SOUL_READONLY
    {
      let statusCode = 0;
      let raw = '';
      await handleTeamHttp(
        {
          method: 'POST',
          url: '/api/team/dual-spawn',
          socket: { remoteAddress: '127.0.0.1' },
          headers: {},
          body: { goal: 'readonly dual check', cwd: tmpDir },
          on() {},
        },
        {
          headersSent: false,
          writableEnded: false,
          writeHead(c) { statusCode = c; this.headersSent = true; },
          end(b) { raw = String(b || ''); this.writableEnded = true; },
        },
        new URL('http://127.0.0.1/api/team/dual-spawn'),
        { teamHub, readonly: true, auth: { ok: () => true } }
      );
      assert.equal(statusCode, 403);
      assert.equal(JSON.parse(raw).code, 'SOUL_READONLY');
    }

    // 3) 并发拉起 CLI 2 名 + Soul 2 名同群协作
    const dualRes = await reqJson(baseUrl, 'POST', '/api/team/dual-spawn', {
      token,
      body: {
        title: '双引擎联合作战室',
        goal: '并发架构评审与代码落地',
        cwd: tmpDir,
        cliCount: 2,
        soulCount: 2,
      },
    });
    assert.equal(dualRes.status, 200);
    assert.equal(dualRes.json.ok, true);
    assert.equal(dualRes.json.cliCount, 2);
    assert.equal(dualRes.json.soulCount, 2);
    assert.equal(dualRes.json.codexAgents.length, 2);
    assert.equal(dualRes.json.soulMembers.length, 2);
    assert.equal(dualRes.json.errors.length, 0);

    const swarmId = dualRes.json.swarmId;
    const cliId1 = dualRes.json.codexAgents[0].id;
    const cliId2 = dualRes.json.codexAgents[1].id;

    // 持久化落盘校验
    const linksFile = path.join(tmpDir, 'team-dual-links.json');
    assert.ok(fs.existsSync(linksFile), 'team-dual-links.json 应持久化落盘');
    const savedLinks = JSON.parse(fs.readFileSync(linksFile, 'utf8'));
    assert.deepEqual(savedLinks.links[swarmId].sort(), [cliId1, cliId2].sort());

    // 等待 2 名 CLI 专家首轮完成
    await codexEngine.waitForAgent(cliId1, { timeoutMs: 8000 });
    await codexEngine.waitForAgent(cliId2, { timeoutMs: 8000 });
    // 等待 Soul 成员完成首轮汇报
    const soulWaitDeadline = Date.now() + 3000;
    while (Date.now() < soulWaitDeadline) {
      const d = await reqJson(baseUrl, 'GET', `/api/team/instances/swarm/${swarmId}`);
      if (d.json?.workers?.every((w) => w.status === 'waiting')) break;
      await new Promise((r) => setTimeout(r, 30));
    }

    // 4) GET /api/team/instances/swarm/:id 返回 linkedCodexAgents 完整对象（含 messages[]）
    const detail = await reqJson(baseUrl, 'GET', `/api/team/instances/swarm/${swarmId}`);
    assert.equal(detail.status, 200);
    assert.equal(detail.json.linkedCodexAgents.length, 2);
    assert.ok(detail.json.linkedCodexAgents.every((a) => Array.isArray(a.messages) && a.messages.length >= 2));
    assert.ok(
      detail.json.board.some((b) => b.kind === 'system' && String(b.text).includes('已发起双引擎联合作战')),
      '群板报应包含双引擎联合作战系统公告'
    );
    assert.ok(
      detail.json.board.some((b) => b.kind === 'system' && String(b.text).includes('CLI 专家')),
      '群板报应包含 CLI 专家入群记录'
    );

    // 5) listInstances 与 overview 包含 linkedCodexCount 与 lastMessagePreview
    const listRes = await reqJson(baseUrl, 'GET', '/api/team/instances?kind=swarm');
    assert.equal(listRes.status, 200);
    const swItem = listRes.json.instances.find((x) => x.id === swarmId);
    assert.ok(swItem);
    assert.equal(swItem.linkedCodexCount, 2);
    assert.ok(typeof swItem.lastMessagePreview === 'string' && swItem.lastMessagePreview.length > 0);

    const ovRes = await reqJson(baseUrl, 'GET', '/api/team/overview');
    const ovSw = ovRes.json.instances.find((x) => x.kind === 'swarm' && x.id === swarmId);
    assert.equal(ovSw.linkedCodexCount, 2);
    assert.ok(ovSw.lastMessagePreview.length > 0);

    // 6) 精准追问某位 CLI 专家 (targetCodexId)
    const directCliSteer = await reqJson(baseUrl, 'POST', `/api/team/instances/swarm/${swarmId}/steer`, {
      token,
      body: { targetCodexId: cliId1, text: '定向追问 CLI 1 号专家' },
    });
    assert.equal(directCliSteer.status, 200);
    assert.equal(directCliSteer.json.ok, true);
    assert.equal(directCliSteer.json.routed, 'codex');
    assert.equal(directCliSteer.json.agent.id, cliId1);
    const cli1Turn2 = await codexEngine.waitForAgent(cliId1, { timeoutMs: 8000 });
    assert.equal(cli1Turn2.summary.status, 'done');
    assert.match(cli1Turn2.summary.lastMessage, /RESUMED:/);

    // 7) 群内 broadcast=true 双边广播：同时唤醒 Soul 分身并向全部空闲关联 CLI 专家发追问
    const dualBroadcast = await reqJson(baseUrl, 'POST', `/api/team/instances/swarm/${swarmId}/steer`, {
      token,
      body: { broadcast: true, text: '全员广播：汇总第二轮进展' },
    });
    assert.equal(dualBroadcast.status, 200);
    assert.equal(dualBroadcast.json.ok, true);
    assert.equal(dualBroadcast.json.routed, 'dual');
    assert.equal(dualBroadcast.json.codexSteeredCount, 2);
    assert.equal(dualBroadcast.json.codexSteerErrors.length, 0);
    await codexEngine.waitForAgent(cliId1, { timeoutMs: 8000 });
    await codexEngine.waitForAgent(cliId2, { timeoutMs: 8000 });

    // 8) 重载 teamHub 后 dualLinks 持久化恢复校验
    const reloadedHub = createTeamHub({
      dataDir: tmpDir,
      store: deps.store,
      bus,
      swarmManager,
      codexEngine,
      autoInitNative: false,
    });
    assert.equal(reloadedHub.getLinkedCodexAgents(swarmId).length, 2);
  } finally {
    await teamHub.dispose();
    await swarmManager.dispose();
    await new Promise((resolve) => server.close(resolve));
    cleanupTempDir(tmpDir);
  }
});

test('8. 主对话专家团队工具 registerTeamTools（7工具注册 / 端到端 / 只读拒写 / SOCIAL_READONLY_DENY 红线）', async () => {
  const tmpDir = makeTempDir('soul-v428-tools-');
  const sessionsDir = path.join(tmpDir, 'codex-sessions');
  const mockBin = writeMockCodexCli(tmpDir, sessionsDir);

  const codexEngine = createCodexEngine({
    dataDir: tmpDir,
    codexBinOverride: mockBin,
    sessionsDir,
    pollIntervalMs: 80,
    envOverride: {
      SSLL_API_KEY: ['dummy', 'ssll', 'tools', '0001'].join('_'),
      SSLL_DEEPSEEK_API_KEY: ['dummy', 'deepseek', 'tools', '0002'].join('_'),
    },
  });

  const { SwarmManager } = await import('../plugins/soul-swarm/lib/swarm-manager.mjs');
  const bus = new EventBus();
  const store = new SessionStore(path.join(tmpDir, 'sessions'));
  const activeTurns = new Set();
  const mockHarnessRuntime = {
    async runTurn(sid) {
      activeTurns.add(sid);
      await new Promise((r) => setTimeout(r, 20));
      activeTurns.delete(sid);
      return { ok: true, aborted: false, sessionId: sid, text: 'Soul tool reply ok', steps: 1, durationMs: 20 };
    },
    steer() { return { ok: true }; },
    abort() { return { ok: true, aborted: true }; },
    view() { return { activeTurns: [...activeTurns].map((sessionId) => ({ sessionId })) }; },
  };
  const swarmManager = new SwarmManager({
    dataDir: path.join(tmpDir, 'swarm-data'),
    harnessRuntime: mockHarnessRuntime,
    store,
    monitorIntervalMs: 0,
  });
  await swarmManager.init();

  const teamHub = createTeamHub({
    dataDir: tmpDir,
    store,
    bus,
    swarmManager,
    codexEngine,
    autoInitNative: false,
  });

  try {
    // 1) SOCIAL_READONLY_DENY 与内置 yanqing-social-readonly preset 必须覆盖全部 6 个写工具
    const socialPreset = BUILTIN_PRESETS.find((p) => p.id === 'yanqing-social-readonly');
    assert.ok(socialPreset, '应存在 yanqing-social-readonly 内置 preset');
    for (const writeTool of TEAM_WRITE_TOOL_NAMES) {
      assert.ok(SOCIAL_READONLY_DENY.includes(writeTool), `SOCIAL_READONLY_DENY 必须包含 ${writeTool}`);
      assert.ok(socialPreset.toolPolicy.deny.includes(writeTool), `social readonly preset 必须拒绝 ${writeTool}`);
    }
    assert.ok(!SOCIAL_READONLY_DENY.includes('team_status'), '纯只读工具 team_status 不应被列入写拒绝清单');

    // 2) 注册 7 个工具到 ToolRegistry 并校验策略分类（非 unknown）
    const registry = new ToolRegistry();
    let globalReadonly = false;
    const regRes = registerTeamTools(registry, {
      teamHub,
      codexEngine,
      config: { workspace: tmpDir },
      readonly: () => globalReadonly,
    });
    assert.equal(regRes.registered.length, 7);
    for (const name of TEAM_TOOL_NAMES) {
      assert.ok(registry.tools.has(name), `ToolRegistry 应注册 ${name}`);
      const verdict = await registry.evaluatePolicy(name, {}, {});
      assert.equal(verdict.allowed, true, `${name} 应具备显式 effect 分类并在默认策略下放行`);
    }

    // 3) 端到端调用 team_dual_spawn & team_status & team_steer
    const dualOut = await registry.tools.get('team_dual_spawn').handler(
      { title: '主对话召唤群', goal: '端到端验证主对话召唤双引擎团队', cliCount: 1, soulCount: 1 },
      { workspace: tmpDir }
    );
    assert.equal(dualOut.ok, true);
    assert.equal(dualOut.cliCount, 1);
    assert.equal(dualOut.soulCount, 1);
    const cliId = dualOut.codexAgents[0].id;
    const swarmId = dualOut.swarmId;
    await codexEngine.waitForAgent(cliId, { timeoutMs: 8000 });

    const ovOut = await registry.tools.get('team_status').handler({}, {});
    assert.equal(ovOut.ok, true);
    assert.ok(ovOut.summary.swarmCount >= 1);

    const swOut = await registry.tools.get('team_status').handler({ swarmId }, {});
    assert.equal(swOut.ok, true);
    assert.equal(swOut.linkedCodexAgents.length, 1);

    const agOut = await registry.tools.get('team_status').handler({ agentId: cliId }, {});
    assert.equal(agOut.ok, true);
    assert.equal(agOut.agent.id, cliId);

    const steerOut = await registry.tools.get('team_steer').handler(
      { swarmId, targetCodexId: cliId, message: '来自主对话工具的定向追问' },
      {}
    );
    assert.equal(steerOut.ok, true);
    assert.equal(steerOut.routed, 'codex');
    await codexEngine.waitForAgent(cliId, { timeoutMs: 8000 });

    // 4) ctx.readonly = true 必须拒绝全部 6 个写工具，但允许只读 team_status
    for (const writeTool of TEAM_WRITE_TOOL_NAMES) {
      const blocked = await registry.tools.get(writeTool).handler(
        { goal: 'x', prompt: 'x', topic: 'x', message: 'x', agentId: cliId, swarmId },
        { readonly: true, workspace: tmpDir }
      );
      assert.equal(blocked.ok, false, `ctx.readonly 下 ${writeTool} 必须拒绝`);
      assert.equal(blocked.code, 'SOUL_READONLY');
    }
    const roStatus = await registry.tools.get('team_status').handler({}, { readonly: true });
    assert.equal(roStatus.ok, true, 'ctx.readonly 下纯只读 team_status 仍应允许');

    // 5) 全局 readonly() === true 同样拒绝全部 6 个写工具
    globalReadonly = true;
    for (const writeTool of TEAM_WRITE_TOOL_NAMES) {
      const blocked = await registry.tools.get(writeTool).handler(
        { goal: 'x', prompt: 'x', topic: 'x', message: 'x', agentId: cliId, swarmId },
        { workspace: tmpDir }
      );
      assert.equal(blocked.ok, false, `global readonly 下 ${writeTool} 必须拒绝`);
      assert.equal(blocked.code, 'SOUL_READONLY');
    }
  } finally {
    await teamHub.dispose();
    await swarmManager.dispose();
    cleanupTempDir(tmpDir);
  }
});

test('9. 红队 QA 回归：P0 PTC写判定+写面manifest / P1 codex/spawn绑群 / 广播不跳running / 密封群拒注 / resume边界防护', async () => {
  const tmpDir = makeTempDir('soul-v428-qa-');
  const sessionsDir = path.join(tmpDir, 'codex-sessions');
  const mockBin = writeMockCodexCli(tmpDir, sessionsDir);

  const codexEngine = createCodexEngine({
    dataDir: tmpDir,
    codexBinOverride: mockBin,
    sessionsDir,
    pollIntervalMs: 80,
    envOverride: {
      SSLL_API_KEY: ['dummy', 'ssll', 'qa', '0001'].join('_'),
      SSLL_DEEPSEEK_API_KEY: ['dummy', 'deepseek', 'qa', '0002'].join('_'),
    },
  });

  // 1) P0-2: PTC_WRITE_TOOLS & isWriteToolCall & HTTP_WRITE_ROUTES
  for (const writeTool of TEAM_WRITE_TOOL_NAMES) {
    assert.equal(PTC_WRITE_TOOLS.has(writeTool), true, `PTC_WRITE_TOOLS 必须包含 ${writeTool}`);
    assert.equal(isWriteToolCall(writeTool, {}), true, `isWriteToolCall(${writeTool}) 必须返回 true`);
  }
  assert.equal(isWriteToolCall('team_status', {}), false, '纯只读 team_status 必须返回 false');
  assert.ok(HTTP_WRITE_ROUTES['POST /api/team/soul/spawn']);
  assert.ok(HTTP_WRITE_ROUTES['POST /api/team/dual-spawn']);
  assert.equal(classifyHttp('POST', '/api/team/soul/spawn').verdict, 'write');
  assert.equal(classifyHttp('POST', '/api/team/dual-spawn').verdict, 'write');

  // 2) P1-6: _buildCliArgs(resume) 空 sessionId 必须 fail-fast 抛错 + "-" prompt 规范化防护
  assert.throws(
    () =>
      codexEngine._buildCliArgs({
        subMode: 'resume',
        sessionId: '',
        cwd: tmpDir,
        provider: 'official',
        perm: { bypassAll: true },
        prompt: 'should fail fast',
      }),
    /缺少合法的 sessionId/
  );
  const fakeSid = 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee';
  const dashArgs = codexEngine._buildCliArgs({
    subMode: 'resume',
    sessionId: fakeSid,
    cwd: tmpDir,
    provider: 'official',
    perm: { bypassAll: true },
    prompt: ' - ',
  });
  const dashSep = dashArgs.indexOf('--');
  assert.deepEqual(dashArgs.slice(dashSep), ['--', fakeSid, '（用户输入: -）']);

  // 3) P1-1 / P1-2 / P1-6 HTTP 联测
  const { SwarmManager } = await import('../plugins/soul-swarm/lib/swarm-manager.mjs');
  const bus = new EventBus();
  const deps = makeMinimalServerDeps(tmpDir, { bus });
  const activeTurns = new Set();
  const mockHarnessRuntime = {
    async runTurn(sid) {
      activeTurns.add(sid);
      await new Promise((r) => setTimeout(r, 20));
      activeTurns.delete(sid);
      return { ok: true, aborted: false, sessionId: sid, text: 'QA soul ok', steps: 1, durationMs: 20 };
    },
    steer() { return { ok: true }; },
    abort() { return { ok: true, aborted: true }; },
    view() { return { activeTurns: [...activeTurns].map((sessionId) => ({ sessionId })) }; },
  };
  const swarmManager = new SwarmManager({
    dataDir: path.join(tmpDir, 'swarm-data'),
    harnessRuntime: mockHarnessRuntime,
    store: deps.store,
    monitorIntervalMs: 0,
  });
  await swarmManager.init();

  // 构造一个普通 Swarm 与一个绑定密封委员会的 Swarm
  const normalSw = await swarmManager.createSwarm({ title: 'QA 普通联合作战群', owner: 'lead' });
  const sealedSw = await swarmManager.createSwarm({
    title: 'QA 密封盲审群',
    owner: 'chair',
    meta: { committeeId: 'cm_sealed_qa_01' },
  });
  const mockCommittee = {
    state: {
      committees: {
        cm_sealed_qa_01: {
          committeeId: 'cm_sealed_qa_01',
          swarmId: sealedSw.swarmId,
          phase: 'DELIBERATING',
        },
      },
    },
    overview: () => ({ committees: [] }),
  };

  const teamHub = createTeamHub({
    dataDir: tmpDir,
    store: deps.store,
    bus,
    swarmManager,
    committeeOrchestrator: mockCommittee,
    codexEngine,
    autoInitNative: false,
  });

  const server = createServer({ ...deps, teamHub });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const baseUrl = `http://127.0.0.1:${port}`;
  const token = readToken(tmpDir);

  try {
    // 3a) P1-1: POST /api/team/codex/spawn 带 swarmId 自动绑定并写板报
    const boundSpawn = await reqJson(baseUrl, 'POST', '/api/team/codex/spawn', {
      token,
      body: {
        name: 'bound-cli-expert',
        provider: 'official',
        cwd: tmpDir,
        swarmId: normalSw.swarmId,
        prompt: 'hello bound swarm',
      },
    });
    assert.equal(boundSpawn.status, 200);
    assert.equal(boundSpawn.json.ok, true);
    assert.equal(boundSpawn.json.swarmId, normalSw.swarmId);
    assert.equal(boundSpawn.json.linked, true);
    const boundId = boundSpawn.json.agent.id;
    await codexEngine.waitForAgent(boundId, { timeoutMs: 8000 });
    await new Promise((r) => setTimeout(r, 40));

    const normDetail = await reqJson(baseUrl, 'GET', `/api/team/instances/swarm/${normalSw.swarmId}`);
    assert.equal(normDetail.status, 200);
    assert.equal(normDetail.json.linkedCodexAgents.length, 1);
    assert.equal(normDetail.json.linkedCodexAgents[0].id, boundId);
    assert.ok(
      normDetail.json.board.some((b) => b.kind === 'system' && String(b.text).includes('bound-cli-expert')),
      '绑群拉起 CLI 专家后应在群板报写入入群提示'
    );

    // 3b) P1-2: 跨群 targetCodexId 必须被 404 CODEX_NOT_IN_SWARM 拦截
    const outsideSpawn = await reqJson(baseUrl, 'POST', '/api/team/codex/spawn', {
      token,
      body: { name: 'outside-cli', provider: 'official', cwd: tmpDir, prompt: 'outside task' },
    });
    const outsideId = outsideSpawn.json.agent.id;
    await codexEngine.waitForAgent(outsideId, { timeoutMs: 8000 });
    const crossSteer = await reqJson(baseUrl, 'POST', `/api/team/instances/swarm/${normalSw.swarmId}/steer`, {
      token,
      body: { targetCodexId: outsideId, text: '不应允许跨群追问' },
    });
    assert.equal(crossSteer.status, 404);
    assert.equal(crossSteer.json.code, 'CODEX_NOT_IN_SWARM');

    // 3c) P1-2: broadcast=true 对 running 中的关联 CLI 专家不再静默跳过，直接入队 pendingSteers
    const runningSpawn = await reqJson(baseUrl, 'POST', '/api/team/codex/spawn', {
      token,
      body: {
        name: 'running-cli-expert',
        provider: 'official',
        cwd: tmpDir,
        swarmId: normalSw.swarmId,
        prompt: 'MOCK_SLEEP',
      },
    });
    const runningId = runningSpawn.json.agent.id;
    assert.equal(runningSpawn.json.agent.status, 'running');

    const bcastRes = await reqJson(baseUrl, 'POST', `/api/team/instances/swarm/${normalSw.swarmId}/steer`, {
      token,
      body: { broadcast: true, text: '广播给含 running 在内的全部关联 CLI 专家' },
    });
    assert.equal(bcastRes.status, 200);
    assert.equal(bcastRes.json.routed, 'dual');
    assert.equal(bcastRes.json.codexSteeredCount, 2, 'broadcast 必须覆盖 running 中的关联 CLI 专家');
    assert.ok(bcastRes.json.codexSteeredIds.includes(runningId));
    const runningSummary = codexEngine.getAgent(runningId);
    assert.ok(
      runningSummary.messages.some((m) => m.role === 'user' && m.text.includes('广播给含 running 在内的全部关联 CLI 专家')),
      'running 中 CLI 专家应收到排队追问并记录 user 消息'
    );
    codexEngine.stopAgent(runningId);
    await codexEngine.waitForAgent(boundId, { timeoutMs: 8000 });

    // 3d) P1-6: 密封委员会群聊全面拒绝外部成员注入 + 详情含 linkedCodexCount: 0
    const beforeAgentCount = codexEngine.listAgents().length;
    const sealedSoul = await reqJson(baseUrl, 'POST', '/api/team/soul/spawn', {
      token,
      body: { swarmId: sealedSw.swarmId, prompt: '尝试注入密封群' },
    });
    assert.equal(sealedSoul.status, 403);
    assert.equal(sealedSoul.json.code, 'COMMITTEE_SEALED');

    const sealedDual = await reqJson(baseUrl, 'POST', '/api/team/dual-spawn', {
      token,
      body: { swarmId: sealedSw.swarmId, goal: '尝试双引擎注入密封群', cwd: tmpDir },
    });
    assert.equal(sealedDual.status, 403);
    assert.equal(sealedDual.json.code, 'COMMITTEE_SEALED');

    const sealedCodex = await reqJson(baseUrl, 'POST', '/api/team/codex/spawn', {
      token,
      body: { swarmId: sealedSw.swarmId, prompt: '尝试绑 CLI 到密封群', cwd: tmpDir },
    });
    assert.equal(sealedCodex.status, 403);
    assert.equal(sealedCodex.json.code, 'COMMITTEE_SEALED');
    assert.equal(codexEngine.listAgents().length, beforeAgentCount, '密封群拦截必须在 spawnAgent 之前生效，不产生孤儿 CLI 进程');

    const sealedDetail = await reqJson(baseUrl, 'GET', `/api/team/instances/swarm/${sealedSw.swarmId}`);
    assert.equal(sealedDetail.status, 200);
    assert.equal(sealedDetail.json.committeeSealed, true);
    assert.deepEqual(sealedDetail.json.linkedCodexAgents, []);
    assert.equal(sealedDetail.json.linkedCodexCount, 0);
  } finally {
    await teamHub.dispose();
    await swarmManager.dispose();
    await new Promise((resolve) => server.close(resolve));
    cleanupTempDir(tmpDir);
  }
});
