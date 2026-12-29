import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import {
  SIX_SLOT_ORDER,
  SUMMARY_FRAME_TYPE,
  foldOldToolResultFrames,
  assembleSixSlotMessages,
  compactNativeSession,
  prepareHarnessContext,
} from '../src/agent/context-manager.mjs';
import {
  classifyHuanqiTargetSession,
  createAmphibiousHuanqiIntervener,
} from '../src/organs/huanqi-native-compact.mjs';
import {
  probeQqGateway,
  connectQqOneClick,
  readOneBotConfigFile,
} from '../src/aurabot/qq-connect.mjs';
import {
  createNativeWorkspaceRegistry,
  createNativeSessionController,
} from '../src/aurabot/adapter/native-runtime.mjs';
import { createServer } from '../src/web/server.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { needsAuth } from '../src/web/auth.mjs';
import { classifyHttp } from '../src/security/write-manifest.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { MIGRATIONS, isAcceptedMigrationChecksum } from '../src/db/schema.mjs';
import { CODES } from '../src/db/errors.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

async function startMockHttpServer(handler) {
  const srv = http.createServer(handler);
  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const port = srv.address().port;
  return {
    server: srv,
    port,
    url: `http://127.0.0.1:${port}`,
    async close() {
      srv.closeAllConnections?.();
      await new Promise((resolve) => srv.close(resolve));
    },
  };
}

async function startMockTcpPort() {
  const srv = net.createServer((sock) => {
    sock.on('error', () => {});
  });
  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const port = srv.address().port;
  return {
    server: srv,
    port,
    wsUrl: `ws://127.0.0.1:${port}/`,
    async close() {
      await new Promise((resolve) => srv.close(resolve));
    },
  };
}

async function getClosedPort() {
  const srv = net.createServer();
  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const port = srv.address().port;
  await new Promise((resolve) => srv.close(resolve));
  return port;
}

function httpJsonReq(port, method, reqPath, body = null, token = '') {
  return new Promise((resolve, reject) => {
    const payload = body == null ? null : Buffer.from(JSON.stringify(body), 'utf8');
    const headers = {};
    if (token) headers['X-Soul-Token'] = token;
    if (payload) {
      headers['Content-Type'] = 'application/json';
      headers['Content-Length'] = payload.length;
    }
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method,
      headers,
      timeout: 10000,
    }, (res) => {
      let raw = '';
      res.setEncoding('utf8');
      res.on('data', (c) => { raw += c; });
      res.on('end', () => {
        let json = null;
        try { json = JSON.parse(raw); } catch {}
        resolve({ status: res.statusCode, raw, json });
      });
    });
    req.on('error', reject);
    req.on('timeout', () => { try { req.destroy(); } catch {} reject(new Error('HTTP timeout')); });
    if (payload) req.write(payload);
    req.end();
  });
}

test('1. OneBot 四态探诊（ready / auth_failed / not_logged_in / gateway_offline）与零明文 token 泄露', async () => {
  const tmpDir = makeTmpDir('as-v16-qq-probe-');
  const mockToken = 'mock-onebot-test-token-value';
  let mode = 'ready';

  const httpMock = await startMockHttpServer((req, res) => {
    const auth = String(req.headers.authorization || '');
    if (mode === 'auth_failed' || (mode === 'ready' && auth !== `Bearer ${mockToken}`)) {
      res.writeHead(401, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ status: 'failed', retcode: 1403, message: 'unauthorized token' }));
      return;
    }
    if (mode === 'not_logged_in') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ status: 'ok', retcode: 0, data: { user_id: 0, nickname: '' } }));
      return;
    }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ status: 'ok', retcode: 0, data: { user_id: 10001, nickname: 'TestBot' } }));
  });
  const wsMock = await startMockTcpPort();
  const closedPort = await getClosedPort();

  try {
    // 写入临时 OneBot 配置文件（位于 os.tmpdir()），验证自动提取端口与 token 且绝不回显明文
    const obCfgFile = path.join(tmpDir, 'onebot-mock.json');
    fs.writeFileSync(obCfgFile, JSON.stringify({
      networks: {
        httpServers: [{ enable: true, host: '0.0.0.0', port: httpMock.port, accessToken: mockToken }],
        wsServers: [{ enable: true, host: '127.0.0.1', port: wsMock.port, path: '/', accessToken: mockToken }],
      },
    }), 'utf8');

    const cfgSummary = readOneBotConfigFile(obCfgFile);
    assert.equal(cfgSummary.httpUrl, httpMock.url);
    assert.equal(cfgSummary.wsUrl, wsMock.wsUrl);
    assert.equal(cfgSummary.hasToken, true);
    assert.equal(JSON.stringify(cfgSummary).includes(mockToken), false, 'readOneBotConfigFile 不得回显明文 token');

    // 态 1: ready（通过 SNOW_CFG 环境变量加载，无需手传 URL 与 token）
    mode = 'ready';
    const rReady = await probeQqGateway({ env: { SNOW_CFG: obCfgFile } });
    assert.equal(rReady.ok, true);
    assert.equal(rReady.status, 'ready');
    assert.equal(rReady.http.reachable, true);
    assert.equal(rReady.ws.reachable, true);
    assert.equal(rReady.login.loggedIn, true);
    assert.equal(rReady.login.userId, '10001');
    assert.equal(rReady.login.nickname, 'TestBot');
    assert.equal(rReady.hasToken, true);
    assert.equal(JSON.stringify(rReady).includes(mockToken), false, 'probeQqGateway 响应绝不能泄露明文 token');

    // 态 2: auth_failed (HTTP 401)
    mode = 'auth_failed';
    const rAuth = await probeQqGateway({ httpUrl: httpMock.url, wsUrl: wsMock.wsUrl, token: 'mock-wrong-token-value' });
    assert.equal(rAuth.ok, false);
    assert.equal(rAuth.status, 'auth_failed');
    assert.equal(rAuth.nextAction, 'check_token');
    assert.match(rAuth.hint, /Token/i);

    // 态 3: not_logged_in
    mode = 'not_logged_in';
    const rNotLogin = await probeQqGateway({ httpUrl: httpMock.url, wsUrl: wsMock.wsUrl, token: mockToken });
    assert.equal(rNotLogin.ok, false);
    assert.equal(rNotLogin.status, 'not_logged_in');
    assert.equal(rNotLogin.nextAction, 'scan_qq_login');
    assert.match(rNotLogin.hint, /扫码登录/);

    // 态 4: gateway_offline (ECONNREFUSED)
    const rOffline = await probeQqGateway({
      httpUrl: `http://127.0.0.1:${closedPort}`,
      wsUrl: `ws://127.0.0.1:${closedPort}/`,
      timeoutMs: 1000,
    });
    assert.equal(rOffline.ok, false);
    assert.equal(rOffline.status, 'gateway_offline');
    assert.equal(rOffline.nextAction, 'start_gateway');
    assert.match(rOffline.hint, /启动/);
  } finally {
    await httpMock.close();
    await wsMock.close();
    rmDir(tmpDir);
  }
});

