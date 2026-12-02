// test/federation-and-watchdog.test.mjs
// ============================================================================
// 覆盖测试：
//   1. 五平台联邦节点注册 + Antigravity 发任务给 Claude Code（信箱持久化与重启恢复）+ reply 路由回源（correlationId 关联）
//   2. WS 宿主直推（DSH 在线直推 federation/deliver + 审计副本）+ broadcast 广播排除自身 + topology() + HTTP API（含 token 鉴权）
//   3. 防环路（hops >= 3 / routeTrace 成环 / 自环 / 连续回复超限）+ 宪章脱敏闸（sk- / Bearer / 敏感键 0 明文落盘）
//   4. 4 个联邦 MCP 工具端到端调用（peers / send / inbox / reply）
//   5. Soul 侧 peer-watchdog-plugin（PluginHost 挂载 + 3 级状态机 + 诊断快照 + 10 分钟最多 3 次指数退避熔断 + 只读人工审批提案 + 0 源码修改 + 原子回滚）
//   6. DSH 侧 soul-watchdog.mjs（崩溃日志采集脱敏 + 白名单退避拉回 + 熔断停拉 + app/current.txt 原子回滚 1.3.0 -> 1.2.6 + 0 源码修改）

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';

import { createFederationMesh } from '../src/federation/mesh.mjs';
import { isFederationPath, handleFederationApi } from '../src/federation/http.mjs';
import {
  FEDERATION_MCP_TOOL_DEFS,
  FEDERATION_MCP_TOOL_NAMES,
  handleFederationMcpTool,
} from '../src/federation/mcp-tools.mjs';
import { HARNESS_IDS } from '../src/adapters/harnesses.mjs';
import { HOST_MUTATION_POLICY } from '../src/organs/autonomy.mjs';
import { createPeerWatchdogPlugin } from '../src/plugins/peer-watchdog-plugin.mjs';
import { PluginHost } from '../src/kernel/plugin-host.mjs';
import { createSoulWatchdog } from '../plugins/dsh-agent-soul-bridge/soul-watchdog.mjs';

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function sha256File(filePath) {
  return crypto.createHash('sha256').update(fs.readFileSync(filePath)).digest('hex');
}

function startHttpTestServer(handler) {
  return new Promise((resolve) => {
    const server = http.createServer(handler);
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      resolve({
        server,
        baseUrl: `http://127.0.0.1:${addr.port}`,
        close: () => new Promise((r) => server.close(() => r())),
      });
    });
  });
}

// ── 测试 1：五平台注册 + 跨平台任务交接持久化 + reply 路由回源 ──────────────

