import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

import { createServer } from '../src/web/server.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { RunStore } from '../src/harness/run-store.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { checkpointWal, withSqliteBusyRetry } from '../src/db/engine.mjs';
import { createEventLoopGuard } from '../src/util/event-loop-guard.mjs';
import { FRAME } from '../src/session/frame.mjs';

function percentile(sorted, p) {
  if (!sorted.length) return 0;
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return Math.round(sorted[idx] * 100) / 100;
}

function httpReq({ port, method = 'GET', reqPath = '/', headers = {}, body = null, agent = undefined, timeoutMs = 5000 }) {
  return new Promise((resolve, reject) => {
    const t0 = performance.now();
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method,
      agent,
      headers: { Host: `127.0.0.1:${port}`, ...headers },
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const elapsedMs = performance.now() - t0;
        const raw = Buffer.concat(chunks);
        resolve({
          status: res.statusCode,
          headers: res.headers,
          body: raw.toString('utf8'),
          elapsedMs,
        });
      });
    });
    req.setTimeout(timeoutMs, () => {
      req.destroy(new Error(`HTTP timeout after ${timeoutMs}ms on ${method} ${reqPath}`));
    });
    req.on('error', reject);
    if (body !== null && body !== undefined) {
      if (Array.isArray(body)) {
        for (const chunk of body) req.write(chunk);
      } else {
        req.write(body);
      }
    }
    req.end();
  });
}

function makeTestCore(t, { sessionCount = 0, bigSessionBytes = 0, loopTurnImpl = null, webConfig = {} } = {}) {
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v431-core-perf-'));
  t.after(() => {
    try { fs.rmSync(dataDir, { recursive: true, force: true }); } catch { /* ignore */ }
  });

  const store = new SessionStore(dataDir);
  const createdIds = [];
  for (let i = 0; i < sessionCount; i += 1) {
    const h = store.create(dataDir, null, { id: `s_perf_${String(i).padStart(4, '0')}`, title: `性能压测会话 ${i}` });
    createdIds.push(h.id);
    if (i % 10 === 0) {
      store.append(h.id, FRAME.USER, { text: `第 ${i} 条用户消息用于测试列表和检索性能` });
    }
  }

  let bigSessionId = null;
  if (bigSessionBytes > 0) {
    bigSessionId = 's_perf_big_container';
    store.create(dataDir, null, { id: bigSessionId, title: '大容器压测会话' });
    const f = path.join(store.dir(bigSessionId), 'frames.jsonl');
    const chunkText = 'A'.repeat(4000);
    const lines = [];
    let seq = 1;
    let total = 0;
    while (total < bigSessionBytes) {
      const line = JSON.stringify({ seq, t: Date.now(), type: seq % 2 === 1 ? FRAME.USER : FRAME.ASSISTANT, text: `msg-${seq}-${chunkText}` }) + '\n';
      lines.push(line);
      total += Buffer.byteLength(line, 'utf8');
      seq += 1;
    }
    fs.appendFileSync(f, lines.join(''), 'utf8');
    // 清空缓存以真实模拟冷启动或大容器未入内存态
    store.cache.clear();
    store.listCache = null;
  }

  // 写入 sync-state.json 验证 /api/vitals 异步微缓存读取
  fs.writeFileSync(path.join(dataDir, 'sync-state.json'), JSON.stringify({
    at: new Date().toISOString(),
    files: sessionCount,
    frames: sessionCount * 2,
  }), 'utf8');

  const config = {
    host: '127.0.0.1',
    port: 0,
    dataDir,
    workspace: dataDir,
    quiet: true,
    llm: { protocol: 'openai', provider: 'deepseek-official', model: 'deepseek-chat', baseUrl: 'https://api.deepseek.com', apiKey: '' },
    web: { ...webConfig },
    harness: { maxSteps: 20 },
  };
  const tools = new ToolRegistry();
  const llm = new LlmClient(config.llm);
  const loop = new AgentLoop({ store, llm, tools, config });
  if (typeof loopTurnImpl === 'function') {
    loop.turn = loopTurnImpl;
  }
  const harnessRuntime = createHarnessRuntime({
    store,
    loop,
    tools,
    dataDir,
    persistRuns: false,
  });

  const server = createServer({
    store,
    loop,
    tools,
    config,
    llm,
    harnessRuntime,
  });

  t.after(async () => {
    try { harnessRuntime.dispose('test-cleanup'); } catch {}
    try { loop.dispose(); } catch {}
    try { store.closeAll(); } catch {}
    await new Promise((resolve) => {
      try {
        server.close(() => resolve());
        server.closeAllConnections?.();
      } catch { resolve(); }
    });
  });

  return { dataDir, store, config, tools, llm, loop, harnessRuntime, server, createdIds, bigSessionId };
}

