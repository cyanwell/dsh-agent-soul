import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import { createFederationMesh } from '../src/federation/mesh.mjs';
import { createSessionRouter } from '../src/federation/session-router.mjs';
import { isFederationPath, handleFederationApi } from '../src/federation/http.mjs';
import { handleFederationMcpTool } from '../src/federation/mcp-tools.mjs';
import { deliverAgySession, handleExec as handleAgyExec } from '../plugins/agy-agent-soul-bridge/index.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { openMetaStore, buildSearchText } from '../src/db/index.mjs';
import { ensureGraphSchema } from '../src/db/echo-graph.mjs';
import { createEchoGraphHmmTracker } from '../src/db/echo-graph-hmm.mjs';
import { createHmmActiveDispatcher } from '../src/organs/hmm-active-dispatcher.mjs';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';

const sha256 = (text) => createHash('sha256').update(String(text), 'utf8').digest('hex');

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function startHttpServer(handler) {
  return new Promise((resolve) => {
    const server = http.createServer(handler);
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      resolve({
        server,
        port: addr.port,
        address: `127.0.0.1:${addr.port}`,
        baseUrl: `http://127.0.0.1:${addr.port}`,
        close: () => new Promise((r) => server.close(() => r())),
      });
    });
  });
}

function readJson(req) {
  return new Promise((resolve) => {
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => {
      try { resolve(JSON.parse(Buffer.concat(chunks).toString('utf8') || '{}')); }
      catch { resolve({}); }
    });
  });
}

/**
 * 构造隔离的双话题真实 meta.sqlite + echo-graph.db 测试固件（仅存于 os.tmpdir()）。
 */
function buildTwoTopicDbFixture(rootDir) {
  const metaDbPath = path.join(rootDir, 'meta.sqlite');
  const graphDbPath = path.join(rootDir, 'echo-graph.db');
  const sid = 'echo-synth-v16-001';
  const baseTime = Date.parse('2026-12-01T08:00:00.000Z');

  const words = [
    { wordOrd: 0, session: 'session-silicone-lab', seq: 1, t: new Date(baseTime + 1000).toISOString(), text: '硅胶发泡工艺第一步：设定辊压间隙为 1.2mm，保持混炼辊压压力平稳。' },
    { wordOrd: 1, session: 'session-silicone-lab', seq: 2, t: new Date(baseTime + 2000).toISOString(), text: '辊压后抽检邵氏硬度，当前批次硬度偏高达 48A，需要排查硫化曲线。' },
    { wordOrd: 2, session: 'session-silicone-lab', seq: 3, t: new Date(baseTime + 3000).toISOString(), text: '实测结论：邵氏硬度偏高会引发二次硫化热收缩率超标，应将辊压温度降至 85 度并延长熟化时间。' },
    { wordOrd: 3, session: 'session-silicone-lab', seq: 4, t: new Date(baseTime + 4000).toISOString(), text: '调整后热收缩复测合格，硅胶发泡泡孔均匀，良率稳定在 98%。' },
    { wordOrd: 4, session: 'session-rust-proxy', seq: 1, t: new Date(baseTime + 5000).toISOString(), text: 'Rust 内核启动本地反向代理模块，监听回环端口并接管静态资产路由。' },
    { wordOrd: 5, session: 'session-rust-proxy', seq: 2, t: new Date(baseTime + 6000).toISOString(), text: '反向代理内置 64MB 容量的 LRU 缓存池，用于加速热点文件回源。' },
    { wordOrd: 6, session: 'session-rust-proxy', seq: 3, t: new Date(baseTime + 7000).toISOString(), text: '调优方案：当 LRU 缓存命中率跌破 75% 时，扩展 Rust 内核工作线程并执行冷槽位淘汰。' },
    { wordOrd: 7, session: 'session-rust-proxy', seq: 4, t: new Date(baseTime + 8000).toISOString(), text: '压测数据：Rust 反向代理开启 LRU 缓存后 P99 响应从 42ms 降至 4ms。' },
  ];

  const meta = openMetaStore({ path: metaDbPath, mode: 'readwrite' });
  try {
    meta.migrate();
    const db = meta.db;
    const nowIso = '2026-12-01T09:00:00.000Z';
    const srcSha = sha256('synth-v16-manifest');
    db.prepare(
      'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
    ).run(sid, '/synthetic/echo/v16/index', 'v1', 'log', 1, 'committed', 8, JSON.stringify({ seq: 8 }), words.length, 0, 0, srcSha, 512, nowIso, nowIso, 'v16-test');

    const insWord = db.prepare(
      'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)' +
      ' VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
    );
    const insWordFts = db.prepare(
      'INSERT INTO echo_words_fts (search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?)'
    );
    for (const w of words) {
      insWord.run(sid, w.wordOrd, w.wordOrd + 1, w.t, w.session, 'lab', w.seq, w.seq, 'synth.jsonl', 'assistant', 'chat', Array.from(w.text).length, 0, w.text, sha256(w.text), 'dialogue');
      insWordFts.run(buildSearchText(w.text).searchText, w.text, sid, w.wordOrd, w.session, w.seq);
    }
  } finally {
    meta.close();
  }

  const graph = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
  try {
    ensureGraphSchema(graph.db);
    const insNode = graph.db.prepare('INSERT INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?,?,?,?,?,?,0)');
    for (const w of words) insNode.run(sid, 'w:' + w.wordOrd, 'word', w.session, w.seq, Date.parse(w.t));
    const insEdge = graph.db.prepare('INSERT INTO ge (sid, src, dst, kind, weight) VALUES (?,?,?,?,?)');
    insEdge.run(sid, 'w:0', 'w:1', 'adjacent', 1.0);
    insEdge.run(sid, 'w:1', 'w:2', 'adjacent', 1.0);
    insEdge.run(sid, 'w:0', 'w:2', 'same_block', 0.92);
    insEdge.run(sid, 'w:1', 'w:2', 'same_block', 0.95);
    insEdge.run(sid, 'w:2', 'w:3', 'adjacent', 0.85);
    insEdge.run(sid, 'w:4', 'w:5', 'adjacent', 1.0);
    insEdge.run(sid, 'w:5', 'w:6', 'adjacent', 1.0);
    insEdge.run(sid, 'w:4', 'w:6', 'same_block', 0.90);
    insEdge.run(sid, 'w:5', 'w:6', 'same_block', 0.96);
    insEdge.run(sid, 'w:6', 'w:7', 'adjacent', 0.88);
  } finally {
    graph.close();
  }

  return { metaDbPath, graphDbPath, sid };
}

