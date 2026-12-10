import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { createQuestionStore } from '../src/tools/ask.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { createChatPairing } from '../src/chat/pairing.mjs';
import { createMobileServer } from '../src/chat/mobile.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function cleanupDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

/** 轻量零依赖 RFC 6455 测试客户端（支持自定义头、文本帧、Ping/Pong 与 HTTP 拒绝码捕获）。 */
function connectWs({ port, path: reqPath = '/api/acp/ws', headers = {} }) {
  return new Promise((resolve, reject) => {
    const key = crypto.randomBytes(16).toString('base64');
    const socket = net.createConnection({ host: '127.0.0.1', port });
    let headerBuf = Buffer.alloc(0);
    let upgraded = false;
    let frameBuf = Buffer.alloc(0);
    const inbox = [];
    const pongs = [];
    const waiters = [];
    let closed = false;

    const notifyWaiters = () => {
      while (waiters.length) {
        const w = waiters[0];
        const idx = inbox.findIndex(w.pred);
        if (idx >= 0) {
          waiters.shift();
          clearTimeout(w.timer);
          w.resolve(inbox.splice(idx, 1)[0]);
        } else {
          break;
        }
      }
    };

    const sendRawFrame = (opcode, payloadBuf) => {
      const len = payloadBuf.length;
      const mask = crypto.randomBytes(4);
      let head;
      if (len < 126) {
        head = Buffer.from([0x80 | opcode, 0x80 | len]);
      } else if (len < 65536) {
        head = Buffer.alloc(4);
        head[0] = 0x80 | opcode; head[1] = 0x80 | 126; head.writeUInt16BE(len, 2);
      } else {
        head = Buffer.alloc(10);
        head[0] = 0x80 | opcode; head[1] = 0x80 | 127;
        head.writeUInt32BE(0, 2); head.writeUInt32BE(len, 6);
      }
      const masked = Buffer.allocUnsafe(len);
      for (let i = 0; i < len; i++) masked[i] = payloadBuf[i] ^ mask[i & 3];
      socket.write(Buffer.concat([head, mask, masked]));
    };

    const drainFrames = () => {
      while (frameBuf.length >= 2) {
        const b0 = frameBuf[0], b1 = frameBuf[1];
        const opcode = b0 & 0x0f;
        let len = b1 & 0x7f;
        let off = 2;
        if (len === 126) {
          if (frameBuf.length < 4) return;
          len = frameBuf.readUInt16BE(2); off = 4;
        } else if (len === 127) {
          if (frameBuf.length < 10) return;
          len = frameBuf.readUInt32BE(2) * 2 ** 32 + frameBuf.readUInt32BE(6); off = 10;
        }
        if (frameBuf.length < off + len) return;
        const payload = frameBuf.subarray(off, off + len);
        frameBuf = frameBuf.subarray(off + len);
        if (opcode === 0x1) {
          try { inbox.push(JSON.parse(payload.toString('utf8'))); } catch { /* ignore */ }
          notifyWaiters();
        } else if (opcode === 0xa) {
          pongs.push(payload.toString('utf8'));
        } else if (opcode === 0x8) {
          closed = true;
          try { socket.end(); } catch {}
        }
      }
    };

    socket.once('connect', () => {
      const hdrs = {
        Host: `127.0.0.1:${port}`,
        Upgrade: 'websocket',
        Connection: 'Upgrade',
        'Sec-WebSocket-Version': '13',
        'Sec-WebSocket-Key': key,
        ...headers,
      };
      let raw = `GET ${reqPath} HTTP/1.1\r\n`;
      for (const [k, v] of Object.entries(hdrs)) {
        if (v !== undefined && v !== null) raw += `${k}: ${v}\r\n`;
      }
      raw += '\r\n';
      socket.write(raw);
    });

    socket.on('data', (chunk) => {
      if (!upgraded) {
        headerBuf = Buffer.concat([headerBuf, chunk]);
        const sep = headerBuf.indexOf('\r\n\r\n');
        if (sep < 0) return;
        const headText = headerBuf.subarray(0, sep).toString('utf8');
        const rest = headerBuf.subarray(sep + 4);
        const lines = headText.split('\r\n');
        const statusMatch = /^HTTP\/1\.\d\s+(\d+)/.exec(lines[0] || '');
        const status = statusMatch ? Number(statusMatch[1]) : 0;
        const respHeaders = {};
        for (const ln of lines.slice(1)) {
          const i = ln.indexOf(':');
          if (i > 0) respHeaders[ln.slice(0, i).trim().toLowerCase()] = ln.slice(i + 1).trim();
        }

        if (status !== 101) {
          let bodyBuf = rest;
          const finishReject = () => {
            let json = null;
            try { json = JSON.parse(bodyBuf.toString('utf8')); } catch {}
            resolve({ upgraded: false, status, headers: respHeaders, body: bodyBuf.toString('utf8'), json });
          };
          socket.on('data', (d) => { bodyBuf = Buffer.concat([bodyBuf, d]); });
          socket.once('end', finishReject);
          socket.once('close', finishReject);
          return;
        }

        upgraded = true;
        frameBuf = rest;
        const client = {
          upgraded: true,
          status: 101,
          headers: respHeaders,
          inbox,
          pongs,
          sendJson: (obj) => sendRawFrame(0x1, Buffer.from(JSON.stringify(obj), 'utf8')),
          sendRawText: (str) => sendRawFrame(0x1, Buffer.from(str, 'utf8')),
          sendPing: (txt = 'hb') => sendRawFrame(0x9, Buffer.from(txt, 'utf8')),
          waitFor: (pred, timeoutMs = 4000) => {
            const idx = inbox.findIndex(pred);
            if (idx >= 0) return Promise.resolve(inbox.splice(idx, 1)[0]);
            return new Promise((resW, rejW) => {
              const timer = setTimeout(() => {
                const wi = waiters.findIndex((x) => x.resolve === resW);
                if (wi >= 0) waiters.splice(wi, 1);
                rejW(new Error('WS waitFor timeout; buffered=' + JSON.stringify(inbox)));
              }, timeoutMs);
              waiters.push({ pred, resolve: resW, timer });
            });
          },
          rpc: (id, method, params) => {
            client.sendJson({ jsonrpc: '2.0', id, method, params });
            return client.waitFor((m) => m && m.id === id && ('result' in m || 'error' in m));
          },
          close: () => {
            if (closed) return;
            closed = true;
            try { socket.destroy(); } catch {}
          },
        };
        drainFrames();
        resolve(client);
        return;
      }
      frameBuf = Buffer.concat([frameBuf, chunk]);
      drainFrames();
    });

    socket.once('error', (err) => {
      if (!upgraded) reject(err);
    });
  });
}

