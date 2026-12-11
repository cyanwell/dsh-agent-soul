import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

import {
  DEFAULT_ONEBOT_HTTP_TOKEN_ENV,
  DEFAULT_ONEBOT_WS_TOKEN_ENV,
  probeQqGateway,
  connectQqOneClick,
  hydrateOneBotTokenFromConfig,
  syncCoreTransportFromAurabotConfig,
} from '../src/aurabot/qq-connect.mjs';
import { computeConfigDiff } from '../src/web/shared/aurabot-studio.js';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function startMockHttp(handler) {
  return new Promise((resolve) => {
    const server = http.createServer(handler);
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      resolve({
        port,
        url: `http://127.0.0.1:${port}`,
        close: () => new Promise((r) => server.close(r)),
      });
    });
  });
}

function startMockTcp() {
  return new Promise((resolve) => {
    const server = net.createServer((sock) => sock.end());
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      resolve({
        port,
        wsUrl: `ws://127.0.0.1:${port}/`,
        close: () => new Promise((r) => server.close(r)),
      });
    });
  });
}

test('P1 & P2 & P6: HTTP/WS 双 Token 独立分离注入、规范键名 botQq/ownerQq 清理旧键与透明探测日志', async () => {
  const dir = makeTmpDir('as-v302-dual-tok-');
  const slDir = path.join(dir, 'snowluma-mock');
  const abDir = path.join(dir, 'aurabot-data');
  fs.mkdirSync(path.join(slDir, 'config'), { recursive: true });
  fs.mkdirSync(abDir, { recursive: true });

  const httpSecret = 'mock-http-tok-aaa';
  const wsSecret = 'mock-ws-tok-bbb';

  // HTTP 网关严格校验只接受 httpSecret，收到 wsSecret 返回 401
  const httpMock = await startMockHttp((req, res) => {
    const auth = String(req.headers.authorization || '');
    if (auth !== `Bearer ${httpSecret}`) {
      res.writeHead(401, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ status: 'failed', retcode: 1403, message: 'unauthorized' }));
      return;
    }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ status: 'ok', retcode: 0, data: { user_id: 100001, nickname: 'DualTokBot' } }));
  });
  const wsMock = await startMockTcp();

  try {
    // 1) P6: 配置文件不存在时，探诊结果必须明确打印候选目录、文件名模式与字段名
    const missProbe = await probeQqGateway({
      config: {},
      aurabotConfig: { botQq: '100001', snowluma: { dir: slDir } },
      httpUrl: httpMock.url,
      wsUrl: wsMock.wsUrl,
      probeSnowLuma: false,
      env: {},
    });
    assert.equal(missProbe.onebotConfigLoaded, false);
    assert.ok(missProbe.configProbeDiagnostics);
    assert.equal(missProbe.configProbeDiagnostics.found, false);
    assert.ok(missProbe.configProbeDiagnostics.triedDirs.length >= 1);
    const testBotId = '100001';
    const expectedObCfgName = `onebot_${testBotId}.json`;
    assert.ok(missProbe.configProbeDiagnostics.triedPatterns.includes(expectedObCfgName));
    assert.ok(missProbe.configProbeDiagnostics.triedFields.some((f) => f.includes('httpServers')));

    // 2) 写入双 Token 不同的 SnowLuma 配置文件
    const obCfgFile = path.join(slDir, 'config', expectedObCfgName);
    fs.writeFileSync(obCfgFile, JSON.stringify({
      networks: {
        httpServers: [{ enable: true, host: '127.0.0.1', port: httpMock.port, accessToken: httpSecret }],
        wsServers: [{ enable: true, host: '127.0.0.1', port: wsMock.port, path: '/', accessToken: wsSecret }],
      },
    }, null, 2), 'utf8');

    // 预置一个带旧大小写键 botQQ / ownerQQ 的 aurabot/config.json
    const abCfgPath = path.join(abDir, 'config.json');
    fs.writeFileSync(abCfgPath, JSON.stringify({
      enabled: true,
      gateway: 'snowluma',
      botQQ: '100001',
      ownerQQ: '200002',
      ownerName: 'example-owner',
      snowluma: { dir: slDir },
    }, null, 2), 'utf8');

    const rootCfgPath = path.join(dir, 'config.json');
    const memCfg = { events: { ingress: { mode: 'off' }, egress: { mode: 'off' } }, aurabot: { enabled: false } };
    fs.writeFileSync(rootCfgPath, JSON.stringify(memCfg, null, 2), 'utf8');

    const memEnv = {};
    let outboxInfo = null;
    let ingressInfo = null;
    const kernelPosts = [];
    const mockKernel = {
      isReady: () => true,
      aurabotApi: async (method, subPath, body) => {
        if (method === 'POST' && subPath === 'config') {
          kernelPosts.push(body);
          return { ok: true };
        }
        if (method === 'GET' && subPath === 'snowluma/status') {
          return { ok: true, installed: true, running: true, dir: slDir };
        }
        return { ok: true };
      },
    };

    const conn = await connectQqOneClick({
      config: memCfg,
      configPath: rootCfgPath,
      kernel: mockKernel,
      aurabotDataDir: abDir,
      env: memEnv,
      onReloadOutbox: (info) => { outboxInfo = info; },
      onReloadIngress: (info) => { ingressInfo = info; },
      options: { onebotConfigPath: obCfgFile },
    });

    assert.equal(conn.ok, true);
    assert.equal(conn.connected, true);
    assert.equal(conn.status, 'ready');
    // 绝不泄露明文 token
    const connJson = JSON.stringify(conn);
    assert.equal(connJson.includes(httpSecret), false);
    assert.equal(connJson.includes(wsSecret), false);

    // P1: 两个独立环境变量分别注入，绝不互相覆盖
    assert.equal(memEnv[DEFAULT_ONEBOT_HTTP_TOKEN_ENV], httpSecret);
    assert.equal(memEnv[DEFAULT_ONEBOT_WS_TOKEN_ENV], wsSecret);
    assert.equal(memCfg.events.egress.onebot.tokenEnv, DEFAULT_ONEBOT_HTTP_TOKEN_ENV);
    assert.equal(memCfg.events.ingress.onebot.tokenEnv, DEFAULT_ONEBOT_WS_TOKEN_ENV);
    assert.equal(outboxInfo.tokenEnv, DEFAULT_ONEBOT_HTTP_TOKEN_ENV);
    assert.equal(ingressInfo.tokenEnv, DEFAULT_ONEBOT_WS_TOKEN_ENV);

    // 根 config.json 不含明文 token，且 egress / ingress tokenEnv 彻底分离
    const diskRootRaw = fs.readFileSync(rootCfgPath, 'utf8');
    assert.equal(diskRootRaw.includes(httpSecret), false);
    assert.equal(diskRootRaw.includes(wsSecret), false);
    const diskRoot = JSON.parse(diskRootRaw);
    assert.equal(diskRoot.events.egress.onebot.tokenEnv, 'SOUL_ONEBOT_HTTP_TOKEN');
    assert.equal(diskRoot.events.ingress.onebot.tokenEnv, 'SOUL_ONEBOT_WS_TOKEN');

    // Rust AuraBot 收到独立的 snowluma.httpToken 与 snowluma.wsToken，以及规范键 botQq
    assert.equal(kernelPosts.length, 1);
    assert.equal(kernelPosts[0].snowluma.httpToken, httpSecret);
    assert.equal(kernelPosts[0].snowluma.wsToken, wsSecret);
    assert.equal(kernelPosts[0].botQq, '100001');
    assert.equal(kernelPosts[0].botQQ, undefined);

    // P2: aurabot/config.json 规范化为 botQq / ownerQq 并彻底清理旧大小写键
    const diskAb = JSON.parse(fs.readFileSync(abCfgPath, 'utf8'));
    assert.equal(diskAb.botQq, '100001');
    assert.equal(diskAb.ownerQq, '200002');
    assert.equal(Object.prototype.hasOwnProperty.call(diskAb, 'botQQ'), false);
    assert.equal(Object.prototype.hasOwnProperty.call(diskAb, 'ownerQQ'), false);
    assert.equal(diskAb.snowluma.httpToken, httpSecret);
    assert.equal(diskAb.snowluma.wsToken, wsSecret);

    // 3) hydrateOneBotTokenFromConfig 启动期分别水合 HTTP 与 WS 两个 env
    const freshEnv = {};
    const hyd = hydrateOneBotTokenFromConfig(diskRoot, freshEnv);
    assert.equal(hyd.hydrated, true);
    assert.equal(freshEnv.SOUL_ONEBOT_HTTP_TOKEN, httpSecret);
    assert.equal(freshEnv.SOUL_ONEBOT_WS_TOKEN, wsSecret);

    // 4) syncCoreTransportFromAurabotConfig 热同步同样严格分离双 token 与双 env
    const coreCfg2 = { events: { ingress: { mode: 'off' }, egress: { mode: 'off' } } };
    const syncEnv = {};
    const syncRes = syncCoreTransportFromAurabotConfig({
      aurabotConfig: diskAb,
      config: coreCfg2,
      env: syncEnv,
    });
    assert.equal(syncRes.synced, true);
    assert.equal(coreCfg2.events.egress.onebot.tokenEnv, 'SOUL_ONEBOT_HTTP_TOKEN');
    assert.equal(coreCfg2.events.ingress.onebot.tokenEnv, 'SOUL_ONEBOT_WS_TOKEN');
    assert.equal(syncEnv.SOUL_ONEBOT_HTTP_TOKEN, httpSecret);
    assert.equal(syncEnv.SOUL_ONEBOT_WS_TOKEN, wsSecret);
  } finally {
    await Promise.all([httpMock.close(), wsMock.close()]);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('P4: Web computeConfigDiff 仅提交实际改动的脏字段，不把未改动开关或空 visionModel 整份回写', () => {
  const baseline = {
    enabled: true,
    dryRun: false,
    ownerName: 'example-owner',
    botQQ: '100001',
    ownerQQ: '200002',
    snowluma: { dir: 'C:\\Aurabot\\snowluma', autoStart: true, autoAttach: true, webuiPort: 5099 },
    bili: { enabled: false, autoBrowse: true, shareToOwner: true },
    visionModel: { provider: '', model: '', baseUrl: '' },
    voice: { enabled: true, voice: 'sample-voice', autoChance: 0.15 },
  };
  const edited = JSON.parse(JSON.stringify(baseline));
  edited.ownerName = 'new-owner-name';
  edited.voice.autoChance = 0.2;

  const diff = computeConfigDiff(baseline, edited);
  assert.deepEqual(diff, {
    ownerName: 'new-owner-name',
    voice: { autoChance: 0.2 },
  });
  assert.equal(Object.prototype.hasOwnProperty.call(diff, 'snowluma'), false);
  assert.equal(Object.prototype.hasOwnProperty.call(diff, 'bili'), false);
  assert.equal(Object.prototype.hasOwnProperty.call(diff, 'visionModel'), false);
  assert.equal(Object.prototype.hasOwnProperty.call(diff, 'botQQ'), false);
});