test('1. Antigravity 真实投递 + 找不到会话 ID 时在指定工作区自愈拉起 + 路由复用 + LS 不可用诚实回执', async () => {
  const dir = makeTempDir('as-v16-agy-');
  const conversations = new Map([
    ['conv-alive-01', { id: 'conv-alive-01', projectId: 'proj-alpha', status: 'active', messages: [] }],
    ['conv-archived-99', { id: 'conv-archived-99', projectId: 'proj-alpha', status: 'archived', messages: [] }],
  ]);
  const apiLog = [];
  let createSeq = 0;

  const mockLs = await startHttpServer(async (req, res) => {
    const body = await readJson(req);
    const csrf = req.headers['x-antigravity-csrf-token'];
    if (csrf !== 'test-csrf-token-v16') {
      res.writeHead(403, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: 'bad csrf' }));
      return;
    }
    if (req.url === '/product.v1.ConversationService/GetConversation') {
      apiLog.push({ method: 'GetConversation', body });
      const found = conversations.get(body.conversationId);
      if (!found) {
        res.writeHead(404, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ code: 'not_found', message: 'conversation not found' }));
        return;
      }
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify(found));
      return;
    }
    if (req.url === '/product.v1.ConversationService/UpdateConversation') {
      apiLog.push({ method: 'UpdateConversation', body });
      const found = conversations.get(body.conversationId);
      if (!found) {
        res.writeHead(404, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ error: 'not_found' }));
        return;
      }
      found.messages.push(body.prompt);
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ok: true, id: found.id, updated: true }));
      return;
    }
    if (req.url === '/product.v1.ConversationService/CreateConversation') {
      apiLog.push({ method: 'CreateConversation', body });
      createSeq += 1;
      const newId = `conv-healed-${createSeq}`;
      const rec = {
        id: newId,
        projectId: body.projectId || 'default',
        title: body.title || '',
        tags: body.tags || [],
        status: 'active',
        messages: [body.prompt],
      };
      conversations.set(newId, rec);
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify(rec));
      return;
    }
    res.writeHead(404).end();
  });

  try {
    const agyRuntime = {
      lsAddress: mockLs.address,
      csrfToken: 'test-csrf-token-v16',
      conversationId: 'conv-alive-01',
      projectId: 'proj-alpha',
    };

    const fakeControl = {
      snapshot() {
        return [{
          id: 'host-agy-1',
          host: 'antigravity',
          caps: ['agy-sessions', 'agy-session'],
          stubs: [],
          connectedAt: new Date().toISOString(),
          state: { sessionId: 'agy-' + agyRuntime.conversationId, at: new Date().toISOString() },
        }];
      },
      async exec(hostId, cap, action, args) {
        assert.equal(hostId, 'host-agy-1');
        let resultPayload = null;
        await handleAgyExec({ id: 'cmd-1', cap, action, args }, {
          runtime: agyRuntime,
          reply(ok, payload) {
            resultPayload = { ok, ...payload };
          },
          onStateUpdated() {},
        });
        if (!resultPayload.ok) {
          const e = new Error(resultPayload.error || 'exec failed');
          e.stage = resultPayload.stage;
          throw e;
        }
        return resultPayload.data;
      },
    };

    const mesh = createFederationMesh({ dataDir: dir, control: fakeControl });
    const router = createSessionRouter({
      dataDir: dir,
      control: fakeControl,
      federationMesh: mesh,
      config: {
        federation: {
          hostWorkspaces: {
            antigravity: {
              workspace: '/workspaces/agy-comm',
              projectId: 'proj-alpha',
              defaultSessionId: 'conv-alive-01',
              autoHeal: true,
            },
          },
        },
      },
    });
    mesh.setSessionRouter(router);

    // 1a. 指定健康会话 ID → UpdateConversation 仅改 annotations 不支持 prompt，直接走 CreateConversation 承接投递
    const rDirect = await router.deliverToHostSession({
      host: 'antigravity',
      workspace: '/workspaces/agy-comm',
      sessionId: 'conv-alive-01',
      title: '直接协同',
      message: '请核对 v16 路由联调清单。',
      from: 'dsh',
    });
    assert.equal(rDirect.ok, true);
    assert.equal(rDirect.delivered, true);
    assert.equal(rDirect.healed, true);
    assert.equal(rDirect.resolvedSessionId, 'conv-healed-1');
    assert.equal(apiLog.some((x) => x.method === 'UpdateConversation'), false);
    assert.ok(conversations.has('conv-healed-1'));
    assert.match(conversations.get('conv-healed-1').messages[0][0].text, /请核对 v16 路由联调清单/);

    // 1b. 指定不存在的会话 ID → 404 → 自动在指定工作区 / projectId 调 CreateConversation 自愈拉起新会话！
    const rHealed = await router.deliverToHostSession({
      host: 'antigravity',
      workspace: '/workspaces/agy-comm',
      projectId: 'proj-alpha',
      sessionId: 'conv-missing-404',
      title: '紧急任务接管',
      message: '原会话失联，请在新会话继续执行发布检查。',
      from: 'dsh',
    });
    assert.equal(rHealed.ok, true);
    assert.equal(rHealed.delivered, true);
    assert.equal(rHealed.healed, true);
    assert.equal(rHealed.healAction, 'created-in-workspace');
    assert.equal(rHealed.originalSessionId, 'conv-missing-404');
    assert.equal(rHealed.resolvedSessionId, 'conv-healed-2');
    assert.equal(rHealed.projectId, 'proj-alpha');
    assert.equal(rHealed.workspace, '/workspaces/agy-comm');
    assert.ok(conversations.has('conv-healed-2'));
    assert.match(conversations.get('conv-healed-2').messages[0][0].text, /conv-missing-404/);
    assert.match(conversations.get('conv-healed-2').messages[0][0].text, /发布检查/);

    // 1c. 路由映射已自动刷新 → 下次发往同一工作区不传 sessionId 时自动定位上次健康会话 conv-healed-2 并经 CreateConversation 投递
    const rReuse = await router.deliverToHostSession({
      host: 'antigravity',
      workspace: '/workspaces/agy-comm',
      message: '第二条跟进消息，应沿用已刷新的路由上下文。',
      from: 'dsh',
    });
    assert.equal(rReuse.ok, true);
    assert.equal(rReuse.delivered, true);
    assert.equal(rReuse.originalSessionId, 'conv-healed-2');
    assert.equal(rReuse.resolvedSessionId, 'conv-healed-3');
    assert.equal(apiLog.some((x) => x.method === 'UpdateConversation'), false);

    // 1d. LS 尚未就绪（无 lsAddress/csrfToken）→ 诚实回传 stage='ls_unavailable'，绝不伪造成功
    const noLsRes = await deliverAgySession(
      { workspace: '/workspaces/agy-comm', sessionId: 'conv-alive-01', message: 'hello' },
      { runtime: { lsAddress: null, csrfToken: null } }
    );
    assert.equal(noLsRes.ok, false);
    assert.equal(noLsRes.delivered, false);
    assert.equal(noLsRes.stage, 'ls_unavailable');
  } finally {
    await mockLs.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('2. DSH 真实会话投递 + 找不到会话 ID 时在指定工作区自愈拉起新 DSH 会话并更新路由', async () => {
  const dir = makeTempDir('as-v16-dsh-');
  try {
    const dshSessions = new Map([
      ['dsh-sess-ok', { workspace: '/workspaces/dsh-comm', messages: [] }],
    ]);
    const execCalls = [];
    let spawnCount = 0;

    const fakeControl = {
      snapshot() {
        return [{
          id: 'host-dsh-1',
          host: 'dsh',
          caps: ['workspaces', 'session', 'chat'],
          stubs: [],
          connectedAt: new Date().toISOString(),
          state: { sessionId: 'dsh-sess-ok', at: new Date().toISOString() },
        }];
      },
      async exec(hostId, cap, action, args) {
        execCalls.push({ hostId, cap, action, args });
        if (cap === 'workspaces' && action === 'ensure') {
          return { action: 'ensure', reused: true, workspace: { id: 'ws-dsh-comm-01', path: args.path } };
        }
        if (cap === 'chat' && action === 'deliver') {
          const target = dshSessions.get(args.sessionId);
          if (!target) {
            return { ok: false, delivered: false, code: 'SESSION_NOT_FOUND', error: 'no such dsh session' };
          }
          target.messages.push(args.message);
          return { ok: true, delivered: true, sessionId: args.sessionId };
        }
        if (cap === 'chat' && action === 'createSession') {
          spawnCount += 1;
          const sid = `dsh-healed-${spawnCount}`;
          dshSessions.set(sid, { workspace: args.workspace, workspaceId: args.workspaceId, title: args.title, messages: [] });
          return { ok: true, sessionId: sid, workspaceId: args.workspaceId };
        }
        return { ok: false, unsupported: true, reason: 'capability_unsupported' };
      },
    };

    const router = createSessionRouter({
      dataDir: dir,
      control: fakeControl,
      config: {
        federation: {
          hostWorkspaces: {
            dsh: { workspace: '/workspaces/dsh-comm', defaultSessionId: 'dsh-stale-999', autoHeal: true },
          },
        },
      },
    });

    // 目标会话不存在 → 自动 workspaces/ensure + createSession + 向新会话转发消息
    const healed = await router.deliverToHostSession({
      host: 'dsh',
      workspace: '/workspaces/dsh-comm',
      sessionId: 'dsh-stale-999',
      title: 'DSH 自愈联调',
      message: '请 DSH 在专属工作区接管本次任务。',
      from: 'antigravity',
    });

    assert.equal(healed.ok, true);
    assert.equal(healed.delivered, true);
    assert.equal(healed.healed, true);
    assert.equal(healed.healAction, 'spawned-dsh-session');
    assert.equal(healed.originalSessionId, 'dsh-stale-999');
    assert.equal(healed.resolvedSessionId, 'dsh-healed-1');
    assert.equal(healed.workspace, '/workspaces/dsh-comm');
    assert.equal(healed.workspaceId, 'ws-dsh-comm-01');
    assert.equal(dshSessions.get('dsh-healed-1').messages.length, 1);
    assert.match(dshSessions.get('dsh-healed-1').messages[0], /DSH 在专属工作区接管/);

    // 确认后续发往同一工作区自动命中健康的 dsh-healed-1
    const second = await router.deliverToHostSession({
      host: 'dsh',
      workspace: '/workspaces/dsh-comm',
      message: '后续补充说明。',
      from: 'antigravity',
    });
    assert.equal(second.ok, true);
    assert.equal(second.healed, false);
    assert.equal(second.resolvedSessionId, 'dsh-healed-1');
    assert.equal(dshSessions.get('dsh-healed-1').messages.length, 2);

    // 持久化路由映射重启可恢复
    const routerReloaded = createSessionRouter({ dataDir: dir, control: fakeControl });
    const route = routerReloaded.resolveRoute({ host: 'dsh', workspace: '/workspaces/dsh-comm' });
    assert.equal(route.sessionId, 'dsh-healed-1');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('3. Native 内置 Harness 投递：找不到会话 ID 自愈建会话 + 空闲 runTurn + 运行中 steer()', async () => {
  const dir = makeTempDir('as-v16-native-');
  try {
    const store = new SessionStore(dir);
    const activeSet = new Set();
    const runTurnCalls = [];
    const steerCalls = [];

    const mockHarness = {
      view() {
        return {
          activeTurns: [...activeSet].map((sid) => ({ sessionId: sid, status: 'running' })),
        };
      },
      async runTurn(sid) {
        runTurnCalls.push(sid);
        return { ok: true, sessionId: sid, text: 'ack-native' };
      },
      steer(sid, text, meta) {
        steerCalls.push({ sid, text, meta });
        return { ok: true, mode: 'injected', sessionId: sid };
      },
    };

    const router = createSessionRouter({
      dataDir: dir,
      store,
      harnessRuntime: mockHarness,
      config: { workspace: path.join(dir, 'native-ws') },
    });

    // 3a. 不存在的 native sessionId → 自愈创建新会话 + 追加帧 + 触发 runTurn
    const r1 = await router.deliverToHostSession({
      host: 'native',
      workspace: path.join(dir, 'native-ws'),
      sessionId: 'native-missing-001',
      title: '原生接管',
      message: '请原生 Harness 接手执行检查。',
      from: 'antigravity',
      awaitTurn: true,
    });
    assert.equal(r1.ok, true);
    assert.equal(r1.delivered, true);
    assert.equal(r1.healed, true);
    assert.equal(r1.healAction, 'created-native-session');
    assert.equal(r1.originalSessionId, 'native-missing-001');
    assert.ok(r1.resolvedSessionId && r1.resolvedSessionId !== 'native-missing-001');
    assert.equal(r1.turnTriggered, true);
    assert.deepEqual(runTurnCalls, [r1.resolvedSessionId]);
    const loaded = store.load(r1.resolvedSessionId);
    assert.ok(loaded && loaded.frames.some((f) => f.type === 'user' && String(f.text).includes('原生 Harness')));

    // 3b. 该会话正在运行中 → 自动走 steer() 实时注入，绝不并发冲突
    activeSet.add(r1.resolvedSessionId);
    const r2 = await router.deliverToHostSession({
      host: 'native',
      workspace: path.join(dir, 'native-ws'),
      sessionId: r1.resolvedSessionId,
      message: '中途补充：优先检查边缘用例。',
      from: 'dsh',
    });
    assert.equal(r2.ok, true);
    assert.equal(r2.delivered, true);
    assert.equal(r2.healed, false);
    assert.equal(r2.steered, true);
    assert.equal(r2.channel, 'native-steer');
    assert.equal(steerCalls.length, 1);
    assert.equal(steerCalls[0].sid, r1.resolvedSessionId);
    assert.match(steerCalls[0].text, /边缘用例/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('4. 宿主离线诚实入队 + 只读硬拒 SOUL_READONLY + HTTP (/deliver, /workspaces) 与 MCP 工具闭环', async () => {
  const dir = makeTempDir('as-v16-http-');
  const testToken = 'v16-test-token-0123456789abcdef';
  let srv = null;
  try {
    const emptyControl = { snapshot: () => [] };
    const store = new SessionStore(dir);
    const mesh = createFederationMesh({ dataDir: dir, control: emptyControl });
    const router = createSessionRouter({
      dataDir: dir,
      control: emptyControl,
      federationMesh: mesh,
      store,
    });
    mesh.setSessionRouter(router);

    // 4a. 宿主离线 → 诚实返回 HOST_OFFLINE 并落盘入队 federationMesh 收件箱
    const offlineRes = await router.deliverToHostSession({
      host: 'antigravity',
      workspace: '/workspaces/offline-ws',
      sessionId: 'agy-off-1',
      message: '请上线后查看离线留言。',
      from: 'dsh',
    });
    assert.equal(offlineRes.ok, false);
    assert.equal(offlineRes.delivered, false);
    assert.equal(offlineRes.queuedToInbox, true);
    assert.equal(offlineRes.code, 'HOST_OFFLINE');
    assert.ok(offlineRes.inboxMessageId);
    const inbox = mesh.readInbox('antigravity', { unreadOnly: true });
    assert.equal(inbox.messages.length, 1);
    assert.equal(inbox.messages[0].id, offlineRes.inboxMessageId);

    // 4b. 只读路由器硬拒写投递与工作区修改
    const roRouter = createSessionRouter({
      dataDir: null,
      control: emptyControl,
      store,
      readonly: true,
    });
    const roDeliver = await roRouter.deliverToHostSession({ host: 'native', message: 'should reject' });
    assert.equal(roDeliver.ok, false);
    assert.equal(roDeliver.code, 'SOUL_READONLY');
    const roCfg = roRouter.configureHostWorkspace('dsh', { workspace: '/tmp/nope' });
    assert.equal(roCfg.ok, false);
    assert.equal(roCfg.code, 'SOUL_READONLY');

    // 4c. HTTP 路由：GET /workspaces 免 token；POST /workspaces & POST /deliver 需 token
    srv = await startHttpServer((req, res) => {
      const u = new URL(req.url, 'http://127.0.0.1');
      if (isFederationPath(u.pathname)) {
        handleFederationApi(req, res, u.pathname, { mesh, sessionRouter: router, auth: testToken, readonly: false });
        return;
      }
      res.writeHead(404).end();
    });

    const rWsGet = await fetch(`${srv.baseUrl}/api/federation/workspaces`);
    assert.equal(rWsGet.status, 200);
    assert.equal((await rWsGet.json()).ok, true);

    const rWsNoAuth = await fetch(`${srv.baseUrl}/api/federation/workspaces`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ host: 'native', workspace: path.join(dir, 'ws-api') }),
    });
    assert.equal(rWsNoAuth.status, 401);

    const rWsPost = await fetch(`${srv.baseUrl}/api/federation/workspaces`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Soul-Token': testToken },
      body: JSON.stringify({ host: 'native', workspace: path.join(dir, 'ws-api'), autoHeal: true }),
    });
    assert.equal(rWsPost.status, 200);
    const jWsPost = await rWsPost.json();
    assert.equal(jWsPost.ok, true);
    assert.equal(jWsPost.hostWorkspaces.native.workspace, path.join(dir, 'ws-api'));

    const rDeliver = await fetch(`${srv.baseUrl}/api/federation/deliver`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Soul-Token': testToken },
      body: JSON.stringify({
        host: 'native',
        sessionId: 'http-missing-sid',
        message: '通过 HTTP /api/federation/deliver 真实自愈投递。',
        from: 'antigravity',
      }),
    });
    assert.equal(rDeliver.status, 200);
    const jDeliver = await rDeliver.json();
    assert.equal(jDeliver.ok, true);
    assert.equal(jDeliver.delivered, true);
    assert.equal(jDeliver.healed, true);
    assert.ok(jDeliver.resolvedSessionId);

    // 4d. MCP 工具 soul_federation_send（携带 deliverToSession/workspace/sessionId）与 soul_federation_peers(includeWorkspaces)
    const mcpSendRaw = await handleFederationMcpTool('soul_federation_send', {
      fromPeer: 'dsh',
      toPeer: 'native',
      workspace: path.join(dir, 'ws-api'),
      sessionId: 'mcp-missing-sid',
      body: '通过 MCP 触发真实会话投递与自愈。',
      deliverToSession: true,
    }, { mesh, sessionRouter: router });
    const mcpSend = JSON.parse(mcpSendRaw);
    assert.equal(mcpSend.ok, true);
    assert.equal(mcpSend.status, 'delivered-session');
    assert.equal(mcpSend.healed, true);
    assert.ok(mcpSend.resolvedSessionId);

    const mcpPeersRaw = await handleFederationMcpTool('soul_federation_peers', { includeWorkspaces: true }, { mesh, sessionRouter: router });
    const mcpPeers = JSON.parse(mcpPeersRaw);
    assert.equal(mcpPeers.ok, true);
    assert.ok(mcpPeers.workspaces && mcpPeers.workspaces.hostWorkspaces.native);
  } finally {
    if (srv) await srv.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('5. HMM 活跃会话独立观察/投递窗口：loaded → held(0 重复注入+前缀稳定) → updated(v1→v2) → unloaded + 真实投递宿主会话 + HTTP 观测', async () => {
  const dir = makeTempDir('as-v16-hmm-win-');
  let srv = null;
  try {
    const { metaDbPath, graphDbPath } = buildTwoTopicDbFixture(dir);
    const meta = openMetaStore({ path: metaDbPath, mode: 'readonly' });
    const graph = openMetaStore({ path: graphDbPath, mode: 'readonly' });

    const dshDeliveries = [];
    const dshSessions = new Map([
      ['dsh-active-alpha', { workspace: '/workspaces/lab-alpha', messages: [] }],
    ]);
    let spawnedDsh = 0;

    const fakeControl = {
      snapshot() {
        return [{
          id: 'host-dsh-live',
          host: 'dsh',
          caps: ['chat', 'session', 'workspaces'],
          stubs: [],
          connectedAt: new Date().toISOString(),
          state: { sessionId: 'dsh-active-alpha', sessionTitle: 'Alpha Lab', at: new Date().toISOString() },
        }];
      },
      async exec(hostId, cap, action, args) {
        if (cap === 'workspaces' && action === 'ensure') {
          return { workspace: { id: 'ws-alpha', path: args.path } };
        }
        if (cap === 'chat' && action === 'deliver') {
          const s = dshSessions.get(args.sessionId);
          if (!s) return { ok: false, delivered: false, code: 'SESSION_NOT_FOUND', error: 'session missing' };
          s.messages.push(args.message);
          dshDeliveries.push({ sessionId: args.sessionId, message: args.message, metadata: args.metadata });
          return { ok: true, delivered: true, sessionId: args.sessionId };
        }
        if (cap === 'chat' && action === 'createSession') {
          spawnedDsh += 1;
          const sid = `dsh-hmm-healed-${spawnedDsh}`;
          dshSessions.set(sid, { workspace: args.workspace, messages: [] });
          return { ok: true, sessionId: sid };
        }
        return { ok: false, unsupported: true };
      },
    };

    try {
      const tracker = createEchoGraphHmmTracker();
      const router = createSessionRouter({
        dataDir: dir,
        control: fakeControl,
        config: {
          federation: {
            hostWorkspaces: {
              dsh: { workspace: '/workspaces/lab-alpha', defaultSessionId: 'dsh-active-alpha', autoHeal: true },
            },
          },
        },
      });
      const dispatcher = createHmmActiveDispatcher({
        tracker,
        sessionRouter: router,
        control: fakeControl,
        config: { hmm: { autoDeliverToHosts: true, deliveryDebounceMs: 0 } },
      });

      const baseNow = Date.parse('2026-12-03T02:00:00.000Z');

      // 先验证从 ControlHub 自动同步活跃会话窗口
      const synced = dispatcher.syncFromControlHub(baseNow);
      assert.equal(synced.length, 1);
      assert.equal(synced[0].sessionId, 'dsh-active-alpha');

      // 独立并发窗口 B（原生会话聊 Rust 话题），与窗口 A（DSH 会话聊硅胶话题）严格隔离
      const b1 = await dispatcher.observeAndDeliver({
        sessionId: 'native-beta',
        host: 'native',
        text: '看一下 Rust 内核本地反向代理模块',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseNow,
      });
      assert.equal(b1.chainAction, 'observing');
      assert.equal(b1.shouldDeliver, false);

      // 窗口 A 轮 1：仅提「辊压」，尚未破阈值 → observing
      const a1 = await dispatcher.observeAndDeliver({
        sessionId: 'dsh-active-alpha',
        host: 'dsh',
        workspace: '/workspaces/lab-alpha',
        text: '查一下硅胶发泡工艺的辊压间隙参数',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseNow + 1000,
      });
      assert.equal(a1.chainAction, 'observing');
      assert.equal(a1.windowState, 'observing');
      assert.equal(a1.shouldDeliver, false);
      assert.equal(a1.pushed, null);
      assert.equal(dshDeliveries.length, 0);

      // 窗口 A 轮 2：话题延续并汇聚破阈值 → loaded (stageVersion=1)，真实投递到活跃 DSH 会话！
      const a2 = await dispatcher.observeAndDeliver({
        sessionId: 'dsh-active-alpha',
        host: 'dsh',
        workspace: '/workspaces/lab-alpha',
        text: '邵氏硬度偏高，担心二次硫化热收缩率异常',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseNow + 2000,
      });
      assert.equal(a2.chainAction, 'loaded');
      assert.equal(a2.windowState, 'loaded');
      assert.equal(a2.shouldDeliver, true);
      assert.equal(a2.stageVersion, 1);
      assert.ok(a2.activeChain && a2.activeChain.stageVersion === 1);
      assert.ok(a2.pushed && a2.pushed.ptr.startsWith('log:session-silicone-lab#seq='));
      assert.equal(a2.delivery.delivered, true);
      assert.equal(a2.delivery.host, 'dsh');
      assert.equal(a2.delivery.resolvedSessionId, 'dsh-active-alpha');
      assert.equal(dshDeliveries.length, 1, '首次装载应精确投递 1 次到活跃 DSH 会话');
      const blockV1 = dispatcher.getLoadedChainBlock('dsh-active-alpha');
      assert.ok(blockV1.includes('阶段 v1'));

      // 窗口 A 轮 3 & 轮 4：同话题维持中、无阶段性成果 → held！绝不重复注入，槽位文本逐字节稳定！
      const a3 = await dispatcher.observeAndDeliver({
        sessionId: 'dsh-active-alpha',
        host: 'dsh',
        workspace: '/workspaces/lab-alpha',
        text: '再核对一下热收缩和辊压温度的关系',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseNow + 3000,
      });
      assert.equal(a3.chainAction, 'held');
      assert.equal(a3.windowState, 'held');
      assert.equal(a3.shouldDeliver, false);
      assert.equal(a3.pushed, null);
      assert.equal(a3.stageVersion, 1);
      assert.equal(a3.activeChain.turnsHeld, 1);
      assert.equal(a3.delivery.skipped, true);
      assert.equal(a3.delivery.reason, 'chain-held-no-reinject');
      assert.equal(dshDeliveries.length, 1, 'held 维持期间严禁重复向宿主投递');
      assert.equal(dispatcher.getLoadedChainBlock('dsh-active-alpha'), blockV1, 'held 期间推理链块必须逐字节稳定保护前缀缓存');

      const a4 = await dispatcher.observeAndDeliver({
        sessionId: 'dsh-active-alpha',
        host: 'dsh',
        workspace: '/workspaces/lab-alpha',
        text: '确认硅胶发泡熟化时间有没有别的限制',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseNow + 4000,
      });
      assert.equal(a4.chainAction, 'held');
      assert.equal(a4.shouldDeliver, false);
      assert.equal(a4.pushed, null);
      assert.equal(a4.activeChain.turnsHeld, 2);
      assert.equal(dshDeliveries.length, 1, '连续维持多轮依然保持 0 重复注入');
      assert.equal(dispatcher.getLoadedChainBlock('dsh-active-alpha'), blockV1);

      // 窗口 A 轮 5：出现阶段性成果（milestone: true）→ updated（stageVersion 1 → 2），动态替换并投递新版推理链！
      const a5 = await dispatcher.observeAndDeliver({
        sessionId: 'dsh-active-alpha',
        host: 'dsh',
        workspace: '/workspaces/lab-alpha',
        text: '阶段验证完成：辊压 85 度熟化后热收缩复测合格且良率稳定 98%',
        milestone: true,
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseNow + 5000,
      });
      assert.equal(a5.chainAction, 'updated');
      assert.equal(a5.windowState, 'updated');
      assert.equal(a5.shouldDeliver, true);
      assert.equal(a5.stageVersion, 2);
      assert.equal(a5.activeChain.stageVersion, 2);
      assert.ok(a5.pushed && a5.pushed.stageVersion === 2);
      assert.equal(a5.delivery.delivered, true);
      assert.equal(dshDeliveries.length, 2, '阶段性成果应动态更新并真实投递第 2 版链条');
      const blockV2 = dispatcher.getLoadedChainBlock('dsh-active-alpha');
      assert.ok(blockV2.includes('阶段 v2'));
      assert.notEqual(blockV2, blockV1);

      // 窗口 A 轮 6：切换到完全无关的话题 B（Rust 代理）→ unloaded！立即卸载旧链条并清空槽位！
      const a6 = await dispatcher.observeAndDeliver({
        sessionId: 'dsh-active-alpha',
        host: 'dsh',
        workspace: '/workspaces/lab-alpha',
        text: '换个话题，看一下 Rust 内核本地反向代理和 LRU 缓存',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseNow + 6000,
      });
      assert.equal(a6.topicShifted, true);
      assert.equal(a6.chainAction, 'unloaded');
      assert.equal(a6.windowState, 'unloaded');
      assert.equal(a6.shouldDeliver, false);
      assert.equal(a6.activeChain, null);
      assert.ok(a6.unloadedChain && a6.unloadedChain.stageVersion === 2);
      assert.equal(dispatcher.getLoadedChainBlock('dsh-active-alpha'), '', '切话题后稳定槽位必须立即卸载清空');
      assert.equal(dshDeliveries.length, 2, '切话题卸载当轮不额外轰炸宿主');

      // 校验窗口 B 未受窗口 A 影响，继续推进第 2 轮独立装载话题 B 推理链
      const b2 = await dispatcher.observeAndDeliver({
        sessionId: 'native-beta',
        host: 'native',
        text: '反向代理的 LRU 缓存命中率怎么调优和冷槽位淘汰',
        metaDb: meta.db,
        graphDb: graph.db,
        nowMs: baseNow + 7000,
      });
      assert.equal(b2.chainAction, 'loaded');
      assert.equal(b2.activeChain.primarySession, 'session-rust-proxy');
      assert.equal(b2.delivery.channel, 'native-stable-slot');

      // 5c. 验证 HTTP /api/echo/hmm/observe（带 host/workspace/deliver/milestone）与 GET /api/echo/hmm/state 完整暴露
      const token = 'v16-hmm-http-token-123456';
      const auth = { ok: (req) => req.headers['x-soul-token'] === token };
      srv = await startHttpServer(async (req, res) => {
        const handled = await handleEchoQueryHttp(req, res, {
          metaDbPath,
          graphDbPath,
          hmmTracker: tracker,
          hmmDispatcher: dispatcher,
          sessionRouter: router,
          auth,
          readonly: false,
        });
        if (!handled) res.writeHead(404).end();
      });

      const rState = await fetch(`${srv.baseUrl}/api/echo/hmm/state?session=dsh-active-alpha`, {
        headers: { 'X-Soul-Token': token },
      });
      assert.equal(rState.status, 200);
      const jState = await rState.json();
      assert.equal(jState.ok, true);
      assert.equal(jState.windowState, 'unloaded');
      assert.equal(jState.stageVersion, 0);
      assert.equal(jState.activeChain, null);
      assert.ok(Array.isArray(jState.deliveryHistory) && jState.deliveryHistory.length === 2);

      // 通过 HTTP 向一个不存在的 DSH sessionId 观察 2 轮并显式 deliver:true → 触发自愈拉起新 DSH 会话投递动态推理链！
      await fetch(`${srv.baseUrl}/api/echo/hmm/observe`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-Soul-Token': token },
        body: JSON.stringify({
          sessionId: 'dsh-gone-session',
          host: 'dsh',
          workspace: '/workspaces/lab-alpha',
          text: '硅胶发泡工艺的辊压间隙设定',
          deliver: true,
        }),
      });
      const rObs2 = await fetch(`${srv.baseUrl}/api/echo/hmm/observe`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-Soul-Token': token },
        body: JSON.stringify({
          sessionId: 'dsh-gone-session',
          host: 'dsh',
          workspace: '/workspaces/lab-alpha',
          text: '邵氏硬度偏高引发二次硫化热收缩率超标',
          deliver: true,
        }),
      });
      assert.equal(rObs2.status, 200);
      const jObs2 = await rObs2.json();
      assert.equal(jObs2.chainAction, 'loaded');
      assert.equal(jObs2.stageVersion, 1);
      assert.equal(jObs2.delivery.delivered, true);
      assert.equal(jObs2.delivery.healed, true);
      assert.equal(jObs2.delivery.resolvedSessionId, 'dsh-hmm-healed-1');

      const rAllState = await fetch(`${srv.baseUrl}/api/echo/hmm/state`, {
        headers: { 'X-Soul-Token': token },
      });
      assert.equal(rAllState.status, 200);
      const jAllState = await rAllState.json();
      const goneWin = jAllState.sessions.find((s) => s.sessionId === 'dsh-gone-session');
      assert.ok(goneWin);
      assert.equal(goneWin.windowState, 'loaded');
      assert.equal(goneWin.stageVersion, 1);
      assert.ok(goneWin.activeChain && goneWin.deliveryHistory.length === 1);
    } finally {
      meta.close();
      graph.close();
    }
  } finally {
    if (srv) await srv.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
