import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { resolveStaticModelInfo, listSelectableModels } from '../src/llm/providers.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { handleHarnessApi } from '../src/harness/http.mjs';
import { createOneBotIngress } from '../src/events/ingress-onebot.mjs';
import { QQ_READ_TOOLS, qqView, setQqRuntime } from '../src/adapters/qq/tools.mjs';
import { syncQqRuntimeFromConfig, connectQqOneClick } from '../src/aurabot/qq-connect.mjs';
import { createServer } from '../src/web/server.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function startMockHttp(handler) {
  return new Promise((resolve, reject) => {
    const srv = http.createServer(handler);
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const port = srv.address().port;
      resolve({
        server: srv,
        port,
        url: `http://127.0.0.1:${port}`,
        close: () => {
          srv.closeAllConnections?.();
          return new Promise((r) => srv.close(() => r()));
        },
      });
    });
  });
}

function startMockTcpPort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer((sock) => { sock.on('error', () => {}); });
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const port = srv.address().port;
      resolve({
        server: srv,
        port,
        wsUrl: `ws://127.0.0.1:${port}/`,
        close: () => new Promise((r) => srv.close(() => r())),
      });
    });
  });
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

test('任务 1 (P0-1)：/api/qq 与 events.egress.onebot 自动同步接线、configPath 动态取 token 与切回 off 复位', async () => {
  const dir = makeTmpDir('as-p0-qq-sync-');
  const mockTok = ['mock', 'ob', 'tok', '987654'].join('-');
  const seenAuth = [];
  const httpMock = await startMockHttp((req, res) => {
    seenAuth.push(String(req.headers.authorization || ''));
    if (String(req.headers.authorization || '') !== `Bearer ${mockTok}`) {
      res.writeHead(401, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ status: 'failed', retcode: 1403, message: 'unauthorized' }));
      return;
    }
    if (req.url === '/get_login_info') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ status: 'ok', retcode: 0, data: { user_id: 20001, nickname: 'SyncBot' } }));
      return;
    }
    if (req.url === '/get_status') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ status: 'ok', retcode: 0, data: { online: true, good: true } }));
      return;
    }
    if (req.url === '/get_group_list') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ status: 'ok', retcode: 0, data: [{ group_id: 10001, group_name: '测试群' }] }));
      return;
    }
    res.writeHead(404, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ status: 'failed', retcode: 404 }));
  });
  const wsMock = await startMockTcpPort();

  try {
    const obCfgFile = path.join(dir, 'onebot.json');
    fs.writeFileSync(obCfgFile, JSON.stringify({
      networks: {
        httpServers: [{ enable: true, host: '127.0.0.1', port: httpMock.port, accessToken: mockTok }],
        wsServers: [{ enable: true, host: '127.0.0.1', port: wsMock.port, path: '/', accessToken: mockTok }],
      },
    }), 'utf8');

    // A) 未设置 QQ_ONEBOT_URL，仅配置 config.events.egress.onebot（含 configPath，甚至未设 tokenEnv）
    const memEnv = {};
    const cfgOn = {
      events: {
        egress: {
          mode: 'onebot-http',
          onebot: {
            httpUrl: httpMock.url,
            configPath: obCfgFile,
          },
        },
      },
    };
    const syncOn = syncQqRuntimeFromConfig(cfgOn, memEnv);
    assert.equal(syncOn.mode, 'on');
    const vOn = qqView();
    assert.equal(vOn.client.mode, 'on');
    assert.equal(vOn.client.configured, true);
    assert.equal(vOn.client.tokenSet, true);
    assert.equal(vOn.client.httpUrl, httpMock.url);
    assert.equal(JSON.stringify(vOn).includes(mockTok), false, 'qqView 绝不能泄露明文 token');

    // 真实调用 qq_status / qq_list_groups 验证 8 个工具可用
    const qqStatusTool = QQ_READ_TOOLS.find((t) => t.name === 'qq_status');
    const qqGroupsTool = QQ_READ_TOOLS.find((t) => t.name === 'qq_list_groups');
    const stRes = await qqStatusTool.run({});
    assert.equal(stRes.ok, true);
    assert.equal(stRes.data.nickname, 'SyncBot');
    assert.equal(stRes.data.online, true);
    const grpRes = await qqGroupsTool.run({});
    assert.equal(grpRes.ok, true);
    assert.equal(grpRes.count, 1);
    assert.equal(grpRes.groups[0].group_name, '测试群');
    assert.ok(seenAuth.every((a) => a === `Bearer ${mockTok}`));

    // B) 切回 egress.mode = 'off' 必须同步复位 qqRuntime
    const cfgOff = {
      events: {
        egress: {
          mode: 'off',
          onebot: { httpUrl: httpMock.url, configPath: obCfgFile },
        },
      },
    };
    const syncOff = syncQqRuntimeFromConfig(cfgOff, memEnv);
    assert.equal(syncOff.mode, 'off');
    const vOff = qqView();
    assert.equal(vOff.client.mode, 'off');
    assert.equal(vOff.client.configured, false);
    assert.equal(vOff.client.httpUrl, '');
    const stOff = await qqStatusTool.run({});
    assert.equal(stOff.ok, false);
    assert.equal(stOff.code, 'QQ_UNCONFIGURED');

    // C) connectQqOneClick 热重载也会同步激活 qqRuntime
    const cfgPath = path.join(dir, 'config.json');
    fs.writeFileSync(cfgPath, JSON.stringify({ host: '127.0.0.1', port: 0 }), 'utf8');
    const memCfg = { events: { ingress: { mode: 'off' }, egress: { mode: 'off' } } };
    const conn = await connectQqOneClick({
      config: memCfg,
      configPath: cfgPath,
      env: {},
      options: { httpUrl: httpMock.url, wsUrl: wsMock.wsUrl, token: mockTok },
    });
    assert.equal(conn.ok, true);
    assert.equal(qqView().client.mode, 'on');
    assert.equal(qqView().client.configured, true);
    assert.equal(qqView().client.httpUrl, httpMock.url);
    assert.equal(JSON.stringify(qqView()).includes(mockTok), false);
  } finally {
    setQqRuntime(null);
    await httpMock.close();
    await wsMock.close();
    rmDir(dir);
  }
});