test('2. QQ 一键打通连接：原子更新 config.json + 热重连 + 只读模式硬拒 (SOUL_READONLY)', async () => {
  const tmpDir = makeTmpDir('as-v16-qq-connect-');
  const mockToken = 'mock-connect-secret-token';
  const httpMock = await startMockHttpServer((req, res) => {
    if (String(req.headers.authorization || '') !== `Bearer ${mockToken}`) {
      res.writeHead(401, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ status: 'failed', retcode: 1403 }));
      return;
    }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ status: 'ok', retcode: 0, data: { user_id: 10002, nickname: 'ConnectBot' } }));
  });
  const wsMock = await startMockTcpPort();

  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  try {
    const cfgPath = path.join(tmpDir, 'config.json');
    const initDisk = {
      host: '127.0.0.1',
      port: 7310,
      llm: { model: 'deepseek-chat' },
      events: { ingress: { mode: 'off' }, egress: { mode: 'off' } },
      aurabot: { enabled: false, runtime: 'bridge' },
    };
    fs.writeFileSync(cfgPath, JSON.stringify(initDisk, null, 2), 'utf8');
    const beforeContent = fs.readFileSync(cfgPath, 'utf8');

    // A) 只读模式硬拒：返回 403 SOUL_READONLY，0 字节写盘
    process.env.AGENT_SOUL_READONLY = '1';
    const roRes = await connectQqOneClick({
      config: structuredClone(initDisk),
      configPath: cfgPath,
      options: { httpUrl: httpMock.url, wsUrl: wsMock.wsUrl, token: mockToken },
    });
    assert.equal(roRes.ok, false);
    assert.equal(roRes.httpStatus, 403);
    assert.equal(roRes.code, 'SOUL_READONLY');
    assert.equal(roRes.status, 'rejected');
    assert.equal(fs.readFileSync(cfgPath, 'utf8'), beforeContent, '只读模式不得改写 config.json');

    // B) 正常模式一键打通：写盘 + 内存 env 注入 + 热刷新 outbox + 重置 ingress 重连
    delete process.env.AGENT_SOUL_READONLY;
    const memEnv = {};
    const memCfg = structuredClone(initDisk);
    let outboxReloaded = null;
    let ingressReloaded = null;

    const connRes = await connectQqOneClick({
      config: memCfg,
      configPath: cfgPath,
      env: memEnv,
      onReloadOutbox: (info) => { outboxReloaded = info; },
      onReloadIngress: (info) => { ingressReloaded = info; },
      options: {
        httpUrl: httpMock.url,
        wsUrl: wsMock.wsUrl,
        token: mockToken,
        tokenEnv: 'TEST_ONEBOT_TOKEN_ENV',
      },
    });

    assert.equal(connRes.ok, true);
    assert.equal(connRes.connected, true);
    assert.equal(connRes.status, 'ready');
    assert.ok(Array.isArray(connRes.steps) && connRes.steps.length >= 5);
    assert.equal(memEnv.TEST_ONEBOT_TOKEN_ENV, mockToken, 'Token 应注入目标进程环境变量');
    assert.equal(JSON.stringify(connRes).includes(mockToken), false, '响应不得回显明文 token');

    // 验证磁盘 config.json 已原子写入、保留其他字段且不含明文 token
    const rawDisk = fs.readFileSync(cfgPath, 'utf8');
    assert.equal(rawDisk.includes(mockToken), false, 'config.json 绝不得写入明文 token');
    const saved = JSON.parse(rawDisk);
    assert.equal(saved.llm.model, 'deepseek-chat', '原有配置字段不得丢失');
    assert.equal(saved.events.ingress.mode, 'direct-ws');
    assert.equal(saved.events.ingress.onebot.wsUrl, wsMock.wsUrl);
    assert.equal(saved.events.ingress.onebot.tokenEnv, 'TEST_ONEBOT_TOKEN_ENV');
    assert.equal(saved.events.ingress.onebot.selfId, '10002');
    assert.equal(saved.events.egress.mode, 'onebot-http');
    assert.equal(saved.events.egress.onebot.httpUrl, httpMock.url);
    assert.equal(saved.events.egress.onebot.tokenEnv, 'TEST_ONEBOT_TOKEN_ENV');
    assert.equal(saved.aurabot.enabled, true);
    assert.equal(saved.aurabot.runtime, 'rust');
    assert.equal(saved.aurabot.engine, 'rust');

    assert.equal(outboxReloaded.httpUrl, httpMock.url);
    assert.equal(ingressReloaded.wsUrl, wsMock.wsUrl);
    assert.equal(ingressReloaded.selfId, '10002');
  } finally {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    await httpMock.close();
    await wsMock.close();
    rmDir(tmpDir);
  }
});

