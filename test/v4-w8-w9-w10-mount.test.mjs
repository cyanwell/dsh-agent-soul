// test/v4-w8-w9-w10-mount.test.mjs
// AgentSoul v4.0.0 Stage 2 — Wave 8 / Wave 9 / Wave 10 共享 Web/Core 入口终极收口集成测试
// 覆盖 R1 全部共享入口门禁与契约：
//   1. write-manifest.mjs 完整覆盖 Wave 8 / Wave 9 (含 /api/themes/package/:packageId) / Wave 10 / Wave 4 Vault；
//   2. Wave 8 P0-01/P0-06/P1-02/P1-03/P1-12/P2-01：只读零写盘、拒绝 ?token=、严格 Origin、租约冲突 409、
//      Webhook 持久事件账 (<dataDir>/presence/events.jsonl)、Core direct-ws 租约让权；
//   3. Wave 8 P0-06 & Wave 10 P1 #3：严禁向非回环 LAN 页面响应注入 window.__SOUL_TOKEN；
//   4. Wave 9 R1：POST /api/themes/audit、POST /api/themes/package + GET /api/themes/package/:packageId 再导入闭环、
//      GET /api/themes/runtime/:id 返回含 revision/manifestDigest/assetDigest/digest 的确定性 ThemeSnapshot；
//   5. Wave 10 R1：未注入执行器 503 IMPORT_EXECUTOR_UNAVAILABLE、注入带完整 QA 证据执行器 202 + 轮询 + 取消、
//      GET /api/live2d/runtime-status 与 GET /api/live2d/import/:jobId 强制 header 鉴权并拒绝 ?token=；
//   6. Web 页面（events.html / aurabot.html / settings.html）：动态 import 防连坐、零硬编码十六进制色值、语法校验。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import { Readable } from 'node:stream';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

import { createServer } from '../src/web/server.mjs';
import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { createEventsIngress } from '../src/events/index.mjs';
import {
  PRESENCE_WRITE_ROUTES,
  PRESENCE_READ_ROUTES,
} from '../src/presence/http.mjs';
import { storePresenceSecret } from '../src/presence/config.mjs';
import { signWebhookPayload } from '../src/presence/envelope.mjs';
import { createChannelLeaseManager } from '../src/presence/lease.mjs';
import {
  LIVE2D_PET_WRITE_ROUTES,
  LIVE2D_PET_READ_ROUTES,
  LIVE2D_PET_CONFIG_SCHEMA,
  createLive2dPetController,
} from '../src/web/live2d-pet-http.mjs';
import {
  THEME_SCHEMA_V11,
  SOULTHEME_SCHEMA_V11,
  THEME_SNAPSHOT_SCHEMA,
} from '../src/web/theme-audit.mjs';
import {
  HTTP_WRITE_ROUTES,
  HTTP_GET_READ_ROUTES,
  classifyHttp,
} from '../src/security/write-manifest.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');
const WEB_DIR = path.join(REPO_ROOT, 'src', 'web');

function makeTmpDir(prefix = 'as-w8910-mount-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

function httpReq(port, method, reqPath, body = null, { token = '', headers: extraHeaders = {} } = {}) {
  return new Promise((resolve, reject) => {
    const payload = body !== null && body !== undefined
      ? (typeof body === 'string' || Buffer.isBuffer(body) ? body : JSON.stringify(body))
      : null;
    const headers = {
      Host: `127.0.0.1:${port}`,
      ...extraHeaders,
    };
    if (token) headers['X-Soul-Token'] = token;
    if (payload !== null) {
      if (!headers['Content-Type'] && !headers['content-type']) {
        headers['Content-Type'] = 'application/json; charset=utf-8';
      }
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
        resolve({
          status: res.statusCode,
          headers: res.headers,
          text,
          json,
        });
      });
    });
    req.on('error', reject);
    if (payload !== null) req.write(payload);
    req.end();
  });
}

function dispatchSyntheticRequest(server, {
  method = 'GET',
  url = '/',
  remoteAddress = '192.168.1.88',
  headers = {},
} = {}) {
  return new Promise((resolve) => {
    const req = Readable.from([]);
    req.method = method;
    req.url = url;
    req.headers = headers;
    req.socket = { remoteAddress, encrypted: false };
    req.connection = req.socket;

    const chunks = [];
    const res = {
      statusCode: 200,
      headers: {},
      headersSent: false,
      writableEnded: false,
      writeHead(code, hdrs = {}) {
        this.statusCode = code;
        this.headersSent = true;
        for (const [k, v] of Object.entries(hdrs)) {
          this.headers[k.toLowerCase()] = v;
        }
        return this;
      },
      setHeader(k, v) {
        this.headers[String(k).toLowerCase()] = v;
      },
      getHeader(k) {
        return this.headers[String(k).toLowerCase()];
      },
      write(chunk) {
        chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk)));
        return true;
      },
      end(chunk) {
        if (chunk !== undefined && chunk !== null) {
          chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk)));
        }
        this.writableEnded = true;
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { /* non-json */ }
        resolve({ status: this.statusCode, headers: this.headers, text, json });
      },
    };
    server.emit('request', req, res);
  });
}