function listenServer(server) {
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => resolve(server.address().port));
  });
}

test('1. 繁忙并发负载下 /api/health 与 HEAD /api/health 零超时且 P95/P99 极低延迟，并校验 Keep-Alive 与 EventLoop 指标', async (t) => {
  const { server, store, dataDir, bigSessionId } = makeTestCore(t, {
    sessionCount: 240,
    bigSessionBytes: 6 * 1024 * 1024,
  });
  const port = await listenServer(server);
  const keepAliveAgent = new http.Agent({ keepAlive: true, maxSockets: 32 });
  t.after(() => keepAliveAgent.destroy());

  // 校验 HTTP 连接与长程 SSE 超时治理参数
  assert.ok(server.keepAliveTimeout >= 60_000, `keepAliveTimeout=${server.keepAliveTimeout} should be >= 60s`);
  assert.ok(server.headersTimeout > server.keepAliveTimeout, 'headersTimeout must exceed keepAliveTimeout');
  assert.equal(server.requestTimeout, 0, 'requestTimeout must be 0 so long SSE /api/turn is never killed at 5min');

  // 冷态清空列表缓存，制造并发扫盘 + overview + vitals + 静态文件 + 大容器写入混合繁忙负载
  store.listCache = null;

  const healthGetLatencies = [];
  const healthHeadLatencies = [];
  const serverHandlerGetMs = [];
  const serverHandlerHeadMs = [];
  let healthFailures = 0;

  const healthLoop = (async () => {
    for (let round = 0; round < 40; round += 1) {
      const [g1, g2, h1, h2] = await Promise.all([
        httpReq({ port, method: 'GET', reqPath: '/api/health', agent: keepAliveAgent, timeoutMs: 2000 }),
        httpReq({ port, method: 'GET', reqPath: '/api/health', agent: keepAliveAgent, timeoutMs: 2000 }),
        httpReq({ port, method: 'HEAD', reqPath: '/api/health', agent: keepAliveAgent, timeoutMs: 2000 }),
        httpReq({ port, method: 'HEAD', reqPath: '/api/health', agent: keepAliveAgent, timeoutMs: 2000 }),
      ]);
      for (const r of [g1, g2]) {
        if (r.status !== 200) healthFailures += 1;
        healthGetLatencies.push(r.elapsedMs);
        const hms = Number(r.headers['x-core-health-ms']);
        if (Number.isFinite(hms)) serverHandlerGetMs.push(hms);
      }
      for (const r of [h1, h2]) {
        if (r.status !== 200) healthFailures += 1;
        assert.equal(r.body, '', 'HEAD /api/health must return empty body');
        healthHeadLatencies.push(r.elapsedMs);
        const hms = Number(r.headers['x-core-health-ms']);
        if (Number.isFinite(hms)) serverHandlerHeadMs.push(hms);
      }
      await new Promise((r) => setTimeout(r, 4));
    }
  })();

  // 同时发起多路并发重读、静态资源和大容器写穿负载
  const heavyLoad = Promise.all([
    // 10 路并发 /api/sessions（单飞行 + listAsync 分片让出）
    ...Array.from({ length: 10 }, () =>
      httpReq({ port, reqPath: '/api/sessions?limit=50', agent: keepAliveAgent, timeoutMs: 15000 }).then((r) => {
        assert.equal(r.status, 200);
        const parsed = JSON.parse(r.body);
        assert.ok(Array.isArray(parsed.sessions) && parsed.sessions.length === 50);
      })
    ),
    // 4 路并发 /api/overview（单飞行 + 异步分批 stat）
    ...Array.from({ length: 4 }, () =>
      httpReq({ port, reqPath: '/api/overview', agent: keepAliveAgent, timeoutMs: 15000 }).then((r) => {
        assert.equal(r.status, 200);
        const parsed = JSON.parse(r.body);
        assert.ok(parsed.sessions >= 241);
      })
    ),
    // 10 路并发 /api/vitals（异步微缓存 sync-state.json）
    ...Array.from({ length: 10 }, () =>
      httpReq({ port, reqPath: '/api/vitals', agent: keepAliveAgent, timeoutMs: 10000 }).then((r) => {
        assert.equal(r.status, 200);
        const parsed = JSON.parse(r.body);
        assert.equal(parsed.ok, true);
        assert.equal(parsed.sync.files, 240);
      })
    ),
    // 12 路并发静态资源与页面（异步有界 LRU 热缓存）
    ...Array.from({ length: 4 }, () => httpReq({ port, reqPath: '/chat', agent: keepAliveAgent }).then((r) => assert.equal(r.status, 200))),
    ...Array.from({ length: 4 }, () => httpReq({ port, reqPath: '/aurora.css', agent: keepAliveAgent }).then((r) => assert.equal(r.status, 200))),
    ...Array.from({ length: 4 }, () => httpReq({ port, reqPath: '/aurora.js', agent: keepAliveAgent }).then((r) => assert.equal(r.status, 200))),
    // 穿插 30 帧对 6MB 大容器的轻量尾部追加
    (async () => {
      for (let k = 0; k < 30; k += 1) {
        store.append(bigSessionId, FRAME.USER, { text: `busy-write-${k}` });
        await new Promise((r) => setImmediate(r));
      }
    })(),
  ]);

  await Promise.all([healthLoop, heavyLoad]);

  assert.equal(healthFailures, 0, 'Zero /api/health failures or timeouts allowed under concurrent heavy load');
  const sortedGet = healthGetLatencies.slice().sort((a, b) => a - b);
  const sortedHead = healthHeadLatencies.slice().sort((a, b) => a - b);
  const sortedSrvGet = serverHandlerGetMs.slice().sort((a, b) => a - b);
  const sortedSrvHead = serverHandlerHeadMs.slice().sort((a, b) => a - b);
  const getP50 = percentile(sortedGet, 50);
  const getP95 = percentile(sortedGet, 95);
  const getP99 = percentile(sortedGet, 99);
  const headP50 = percentile(sortedHead, 50);
  const headP95 = percentile(sortedHead, 95);
  const headP99 = percentile(sortedHead, 99);
  const srvGetP95 = percentile(sortedSrvGet, 95);
  const srvGetP99 = percentile(sortedSrvGet, 99);
  const srvHeadP95 = percentile(sortedSrvHead, 95);
  const srvHeadP99 = percentile(sortedSrvHead, 99);

  t.diagnostic(`GET /api/health RTT (n=${sortedGet.length}): p50=${getP50}ms p95=${getP95}ms p99=${getP99}ms max=${Math.round(sortedGet.at(-1) * 100) / 100}ms | serverHandler p95=${srvGetP95}ms p99=${srvGetP99}ms`);
  t.diagnostic(`HEAD /api/health RTT (n=${sortedHead.length}): p50=${headP50}ms p95=${headP95}ms p99=${headP99}ms max=${Math.round(sortedHead.at(-1) * 100) / 100}ms | serverHandler p95=${srvHeadP95}ms p99=${srvHeadP99}ms`);

  // 1) 服务端健康快车道纯处理耗时必须极低（P95 < 10ms，彻底剥离高负载宿主机 OS 偶发调度抢占）
  assert.ok(sortedSrvGet.length === 80 && srvGetP95 < 10, `GET /api/health serverHandler P95=${srvGetP95}ms exceeded 10ms`);
  assert.ok(sortedSrvHead.length === 80 && srvHeadP95 < 5, `HEAD /api/health serverHandler P95=${srvHeadP95}ms exceeded 5ms`);
  // 2) 繁忙混合并发下端到端 RTT 零超时、远低于桌面心跳误判离线阈值（2000ms）
  assert.ok(getP50 < 150, `GET /api/health RTT P50=${getP50}ms too slow under heavy load`);
  assert.ok(getP95 < 600, `GET /api/health RTT P95=${getP95}ms too slow under heavy load`);
  assert.ok(headP95 < 600, `HEAD /api/health RTT P95=${headP95}ms too slow under heavy load`);

  // 校验 GET /api/health 完整响应契约与新增 eventLoop 指标
  const hRes = await httpReq({ port, reqPath: '/api/health?fresh=1', agent: keepAliveAgent });
  assert.equal(hRes.status, 200);
  const hJson = JSON.parse(hRes.body);
  assert.equal(hJson.ok, true);
  assert.equal(hJson.service, 'agent-soul-core');
  assert.ok(hJson.sessions >= 241);
  assert.ok(hJson.eventLoop && hJson.eventLoop.enabled === true);
  assert.equal(typeof hJson.eventLoop.p95Ms, 'number');
  assert.equal(typeof hJson.eventLoop.p99Ms, 'number');
  assert.equal(typeof hJson.eventLoop.busy, 'boolean');
  assert.ok(hJson.dataDirTail.includes(path.basename(dataDir)));
});

