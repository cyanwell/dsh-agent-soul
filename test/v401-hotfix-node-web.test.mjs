// test/v401-hotfix-node-web.test.mjs —— AgentSoul v4.0.1 Node Core & Web 侧 7 项热修回归单测
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { EventEmitter } from 'node:events';

import { createEventsIngress } from '../src/events/index.mjs';
import { createChannelLeaseManager } from '../src/presence/lease.mjs';
import {
  savePresenceConfig,
  migrateLegacyAurabotConfig,
  scanForSecretLeak,
  assertNoSecretLeak,
} from '../src/presence/config.mjs';
import { handleContextApi, setHostScanner, setSessionsDir } from '../src/adapters/context-http.mjs';
import { isFederationPath, isWave7FederationPath } from '../src/federation/http.mjs';
import { createServer, resolveRustAurabotProxyTimeoutMs } from '../src/web/server.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { EventBus } from '../src/events/bus.mjs';
import { Scheduler } from '../src/events/scheduler.mjs';
import { PersonaLayer } from '../src/persona/layer.mjs';
import { Autonomy } from '../src/organs/autonomy.mjs';
import { createAuth } from '../src/web/auth.mjs';
import { mountPresenceCenter } from '../src/web/shared/presence-studio.js';
import { handleAurabotStatus, sanitizeAurabotStatusForHttp } from '../src/adapters/aurabot-http.mjs';

function makeTempDir(prefix = 'as-v401-hotfix-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeFakeDom() {
  class FakeNode {
    constructor(tag) {
      this.tagName = String(tag || 'div').toUpperCase();
      this.className = '';
      this.textContent = '';
      this.type = '';
      this.disabled = false;
      this.dataset = {};
      this.attributes = {};
      this.children = [];
      this.listeners = {};
      this.parentNode = null;
    }
    setAttribute(k, v) {
      const val = String(v);
      this.attributes[k] = val;
      if (k.startsWith('data-')) {
        const camel = k.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase());
        this.dataset[camel] = val;
      }
    }
    getAttribute(k) {
      if (Object.prototype.hasOwnProperty.call(this.attributes, k)) return this.attributes[k];
      if (k.startsWith('data-')) {
        const camel = k.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase());
        if (Object.prototype.hasOwnProperty.call(this.dataset, camel)) return this.dataset[camel];
      }
      return null;
    }
    appendChild(child) {
      if (!child) return child;
      child.parentNode = this;
      this.children.push(child);
      return child;
    }
    removeChild(child) {
      const idx = this.children.indexOf(child);
      if (idx >= 0) this.children.splice(idx, 1);
      if (child) child.parentNode = null;
      return child;
    }
    get firstChild() {
      return this.children[0] || null;
    }
    addEventListener(evt, fn) {
      if (!this.listeners[evt]) this.listeners[evt] = [];
      this.listeners[evt].push(fn);
    }
    findAll(pred, out = []) {
      if (pred(this)) out.push(this);
      for (const c of this.children) c.findAll(pred, out);
      return out;
    }
    findOne(pred) {
      const all = this.findAll(pred);
      return all[0] || null;
    }
    get allText() {
      return [this.textContent, ...this.children.map((c) => c.allText)].filter(Boolean).join(' ');
    }
  }
  const head = new FakeNode('head');
  const doc = {
    head,
    body: new FakeNode('body'),
    createElement: (tag) => new FakeNode(tag),
    getElementById: (id) => head.findOne((n) => n.id === id) || doc.body.findOne((n) => n.id === id),
  };
  const container = new FakeNode('div');
  container.ownerDocument = doc;
  return { doc, container };
}

async function httpReq(port, method, reqPath, body = null, { token = '', headers = {} } = {}) {
  const payload = body == null ? null : Buffer.from(JSON.stringify(body), 'utf8');
  return new Promise((resolve, reject) => {
    const req = http.request({
      host: '127.0.0.1',
      port,
      method,
      path: reqPath,
      headers: {
        Host: `127.0.0.1:${port}`,
        ...(token ? { 'X-Soul-Token': token } : {}),
        ...(payload ? { 'Content-Type': 'application/json', 'Content-Length': payload.length } : {}),
        ...headers,
      },
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { /* non-json */ }
        resolve({ status: res.statusCode, text, json });
      });
    });
    req.on('error', reject);
    if (payload) req.write(payload);
    req.end();
  });
}