async function bootServer({
  bindHost = '127.0.0.1',
  allowedHosts = [],
  ...extraOpts
} = {}) {
  const homeDir = makeTmpDir('as-w8910-http-');
  const dataDir = path.join(homeDir, 'data');
  fs.mkdirSync(dataDir, { recursive: true });

  const store = new SessionStore(dataDir);
  const config = structuredClone(DEFAULTS);
  config.dataDir = dataDir;
  config.quiet = true;
  config.port = 0;
  config.host = bindHost;
  config.web = { ...(config.web || {}), allowedHosts };
  config.__managedTemp = true;

  const llm = new LlmClient(config.llm);
  const tools = new ToolRegistry();
  const loop = { llm, async turn() { return { text: 'ok', steps: 1 }; } };

  const srv = createServer({
    store,
    loop,
    tools,
    config,
    llm,
    aurabotStatus: () => ({ builtin: true, state: 'ready', ready: true }),
    ...extraOpts,
  });

  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const port = srv.address().port;
  const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();

  return {
    srv,
    port,
    token,
    homeDir,
    dataDir,
    async close() {
      try { if (typeof srv.closeAllConnections === 'function') srv.closeAllConnections(); } catch {}
      await new Promise((resolve) => srv.close(resolve));
      rmDir(homeDir);
    },
  };
}

