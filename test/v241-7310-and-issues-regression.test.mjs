import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';

import { SessionStore } from '../src/session/store.mjs';
import { computeFastHealth, callTool } from '../src/adapters/mcp-tools.mjs';
import { createEchoLive } from '../src/organs/echo-live.mjs';
import { acquireMetaWriteLock, releaseMetaWriteLock, inspectMetaWriteLock } from '../src/db/meta-lock.mjs';
import { createPeerWatchdogPlugin } from '../src/plugins/peer-watchdog-plugin.mjs';
import { createServer } from '../src/web/server.mjs';
import { ControlHub } from '../src/control/hub.mjs';
import { buildHello, applyStateUpdate, deliverAgySession } from '../plugins/agy-agent-soul-bridge/index.mjs';
import { pickHostActivity, normalizeAutonomySessionId } from '../src/organs/autonomy-host.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { openEchoPtr } from '../src/db/echo.mjs';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function startMiniHttpServer(handler) {
  return new Promise((resolve, reject) => {
    const srv = http.createServer((req, res) => {
      Promise.resolve(handler(req, res)).catch((err) => {
        if (!res.headersSent) {
          res.writeHead(500, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: false, error: String(err && err.message || err) }));
        }
      });
    });
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const addr = srv.address();
      resolve({
        port: addr.port,
        baseUrl: `http://127.0.0.1:${addr.port}`,
        close: () => new Promise((r) => srv.close(() => r())),
      });
    });
  });
}

// ============================================================================
// 1. P0-1: soul_health 不再同步遍历 s.load(x.id)，100+ 会话/大文件耗时 < 20ms
// ============================================================================