test('任务 2 (P0 隐性断连)：OneBot WS 稳定存活后连续重连计数归零，累计计数保留，闪断仍触发 giveup', async () => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

  // A) 模拟 SnowLuma 周期静默踢断：稳定存活超过 stableResetMs 后断开，连断 5 次（> maxReconnect=3）均保持快速重连，绝不跌入 giveup
  let sockets = [];
  const ingressStable = createOneBotIngress({
    store: { append: () => ({ ok: true }), pushError: () => ({ t: new Date().toISOString() }) },
    url: 'ws://127.0.0.1:3003',
    allow: { all: true, chats: [] },
    maxReconnect: 3,
    stableResetMs: 40,
    backoffMs: [15, 30, 60],
    slowRetryMs: 60000,
    transport: {
      create() {
        const sock = { close() {} };
        sockets.push(sock);
        return sock;
      },
    },
    log() {},
  });

  try {
    await ingressStable.start();
    assert.equal(sockets.length, 1);
    sockets[0].onopen();
    assert.equal(ingressStable.state, 'connected');

    for (let i = 1; i <= 5; i++) {
      // 稳定存活超过 stableResetMs(40ms) → consecutiveReconnects 归零
      await sleep(60);
      const currSock = sockets[sockets.length - 1];
      currSock.onclose({ code: 1006 });
      assert.equal(ingressStable.state, 'reconnecting', `第 ${i} 次稳定后断开应快速重连，不应 giveup`);
      // 等待 15ms 快速退避触发下一次 connect
      await sleep(35);
      assert.equal(sockets.length, i + 1, `第 ${i} 次应快速重建 socket`);
      sockets[sockets.length - 1].onopen();
      assert.equal(ingressStable.state, 'connected');
    }
    assert.equal(ingressStable.counters.reconnects, 5, '累计重连统计 counters.reconnects 必须保留');
  } finally {
    ingressStable.stop();
  }

  // B) 闪断保护：onopen 后未满 stableResetMs 即断线，连断 4 次触发 giveup
  const flapSockets = [];
  const ingressFlap = createOneBotIngress({
    store: { append: () => ({ ok: true }), pushError: () => ({ t: new Date().toISOString() }) },
    url: 'ws://127.0.0.1:3003',
    allow: { all: true, chats: [] },
    maxReconnect: 3,
    stableResetMs: 200,
    backoffMs: [10, 10, 10],
    slowRetryMs: 60000,
    transport: {
      create() {
        const sock = { close() {} };
        flapSockets.push(sock);
        return sock;
      },
    },
    log() {},
  });

  try {
    await ingressFlap.start();
    for (let i = 0; i < 3; i++) {
      const s = flapSockets[flapSockets.length - 1];
      s.onopen();
      // 立刻闪断（远小于 stableResetMs=200ms）
      s.onclose({ code: 1006 });
      assert.equal(ingressFlap.state, 'reconnecting');
      await sleep(25);
    }
    // 第 4 次 socket 也立刻闪断 → 连续重连已达 maxReconnect=3 → 进入 giveup
    const lastSock = flapSockets[flapSockets.length - 1];
    lastSock.onopen();
    lastSock.onclose({ code: 1006 });
    assert.equal(ingressFlap.state, 'giveup', '连续未稳定即闪断 3 次后必须进入 giveup 保护');
    assert.equal(ingressFlap.counters.reconnects, 3);
  } finally {
    ingressFlap.stop();
  }
});

