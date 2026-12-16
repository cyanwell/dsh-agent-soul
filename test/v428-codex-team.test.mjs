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
const resumeSid = isResume ? args[2] : null;

let lastMsgFile = null;
let cwd = process.cwd();
let provider = 'openai';
for (let i = 0; i < args.length; i++) {
  if (args[i] === '-o' && args[i + 1]) lastMsgFile = args[i + 1];
  if (args[i] === '-C' && args[i + 1]) cwd = args[i + 1];
  if (args[i] === '-c' && args[i + 1] && args[i + 1].startsWith('model_provider=')) {
    provider = args[i + 1].split('=')[1].replace(/^"|"$/g, '');
  }
}
const sepIdx = args.indexOf('--');
const prompt = sepIdx >= 0 ? args.slice(sepIdx + 1).join(' ') : '';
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
    const deadline = Date.now() + 12000;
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
    const pipeDeadline = Date.now() + 12000;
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