test('2. 大容器 POST /api/turn 零整读（走 readHeader）+ SSE 心跳保活（: keepalive）+ 断连中止零泄漏', async (t) => {
  let abortedSignals = 0;
  let storeLoadCalls = 0;
  const { server, store, dataDir, bigSessionId } = makeTestCore(t, {
    bigSessionBytes: 6 * 1024 * 1024,
    webConfig: { sseHeartbeatMs: 250 },
    loopTurnImpl: async (sid, emit, turnOpts) => {
      return await new Promise((resolve) => {
        const timer = setTimeout(() => {
          emit({ kind: 'delta', type: 'text', delta: '已完成长程响应' });
          resolve({ text: '已完成长程响应', steps: 1 });
        }, 700);
        if (turnOpts && turnOpts.signal) {
          turnOpts.signal.addEventListener('abort', () => {
            abortedSignals += 1;
            clearTimeout(timer);
            resolve({ text: '', steps: 0, aborted: true, reason: 'client_disconnected' });
          }, { once: true });
        }
      });
    },
  });

  const origLoad = store.load.bind(store);
  store.load = (...args) => {
    storeLoadCalls += 1;
    return origLoad(...args);
  };

  const port = await listenServer(server);
  const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();

  // 1) 正常长程 SSE：验证收到 : keepalive 注释帧，且 store.load 未被 /api/turn 触发整读 6MB 文件
  const sseBody = JSON.stringify({ sessionId: bigSessionId, text: '测试大容器免整读与 SSE 保活' });
  const [sseRes, probeDuringTurn] = await Promise.all([
    httpReq({
      port,
      method: 'POST',
      reqPath: '/api/turn',
      headers: {
        'Content-Type': 'application/json',
        'X-Soul-Token': token,
      },
      body: sseBody,
      timeoutMs: 5000,
    }),
    new Promise((resolve) => setTimeout(resolve, 150)).then(() =>
      httpReq({ port, reqPath: '/api/health', timeoutMs: 2000 })
    ),
  ]);

  assert.equal(sseRes.status, 200);
  assert.match(String(sseRes.headers['content-type']), /text\/event-stream/i);
  assert.equal(sseRes.headers['x-accel-buffering'], 'no');
  assert.ok(sseRes.body.includes(': keepalive\n\n'), 'Long SSE turn must emit : keepalive heartbeat frames');
  assert.ok(sseRes.body.includes('"kind":"start"'));
  assert.ok(sseRes.body.includes('"kind":"end"'));
  assert.equal(storeLoadCalls, 0, `POST /api/turn must use readHeader() and tail-append instead of store.load(), got ${storeLoadCalls} calls`);
  assert.equal(probeDuringTurn.status, 200);
  const probeSrvMs = Number(probeDuringTurn.headers['x-core-health-ms']);
  assert.ok(Number.isFinite(probeSrvMs) && probeSrvMs < 15, `health handler during SSE turn took ${probeSrvMs}ms`);
  assert.ok(probeDuringTurn.elapsedMs < 500, `health RTT during SSE turn took ${probeDuringTurn.elapsedMs}ms`);

  // 2) 客户端中途主动断连：验证服务端立刻触发 abort 信号且无崩溃
  await new Promise((resolve, reject) => {
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: '/api/turn',
      method: 'POST',
      headers: {
        Host: `127.0.0.1:${port}`,
        'Content-Type': 'application/json',
        'X-Soul-Token': token,
      },
    }, (res) => {
      res.once('data', () => {
        req.destroy();
        resolve();
      });
    });
    req.on('error', () => resolve());
    req.end(JSON.stringify({ sessionId: bigSessionId, text: '测试客户端中途断连清理' }));
  });
  await new Promise((r) => setTimeout(r, 150));
  assert.ok(abortedSignals >= 1, 'Aborting client SSE socket must propagate abort to active turn');
});