test('3. 星枢六槽位：严格升序顺序、前缀逐字节稳定、素材并入最后 user 且无连续双 user、预算裁剪优先级', () => {
  assert.deepEqual(SIX_SLOT_ORDER, ['persona', 'manual', 'index', 'history', 'material', 'input']);

  const persona = '【SLOT1_PERSONA】我是长期存在体。';
  const manual = '【SLOT2_MANUAL】可用工具：read_file、write_file。';
  const index = '【SLOT3_INDEX】work.core｜上下文六槽位｜推进中';

  // 第 1 轮拼装
  const r1 = assembleSixSlotMessages({
    persona,
    manual,
    index,
    historyMessages: [
      { role: 'user', content: '上一轮问题' },
      { role: 'assistant', content: '上一轮答复' },
    ],
    material: '本轮命中片段 M1',
    input: '本轮原话 Q1',
    maxTokens: 20000,
  });

  // 验证 ① → ② → ③ 顺序固定在 system 消息里
  const sys1 = r1.messages[0].content;
  assert.ok(sys1.indexOf('SLOT1_PERSONA') < sys1.indexOf('SLOT2_MANUAL'));
  assert.ok(sys1.indexOf('SLOT2_MANUAL') < sys1.indexOf('SLOT3_INDEX'));
  assert.equal(sys1.includes('本轮命中片段 M1'), false, 'Slot ⑤ material 不得进入 system 破坏前缀缓存');

  // 验证 Slot ⑤ 并入最后一条 user（紧贴 Slot ⑥），且无连续两条 user
  const last1 = r1.messages[r1.messages.length - 1];
  assert.equal(last1.role, 'user');
  assert.ok(last1.content.includes('本轮命中片段 M1'));
  assert.ok(last1.content.includes('本轮原话 Q1'));
  assert.ok(last1.content.indexOf('本轮命中片段 M1') < last1.content.indexOf('本轮原话 Q1'));
  for (let i = 1; i < r1.messages.length; i++) {
    assert.notEqual(
      r1.messages[i].role === 'user' && r1.messages[i - 1].role === 'user',
      true,
      '绝不能产生连续两条 user 消息'
    );
  }

  // 第 2 轮只追加历史、更换本轮素材与原话：验证 system 与旧历史前缀逐字节完全一致！
  const r2 = assembleSixSlotMessages({
    persona,
    manual,
    index,
    historyMessages: [
      { role: 'user', content: '上一轮问题' },
      { role: 'assistant', content: '上一轮答复' },
      { role: 'user', content: '本轮原话 Q1' },
      { role: 'assistant', content: '答复 A1' },
    ],
    material: '第二轮新素材 M2',
    input: '第二轮原话 Q2',
    maxTokens: 20000,
  });

  assert.equal(r2.messages[0].content, r1.messages[0].content, 'Slot ①②③ system 前缀必须逐字节不变');
  assert.equal(r2.systemPrefixHash, r1.systemPrefixHash);
  assert.deepEqual(r2.messages.slice(0, 3), r1.messages.slice(0, 3), '上一轮稳定前缀必须逐字节是下一轮前缀');

  // 验证星枢 §7 预算裁剪顺序：先砍 priority 大的素材，再砍最老历史，永不动 ①②③⑥
  const bigMatLowPri = '低优先素材_'.repeat(300);
  const bigMatHighPri = '高优先素材_'.repeat(300);
  const oldHist = '很老的历史_'.repeat(300);
  const rTight = assembleSixSlotMessages({
    persona,
    manual,
    index,
    historyMessages: [
      { role: 'user', content: oldHist },
      { role: 'assistant', content: '老回答' },
      { role: 'user', content: '近历史提问' },
      { role: 'assistant', content: '近历史回答' },
    ],
    materialItems: [
      { id: 'important', priority: 1, text: bigMatHighPri },
      { id: 'dispensable', priority: 99, text: bigMatLowPri },
    ],
    input: '绝不能被剪裁的本轮原话',
    maxTokens: 260,
    minHistoryTurns: 1,
  });

  assert.equal(rTight.droppedMaterials[0], 'dispensable', '应优先裁剪 priority 大的素材');
  assert.ok(rTight.messages[0].content.includes('SLOT1_PERSONA'), 'Slot ① persona 永不剪裁');
  assert.ok(rTight.messages[0].content.includes('SLOT2_MANUAL'), 'Slot ② manual 永不剪裁');
  assert.ok(rTight.messages[0].content.includes('SLOT3_INDEX'), 'Slot ③ index 永不剪裁');
  assert.ok(rTight.messages[rTight.messages.length - 1].content.includes('绝不能被剪裁的本轮原话'), 'Slot ⑥ input 永不剪裁');
});

