import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

import { EventBus } from '../src/events/bus.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { createPluginHost } from '../src/kernel/plugin-host.mjs';
import { createBuiltinPluginDescriptors, createFirstClassRepoPluginDescriptors } from '../src/plugins/index.mjs';
import { createTeamHub } from '../src/team/team-hub.mjs';
import { handleTeamHttp, disposeTeamSse, getTeamSseStats } from '../src/team/team-http.mjs';
import { createCognitiveHub, COGNITIVE_STATES } from '../src/cognitive/cognitive-hub.mjs';
import { handleCognitiveHttp } from '../src/cognitive/cognitive-http.mjs';
import { createEchoGraphHmmTracker } from '../src/db/echo-graph-hmm.mjs';
import { createServer } from '../src/web/server.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { isLoopbackReq as isDejaVuLoopbackReq } from '../plugins/dejavu/lib/http.mjs';
import { openSqlite } from '../plugins/dejavu/lib/db.mjs';
import { ensureDejaVuSchema, upsertCard, VEC_DIM } from '../plugins/dejavu/lib/store.mjs';
import { createDejaVuEngine } from '../plugins/dejavu/lib/engine.mjs';

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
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

function makeFakeReqRes({ method = 'GET', url = '/', remoteAddress = '127.0.0.1', headers = {}, body = null } = {}) {
  const req = {
    method,
    url,
    headers,
    socket: { remoteAddress },
    body: body !== null ? body : undefined,
    on() {},
  };
  let statusCode = null;
  let resHeaders = {};
  let rawBody = '';
  const res = {
    headersSent: false,
    writableEnded: false,
    writeHead(code, h) {
      statusCode = code;
      resHeaders = h || {};
      this.headersSent = true;
    },
    write(chunk) {
      rawBody += String(chunk);
      return true;
    },
    end(chunk) {
      if (chunk !== undefined) rawBody += String(chunk);
      this.writableEnded = true;
    },
    on() {},
    getResult() {
      let json = null;
      try { json = JSON.parse(rawBody); } catch {}
      return { statusCode, headers: resHeaders, rawBody, json };
    },
  };
  return { req, res };
}

function makeNormalizedVector(seedIdx) {
  const v = new Float32Array(VEC_DIM);
  v[seedIdx % VEC_DIM] = 0.9;
  v[(seedIdx + 1) % VEC_DIM] = 0.4358899;
  return v;
}