test('3. 长程多轮循环下 HarnessRuntime 与 AgentLoop 全部内存缓存有界不泄漏，且保持隔离安全上下文不降权', async (t) => {
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v431-bounds-'));
  t.after(() => fs.rmSync(dataDir, { recursive: true, force: true }));

  const store = new SessionStore(dataDir);
  const tools = new ToolRegistry();
  const llm = new LlmClient({ protocol: 'openai', model: 'mock', apiKey: '' });
  const loop = new AgentLoop({ store, llm, tools, config: { dataDir } });
  loop.turn = async (sid, emit) => {
    emit({ kind: 'cache_telemetry', type: 'cache_telemetry', prefixStable: true, usage: { cacheHitRatio: 0.9 } });
    return { text: `ok:${sid}`, steps: 1 };
  };

  const runtime = createHarnessRuntime({
    store,
    loop,
    tools,
    dataDir,
    persistRuns: false,
  });
  t.after(() => {
    runtime.dispose('test-done');
    loop.dispose();
    store.closeAll();
  });

  // 1) 跑 320 个不同会话回合 + 320 个不同会话 pendingSteer
  for (let i = 0; i < 320; i += 1) {
    const sid = `s_long_${i}`;
    await runtime.runTurn(sid, null, { persistModelConfig: false });
    runtime.steer(`s_steer_${i}`, `steer text ${i}`);
  }

  // 2) 注册 1 个隔离 QQ 会话并派生 240 个子任务（包含隔离祖先子任务与普通子任务）
  await runtime.runTurn('ab-qq-group-999', null, { persistModelConfig: false, channel: 'qq' });
  const isolatedSub = await runtime.spawnSubtask({
    parentSessionId: 'ab-qq-group-999',
    task: '隔离域子任务',
  });
  assert.equal(isolatedSub.ok, true);

  for (let i = 0; i < 240; i += 1) {
    const r = await runtime.spawnSubtask({
      parentSessionId: 's_long_0',
      task: `批量子任务 ${i}`,
    });
    assert.equal(r.ok, true);
  }

  const cs = runtime.getCacheStats();
  assert.ok(cs.subtasks <= cs.limits.subtasks, `subtasks=${cs.subtasks} exceeded ${cs.limits.subtasks}`);
  assert.ok(cs.sessionTelemetry <= cs.limits.sessionTelemetry, `sessionTelemetry=${cs.sessionTelemetry} exceeded ${cs.limits.sessionTelemetry}`);
  assert.ok(cs.sessionPermissionGrants <= cs.limits.sessionPermissionGrants, `sessionPermissionGrants=${cs.sessionPermissionGrants} exceeded ${cs.limits.sessionPermissionGrants}`);
  assert.ok(cs.pendingSteers <= cs.limits.pendingSteerSessions, `pendingSteers=${cs.pendingSteers} exceeded ${cs.limits.pendingSteerSessions}`);
  assert.ok(cs.sessionToolViews <= cs.limits.sessionToolViews, `sessionToolViews=${cs.sessionToolViews} exceeded ${cs.limits.sessionToolViews}`);

  // 验证单会话 pendingSteer 队列自身也有界
  for (let j = 0; j < 140; j += 1) {
    runtime.steer('s_steer_burst', `burst-${j}`);
  }
  const drainedBurst = runtime.consumeSteers('s_steer_burst');
  assert.equal(drainedBurst.length, 100, 'Per-session pendingSteers must cap at 100 items');

  // 验证隔离安全上下文经过 240+ 子任务淘汰后依然严格保留，2跳孙子会话仍处于 social_isolated 域
  const grandchild = await runtime.spawnSubtask({
    parentSessionId: isolatedSub.sessionId,
    task: '二跳孙子任务检验隔离不降权',
  });
  assert.equal(grandchild.ok, true);
  // 校验隔离域子任务的 runTurn 安全上下文绝未被洗白（通过执行 soul_cua_status 检验被物理拦截）
  tools.register({
    name: 'soul_cua_status',
    description: 'mock cua status',
    parameters: { type: 'object', properties: {} },
    handler: async () => ({ ok: true }),
  });
  let observedToolResult = null;
  loop.turn = async (sid, _emit, turnOpts) => {
    observedToolResult = await turnOpts.tools.execute('soul_cua_status', {}, { sessionId: sid });
    return { text: 'checked', steps: 1 };
  };
  await runtime.runTurn(grandchild.sessionId, null, { persistModelConfig: false });
  assert.equal(observedToolResult?.denied, true);
  assert.equal(observedToolResult?.code, 'CUA_SOCIAL_DOMAIN_DENIED');

  // 3) AgentLoop 600 次不同会话配置写入，验证 LRU 封顶生效
  for (let i = 0; i < 600; i += 1) {
    loop.setSessionModelConfig(`s_loop_${i}`, { model: 'deepseek-chat' });
  }
  assert.ok(loop.__sessionModelConfigs.size <= loop.__maxSessionModelConfigs, `AgentLoop __sessionModelConfigs=${loop.__sessionModelConfigs.size}`);
});