test('4. 历史大段 TOOL_RESULT 门牌折卷（保留前600+门牌+后300，热尾与磁盘原文100%保留）', () => {
  const dir = makeTmpDir('as-v16-fold-tool-');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_fold_tool' }).id;

    const oldLargeOutput = 'HEAD_OLD_' + 'A'.repeat(4200) + '_TAIL_OLD';
    const tailLargeOutput = 'HEAD_TAIL_' + 'B'.repeat(4200) + '_END_TAIL';

    store.append(sid, FRAME.USER, { text: '开始读取大日志' });
    store.append(sid, FRAME.TOOL_CALL, { callId: 'c_old', name: 'read_file', args: { path: 'a.log' } });
    const oldResFrame = store.append(sid, FRAME.TOOL_RESULT, { callId: 'c_old', name: 'read_file', content: oldLargeOutput });
    // 填充 7 帧把 oldResFrame 推离热尾（keepRawTail=6）
    for (let i = 1; i <= 3; i++) {
      store.append(sid, FRAME.USER, { text: '推进步骤 ' + i });
      store.append(sid, FRAME.ASSISTANT, { text: '已完成步骤 ' + i });
    }
    store.append(sid, FRAME.TOOL_CALL, { callId: 'c_new', name: 'read_file', args: { path: 'b.log' } });
    store.append(sid, FRAME.TOOL_RESULT, { callId: 'c_new', name: 'read_file', content: tailLargeOutput });

    const rawFrames = store.recent(sid, 100);
    const folded = foldOldToolResultFrames(rawFrames, {
      sessionId: sid,
      keepRawTail: 6,
      foldToolChars: 2400,
    });

    assert.equal(folded.foldedCount, 1);
    const expectedPtr = `v4log:${sid}#seq=${oldResFrame.seq}`;
    assert.deepEqual(folded.foldedPtrs, [expectedPtr]);

    const projectedOld = folded.frames.find((f) => f.type === FRAME.TOOL_RESULT && f.callId === 'c_old');
    const projectedNew = folded.frames.find((f) => f.type === FRAME.TOOL_RESULT && f.callId === 'c_new');
    assert.ok(projectedOld.content.startsWith('HEAD_OLD_'));
    assert.ok(projectedOld.content.endsWith('_TAIL_OLD'));
    assert.ok(projectedOld.content.includes(expectedPtr), '折卷输出必须带门牌 v4log:<sid>#seq=<seq>');
    assert.ok(projectedOld.content.length < 1500, '旧大工具输出应被显著折卷');
    assert.equal(projectedNew.content, tailLargeOutput, '热尾 6 帧内的工具输出必须保持原文不折卷');

    // 验证磁盘原始帧 100% 完整未篡改
    const diskFrames = store.load(sid).frames;
    const diskOld = diskFrames.find((f) => f.seq === oldResFrame.seq);
    assert.equal(diskOld.content, oldLargeOutput, '磁盘原帧必须 100% 完整保留');
  } finally {
    rmDir(dir);
  }
});