test('1. 一等原生插件免手动安装自动激活 + 单实例共享 + 用户目录同 ID 自动避让零冲突', async () => {
  const tmpDir = makeTempDir('soul-v225-fc-');
  const userPluginsDir = path.join(tmpDir, 'plugins');
  const bus = new EventBus();
  const deps = makeMinimalServerDeps(tmpDir, { bus });

  // 验证：空 dataDir/plugins 下，全部一等插件自动产出描述符
  const firstClass = createFirstClassRepoPluginDescriptors({ userPluginsDir });
  assert.deepEqual(firstClass.map((d) => d.id), ['soul-swarm', 'agent-committee', 'dejavu', 'always-on-intent', 'soul-vm-bridge']);

  const builtinPlugins = createBuiltinPluginDescriptors({
    includeTelemetry: false,
    extraPlugins: firstClass,
  });

  const pluginHost = createPluginHost({
    dataDir: tmpDir,
    userPluginsDir,
    builtinPlugins,
    tools: deps.tools,
    loop: deps.loop,
    bus,
    config: deps.config,
    services: { store: deps.store },
    log: () => {},
  });

  await pluginHost.startAll();

  const teamHub = createTeamHub({
    dataDir: tmpDir,
    pluginHost,
    store: deps.store,
    bus,
  });
  const hmmTracker = createEchoGraphHmmTracker();
  const cognitiveHub = createCognitiveHub({
    dataDir: tmpDir,
    config: deps.config,
    pluginHost,
    hmmTracker,
    bus,
  });

  const server = createServer({
    ...deps,
    pluginHost,
    hmmTracker,
    teamHub,
    cognitiveHub,
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const baseUrl = `http://127.0.0.1:${port}`;

  try {
    // 严格单实例共享验证：TeamHub / CognitiveHub 与 PluginHost 指向完全相同的底层实例
    assert.equal(teamHub.getSwarm(), pluginHost.getService('swarm'));
    assert.equal(teamHub.getCommittee(), pluginHost.getService('committee'));
    assert.equal(cognitiveHub.getDejaVu(), pluginHost.getService('dejavu'));

    // 旧兼容路由 /api/p/* 全部 200 可达
    const rSw = await reqJson(baseUrl, 'GET', '/api/p/soul-swarm/swarms');
    assert.equal(rSw.status, 200);
    assert.equal(rSw.json.ok, true);

    const rCm = await reqJson(baseUrl, 'GET', '/api/p/agent-committee/overview');
    assert.equal(rCm.status, 200);
    assert.equal(rCm.json.ok, true);

    const rDv = await reqJson(baseUrl, 'GET', '/api/p/dejavu/status');
    assert.equal(rDv.status, 200);
    assert.equal(rDv.json.ok, true);

    // 原生一等总览路由正确反映共享标记
    const rTeamOv = await reqJson(baseUrl, 'GET', '/api/team/overview');
    assert.equal(rTeamOv.status, 200);
    assert.equal(rTeamOv.json.engines.sharedWithPluginHost.swarm, true);
    assert.equal(rTeamOv.json.engines.sharedWithPluginHost.committee, true);

    const rCogOv = await reqJson(baseUrl, 'GET', '/api/cognitive/overview', { token: readToken(tmpDir) });
    assert.equal(rCogOv.status, 200);
    assert.equal(rCogOv.json.dejavu.sharedWithPluginHost, true);

    // 避让机制验证：若用户目录已有 soul-swarm/plugin.json，自动避让不产生冲突
    const fakeUserSwarmDir = path.join(userPluginsDir, 'soul-swarm');
    fs.mkdirSync(fakeUserSwarmDir, { recursive: true });
    fs.writeFileSync(path.join(fakeUserSwarmDir, 'plugin.json'), JSON.stringify({ id: 'soul-swarm', name: 'user-override' }));
    const afterOverride = createFirstClassRepoPluginDescriptors({ userPluginsDir });
    assert.deepEqual(afterOverride.map((d) => d.id), ['agent-committee', 'dejavu', 'always-on-intent', 'soul-vm-bridge']);
  } finally {
    await teamHub.dispose();
    cognitiveHub.dispose();
    await pluginHost.disposeAll();
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('2. 原生智能体团队内核全链路（overview / instances / detail 密封保护 / steer / kill / SSE stream）', async () => {
  const tmpDir = makeTempDir('soul-v225-team-');
  const bus = new EventBus();
  const deps = makeMinimalServerDeps(tmpDir, { bus });
  const firstClass = createFirstClassRepoPluginDescriptors({
    userPluginsDir: path.join(tmpDir, 'plugins'),
    ids: ['soul-swarm', 'agent-committee'],
  });
  const pluginHost = createPluginHost({
    dataDir: tmpDir,
    builtinPlugins: createBuiltinPluginDescriptors({ includeTelemetry: false, extraPlugins: firstClass }),
    tools: deps.tools,
    loop: deps.loop,
    bus,
    config: deps.config,
    services: { store: deps.store },
    log: () => {},
  });
  await pluginHost.startAll();

  const teamHub = createTeamHub({ dataDir: tmpDir, pluginHost, store: deps.store, bus });
  const server = createServer({ ...deps, pluginHost, teamHub });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const baseUrl = `http://127.0.0.1:${port}`;
  const token = readToken(tmpDir);

  try {
    const swarm = teamHub.getSwarm();
    const committee = teamHub.getCommittee();

    // 1. 创建一个独立 Swarm 并登记 2 个 external 成员 + 发一条板报 + 提一条告警
    const swRes = await swarm.createSwarm({ title: 'Rust 核心迁移编队', owner: 'lead' });
    assert.equal(swRes.ok, true);
    const swarmId = swRes.swarmId;
    await swarm.registerExternalMember(swarmId, { name: 'alpha', role: 'coder', tier: 2, model: 'test-model-a' });
    await swarm.registerExternalMember(swarmId, { name: 'beta', role: 'reviewer', tier: 2, model: 'test-model-b' });
    await swarm.post(swarmId, { agent: 'alpha', channel: 'general', text: '已完成核心模块初稿', autoWake: false });
    swarm.raiseAttention(swarmId, { kind: 'review', agent: 'alpha', summary: '请求 review 新接口契约' });

    // 2. 召集一个 Committee（blind_only，2 名 external 委员），并由委员 A 投下一张密封盲审票
    const cmRes = await committee.convene({
      topic: '团队与认知面板融合评审',
      question: '是否合并 Swarm 与 Committee 顶栏入口？',
      deliberationMode: 'blind_only',
      chair: { id: 'chair', host: 'external' },
      members: [
        { id: 'mem-a', host: 'external', role: 'architect' },
        { id: 'mem-b', host: 'external', role: 'qa' },
      ],
    });
    assert.equal(cmRes.ok, true);
    const committeeId = cmRes.committeeId;
    const tokA = cmRes.dispatched.find((d) => d.memberId === 'mem-a')?.actorToken;
    assert.ok(tokA);

    const repA = await committee.submitReport({
      committeeId,
      memberId: 'mem-a',
      actorToken: tokA,
      opinion: 'SECRET_BLIND_BALLOT_MUST_NOT_LEAK_BEFORE_SEAL',
      vote: 'reject',
      confidence: 'high',
    });
    assert.equal(repA.ok, true);

    // 3. GET /api/team/overview 验证统一汇总
    const rOv = await reqJson(baseUrl, 'GET', '/api/team/overview');
    assert.equal(rOv.status, 200);
    assert.equal(rOv.json.ok, true);
    assert.equal(rOv.json.summary.committeeCount, 1);
    assert.ok(rOv.json.summary.swarmCount >= 2); // 独立 swarm + 委员会底层 swarm
    assert.ok(rOv.json.summary.onlineMembers >= 2);
    assert.ok(rOv.json.summary.openAttentions >= 1);
    assert.ok(Array.isArray(rOv.json.activeDagWaves));
    assert.ok(Array.isArray(rOv.json.openAttentions));

    // 4. GET /api/team/instances 验证字段完整与筛选
    const rList = await reqJson(baseUrl, 'GET', '/api/team/instances');
    assert.equal(rList.status, 200);
    assert.ok(rList.json.instances.length >= 3);
    for (const item of rList.json.instances) {
      assert.ok(item.kind === 'swarm' || item.kind === 'committee');
      assert.equal(typeof item.id, 'string');
      assert.equal(typeof item.title, 'string');
      assert.equal(typeof item.status, 'string');
      assert.equal(typeof item.membersCount, 'number');
      assert.equal(typeof item.workingCount, 'number');
      assert.equal(typeof item.elapsedMs, 'number');
      assert.equal(typeof item.updatedAt, 'string');
    }

    const rOnlyCm = await reqJson(baseUrl, 'GET', '/api/team/instances?kind=committee');
    assert.equal(rOnlyCm.json.instances.length, 1);
    assert.equal(rOnlyCm.json.instances[0].id, committeeId);

    // 5. GET /api/team/instances/committee/:id 严格密封保护断言（绝不泄漏未封轮票面与 secret！）
    const rCmDetail = await reqJson(baseUrl, 'GET', `/api/team/instances/committee/${committeeId}`);
    assert.equal(rCmDetail.status, 200);
    assert.equal(rCmDetail.json.ok, true);
    assert.equal(rCmDetail.json.kind, 'committee');
    assert.equal(rCmDetail.json.sealed, true);
    assert.equal(rCmDetail.json.identityRevealed, false);
    assert.equal(rCmDetail.text.includes('SECRET_BLIND_BALLOT_MUST_NOT_LEAK_BEFORE_SEAL'), false);
    assert.equal(rCmDetail.text.includes('actorToken'), false);

    // 6. GET /api/team/instances/swarm/:id 完整详情验证
    const rSwDetail = await reqJson(baseUrl, 'GET', `/api/team/instances/swarm/${swarmId}`);
    assert.equal(rSwDetail.status, 200);
    assert.equal(rSwDetail.json.kind, 'swarm');
    assert.equal(rSwDetail.json.workers.length, 2);
    assert.ok(rSwDetail.json.board.some((b) => String(b.text).includes('已完成核心模块初稿')));
    assert.ok(rSwDetail.json.attentions.length >= 1);

    // 7. 鉴权红线：无 token 写路由返回 401
    const rNoTok = await reqJson(baseUrl, 'POST', `/api/team/instances/swarm/${swarmId}/steer`, {
      body: { target: 'alpha', text: '请补充边界单测' },
    });
    assert.equal(rNoTok.status, 401);

    // 8. SSE 实时流验证：连接 /api/team/instances/swarm/:id/stream → 收到首帧 snapshot → 触发 steer 收到实时事件
    const sseReceived = [];
    const sseDone = new Promise((resolve, reject) => {
      const req = http.get(`${baseUrl}/api/team/instances/swarm/${swarmId}/stream`, (res) => {
        assert.equal(res.statusCode, 200);
        assert.match(String(res.headers['content-type'] || ''), /text\/event-stream/);
        let buf = '';
        res.setEncoding('utf8');
        res.on('data', (chunk) => {
          buf += chunk;
          const frames = buf.split('\n\n');
          buf = frames.pop() || '';
          for (const frame of frames) {
            const evMatch = frame.match(/^event:\s*(.+)$/m);
            const dataMatch = frame.match(/^data:\s*(.+)$/m);
            if (evMatch && dataMatch) {
              try {
                sseReceived.push({ event: evMatch[1].trim(), data: JSON.parse(dataMatch[1]) });
              } catch {}
            }
          }
          if (sseReceived.some((x) => x.event === 'snapshot') && sseReceived.some((x) => x.event === 'steer')) {
            req.destroy();
            resolve();
          }
        });
        res.on('error', () => resolve());
      });
      req.on('error', (err) => {
        if (sseReceived.some((x) => x.event === 'steer')) resolve();
        else reject(err);
      });
    });

    // 等待 snapshot 落定后发送 steer
    await new Promise((r) => setTimeout(r, 80));
    const rSteer = await reqJson(baseUrl, 'POST', `/api/team/instances/swarm/${swarmId}/steer`, {
      token,
      body: { target: 'alpha', text: '优先补全 SSE 断开清理测试' },
    });
    assert.equal(rSteer.status, 200);
    assert.equal(rSteer.json.ok, true);
    assert.equal(rSteer.json.kind, 'swarm');
    assert.ok(rSteer.json.entry && String(rSteer.json.entry.text).includes('优先补全 SSE 断开清理测试'));

    await Promise.race([
      sseDone,
      new Promise((_, rej) => setTimeout(() => rej(new Error('SSE stream timeout')), 3000)),
    ]);
    assert.ok(sseReceived.some((x) => x.event === 'snapshot'));
    assert.ok(sseReceived.some((x) => x.event === 'board_post'));
    assert.ok(sseReceived.some((x) => x.event === 'steer'));

    // 9. Committee 统一 steer 与 kill（解散）验证
    const rCmSteer = await reqJson(baseUrl, 'POST', `/api/team/instances/committee/${committeeId}/steer`, {
      token,
      body: { broadcast: true, text: '请在 5 分钟内收口第一轮评审' },
    });
    assert.equal(rCmSteer.status, 200);
    assert.equal(rCmSteer.json.ok, true);
    assert.equal(rCmSteer.json.committeeId, committeeId);

    const rCmKill = await reqJson(baseUrl, 'POST', `/api/team/instances/committee/${committeeId}/kill`, {
      token,
      body: { scope: 'committee', reason: '回归测试解散验收' },
    });
    assert.equal(rCmKill.status, 200);
    assert.equal(rCmKill.json.ok, true);
    assert.equal(rCmKill.json.phase, 'CLOSED');
    assert.equal(rCmKill.json.audit.scope, 'committee');

    // 10. Swarm 统一 kill（先杀单人再终止整队）验证
    const rKillOne = await reqJson(baseUrl, 'POST', `/api/team/instances/swarm/${swarmId}/kill`, {
      token,
      body: { target: 'beta', reason: '单人回收测试' },
    });
    assert.equal(rKillOne.status, 200);
    assert.equal(rKillOne.json.scope, 'worker');
    assert.deepEqual(rKillOne.json.killed, ['beta']);

    const rKillAll = await reqJson(baseUrl, 'POST', `/api/team/instances/swarm/${swarmId}/kill`, {
      token,
      body: { scope: 'swarm', reason: '全队回收测试' },
    });
    assert.equal(rKillAll.status, 200);
    assert.equal(rKillAll.json.scope, 'swarm');
    assert.equal(rKillAll.json.swarmStatus, 'terminated');
  } finally {
    await teamHub.dispose();
    await pluginHost.disposeAll();
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('3. 原生认知哨兵内核（DejaVu 3.0 × HMM 状态加权召回 / overview / timeline / feedback 闭环）', async () => {
  const tmpDir = makeTempDir('soul-v225-cog-');
  const bus = new EventBus();
  const deps = makeMinimalServerDeps(tmpDir, { bus });
  const firstClass = createFirstClassRepoPluginDescriptors({
    userPluginsDir: path.join(tmpDir, 'plugins'),
    ids: ['dejavu'],
  });
  const pluginHost = createPluginHost({
    dataDir: tmpDir,
    builtinPlugins: createBuiltinPluginDescriptors({ includeTelemetry: false, extraPlugins: firstClass }),
    tools: deps.tools,
    loop: deps.loop,
    bus,
    config: deps.config,
    services: { store: deps.store },
    log: () => {},
  });
  await pluginHost.startAll();

  const hmmTracker = createEchoGraphHmmTracker();
  const cognitiveHub = createCognitiveHub({
    dataDir: tmpDir,
    config: deps.config,
    pluginHost,
    hmmTracker,
    bus,
  });

  const server = createServer({ ...deps, pluginHost, hmmTracker, cognitiveHub });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const baseUrl = `http://127.0.0.1:${port}`;
  const token = readToken(tmpDir);

  try {
    // 1. 写入 3 张 DejaVu 认识卡（通过共享 DB，零双实例冲突）
    const dvSvc = pluginHost.getService('dejavu');
    assert.ok(dvSvc && dvSvc.dbPath);
    const db = openSqlite(dvSvc.dbPath, { mode: 'readwrite' });
    try {
      ensureDejaVuSchema(db);
      upsertCard(db, {
        cardId: 'bc:ps-pitfall',
        topic: 'Windows PowerShell 语法避坑',
        scope: 'Windows PowerShell 5.1 终端命令执行注意事项与避坑',
        cardKind: 'belief',
        status: 'active',
        currentText: '禁止在 PowerShell 5.1 使用 && 拼接命令，必须改用分号并检查 LASTEXITCODE，避免语法报错踩坑',
        confirmCount: 3,
        conflictScore: 0,
        evidencePtrs: ['log:sess-old#seq=12'],
      });
      upsertCard(db, {
        cardId: 'bc:sqlite-wal',
        topic: 'SQLite WAL 锁排查经验',
        scope: '并发读写 SQLite 数据库锁冲突排查',
        cardKind: 'status',
        status: 'active',
        currentText: 'SQLite 多连接并发写入时优先检查只读连接句柄是否及时关闭，防止数据库繁忙报错',
        confirmCount: 2,
        conflictScore: 1.5,
        pendingText: '已改为读写分离只读句柄用完即关',
        evidencePtrs: ['log:sess-old#seq=48'],
      });
      upsertCard(db, {
        cardId: 'bc:baking-bread',
        topic: '法棍烘焙烤箱温度',
        scope: '厨房烘焙经验记录',
        cardKind: 'status',
        status: 'active',
        currentText: '家用烤箱烘焙法棍需预热至 230 度并注入蒸汽',
        confirmCount: 1,
        conflictScore: 0,
      });
    } finally {
      db.close();
    }

    // 2. 推动 HMM 观察窗进入活跃态（多轮 PowerShell 话题观察）
    const sid = 'sess-cog-active';
    hmmTracker.observeTurn({
      sessionId: sid,
      text: '刚才在 Windows PowerShell 终端里执行构建脚本，命令拼接一直报语法错误',
      host: 'native',
    });
    hmmTracker.observeTurn({
      sessionId: sid,
      text: '继续排查 PowerShell 5.1 终端命令执行报错和 LASTEXITCODE 检查方式',
      host: 'native',
    });

    // 3. GET /api/cognitive/overview 一屏聚合校验
    const rOv = await reqJson(baseUrl, 'GET', `/api/cognitive/overview?sessionId=${sid}`, { token });
    assert.equal(rOv.status, 200);
    assert.equal(rOv.json.ok, true);
    assert.equal(rOv.json.hmm.sessionId, sid);
    assert.ok(COGNITIVE_STATES.includes(rOv.json.hmm.state));
    assert.notEqual(rOv.json.hmm.state, 'idle');
    // 概率分布严格归一化到 1.0
    const probSum = Object.values(rOv.json.hmm.distribution).reduce((acc, v) => acc + Number(v), 0);
    assert.ok(Math.abs(probSum - 1) < 0.002, `expected distribution sum ≈ 1, got ${probSum}`);
    assert.equal(rOv.json.dejavu.counts.active, 3);
    assert.equal(rOv.json.dejavu.recentCards.length, 3);
    assert.equal(rOv.json.fusion.enabled, true);

    // 4. POST /api/cognitive/query 无 token 返回 401
    const rUnauth = await reqJson(baseUrl, 'POST', '/api/cognitive/query', {
      body: { text: 'PowerShell 命令拼接报错怎么避坑', sessionId: sid },
    });
    assert.equal(rUnauth.status, 401);

    // 5. POST /api/cognitive/query 带 token 验证 HMM 状态上下文加权融合打分
    const rQueryActive = await reqJson(baseUrl, 'POST', '/api/cognitive/query', {
      token,
      body: { text: 'PowerShell 终端命令拼接报错怎么避坑', sessionId: sid, topK: 3 },
    });
    assert.equal(rQueryActive.status, 200);
    assert.equal(rQueryActive.json.ok, true);
    assert.ok(rQueryActive.json.matches.length >= 1);
    const topHit = rQueryActive.json.matches[0];
    assert.equal(topHit.cardId, 'bc:ps-pitfall');
    assert.ok(topHit.hmmContextBoost > 0, `expected positive hmmContextBoost, got ${topHit.hmmContextBoost}`);
    assert.equal(topHit.matchedState, rOv.json.hmm.state);
    assert.ok(topHit.finalScore > topHit.baseScore);
    assert.ok(topHit.matchedTerms.length > 0);
    assert.ok(rQueryActive.json.riskHints.length >= 1);
    assert.ok(rQueryActive.json.experienceHints.length >= 1);

    // 对照试验：idle 会话无 HMM 上下文共振，boost 应严格小于活跃会话
    const rQueryIdle = await reqJson(baseUrl, 'POST', '/api/cognitive/query', {
      token,
      body: { text: 'PowerShell 终端命令拼接报错怎么避坑', sessionId: 'sess-never-seen-idle', topK: 3 },
    });
    assert.equal(rQueryIdle.status, 200);
    const idleHit = rQueryIdle.json.matches.find((m) => m.cardId === 'bc:ps-pitfall');
    assert.ok(idleHit);
    assert.equal(idleHit.hmmContextBoost, 0);
    assert.equal(idleHit.matchedState, null);
    assert.ok(topHit.finalScore > idleHit.finalScore);

    // 6. POST /api/cognitive/feedback 记录采纳与忽略反馈，并核验 /api/p/dejavu/events 共享持久化
    const rAdopt = await reqJson(baseUrl, 'POST', '/api/cognitive/feedback', {
      token,
      body: {
        action: 'adopt',
        cardId: 'bc:ps-pitfall',
        sessionId: sid,
        matchedState: topHit.matchedState,
        note: '成功避免 PowerShell && 踩坑',
      },
    });
    assert.equal(rAdopt.status, 200);
    assert.equal(rAdopt.json.ok, true);
    assert.equal(rAdopt.json.action, 'adopt');
    assert.equal(rAdopt.json.persistedDejaVuEvent, true);
    assert.equal(rAdopt.json.card.confirmCount, 4); // 原 confirmCount=3，采纳后 +1

    const rDismiss = await reqJson(baseUrl, 'POST', '/api/cognitive/feedback', {
      token,
      body: {
        action: 'ignore',
        cardId: 'bc:baking-bread',
        sessionId: sid,
        note: '当前工程会话与烘焙无关',
      },
    });
    assert.equal(rDismiss.status, 200);
    assert.equal(rDismiss.json.action, 'dismiss');
    assert.equal(rDismiss.json.feedbackStats.adopted, 1);
    assert.equal(rDismiss.json.feedbackStats.dismissed, 1);

    // 向后兼容验证：旧 /api/p/dejavu/events 立即看到刚刚写入的两条反馈事件
    const rLegacyEvents = await reqJson(baseUrl, 'GET', '/api/p/dejavu/events?limit=10');
    assert.equal(rLegacyEvents.status, 200);
    assert.ok(rLegacyEvents.json.events.some((e) => e.action === 'feedback_adopt' && e.cardId === 'bc:ps-pitfall'));
    assert.ok(rLegacyEvents.json.events.some((e) => e.action === 'feedback_dismiss' && e.cardId === 'bc:baking-bread'));

    // 7. GET /api/cognitive/timeline 验证双引擎融合时间线
    const rTl = await reqJson(baseUrl, 'GET', `/api/cognitive/timeline?sessionId=${sid}&limit=30`);
    assert.equal(rTl.status, 200);
    assert.equal(rTl.json.ok, true);
    assert.ok(rTl.json.events.some((e) => e.source === 'cognitive' && e.eventType === 'fusion_recall_boosted'));
    assert.ok(rTl.json.events.some((e) => e.source === 'cognitive' && e.eventType === 'feedback_adopt'));
    assert.ok(rTl.json.events.some((e) => e.source === 'dejavu' && e.eventType === 'feedback_adopt'));
  } finally {
    cognitiveHub.dispose();
    await pluginHost.disposeAll();
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('4. 向量融合模式 (vector+hmm) + 非回环 403 + 只读模式 403 SOUL_READONLY 安全门禁', async () => {
  const tmpDir = makeTempDir('soul-v225-sec-');
  const dbPath = path.join(tmpDir, 'dejavu.db');
  const db = openSqlite(dbPath, { mode: 'readwrite' });
  try {
    ensureDejaVuSchema(db);
    upsertCard(db, {
      cardId: 'bc:vec-rust-opengl',
      topic: 'Rust OpenGL 纹理释放避坑',
      scope: '纯 Rust 原生窗口纹理句柄生命周期',
      cardKind: 'belief',
      status: 'active',
      currentText: '切换皮肤时务必先释放旧 GL 纹理句柄再绑定新纹理，避免显存泄漏风险',
      confirmCount: 3,
      vec: makeNormalizedVector(7),
    });
  } finally {
    db.close();
  }

  const engine = createDejaVuEngine({
    dbPath,
    embedder: async (texts) => texts.map(() => makeNormalizedVector(7)),
  });
  const hmmTracker = createEchoGraphHmmTracker();
  hmmTracker.observeTurn({
    sessionId: 'sess-vec',
    text: '正在排查 Rust OpenGL 纹理句柄切换导致的显存泄漏风险',
    host: 'native',
  });

  const cognitiveHub = createCognitiveHub({
    dataDir: tmpDir,
    hmmTracker,
    dejavu: { engine, worker: null, continuity: null, dbPath, metaPath: '' },
  });
  const teamHub = createTeamHub({ dataDir: tmpDir, autoInitNative: false });

  try {
    // 1. vector+hmm 融合模式验证
    const qRes = await cognitiveHub.query({
      text: 'Rust OpenGL 纹理显存泄漏',
      sessionId: 'sess-vec',
      topK: 3,
    });
    assert.equal(qRes.ok, true);
    assert.equal(qRes.scoringMode, 'vector+hmm');
    assert.equal(qRes.matches.length, 1);
    assert.ok(qRes.matches[0].baseScore > 0.9);
    assert.ok(qRes.matches[0].hmmContextBoost > 0);
    assert.ok(qRes.matches[0].matchedState);

    // 2. 非回环 IP 拒绝（403 LOOPBACK_ONLY）
    const nonLoopTeam = makeFakeReqRes({ method: 'GET', url: '/api/team/overview', remoteAddress: '192.168.1.88' });
    await handleTeamHttp(nonLoopTeam.req, nonLoopTeam.res, new URL('http://127.0.0.1/api/team/overview'), { teamHub });
    assert.equal(nonLoopTeam.res.getResult().statusCode, 403);
    assert.equal(nonLoopTeam.res.getResult().json.code, 'LOOPBACK_ONLY');

    const nonLoopCog = makeFakeReqRes({ method: 'GET', url: '/api/cognitive/overview', remoteAddress: '10.0.0.12' });
    await handleCognitiveHttp(nonLoopCog.req, nonLoopCog.res, new URL('http://127.0.0.1/api/cognitive/overview'), { cognitiveHub });
    assert.equal(nonLoopCog.res.getResult().statusCode, 403);
    assert.equal(nonLoopCog.res.getResult().json.code, 'LOOPBACK_ONLY');

    // 3. 只读模式（AGENT_SOUL_READONLY=1）端到端测试：GET 放行 200，写 POST 拒绝 403 SOUL_READONLY
    const prevRo = process.env.AGENT_SOUL_READONLY;
    process.env.AGENT_SOUL_READONLY = '1';
    const deps = makeMinimalServerDeps(tmpDir);
    const server = createServer({ ...deps, hmmTracker, teamHub, cognitiveHub });
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const port = server.address().port;
    const baseUrl = `http://127.0.0.1:${port}`;
    const token = readToken(tmpDir);
    try {
      const rGetTeam = await reqJson(baseUrl, 'GET', '/api/team/overview');
      assert.equal(rGetTeam.status, 200);

      const rGetCog = await reqJson(baseUrl, 'GET', '/api/cognitive/overview', { token });
      assert.equal(rGetCog.status, 200);

      const rPostSteer = await reqJson(baseUrl, 'POST', '/api/team/instances/swarm/sw_demo/steer', {
        token,
        body: { text: 'test' },
      });
      assert.equal(rPostSteer.status, 403);
      assert.equal(rPostSteer.json.code, 'SOUL_READONLY');

      const rPostKill = await reqJson(baseUrl, 'POST', '/api/team/instances/committee/cm_demo/kill', {
        token,
        body: { scope: 'committee' },
      });
      assert.equal(rPostKill.status, 403);
      assert.equal(rPostKill.json.code, 'SOUL_READONLY');

      const rPostFeedback = await reqJson(baseUrl, 'POST', '/api/cognitive/feedback', {
        token,
        body: { action: 'adopt', cardId: 'bc:vec-rust-opengl' },
      });
      assert.equal(rPostFeedback.status, 403);
      assert.equal(rPostFeedback.json.code, 'SOUL_READONLY');
    } finally {
      if (prevRo === undefined) delete process.env.AGENT_SOUL_READONLY;
      else process.env.AGENT_SOUL_READONLY = prevRo;
      await new Promise((resolve) => server.close(resolve));
    }
  } finally {
    await teamHub.dispose();
    cognitiveHub.dispose();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('5. QA 守门对抗性回归：H3 Committee 密封/未解密全端点 0 泄露 + M1 onAttention + M2 SSE 并发上限429与清理 + L1/L2/L3', async () => {
  const tmpDir = makeTempDir('soul-v225-qa-h3-');
  const bus = new EventBus();
  const deps = makeMinimalServerDeps(tmpDir, { bus });
  const firstClass = createFirstClassRepoPluginDescriptors({
    userPluginsDir: path.join(tmpDir, 'plugins'),
    ids: ['soul-swarm', 'agent-committee'],
  });
  const pluginHost = createPluginHost({
    dataDir: tmpDir,
    builtinPlugins: createBuiltinPluginDescriptors({ includeTelemetry: false, extraPlugins: firstClass }),
    tools: deps.tools,
    loop: deps.loop,
    bus,
    config: deps.config,
    services: { store: deps.store },
    log: () => {},
  });
  await pluginHost.startAll();

  const teamHub = createTeamHub({ dataDir: tmpDir, pluginHost, store: deps.store, bus });
  const cognitiveHub = createCognitiveHub({ dataDir: tmpDir, config: deps.config, pluginHost, bus });
  const server = createServer({ ...deps, pluginHost, teamHub, cognitiveHub });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const baseUrl = `http://127.0.0.1:${port}`;
  const token = readToken(tmpDir);

  const openSseReqs = [];
  try {
    const swarm = teamHub.getSwarm();
    const committee = teamHub.getCommittee();

    // ── H3：构造含多重金丝雀的未封轮 Committee（含 soul 宿主 tailFrames / board / attention / blind ballot） ──
    const cmRes = await committee.convene({
      topic: 'QA 密封红队审计测试',
      question: '验证未封轮与 DECIDED 之前零泄露',
      deliberationMode: 'blind_only',
      chair: { id: 'chair-qa', host: 'external' },
      members: [
        { id: 'secret-member-alice', host: 'external', role: 'architect' },
        { id: 'secret-member-bob', host: 'external', role: 'security' },
      ],
    });
    assert.equal(cmRes.ok, true);
    const committeeId = cmRes.committeeId;
    const linkedSwarmId = cmRes.swarmId;
    const tokAlice = cmRes.dispatched.find((d) => d.memberId === 'secret-member-alice')?.actorToken;
    const tokBob = cmRes.dispatched.find((d) => d.memberId === 'secret-member-bob')?.actorToken;
    assert.ok(tokAlice && tokBob);

    // 模拟给该委员会关联 swarm 写入一条含 actorToken 金丝雀的 soul 会话帧，验证 _buildWorkerLogs 严禁 tailFrames 泄露
    const swInst = swarm.getSwarm(linkedSwarmId);
    const fakeSoulSess = deps.store.create({ title: 'cm-soul-review-canary' });
    const fakeSoulSid = fakeSoulSess.id;
    deps.store.append(fakeSoulSid, FRAME.USER, { text: 'CANARY_TAILFRAME_ACTORTOKEN_887766 ' + tokAlice });
    await swInst.roster.add({
      name: 'rev-secret-member-alice-soul',
      role: 'review-member',
      tier: 2,
      host: 'soul',
      sessionId: fakeSoulSid,
      status: 'working',
      meta: { committeeId, memberId: 'secret-member-alice', phase: 'DELIBERATING', round: 1 },
    });

    // 写入含金丝雀的板报与告警，并由 Alice 提交未封轮盲审票面
    await swarm.post(linkedSwarmId, {
      agent: 'rev-secret-member-alice-r1',
      channel: 'general',
      text: 'CANARY_BOARD_SECRET_554433',
      autoWake: false,
    });
    swarm.raiseAttention(linkedSwarmId, {
      kind: 'review',
      agent: 'rev-secret-member-alice-r1',
      summary: 'CANARY_ATT_SECRET_221100',
    });
    const repA = await committee.submitReport({
      committeeId,
      memberId: 'secret-member-alice',
      actorToken: tokAlice,
      opinion: 'CANARY_BALLOT_999111',
      vote: 'reject',
      confidence: 'high',
    });
    assert.equal(repA.ok, true);

    const canaries = [
      'secret-member-alice',
      'secret-member-bob',
      'rev-secret-member',
      'CANARY_BALLOT_999111',
      'CANARY_TAILFRAME_ACTORTOKEN_887766',
      'CANARY_BOARD_SECRET_554433',
      'CANARY_ATT_SECRET_221100',
      tokAlice,
      tokBob,
    ];

    const assertZeroCanaryLeak = (label, rawText) => {
      for (const c of canaries) {
        assert.equal(rawText.includes(c), false, `[H3 泄露] ${label} 泄露了金丝雀: ${c}`);
      }
    };

    // 1) 未封轮 DELIBERATING 阶段：遍历所有 REST 端点，全部必须 0 泄露！
    const endpoints = [
      ['/api/team/overview', '/api/team/overview'],
      ['/api/team/instances', '/api/team/instances'],
      ['committee detail', `/api/team/instances/committee/${committeeId}`],
      ['linked swarm team detail', `/api/team/instances/swarm/${linkedSwarmId}`],
      ['legacy swarm list', '/api/p/soul-swarm/swarms'],
      ['legacy swarm detail', `/api/p/soul-swarm/swarms/${linkedSwarmId}`],
    ];
    for (const [label, ep] of endpoints) {
      const r = await reqJson(baseUrl, 'GET', ep);
      assert.equal(r.status, 200, `${label} 应返回 200`);
      assertZeroCanaryLeak(`DELIBERATING ${label}`, r.text);
    }

    // 2) 未封轮 DELIBERATING 阶段：委员会 SSE 与关联 Swarm SSE 首帧 + 触发增量后均 0 泄露！
    const readSseSample = async (streamPath, triggerFn) => {
      let collected = '';
      await new Promise((resolve, reject) => {
        const req = http.get(`${baseUrl}${streamPath}`, (res) => {
          assert.equal(res.statusCode, 200);
          res.setEncoding('utf8');
          res.on('data', (chunk) => { collected += chunk; });
          setTimeout(async () => {
            try { await triggerFn(); } catch {}
            setTimeout(() => {
              req.destroy();
              resolve();
            }, 120);
          }, 80);
        });
        req.on('error', () => resolve());
      });
      return collected;
    };

    const cmSseText = await readSseSample(`/api/team/instances/committee/${committeeId}/stream`, async () => {
      await swarm.post(linkedSwarmId, { agent: 'rev-secret-member-alice-r1', channel: 'general', text: 'CANARY_BOARD_SECRET_554433', autoWake: false });
      swarm.raiseAttention(linkedSwarmId, { kind: 'fyi', agent: 'rev-secret-member-bob-r1', summary: 'CANARY_ATT_SECRET_221100', dedupKey: 'qa-sse-att-1' });
    });
    assert.ok(cmSseText.includes('event: snapshot'), '委员会 SSE 应推送白名单 snapshot');
    assertZeroCanaryLeak('DELIBERATING committee stream', cmSseText);

    const swSseText = await readSseSample(`/api/team/instances/swarm/${linkedSwarmId}/stream`, async () => {
      await swarm.post(linkedSwarmId, { agent: 'rev-secret-member-bob-r1', channel: 'general', text: 'CANARY_BOARD_SECRET_554433', autoWake: false });
    });
    assert.ok(swSseText.includes('event: snapshot'));
    assertZeroCanaryLeak('DELIBERATING team/swarm linked stream', swSseText);

    const legacySwSseText = await readSseSample(`/api/p/soul-swarm/swarms/${linkedSwarmId}/stream`, async () => {
      await swarm.post(linkedSwarmId, { agent: 'rev-secret-member-bob-r1', channel: 'general', text: 'CANARY_BOARD_SECRET_554433', autoWake: false });
    });
    assert.ok(legacySwSseText.includes('event: snapshot'));
    assertZeroCanaryLeak('DELIBERATING /api/p/soul-swarm linked stream', legacySwSseText);

    // 3) 封轮后但 DECIDED 前（TALLYING / AWAITING_USER，identityRevealed=false）：依然 0 泄露真实 memberId / actorToken！
    const repB = await committee.submitReport({
      committeeId,
      memberId: 'secret-member-bob',
      actorToken: tokBob,
      opinion: 'approve-opinion-bob',
      vote: 'approve',
      confidence: 'high',
    });
    assert.equal(repB.ok, true);
    const rPostSealCm = await reqJson(baseUrl, 'GET', `/api/team/instances/committee/${committeeId}`);
    assert.equal(rPostSealCm.status, 200);
    assert.equal(rPostSealCm.json.identityRevealed, false);
    for (const idCanary of ['secret-member-alice', 'secret-member-bob', 'rev-secret-member', tokAlice, tokBob]) {
      assert.equal(rPostSealCm.text.includes(idCanary), false, 'DECIDED 前不得泄露真实身份/token: ' + idCanary);
    }

    // ── M1：独立非受限 Swarm 上验证 onAttention 正确转发顶层 attention 对象（不再为 undefined） ──
    const plainSw = await swarm.createSwarm({ title: '独立 M1 告警测试队', owner: 'lead' });
    assert.equal(plainSw.ok, true);
    const plainSwId = plainSw.swarmId;
    const attEvents = [];
    const attDone = new Promise((resolve) => {
      const req = http.get(`${baseUrl}/api/team/instances/swarm/${plainSwId}/stream`, (res) => {
        let buf = '';
        res.setEncoding('utf8');
        res.on('data', (chunk) => {
          buf += chunk;
          const frames = buf.split('\n\n');
          buf = frames.pop() || '';
          for (const frame of frames) {
            const evMatch = frame.match(/^event:\s*(.+)$/m);
            const dataMatch = frame.match(/^data:\s*(.+)$/m);
            if (evMatch && dataMatch && evMatch[1].trim() === 'attention') {
              attEvents.push(JSON.parse(dataMatch[1]));
              req.destroy();
              resolve();
            }
          }
        });
        res.on('error', () => resolve());
      });
      req.on('error', () => resolve());
      setTimeout(() => {
        swarm.raiseAttention(plainSwId, {
          kind: 'decision',
          agent: 'worker-1',
          summary: 'M1_ATTENTION_PAYLOAD_OK',
        });
      }, 80);
    });
    await Promise.race([
      attDone,
      new Promise((_, rej) => setTimeout(() => rej(new Error('M1 attention SSE timeout')), 3000)),
    ]);
    assert.equal(attEvents.length, 1);
    assert.ok(attEvents[0].attention && attEvents[0].attention.id, 'M1: attention 对象必须非空');
    assert.equal(attEvents[0].attention.summary, 'M1_ATTENTION_PAYLOAD_OK');

    // ── M2：单 IP 并发 SSE 上限 429 + disposeTeamSse 彻底归零 ──
    for (let i = 0; i < 8; i++) {
      await new Promise((resolve, reject) => {
        const req = http.get(`${baseUrl}/api/team/instances/swarm/${plainSwId}/stream`, (res) => {
          assert.equal(res.statusCode, 200);
          res.resume();
          openSseReqs.push(req);
          resolve();
        });
        req.on('error', reject);
      });
    }
    const r429 = await reqJson(baseUrl, 'GET', `/api/team/instances/swarm/${plainSwId}/stream`);
    assert.equal(r429.status, 429, '超过单 IP SSE 并发上限必须返回 429');
    assert.equal(r429.json.code, 'TOO_MANY_CONNECTIONS_PER_IP');

    disposeTeamSse();
    for (const r of openSseReqs.splice(0)) { try { r.destroy(); } catch {} }
    assert.equal(getTeamSseStats().active, 0, 'disposeTeamSse 后活跃 SSE 连接计数必须归零');

    // ── L1：cognitive-http POST /api/cognitive/query 内部只读守卫 ──
    const roCog = makeFakeReqRes({
      method: 'POST',
      url: '/api/cognitive/query',
      remoteAddress: '127.0.0.1',
      body: { text: 'test readonly query' },
    });
    await handleCognitiveHttp(roCog.req, roCog.res, new URL('http://127.0.0.1/api/cognitive/query'), {
      cognitiveHub,
      auth: { ok: () => true },
      readonly: true,
    });
    assert.equal(roCog.res.getResult().statusCode, 403);
    assert.equal(roCog.res.getResult().json.code, 'SOUL_READONLY');

    // ── L2：team-http 畸形 URI 编码返回 400 BAD_URI_ENCODING（非 500） ──
    const rBadEnc = await reqJson(baseUrl, 'GET', '/api/team/instances/swarm/%E0%A4%A');
    assert.equal(rBadEnc.status, 400);
    assert.equal(rBadEnc.json.code, 'BAD_URI_ENCODING');

    // ── L3：plugins/dejavu/lib/http.mjs 兼容 ::ffff:7f00:1 回环地址 ──
    assert.equal(isDejaVuLoopbackReq({ socket: { remoteAddress: '::ffff:7f00:1' } }), true);
    assert.equal(isDejaVuLoopbackReq({ socket: { remoteAddress: '192.168.1.9' } }), false);
    void token;
  } finally {
    disposeTeamSse();
    for (const r of openSseReqs) { try { r.destroy(); } catch {} }
    await teamHub.dispose();
    cognitiveHub.dispose();
    await pluginHost.disposeAll();
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('6. v2.2.1：默认仅拉起 v4 原生 soul 分身 + 拦截 antigravity/dsh + 回合完成自动汇报切 waiting + 旧插件版本退让 + getSwarmDetail 兜底', async () => {
  const tmpDir = makeTempDir('soul-v221-team-');
  const userPluginsDir = path.join(tmpDir, 'plugins');
  const bus = new EventBus();

  // 1) 构造一个过期的 data/plugins/soul-swarm 0.4.1 副本，确认 newer 内置 0.5.1 自动胜出而不被旧版遮蔽
  const staleDir = path.join(userPluginsDir, 'soul-swarm');
  fs.mkdirSync(staleDir, { recursive: true });
  fs.writeFileSync(path.join(staleDir, 'plugin.json'), JSON.stringify({
    id: 'soul-swarm',
    name: 'Stale Swarm',
    version: '0.4.1',
    main: 'index.mjs',
  }));
  fs.writeFileSync(path.join(staleDir, 'index.mjs'), 'export async function activate() {}\n');

  const firstClass = createFirstClassRepoPluginDescriptors({ userPluginsDir });
  assert.ok(firstClass.some((d) => d.id === 'soul-swarm'), '旧版 0.4.1 用户副本不得遮蔽新版内置 soul-swarm');

  // 2) 构造带 mock harnessRuntime 的 SwarmManager（真实默认适配器路径，不传自定义 adapters）
  const { SwarmManager } = await import('../plugins/soul-swarm/lib/swarm-manager.mjs');
  const store = new SessionStore(path.join(tmpDir, 'sessions'));
  const activeSet = new Set();
  const runCalls = [];
  const mockHarnessRuntime = {
    async runTurn(sid, prompt, opts) {
      runCalls.push({ sid, prompt, opts });
      activeSet.add(sid);
      await new Promise((r) => setTimeout(r, 25));
      activeSet.delete(sid);
      return { ok: true, aborted: false, sessionId: sid, text: '原生 v4 分身自检已完成，未发现异常。', steps: 2, durationMs: 25 };
    },
    steer() { return { ok: true }; },
    abort() { return { ok: true, aborted: true }; },
    view() { return { activeTurns: [...activeSet].map((sessionId) => ({ sessionId })) }; },
  };

  const sw = new SwarmManager({
    dataDir: path.join(tmpDir, 'swarm-data'),
    harnessRuntime: mockHarnessRuntime,
    store,
    monitorIntervalMs: 0,
  });
  await sw.init();

  try {
    const caps = sw.adapterCapabilities();
    assert.equal(caps.soul.spawnAllowed, true);
    assert.equal(caps.soul.default, true);
    assert.equal(caps.antigravity.spawnAllowed, false);
    assert.equal(caps.dsh.spawnAllowed, false);

    const created = await sw.createSwarm({ title: 'v2.2.1 原生自检团队', owner: 'coordinator' });
    assert.equal(created.ok, true);
    const swarmId = created.swarmId;

    // 显式尝试拉起 antigravity 与 dsh 必须被硬拦截返回 HOST_SPAWN_DISABLED
    const agyRes = await sw.addMember(swarmId, { name: 'agy-worker', host: 'antigravity', brief: 'blocked test' });
    assert.equal(agyRes.ok, false);
    assert.equal(agyRes.code, 'HOST_SPAWN_DISABLED');

    const dshRes = await sw.addMember(swarmId, { name: 'dsh-worker', host: 'dsh', brief: 'blocked test' });
    assert.equal(dshRes.ok, false);
    assert.equal(dshRes.code, 'HOST_SPAWN_DISABLED');

    // 省略 host 时默认使用 soul 原生 v4 分身
    const addRes = await sw.addMember(swarmId, { name: 'scout', role: 'researcher', brief: '请执行本地自检' });
    assert.equal(addRes.ok, true);
    assert.equal(addRes.member.host, 'soul');
    assert.equal(addRes.member.status, 'working');

    // 等待原生 runTurn 结束，校验自动汇报发帖 + 状态切回 waiting（轮询等待防高并发 CPU 抖动）
    const waitDeadline = Date.now() + 2000;
    let detail = sw.getSwarmDetail(swarmId);
    let scout = detail.ok ? detail.workers.find((w) => w.name === 'scout') : null;
    while ((!scout || scout.status !== 'waiting') && Date.now() < waitDeadline) {
      await new Promise((r) => setTimeout(r, 25));
      detail = sw.getSwarmDetail(swarmId);
      scout = detail.ok ? detail.workers.find((w) => w.name === 'scout') : null;
    }
    assert.equal(detail.ok, true);
    assert.ok(scout, 'scout 必须出现在 workers 列表中');
    assert.equal(scout.status, 'waiting', '原生回合完成后应自动切回 waiting');
    assert.ok(
      detail.board.some((e) => e.agent === 'scout' && e.kind === 'report' && e.text.includes('原生 v4 分身自检已完成')),
      '原生分身回复应自动写入公共板 report',
    );
    assert.equal(detail.attentions.length, 0, '正常完成不应产生误报 attention');

    // 3) team-hub 面对无 getSwarmDetail 的旧版 swarm 实现仍安全降级不抛 TypeError
    const legacySwarm = {
      listSwarms: () => [{ id: 'sw_legacy', title: 'Legacy Swarm', status: 'active', createdAt: new Date().toISOString(), membersCount: 1, workingCount: 0, queuedCount: 0 }],
      getStatus: (id) => ({
        ok: id === 'sw_legacy',
        swarm: { id: 'sw_legacy', title: 'Legacy Swarm', status: 'active', createdAt: new Date().toISOString() },
        roster: [{ name: 'w1', role: 'worker', host: 'soul', status: 'waiting', killed: false }],
        recentBoard: [{ seq: 1, agent: 'w1', channel: 'general', kind: 'report', text: 'legacy ok' }],
        attentions: [],
        channels: ['general'],
      }),
    };
    const fakePluginHost = {
      getService: (name) => (name === 'swarm' ? legacySwarm : null),
    };
    const fallbackHub = createTeamHub({ dataDir: tmpDir, pluginHost: fakePluginHost, store, bus });
    const legacyDetail = await fallbackHub.getInstanceDetail('swarm', 'sw_legacy');
    assert.equal(legacyDetail.ok, true, '缺失 getSwarmDetail 时 team-hub 必须安全回退而非抛异常');
    assert.equal(legacyDetail.workers.length, 1);
    assert.equal(legacyDetail.board.length, 1);
    await fallbackHub.dispose();
  } finally {
    await sw.dispose();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