test('4. SessionStore 写穿一致性、overlay 微缓存、readHeader 与 cache 淘汰边界', async (t) => {
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v431-store-'));
  t.after(() => fs.rmSync(dataDir, { recursive: true, force: true }));

  const store = new SessionStore(dataDir);
  t.after(() => store.closeAll());

  // 批量创建 90 个会话，验证 cache 严格受 maxCache(64) 限制
  for (let i = 0; i < 90; i += 1) {
    store.create(dataDir, null, { id: `s_cap_${i}`, title: `会话 ${i}` });
  }
  assert.ok(store.cache.size <= store.maxCache, `store.cache.size=${store.cache.size} should be <= ${store.maxCache}`);

  // 异步分片列表预热
  const guard = createEventLoopGuard();
  t.after(() => guard.stop());
  const list1 = await store.listAsync({ eventLoopGuard: guard });
  assert.equal(list1.length, 90);
  const cachedListRef = store.listCache;

  // 对靠后会话 append，验证 listCache 原地写穿更新（不置 null、更新 bytes/mtime 并置顶）
  const targetId = list1[list1.length - 1].id;
  const bytesBefore = list1[list1.length - 1].bytes;
  store.append(targetId, FRAME.USER, { text: '写穿一致性验证消息' });
  assert.equal(store.listCache, cachedListRef, 'append() on existing session should update listCache in-place without invalidating whole cache');
  assert.equal(store.listCache[0].id, targetId, 'recently appended session should move to top of listCache');
  assert.ok(store.listCache[0].bytes > bytesBefore, 'listCache bytes must reflect appended frame');

  // updateSessionMeta 写穿立即生效
  store.updateSessionMeta(targetId, { title: '重命名后的标题', pinned: true });
  const enriched = store.enrichSessions(await store.listAsync({ eventLoopGuard: guard }));
  assert.equal(enriched[0].id, targetId);
  assert.equal(enriched[0].title, '重命名后的标题');
  assert.equal(enriched[0].pinned, true);

  // readHeader 只读首行，不存在返回 null
  const hdr = store.readHeader(targetId);
  assert.ok(hdr && hdr.header && hdr.header.id === targetId);
  assert.equal(store.readHeader('s_not_exists_xyz'), null);
});