test('5. 水位超限自动整段检查点压缩（context_compacted 事件 + 检查点续接 + 原帧无损）', async () => {
  const dir = makeTmpDir('as-v16-auto-compact-');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_watermark_compact' }).id;
    // 预先制造 20 帧较长对话历史，使水位线远超 0.72
    for (let i = 1; i <= 10; i++) {
      store.append(sid, FRAME.USER, { text: `历史任务轮次 #${i}：` + '详细上下文材料说明。'.repeat(45) });
      store.append(sid, FRAME.ASSISTANT, { text: `历史回复 #${i}：` + '分析结论与执行记录。'.repeat(45) });
    }
    store.append(sid, FRAME.USER, { text: '请基于最新进展给出下一步计划' });

    const beforeDiskCount = store.load(sid).frames.length;
    const seenMessages = [];
    const mockLlm = {
      async chatRetry(messages) {
        seenMessages.push(messages);
        return { text: '已在干净检查点上完成下一步规划', reasoning: '', toolCalls: [] };
      },
    };

    const cfg = structuredClone(DEFAULTS);
    cfg.huanqi = { processGuard: false };
    cfg.context = {
      ...cfg.context,
      maxTokens: 3500,
      keepTailFrames: 6,
      compactWatermarkRatio: 0.72,
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools: new ToolRegistry(), config: cfg });
    const events = [];
    const res = await loop.turn(sid, (ev) => events.push(ev));

    assert.equal(res.error, undefined);
    assert.equal(res.text, '已在干净检查点上完成下一步规划');

    const compactEv = events.find((e) => e.kind === 'context_compacted');
    assert.ok(compactEv, '超水位线时必须触发 context_compacted 事件');
    assert.equal(compactEv.reason, 'watermark');
    assert.ok(compactEv.savedTokens > 0);
    assert.ok(Number.isInteger(compactEv.summarySeq));

    // 验证磁盘只追加了 summary 帧 + huanqi-native-compact 审计帧，原始历史帧 100% 留存
    const afterDisk = store.load(sid).frames;
    assert.ok(afterDisk.length > beforeDiskCount);
    const summaryFrame = afterDisk.find((f) => f.type === SUMMARY_FRAME_TYPE && f.seq === compactEv.summarySeq);
    assert.ok(summaryFrame, '应追加写入 summary 检查点帧');
    assert.ok(summaryFrame.text.includes(`v4log:${sid}#seq=`));
    assert.ok(afterDisk.some((f) => f.type === FRAME.EVENT && f.kind === 'huanqi-native-compact'));
    // 原始第 1 帧仍在磁盘中
    assert.ok(afterDisk.some((f) => f.seq === 1 && f.text.includes('历史任务轮次 #1')));

    // 验证发给模型的消息已从检查点装配，不再包含已被压掉的第 1 轮原始长文
    const sentStr = JSON.stringify(seenMessages[0]);
    assert.ok(sentStr.includes('内嵌 Harness 检查点摘要'), '模型应收到检查点摘要');
    assert.equal(sentStr.includes('历史任务轮次 #1：详细上下文材料说明。详细上下文材料说明。'), false, '已压旧帧原文不应再重复喂入模型');
  } finally {
    rmDir(dir);
  }
});