async function startTestServer(tmp, extra = {}) {
  const config = {
    host: '127.0.0.1',
    port: 0,
    dataDir: tmp,
    quiet: true,
    events: {
      ingress: {
        mode: 'direct-ws',
        onebot: { channelId: 'qq_onebot', wsUrl: 'ws://127.0.0.1:3001' },
      },
    },
    ...(extra.config || {}),
  };
  const store = new SessionStore(tmp);
  const tools = new ToolRegistry();
  const bus = new EventBus();
  const sched = new Scheduler(bus);
  const persona = new PersonaLayer({ root: tmp });
  const autonomy = new Autonomy({ config, bus, sched, store });
  const loop = {
    activeTurns: () => 0,
    getHistory: () => [],
    stats: () => ({}),
  };
  const auth = createAuth({ dataDir: tmp, log: () => {} });
  const server = createServer({
    store,
    loop,
    tools,
    config,
    bus,
    sched,
    persona,
    autonomy,
    ...extra,
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  return {
    server,
    port,
    token: auth.token,
    close: async () => {
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

// ============================================================================
// 1. P0-3b: preferredOwner === 'rust_connector' 时 core_direct_ws 主动让权不抢租
// ============================================================================
test('1. P0-3b: core_direct_ws yields qq_onebot lease without error when preferredOwner=rust_connector (presence or legacy rustDirectWs)', () => {
  // 1a. presence/config.json 指定 preferredOwner = 'rust_connector'
  const tmp1 = makeTempDir('as-v401-p03b-pres-');
  try {
    const saved = savePresenceConfig({
      dataDir: tmp1,
      patch: {
        enabled: true,
        runtime: { preferredOwner: 'rust_connector' },
        channels: {
          qq_onebot: { id: 'qq_onebot', kind: 'onebot_qq', enabled: true, endpoint: 'ws://127.0.0.1:3001' },
        },
      },
    });
    assert.equal(saved.ok, true);

    const leaseMgr = createChannelLeaseManager({ dataDir: tmp1, persist: true });
    let wsCreated = 0;
    const ingress = createEventsIngress({
      config: {
        dataDir: tmp1,
        quiet: true,
        events: { ingress: { mode: 'direct-ws', onebot: { wsUrl: 'ws://127.0.0.1:3001', channelId: 'qq_onebot' } } },
      },
      env: {},
      presenceLeaseManager: leaseMgr,
      transport: {
        create: () => { wsCreated++; return {}; },
      },
    });
    const res = ingress.start();
    assert.equal(res.started, true);
    assert.equal(wsCreated, 0, 'preferredOwner=rust_connector 时绝不应建立 core direct-ws 连接');
    assert.equal(leaseMgr.getLease('qq_onebot'), null, 'core_direct_ws 主动让权时绝不应抢占 qq_onebot 租约');
    const st = ingress.status();
    assert.equal(st.leaseYield.code, 'PREFERRED_OWNER_RUST_CONNECTOR');
    assert.equal(st.leaseYield.preferredOwner, 'rust_connector');
    assert.equal(st.leaseYield.delegatedTo, 'rust_connector');
    assert.equal(st.startRefusal, undefined);
    ingress.stop('test-done');
  } finally {
    fs.rmSync(tmp1, { recursive: true, force: true });
  }

  // 1b. 无 presence/config.json，仅旧 aurabot/config.json 设置 rustDirectWs: true
  const tmp2 = makeTempDir('as-v401-p03b-legacy-');
  try {
    fs.mkdirSync(path.join(tmp2, 'aurabot'), { recursive: true });
    fs.writeFileSync(path.join(tmp2, 'aurabot', 'config.json'), JSON.stringify({
      enabled: true,
      rustDirectWs: true,
    }), 'utf8');
    const leaseMgr = createChannelLeaseManager({ dataDir: tmp2, persist: true });
    let wsCreated = 0;
    const ingress = createEventsIngress({
      config: {
        dataDir: tmp2,
        quiet: true,
        events: { ingress: { mode: 'direct-ws', onebot: { wsUrl: 'ws://127.0.0.1:3001', channelId: 'qq_onebot' } } },
      },
      env: {},
      presenceLeaseManager: leaseMgr,
      transport: {
        create: () => { wsCreated++; return {}; },
      },
    });
    const res = ingress.start();
    assert.equal(res.started, true);
    assert.equal(wsCreated, 0);
    assert.equal(leaseMgr.getLease('qq_onebot'), null);
    assert.equal(ingress.status().leaseYield.delegatedTo, 'rust_connector');
    ingress.stop('test-done');
  } finally {
    fs.rmSync(tmp2, { recursive: true, force: true });
  }
});

// ============================================================================
// 2. P0-3c: core_direct_ws WS open/close/error 即时 renew + /api/presence/status 切为 running
// ============================================================================
test('2. P0-3c: OneBot WS open/close/error triggers immediate lease renew and /api/presence/status reflects live transportConnected/channelHealth', async () => {
  const tmp = makeTempDir('as-v401-p03c-');
  let ctx = null;
  let ingress = null;
  try {
    savePresenceConfig({
      dataDir: tmp,
      patch: {
        enabled: true,
        runtime: { preferredOwner: 'core_direct_ws' },
        channels: {
          qq_onebot: { id: 'qq_onebot', kind: 'onebot_qq', enabled: true, endpoint: 'ws://127.0.0.1:3001' },
        },
      },
    });

    const leaseMgr = createChannelLeaseManager({ dataDir: tmp, persist: true });
    const sockets = [];
    const transport = {
      create: () => {
        const sock = { close: () => {} };
        sockets.push(sock);
        return sock;
      },
    };
    ingress = createEventsIngress({
      config: {
        dataDir: tmp,
        quiet: true,
        events: { ingress: { mode: 'direct-ws', onebot: { wsUrl: 'ws://127.0.0.1:3001', channelId: 'qq_onebot', maxReconnect: 1, backoffMs: [50000] } } },
      },
      env: {},
      presenceLeaseManager: leaseMgr,
      transport,
    });
    ingress.start();
    // 等 connect() 异步拿到 tokenProvider 并创建 socket
    await new Promise((r) => setTimeout(r, 20));
    assert.equal(sockets.length, 1);

    // 建连前：租约已持有但 transportConnected = false
    assert.equal(leaseMgr.getLease('qq_onebot').transportConnected, false);

    ctx = await startTestServer(tmp, {
      presenceLeaseManager: leaseMgr,
      eventsIngress: ingress,
    });

    // 状态应为 offline（未连通）
    const stBefore = await httpReq(ctx.port, 'GET', '/api/presence/status', null, { token: ctx.token });
    assert.equal(stBefore.status, 200);
    assert.equal(stBefore.json.state, 'offline');

    // WS open -> 立即触发 renew 将 transportConnected 刷为 true，无需等待 10s 心跳
    sockets[0].onopen();
    assert.equal(leaseMgr.getLease('qq_onebot').transportConnected, true);

    const stOpen = await httpReq(ctx.port, 'GET', '/api/presence/status', null, { token: ctx.token });
    assert.equal(stOpen.status, 200);
    assert.equal(stOpen.json.state, 'running');

    // WS close -> 立即触发 renew 将 transportConnected 刷为 false
    sockets[0].onclose({ code: 1006 });
    assert.equal(leaseMgr.getLease('qq_onebot').transportConnected, false);

    const stClosed = await httpReq(ctx.port, 'GET', '/api/presence/status', null, { token: ctx.token });
    assert.equal(stClosed.status, 200);
    assert.equal(stClosed.json.state, 'offline');

    // 释放 core_direct_ws 租约，测试 HTTP POST /api/presence/leases/acquire + renew 写入 transportConnected=true 切为 running
    ingress.stop('switch-to-rust');
    ingress = null;

    const acq = await httpReq(ctx.port, 'POST', '/api/presence/leases/acquire', {
      channelId: 'qq_onebot',
      runtime: 'rust_connector',
      instanceId: 'rust-test-01',
      ttlMs: 30000,
      transportConnected: false,
    }, { token: ctx.token });
    assert.equal(acq.status, 200);
    assert.equal(acq.json.ok, true);
    assert.equal(acq.json.lease.transportConnected, false);

    const stRustWait = await httpReq(ctx.port, 'GET', '/api/presence/status', null, { token: ctx.token });
    assert.equal(stRustWait.json.state, 'offline');

    const ren = await httpReq(ctx.port, 'POST', '/api/presence/leases/renew', {
      channelId: 'qq_onebot',
      runtime: 'rust_connector',
      instanceId: 'rust-test-01',
      leaseEpoch: acq.json.leaseEpoch,
      leaseHandle: acq.json.leaseHandle,
      transportConnected: true,
    }, { token: ctx.token });
    assert.equal(ren.status, 200);
    assert.equal(ren.json.lease.transportConnected, true);

    const stRustLive = await httpReq(ctx.port, 'GET', '/api/presence/status', null, { token: ctx.token });
    assert.equal(stRustLive.status, 200);
    assert.equal(stRustLive.json.state, 'running');
  } finally {
    if (ingress) try { ingress.stop('cleanup'); } catch {}
    if (ctx) await ctx.close();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ============================================================================
// 3. P0-4: /api/huanqi/panel 无外部宿主 sessions 能力时优雅降级返回 200（绝不 500）
// ============================================================================
test('3. P0-4: GET /api/huanqi/panel degrades gracefully to 200 without 500 when no bridge host declares sessions capability', async () => {
  const tmp = makeTempDir('as-v401-p04-');
  const sessionsDir = path.join(tmp, 'sessions');
  fs.mkdirSync(sessionsDir, { recursive: true });

  const invokePanel = async () => {
    let statusCode = 0;
    let rawBody = '';
    const req = { url: '/api/huanqi/panel', method: 'GET' };
    const res = {
      writableEnded: false,
      headersSent: false,
      writeHead(code) { statusCode = code; this.headersSent = true; },
      end(body) { rawBody = String(body || ''); this.writableEnded = true; },
    };
    const handled = await handleContextApi(req, res, { dispatch: {} });
    assert.equal(handled, true);
    return { statusCode, json: JSON.parse(rawBody) };
  };

  try {
    // 3a. 外部扫描器抛无 sessions 能力错误，且原生目录为空 -> 200 degraded=true, scanned=0
    setSessionsDir(sessionsDir);
    setHostScanner(async () => {
      throw new Error('没有宿主声明 sessions 能力（当前仅连接 MCP）');
    });

    const r1 = await invokePanel();
    assert.equal(r1.statusCode, 200);
    assert.equal(r1.json.ok, true);
    assert.equal(r1.json.scanned, 0);
    assert.equal(r1.json.viaBridge, false);
    assert.equal(r1.json.degraded, true);
    assert.ok(String(r1.json.degradedReason || '').includes('sessions'));

    // 3b. 原生会话目录有活跃会话 frames.jsonl -> 降级自动扫描原生会话存储
    const sidDir = path.join(sessionsDir, 'native-sess-01');
    fs.mkdirSync(sidDir, { recursive: true });
    const longReasoning = Array.from({ length: 120 }, (_, i) => `step-${i}-analysis-token-${i * 7}`).join(' ');
    fs.writeFileSync(path.join(sidDir, 'frames.jsonl'), JSON.stringify({
      type: 'assistant',
      reasoning: longReasoning,
      text: 'ok',
    }) + '\n', 'utf8');

    const r2 = await invokePanel();
    assert.equal(r2.statusCode, 200);
    assert.equal(r2.json.ok, true);
    assert.equal(r2.json.viaBridge, false);
    assert.equal(r2.json.degraded, true);
    assert.equal(r2.json.scanned, 1);
    assert.equal(r2.json.judged, 1);
    assert.equal(r2.json.sessions[0].sessionId, 'native-sess-01');
  } finally {
    setHostScanner(null);
    setSessionsDir(null);
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ============================================================================
// 4. P0-5: isWave7FederationPath 精准分流，确保 Wave 7 路由不被截胡且传统联邦路由完好
// ============================================================================
test('4. P0-5: Wave 7 federation coordination routes bypass legacy core-entry intercept while preserving classic federation routes', async () => {
  // 路由分流判定
  assert.equal(isFederationPath('/api/federation/jobs'), true);
  assert.equal(isWave7FederationPath('/api/federation/jobs'), true);
  assert.equal(isWave7FederationPath('/api/federation/jobs/job-123'), true);
  assert.equal(isWave7FederationPath('/api/federation/jobs/job-123/decision'), true);
  assert.equal(isWave7FederationPath('/api/federation/coordination/pause'), true);
  assert.equal(isWave7FederationPath('/api/federation/coordination/status'), true);

  // 传统联邦路由继续走外层
  for (const classic of [
    '/api/federation/peers',
    '/api/federation/send',
    '/api/federation/inbox',
    '/api/federation/reply',
    '/api/federation/topology',
    '/api/federation/ack',
  ]) {
    assert.equal(isFederationPath(classic), true);
    assert.equal(isWave7FederationPath(classic), false);
  }

  // 验证 core-entry.mjs 源码已放行 !isWave7FederationPath(p0)
  const coreSrc = fs.readFileSync(path.resolve('src/core-entry.mjs'), 'utf8');
  assert.ok(coreSrc.includes('isFederationPath(p0) && !isWave7FederationPath(p0)'));

  // 端到端验证 server.mjs 对 /api/federation/jobs 正常返回 200（不再 503）
  const tmp = makeTempDir('as-v401-p05-');
  let ctx = null;
  try {
    ctx = await startTestServer(tmp);
    const jobsRes = await httpReq(ctx.port, 'GET', '/api/federation/jobs', null, { token: ctx.token });
    assert.equal(jobsRes.status, 200);
    assert.equal(jobsRes.json.ok, true);
    assert.ok(Array.isArray(jobsRes.json.jobs));

    // Wave 7 写路由仍严格执行 Origin 校验
    const badOrigin = await httpReq(ctx.port, 'POST', '/api/federation/coordination/pause', { paused: true }, {
      token: ctx.token,
      headers: { Origin: 'http://evil.example.com:9999' },
    });
    assert.equal(badOrigin.status, 403);
    assert.equal(badOrigin.json.code, 'FORBIDDEN_ORIGIN');
  } finally {
    if (ctx) await ctx.close();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ============================================================================
// 5. P0-7: presence-studio.js 默认 askUrl 改为 /api/questions 并兼容 open / pending / items
// ============================================================================
test('5. P0-7: mountPresenceCenter defaults askUrl to /api/questions and consumes open (with pending/items fallback)', async () => {
  const { doc, container } = makeFakeDom();
  const called = [];
  const nowMs = 1_760_000_000_000;

  mountPresenceCenter(container, {
    doc,
    now: () => nowMs,
    apiGet: async (url) => {
      called.push(url);
      if (url === '/api/presence/status') {
        return {
          ok: true,
          state: 'running',
          leases: { items: [{ channelId: 'qq_onebot', state: 'active', active: true, runtime: 'rust_connector', leaseEpoch: 1, expiresAtMs: nowMs + 30000 }] },
          checkedAt: new Date(nowMs - 1000).toISOString(),
        };
      }
      if (url === '/api/presence/events') return { ok: true, items: [] };
      if (url === '/api/presence/outbox') return { ok: true, items: [], counts: { queued: 0, sent: 0, unconfirmed: 0, failed: 0 } };
      if (url === '/api/waker') return { ok: true, views: { act: [] }, counts: { act: 0 } };
      if (url === '/api/questions') {
        return {
          ok: true,
          open: [
            { questionId: 'q-401', question: '是否允许重启测试通道？', sessionId: 'sess-alpha', createdAt: nowMs - 5000 },
          ],
          answered: [],
        };
      }
      return { ok: false, status: 404 };
    },
  });

  await new Promise((r) => setTimeout(r, 20));
  assert.ok(called.includes('/api/questions'), '默认 Ask 端点必须请求 /api/questions');
  assert.equal(called.includes('/api/presence/ask'), false, '不应再默认请求不存在的 /api/presence/ask');

  const askPanel = container.findOne((n) => n.getAttribute('data-panel') === 'ask');
  assert.equal(askPanel.getAttribute('data-source-state'), 'ok');
  const askItems = askPanel.findAll((n) => n.getAttribute('data-role') === 'ask-item');
  assert.equal(askItems.length, 1);
  assert.ok(askItems[0].allText.includes('是否允许重启测试通道？'));
});

// ============================================================================
// 6. P1-1b: Rust SnowLuma 慢接口代理超时放宽到 15000ms，常规查询 8000ms
// ============================================================================
test('6. P1-1b: Rust AuraBot proxy timeout uses 15000ms for slow SnowLuma/TTS routes and 8000ms for regular routes', async () => {
  assert.equal(resolveRustAurabotProxyTimeoutMs('snowluma/start'), 15000);
  assert.equal(resolveRustAurabotProxyTimeoutMs('snowluma/attach'), 15000);
  assert.equal(resolveRustAurabotProxyTimeoutMs('snowluma/stop'), 15000);
  assert.equal(resolveRustAurabotProxyTimeoutMs('tts/test'), 15000);
  assert.equal(resolveRustAurabotProxyTimeoutMs('/snowluma/start?force=1'), 15000);
  assert.equal(resolveRustAurabotProxyTimeoutMs('status'), 8000);
  assert.equal(resolveRustAurabotProxyTimeoutMs('config'), 8000);

  const tmp = makeTempDir('as-v401-p11b-');
  let ctx = null;
  const recordedTimeouts = [];
  try {
    ctx = await startTestServer(tmp, {
      kernel: {
        isReady: () => true,
        aurabotApiWithStatus: async (method, subPath, body, timeoutMs) => {
          recordedTimeouts.push({ method, subPath, timeoutMs });
          return { ok: true, statusCode: 200, body: { ok: true } };
        },
      },
    });
    const rSlow = await httpReq(ctx.port, 'POST', '/api/aurabot/rust/api/snowluma/start', {}, { token: ctx.token });
    assert.equal(rSlow.status, 200);
    const rTts = await httpReq(ctx.port, 'POST', '/api/aurabot/rust/api/tts/test', {}, { token: ctx.token });
    assert.equal(rTts.status, 200);
    const rFast = await httpReq(ctx.port, 'GET', '/api/aurabot/rust/api/config', null, { token: ctx.token });
    assert.equal(rFast.status, 200);

    assert.equal(recordedTimeouts[0].timeoutMs, 15000);
    assert.equal(recordedTimeouts[1].timeoutMs, 15000);
    assert.equal(recordedTimeouts[2].timeoutMs, 8000);
  } finally {
    if (ctx) await ctx.close();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ============================================================================
// 7. P1-2: migrateLegacyAurabotConfig 迁移偏差全面修复
// ============================================================================
test('7. P1-2: migrateLegacyAurabotConfig maps allow.groups/allowedGroups, rustDirectWs, string ownerLevel, and preserves normal URL paths', () => {
  const tmp = makeTempDir('as-v401-p12-');
  try {
    const legacyDir = path.join(tmp, 'aurabot');
    fs.mkdirSync(legacyDir, { recursive: true });
    fs.writeFileSync(path.join(legacyDir, 'config.json'), JSON.stringify({
      enabled: true,
      setupDone: true,
      ownerQQ: '10001',
      botQQ: '10002',
      ownerName: 'DemoOwner',
      ownerLevel: 'full',
      rustDirectWs: true,
      allow: {
        groups: ['700001', '700002'],
      },
      onebot: {
        wsUrl: 'ws://127.0.0.1:3001',
      },
      customProvider: {
        baseUrl: 'https://api2.ssll.asia/v1',
        signedUrl: 'https://user:mockpass@api.example.com/v1/chat?api_key=mock-secret-xyz&model=demo',
        apiKey: 'mock-provider-secret-value',
      },
    }, null, 2), 'utf8');

    const res = migrateLegacyAurabotConfig({ dataDir: tmp });
    assert.equal(res.ok, true);
    assert.equal(res.migrated, true);

    // 1. allow.groups 映射且自动启用 groupPolicy.enabled
    assert.equal(res.config.groupPolicy.enabled, true);
    assert.deepEqual(res.config.groupPolicy.allowGroups, ['700001', '700002']);

    // 2. rustDirectWs === true -> preferredOwner === 'rust_connector'
    assert.equal(res.config.runtime.preferredOwner, 'rust_connector');

    // 3. ownerLevel 字符串枚举 "full" 保留，不再归零为 0
    assert.equal(res.config.ownerLevel, 'full');
    assert.equal(res.publicConfig.ownerLevel, 'full');

    // 4. stripSecretsFromUnknown 保留正常 URL 路径 /v1，仅剔除 userinfo 与敏感 query
    assert.equal(res.config.legacyUnknownFields.customProvider.baseUrl, 'https://api2.ssll.asia/v1');
    assert.equal(res.config.legacyUnknownFields.customProvider.signedUrl, 'https://api.example.com/v1/chat?model=demo');
    assert.deepEqual(res.config.legacyUnknownFields.customProvider.apiKey, { redactedRef: true });
    assertNoSecretLeak(res.publicConfig, 'p12_public');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }

  // 补充校验 allowedGroups 顶层字段映射
  const tmp2 = makeTempDir('as-v401-p12b-');
  try {
    const legacyDir = path.join(tmp2, 'aurabot');
    fs.mkdirSync(legacyDir, { recursive: true });
    fs.writeFileSync(path.join(legacyDir, 'config.json'), JSON.stringify({
      enabled: true,
      allowedGroups: ['800001'],
      ownerLevel: 'admin',
    }), 'utf8');
    const res = migrateLegacyAurabotConfig({ dataDir: tmp2 });
    assert.equal(res.ok, true);
    assert.equal(res.config.groupPolicy.enabled, true);
    assert.deepEqual(res.config.groupPolicy.allowGroups, ['800001']);
    assert.equal(res.config.ownerLevel, 'admin');
  } finally {
    fs.rmSync(tmp2, { recursive: true, force: true });
  }
});

// ============================================================================
// 8. P1-4: GET /api/aurabot 脱敏兼容收口（零路径/零明文QQ/零群名，兼容桌面端结构）
// ============================================================================
test('8. P1-4: GET /api/aurabot redacts absolute paths, plaintext QQ IDs, and chat names while preserving desktop AurabotStatusResponse compatibility', () => {
  const tmp = makeTempDir('as-v401-p14-');
  try {
    fs.writeFileSync(path.join(tmp, 'config.json'), JSON.stringify({
      enabled: true,
      dryRun: false,
      setupDone: true,
      botQQ: '1234567890',
      ownerQQ: '100000002',
      ownerName: 'TestOwner',
      ownerLevel: 'full',
      gateway: 'snowluma',
      workspaceDir: path.join(tmp, 'secret-workspace'),
      snowluma: { httpToken: 'mock-http-token-secret', wsToken: 'mock-ws-token-secret' },
    }), 'utf8');
    fs.writeFileSync(path.join(tmp, 'sessions.json'), JSON.stringify({
      chats: {
        'group:100000003': { title: '私密内部测试群', preset: 'default' },
      },
    }), 'utf8');
    fs.writeFileSync(path.join(tmp, 'mood.json'), JSON.stringify({
      value: 0.72,
      at: 1760000000000,
      reason: '不应外泄的私人心情备注',
      history: [{ value: 0.7 }],
    }), 'utf8');

    let statusCode = 0;
    let rawBody = '';
    const req = { url: '/api/aurabot', method: 'GET' };
    const res = {
      writeHead(code) { statusCode = code; },
      end(body) { rawBody = String(body || ''); },
    };
    const handled = handleAurabotStatus(req, res, {
      dir: tmp,
      runtimeStatus: () => ({ builtin: true, state: 'ready', ready: true, mode: 'rust' }),
    });
    assert.equal(handled, true);
    assert.equal(statusCode, 200);
    const body = JSON.parse(rawBody);

    // 兼容桌面端 AurabotStatusResponse 核心字段
    assert.equal(body.ok, true);
    assert.equal(body.deprecated, true);
    assert.equal(body.canonicalPath, '/api/presence/status');
    assert.equal(body.builtin, true);
    assert.equal(body.state, 'ready');
    assert.equal(body.ready, true);
    assert.equal(body.mode, 'rust');
    assert.equal(body.unconfigured, false);
    assert.equal(body.chats.count, 1);
    assert.equal(body.mood.value, 0.72);
    assert.equal(body.counts.stickers, 0);

    // 严禁泄露绝对路径、明文 QQ 号、凭据、群名与私人备注
    assert.equal(body.dir, undefined);
    assert.equal(body.dataDir, undefined);
    assert.equal(body.configPath, undefined);
    assert.equal(body.config.workspaceDir, undefined);
    assert.equal(body.config.workspaceConfigured, true);
    assert.equal(body.config.botQQ, '12****90');
    assert.equal(body.config.ownerQQ, '10****02');
    assert.equal(body.chats.items, undefined);
    assert.equal(body.mood.reason, undefined);

    for (const forbidden of [tmp, '1234567890', '100000002', 'mock-http-token-secret', 'mock-ws-token-secret', '私密内部测试群', '不应外泄的私人心情备注']) {
      assert.equal(rawBody.includes(forbidden), false, `GET /api/aurabot 绝不能泄露 ${forbidden}`);
    }
    assert.deepEqual(scanForSecretLeak(body), []);

    // 也验证 sanitizeAurabotStatusForHttp 对未配置态脱敏
    const unconf = sanitizeAurabotStatusForHttp({ ok: false, unconfigured: true, error: `missing ${tmp}` });
    assert.equal(unconf.unconfigured, true);
    assert.equal(unconf.state, 'unconfigured');
    assert.equal(unconf.error.includes(tmp), false);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