test('任务 3 (P0-2)：GET /api/harness/engine 无采样返回 sixSlotBreakdown:null / cache:null，真实采样后如实输出', async () => {
  const dir = makeTmpDir('as-p0-engine-null-');
  let srv = null;
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_p0_unsampled' }).id;
    const tools = new ToolRegistry();
    const cfg = structuredClone(DEFAULTS);
    cfg.huanqi = { processGuard: false };
    const mockLlm = {
      provider: 'deepseek-official',
      protocol: 'openai',
      model: 'deepseek-chat',
      ready: () => true,
      resolveProfile: () => ({ id: 'deepseek-official', protocol: 'openai', model: 'deepseek-chat', reasoningEffort: 'off' }),
      async chatRetry() {
        return {
          text: '真实采样完成',
          reasoning: '',
          toolCalls: [],
          usage: {
            protocol: 'openai',
            inputTokens: 2000,
            outputTokens: 50,
            cacheReadTokens: 1800,
            cacheWriteTokens: 0,
            cacheMissTokens: 200,
            cacheHitRatio: 0.9,
            totalTokens: 2050,
          },
        };
      },
    };
    const loop = new AgentLoop({ store, llm: mockLlm, tools, config: cfg });
    const harnessRuntime = createHarnessRuntime({ store, loop, tools });

    // 未跑回合前：loop 与 harnessRuntime 均不捏造全 0 遥测
    assert.equal(loop.getSessionEngineSnapshot(sid), null);
    const snapBefore = harnessRuntime.getSessionEngineSnapshot(sid);
    assert.equal(snapBefore.ok, true);
    assert.equal(snapBefore.sessionId, sid);
    assert.equal(snapBefore.active, false);
    assert.equal(snapBefore.sixSlotBreakdown, null);
    assert.equal(snapBefore.cache, null);
    assert.deepEqual(snapBefore.subtasks, []);

    srv = http.createServer((req, res) => {
      const p = new URL(req.url, 'http://127.0.0.1').pathname;
      void handleHarnessApi(req, res, p, { harnessRuntime });
    });
    await new Promise((r) => srv.listen(0, '127.0.0.1', r));
    const port = srv.address().port;

    const rBefore = await fetch(`http://127.0.0.1:${port}/api/harness/engine?sessionId=${encodeURIComponent(sid)}`);
    assert.equal(rBefore.status, 200);
    const jBefore = await rBefore.json();
    assert.equal(jBefore.ok, true);
    assert.equal(jBefore.sixSlotBreakdown, null);
    assert.equal(jBefore.cache, null);

    // 跑一轮真实回合后：必须返回真实六槽位与缓存数据
    const turn = await harnessRuntime.runTurn(sid, '你好，测试一次真实采样');
    assert.equal(turn.ok, true);

    const rAfter = await fetch(`http://127.0.0.1:${port}/api/harness/engine?sessionId=${encodeURIComponent(sid)}`);
    const jAfter = await rAfter.json();
    assert.equal(jAfter.ok, true);
    assert.ok(jAfter.sixSlotBreakdown && typeof jAfter.sixSlotBreakdown.input === 'number');
    assert.ok(jAfter.cache && jAfter.cache.totalContextTokens > 0);
    assert.equal(jAfter.cache.cacheReadTokens, 1800);
    assert.equal(jAfter.cache.cacheHitRatio, 0.9);
  } finally {
    if (srv) await new Promise((r) => srv.close(r));
    rmDir(dir);
  }
});