test('6. 换气双栖自愈：跨轮退化 intervene & 流式 HuanqiBreak 触发内嵌自愈 + DSH 宿主分流', async () => {
  const dir = makeTmpDir('as-v16-huanqi-amphibious-');
  try {
    const store = new SessionStore(dir);

    // A) 跨轮退化 declHit.level === 'intervene' 触发内嵌 Harness 原地自愈压缩
    const sidDecl = store.create(dir, null, { id: 's_huanqi_decl' }).id;
    for (let i = 1; i <= 6; i++) {
      store.append(sidDecl, FRAME.USER, { text: `背景对话 ${i}：` + '说明内容。'.repeat(20) });
      store.append(sidDecl, FRAME.ASSISTANT, { text: `背景回复 ${i}：` + '回复内容。'.repeat(20) });
    }
    store.append(sidDecl, FRAME.USER, { text: '开始执行诊断' });

    const tools = new ToolRegistry();
    tools.register({
      name: 'noop_probe',
      description: '测试步骤',
      digest: { kind: 'text', targetArgs: ['i'], foldPolicy: 'turn-end' },
      handler: ({ i }) => 'ok-' + i,
    });

    // 连续 3 步产出真实退化型短宣告推理（<=12字重复短句，uniqRatio ≈ 0.017 <= 0.10），直接命中默认 interveneAt
    const lowDivReasoning = '好。执行。继续。检查。'.repeat(50);
    let stepN = 0;
    const declLlm = {
      async chatRetry(_m, _s, onDelta) {
        stepN++;
        if (typeof onDelta === 'function') {
          onDelta({ type: 'reasoning', delta: lowDivReasoning });
        }
        if (stepN <= 3) {
          return {
            text: '',
            reasoning: lowDivReasoning,
            toolCalls: [{ id: 'dc_' + stepN, name: 'noop_probe', args: { i: stepN } }],
          };
        }
        return { text: '自愈后恢复正常输出', reasoning: '', toolCalls: [] };
      },
    };

    const cfg = structuredClone(DEFAULTS);
    cfg.huanqi = {
      processGuard: false,
      declWindowOptions: {
        windowSize: 3,
        minChars: 200,
        watchAt: 0.25,
        warnAt: 0.15,
        interveneAt: 0.10,
        rearmTurns: 1,
      },
    };
    const loop = new AgentLoop({ store, llm: declLlm, tools, config: cfg });
    const declEvents = [];
    const declRes = await loop.turn(sidDecl, (ev) => declEvents.push(ev), { keepTailFrames: 6, autoCompact: false });
    assert.equal(declRes.text, '自愈后恢复正常输出');
    assert.ok(
      declEvents.some((e) => e.kind === 'huanqi-decl-intervene'),
      '连续低多样性推理应触发 huanqi-decl-intervene'
    );
    assert.ok(
      declEvents.some((e) => e.kind === 'context_compacted' && e.reason === 'huanqi-intervene'),
      '换气 intervene 应自动对原生会话原地检查点自愈压缩'
    );
    assert.ok(
      store.load(sidDecl).frames.some((f) => f.type === SUMMARY_FRAME_TYPE && f.reason === 'huanqi-intervene'),
      '应落盘 reason=huanqi-intervene 的 summary 检查点帧'
    );

    // B) 流式过程判据触发 HuanqiBreak 时原生会话原地自愈压缩
    const sidBreak = store.create(dir, null, { id: 's_huanqi_break' }).id;
    for (let i = 1; i <= 6; i++) {
      store.append(sidBreak, FRAME.USER, { text: `污染前轮 ${i}` });
      store.append(sidBreak, FRAME.ASSISTANT, { text: `污染前答 ${i}` });
    }
    store.append(sidBreak, FRAME.USER, { text: '触发流式循环' });

    const breakLlm = {
      async chatRetry(_m, _s, onDelta) {
        // 触发 processGuard 周期循环掐断
        const loopChunk = '这段推理正在陷入无限死循环无法跳出！';
        for (let k = 0; k < 80; k++) {
          onDelta({ type: 'reasoning', delta: loopChunk });
        }
        return { text: '不会走到这里', reasoning: '', toolCalls: [] };
      },
    };
    const cfgBreak = structuredClone(DEFAULTS);
    cfgBreak.huanqi = {
      processGuard: true,
      processGuardOptions: { minChars: 120, minSpan: 100, maxPeriod: 128, checkEveryChars: 40 },
    };
    const breakLoop = new AgentLoop({ store, llm: breakLlm, tools, config: cfgBreak });
    const breakEvents = [];
    // The original tiny conversation triggers the guard, but its full text
    // is shorter than even the checkpoint header. It must not expand history.
    const shortEvents=[];
    const shortRes=await breakLoop.turn(sidBreak,ev=>shortEvents.push(ev),{keepTailFrames:4,autoCompact:false});
    assert.ok(shortRes.huanqiBreak);
    assert.equal(shortRes.nativeCompact,undefined);
    assert.equal(shortRes.nativeCompactSkip?.skippedReason,'no-net-savings');
    assert.ok(shortEvents.some(e=>e.kind==='context_compact_skipped'&&e.savedTokens===0));
    assert.equal(store.load(sidBreak).frames.some(f=>f.type===SUMMARY_FRAME_TYPE),false);

    // Keep the positive integration assertion on a genuinely compressible
    // history. Both paths use the same guard settings and LLM stub.
    const sidLong=store.create(dir,null,{id:'s_huanqi_long_break'}).id;
    for(let i=1;i<=14;i++) {
      store.append(sidLong,FRAME.USER,{text:`资料核对第 ${i}`+'核对资料。'.repeat(60)});
      store.append(sidLong,FRAME.ASSISTANT,{text:'已完成核对。'.repeat(60)});
    }
    store.append(sidLong,FRAME.USER,{text:'触发流式循环'});
    const breakRes = await breakLoop.turn(sidLong, (ev) => breakEvents.push(ev), { keepTailFrames: 4, autoCompact: false });

    assert.ok(breakRes.huanqiBreak, '流式周期重复应触发 huanqiBreak');
    assert.ok(breakRes.nativeCompact && breakRes.nativeCompact.compacted, 'HuanqiBreak 应触发原生会话原地检查点自愈压缩');
    assert.ok(breakEvents.some((e) => e.kind === 'context_compacted' && e.reason === 'huanqi-break'));
    assert.ok(breakRes.nativeCompact.savedTokens>0);
    assert.equal(breakRes.nativeCompact.fidelity.pass,true);

    // C) 双栖分流器：原生会话走 compactNativeSession，DSH 宿主会话（带 meta.seq）走 dshIntervene
    const sidDsh = store.create(dir, null, { id: 'session-dsh-host-demo' }).id;
    store.append(sidDsh, FRAME.USER, { text: '来自 DSH 宿主的消息', meta: { seq: 101 } });
    store.append(sidDsh, FRAME.ASSISTANT, { text: '来自 DSH 宿主的回复', meta: { seq: 102 } });

    assert.equal(classifyHuanqiTargetSession({ store, sessionId: sidDecl }).kind, 'native');
    assert.equal(classifyHuanqiTargetSession({ store, sessionId: sidDsh }).kind, 'dsh-host');

    let dshCalled = 0;
    const amphibious = createAmphibiousHuanqiIntervener({
      store,
      dshIntervene: async ({ sessionId }) => {
        dshCalled++;
        return { ok: true, stage: 'dsh-delegated', sessionId };
      },
    });
    const dshOut = await amphibious({ sessionId: sidDsh, dryRun: true });
    assert.equal(dshCalled, 1);
    assert.equal(dshOut.mode, 'dsh-host');
    assert.equal(dshOut.stage, 'dsh-delegated');
  } finally {
    rmDir(dir);
  }
});