function createMockLedgerService() {
  const rows = [
    { rowId: 1, t: '2026-12-01T08:00:00Z', type: 'fact', text: '喜欢喝乌龙茶', ref: null },
    { rowId: 2, t: '2026-12-02T09:30:00Z', type: 'promise', text: '周五前把模块 A 日志整理好', ref: 'v4log:s_seed#seq=1' },
    { rowId: 3, t: '2026-12-03T11:00:00Z', type: 'fact', text: 'AgentSoul 单主权威模型已确定', ref: null },
  ];
  return {
    all: () => rows.slice(),
    getByRowId: (id) => rows.find((r) => r.rowId === Number(id)) || null,
  };
}

describe('PC 端通用 ACP v1 Server (/api/acp/ws) 完整契约测试', () => {
  it('1. 升级鉴权拦截（401 / 403 / 404 / 421 / query拒收）与 101 + Ping/Pong 心跳保活', async () => {
    const dir = makeTmpDir('soul-acp-ws-auth-');
    let server;
    try {
      const store = new SessionStore(dir);
      const pairing = createChatPairing({ dataDir: dir });
      const { code } = pairing.newCode();
      const redeemed = pairing.redeem(code, '测试手机');
      assert.equal(redeemed.ok, true);

      const cfg = { dataDir: dir, chat: { host: '127.0.0.1', port: 0, auth: 'pairing', remoteAcp: { enabled: true } } };
      server = createMobileServer({ store, loop: null, config: cfg, pairing });
      await new Promise((r) => server.listen(0, '127.0.0.1', r));
      const port = server.address().port;

      // 1) 未带凭证 -> 401 PAIRING_REQUIRED
      const r401 = await connectWs({ port });
      assert.equal(r401.upgraded, false);
      assert.equal(r401.status, 401);
      assert.equal(r401.json?.code, 'PAIRING_REQUIRED');

      // 2) 带查询串 -> 400 QUERY_NOT_ALLOWED（凭证绝不进 URL）
      const r400 = await connectWs({ port, path: '/api/acp/ws?token=abc', headers: { Authorization: `Bearer ${redeemed.token}` } });
      assert.equal(r400.upgraded, false);
      assert.equal(r400.status, 400);
      assert.equal(r400.json?.code, 'QUERY_NOT_ALLOWED');

      // 3) 非法 Host -> 421
      const r421 = await connectWs({ port, headers: { Host: 'evil.example.com', Authorization: `Bearer ${redeemed.token}` } });
      assert.equal(r421.upgraded, false);
      assert.equal(r421.status, 421);

      // 4) 跨源 Origin -> 403 FORBIDDEN_ORIGIN
      const rOrigin = await connectWs({
        port,
        headers: { Origin: 'https://evil.example.com', Authorization: `Bearer ${redeemed.token}` },
      });
      assert.equal(rOrigin.upgraded, false);
      assert.equal(rOrigin.status, 403);
      assert.equal(rOrigin.json?.code, 'FORBIDDEN_ORIGIN');

      // 5) 原生无 Origin + Bearer 凭证 -> 101 + Acp-Connection-Id + Ping/Pong + JSON-RPC 异常码
      const ws = await connectWs({ port, headers: { Authorization: `Bearer ${redeemed.token}` } });
      assert.equal(ws.upgraded, true);
      assert.ok(ws.headers['acp-connection-id']?.startsWith('acp_'));

      ws.sendPing('ping-20s');
      await new Promise((r) => setTimeout(r, 60));
      assert.deepEqual(ws.pongs, ['ping-20s']);

      // 坏 JSON -> -32700；数组批量 -> -32600；未知方法 -> -32601
      ws.sendRawText('{bad json');
      const eParse = await ws.waitFor((m) => m.error?.code === -32700);
      assert.equal(eParse.id, null);
      ws.sendRawText('[{"jsonrpc":"2.0","id":1,"method":"initialize"}]');
      const eBatch = await ws.waitFor((m) => m.error?.code === -32600);
      assert.equal(eBatch.error.code, -32600);
      const eUnknown = await ws.rpc(99, 'unknown/method', {});
      assert.equal(eUnknown.error?.code, -32601);
      ws.close();

      // 6) 已配对但关闭远程 -> 403 REMOTE_DISABLED
      server.chatSettings.remoteAcp.disabled = true;
      const rDisabled = await connectWs({ port, headers: { Authorization: `Bearer ${redeemed.token}` } });
      assert.equal(rDisabled.upgraded, false);
      assert.equal(rDisabled.status, 403);
      assert.equal(rDisabled.json?.code, 'REMOTE_DISABLED');
      server.chatSettings.remoteAcp.disabled = false;

      // 7) 撤销设备后立即失效 -> 401 PAIRING_REQUIRED
      pairing.revoke(redeemed.device.id);
      const rRevoked = await connectWs({ port, headers: { Authorization: `Bearer ${redeemed.token}` } });
      assert.equal(rRevoked.upgraded, false);
      assert.equal(rRevoked.status, 401);
      assert.equal(rRevoked.json?.code, 'PAIRING_REQUIRED');

      // 8) 端点未开 -> 404 NOT_FOUND
      server.chatSettings.remoteAcp.enabled = false;
      const r404 = await connectWs({ port });
      assert.equal(r404.upgraded, false);
      assert.equal(r404.status, 404);
      assert.equal(r404.json?.code, 'NOT_FOUND');
    } finally {
      if (server) {
        try { server.acpWsServer?.dispose(); } catch {}
        try { server.close(); } catch {}
      }
      cleanupDir(dir);
    }
  });

  it('2. 标准 ACP 会话流、requestId 幂等、afterSeq 增量回放、扩展查询与主动想起', async () => {
    const dir = makeTmpDir('soul-acp-ws-flow-');
    let server;
    try {
      const soulDocsDir = path.join(dir, 'soul');
      fs.mkdirSync(soulDocsDir, { recursive: true });
      fs.writeFileSync(path.join(soulDocsDir, 'notes.md'), '第一行记录\n单主权威架构要点：PC为统合中心\n第三行尾巴\n', 'utf8');

      const store = new SessionStore(dir);
      const tools = new ToolRegistry();
      const qstore = createQuestionStore({ file: path.join(dir, 'questions.json') });
      const pairing = createChatPairing({ dataDir: dir });
      const { code } = pairing.newCode();
      const { token } = pairing.redeem(code, '梦鸾手机');

      let extTurnCount = 0;
      const runtime = createHarnessRuntime({
        loop: { async turn() { throw new Error('native loop unused'); } },
        store,
        tools,
        questionStore: qstore,
        config: { dataDir: dir, harness: { defaultPermissionMode: 'default' } },
      });
      runtime.registerTurnBackend({
        id: 'acp-mock-ext',
        providerId: 'acp:mock',
        name: 'Mock CLI',
        protocol: 'acp-v1',
        listModels: () => [{
          provider: 'acp:mock',
          providerName: 'Mock CLI',
          model: 'mock-m1',
          label: 'Mock M1',
          supportsReasoning: true,
          reasoningEfforts: ['low', 'high', 'xhigh'],
        }],
        async runTurn(ctx) {
          extTurnCount += 1;
          ctx.onEvent({ kind: 'delta', type: 'reasoning', delta: '思考一下…' });
          ctx.onEvent({ kind: 'hmm_push', ptr: '墨:1', snippet: '喜欢喝乌龙茶', weight: 0.91 });
          ctx.onEvent({ kind: 'tool', callId: 'tc_r1', name: 'read_file', args: { path: 'notes.md' } });
          ctx.onEvent({ kind: 'tool_result', callId: 'tc_r1', name: 'read_file', ok: true, content: '读取完成' });
          ctx.onEvent({ kind: 'delta', type: 'text', delta: `回复:${ctx.text}` });
          return { ok: true, text: `回复:${ctx.text}`, steps: 2 };
        },
      });

      const ledgerService = createMockLedgerService();
      const cfg = { dataDir: dir, chat: { host: '127.0.0.1', port: 0, auth: 'pairing', remoteAcp: { enabled: true } } };
      server = createMobileServer({
        store, loop: null, config: cfg, pairing,
        harnessRuntime: runtime, questionStore: qstore, ledgerService,
      });
      await new Promise((r) => server.listen(0, '127.0.0.1', r));
      const port = server.address().port;

      const ws = await connectWs({ port, headers: { Authorization: `Bearer ${token}` } });
      assert.equal(ws.upgraded, true);

      // 1) initialize 握手与扩展声明
      const init = await ws.rpc(1, 'initialize', { protocolVersion: 1, clientCapabilities: {} });
      assert.equal(init.result.protocolVersion, 1);
      assert.equal(init.result.agentCapabilities.loadSession, true);
      const extMeta = init.result.agentCapabilities._meta['dev.agentsoul/ext'];
      assert.equal(extMeta.version, 1);
      assert.ok(extMeta.defaultCwd);
      assert.deepEqual(extMeta.methods, [
        '_dev.agentsoul/ledger/list',
        '_dev.agentsoul/echo/search',
        '_dev.agentsoul/pointer/open',
      ]);
      assert.deepEqual(extMeta.notifications, ['_dev.agentsoul/memory_recall']);

      // 2) session/new + session/set_config_option 切到外部 CLI 模型 + 思考档位
      const created = await ws.rpc(2, 'session/new', { cwd: extMeta.defaultCwd, mcpServers: [] });
      const sid = created.result.sessionId;
      assert.ok(sid);
      assert.equal(created.result.modes.currentModeId, 'default');

      const setM = await ws.rpc(3, 'session/set_config_option', {
        sessionId: sid, configId: 'model', value: 'acp:mock::mock-m1',
      });
      assert.ok(Array.isArray(setM.result.configOptions));
      const setEff = await ws.rpc(4, 'session/set_config_option', {
        sessionId: sid, configId: 'effort', value: 'xhigh',
      });
      assert.ok(Array.isArray(setEff.result.configOptions));

      // 3) session/prompt + 流式事件 + _dev.agentsoul/memory_recall + requestId 幂等去重
      const p1 = await ws.rpc(5, 'session/prompt', {
        sessionId: sid,
        prompt: [{ type: 'text', text: '测试单主权威' }],
        _meta: { 'dev.agentsoul/requestId': 'm-req-001' },
      });
      assert.equal(p1.result.stopReason, 'end_turn');
      assert.equal(extTurnCount, 1);
      assert.ok(ws.inbox.some((m) => m.method === '_dev.agentsoul/memory_recall' && m.params.items[0].ptr === '墨:1'));
      assert.ok(ws.inbox.some((m) => m.method === 'session/update' && m.params.update.sessionUpdate === 'agent_message_chunk'));

      // 重复发送相同 requestId -> 幂等返回 end_turn，绝不跑第二轮
      const pDup = await ws.rpc(6, 'session/prompt', {
        sessionId: sid,
        prompt: [{ type: 'text', text: '测试单主权威' }],
        _meta: { 'dev.agentsoul/requestId': 'm-req-001' },
      });
      assert.equal(pDup.result.stopReason, 'end_turn');
      assert.equal(extTurnCount, 1);

      // 4) session/load 全量回放（验证 seq + requestId）与 afterSeq 增量截断
      ws.inbox.length = 0;
      const loadedAll = await ws.rpc(7, 'session/load', { sessionId: sid, cwd: extMeta.defaultCwd, mcpServers: [] });
      assert.ok(loadedAll.result.modes);
      const replayedUser = ws.inbox.find((m) => m.method === 'session/update' && m.params.update.sessionUpdate === 'user_message_chunk');
      assert.ok(replayedUser);
      assert.equal(replayedUser.params.update._meta['dev.agentsoul/requestId'], 'm-req-001');
      const maxSeq = Math.max(...ws.inbox.filter((m) => m.method === 'session/update').map((m) => m.params.update._meta['dev.agentsoul/seq']));

      ws.inbox.length = 0;
      await ws.rpc(8, 'session/load', {
        sessionId: sid, cwd: extMeta.defaultCwd, mcpServers: [],
        _meta: { 'dev.agentsoul/afterSeq': maxSeq },
      });
      assert.equal(ws.inbox.filter((m) => m.method === 'session/update').length, 0);

      // 不存在会话 -> -32002
      const notFound = await ws.rpc(9, 'session/load', { sessionId: 'no_such_sess', cwd: extMeta.defaultCwd, mcpServers: [] });
      assert.equal(notFound.error.code, -32002);

      // 5) session/list
      const listed = await ws.rpc(10, 'session/list', {});
      assert.ok(listed.result.sessions.some((s) => s.sessionId === sid));

      // 6) 第一期 3 个只读 _dev.agentsoul/* 扩展
      const ledgerPage1 = await ws.rpc(11, '_dev.agentsoul/ledger/list', { after: 0, limit: 2 });
      assert.equal(ledgerPage1.result.rows.length, 2);
      assert.equal(ledgerPage1.result.rows[0].row, 1);
      assert.equal(ledgerPage1.result.hasMore, true);
      assert.deepEqual(ledgerPage1.result.rows[1].refs, ['v4log:s_seed#seq=1']);

      const ledgerPage2 = await ws.rpc(12, '_dev.agentsoul/ledger/list', { after: 2, limit: 10, type: 'fact' });
      assert.equal(ledgerPage2.result.rows.length, 1);
      assert.equal(ledgerPage2.result.rows[0].row, 3);
      assert.equal(ledgerPage2.result.hasMore, false);

      const searchRes = await ws.rpc(13, '_dev.agentsoul/echo/search', {
        query: '单主权威', surfaces: ['sessions', 'ledger', 'docs'], limit: 10,
      });
      const kinds = new Set(searchRes.result.hits.map((h) => h.kind));
      assert.equal(kinds.has('session'), true);
      assert.equal(kinds.has('ledger'), true);
      assert.equal(kinds.has('doc'), true);

      const openLedger = await ws.rpc(14, '_dev.agentsoul/pointer/open', { ptr: '墨:1' });
      assert.equal(openLedger.result.kind, 'ledger');
      assert.equal(openLedger.result.segments[0].text, '喜欢喝乌龙茶');

      const openDoc = await ws.rpc(15, '_dev.agentsoul/pointer/open', { ptr: 'file:soul/notes.md:2', context: 1 });
      assert.equal(openDoc.result.kind, 'doc');
      assert.equal(openDoc.result.segments.length, 3);
      assert.equal(openDoc.result.segments[1].focus, true);

      const openSess = await ws.rpc(16, '_dev.agentsoul/pointer/open', { ptr: `v4log:${sid}#seq=1`, context: 1 });
      assert.equal(openSess.result.kind, 'session');
      assert.ok(openSess.result.segments.some((s) => s.focus && s.text.includes('测试单主权威')));

      // 路径穿越被拒 -> -32602
      const badPtr = await ws.rpc(17, '_dev.agentsoul/pointer/open', { ptr: 'file:soul/../chat-devices.json:1' });
      assert.equal(badPtr.error.code, -32602);

      ws.close();
    } finally {
      if (server) {
        try { server.acpWsServer?.dispose(); } catch {}
        try { server.close(); } catch {}
      }
      cleanupDir(dir);
    }
  });

  it('3. 断线不取消回合 + 重连换新 ID 重发审批 + 审计落盘 + PC 先答撤回手机卡片', async () => {
    const dir = makeTmpDir('soul-acp-ws-approval-');
    let server;
    try {
      const store = new SessionStore(dir);
      const tools = new ToolRegistry();
      const qstore = createQuestionStore({ file: path.join(dir, 'questions.json') });
      const pairing = createChatPairing({ dataDir: dir });
      const { code } = pairing.newCode();
      const { token } = pairing.redeem(code, '测试iPhone');

      const runtime = createHarnessRuntime({
        loop: { async turn() { throw new Error('unused'); } },
        store,
        tools,
        questionStore: qstore,
        config: { dataDir: dir, harness: { defaultPermissionMode: 'default' } },
      });
      runtime.registerTurnBackend({
        id: 'acp-approval-mock',
        providerId: 'acp:appmock',
        name: 'Approval Mock',
        protocol: 'acp-v1',
        listModels: () => [{ provider: 'acp:appmock', model: 'm1', label: 'M1', supportsReasoning: false }],
        async runTurn(ctx) {
          const app = await ctx.requestApproval({
            title: 'run_shell: echo hello',
            detail: 'command: echo hello',
            options: ['允许一次', '本会话允许同类', '拒绝'],
          });
          const out = app && app.ok ? `approved:${app.answer}` : `denied:${app?.decision}`;
          ctx.onEvent({ kind: 'delta', type: 'text', delta: out });
          return { ok: true, text: out, steps: 1 };
        },
      });

      const cfg = { dataDir: dir, chat: { host: '127.0.0.1', port: 0, auth: 'pairing', remoteAcp: { enabled: true } } };
      server = createMobileServer({
        store, loop: null, config: cfg, pairing,
        harnessRuntime: runtime, questionStore: qstore,
      });
      await new Promise((r) => server.listen(0, '127.0.0.1', r));
      const port = server.address().port;

      // 场景 A：手机发起审批回合 → 收到 agent-1 → 断线 → 新连接 resume → 收到新 id agent-2 → 手机点 allow 放行
      const ws1 = await connectWs({ port, headers: { Authorization: `Bearer ${token}` } });
      await ws1.rpc(1, 'initialize', { protocolVersion: 1 });
      const { result: { sessionId: sid } } = await ws1.rpc(2, 'session/new', { cwd: dir, mcpServers: [] });
      await ws1.rpc(3, 'session/set_config_option', { sessionId: sid, configId: 'model', value: 'acp:appmock::m1' });

      ws1.sendJson({
        jsonrpc: '2.0', id: 4, method: 'session/prompt',
        params: { sessionId: sid, prompt: [{ type: 'text', text: '跑命令' }], _meta: { 'dev.agentsoul/requestId': 'req-app-1' } },
      });

      const perm1 = await ws1.waitFor((m) => m.method === 'session/request_permission');
      assert.equal(perm1.params.options.length, 2);
      assert.deepEqual(perm1.params.options.map((o) => o.kind), ['allow_once', 'reject_once']);
      assert.equal(perm1.params._meta['dev.agentsoul/level'], 'L3');
      const firstRpcId = perm1.id;

      // 手机主动断线：PC 回合与未决审批绝不被取消
      ws1.close();
      await new Promise((r) => setTimeout(r, 60));
      assert.equal(qstore.digest(sid).open.length, 1);

      // 手机重连并 resume：必须换全新请求 id 重发审批
      const ws2 = await connectWs({ port, headers: { Authorization: `Bearer ${token}` } });
      await ws2.rpc(1, 'initialize', { protocolVersion: 1 });
      ws2.sendJson({ jsonrpc: '2.0', id: 2, method: 'session/resume', params: { sessionId: sid, cwd: dir, mcpServers: [] } });
      const perm2 = await ws2.waitFor((m) => m.method === 'session/request_permission');
      assert.notEqual(perm2.id, firstRpcId);

      // 手机批准 allow（一次性）
      ws2.sendJson({ jsonrpc: '2.0', id: perm2.id, result: { outcome: { outcome: 'selected', optionId: 'allow' } } });
      const msgChunk = await ws2.waitFor((m) => m.method === 'session/update' && m.params.update.sessionUpdate === 'agent_message_chunk');
      assert.ok(msgChunk.params.update.content.text.includes('approved:'));

      // 校验审批审计落盘
      const auditText = fs.readFileSync(path.join(dir, 'acp-approval-audit.jsonl'), 'utf8');
      assert.ok(auditText.includes('"decision":"allow_once"'));
      assert.ok(auditText.includes('测试iPhone'));

      // 场景 B：PC 本机先答审批，手机立刻收到 $/cancel_request 撤回卡片
      ws2.sendJson({
        jsonrpc: '2.0', id: 5, method: 'session/prompt',
        params: { sessionId: sid, prompt: [{ type: 'text', text: '再跑一次' }], _meta: { 'dev.agentsoul/requestId': 'req-app-2' } },
      });
      const perm3 = await ws2.waitFor((m) => m.method === 'session/request_permission');
      const openQ = qstore.digest(sid).open[0];
      assert.ok(openQ);
      qstore.answer(openQ.id, '拒绝', 'desktop-panel');
      const cancelNotice = await ws2.waitFor((m) => m.method === '$/cancel_request');
      assert.equal(cancelNotice.params.requestId, perm3.id);

      // 手机迟到回包应被静默忽略，回合正常收尾
      ws2.sendJson({ jsonrpc: '2.0', id: perm3.id, result: { outcome: { outcome: 'cancelled' } } });
      const prompt2Res = await ws2.waitFor((m) => m.id === 5 && 'result' in m);
      assert.equal(prompt2Res.result.stopReason, 'end_turn');

      ws2.close();
    } finally {
      if (server) {
        try { server.acpWsServer?.dispose(); } catch {}
        try { server.close(); } catch {}
      }
      cleanupDir(dir);
    }
  });

  it('4. 并发 SESSION_BUSY、session/cancel、$/cancel_request (-32800) 与审批超时撤回', async () => {
    const dir = makeTmpDir('soul-acp-ws-cancel-');
    let server;
    try {
      const store = new SessionStore(dir);
      const tools = new ToolRegistry();
      const qstore = createQuestionStore({ file: path.join(dir, 'questions.json') });
      const pairing = createChatPairing({ dataDir: dir });
      const { code } = pairing.newCode();
      const { token } = pairing.redeem(code, '取消测试机');

      const runtime = createHarnessRuntime({
        loop: { async turn() { throw new Error('unused'); } },
        store,
        tools,
        questionStore: qstore,
        config: { dataDir: dir, harness: { defaultPermissionMode: 'default' } },
      });
      runtime.registerTurnBackend({
        id: 'acp-slow-mock',
        providerId: 'acp:slow',
        name: 'Slow Mock',
        protocol: 'acp-v1',
        listModels: () => [{ provider: 'acp:slow', model: 'm1', label: 'M1', supportsReasoning: false }],
        async runTurn(ctx) {
          if (ctx.text.includes('TIMEOUT_APP')) {
            const app = await ctx.requestApproval({
              title: 'run_shell: timeout test',
              options: ['允许一次', '拒绝'],
            });
            return { ok: true, text: `res:${app?.decision}`, steps: 1 };
          }
          await new Promise((resolve) => {
            if (ctx.signal.aborted) return resolve();
            ctx.signal.addEventListener('abort', () => resolve(), { once: true });
          });
          return { ok: false, aborted: true, reason: 'cancelled', text: '' };
        },
      });

      const cfg = {
        dataDir: dir,
        chat: { host: '127.0.0.1', port: 0, auth: 'pairing', remoteAcp: { enabled: true, approvalTimeoutMs: 140 } },
      };
      server = createMobileServer({
        store, loop: null, config: cfg, pairing,
        harnessRuntime: runtime, questionStore: qstore,
      });
      await new Promise((r) => server.listen(0, '127.0.0.1', r));
      const port = server.address().port;

      const ws = await connectWs({ port, headers: { Authorization: `Bearer ${token}` } });
      await ws.rpc(1, 'initialize', { protocolVersion: 1 });
      const { result: { sessionId: sid } } = await ws.rpc(2, 'session/new', { cwd: dir, mcpServers: [] });
      await ws.rpc(3, 'session/set_config_option', { sessionId: sid, configId: 'model', value: 'acp:slow::m1' });

      // 1) 慢回合运行中，同会话再发不同 requestId -> -32001 SESSION_BUSY
      ws.sendJson({
        jsonrpc: '2.0', id: 10, method: 'session/prompt',
        params: { sessionId: sid, prompt: [{ type: 'text', text: '慢回合1' }], _meta: { 'dev.agentsoul/requestId': 'slow-1' } },
      });
      await new Promise((r) => setTimeout(r, 40));
      const busy = await ws.rpc(11, 'session/prompt', {
        sessionId: sid, prompt: [{ type: 'text', text: '并发抢跑' }], _meta: { 'dev.agentsoul/requestId': 'slow-2' },
      });
      assert.equal(busy.error.code, -32001);
      assert.equal(busy.error.data?.code, 'SESSION_BUSY');

      // 2) session/cancel -> stopReason: 'cancelled'
      ws.sendJson({ jsonrpc: '2.0', method: 'session/cancel', params: { sessionId: sid } });
      const r10 = await ws.waitFor((m) => m.id === 10 && 'result' in m);
      assert.equal(r10.result.stopReason, 'cancelled');

      // 3) $/cancel_request -> -32800
      ws.sendJson({
        jsonrpc: '2.0', id: 20, method: 'session/prompt',
        params: { sessionId: sid, prompt: [{ type: 'text', text: '慢回合2' }], _meta: { 'dev.agentsoul/requestId': 'slow-3' } },
      });
      await new Promise((r) => setTimeout(r, 40));
      ws.sendJson({ jsonrpc: '2.0', method: '$/cancel_request', params: { requestId: 20 } });
      const r20 = await ws.waitFor((m) => m.id === 20 && 'error' in m);
      assert.equal(r20.error.code, -32800);

      // 4) 审批超时自动撤回手机卡片（$/cancel_request）并按拒绝/超时收口
      ws.sendJson({
        jsonrpc: '2.0', id: 30, method: 'session/prompt',
        params: { sessionId: sid, prompt: [{ type: 'text', text: 'TIMEOUT_APP' }], _meta: { 'dev.agentsoul/requestId': 'slow-4' } },
      });
      const perm = await ws.waitFor((m) => m.method === 'session/request_permission');
      const cancelPush = await ws.waitFor((m) => m.method === '$/cancel_request' && m.params.requestId === perm.id);
      assert.equal(cancelPush.params.requestId, perm.id);
      const r30 = await ws.waitFor((m) => m.id === 30 && 'result' in m);
      assert.equal(r30.result.stopReason, 'end_turn');

      ws.close();
    } finally {
      if (server) {
        try { server.acpWsServer?.dispose(); } catch {}
        try { server.close(); } catch {}
      }
      cleanupDir(dir);
    }
  });
});