test('任务 4 (P0-3 & P1-4)：LlmClient.reconfigure() 真热生效且保留 stat + POST /api/config DPAPI 防串味覆写', async () => {
  // 4a. LlmClient.reconfigure() 保留 stat，更新所有协议/端点/模型字段，并在非法协议时保持原子不变
  const mockApi = await startMockHttp((req, res) => {
    req.resume();
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({
      choices: [{ message: { role: 'assistant', content: 'pong' } }],
      usage: { prompt_tokens: 100, completion_tokens: 10, total_tokens: 110 },
    }));
  });
  try {
    const cli = new LlmClient({
      provider: 'deepseek-official',
      protocol: 'openai',
      baseUrl: mockApi.url,
      apiKey: 'mock-old-k',
      model: 'deepseek-chat',
      stream: false,
    });
    const first = await cli.chat([{ role: 'user', content: 'ping' }]);
    assert.equal(first.text, 'pong');
    assert.equal(cli.stat.calls, 1);
    assert.equal(cli.stat.usage.totalTokens, 110);

    // 非法协议抛错且不破坏原配置
    assert.throws(() => cli.reconfigure({ protocol: 'unknown-xyz', model: 'broken' }), /未知协议/);
    assert.equal(cli.protocol, 'openai');
    assert.equal(cli.model, 'deepseek-chat');

    // 正常热重载切换协议、供应商、模型、思考强度与 authStyle
    const re = cli.reconfigure({
      provider: 'anthropic',
      protocol: 'anthropic',
      baseUrl: 'https://api.anthropic.com',
      apiKey: 'mock-new-ant-k',
      model: 'claude-sonnet-4-6',
      maxTokens: 8192,
      temperature: 0.3,
      reasoningEffort: 'medium',
    });
    assert.equal(re.ok, true);
    assert.equal(cli.protocol, 'anthropic');
    assert.equal(cli.provider, 'anthropic');
    assert.equal(cli.model, 'claude-sonnet-4-6');
    assert.equal(cli.maxTokens, 8192);
    assert.equal(cli.temperature, 0.3);
    assert.equal(cli.reasoningEffort, 'medium');
    assert.equal(cli.authStyle, 'x-api-key');
    assert.equal(cli.stream, false, '未显式传 stream 时应保留原 stream 设置');
    assert.equal(cli.stat.calls, 1, 'reconfigure 必须完整保留 this.stat.calls');
    assert.equal(cli.stat.usage.totalTokens, 110, 'reconfigure 必须完整保留 this.stat.usage');
  } finally {
    await mockApi.close();
  }

  // 4b. POST /api/config：DPAPI 防串味覆写 + 原子写盘后 llm.reconfigure 热生效
  const homeDir = makeTmpDir('as-p0-cfg-home-');
  const dataDir = path.join(homeDir, 'data');
  fs.mkdirSync(dataDir, { recursive: true });
  const prevHome = process.env.AGENT_SOUL_HOME;
  const prevEnvKey = process.env.TEST_P0_HOT_KEY;
  process.env.AGENT_SOUL_HOME = homeDir;
  process.env.TEST_P0_HOT_KEY = 'mock-env-hot-reload-secret';

  const cfgFile = path.join(homeDir, 'config.json');
  const writeDiskCfg = (obj) => fs.writeFileSync(cfgFile, JSON.stringify(obj, null, 2) + '\n', 'utf8');

  const dpapiCalls = [];
  const dpapiVault = new Map([['deepseek-official', 'original-deepseek-secret']]);
  const fakeSecretStore = async (argv, stdinText) => {
    const idx = argv.indexOf('--provider');
    const prov = idx >= 0 ? argv[idx + 1] : '';
    dpapiCalls.push({ op: argv[0], provider: prov, hasSecret: Boolean(stdinText) });
    if (argv[0] === 'set') {
      dpapiVault.set(prov, stdinText);
      return { ok: true, out: 'ok' };
    }
    if (argv[0] === 'delete') {
      dpapiVault.delete(prov);
      return { ok: true, out: 'ok' };
    }
    return { ok: false, error: 'unsupported' };
  };

  let srv = null;
  try {
    writeDiskCfg({
      host: '127.0.0.1',
      port: 0,
      dataDir,
      llm: {
        protocol: 'openai',
        provider: 'deepseek-official',
        baseUrl: 'https://api.deepseek.com',
        apiKey: '',
        apiKeyRef: 'dpapi:deepseek-official',
        model: 'deepseek-chat',
        maxTokens: 4096,
        temperature: 0.7,
      },
    });

    const store = new SessionStore(dataDir);
    const config = structuredClone(DEFAULTS);
    config.dataDir = dataDir;
    config.quiet = true;
    config.port = 0;
    config.llm = {
      ...config.llm,
      provider: 'deepseek-official',
      protocol: 'openai',
      model: 'deepseek-chat',
      apiKey: 'mock-init-k',
      apiKeyRef: 'dpapi:deepseek-official',
    };
    const llm = new LlmClient(config.llm);
    llm.stat.calls = 7; // 验证热重载后 stat 不丢
    const tools = new ToolRegistry();
    const loop = new AgentLoop({ store, llm, tools, config });

    srv = createServer({
      store,
      loop,
      tools,
      config,
      llm,
      secretStoreRunner: fakeSecretStore,
    });
    await new Promise((r) => srv.listen(0, '127.0.0.1', r));
    const port = srv.address().port;
    const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();

    // 场景 1：同时提交新 llm.provider + 新 llm.apiKeyRef + 新 llm.apiKey → 必须写入新槽位 anthropic，绝不碰 deepseek-official！
    const fakeAntSecret = ['mock', 'ant', 'key', '111'].join('-');
    const r1 = await httpJsonReq(port, 'POST', '/api/config', {
      patch: {
        'llm.provider': 'anthropic',
        'llm.apiKeyRef': 'dpapi:anthropic',
        'llm.apiKey': fakeAntSecret,
      },
    }, token);
    assert.equal(r1.status, 200, r1.raw);
    assert.equal(r1.json.ok, true);
    assert.equal(dpapiVault.get('deepseek-official'), 'original-deepseek-secret', '旧供应商 DPAPI 密文绝不可被覆写');
    assert.equal(dpapiVault.get('anthropic'), fakeAntSecret, '新密钥应写入新供应商槽位 anthropic');
    assert.equal(r1.raw.includes(fakeAntSecret), false, 'HTTP 响应绝不得回显明文 Key');

    // 场景 2：未显式提交 llm.apiKeyRef，但切换了 llm.provider 且旧 ref 是 dpapi:<旧provider> → 自动推导 dpapi:<safeNewProvider> 并写盘，绝不串味！
    writeDiskCfg({
      host: '127.0.0.1',
      port: 0,
      dataDir,
      llm: {
        protocol: 'openai',
        provider: 'deepseek-official',
        apiKey: '',
        apiKeyRef: 'dpapi:deepseek-official',
        model: 'deepseek-chat',
      },
    });
    const fakeOaiSecret = ['mock', 'oai', 'key', '222'].join('-');
    const r2 = await httpJsonReq(port, 'POST', '/api/config', {
      patch: {
        'llm.provider': 'OpenAI Custom!',
        'llm.apiKey': fakeOaiSecret,
      },
    }, token);
    assert.equal(r2.status, 200, r2.raw);
    assert.equal(dpapiVault.get('deepseek-official'), 'original-deepseek-secret', '切供应商且未传 apiKeyRef 时绝不能覆写旧 DPAPI 槽位');
    assert.equal(dpapiVault.get('openai-custom'), fakeOaiSecret, '应自动规范化并写入 dpapi:openai-custom');
    const diskAfter2 = JSON.parse(fs.readFileSync(cfgFile, 'utf8'));
    assert.equal(diskAfter2.llm.apiKeyRef, 'dpapi:openai-custom', 'config.json 必须同步更新为推导的新 apiKeyRef');
    assert.equal(diskAfter2.llm.apiKey, '', '走 DPAPI 时明文绝不能落盘');

    // 场景 3：非法 apiKeyRef 必须被 400 拦在校验阶段，0 次触发 SecretStore
    const beforeCalls = dpapiCalls.length;
    const rBad = await httpJsonReq(port, 'POST', '/api/config', {
      patch: {
        'llm.apiKeyRef': 'dpapi:BAD!UPPER',
        'llm.apiKey': 'mock-never-written',
      },
    }, token);
    assert.equal(rBad.status, 400);
    assert.equal(dpapiCalls.length, beforeCalls, '校验失败时绝不能调用 SecretStore');

    // 场景 4：POST /api/config 修改 llm.* 后，真正触发 loadConfig + config.llm 更新 + llm.reconfigure() 热生效，restartRequired 为空
    const rHot = await httpJsonReq(port, 'POST', '/api/config', {
      patch: {
        'llm.protocol': 'openai',
        'llm.provider': 'deepseek-official',
        'llm.model': 'deepseek-v4.1-flash',
        'llm.apiKeyRef': 'env:TEST_P0_HOT_KEY',
        'llm.maxTokens': 16384,
      },
    }, token);
    assert.equal(rHot.status, 200, rHot.raw);
    assert.equal(rHot.json.ok, true);
    assert.equal(rHot.json.restartRequired.length, 0, '纯 llm.* 变更热生效后 restartRequired 应为空');
    assert.equal(rHot.json.restartNote, '模型配置已实时热生效（无需重启）');
    for (const item of rHot.json.changed) {
      assert.equal(item.restart, false, `${item.key} 应标记 restart: false`);
      assert.equal(item.hotReloaded, true, `${item.key} 应标记 hotReloaded: true`);
    }
    assert.equal(llm.model, 'deepseek-v4.1-flash', '运行中的 LlmClient.model 必须已实时切换');
    assert.equal(llm.maxTokens, 16384);
    assert.equal(llm.apiKey, 'mock-env-hot-reload-secret', 'LlmClient.apiKey 必须已从重新加载的 fresh.llm 实时生效');
    assert.equal(config.llm.model, 'deepseek-v4.1-flash', '内存 config.llm 必须原地同步');
    assert.equal(llm.stat.calls, 7, '热重载后 LlmClient.stat 统计不得丢失');

    // 场景 5：同时改 llm.* 与非热生效字段（events.intervalMs）→ restartRequired 仅保留 events.intervalMs
    const rMixed = await httpJsonReq(port, 'POST', '/api/config', {
      patch: {
        'llm.temperature': 0.4,
        'events.intervalMs': 45000,
      },
    }, token);
    assert.equal(rMixed.status, 200, rMixed.raw);
    assert.equal(rMixed.json.restartRequired.length, 1);
    assert.equal(rMixed.json.restartRequired[0].key, 'events.intervalMs');
    assert.equal(llm.temperature, 0.4);
  } finally {
    if (srv) {
      srv.closeAllConnections?.();
      await new Promise((r) => srv.close(r));
    }
    if (prevHome === undefined) delete process.env.AGENT_SOUL_HOME;
    else process.env.AGENT_SOUL_HOME = prevHome;
    if (prevEnvKey === undefined) delete process.env.TEST_P0_HOT_KEY;
    else process.env.TEST_P0_HOT_KEY = prevEnvKey;
    rmDir(homeDir);
  }
});