test('P0-1: soul_health never calls store.load() across 120+ sessions with large frames.jsonl and completes in < 20ms', async () => {
  const dir = makeTmpDir('as-v241-p01-');
  try {
    const store = new SessionStore(dir);
    const bigPayload = 'A'.repeat(64 * 1024);

    // 制造 120 个会话并在前 5 个写入较大的 frames.jsonl
    const createdIds = [];
    for (let i = 0; i < 120; i++) {
      const sid = `sess-perf-${String(i).padStart(4, '0')}`;
      store.create('/tmp/fake-ws', null, { id: sid });
      if (i < 5) {
        store.append(sid, 'user', { text: bigPayload });
        store.append(sid, 'assistant', { text: bigPayload });
      }
      createdIds.push(sid);
    }
    // 预热 listCache 模拟常驻服务，并清空部分会话缓存模拟冷数据
    const listed = store.list({ fresh: true });
    assert.equal(listed.length, 120);

    let loadCalls = 0;
    const origLoad = store.load.bind(store);
    store.load = (...args) => {
      loadCalls += 1;
      throw new Error('soul_health must NOT call store.load(): ' + JSON.stringify(args));
    };

    // (a) Rust kernel 就绪：直接读 kernel status()，零磁盘读取
    const fakeKernel = {
      status() {
        return { ready: true, sessions: 2224, rows: 512000, built: true };
      },
    };
    const t0 = performance.now();
    const hKernel = computeFastHealth(store, { dataDir: dir }, { kernel: fakeKernel });
    const dtKernel = performance.now() - t0;
    assert.equal(loadCalls, 0);
    assert.equal(hKernel.sessions, 2224);
    assert.equal(hKernel.frames, 512000);
    assert.equal(hKernel.framesSource, 'kernel');
    assert.equal(hKernel.dataDir, dir);
    assert.ok(dtKernel < 20, `kernel fast health took ${dtKernel.toFixed(2)}ms (>= 20ms)`);

    // (b) 2,224 个模拟会话（无 kernel，走内存 listCache + cache）：连续采样验证 < 20ms 且零 load()
    const bigStoreMock = {
      listCache: Array.from({ length: 2224 }, (_, idx) => ({ id: `s-${idx}` })),
      cache: new Map(Array.from({ length: 64 }, (_, idx) => [`s-${idx}`, { frames: new Array(10) }])),
      load() {
        loadCalls += 1;
        throw new Error('must never call load()');
      },
    };
    const samples2k = [];
    for (let k = 0; k < 5; k++) {
      const ts0 = performance.now();
      const res2k = computeFastHealth(bigStoreMock, { dataDir: dir }, { kernel: null });
      samples2k.push(performance.now() - ts0);
      assert.equal(res2k.sessions, 2224);
      assert.equal(res2k.frames, 640);
    }
    samples2k.sort((a, b) => a - b);
    assert.ok(samples2k[2] < 20, `2224-session median fast health took ${samples2k[2].toFixed(2)}ms (>= 20ms)`);

    // (c) 无 kernel 时通过 callTool('soul_health') 同样不调用 store.load()，且中位耗时 < 20ms
    const toolSamples = [];
    let parsed = null;
    for (let k = 0; k < 5; k++) {
      const ts1 = performance.now();
      const raw = await callTool('soul_health', {}, { store, cfg: { dataDir: dir }, kernel: null });
      toolSamples.push(performance.now() - ts1);
      parsed = JSON.parse(raw);
    }
    toolSamples.sort((a, b) => a - b);
    assert.equal(loadCalls, 0, 'store.load() must never be invoked by soul_health');
    assert.equal(parsed.sessions, 120);
    assert.ok(parsed.frames >= 10, 'cached frames should still be reported');
    assert.equal(parsed.dataDir, dir);
    assert.ok(toolSamples[2] < 20, `cached fast health median took ${toolSamples[2].toFixed(2)}ms (>= 20ms)`);

    // restore
    store.load = origLoad;
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ============================================================================
// 2. P1-1: echo-live 空源指数退避 + 预检不持写锁 + 源变动立即重置退避
// ============================================================================

test('P1-1: echo-live backs off on empty source (2m->5m->15m->30m), skips without meta lock, and resets immediately on source change', async () => {
  const dir = makeTmpDir('as-v241-p11-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const sourceRoot = path.join(dir, 'dsh-sessions');
  const dataDir = path.join(dir, 'data');
  const scriptPath = path.join(dir, 'mock-echo-sync.mjs');
  const countFile = path.join(dir, 'spawn-count.txt');
  fs.mkdirSync(sourceRoot, { recursive: true });
  fs.mkdirSync(dataDir, { recursive: true });

  const s = openMetaStore({ path: dbPath, mode: 'readwrite' });
  s.migrate();
  s.close();

  // mock sync script: 空目录时交替报 E_NO_SESSIONS / E_UNEXPECTED；出现 .zstd 文件后报 IMPORTED
  fs.writeFileSync(scriptPath, `
import fs from 'node:fs';
import path from 'node:path';
const args = process.argv.slice(2);
const srcRoot = args[args.indexOf('--source-root') + 1];
const receiptFile = args[args.indexOf('--receipt-file') + 1];
const countPath = ${JSON.stringify(countFile)};
const prev = fs.existsSync(countPath) ? Number(fs.readFileSync(countPath, 'utf8').trim()) || 0 : 0;
const cur = prev + 1;
fs.writeFileSync(countPath, String(cur), 'utf8');
const hasFiles = fs.readdirSync(srcRoot).some((n) => n.endsWith('.zstd'));
if (hasFiles) {
  const okRec = { ok: true, code: 'IMPORTED', generation: 1, counts: { words: 5, summaries: 0 }, tail: { bytesRead: 128 } };
  fs.writeFileSync(receiptFile, JSON.stringify(okRec), 'utf8');
  console.log(JSON.stringify(okRec));
  process.exit(0);
}
const code = cur === 1 ? 'E_NO_SESSIONS' : 'E_UNEXPECTED';
const failRec = { ok: false, code, stage: 'manifest', message: 'empty source (no user/assistant rows)' };
fs.writeFileSync(receiptFile, JSON.stringify(failRec), 'utf8');
process.stderr.write(JSON.stringify(failRec) + '\\n');
process.exit(4);
`, 'utf8');

  let now = 1_750_000_000_000;
  let extLock = null;
  try {
    const organ = createEchoLive({
      dataDir,
      dbPath,
      sourceRoot,
      scriptPath,
      syncGraph: false,
      enableWalReceipts: false,
      nowFn: () => now,
      emptyBackoffSec: [120, 300, 900, 1800],
      lockWaitMs: 50,
    });

    // 第 1 次失败 (E_NO_SESSIONS) → 进入 120s (2m) 退避，锁立刻释放
    const r1 = await organ.runOnce('timer');
    assert.equal(r1.ok, false);
    assert.equal(r1.code, 'E_NO_SESSIONS');
    assert.equal(inspectMetaWriteLock(dbPath).locked, false, 'write lock must be released immediately after failure');
    assert.equal(Number(fs.readFileSync(countFile, 'utf8').trim()), 1);

    // 外部占住 meta.sqlite.write.lock，在退避期内调 runOnce('timer') → 必须直接跳过且不尝试拿写锁！
    extLock = await acquireMetaWriteLock(dbPath, 'external-holder', { waitMs: 500 });
    assert.equal(extLock.ok, true);

    now += 60_000; // 仅过 60s < 120s
    const rSkip1 = await organ.runOnce('timer');
    assert.equal(rSkip1.skipped, 'empty-source-backoff');
    assert.equal(rSkip1.lockAcquired, false);
    assert.equal(rSkip1.sourceUnchanged, true);
    assert.equal(rSkip1.backoffSec, 120);
    assert.equal(organ.view().stats.lockSkipped, 0, 'must NOT attempt to acquire meta write lock during empty-source backoff');
    assert.equal(Number(fs.readFileSync(countFile, 'utf8').trim()), 1, 'must NOT spawn child during backoff');

    releaseMetaWriteLock(extLock);
    extLock = null;

    // 推进超过 120s → 第 2 次失败 (E_UNEXPECTED) → 退避升至 300s (5m)
    now += 65_000;
    const r2 = await organ.runOnce('timer');
    assert.equal(r2.ok, false);
    assert.equal(r2.code, 'E_UNEXPECTED');
    assert.equal(Number(fs.readFileSync(countFile, 'utf8').trim()), 2);

    // 退避期 200s < 300s 仍跳过且 backoffSec === 300
    now += 200_000;
    const rSkip2 = await organ.runOnce('timer');
    assert.equal(rSkip2.skipped, 'empty-source-backoff');
    assert.equal(rSkip2.backoffSec, 300);

    // 推进超过 300s → 第 3 次失败 → 900s (15m)
    now += 105_000;
    const r3 = await organ.runOnce('timer');
    assert.equal(r3.ok, false);
    now += 10_000;
    const rSkip3 = await organ.runOnce('timer');
    assert.equal(rSkip3.skipped, 'empty-source-backoff');
    assert.equal(rSkip3.backoffSec, 900);

    // 推进超过 900s → 第 4 次失败 → 1800s (30m)
    now += 900_000;
    const r4 = await organ.runOnce('timer');
    assert.equal(r4.ok, false);
    now += 10_000;
    const rSkip4 = await organ.runOnce('timer');
    assert.equal(rSkip4.skipped, 'empty-source-backoff');
    assert.equal(rSkip4.backoffSec, 1800);

    // 处于 1800s 退避期内，但源目录新增文件 → 立刻重置退避并恢复正常同步！
    fs.writeFileSync(path.join(sourceRoot, 'session.v4.jsonl.zstd'), 'dummy-new-session', 'utf8');
    now += 5_000;
    const rRecovered = await organ.runOnce('timer');
    assert.equal(rRecovered.ok, true);
    assert.equal(rRecovered.code, 'IMPORTED');
    assert.equal(organ.view().stats.emptyBackoffResets, 1);
    assert.equal(organ.view().stats.emptyBackoffFailures, 0);
    assert.equal(inspectMetaWriteLock(dbPath).locked, false);

    organ.stop('test-done');
  } finally {
    if (extLock) { try { releaseMetaWriteLock(extLock); } catch {} }
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ============================================================================
// 3. P1-2: peer-watchdog-plugin 连续同类不可达节流 + 异步追加 + 体积轮转 .1
// ============================================================================

test('P1-2: peer-watchdog throttles repeated unreachable failures (1/5/20/30m), writes asynchronously, and rotates to .1 over size limit', async () => {
  const dir = makeTmpDir('as-v241-p12-');
  try {
    let now = 1_750_100_000_000;
    let currentErr = 'ECONNREFUSED 127.0.0.1:65334';

    const plugin = createPeerWatchdogPlugin({
      dataDir: dir,
      nowFn: () => now,
      config: {
        autoStartTimer: false,
        autoHeal: false,
        failThreshold: 1,
        persistIntervalMs: 30 * 60 * 1000,
        persistMilestones: [1, 5, 20, 100],
        maxLogBytes: 2 * 1024 * 1024,
      },
      probeFn: async () => ({ ok: false, latencyMs: 50, wsConnected: false, error: currentErr }),
    });

    // 连续 25 次每 30 秒探活同一不可达错误
    for (let i = 1; i <= 25; i++) {
      now += 30_000;
      const r = await plugin.probeNow('dsh');
      if (i === 1 || i === 5 || i === 20) {
        assert.equal(r.incident.persisted, true, `failure #${i} should persist`);
      } else {
        assert.equal(r.incident.persisted, false, `failure #${i} should be throttled`);
      }
    }

    const incFile = plugin.files.incidentsFile;
    const propFile = plugin.files.proposalsFile;
    const readLines = (f) => fs.readFileSync(f, 'utf8').trim().split('\n').filter(Boolean);
    assert.equal(readLines(incFile).length, 3, '25 repeated failures should only write milestones 1, 5, 20 (3 lines)');
    assert.equal(readLines(propFile).length, 3, 'proposals should also be throttled to 3 lines');

    // 推进 31 分钟（>= 30m 间隔）→ 再次落盘第 4 条
    now += 31 * 60 * 1000;
    const rInterval = await plugin.probeNow('dsh');
    assert.equal(rInterval.incident.persisted, true);
    assert.equal(rInterval.incident.persistReason, 'interval');
    assert.equal(readLines(incFile).length, 4);

    // 验证体积保护轮转：用小 maxLogBytes=900 触发自动轮转为 .1 备份并重开
    const rotDir = path.join(dir, 'rot');
    const rotPlugin = createPeerWatchdogPlugin({
      dataDir: rotDir,
      nowFn: () => now,
      config: {
        autoStartTimer: false,
        autoHeal: false,
        failThreshold: 1,
        maxLogBytes: 900,
      },
      probeFn: async () => ({ ok: false, latencyMs: 10, wsConnected: false, error: currentErr }),
    });
    for (let k = 1; k <= 6; k++) {
      now += 1000;
      // 每次改变错误签名使其落盘，验证轮转逻辑
      currentErr = `ECONNREFUSED error-variant-${k}-${'X'.repeat(120)}`;
      await rotPlugin.probeNow('dsh');
    }
    await rotPlugin.flushWrites();
    const rotFile = rotPlugin.files.incidentsFile;
    const rotBackup = rotFile + '.1';
    assert.equal(fs.existsSync(rotBackup), true, 'oversized jsonl must rotate to .1 backup');
    assert.equal(fs.existsSync(rotFile), true, 'fresh jsonl must be reopened after rotation');
    assert.ok(fs.statSync(rotFile).size < fs.statSync(rotBackup).size + 900);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ============================================================================
// 4. P1-3: GET /api/sessions 支持 ?limit= 与 ?offset= 分页切片且向后兼容
// ============================================================================

test('P1-3: GET /api/sessions supports ?limit= & ?offset= pagination with total and stays backwards compatible when omitted', async () => {
  const dir = makeTmpDir('as-v241-p13-');
  const prevCache = globalThis.__sessCache;
  const prevCacheAt = globalThis.__sessCacheAt;
  let srv = null;
  try {
    globalThis.__sessCache = null;
    globalThis.__sessCacheAt = 0;

    const store = new SessionStore(dir);
    for (let i = 0; i < 7; i++) {
      store.create('/tmp/fake-ws', null, { id: `sess-page-${i}` });
    }

    const fakeLoop = {
      llm: { ready: () => false, protocol: 'openai', baseUrl: 'http://127.0.0.1:1' },
      running: false,
      view: () => ({}),
    };
    const cfg = {
      host: '127.0.0.1',
      port: 0,
      dataDir: dir,
      workspace: dir,
      quiet: true,
      llm: { model: 'test-model', provider: 'test', providerName: 'Test', apiKeyRef: '', apiKeySource: 'none' },
    };

    srv = createServer({ store, loop: fakeLoop, config: cfg });
    await new Promise((resolve, reject) => {
      srv.once('error', reject);
      srv.listen(0, '127.0.0.1', resolve);
    });
    const port = srv.address().port;
    const baseUrl = `http://127.0.0.1:${port}`;

    // 1) 不传 limit → 100% 保持原行为，返回全部 7 条
    const rAll = await fetch(`${baseUrl}/api/sessions`);
    assert.equal(rAll.status, 200);
    const jAll = await rAll.json();
    assert.equal(Array.isArray(jAll.sessions), true);
    assert.equal(jAll.sessions.length, 7);
    assert.equal(jAll.total, undefined);

    // 2) 传 ?limit=3 → 返回前 3 条 + total=7
    const rPage1 = await fetch(`${baseUrl}/api/sessions?limit=3`);
    assert.equal(rPage1.status, 200);
    const jPage1 = await rPage1.json();
    assert.equal(jPage1.sessions.length, 3);
    assert.equal(jPage1.total, 7);
    assert.equal(jPage1.offset, 0);
    assert.equal(jPage1.limit, 3);
    assert.deepEqual(jPage1.sessions.map((x) => x.id), jAll.sessions.slice(0, 3).map((x) => x.id));

    // 3) 传 ?limit=3&offset=2 → 返回切片 [2..5) + total=7
    const rPage2 = await fetch(`${baseUrl}/api/sessions?limit=3&offset=2`);
    assert.equal(rPage2.status, 200);
    const jPage2 = await rPage2.json();
    assert.equal(jPage2.sessions.length, 3);
    assert.equal(jPage2.total, 7);
    assert.equal(jPage2.offset, 2);
    assert.deepEqual(jPage2.sessions.map((x) => x.id), jAll.sessions.slice(2, 5).map((x) => x.id));

    // 4) 非法 limit（0 / -5 / abc）→ 保持向后兼容返回全量
    for (const bad of ['0', '-5', 'abc']) {
      const rBad = await fetch(`${baseUrl}/api/sessions?limit=${bad}`);
      assert.equal(rBad.status, 200);
      const jBad = await rBad.json();
      assert.equal(jBad.sessions.length, 7);
    }
  } finally {
    if (srv) await new Promise((r) => srv.close(() => r()));
    globalThis.__sessCache = prevCache;
    globalThis.__sessCacheAt = prevCacheAt;
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ============================================================================
// 5. P2: agy-agent-soul-bridge lsReady 诚实能力声明 + 重握手 + 移除 UpdateConversation(prompt)
// ============================================================================

test('P2: agy-agent-soul-bridge honestly declares capabilities on lsReady, re-handshakes on /state flip, and never calls UpdateConversation with prompt', async () => {
  // 5a. lsReady = false 时绝不谎报 'agy-session/deliver': true，放入 stubs
  const rt = { lsAddress: null, csrfToken: null, conversationId: 'conv-1', projectId: 'proj-1', stateVia: 'boot' };
  const helloCold = buildHello(rt);
  assert.equal(helloCold.capabilities['agy-session/deliver'], false);
  assert.equal(helloCold.capabilities.sessionDeliver, false);
  assert.equal(helloCold.caps.includes('agy-session'), false);
  assert.ok(helloCold.meta.stubs.includes('agy-session/deliver'));

  // 接入真实 ControlHub，验证 lsReady=false 时不触发投递失败风暴
  const hub = new ControlHub();
  const sentToServer = [];
  const fakeConn = {
    open: true,
    onmessage: null,
    onclose: null,
    send() {},
    close() { this.open = false; },
  };
  const hostId = hub.attach(fakeConn);
  fakeConn.onmessage(JSON.stringify(helloCold));

  assert.equal(hub.canDo('agy-session', 'deliver').length, 0);
  const coldExec = await hub.exec(hostId, 'agy-session', 'deliver', { message: 'ping' });
  assert.equal(coldExec.ok, false);
  assert.equal(coldExec.unsupported, true);
  assert.equal(coldExec.reason, 'capability_unsupported');
  assert.equal(hub.snapshot()[0].failures, 0, 'honest capability_unsupported must record 0 failures');

  // 5b. /state 收到 LS 地址与 CSRF token 令 lsReady: false -> true，主动重发 hello 能力更新
  const fakeClientWs = {
    open: true,
    send(msg) {
      sentToServer.push(msg);
      fakeConn.onmessage(JSON.stringify(msg));
      return true;
    },
  };
  const updRes = applyStateUpdate(
    { lsAddress: '127.0.0.1:45555', csrfToken: 'test-csrf-token-only', stateVia: 'hook' },
    { runtime: rt, ws: fakeClientWs, wsReady: true, sendState: () => true },
  );
  assert.equal(updRes.lsReady, true);
  assert.equal(updRes.lsReadyChanged, true);
  assert.equal(updRes.helloResent, true);
  assert.equal(sentToServer.length, 1);
  assert.equal(sentToServer[0].type, 'hello');
  assert.equal(sentToServer[0].capabilities['agy-session/deliver'], true);
  assert.equal(sentToServer[0].caps.includes('agy-session'), true);
  assert.deepEqual(sentToServer[0].meta.stubs, []);
  assert.equal(hub.canDo('agy-session', 'deliver').length, 1, 'ControlHub must immediately enable agy-session/deliver after re-hello');

  // 5c. deliverAgySession 绝不再调用 UpdateConversation(prompt)，直接走 CreateConversation
  const rpcCalls = [];
  const resDeliver = await deliverAgySession(
    { sessionId: 'conv-existing-1', projectId: 'proj-1', workspace: '/tmp/ws', message: 'hello via create' },
    {
      runtime: rt,
      callService: async (method, body) => {
        rpcCalls.push({ method, body });
        if (method === 'GetConversation') {
          return { id: 'conv-existing-1', status: 'active', projectId: 'proj-1' };
        }
        if (method === 'CreateConversation') {
          return { id: 'conv-created-99', projectId: body.projectId };
        }
        throw new Error('Unexpected RPC method: ' + method);
      },
      onStateUpdated: () => {},
    },
  );
  assert.equal(resDeliver.ok, true);
  assert.equal(resDeliver.delivered, true);
  assert.equal(resDeliver.method, 'CreateConversation');
  assert.equal(resDeliver.resolvedSessionId, 'conv-created-99');
  assert.equal(rpcCalls.some((c) => c.method === 'UpdateConversation'), false, 'must NEVER call UpdateConversation with prompt');
  assert.equal(rpcCalls.some((c) => c.method === 'CreateConversation'), true);

  // autoHeal=false 同样不调用 UpdateConversation，诚实返回 AGY_DIRECT_DELIVER_UNSUPPORTED
  const rpcCallsNoHeal = [];
  const resNoHeal = await deliverAgySession(
    { sessionId: 'conv-existing-1', message: 'no-heal msg', autoHeal: false },
    {
      runtime: rt,
      callService: async (method) => {
        rpcCallsNoHeal.push(method);
        if (method === 'GetConversation') return { id: 'conv-existing-1', status: 'active', projectId: 'proj-1' };
        throw new Error('Unexpected RPC method: ' + method);
      },
    },
  );
  assert.equal(resNoHeal.ok, false);
  assert.equal(resNoHeal.code, 'AGY_DIRECT_DELIVER_UNSUPPORTED');
  assert.equal(rpcCallsNoHeal.includes('UpdateConversation'), false);
});

// ============================================================================
// 6. Open Issue #43: dsh-agent-soul-bridge files/README + autonomy-host 前缀归一
// ============================================================================

test('Issue #43: dsh-agent-soul-bridge includes soul-watchdog.mjs, README reflects real huanqi/pruner, and autonomy-host normalizes session- prefix', () => {
  // 6a. package.json files[] 包含 soul-watchdog.mjs 且物理文件存在、无重复
  const bridgeRoot = path.join(ROOT, 'plugins', 'dsh-agent-soul-bridge');
  const pkg = JSON.parse(fs.readFileSync(path.join(bridgeRoot, 'package.json'), 'utf8'));
  assert.ok(Array.isArray(pkg.files));
  assert.equal(pkg.files.includes('soul-watchdog.mjs'), true, 'package.json files[] must include soul-watchdog.mjs');
  assert.equal(new Set(pkg.files).size, pkg.files.length, 'package.json files[] must have no duplicates');
  assert.equal(fs.existsSync(path.join(bridgeRoot, 'soul-watchdog.mjs')), true);

  // 6b. README 真实反映 huanqi / pruner 实装状态
  const readme = fs.readFileSync(path.join(bridgeRoot, 'README.md'), 'utf8');
  assert.match(readme, /`huanqi`\s*\|\s*`break-turn`\s*\|\s*\*\*真实现\*\*/);
  assert.match(readme, /`pruner`\s*\|\s*`targeted-cleanup`\s*\|\s*\*\*真实现/);
  assert.match(readme, /`stubCaps` 当前为 `\[\]`/);
  assert.equal(readme.includes('stubCaps` 固定包含 `huanqi` 和 `pruner'), false);

  // 6c. autonomy-host pickHostActivity 对 session- 前缀双向归一化
  assert.equal(normalizeAutonomySessionId('session-abc123'), 'abc123');
  assert.equal(normalizeAutonomySessionId('abc123'), 'abc123');
  assert.equal(normalizeAutonomySessionId('agy-abc123'), 'agy-abc123');

  const now = 1_750_200_000_000;
  const hostBare = [{
    id: 'h1',
    host: 'dsh',
    state: { sessionId: '11112222-3333-4444-5555-666677778888', atMs: now - 5 * 60_000 },
  }];
  const m1 = pickHostActivity(hostBare, 'session-11112222-3333-4444-5555-666677778888', now);
  assert.equal(m1.ok, true, 'session-<uuid> target must match bare <uuid> host state');
  assert.equal(Math.round(m1.minutes), 5);

  const hostPrefixed = [{
    id: 'h2',
    host: 'dsh',
    state: { sessionId: 'session-11112222-3333-4444-5555-666677778888', atMs: now - 3 * 60_000 },
  }];
  const m2 = pickHostActivity(hostPrefixed, '11112222-3333-4444-5555-666677778888', now);
  assert.equal(m2.ok, true, 'bare <uuid> target must match session-<uuid> host state');
  assert.equal(Math.round(m2.minutes), 3);

  // 不同前缀（agy-）不得误匹配
  const mOther = pickHostActivity(hostBare, 'agy-11112222-3333-4444-5555-666677778888', now);
  assert.equal(mOther.ok, false);
});

// ============================================================================
// 7. Open Issue #38: 后端 v4log: 指针回退解析（SessionStore + frame_index + 防穿越 + 受众隔离）
// ============================================================================

test('Issue #38: /api/echo/open & openEchoPtr fall back safely for v4log: pointers with traversal protection and audience isolation', async () => {
  const dir = makeTmpDir('as-v241-i38-');
  const dbPath = path.join(dir, 'meta.sqlite');
  let srv = null;
  let roStore = null;
  try {
    // 初始化空 ECHO 索引库（有 schema v14 表，但 echo_words 无任何行）
    const rw = openMetaStore({ path: dbPath, mode: 'readwrite' });
    rw.migrate();

    // 在 frame_index 插入一条仅存在 frame_index 的 v4log 帧
    const ts = new Date().toISOString();
    rw.db.prepare(
      "INSERT INTO sources (source_id, kind, namespace, authority, raw_path, path_kind, created_at, updated_at) VALUES (?, 'v4-mirror', 'v4log', 'mirror', ?, 'dir', ?, ?)"
    ).run('src-v4-test', path.join(dir, 'sessions'), ts, ts);
    rw.db.prepare(
      'INSERT INTO sessions (source_id, session_id, first_seen_at, last_seen_at) VALUES (?, ?, ?, ?)'
    ).run('src-v4-test', 'sess-fi-only', ts, ts);
    const hash64 = crypto.createHash('sha256').update('frame-index-only-body').digest('hex');
    rw.db.prepare(
      "INSERT INTO frame_index (source_id, session_id, seq, raw_path, frame_ordinal, authority, ptr, snippet, content_hash, indexed_at, type, event_at) VALUES (?, ?, ?, ?, ?, 'mirror', ?, ?, ?, ?, 'assistant', ?)"
    ).run('src-v4-test', 'sess-fi-only', 7, 'sess-fi-only/frames.jsonl', 7, 'v4log:sess-fi-only#seq=7', '来自 frame_index 的回退原文内容', hash64, ts, ts);
    rw.close();

    // 在本地 SessionStore 写入一个未进 echo_words 的会话
    const sessStore = new SessionStore(dir);
    sessStore.create('/tmp/fake-ws', null, { id: 'sess-v4-demo' });
    sessStore.append('sess-v4-demo', 'user', { text: '第一句上文测试消息' });
    sessStore.append('sess-v4-demo', 'assistant', { text: '第二句目标命中原文（Issue #38 回退验证）' });
    sessStore.append('sess-v4-demo', 'user', { text: '第三句下文测试消息' });

    roStore = openMetaStore({ path: dbPath, mode: 'readonly' });

    // (a) 直接测试 openEchoPtr 回退：支持 v4log:<sid>#seq=<n> 与 v4log:<sid>:<n>
    const d1 = openEchoPtr(roStore.db, 'v4log:sess-v4-demo#seq=2', { dataDir: dir, contextRadius: 1 });
    assert.equal(d1.ok, true);
    assert.equal(d1.kind, 'word');
    assert.equal(d1.namespace, 'v4log');
    assert.equal(d1.word.seq, 2);
    assert.match(d1.word.text, /Issue #38 回退验证/);
    assert.equal(d1.context.before.length, 1);
    assert.equal(d1.context.after.length, 1);

    const dShort = openEchoPtr(roStore.db, 'v4log:sess-v4-demo:3', { dataDir: dir });
    assert.equal(dShort.ok, true);
    assert.equal(dShort.ptr, 'v4log:sess-v4-demo#seq=3');
    assert.match(dShort.word.text, /第三句下文/);

    // 受众隔离：非 owner viewer 访问默认 private 会话必须抛 ECHO_ACCESS_DENIED
    assert.throws(
      () => openEchoPtr(roStore.db, 'v4log:sess-v4-demo#seq=2', {
        dataDir: dir,
        viewer: { role: 'group', groupId: '90001' },
      }),
      (err) => err && err.code === 'ECHO_ACCESS_DENIED',
    );

    // (b) HTTP /api/echo/open 端到端测试
    let activeViewer = undefined;
    srv = await startMiniHttpServer((req, res) => handleEchoQueryHttp(req, res, {
      metaDbPath: dbPath,
      dataDir: dir,
      store: sessStore,
      ...(activeViewer !== undefined ? { viewer: activeViewer } : {}),
    }));

    // SessionStore 回退（标准门牌）
    const rStd = await fetch(`${srv.baseUrl}/api/echo/open?ptr=${encodeURIComponent('v4log:sess-v4-demo#seq=2')}&context=1`);
    assert.equal(rStd.status, 200);
    const jStd = await rStd.json();
    assert.equal(jStd.ok, true);
    assert.equal(jStd.kind, 'word');
    assert.equal(jStd.namespace, 'v4log');
    assert.equal(jStd.fallback, 'session_store');
    assert.match(jStd.word.text, /Issue #38 回退验证/);
    assert.equal(jStd.context.before.length, 1);
    assert.equal(jStd.context.after.length, 1);

    // SessionStore 回退（冒号简写 v4log:<sid>:<seq>）
    const rColon = await fetch(`${srv.baseUrl}/api/echo/open?ptr=${encodeURIComponent('v4log:sess-v4-demo:3')}`);
    assert.equal(rColon.status, 200);
    const jColon = await rColon.json();
    assert.equal(jColon.ok, true);
    assert.equal(jColon.ptr, 'v4log:sess-v4-demo#seq=3');
    assert.match(jColon.word.text, /第三句下文/);

    // frame_index 回退（无磁盘文件）
    const rFi = await fetch(`${srv.baseUrl}/api/echo/open?ptr=${encodeURIComponent('v4log:sess-fi-only#seq=7')}`);
    assert.equal(rFi.status, 200);
    const jFi = await rFi.json();
    assert.equal(jFi.ok, true);
    assert.equal(jFi.fallback, 'frame_index');
    assert.match(jFi.word.text, /frame_index 的回退原文/);

    // 路径穿越与非法格式防御 → 400 ECHO_PTR_MALFORMED
    for (const badPtr of ['v4log:../../secret#seq=1', 'v4log:../evil:1', 'v4log:sess-v4-demo#seq=01', 'v4log:a/b#seq=1']) {
      const rBad = await fetch(`${srv.baseUrl}/api/echo/open?ptr=${encodeURIComponent(badPtr)}`);
      assert.equal(rBad.status, 400, `malformed ptr ${badPtr} must return 400`);
      const jBad = await rBad.json();
      assert.equal(jBad.code, 'ECHO_PTR_MALFORMED');
    }

    // 命名空间隔离：log: 绝不回退读取 v4log 本地会话 → 404
    const rLogNs = await fetch(`${srv.baseUrl}/api/echo/open?ptr=${encodeURIComponent('log:sess-v4-demo#seq=2')}`);
    assert.equal(rLogNs.status, 404);
    const jLogNs = await rLogNs.json();
    assert.equal(jLogNs.code, 'ECHO_PTR_NOT_FOUND');

    // HTTP 受众隔离：非 owner 访问私密会话 → 403 ECHO_ACCESS_DENIED
    activeViewer = { role: 'group', groupId: '90001' };
    const rDenied = await fetch(`${srv.baseUrl}/api/echo/open?ptr=${encodeURIComponent('v4log:sess-v4-demo#seq=2')}`);
    assert.equal(rDenied.status, 403);
    const jDenied = await rDenied.json();
    assert.equal(jDenied.code, 'ECHO_ACCESS_DENIED');
  } finally {
    if (srv) await srv.close();
    if (roStore) { try { roStore.close(); } catch {} }
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