test('5. SQLite WAL 长程写入防锁库、journal_size_limit、自动/退出 PASSIVE checkpoint 与只读零写盘', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v431-wal-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));

  const runDbPath = path.join(dir, 'runs.sqlite');
  const rs = new RunStore({ dbPath: runDbPath, checkpointEveryWrites: 40 });
  assert.equal(rs.pragmaInfo.journalMode.toLowerCase(), 'wal');
  assert.equal(rs.pragmaInfo.journalSizeLimit, 67108864);

  // 连续 100 次写事务 + 并发读取，验证零 SQLITE_BUSY 与自动 checkpoint
  for (let i = 0; i < 100; i += 1) {
    const runId = `run_${i}`;
    rs.createRun({ runId, sessionId: `s_${i % 10}`, goal: `goal-${i}` });
    rs.appendEvent(runId, 'step.tick', { i });
    const got = rs.getRun(runId);
    assert.equal(got.runId, runId);
  }
  const cpRes = rs.checkpointWal({ mode: 'PASSIVE' });
  assert.equal(cpRes.ok, true);
  assert.equal(cpRes.skipped, false);
  rs.close();

  // MetaStore 可写与只读 WAL checkpoint 守卫校验
  const metaPath = path.join(dir, 'meta.sqlite');
  const rw = openMetaStore({ path: metaPath, mode: 'readwrite', migrateOnOpen: true });
  const rwCp = rw.checkpointWal();
  assert.equal(rwCp.ok, true);
  assert.equal(rwCp.skipped, false);
  rw.close();

  const ro = openMetaStore({ path: metaPath, mode: 'readonly' });
  const roCp = ro.checkpointWal();
  assert.equal(roCp.ok, true);
  assert.equal(roCp.skipped, true);
  assert.equal(roCp.reason, 'readonly');
  assert.equal(checkpointWal(ro.db).skipped, true);
  ro.close();

  // withSqliteBusyRetry 瞬时锁冲突退避恢复验证
  let attempts = 0;
  const retried = await withSqliteBusyRetry(async () => {
    attempts += 1;
    if (attempts < 3) {
      const err = new Error('SQLITE_BUSY: database is locked');
      err.code = 'SQLITE_BUSY';
      throw err;
    }
    return 'recovered';
  }, { maxRetries: 3, baseDelayMs: 5 });
  assert.equal(retried, 'recovered');
  assert.equal(attempts, 3);
});