test('任务 5 (P0-4)：deepseek-v4.1-flash 友好名 + 细粒度 reasoning_effort 透传与 400 回退 + 禁止无 Key 空切换', async () => {
  // 5a. providers.mjs 友好显示名 + 1M 上下文 + 5 档思考 + cache 支持
  const flashInfo = resolveStaticModelInfo('my-relay', 'deepseek-v4.1-flash');
  assert.equal(flashInfo.name, 'DeepSeek V4.1 Flash');
  assert.equal(flashInfo.contextWindow, 1048576);
  assert.equal(flashInfo.supportsReasoning, true);
  assert.equal(flashInfo.supportsCache, true);
  assert.deepEqual(flashInfo.reasoning.efforts, ['low', 'medium', 'high', 'max']);

  assert.equal(resolveStaticModelInfo('custom', 'deepseek-v4-flash').name, 'DeepSeek V4 Flash');
  assert.equal(resolveStaticModelInfo('custom', 'deepseek-v4.1').name, 'DeepSeek V4.1');
  assert.equal(resolveStaticModelInfo('custom', 'deepseek-v4.1-pro').name, 'DeepSeek V4.1 Pro');

  const selectable = listSelectableModels({
    llm: {
      provider: 'my-relay',
      protocol: 'openai',
      baseUrl: 'https://api2.ssll.asia/v1',
      apiKey: 'mock-relay-k',
      model: 'deepseek-v4.1-flash',
    },
  });
  const activeV4 = selectable.find((m) => m.model === 'deepseek-v4.1-flash');
  assert.ok(activeV4);
  assert.equal(activeV4.name, 'DeepSeek V4.1 Flash');
  assert.equal(activeV4.contextWindow, 1048576);
  assert.deepEqual(activeV4.reasoningEfforts, ['off', 'low', 'medium', 'high', 'max']);
  assert.equal(activeV4.supportsCache, true);

  // 5b. buildOpenAIBody：非官方中转站细粒度 reasoning_effort 透传 & 官方 api.deepseek.com 兼容 thinking + reasoning_effort
  const sampleMsgs = [{ role: 'user', content: 'hi' }];
  const relayCli = new LlmClient({
    provider: 'custom-relay',
    protocol: 'openai',
    baseUrl: 'https://api2.ssll.asia/v1',
    apiKey: 'mock-relay-k',
    model: 'deepseek-v4.1-flash',
    stream: true,
  });
  const relayOff = relayCli.buildOpenAIBody(sampleMsgs, [], relayCli.resolveProfile({ reasoningEffort: 'off' }));
  assert.deepEqual(relayOff.thinking, { type: 'disabled' });
  assert.equal(relayOff.reasoning_effort, undefined);

  for (const [eff, expected] of [['low', 'low'], ['medium', 'medium'], ['high', 'high'], ['max', 'high']]) {
    const b = relayCli.buildOpenAIBody(sampleMsgs, [], relayCli.resolveProfile({ reasoningEffort: eff }));
    assert.equal(b.reasoning_effort, expected, `中转站 V4.1 Flash 档位 ${eff} 应发 reasoning_effort=${expected}`);
    assert.equal(b.thinking, undefined, '非官方中转站 V4.1 Flash 开启时应只发细粒度 reasoning_effort');
  }

  const officialCli = new LlmClient({
    provider: 'deepseek-official',
    protocol: 'openai',
    baseUrl: 'https://api.deepseek.com',
    apiKey: 'mock-ds-k',
    model: 'deepseek-v4.1-flash',
    stream: true,
  });
  const offHigh = officialCli.buildOpenAIBody(sampleMsgs, [], officialCli.resolveProfile({ reasoningEffort: 'high' }));
  assert.deepEqual(offHigh.thinking, { type: 'enabled' });
  assert.equal(offHigh.reasoning_effort, 'high');

  // 5b-2. #chatOpenAI HTTP 400 自动降级：网关拒绝 reasoning_effort → 先降级为 thinking:{type:'enabled'}，若仍 400 再彻底剥离
  const seenA = [];
  const srvFallbackThinking = await startMockHttp(async (req, res) => {
    let raw = '';
    for await (const c of req) raw += c;
    const body = JSON.parse(raw || '{}');
    seenA.push(body);
    if (body.reasoning_effort) {
      res.writeHead(400, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: { message: 'unknown parameter: reasoning_effort' } }));
      return;
    }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content: '回退到 thinking 成功' } }] }));
  });

  const seenB = [];
  const srvStripAll = await startMockHttp(async (req, res) => {
    let raw = '';
    for await (const c of req) raw += c;
    const body = JSON.parse(raw || '{}');
    seenB.push(body);
    if (body.reasoning_effort) {
      res.writeHead(400, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: { message: 'unknown parameter: reasoning_effort' } }));
      return;
    }
    if (body.thinking) {
      res.writeHead(400, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: { message: 'unknown parameter: thinking' } }));
      return;
    }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content: '彻底剥离成功' } }] }));
  });

  try {
    const cliA = new LlmClient({
      provider: 'custom-relay',
      protocol: 'openai',
      baseUrl: srvFallbackThinking.url,
      apiKey: 'mock-k',
      model: 'deepseek-v4.1-flash',
      stream: false,
    });
    const outA = await cliA.chat(sampleMsgs, [], null, { reasoningEffort: 'medium' });
    assert.equal(outA.text, '回退到 thinking 成功');
    assert.equal(seenA.length, 2);
    assert.equal(seenA[0].reasoning_effort, 'medium');
    assert.equal(seenA[1].reasoning_effort, undefined);
    assert.deepEqual(seenA[1].thinking, { type: 'enabled' });

    const cliB = new LlmClient({
      provider: 'custom-relay',
      protocol: 'openai',
      baseUrl: srvStripAll.url,
      apiKey: 'mock-k',
      model: 'deepseek-v4.1-flash',
      stream: false,
    });
    const outB = await cliB.chat(sampleMsgs, [], null, { reasoningEffort: 'high' });
    assert.equal(outB.text, '彻底剥离成功');
    assert.equal(seenB.length, 3);
    assert.equal(seenB[0].reasoning_effort, 'high');
    assert.deepEqual(seenB[1].thinking, { type: 'enabled' });
    assert.equal(seenB[2].reasoning_effort, undefined);
    assert.equal(seenB[2].thinking, undefined);
  } finally {
    await srvFallbackThinking.close();
    await srvStripAll.close();
  }

  // 5c. setSessionModelConfig + POST /api/harness/model：禁止无 Key 空切换（HTTP 400 PROVIDER_UNCONFIGURED），本地免 Key 端点放行
  const dir = makeTmpDir('as-p0-model-guard-');
  let srv = null;
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_model_guard' }).id;
    const cfg = structuredClone(DEFAULTS);
    cfg.dataDir = dir;
    cfg.llm = {
      ...cfg.llm,
      provider: 'deepseek-official',
      protocol: 'openai',
      baseUrl: 'https://api.deepseek.com',
      apiKey: 'mock-ds-configured-key',
      model: 'deepseek-chat',
    };
    const realLlm = new LlmClient(cfg.llm);
    const tools = new ToolRegistry();
    const loop = new AgentLoop({ store, llm: realLlm, tools, config: cfg });
    const harnessRuntime = createHarnessRuntime({ store, loop, tools });

    // 未配置 Key 的远端供应商 openai：必须拒绝
    const badSwitch = harnessRuntime.setSessionModelConfig(sid, { provider: 'openai', model: 'gpt-5.2' });
    assert.equal(badSwitch.ok, false);
    assert.equal(badSwitch.code, 'PROVIDER_UNCONFIGURED');
    assert.equal(badSwitch.error, '该供应商尚未配置 API Key，请先到设置页配置');
    // 会话原配置不应被污染
    assert.equal(harnessRuntime.getSessionModelConfig(sid).provider, 'deepseek-official');

    // HTTP 接口 POST /api/harness/model 也必须返回 HTTP 400 + PROVIDER_UNCONFIGURED
    srv = http.createServer((req, res) => {
      const p = new URL(req.url, 'http://127.0.0.1').pathname;
      void handleHarnessApi(req, res, p, { harnessRuntime });
    });
    await new Promise((r) => srv.listen(0, '127.0.0.1', r));
    const port = srv.address().port;

    const rBad = await fetch(`http://127.0.0.1:${port}/api/harness/model`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ sessionId: sid, provider: 'anthropic', model: 'claude-sonnet-4-6' }),
    });
    assert.equal(rBad.status, 400);
    const jBad = await rBad.json();
    assert.equal(jBad.ok, false);
    assert.equal(jBad.code, 'PROVIDER_UNCONFIGURED');

    // 已配置供应商切换模型：200 放行
    const rOk = await fetch(`http://127.0.0.1:${port}/api/harness/model`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ sessionId: sid, provider: 'deepseek-official', model: 'deepseek-v4.1-flash', reasoningEffort: 'medium' }),
    });
    assert.equal(rOk.status, 200);
    const jOk = await rOk.json();
    assert.equal(jOk.ok, true);
    assert.equal(jOk.modelConfig.model, 'deepseek-v4.1-flash');

    // 本地免 Key 端点（ollama）：200 放行，且 LlmClient.resolveProfile 正确指向本机 Ollama 端点
    const rLocal = await fetch(`http://127.0.0.1:${port}/api/harness/model`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ sessionId: sid, provider: 'ollama', model: 'qwen3:14b' }),
    });
    assert.equal(rLocal.status, 200);
    const jLocal = await rLocal.json();
    assert.equal(jLocal.ok, true);
    assert.equal(jLocal.modelConfig.provider, 'ollama');
    assert.equal(realLlm.resolveProfile({ provider: 'ollama', model: 'qwen3:14b' }).baseUrl, 'http://127.0.0.1:11434/v1');

    // 仅调整思考强度不切供应商：始终放行
    const rEff = harnessRuntime.setSessionModelConfig(sid, { reasoningEffort: 'high' });
    assert.equal(rEff.ok, true);
    assert.equal(rEff.modelConfig.reasoningEffort, 'high');
  } finally {
    if (srv) await new Promise((r) => srv.close(r));
    rmDir(dir);
  }
});
