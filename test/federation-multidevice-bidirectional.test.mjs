import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { createFederationMesh } from '../src/federation/mesh.mjs';
import { createSessionRouter } from '../src/federation/session-router.mjs';
import { deliverAgySession } from '../plugins/agy-agent-soul-bridge/index.mjs';
import { callTool, setMcpToolDeps, resetFederationInboxNoticeCache, TOOLS } from '../src/adapters/mcp-tools.mjs';
import { SessionStore } from '../src/session/store.mjs';

function makeTmp(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

test('1. localPeersProvider registers native & aurabot as online peers and aurabot route enforces whitelist', async () => {
  const dir = makeTmp('fed-bi-peers-');
  try {
    const store = new SessionStore(dir);
    const sentQq = [];
    const allowGroups = new Set(['90001']);
    const fakeAurabotSvc = {
      async send({ target, text }) {
        const t = String(target || 'private:10001');
        if (t.startsWith('group:') && !allowGroups.has(t.slice(6))) {
          return { ok: false, message: '不在白名单里，不能发' };
        }
        sentQq.push({ target: t, text });
        return { ok: true, message: '发出去了' };
      },
    };

    const mesh = createFederationMesh({
      dataDir: dir,
      localPeersProvider: () => [
        { id: 'native', platform: 'native', label: 'AgentSoul Native', status: 'online', transport: 'local', capabilities: ['native', 'sessionDeliver', 'federation'] },
        { id: 'aurabot', platform: 'aurabot', label: 'Aurabot (QQ)', status: 'online', transport: 'local', capabilities: ['qq', 'qqSend', 'federation'] },
      ],
    });
    const router = createSessionRouter({
      dataDir: dir,
      store,
      federationMesh: mesh,
      aurabotProvider: () => fakeAurabotSvc,
    });
    mesh.setSessionRouter(router);

    const peers = mesh.listPeers();
    const pNative = peers.find((p) => p.id === 'native');
    const pAurabot = peers.find((p) => p.id === 'aurabot');
    assert.ok(pNative && pNative.status === 'online');
    assert.ok(pAurabot && pAurabot.status === 'online');

    // antigravity -> aurabot（别名 qq）白名单群自动直达，无需手传 deliverToSession
    const okSend = await mesh.sendMessage({
      fromPeer: 'antigravity',
      toPeer: 'qq',
      kind: 'message',
      title: '同步',
      body: '白名单消息直达',
      payload: { target: 'group:90001' },
    });
    assert.equal(okSend.ok, true);
    assert.equal(okSend.status, 'delivered-session');
    assert.equal(okSend.sessionDelivery.channel, 'aurabot-send');
    assert.deepEqual(sentQq, [{ target: 'group:90001', text: '白名单消息直达' }]);

    // 非白名单群必须被白名单拒掉且不静默吞错
    const deniedSend = await mesh.sendMessage({
      fromPeer: 'antigravity',
      toPeer: 'aurabot',
      kind: 'message',
      body: '越权群消息',
      payload: { target: 'group:99999' },
    });
    assert.equal(deniedSend.sessionDelivery.ok, false);
    assert.equal(deniedSend.sessionDelivery.code, 'AURABOT_SEND_REJECTED');
    assert.equal(sentQq.length, 1);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('2. QQ(aurabot) -> native -> reply automatically routes back to original QQ chatId', async () => {
  const dir = makeTmp('fed-bi-roundtrip-');
  try {
    const store = new SessionStore(dir);
    const nativeTurns = [];
    const sentQq = [];
    const fakeHarness = {
      async runTurn(sid) {
        nativeTurns.push(sid);
        return { ok: true };
      },
      view() { return { activeTurns: [] }; },
    };
    const fakeAurabotSvc = {
      async send({ target, text }) {
        sentQq.push({ target: target || 'private:10001', text });
        return { ok: true, message: '发出去了' };
      },
    };

    const mesh = createFederationMesh({ dataDir: dir });
    const router = createSessionRouter({
      dataDir: dir,
      store,
      harnessRuntime: fakeHarness,
      federationMesh: mesh,
      aurabotProvider: () => fakeAurabotSvc,
    });
    mesh.setSessionRouter(router);

    // 1) QQ 发起 task 给 native（带 chatId）
    const req = await mesh.sendMessage({
      fromPeer: 'aurabot',
      toPeer: 'native',
      kind: 'task',
      title: '帮查状态',
      body: '查一下主线版本',
      payload: { chatId: 'private:10001' },
    });
    assert.equal(req.ok, true);
    assert.equal(req.status, 'delivered-session');
    assert.equal(nativeTurns.length, 1);

    // 2) native 调 replyMessage 回复 → 自动继承 chatId 并原路回发 QQ！
    const rep = await mesh.replyMessage({
      messageId: req.id,
      fromPeer: 'native',
      body: '当前主线是 2.4.1，全部健康～',
    });
    assert.equal(rep.ok, true);
    assert.equal(rep.routedTo, 'aurabot');
    assert.equal(rep.status, 'delivered-session');
    assert.deepEqual(sentQq, [{ target: 'private:10001', text: '当前主线是 2.4.1，全部健康～' }]);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('3. Dual-track to Antigravity: normal message/reply attaches zero-noise _federationInbox once; task/urgent spawns isolated 信箱工作组 conversation', async () => {
  const dir = makeTmp('fed-bi-agy-');
  const prevMesh = globalThis.__federationMesh;
  try {
    const agyCreates = [];
    const agyUpdates = [];
    const fakeControl = {
      snapshot() {
        return [{
          id: 'host-agy-1',
          host: 'antigravity',
          caps: ['agy-sessions', 'agy-session'],
          stubs: [],
          state: { sessionId: 'agy-main-18', at: new Date().toISOString() },
        }];
      },
      async exec(_hostId, cap, action, args) {
        if (cap === 'agy-session' && action === 'deliver') {
          return deliverAgySession(args, {
            runtime: { lsAddress: '127.0.0.1:9999', csrfToken: 'tok', projectId: 'main-project-uuid-do-not-pollute', conversationId: 'main-18' },
            findProjectIdByWorkspaceHint: () => '',
            callService: async (method, body) => {
              if (method === 'CreateConversation') {
                agyCreates.push(body);
                return { conversation: { id: 'conv-inbox-' + agyCreates.length } };
              }
              if (method === 'UpdateConversation') {
                agyUpdates.push(body);
                return { conversation: { id: body.conversationId, annotations: body.annotations } };
              }
              return {};
            },
          });
        }
        return { ok: false, unsupported: true };
      },
    };

    const mesh = createFederationMesh({ dataDir: dir, control: fakeControl });
    const router = createSessionRouter({ dataDir: dir, control: fakeControl, federationMesh: mesh });
    mesh.setSessionRouter(router);

    // 3a) 普通 message 发给 antigravity：不拉起新会话，安静入信箱
    const normalMsg = await mesh.sendMessage({
      fromPeer: 'native',
      toPeer: 'antigravity',
      kind: 'message',
      title: '同步一声',
      body: '普通回执不需要开新窗口',
    });
    assert.equal(normalMsg.ok, true);
    assert.equal(normalMsg.status, 'queued-inbox');
    assert.equal(agyCreates.length, 0, '普通消息绝不能在 Antigravity 侧栏刷出新对话');

    // 3b) 活跃 Antigravity 调读类 MCP 工具时，首次零打扰附着 _federationInbox，二次同指纹 0 重复，签收后 0 字节
    // 45 = 原 42 + soul_echo_topic_card (v4.5.0) + soul_echo_pulse (v4.5.2) + soul_companion_bus (v4.5.x)
    assert.equal(TOOLS.length, 45);
    for (const added of ['soul_echo_topic_card', 'soul_echo_pulse', 'soul_companion_bus']) {
      assert.ok(TOOLS.some((t) => t.name === added), `missing expected MCP tool: ${added}`);
    }
    resetFederationInboxNoticeCache();
    setMcpToolDeps({ federationMesh: mesh });
    const store = new SessionStore(dir);
    const r1 = JSON.parse(await callTool('soul_health', {}, { store }));
    assert.ok(r1._federationInbox, '首次应附着紧凑 _federationInbox');
    assert.equal(r1._federationInbox.unread, 1);
    assert.equal(r1._federationInbox.latest.id, normalMsg.id);

    const r2 = JSON.parse(await callTool('soul_health', {}, { store }));
    assert.equal(r2._federationInbox, undefined, '同一批未读绝不重复刷屏');

    mesh.ackMessage('antigravity', normalMsg.id);
    const r3 = JSON.parse(await callTool('soul_health', {}, { store }));
    assert.equal(r3._federationInbox, undefined, '0 未读时严格 0 字节');

    // 3c) task 发给 antigravity：自动拉起新会话且落入独立「信箱工作组」，绝不借用主工作区 projectId
    const taskMsg = await mesh.sendMessage({
      fromPeer: 'aurabot',
      toPeer: 'antigravity',
      kind: 'task',
      title: '主人有急事',
      body: '请在信箱工作组处理此任务',
    });
    assert.equal(taskMsg.ok, true);
    assert.equal(taskMsg.status, 'delivered-session');
    assert.equal(agyCreates.length, 1);
    assert.equal(agyCreates[0].projectId, undefined, '未绑定专属项目 UUID 时绝不借用主工作区 rt.projectId 污染侧栏');
    assert.match(agyCreates[0].title, /^\[信箱工作组\] /);
    assert.ok(agyCreates[0].tags.includes('信箱工作组'));
    assert.equal(agyUpdates.length, 1);
    assert.equal(agyUpdates[0].annotations.conversationGroupId, '信箱工作组');

    // 3d) 一旦 Antigravity 里打开过「信箱工作组」目录并被发现项目 UUID，自动精准投进该 projectId
    const matchedCreates = [];
    const resBound = await deliverAgySession(
      { workspace: '信箱工作组', title: '定向投递', message: '进专属项目' },
      {
        runtime: { lsAddress: '127.0.0.1:9999', csrfToken: 'tok', projectId: 'main-project-uuid', conversationId: 'main-18' },
        findProjectIdByWorkspaceHint: (hint) => (String(hint).includes('信箱工作组') ? 'proj-inbox-group-uuid' : ''),
        callService: async (method, body) => {
          if (method === 'CreateConversation') {
            matchedCreates.push(body);
            return { conversation: { id: 'conv-bound-1' } };
          }
          return {};
        },
      },
    );
    assert.equal(resBound.ok, true);
    assert.equal(resBound.projectId, 'proj-inbox-group-uuid');
    assert.equal(matchedCreates[0].projectId, 'proj-inbox-group-uuid');
  } finally {
    setMcpToolDeps({});
    resetFederationInboxNoticeCache();
    globalThis.__federationMesh = prevMesh;
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