async function withReadonlyEnv(fn) {
  const prev = process.env.AGENT_SOUL_READONLY;
  process.env.AGENT_SOUL_READONLY = '1';
  try {
    return await fn();
  } finally {
    if (prev === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prev;
  }
}

function makeValidV11Theme(id = 'mount-valid-v11') {
  return {
    schema: THEME_SCHEMA_V11,
    id,
    name: '挂载测试合法主题',
    shortLabel: '挂载合法',
    subtitle: '用于 Wave 9 挂载审核端到端测试',
    author: 'Community Author',
    license: 'MIT',
    version: '1.1.0',
    colorScheme: 'dark',
    tokens: {
      surface: {
        void: '#050812',
        canvas: '#080D1B',
        card: '#10182E',
        elevated: '#182442',
        input: '#0A1021',
        code: '#070C18',
      },
      text: {
        primary: '#F3F7FF',
        secondary: '#B8C7E8',
        muted: '#8DA2CC',
        code: '#E6F0FF',
      },
      accent: {
        primary: '#5CE1E6',
        secondary: '#9E8CFF',
      },
      border: {
        subtle: 'rgba(100, 140, 210, 0.28)',
        default: '#334873',
      },
    },
    surface: {
      style: 'chamfer',
      radiusPx: 12,
      glassBlurPx: 18,
      borderWidthPx: 1.5,
      elevation: 'layered',
    },
    backdrop: {
      mode: 'ambient',
      opacity: 0.4,
      blurPx: 8,
    },
    motion: {
      defaultMode: 'full',
    },
  };
}

function makeValidLive2dQaEvidence(seed = 'a') {
  const stagedBytes = Buffer.from(`SOULRIG5-e2e-payload-${seed}`);
  const digest = crypto.createHash('sha256').update(stagedBytes).digest('hex');
  return {
    modelId: `studio-verified-${seed}`,
    assetDigest: digest,
    verifiedBytes: stagedBytes.length,
    stagedBytes,
    estimatedVramMb: 120,
    qaSummary: {
      passed: true,
      publishable: true,
      hardFailures: 0,
      warnings: 0,
      failedGates: [],
      assetDigest: digest,
      gates: {
        zOrder: { passed: true },
        alphaSeam: { passed: true },
        whiteHalo: { passed: true },
        faceAnchors: { passed: true },
        uvMesh: { passed: true },
        headRotation: { passed: true },
        vramBudget: { passed: true },
        semanticCompleteness: { passed: true },
      },
      checkedAt: '2026-12-13T05:00:00Z',
    },
  };
}

// ============================================================================
// 1. write-manifest.mjs 完整性校验（Wave 8 / Wave 9 / Wave 10 / Wave 4 Vault）
// ============================================================================
test('1. write-manifest.mjs accurately registers all Wave 8, Wave 9 (incl. /api/themes/package/:packageId), and Wave 10 routes', () => {
  for (const spec of PRESENCE_WRITE_ROUTES) {
    const [method, rawPath] = spec.split(' ');
    const concretePath = rawPath.replace(':channelId', 'webhook_demo').replace(':id', 'prop_demo');
    const verdict = classifyHttp(method, concretePath);
    assert.equal(verdict.verdict, 'write', `Expected write verdict for ${spec} (${concretePath}), got ${verdict.verdict}`);
  }
  for (const spec of PRESENCE_READ_ROUTES) {
    const [, rawPath] = spec.split(' ');
    if (rawPath === '/api/aurabot') continue;
    assert.ok(HTTP_GET_READ_ROUTES.includes(rawPath), `HTTP_GET_READ_ROUTES missing Wave 8 read route: ${rawPath}`);
    assert.equal(classifyHttp('GET', rawPath).verdict, 'read');
  }

  // Wave 9
  assert.ok(Object.prototype.hasOwnProperty.call(HTTP_WRITE_ROUTES, 'POST /api/themes/audit'));
  assert.equal(classifyHttp('POST', '/api/themes/audit').verdict, 'write');
  assert.ok(HTTP_GET_READ_ROUTES.includes('/api/themes/runtime/:id'));
  assert.ok(HTTP_GET_READ_ROUTES.includes('/api/themes/export/:id'));
  assert.ok(HTTP_GET_READ_ROUTES.includes('/api/themes/package/:packageId'));
  assert.equal(classifyHttp('GET', '/api/themes/package/pkg_demo_01').verdict, 'read');

  // Wave 10
  for (const spec of Object.keys(LIVE2D_PET_WRITE_ROUTES)) {
    const [method, rawPath] = spec.split(' ');
    const concretePath = rawPath.replace(':jobId', 'imp-deadbeef1234');
    const verdict = classifyHttp(method, concretePath);
    assert.equal(verdict.verdict, 'write', `Expected write verdict for ${spec} (${concretePath}), got ${verdict.verdict}`);
  }
  for (const rawPath of LIVE2D_PET_READ_ROUTES) {
    assert.ok(HTTP_GET_READ_ROUTES.includes(rawPath), `HTTP_GET_READ_ROUTES missing Wave 10 read route: ${rawPath}`);
    const concretePath = rawPath.replace(':jobId', 'imp-deadbeef1234');
    assert.equal(classifyHttp('GET', concretePath).verdict, 'read');
  }
});

// ============================================================================
// 2. Wave 8 灵犀 R1 端到端：只读零写盘、拒 ?token=、严格 Origin、租约冲突 409、Webhook 持久事件账与 direct-ws 租约让权
// ============================================================================
test('2. Wave 8 Presence API R1: readonly zero-write GET, query-token rejection, lease conflict 409, persistent webhook ledger, and direct-ws lease yield', async () => {
  const ctx = await bootServer();
  try {
    // 2a. SOUL_READONLY=1 下 GET /api/presence/status & /leases 绝对零写盘（不创建 <dataDir>/presence）
    const presenceDir = path.join(ctx.dataDir, 'presence');
    assert.equal(fs.existsSync(presenceDir), false);
    await withReadonlyEnv(async () => {
      const roStatus = await httpReq(ctx.port, 'GET', '/api/presence/status', null, { token: ctx.token });
      assert.equal(roStatus.status, 200);
      assert.equal(roStatus.json.state, 'unconfigured');

      const roLeases = await httpReq(ctx.port, 'GET', '/api/presence/leases', null, { token: ctx.token });
      assert.equal(roLeases.status, 200);
      assert.deepEqual(roLeases.json.items, []);

      assert.equal(fs.existsSync(presenceDir), false, 'SOUL_READONLY GET must never create <dataDir>/presence');

      const roPut = await httpReq(ctx.port, 'PUT', '/api/presence/config', { enabled: true }, { token: ctx.token });
      assert.equal(roPut.status, 403);
      assert.equal(roPut.json.code, 'SOUL_READONLY');
    });

    // 2b. 未鉴权 401 & 禁止 URL ?token= 传递凭据 (400 QUERY_TOKEN_FORBIDDEN)
    const unauthStatus = await httpReq(ctx.port, 'GET', '/api/presence/status');
    assert.equal(unauthStatus.status, 401);

    const queryTokStatus = await httpReq(ctx.port, 'GET', `/api/presence/status?token=${encodeURIComponent(ctx.token)}`);
    assert.equal(queryTokStatus.status, 400);
    assert.equal(queryTokStatus.json.code, 'QUERY_TOKEN_FORBIDDEN');

    // 2c. 严格 Origin 校验（跨站与错误回环端口均返回 403 FORBIDDEN_ORIGIN）
    const badOrigin = await httpReq(ctx.port, 'PUT', '/api/presence/config', { enabled: true }, {
      token: ctx.token,
      headers: { Origin: 'https://evil.example' },
    });
    assert.equal(badOrigin.status, 403);
    assert.equal(badOrigin.json.code, 'FORBIDDEN_ORIGIN');

    const wrongPortOrigin = await httpReq(ctx.port, 'PUT', '/api/presence/config', { enabled: true }, {
      token: ctx.token,
      headers: { Origin: `http://127.0.0.1:${ctx.port + 1}` },
    });
    assert.equal(wrongPortOrigin.status, 403);
    assert.equal(wrongPortOrigin.json.code, 'FORBIDDEN_ORIGIN');

    // 2d. P0-07 受限文件 secretRef + PUT /api/presence/config 持久化 & 零凭据/零路径泄露
    const whSecretVal = ['mock', 'wh', 'secret', 'r1', 'mount', '987654'].join('-');
    const storedSecret = storePresenceSecret({ dataDir: ctx.dataDir, secretId: 'wh_mount_test', secretValue: whSecretVal });
    assert.equal(storedSecret.ok, true);

    const putOk = await httpReq(ctx.port, 'PUT', '/api/presence/config', {
      enabled: true,
      dryRun: true,
      ownerName: 'OwnerTest',
      channels: {
        wh_mount: {
          id: 'wh_mount',
          kind: 'webhook',
          enabled: true,
          secretRef: storedSecret.secretRef,
          allowSources: ['ci-mount'],
          maxBodyBytes: 4096,
          rateLimitPerMin: 20,
        },
      },
    }, {
      token: ctx.token,
      headers: { Origin: `http://127.0.0.1:${ctx.port}` },
    });
    assert.equal(putOk.status, 200);
    assert.equal(putOk.json.ok, true);
    assert.equal(putOk.json.config.enabled, true);
    assert.ok(!putOk.text.includes(whSecretVal), 'PUT response must never echo secrets');
    assert.ok(!putOk.text.includes(ctx.dataDir), 'PUT response must never leak local paths');

    const getCfg = await httpReq(ctx.port, 'GET', '/api/presence/config', null, { token: ctx.token });
    assert.equal(getCfg.status, 200);
    assert.equal(getCfg.json.exists, true);
    assert.ok(!getCfg.text.includes(whSecretVal));
    assert.ok(!getCfg.text.includes(ctx.dataDir));

    // 2e. Webhook 持久事件账（P1-03）：HMAC-SHA256 入站 202 -> 落盘 <dataDir>/presence/events.jsonl + GET /api/presence/events
    const rawWebhookBody = Buffer.from(JSON.stringify({
      eventId: 'ev_mount_001',
      eventType: 'message',
      chatType: 'group',
      conversationId: 'group:10001',
      senderId: 'user_42',
      content: 'webhook persistence check',
    }), 'utf8');
    const ts = String(Date.now());
    const nonce = 'nonce_mount_001';
    const sig = signWebhookPayload({
      secret: whSecretVal,
      channelId: 'wh_mount',
      source: 'ci-mount',
      timestamp: ts,
      nonce,
      rawBody: rawWebhookBody,
    });
    const whRes = await httpReq(ctx.port, 'POST', '/api/presence/webhook/wh_mount', rawWebhookBody, {
      headers: {
        'x-presence-signature': sig,
        'x-presence-timestamp': ts,
        'x-presence-nonce': nonce,
        'x-presence-source': 'ci-mount',
      },
    });
    assert.equal(whRes.status, 202, whRes.text);
    assert.equal(whRes.json.ok, true);
    assert.equal(whRes.json.accepted, true);

    const eventsJsonlPath = path.join(ctx.dataDir, 'presence', 'events.jsonl');
    const eventCursorPath = path.join(ctx.dataDir, 'presence', 'event-cursor.json');
    assert.ok(fs.existsSync(eventsJsonlPath), 'Persistent presence event store must write events.jsonl');
    assert.ok(fs.existsSync(eventCursorPath), 'Persistent presence event store must write event-cursor.json');
    assert.ok(fs.readFileSync(eventsJsonlPath, 'utf8').trim().length > 0);

    const evListRes = await httpReq(ctx.port, 'GET', '/api/presence/events?channelId=wh_mount', null, { token: ctx.token });
    assert.equal(evListRes.status, 200);
    assert.ok(evListRes.json.total >= 1);

    // 2f. 单一所有权租约：acquire -> conflict 409 -> renew -> release
    const acq1 = await httpReq(ctx.port, 'POST', '/api/presence/leases/acquire', {
      channelId: 'qq_onebot',
      runtime: 'rust_connector',
      instanceId: 'rust-inst-1',
      ttlMs: 30000,
    }, { token: ctx.token });
    assert.equal(acq1.status, 200);
    assert.equal(acq1.json.leaseEpoch, 1);

    const acqConflict = await httpReq(ctx.port, 'POST', '/api/presence/leases/acquire', {
      channelId: 'qq_onebot',
      runtime: 'core_direct_ws',
      instanceId: 'core-inst-2',
      ttlMs: 30000,
    }, { token: ctx.token });
    assert.equal(acqConflict.status, 409);
    assert.equal(acqConflict.json.code, 'CHANNEL_LEASE_CONFLICT');

    // 2g. P0-01：Core 旧 direct-ws 在 rust_connector 持有租约时必须 fail-closed 让权，绝不建连；释放后方可获租建连并在 stop 释放
    let wsConnectCount = 0;
    const fakeTransport = {
      create() {
        wsConnectCount += 1;
        const listeners = {};
        return {
          on(ev, fn) { listeners[ev] = fn; },
          close() {},
        };
      },
    };
    const sharedLeaseMgr = createChannelLeaseManager({ dataDir: ctx.dataDir, persist: true });
    const ingressBlocked = createEventsIngress({
      config: {
        dataDir: ctx.dataDir,
        quiet: true,
        events: {
          ingress: {
            mode: 'direct-ws',
            onebot: { wsUrl: 'ws://127.0.0.1:39999/', channelId: 'qq_onebot' },
          },
        },
      },
      presenceLeaseManager: sharedLeaseMgr,
      transport: fakeTransport,
    });
    ingressBlocked.start();
    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.equal(wsConnectCount, 0, 'Core direct-ws must yield and never open WS when rust_connector holds lease');
    assert.equal(ingressBlocked.status().leaseYield.code, 'CHANNEL_LEASE_CONFLICT');
    ingressBlocked.stop('test-yield', { finalSnapshot: false });

    // 释放 rust_connector 租约后，Core direct-ws 获租并建连，stop() 自动释放租约
    const rel1 = await httpReq(ctx.port, 'POST', '/api/presence/leases/release', {
      channelId: 'qq_onebot',
      runtime: 'rust_connector',
      instanceId: 'rust-inst-1',
      leaseEpoch: acq1.json.leaseEpoch,
      leaseHandle: acq1.json.leaseHandle,
    }, { token: ctx.token });
    assert.equal(rel1.status, 200);

    const ingressAllowed = createEventsIngress({
      config: {
        dataDir: ctx.dataDir,
        quiet: true,
        events: {
          ingress: {
            mode: 'direct-ws',
            onebot: { wsUrl: 'ws://127.0.0.1:39999/', channelId: 'qq_onebot' },
          },
        },
      },
      presenceLeaseManager: sharedLeaseMgr,
      transport: fakeTransport,
    });
    ingressAllowed.start();
    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.equal(wsConnectCount, 1, 'Core direct-ws should acquire lease and connect once rust_connector releases');
    assert.equal(ingressAllowed.status().directWsLease.runtime, 'core_direct_ws');
    ingressAllowed.stop('test-done', { finalSnapshot: false });
    const afterStopLease = sharedLeaseMgr.getLease('qq_onebot');
    assert.equal(afterStopLease.state, 'released');

    // 2h. GET /api/presence/outbox 与既有 /api/aurabot/status 完整兼容
    const outboxRes = await httpReq(ctx.port, 'GET', '/api/presence/outbox', null, { token: ctx.token });
    assert.equal(outboxRes.status, 200);
    assert.equal(typeof outboxRes.json.counts.queued, 'number');

    const legacyAbStatus = await httpReq(ctx.port, 'GET', '/api/aurabot/status', null, { token: ctx.token });
    assert.equal(legacyAbStatus.status, 200);
    assert.equal(legacyAbStatus.json.ready, true);
  } finally {
    await ctx.close();
  }
});

// ============================================================================
// 3. Wave 8 P0-06 & Wave 10 P1 #3：严禁向非回环 LAN 页面响应注入 window.__SOUL_TOKEN
// ============================================================================
test('3. Non-loopback LAN requests to /events, /aurabot, /settings, and / NEVER receive window.__SOUL_TOKEN', async () => {
  const ctx = await bootServer({
    bindHost: '0.0.0.0',
    allowedHosts: ['192.168.1.50'],
  });
  try {
    for (const pagePath of ['/', '/events', '/aurabot', '/settings']) {
      const lanRes = await dispatchSyntheticRequest(ctx.srv, {
        method: 'GET',
        url: pagePath,
        remoteAddress: '192.168.1.88',
        headers: { host: `192.168.1.50:${ctx.port}` },
      });
      assert.equal(lanRes.status, 200, `LAN GET ${pagePath} should render HTML`);
      assert.doesNotMatch(
        lanRes.text,
        /window\.__SOUL_TOKEN\s*=(?!=)/,
        `LAN response for ${pagePath} must NEVER inject window.__SOUL_TOKEN assignment`,
      );
      if (pagePath !== '/') {
        assert.ok(!lanRes.text.includes('window.__SOUL_TOKEN'), `LAN response for ${pagePath} must NEVER contain window.__SOUL_TOKEN`);
      }
      assert.ok(!lanRes.text.includes(ctx.token), `LAN response for ${pagePath} must NEVER contain raw host token`);

      const localRes = await httpReq(ctx.port, 'GET', pagePath);
      assert.equal(localRes.status, 200, `Loopback GET ${pagePath} should succeed`);
    }
  } finally {
    await ctx.close();
  }
});

// ============================================================================
// 4. Wave 9 R1：audit + package/download/re-import 闭环 + ThemeSnapshot 完整摘要字段
// ============================================================================
test('4. Wave 9 Themes API R1: POST /api/themes/audit, POST /api/themes/package -> GET /api/themes/package/:packageId -> POST /api/themes/import, and ThemeSnapshot digests', async () => {
  const ctx = await bootServer();
  try {
    const validTheme = makeValidV11Theme('mount-valid-v11');

    // 4a. 鉴权 / Origin / 只读门禁
    const unauthAudit = await httpReq(ctx.port, 'POST', '/api/themes/audit', { manifest: validTheme });
    assert.equal(unauthAudit.status, 401);

    const badOriginAudit = await httpReq(ctx.port, 'POST', '/api/themes/audit', { manifest: validTheme }, {
      token: ctx.token,
      headers: { Origin: 'https://attacker.invalid' },
    });
    assert.equal(badOriginAudit.status, 403);

    await withReadonlyEnv(async () => {
      const roAudit = await httpReq(ctx.port, 'POST', '/api/themes/audit', { manifest: validTheme }, { token: ctx.token });
      assert.equal(roAudit.status, 403);
      assert.equal(roAudit.json.code, 'SOUL_READONLY');
    });

    // 4b. 合法通过、低对比阻断、XSS SVG 阻断
    const passRes = await httpReq(ctx.port, 'POST', '/api/themes/audit', {
      manifest: validTheme,
      profile: 'community',
    }, { token: ctx.token });
    assert.equal(passRes.status, 200);
    assert.equal(passRes.json.ok, true);

    const lowContrastTheme = makeValidV11Theme('mount-low-contrast');
    lowContrastTheme.tokens.text.primary = '#121828';
    lowContrastTheme.tokens.text.secondary = '#141B2D';
    const lowRes = await httpReq(ctx.port, 'POST', '/api/themes/audit', {
      manifest: lowContrastTheme,
      profile: 'community',
    }, { token: ctx.token });
    assert.equal(lowRes.status, 200);
    assert.equal(lowRes.json.ok, false);

    const xssTheme = makeValidV11Theme('mount-xss-svg');
    const maliciousSvg = '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script><rect width="10" height="10"/></svg>';
    xssTheme.iconOverrides = {
      send: 'data:image/svg+xml;base64,' + Buffer.from(maliciousSvg, 'utf8').toString('base64'),
    };
    const xssRes = await httpReq(ctx.port, 'POST', '/api/themes/audit', {
      manifest: xssTheme,
      profile: 'community',
    }, { token: ctx.token });
    assert.equal(xssRes.status, 200);
    assert.equal(xssRes.json.ok, false);

    // 4c. POST /api/themes/package -> 完整 package + 64-hex sha256 + GET /api/themes/package/:packageId 下载 -> POST /api/themes/import 再导入
    const pkgRes = await httpReq(ctx.port, 'POST', '/api/themes/package', {
      manifest: validTheme,
      protocol: '1.1',
    }, { token: ctx.token });
    assert.equal(pkgRes.status, 200, pkgRes.text);
    assert.equal(pkgRes.json.ok, true);
    assert.equal(pkgRes.json.package.schema, SOULTHEME_SCHEMA_V11);
    assert.match(pkgRes.json.sha256, /^[0-9a-f]{64}$/);
    assert.match(pkgRes.json.downloadUrl, /^\/api\/themes\/package\/[^/]+$/);

    const dlRes = await httpReq(ctx.port, 'GET', pkgRes.json.downloadUrl);
    assert.equal(dlRes.status, 200, dlRes.text);
    assert.equal(dlRes.json.schema, SOULTHEME_SCHEMA_V11);
    assert.equal(dlRes.json.sha256, pkgRes.json.sha256);

    const reImportRes = await httpReq(ctx.port, 'POST', '/api/themes/import', {
      ...dlRes.json,
      requireAuditPass: true,
    }, { token: ctx.token });
    assert.equal(reImportRes.status, 200, reImportRes.text);
    assert.equal(reImportRes.json.ok, true);
    assert.equal(reImportRes.json.id, validTheme.id);

    // 4d. GET /api/themes/runtime/:id 返回含 revision / manifestDigest / assetDigest / digest 的 ThemeSnapshot
    const runtimeRes = await httpReq(ctx.port, 'GET', '/api/themes/runtime/abyssal-biolume');
    assert.equal(runtimeRes.status, 200);
    assert.equal(runtimeRes.json.ok, true);
    const snap = runtimeRes.json.snapshot;
    assert.equal(snap.schema, THEME_SNAPSHOT_SCHEMA);
    assert.equal(snap.activeThemeId, 'abyssal-biolume');
    assert.equal(Number.isInteger(snap.revision) && snap.revision >= 1, true);
    assert.match(snap.manifestDigest, /^[0-9a-f]{64}$/);
    assert.match(snap.assetDigest, /^[0-9a-f]{64}$/);
    assert.match(snap.digest, /^[0-9a-f]{64}$/);
  } finally {
    await ctx.close();
  }
});

// ============================================================================
// 5. Wave 10 R1：无执行器 503、带完整 QA 证据执行器 202/轮询/取消、敏感读接口 401 & 拒 ?token=
// ============================================================================
test('5. Wave 10 Live2D & Pet API R1: 503 when unconfigured, 202 + poll + cancel with verified QA executor, strict header auth & query-token rejection', async () => {
  // 5a. 默认未注入 importExecutor 时，POST /api/live2d/import 严格返回 503 IMPORT_EXECUTOR_UNAVAILABLE
  const defaultCtx = await bootServer();
  try {
    const noExecRes = await httpReq(defaultCtx.port, 'POST', '/api/live2d/import', {
      sourceType: 'creative_studio',
      modelName: 'No Executor Avatar',
    }, { token: defaultCtx.token });
    assert.equal(noExecRes.status, 503, noExecRes.text);
    assert.equal(noExecRes.json.code, 'IMPORT_EXECUTOR_UNAVAILABLE');

    // GET /api/live2d/runtime-status 强制 header 鉴权并拒绝 ?token=
    const rtUnauth = await httpReq(defaultCtx.port, 'GET', '/api/live2d/runtime-status');
    assert.equal(rtUnauth.status, 401);

    const rtQueryTok = await httpReq(
      defaultCtx.port,
      'GET',
      `/api/live2d/runtime-status?token=${encodeURIComponent(defaultCtx.token)}`,
    );
    assert.equal(rtQueryTok.status, 401);
    assert.equal(rtQueryTok.json.code, 'QUERY_TOKEN_FORBIDDEN');

    const rtAuthOk = await httpReq(defaultCtx.port, 'GET', '/api/live2d/runtime-status', null, { token: defaultCtx.token });
    assert.equal(rtAuthOk.status, 200);
    assert.equal(rtAuthOk.json.ok, true);
    assert.equal(rtAuthOk.json.schema, LIVE2D_PET_CONFIG_SCHEMA);
    assert.equal(rtAuthOk.json.actualFps, null, 'Without desktop live telemetry, actualFps must honestly be null');
    assert.equal(rtAuthOk.json.importExecutorAvailable, false);
  } finally {
    await defaultCtx.close();
  }

  // 5b. 注入真实带完整 QA 证据的 importExecutor -> 202 + 轮询 + 取消 + 敏感读鉴权 + 写配置门禁
  let releaseSecondJob = null;
  let callIndex = 0;
  const customCtrl = createLive2dPetController({
    importExecutor: async (_req, { signal }) => {
      callIndex += 1;
      if (callIndex === 1) {
        await new Promise((resolve) => setTimeout(resolve, 15));
        return makeValidLive2dQaEvidence('e2e1');
      }
      return await new Promise((resolve) => {
        const onAbort = () => resolve(makeValidLive2dQaEvidence('aborted'));
        signal.addEventListener('abort', onAbort, { once: true });
        releaseSecondJob = () => {
          signal.removeEventListener('abort', onAbort);
          resolve(makeValidLive2dQaEvidence('e2e2'));
        };
      });
    },
  });

  const ctx = await bootServer({ live2dPetController: customCtrl });
  try {
    // GET config & models
    const cfgRes = await httpReq(ctx.port, 'GET', '/api/live2d/config');
    assert.equal(cfgRes.status, 200);
    assert.equal(cfgRes.json.schema, LIVE2D_PET_CONFIG_SCHEMA);

    const modelsRes = await httpReq(ctx.port, 'GET', '/api/live2d/models');
    assert.equal(modelsRes.status, 200);
    assert.ok(modelsRes.json.models.length >= 2);

    // 写接口门禁（未鉴权 401、?token= 401、错端口 Origin 403、只读 403）
    assert.equal((await httpReq(ctx.port, 'PUT', '/api/live2d/config', { power: { tier: 'eco_15' } })).status, 401);
    const putQTok = await httpReq(
      ctx.port,
      'PUT',
      `/api/live2d/config?token=${encodeURIComponent(ctx.token)}`,
      { power: { tier: 'eco_15' } },
    );
    assert.equal(putQTok.status, 401);
    assert.equal(putQTok.json.code, 'QUERY_TOKEN_FORBIDDEN');

    const badPortOrigin = await httpReq(ctx.port, 'PUT', '/api/live2d/config', { power: { tier: 'eco_15' } }, {
      token: ctx.token,
      headers: { Origin: `http://127.0.0.1:${ctx.port + 1}` },
    });
    assert.equal(badPortOrigin.status, 403);
    assert.equal(badPortOrigin.json.code, 'FORBIDDEN_ORIGIN');

    await withReadonlyEnv(async () => {
      const roPut = await httpReq(ctx.port, 'PUT', '/api/live2d/config', { power: { tier: 'eco_15' } }, { token: ctx.token });
      assert.equal(roPut.status, 403);
      assert.equal(roPut.json.code, 'SOUL_READONLY');
    });

    // POST /api/live2d/import -> 202 Accepted
    const imp1 = await httpReq(ctx.port, 'POST', '/api/live2d/import', {
      sourceType: 'creative_studio',
      modelName: 'Verified E2E Avatar',
      targetCarrier: 'soulrig_v5',
    }, { token: ctx.token });
    assert.equal(imp1.status, 202, imp1.text);
    assert.equal(imp1.json.accepted, true);
    const jobId1 = imp1.json.jobId;

    // GET /api/live2d/import/:jobId 强制 header auth 且拒绝 ?token=
    assert.equal((await httpReq(ctx.port, 'GET', `/api/live2d/import/${encodeURIComponent(jobId1)}`)).status, 401);
    const jobQTok = await httpReq(
      ctx.port,
      'GET',
      `/api/live2d/import/${encodeURIComponent(jobId1)}?token=${encodeURIComponent(ctx.token)}`,
    );
    assert.equal(jobQTok.status, 401);
    assert.equal(jobQTok.json.code, 'QUERY_TOKEN_FORBIDDEN');

    let polled = null;
    for (let i = 0; i < 20; i++) {
      const r = await httpReq(ctx.port, 'GET', `/api/live2d/import/${encodeURIComponent(jobId1)}`, null, { token: ctx.token });
      assert.equal(r.status, 200);
      polled = r.json.job;
      if (polled.status === 'completed' || polled.status === 'failed') break;
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    assert.equal(polled.status, 'completed');
    assert.equal(polled.qaSummary.publishable, true);
    assert.ok(polled.resultModelId);

    // 第二个任务测试取消
    const imp2 = await httpReq(ctx.port, 'POST', '/api/live2d/import', {
      sourceType: 'creative_studio',
      modelName: 'Cancellable E2E Avatar',
    }, { token: ctx.token });
    assert.equal(imp2.status, 202);
    const cancelRes = await httpReq(
      ctx.port,
      'POST',
      `/api/live2d/import/${encodeURIComponent(imp2.json.jobId)}/cancel`,
      {},
      { token: ctx.token },
    );
    assert.equal(cancelRes.status, 200);
    assert.equal(cancelRes.json.cancelled, true);
    assert.equal(cancelRes.json.job.status, 'cancelled');
    if (releaseSecondJob) releaseSecondJob();
  } finally {
    customCtrl.dispose();
    await ctx.close();
  }
});

// ============================================================================
// 6. Web 页面挂载点、动态导入防连坐（P2-02）与静态卫生校验
// ============================================================================
test('6. Web pages (/events, /aurabot, /settings) use resilient dynamic import, zero hardcoded hex colors in events/aurabot, and valid ESM syntax', async () => {
  const ctx = await bootServer();
  try {
    for (const modPath of ['/shared/presence-studio.js', '/shared/live2d-pet-panel.js']) {
      const r = await httpReq(ctx.port, 'GET', modPath);
      assert.equal(r.status, 200, `${modPath} should return 200`);
      assert.match(String(r.headers['content-type'] || ''), /javascript/i);
    }

    const evRaw = fs.readFileSync(path.join(WEB_DIR, 'events.html'), 'utf8');
    assert.match(evRaw, /灵犀 · 原生事件与外联中心/);
    assert.match(evRaw, /id="presenceCenterMount"/);
    assert.match(evRaw, /await import\(['"]\/shared\/presence-studio\.js['"]\)/, 'events.html must dynamically import presence-studio.js');
    assert.doesNotMatch(evRaw, /^import\s+.*presence-studio\.js/m, 'events.html must not statically import presence-studio.js at top level');
    assert.match(evRaw, /id="evTabs"/);
    assert.match(evRaw, /id="abStudioMount"/);
    assert.doesNotMatch(evRaw, /#[0-9a-fA-F]{3,8}\b/, 'events.html must not contain hardcoded hex colors');

    const abRaw = fs.readFileSync(path.join(WEB_DIR, 'aurabot.html'), 'utf8');
    assert.match(abRaw, /灵犀 · 原生事件与外联中心/);
    assert.match(abRaw, /id="presenceCenterMount"/);
    assert.match(abRaw, /id="abStandaloneMount"/);
    assert.match(abRaw, /await import\(['"]\/shared\/presence-studio\.js['"]\)/, 'aurabot.html must dynamically import presence-studio.js');
    assert.doesNotMatch(abRaw, /^import\s+.*presence-studio\.js/m, 'aurabot.html must not statically import presence-studio.js at top level');
    assert.doesNotMatch(abRaw, /\.innerHTML\s*=/, 'aurabot.html must not use innerHTML');
    assert.doesNotMatch(abRaw, /#[0-9a-fA-F]{3,8}\b/, 'aurabot.html must not contain hardcoded hex colors');

    const setRes = await httpReq(ctx.port, 'GET', '/settings');
    assert.equal(setRes.status, 200);
    assert.match(setRes.text, /href="#sec-live2d-pet"/);
    assert.match(setRes.text, /id="sec-live2d-pet"/);
    assert.match(setRes.text, /id="live2dPetPanelMount"/);
    assert.match(setRes.text, /\/shared\/live2d-pet-panel\.js/);
    assert.match(setRes.text, /mountLive2dPetPanel/);

    for (const file of ['events.html', 'aurabot.html', 'settings.html']) {
      const html = fs.readFileSync(path.join(WEB_DIR, file), 'utf8');
      const re = /<script\b[^>]*type=['"]?module['"]?[^>]*>([\s\S]*?)<\/script>/gi;
      let m;
      let count = 0;
      while ((m = re.exec(html)) !== null) {
        const code = (m[1] || '').trim();
        if (!code) continue;
        count += 1;
        const tmpDir = makeTmpDir('as-w8910-syntax-');
        const tmpMjs = path.join(tmpDir, 'inline.mjs');
        try {
          fs.writeFileSync(tmpMjs, code, 'utf8');
          execFileSync(process.execPath, ['--check', tmpMjs], { stdio: 'pipe' });
        } finally {
          rmDir(tmpDir);
        }
      }
      assert.ok(count > 0, `${file} should have at least one inline module script`);
    }
  } finally {
    await ctx.close();
  }
});