test('7. HTTP 路由鉴权、只读守卫与端到端闭环（/api/aurabot/qq-probe、/api/aurabot/qq-connect、/api/harness/compact）', async () => {
  // 静态契约断言：auth.mjs & write-manifest.mjs
  assert.equal(needsAuth('/api/aurabot/qq-connect', 'POST'), true);
  assert.equal(needsAuth('/api/aurabot/qq-probe', 'GET'), true);
  assert.equal(needsAuth('/api/harness/compact', 'POST'), true);
  assert.equal(classifyHttp('POST', '/api/aurabot/qq-connect').verdict, 'write');
  assert.equal(classifyHttp('POST', '/api/harness/compact').verdict, 'write');
  assert.equal(classifyHttp('GET', '/api/aurabot/qq-probe').verdict, 'read');

  const tmpDir = makeTmpDir('as-v16-http-e2e-');
  const httpMock = await startMockHttpServer((_req, res) => {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ status: 'ok', retcode: 0, data: { user_id: 10003, nickname: 'HttpE2eBot' } }));
  });
  const wsMock = await startMockTcpPort();

  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  let server = null;
  try {
    const store = new SessionStore(tmpDir);
    const sid = store.create(tmpDir, null, { id: 's_http_compact' }).id;
    for (let i = 1; i <= 10; i++) {
      store.append(sid, FRAME.USER, { text: `手动压缩测试轮 ${i}：` + '详细上下文背景材料与排查记录说明。'.repeat(30) });
      store.append(sid, FRAME.ASSISTANT, { text: `手动压缩回复 ${i}：` + '完整分析推理与执行结果说明记录。'.repeat(30) });
    }

    const cfgPath = path.join(tmpDir, 'config.json');
    fs.writeFileSync(cfgPath, JSON.stringify({ host: '127.0.0.1', port: 0 }, null, 2), 'utf8');
    const config = structuredClone(DEFAULTS);
    config.dataDir = tmpDir;
    config.quiet = true;
    config.port = 0;

    const tools = new ToolRegistry();
    const mockLlm = {
      ready: () => true,
      protocol: 'openai',
      baseUrl: 'http://127.0.0.1:0',
      stats: () => ({ ready: true, calls: 0, failures: 0 }),
    };
    const loop = new AgentLoop({ store, llm: mockLlm, tools, config });
    const harnessRuntime = createHarnessRuntime({ store, loop, tools });

    server = createServer({
      store,
      loop,
      tools,
      config,
      llm: mockLlm,
      harnessRuntime,
      qqConnectDeps: { configPath: cfgPath, env: {} },
    });
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const port = server.address().port;
    const token = fs.readFileSync(path.join(tmpDir, 'token.txt'), 'utf8').trim();

    // 1) 无 token 一律 401
    assert.equal((await httpJsonReq(port, 'GET', '/api/aurabot/qq-probe')).status, 401);
    assert.equal((await httpJsonReq(port, 'POST', '/api/aurabot/qq-connect', {})).status, 401);
    assert.equal((await httpJsonReq(port, 'POST', '/api/harness/compact', { sessionId: sid })).status, 401);

    // 2) 只读模式下：GET qq-probe 放行 200；POST qq-connect & POST compact 均 403 SOUL_READONLY
    process.env.AGENT_SOUL_READONLY = '1';
    const roProbe = await httpJsonReq(
      port,
      'GET',
      `/api/aurabot/qq-probe?httpUrl=${encodeURIComponent(httpMock.url)}&wsUrl=${encodeURIComponent(wsMock.wsUrl)}`,
      null,
      token
    );
    assert.equal(roProbe.status, 200);
    assert.equal(roProbe.json.status, 'ready');

    const roConn = await httpJsonReq(port, 'POST', '/api/aurabot/qq-connect', { httpUrl: httpMock.url, wsUrl: wsMock.wsUrl }, token);
    assert.equal(roConn.status, 403);
    assert.equal(roConn.json.code, 'SOUL_READONLY');

    const roCmp = await httpJsonReq(port, 'POST', '/api/harness/compact', { sessionId: sid }, token);
    assert.equal(roCmp.status, 403);
    assert.equal(roCmp.json.code, 'SOUL_READONLY');

    // 3) 正常模式：一键打通 200 + 手动换气压缩 200
    delete process.env.AGENT_SOUL_READONLY;
    const okConn = await httpJsonReq(port, 'POST', '/api/aurabot/qq-connect', { httpUrl: httpMock.url, wsUrl: wsMock.wsUrl }, token);
    assert.equal(okConn.status, 200);
    assert.equal(okConn.json.ok, true);
    assert.equal(okConn.json.connected, true);

    const okCmp = await httpJsonReq(port, 'POST', '/api/harness/compact', { sessionId: sid, keepTailFrames: 6 }, token);
    assert.equal(okCmp.status, 200);
    assert.equal(okCmp.json.ok, true);
    assert.equal(okCmp.json.compacted, true);
    assert.ok(okCmp.json.savedTokens > 0);
    assert.ok(Number.isInteger(okCmp.json.summarySeq));
  } finally {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    if (server) {
      server.closeAllConnections?.();
      await new Promise((resolve) => server.close(resolve));
    }
    await httpMock.close();
    await wsMock.close();
    rmDir(tmpDir);
  }
});