test('1. 五平台联邦注册 + Antigravity 发任务给 Claude Code（信箱持久化）+ reply 路由回 Antigravity（correlationId 关联）', async () => {
  const dir = makeTempDir('as-fed-t1-');
  try {
    const receivedEvents = [];
    const mesh = createFederationMesh({
      dataDir: dir,
      onMessage: (env) => receivedEvents.push(env),
    });

    // 注册全部 5 个标准平台（与 HARNESS_IDS 口径一致）
    for (const pid of HARNESS_IDS) {
      const peer = mesh.registerPeer({
        id: pid,
        platform: pid,
        capabilities: ['mcp', 'federation'],
        transport: pid === 'dsh' ? 'ws-push' : 'mcp-inbox',
      });
      assert.equal(peer.id, pid);
      assert.equal(peer.status, 'online');
    }

    const peers = mesh.listPeers();
    for (const hid of HARNESS_IDS) {
      assert.ok(peers.some((p) => p.id === hid), `应包含平台 ${hid}`);
    }

    // Antigravity 发任务给 Claude Code（被动 MCP 平台 → 写入持久化信箱）
    const sent = await mesh.sendMessage({
      fromPeer: 'antigravity',
      toPeer: 'claude-code',
      kind: 'task',
      title: '重构路由鉴权单测',
      body: '请帮我检查 /api/federation 写路由并补齐边界用例。',
      payload: { priorityTag: 'p1', files: ['src/federation/http.mjs'] },
      priority: 'high',
    });

    assert.equal(sent.ok, true);
    assert.equal(sent.status, 'queued-inbox');
    assert.equal(sent.deliveredVia, 'inbox');
    assert.ok(sent.id.startsWith('fed-'));
    assert.ok(sent.correlationId.startsWith('corr-'));
    assert.equal(receivedEvents.length, 1);

    // 校验信箱文件已真实落盘
    const messagesFile = path.join(dir, 'federation', 'messages.jsonl');
    assert.equal(fs.existsSync(messagesFile), true);

    // 模拟进程重启：新建一个 mesh 实例指向同一 dataDir，验证持久信箱无损恢复
    const meshReloaded = createFederationMesh({ dataDir: dir });
    const claudeInbox = meshReloaded.readInbox('claude-code', { unreadOnly: true });
    assert.equal(claudeInbox.ok, true);
    assert.equal(claudeInbox.messages.length, 1);
    assert.equal(claudeInbox.messages[0].id, sent.id);
    assert.equal(claudeInbox.messages[0].fromPeer, 'antigravity');
    assert.equal(claudeInbox.messages[0].correlationId, sent.correlationId);
    assert.equal(claudeInbox.messages[0].kind, 'task');

    // Claude Code 处理完成后调用 replyMessage，自动路由回 Antigravity 并携带同一 correlationId
    const replied = await meshReloaded.replyMessage({
      messageId: sent.id,
      fromPeer: 'claude-code',
      body: '已补齐边界单测，全部通过。',
      status: 'completed',
      result: { passed: 12, failed: 0 },
    });

    assert.equal(replied.ok, true);
    assert.equal(replied.routedTo, 'antigravity');
    assert.equal(replied.correlationId, sent.correlationId);
    assert.equal(replied.replyTo, sent.id);
    assert.equal(replied.originalStatus, 'acked');

    // Antigravity 收取回复
    const agyInbox = meshReloaded.readInbox('antigravity', { unreadOnly: true, markRead: true });
    assert.equal(agyInbox.ok, true);
    assert.equal(agyInbox.messages.length, 1);
    assert.equal(agyInbox.messages[0].kind, 'reply');
    assert.equal(agyInbox.messages[0].fromPeer, 'claude-code');
    assert.equal(agyInbox.messages[0].correlationId, sent.correlationId);
    assert.equal(agyInbox.messages[0].replyTo, sent.id);
    assert.equal(agyInbox.messages[0].payload.replyStatus, 'completed');
    assert.deepEqual(agyInbox.messages[0].payload.result, { passed: 12, failed: 0 });

    // markRead 后未读归零
    const agyAfter = meshReloaded.readInbox('antigravity', { unreadOnly: true });
    assert.equal(agyAfter.messages.length, 0);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 测试 2：WS 宿主直推 + broadcast 广播排除自身 + topology + HTTP API ───────

test('2. WS 宿主直推（DSH 在线直推 + 审计副本）+ broadcast 排除自身 + topology() + HTTP 路由', async () => {
  const dir = makeTempDir('as-fed-t2-');
  const wsDeliveredCalls = [];
  const fakeControl = {
    snapshot() {
      return [
        {
          id: 'host-dsh-1',
          host: 'dsh',
          caps: ['followup', 'federation', 'events'],
          stubs: [],
          transport: 'ws',
          connectedAt: new Date().toISOString(),
          state: { sessionId: 'sess-lead-1', at: new Date().toISOString() },
        },
      ];
    },
    async exec(hostId, cap, action, args) {
      wsDeliveredCalls.push({ hostId, cap, action, args });
      return { ok: true, accepted: true };
    },
  };

  let srv = null;
  try {
    const mesh = createFederationMesh({
      dataDir: dir,
      control: fakeControl,
    });
    mesh.registerPeer({ id: 'antigravity', platform: 'antigravity', transport: 'mcp-inbox' });
    mesh.registerPeer({ id: 'claude-code', platform: 'claude-code', transport: 'mcp-inbox' });
    mesh.registerPeer({ id: 'codex', platform: 'codex', transport: 'mcp-inbox' });

    // 1) 发给在线 WS 宿主 DSH → 直推 federation/deliver 并落盘审计副本
    const wsRes = await mesh.sendMessage({
      fromPeer: 'antigravity',
      toPeer: 'dsh',
      kind: 'handoff',
      title: '实时交接构建结果',
      body: '前端与联邦模块已就绪，请 DSH 接管验收。',
    });

    assert.equal(wsRes.ok, true);
    assert.equal(wsRes.status, 'delivered-ws');
    assert.equal(wsRes.deliveredVia, 'ws-push');
    assert.equal(wsDeliveredCalls.length, 1);
    assert.equal(wsDeliveredCalls[0].hostId, 'host-dsh-1');
    assert.equal(wsDeliveredCalls[0].cap, 'federation');
    assert.equal(wsDeliveredCalls[0].action, 'deliver');
    assert.equal(wsDeliveredCalls[0].args.message.id, wsRes.id);

    // 审计副本必须落盘
    const rawDisk = fs.readFileSync(path.join(dir, 'federation', 'messages.jsonl'), 'utf8');
    assert.ok(rawDisk.includes(wsRes.id), 'WS 直推消息必须同步落盘审计副本');

    // 2) broadcast 广播：自动排除发送方 antigravity
    const bcast = await mesh.sendMessage({
      fromPeer: 'antigravity',
      toPeer: 'broadcast',
      kind: 'event',
      title: '全网版本同步',
      body: 'v4 联邦总线已上线。',
    });

    assert.equal(bcast.ok, true);
    assert.equal(bcast.broadcast, true);
    assert.equal(bcast.excludedSelf, 'antigravity');
    const targetIds = bcast.targets.map((t) => t.toPeer).sort();
    assert.deepEqual(targetIds, ['claude-code', 'codex', 'dsh']);
    assert.equal(targetIds.includes('antigravity'), false);
    // DSH 在线应走 delivered-ws，其余两个走 queued-inbox
    assert.equal(bcast.targets.find((t) => t.toPeer === 'dsh').status, 'delivered-ws');
    assert.equal(bcast.targets.find((t) => t.toPeer === 'claude-code').status, 'queued-inbox');
    assert.equal(bcast.targets.find((t) => t.toPeer === 'codex').status, 'queued-inbox');

    // 3) topology() 验证
    const topo = mesh.topology();
    assert.equal(topo.ok, true);
    assert.ok(topo.stats.totalPeers >= 5);
    assert.ok(topo.stats.onlinePeers >= 4);
    assert.equal(topo.stats.deliveredWs, 2);
    assert.equal(topo.stats.queuedInbox, 2);
    assert.ok(topo.edges.some((e) => e.from === 'antigravity' && e.to === 'dsh' && e.wsCount === 2));

    // 4) HTTP API 路由 + Token 鉴权验证
    const testToken = 'test-fed-token-0123456789abcdef';
    srv = await startHttpTestServer((req, res) => {
      const u = new URL(req.url, 'http://127.0.0.1');
      if (isFederationPath(u.pathname)) {
        handleFederationApi(req, res, u.pathname, { mesh, auth: testToken });
        return;
      }
      res.writeHead(404).end();
    });

    // 只读 GET 无需 token
    const rPeers = await fetch(`${srv.baseUrl}/api/federation/peers`);
    assert.equal(rPeers.status, 200);
    const jPeers = await rPeers.json();
    assert.equal(jPeers.ok, true);
    assert.ok(jPeers.peers.some((p) => p.id === 'dsh' && p.transport === 'ws-push'));

    const rTopo = await fetch(`${srv.baseUrl}/api/federation/topology`);
    assert.equal(rTopo.status, 200);
    assert.equal((await rTopo.json()).stats.deliveredWs, 2);

    const rInbox = await fetch(`${srv.baseUrl}/api/federation/inbox?peer=codex`);
    assert.equal(rInbox.status, 200);
    const jInbox = await rInbox.json();
    assert.equal(jInbox.messages.length, 1);

    // POST 不带 token → 401
    const rUnauth = await fetch(`${srv.baseUrl}/api/federation/send`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ fromPeer: 'codex', toPeer: 'zcode', body: 'hi' }),
    });
    assert.equal(rUnauth.status, 401);

    // POST 带 token → 200
    const rSend = await fetch(`${srv.baseUrl}/api/federation/send`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Soul-Token': testToken },
      body: JSON.stringify({ fromPeer: 'codex', toPeer: 'zcode', kind: 'message', body: '你好 ZCode' }),
    });
    assert.equal(rSend.status, 200);
    const jSend = await rSend.json();
    assert.equal(jSend.ok, true);

    const rAck = await fetch(`${srv.baseUrl}/api/federation/ack`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Soul-Token': testToken },
      body: JSON.stringify({ peerId: 'zcode', messageId: jSend.id }),
    });
    assert.equal(rAck.status, 200);
    assert.equal((await rAck.json()).status, 'acked');
  } finally {
    if (srv) await srv.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 测试 3：防环路硬拒 + 宪章脱敏闸（0 明文凭据落盘）────────────────────────

test('3. 防环路硬拒（hops >= 3 / 环路路由表 / 自环 / 回复超限）+ 宪章脱敏闸（sk- / Bearer 绝不明文落盘）', async () => {
  const dir = makeTempDir('as-fed-t3-');
  try {
    const mesh = createFederationMesh({ dataDir: dir });

    // 1) hops >= maxHops (默认 3) 硬拒
    const rHop = await mesh.sendMessage({
      fromPeer: 'antigravity',
      toPeer: 'claude-code',
      body: '超跳数测试',
      hops: 3,
      maxHops: 3,
    });
    assert.equal(rHop.ok, false);
    assert.equal(rHop.code, 'LOOP_PREVENTED');
    assert.equal(rHop.reason, 'MAX_HOPS_EXCEEDED');

    // 2) routeTrace 包含目标节点 → 成环硬拒
    const rCycle = await mesh.sendMessage({
      fromPeer: 'codex',
      toPeer: 'antigravity',
      body: '成环转发测试',
      hops: 2,
      routeTrace: ['antigravity', 'claude-code'],
    });
    assert.equal(rCycle.ok, false);
    assert.equal(rCycle.code, 'LOOP_PREVENTED');
    assert.equal(rCycle.reason, 'ROUTE_CYCLE');

    // 3) 自发自收硬拒
    const rSelf = await mesh.sendMessage({
      fromPeer: 'dsh',
      toPeer: 'dsh',
      body: '自环消息',
    });
    assert.equal(rSelf.ok, false);
    assert.equal(rSelf.code, 'LOOP_PREVENTED');
    assert.equal(rSelf.reason, 'SELF_LOOP');

    // 4) 连续 reply 超过 maxHops=3 时在最后一跳自动熔断，防止跨平台 AI 互相客套死循环
    const m0 = await mesh.sendMessage({ fromPeer: 'antigravity', toPeer: 'claude-code', body: 'round 0' });
    assert.equal(m0.ok, true); // hops=0
    const m1 = await mesh.replyMessage({ messageId: m0.id, fromPeer: 'claude-code', body: 'round 1' });
    assert.equal(m1.ok, true); // hops=1
    const m2 = await mesh.replyMessage({ messageId: m1.id, fromPeer: 'antigravity', body: 'round 2' });
    assert.equal(m2.ok, true); // hops=2
    const m3 = await mesh.replyMessage({ messageId: m2.id, fromPeer: 'claude-code', body: 'round 3' });
    assert.equal(m3.ok, false);
    assert.equal(m3.code, 'LOOP_PREVENTED');

    // 5) 宪章脱敏闸：正文、标题、嵌套 payload 中的 sk- / Bearer / 敏感键必须彻底打码
    const fakeSk = 'sk-proj-TestSecretKey9876543210abcdef';
    const fakeBearer = 'tok_VerySecretBearerValue1234567890';
    const fakePwd = 'SuperSecretPassphrase9988';

    const secRes = await mesh.sendMessage({
      fromPeer: 'antigravity',
      toPeer: 'claude-code',
      kind: 'task',
      title: `调试令牌 ${fakeSk}`,
      body: `请检查 Authorization: Bearer ${fakeBearer} 与密钥 ${fakeSk} 的鉴权问题`,
      payload: {
        apiKey: fakeSk,
        nested: {
          password: fakePwd,
          note: `header Bearer ${fakeBearer}`,
        },
        safeField: 'normal-value-ok',
      },
    });

    assert.equal(secRes.ok, true);
    assert.equal(secRes.redacted, true);
    assert.equal(secRes.message.title.includes(fakeSk), false);
    assert.equal(secRes.message.body.includes(fakeSk), false);
    assert.equal(secRes.message.body.includes(fakeBearer), false);
    assert.equal(secRes.message.payload.apiKey, '***');
    assert.equal(secRes.message.payload.nested.password, '***');
    assert.equal(secRes.message.payload.nested.note.includes(fakeBearer), false);
    assert.equal(secRes.message.payload.safeField, 'normal-value-ok');

    // 核验磁盘 messages.jsonl 全文件 0 处出现任意明文凭据
    const diskText = fs.readFileSync(path.join(dir, 'federation', 'messages.jsonl'), 'utf8');
    assert.equal(diskText.includes(fakeSk), false, '磁盘严禁落盘明文 sk- 密钥');
    assert.equal(diskText.includes(fakeBearer), false, '磁盘严禁落盘明文 Bearer 令牌');
    assert.equal(diskText.includes(fakePwd), false, '磁盘严禁落盘明文 password');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 测试 4：4 个联邦 MCP 工具端到端调用 ─────────────────────────────────────

test('4. 4 个联邦 MCP 工具（soul_federation_peers / send / inbox / reply）端到端调用', async () => {
  const dir = makeTempDir('as-fed-t4-');
  try {
    assert.equal(FEDERATION_MCP_TOOL_DEFS.length, 4);
    assert.deepEqual(
      FEDERATION_MCP_TOOL_DEFS.map((t) => t.name),
      [...FEDERATION_MCP_TOOL_NAMES],
    );

    const mesh = createFederationMesh({ dataDir: dir });
    mesh.registerPeer({ id: 'antigravity', platform: 'antigravity' });
    mesh.registerPeer({ id: 'zcode', platform: 'zcode' });

    // 1) soul_federation_peers
    const peersRaw = await handleFederationMcpTool('soul_federation_peers', { includeTopology: true }, { mesh });
    const peersRes = JSON.parse(peersRaw);
    assert.equal(peersRes.ok, true);
    assert.equal(peersRes.readonly, true);
    assert.ok(peersRes.peers.some((p) => p.id === 'zcode' && p.status === 'online'));
    assert.ok(peersRes.topology && peersRes.topology.stats);

    // 2) soul_federation_send
    const sendRaw = await handleFederationMcpTool('soul_federation_send', {
      fromPeer: 'antigravity',
      toPeer: 'zcode',
      kind: 'handoff',
      title: '交接 UI 微调任务',
      body: '请 ZCode 审阅联调文档并反馈意见。',
      priority: 'high',
    }, { mesh });
    const sendRes = JSON.parse(sendRaw);
    assert.equal(sendRes.ok, true);
    assert.equal(sendRes.status, 'queued-inbox');

    // 3) soul_federation_inbox
    const inboxRaw = await handleFederationMcpTool('soul_federation_inbox', {
      peer: 'zcode',
      unreadOnly: true,
      limit: 10,
    }, { mesh });
    const inboxRes = JSON.parse(inboxRaw);
    assert.equal(inboxRes.ok, true);
    assert.equal(inboxRes.messages.length, 1);
    assert.equal(inboxRes.messages[0].id, sendRes.id);

    // 4) soul_federation_reply
    const replyRaw = await handleFederationMcpTool('soul_federation_reply', {
      messageId: sendRes.id,
      fromPeer: 'zcode',
      body: '审阅完成，结构清晰无阻断项。',
      status: 'completed',
      result: { approved: true },
    }, { mesh });
    const replyRes = JSON.parse(replyRaw);
    assert.equal(replyRes.ok, true);
    assert.equal(replyRes.correlationId, sendRes.correlationId);
    assert.equal(replyRes.routedTo, 'antigravity');

    // 验证 Antigravity 通过 MCP 收到回复
    const agyRaw = await handleFederationMcpTool('soul_federation_inbox', {
      peer: 'antigravity',
      unreadOnly: true,
      markRead: true,
    }, { mesh });
    const agyRes = JSON.parse(agyRaw);
    assert.equal(agyRes.messages.length, 1);
    assert.equal(agyRes.messages[0].replyTo, sendRes.id);
    assert.equal(agyRes.messages[0].payload.result.approved, true);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 测试 5：Soul 侧 peer-watchdog-plugin 3 级自愈状态机 + 熔断 + 0 源码修改 ──

test('5. peer-watchdog-plugin：PluginHost 挂载 + 连续 3 次失联快照 + 10 分钟最多 3 次指数退避熔断 + 人工审批提案 + 0 源码修改', async () => {
  const dir = makeTempDir('as-wd-t5-');
  const dshAppDir = path.join(dir, 'dsh-install');
  const dshSourceFile = path.join(dshAppDir, 'app', '2.1.0', 'src', 'main.mjs');
  const dshPrevFile = path.join(dshAppDir, 'app', '2.0.9', 'src', 'main.mjs');
  const dshLogFile = path.join(dir, 'dsh-runtime.log');

  try {
    // 准备模拟对端目录与含敏感词的日志（用于验证脱敏采样与 0 源码修改）
    fs.mkdirSync(path.dirname(dshSourceFile), { recursive: true });
    fs.mkdirSync(path.dirname(dshPrevFile), { recursive: true });
    fs.writeFileSync(path.join(dshAppDir, 'app', 'current.txt'), '2.1.0\n', 'utf8');
    fs.writeFileSync(dshSourceFile, 'export const version = "2.1.0"; // DO NOT MUTATE\n', 'utf8');
    fs.writeFileSync(dshPrevFile, 'export const version = "2.0.9"; // PREVIOUS GOOD\n', 'utf8');
    fs.writeFileSync(dshLogFile, 'ERROR upstream failed with Bearer leaked_token_999999 and sk-live-secret888888\n', 'utf8');

    const sourceHashBefore = sha256File(dshSourceFile);
    const prevHashBefore = sha256File(dshPrevFile);

    let now = 1_700_000_000_000;
    let peerAlive = false;
    const launchCalls = [];

    const plugin = createPeerWatchdogPlugin({
      dataDir: dir,
      nowFn: () => now,
      config: {
        autoStartTimer: false,
        autoHeal: true,
        appDir: dshAppDir,
        logFiles: [dshLogFile],
        launcherId: 'dsh.exe',
        failThreshold: 3,
        circuitWindowMs: 10 * 60 * 1000,
        maxHealsInWindow: 3,
        backoffScheduleMs: [5000, 15000, 45000],
      },
      probeFn: async () => (
        peerAlive
          ? { ok: true, latencyMs: 12, wsConnected: true }
          : { ok: false, latencyMs: 3001, wsConnected: false, error: 'ECONNREFUSED 127.0.0.1:65334' }
      ),
      launcherFn: async (peerCfg, ctx) => {
        launchCalls.push({ at: now, peerId: peerCfg.id, attempt: ctx.attempt, backoffMs: ctx.backoffMs });
        return { ok: true, pid: 50000 + ctx.attempt };
      },
    });

    // 验证插件元数据与 PluginHost 真实挂载
    assert.equal(plugin.id, 'peer-watchdog');
    assert.equal(plugin.category, 'resilience');

    const host = new PluginHost({ dataDir: dir, builtinPlugins: [plugin] });
    const act = await host.activate('peer-watchdog');
    assert.equal(act.ok, true);

    // 验证 3 个工具与 3 条 HTTP 路由注册成功
    assert.equal(host.tools.tools.has('dualcore_status'), true);
    assert.equal(host.tools.tools.has('dualcore_heal_now'), true);
    assert.equal(host.tools.tools.has('dualcore_rollback'), true);
    assert.ok(host.matchRoute('GET', '/api/p/watchdog/status'));
    assert.ok(host.matchRoute('POST', '/api/p/watchdog/probe'));
    assert.ok(host.matchRoute('POST', '/api/p/watchdog/heal'));

    // 连续失联 1 次、2 次 → degraded，不触发拉回
    const p1 = await plugin.probeNow('dsh');
    assert.equal(p1.state, 'degraded');
    assert.equal(p1.consecutiveFailures, 1);
    assert.equal(launchCalls.length, 0);

    now += 1000;
    const p2 = await plugin.probeNow('dsh');
    assert.equal(p2.state, 'degraded');
    assert.equal(p2.consecutiveFailures, 2);
    assert.equal(launchCalls.length, 0);

    // 第 3 次失联 → 落盘崩溃诊断快照 + 第 1 次拉回（退避 5s）
    now += 1000;
    const p3 = await plugin.probeNow('dsh');
    assert.equal(p3.state, 'healing');
    assert.equal(p3.heal.code, 'HEAL_LAUNCHED');
    assert.equal(p3.heal.backoffMs, 5000);
    assert.equal(launchCalls.length, 1);

    // 校验诊断快照落盘且日志尾段已脱敏（不含明文凭据）
    const incidentsFile = path.join(dir, 'watchdog', 'incidents.jsonl');
    assert.equal(fs.existsSync(incidentsFile), true);
    const incRaw = fs.readFileSync(incidentsFile, 'utf8');
    assert.equal(incRaw.includes('leaked_token_999999'), false);
    assert.equal(incRaw.includes('sk-live-secret888888'), false);
    assert.ok(incRaw.includes('ECONNREFUSED'));

    // 冷却期内（仅过了 2s < 5s）再次失联 → 退避拦截，不重复拉回
    now += 2000;
    const pCooldown = await plugin.probeNow('dsh');
    assert.equal(pCooldown.heal.code, 'BACKOFF_COOLDOWN');
    assert.equal(launchCalls.length, 1);

    // 超过第 1 次退避 5s → 第 2 次拉回（退避 15s）
    now += 4000;
    const p4 = await plugin.probeNow('dsh');
    assert.equal(p4.heal.code, 'HEAL_LAUNCHED');
    assert.equal(p4.heal.attempt, 2);
    assert.equal(p4.heal.backoffMs, 15000);
    assert.equal(launchCalls.length, 2);

    // 超过第 2 次退避 15s → 第 3 次拉回（退避 45s）
    now += 16000;
    const p5 = await plugin.probeNow('dsh');
    assert.equal(p5.heal.code, 'HEAL_LAUNCHED');
    assert.equal(p5.heal.attempt, 3);
    assert.equal(p5.heal.backoffMs, 45000);
    assert.equal(launchCalls.length, 3);

    // 10 分钟窗口内已满 3 次，再次失联 → 熔断跳闸 circuit-open！绝不再拉回！
    now += 46000;
    const pCircuit = await plugin.probeNow('dsh');
    assert.equal(pCircuit.state, 'circuit-open');
    assert.equal(pCircuit.rescueNeeded, true);
    assert.equal(pCircuit.heal.code, 'CIRCUIT_OPEN');
    assert.equal(launchCalls.length, 3, '熔断跳闸后严禁继续自动拉起');

    // 验证生成的人工审批修复提案与跨宿主安全红线
    const proposal = pCircuit.heal.patchProposal;
    assert.ok(proposal);
    assert.equal(proposal.policy, HOST_MUTATION_POLICY);
    assert.equal(proposal.policy, 'read-only-proposal');
    assert.equal(proposal.requiresHumanApproval, true);
    assert.equal(proposal.autoApplied, false);
    assert.equal(proposal.autoRestarted, false);
    assert.deepEqual(pCircuit.heal.rollback.versions, ['2.0.9']);

    // 核验对端源码 0 修改
    assert.equal(sha256File(dshSourceFile), sourceHashBefore);
    assert.equal(sha256File(dshPrevFile), prevHashBefore);

    // 通过工具 dualcore_rollback 执行原子指针回滚（2.1.0 -> 2.0.9）
    const rbToolRes = await host.tools.execute('dualcore_rollback', { peerId: 'dsh', reason: '熔断后回滚至稳定版' });
    assert.equal(rbToolRes.ok, true);
    const rbParsed = JSON.parse(rbToolRes.content);
    assert.equal(rbParsed.ok, true);
    assert.equal(rbParsed.fromVersion, '2.1.0');
    assert.equal(rbParsed.toVersion, '2.0.9');
    assert.equal(rbParsed.sourceCodeModified, false);
    assert.equal(fs.readFileSync(path.join(dshAppDir, 'app', 'current.txt'), 'utf8').trim(), '2.0.9');
    // 回滚后源码文件依然 0 修改
    assert.equal(sha256File(dshSourceFile), sourceHashBefore);
    assert.equal(sha256File(dshPrevFile), prevHashBefore);

    await host.deactivate('peer-watchdog');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 测试 6：DSH 侧 soul-watchdog.mjs 对称守护 + 原子回滚 1.3.0 -> 1.2.6 ─────

test('6. DSH 侧 soul-watchdog.mjs：模拟 Soul 宕机 → 崩溃日志采集与脱敏 → 退避拉回 → 熔断后原子回滚 app/current.txt (1.3.0 -> 1.2.6)', async () => {
  const dir = makeTempDir('as-dsh-wd-t6-');
  const soulRoot = path.join(dir, 'AgentSoul');
  const dataDir = path.join(soulRoot, 'data');
  const v130Entry = path.join(soulRoot, 'app', '1.3.0', 'src', 'index.mjs');
  const v126Entry = path.join(soulRoot, 'app', '1.2.6', 'src', 'index.mjs');

  try {
    // 构造模拟 AgentSoul 安装目录结构（current.txt = 1.3.0，含上一健康版本 1.2.6）
    fs.mkdirSync(path.dirname(v130Entry), { recursive: true });
    fs.mkdirSync(path.dirname(v126Entry), { recursive: true });
    fs.mkdirSync(dataDir, { recursive: true });
    fs.writeFileSync(path.join(soulRoot, 'app', 'current.txt'), '1.3.0\n', 'utf8');
    fs.writeFileSync(v130Entry, '// soul payload 1.3.0\nconsole.log("1.3.0");\n', 'utf8');
    fs.writeFileSync(v126Entry, '// soul payload 1.2.6\nconsole.log("1.2.6");\n', 'utf8');

    // 构造崩溃前的 shutdown.log 与 loop-stall.log（刻意混入伪凭据验证脱敏）
    fs.writeFileSync(
      path.join(dataDir, 'shutdown.log'),
      JSON.stringify({ at: '2026-12-02T10:00:00Z', graceful: false, reason: 'uncaught: Bearer secret_soul_tok_12345' }) + '\n',
      'utf8',
    );
    fs.writeFileSync(
      path.join(dataDir, 'loop-stall.log'),
      JSON.stringify({ at: '2026-12-02T09:59:58Z', stallMs: 1840, phase: 'index-sync', note: 'sk-test-abcdef123456' }) + '\n',
      'utf8',
    );

    const hash130 = sha256File(v130Entry);
    const hash126 = sha256File(v126Entry);

    let now = 1_700_100_000_000;
    const launches = [];

    const wd = createSoulWatchdog({
      healthUrl: 'http://127.0.0.1:7310/api/health',
      soulRoot,
      dataDir,
      autoHeal: true,
      autoRollbackOnCircuitOpen: false, // 显式测试手动/触发回滚闭环
      failThreshold: 3,
      circuitWindowMs: 10 * 60 * 1000,
      maxHealsInWindow: 3,
      backoffScheduleMs: [5000, 15000, 45000],
      nowFn: () => now,
      probeFn: async () => ({ ok: false, latencyMs: 3000, error: 'fetch failed: ECONNREFUSED' }),
      launcherFn: async (plan, ctx) => {
        launches.push({ at: now, command: plan.command, args: plan.args, launcher: plan.launcher, attempt: ctx.attempt });
        return { ok: true, pid: 61000 + ctx.attempt, launcher: plan.launcher };
      },
    });

    // 失联 1、2 次 → degraded
    assert.equal((await wd.probeNow()).phase, 'degraded');
    now += 1000;
    assert.equal((await wd.probeNow()).phase, 'degraded');
    assert.equal(launches.length, 0);

    // 第 3 次失联 → 采集 shutdown.log / loop-stall.log 快照 + 第 1 次受控拉起（验证自动解析到 node + app/1.3.0/src/index.mjs）
    now += 1000;
    const r1 = await wd.probeNow();
    assert.equal(r1.phase, 'healing');
    assert.equal(r1.heal.code, 'HEAL_LAUNCHED');
    assert.equal(launches.length, 1);
    assert.ok(launches[0].args[0].endsWith(path.join('1.3.0', 'src', 'index.mjs')));
    assert.ok(r1.snapshot.logs.shutdown.lines.length >= 1);
    assert.ok(r1.snapshot.logs.loopStall.lines.length >= 1);
    assert.equal(r1.snapshot.currentVersion, '1.3.0');
    assert.deepEqual(r1.snapshot.availableRollbackVersions, ['1.2.6']);

    // 校验快照落盘且明文凭据已被脱敏
    const incDisk = fs.readFileSync(wd.files.incidentsFile, 'utf8');
    assert.equal(incDisk.includes('secret_soul_tok_12345'), false);
    assert.equal(incDisk.includes('sk-test-abcdef123456'), false);

    // 退避 5s → 第 2 次拉起；退避 15s → 第 3 次拉起
    now += 6000;
    const r2 = await wd.probeNow();
    assert.equal(r2.heal.code, 'HEAL_LAUNCHED');
    assert.equal(r2.heal.attempt, 2);

    now += 16000;
    const r3 = await wd.probeNow();
    assert.equal(r3.heal.code, 'HEAL_LAUNCHED');
    assert.equal(r3.heal.attempt, 3);
    assert.equal(launches.length, 3);

    // 超过 3 次熔断上限 → 跳闸 circuit-open，停止拉起
    now += 46000;
    const rOpen = await wd.probeNow();
    assert.equal(rOpen.phase, 'circuit-open');
    assert.equal(rOpen.rescueNeeded, true);
    assert.equal(rOpen.heal.code, 'CIRCUIT_OPEN');
    assert.equal(launches.length, 3, '跳闸后不得继续拉起 Soul');
    assert.equal(rOpen.heal.patchProposal.requiresHumanApproval, true);
    assert.equal(rOpen.heal.patchProposal.autoApplied, false);
    assert.equal(rOpen.heal.patchProposal.policy, 'read-only-proposal');

    // 执行原子指针回滚：1.3.0 -> 1.2.6
    const rb = wd.rollback({ reason: '1.3.0 反复崩溃，原子回滚到上一健康版本' });
    assert.equal(rb.ok, true);
    assert.equal(rb.fromVersion, '1.3.0');
    assert.equal(rb.toVersion, '1.2.6');
    assert.equal(rb.sourceCodeModified, false);
    assert.equal(rb.hostMutationPolicy, 'read-only-proposal');

    // 核验磁盘 current.txt 已原子切换为 1.2.6，且两个版本目录源码 0 改动
    assert.equal(fs.readFileSync(path.join(soulRoot, 'app', 'current.txt'), 'utf8').trim(), '1.2.6');
    assert.equal(sha256File(v130Entry), hash130);
    assert.equal(sha256File(v126Entry), hash126);

    // 核验回滚回执落盘
    assert.equal(fs.existsSync(wd.files.rollbacksFile), true);
    const rbLog = fs.readFileSync(wd.files.rollbacksFile, 'utf8');
    assert.ok(rbLog.includes('"fromVersion":"1.3.0"') && rbLog.includes('"toVersion":"1.2.6"'));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 测试 7：PluginHost 动态 HTTP 路由端到端 + 白名单拦截 + 自动熔断回滚 ─────

test('7. peer-watchdog HTTP 路由（status/probe/heal）+ 非白名单启动器拦截 + soul-watchdog autoRollbackOnCircuitOpen', async () => {
  const dir = makeTempDir('as-wd-t7-');
  const soulRoot = path.join(dir, 'AgentSoulAutoRb');
  let srv = null;
  try {
    // 1) 验证 peer-watchdog 通过 PluginHost.dispatchRoute 暴露的 3 条 HTTP 路由
    let now = 1_700_200_000_000;
    const plugin = createPeerWatchdogPlugin({
      dataDir: dir,
      nowFn: () => now,
      config: {
        autoStartTimer: false,
        autoHeal: true,
        launcherId: 'dsh.exe',
        failThreshold: 2,
      },
      probeFn: async () => ({ ok: true, latencyMs: 7, wsConnected: true }),
      launcherFn: async () => ({ ok: true, pid: 77777 }),
    });

    const host = new PluginHost({ dataDir: dir, builtinPlugins: [plugin] });
    await host.activate('peer-watchdog');

    srv = await startHttpTestServer(async (req, res) => {
      const handled = await host.dispatchRoute(req, res);
      if (!handled) res.writeHead(404).end();
    });

    const rStatus = await fetch(`${srv.baseUrl}/api/p/watchdog/status`);
    assert.equal(rStatus.status, 200);
    const jStatus = await rStatus.json();
    assert.equal(jStatus.ok, true);
    assert.equal(jStatus.hostMutationPolicy, 'read-only-proposal');

    const rProbe = await fetch(`${srv.baseUrl}/api/p/watchdog/probe`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ peerId: 'dsh' }),
    });
    assert.equal(rProbe.status, 200);
    const jProbe = await rProbe.json();
    assert.equal(jProbe.ok, true);
    assert.equal(jProbe.state, 'healthy');

    const rHeal = await fetch(`${srv.baseUrl}/api/p/watchdog/heal`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ peerId: 'dsh' }),
    });
    assert.equal(rHeal.status, 200);
    const jHeal = await rHeal.json();
    assert.equal(jHeal.ok, true);
    assert.equal(jHeal.code, 'HEAL_LAUNCHED');

    await host.deactivate('peer-watchdog');

    // 2) 验证非白名单启动器（含 Shell 注入）被硬拒
    let badLaunched = false;
    const badPlugin = createPeerWatchdogPlugin({
      dataDir: dir,
      config: {
        autoStartTimer: false,
        autoHeal: true,
        launcherId: 'cmd.exe; rm -rf /',
        failThreshold: 1,
      },
      probeFn: async () => ({ ok: false, error: 'down' }),
      launcherFn: async () => { badLaunched = true; return { ok: true }; },
    });
    const badRes = await badPlugin.probeNow('dsh');
    assert.equal(badLaunched, false, '非白名单/注入命令严禁被拉起');
    assert.equal(badRes.heal.code, 'LAUNCHER_NOT_WHITELISTED');
    assert.equal(badRes.state, 'circuit-open');

    // 3) 验证 DSH 侧 soul-watchdog 的 autoRollbackOnCircuitOpen 自动原子回滚
    fs.mkdirSync(path.join(soulRoot, 'app', '1.3.0', 'src'), { recursive: true });
    fs.mkdirSync(path.join(soulRoot, 'app', '1.2.6', 'src'), { recursive: true });
    fs.writeFileSync(path.join(soulRoot, 'app', 'current.txt'), '1.3.0\n', 'utf8');
    fs.writeFileSync(path.join(soulRoot, 'app', '1.3.0', 'src', 'index.mjs'), '// v1.3.0\n', 'utf8');
    fs.writeFileSync(path.join(soulRoot, 'app', '1.2.6', 'src', 'index.mjs'), '// v1.2.6\n', 'utf8');

    let t2 = 1_700_300_000_000;
    const wdAuto = createSoulWatchdog({
      soulRoot,
      autoHeal: true,
      autoRollbackOnCircuitOpen: true,
      failThreshold: 1,
      maxHealsInWindow: 1,
      backoffScheduleMs: [1000],
      nowFn: () => t2,
      probeFn: async () => ({ ok: false, error: 'crash' }),
      launcherFn: async () => ({ ok: false, crashOnStart: true, error: 'immediate exit 1' }),
    });
    const autoOpen = await wdAuto.probeNow();
    assert.equal(autoOpen.phase, 'circuit-open');
    assert.equal(autoOpen.heal.code, 'CIRCUIT_OPEN');
    assert.equal(fs.readFileSync(path.join(soulRoot, 'app', 'current.txt'), 'utf8').trim(), '1.2.6');
  } finally {
    if (srv) await srv.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