test('6. 安全门禁零退化与多字节 UTF-8 分片请求体无乱码解析', async (t) => {
  const { server, dataDir } = makeTestCore(t);
  const port = await listenServer(server);
  const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();

  // 1) 非法 Host 头在 /api/health 快车道上依然被 421 Misdirected Request 拒绝（DNS Rebinding 门禁不变）
  const badHost = await httpReq({
    port,
    reqPath: '/api/health',
    headers: { Host: 'evil.example.com:7310' },
  });
  assert.equal(badHost.status, 421);

  // 2) 未带 X-Soul-Token 调写接口仍被 401 拒绝
  const unauth = await httpReq({
    port,
    method: 'POST',
    reqPath: '/api/sessions',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ title: '未鉴权' }),
  });
  assert.equal(unauth.status, 401);

  // 3) 故意把多字节中文 UTF-8 字符从字节中间切开分片发送，验证新 Buffer.concat 版 readBody 无乱码
  const fullBuf = Buffer.from(JSON.stringify({ title: '灵枢中文多字节分片校验🚀✨' }), 'utf8');
  const splitAt = fullBuf.indexOf(Buffer.from('灵枢', 'utf8')) + 1; // 故意在 3 字节汉字中间截断！
  const chunkedRes = await httpReq({
    port,
    method: 'POST',
    reqPath: '/api/sessions',
    headers: {
      'Content-Type': 'application/json',
      'X-Soul-Token': token,
    },
    body: [fullBuf.subarray(0, splitAt), fullBuf.subarray(splitAt)],
  });
  assert.equal(chunkedRes.status, 200);
  const parsed = JSON.parse(chunkedRes.body);
  assert.equal(parsed.ok, true);
  assert.equal(parsed.session.title, '灵枢中文多字节分片校验🚀✨');
});