test('8. Aurabot 原生回合承接完全体 Harness（动态共享热加载工具集 + 完整步数预算）', async () => {
  const dir = makeTmpDir('as-v16-ab-harness-');
  try {
    const store = new SessionStore(dir);
    const baseTools = new ToolRegistry();
    const seenSpecs = [];
    let callN = 0;
    const fakeLlm = {
      ready: () => true,
      async chatRetry(_msgs, specs) {
        callN++;
        seenSpecs.push(specs.map((s) => s.function.name));
        if (callN === 1) {
          return { text: '', reasoning: '', toolCalls: [{ id: 't1', name: 'late_hot_plugin_tool', args: {} }] };
        }
        return { text: '已调用动态热加载工具完成任务', reasoning: '', toolCalls: [] };
      },
    };

    const cfg = structuredClone(DEFAULTS);
    cfg.huanqi = { processGuard: false };
    const loop = new AgentLoop({ store, llm: fakeLlm, tools: baseTools, config: cfg });
    const wsReg = createNativeWorkspaceRegistry({ dataDir: dir });
    const ws = await wsReg.create(path.join(dir, 'qq'), 'Aurabot · QQ');
    const ctrl = createNativeSessionController({ store, loop, baseTools, workspaceRegistry: wsReg });
    // 显式使用主人私聊全权档位（未指定 preset 默认 fail-closed 落入 social 隔离，绝不暴露本机 baseTools）
    const { sessionId } = await ctrl.create({ workspaceId: ws.id, agentPreset: 'yanqing-qq' });
    const { agent } = await ctrl.resolveAgent(sessionId);

    // 在 agent handle 创建之后再动态往 baseTools 注册一个新工具（模拟热重载插件或 MCP 工具）
    baseTools.register({
      name: 'late_hot_plugin_tool',
      description: '后注册的动态灵魂工具',
      parameters: { type: 'object', properties: {} },
      digest: { kind: 'text', targetArgs: [], foldPolicy: 'turn-end' },
      handler: async () => 'hot-tool-result',
    });

    const out = await agent.followup({ text: '测试调用动态工具' });
    assert.equal(out.ok, true);
    assert.equal(out.text, '已调用动态热加载工具完成任务');
    assert.equal(out.maxSteps, 120, 'Aurabot 原生回合必须共享完全体 Harness 120 步默认预算');
    assert.ok(seenSpecs[0].includes('late_hot_plugin_tool'), 'Aurabot 原生回合必须动态看见后注册的热加载工具');
  } finally {
    rmDir(dir);
  }
});

test('9. migration v12 白名单接受合法历史校验和且仍严格拒绝任何篡改', () => {
  const dir = makeTmpDir('as-v16-v12-checksum-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const LEGACY_V12 = '0402f5b0bddce4363be6f6e1d3d7f45ed52cc1f183e095b53b5b7f269fb9517b';
  try {
    const v12 = MIGRATIONS.find((m) => m.version === 12);
    assert.ok(v12);
    assert.equal(isAcceptedMigrationChecksum(v12, LEGACY_V12), true, '应接受合法历史 v12 校验和');
    assert.equal(isAcceptedMigrationChecksum(v12, 'f'.repeat(64)), false, '应拒绝伪造校验和');
    assert.equal(
      isAcceptedMigrationChecksum({ ...v12, sql: v12.sql + '\n-- tampered' }, LEGACY_V12),
      false,
      '若代码侧 SQL 被篡改，即使库里是历史白名单校验和也必须 fail-closed 拒绝'
    );

    // 真实 SQLite 库验证：模拟线上库带着合法历史 v12 校验和重开并显式校验迁移，必须通过
    const st1 = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
    st1.db.prepare('UPDATE schema_migrations SET checksum = ? WHERE version = 12').run(LEGACY_V12);
    st1.close();

    const st2 = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: false });
    const migOk = st2.migrate();
    assert.ok(migOk.current >= 15);
    assert.equal(st2.state.current, migOk.current);
    assert.equal(st2.state.ready, true);

    // 篡改库中 v12 校验和 → migrate() 必须抛 MIGRATION_CHECKSUM_MISMATCH
    st2.db.prepare('UPDATE schema_migrations SET checksum = ? WHERE version = 12').run('0'.repeat(64));
    st2.close();

    const st3 = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: false });
    try {
      assert.throws(
        () => st3.migrate(),
        (err) => err && err.code === CODES.MIGRATION_CHECKSUM_MISMATCH,
        '篡改的 v12 校验和必须触发 MIGRATION_CHECKSUM_MISMATCH'
      );
    } finally {
      st3.close();
    }
  } finally {
    rmDir(dir);
  }
});
