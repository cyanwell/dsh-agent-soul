// test/v421-mobile-acp-memsync-e2e.test.mjs
// AgentSoul v4.2.1-preview 支柱 A：移动端 ↔ PC Core 配对 + MEMSYNC + ACP WS + 控制面热切换全链路端到端集成测试
import { describe, it, after } from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

const ROOT_TMP = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v421-e2e-'));
process.env.AGENT_SOUL_DATA = path.join(ROOT_TMP, 'data');
process.env.DSH_HOME = path.join(ROOT_TMP, 'dsh');
process.env.AURABOT_DATA_DIR = path.join(ROOT_TMP, 'aurabot');
process.env.AURABOT_WORKSPACE = path.join(ROOT_TMP, 'aurabot-ws');
process.env.AGENT_SOUL_SYNC = 'off';
process.env.AURABOT_NO_CONNECT = '1';
process.env.AGENT_SOUL_NO_UPDATE_CHECK = '1';
delete process.env.AGENT_SOUL_READONLY;
delete process.env.AGENT_SOUL_REMOTE_ACP;
delete process.env.AGENT_SOUL_CHAT;

const { SessionStore } = await import('../src/session/store.mjs');
const { ToolRegistry } = await import('../src/tools/registry.mjs');
const { createQuestionStore } = await import('../src/tools/ask.mjs');
const { createHarnessRuntime } = await import('../src/harness/session-runtime.mjs');
const { createLedgerService, SYSTEM_SEED_SESSION_ID } = await import('../src/organs/ledger-service.mjs');
const { startMobileChat, readRemoteAcpState } = await import('../src/chat/mobile.mjs');
const { MEMSYNC_FORMAT, rowHash } = await import('../src/chat/memsync.mjs');
const { createServer } = await import('../src/web/server.mjs');
const { needsAuth } = await import('../src/web/auth.mjs');
const { classifyHttp } = await import('../src/security/write-manifest.mjs');

after(() => {
  delete process.env.AGENT_SOUL_READONLY;
  delete process.env.AGENT_SOUL_REMOTE_ACP;
  try { fs.rmSync(ROOT_TMP, { recursive: true, force: true }); } catch { /* ignore */ }
});

function httpReq({ port, method = 'GET', path: reqPath = '/', headers = {}, body = undefined }) {
  return new Promise((resolve, reject) => {
    const buf = body === undefined
      ? null
      : (Buffer.isBuffer(body) ? body : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body), 'utf8'));
    const req = http.request({
      host: '127.0.0.1',
      port,
      method,
      path: reqPath,
      headers: {
        Host: `127.0.0.1:${port}`,
        ...(buf ? { 'Content-Type': 'application/json', 'Content-Length': buf.length } : {}),
        ...headers,
      },
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { /* ignore */ }
        resolve({ status: res.statusCode, headers: res.headers, text, json });
      });
    });
    req.on('error', reject);
    if (buf) req.write(buf);
    req.end();
  });
}

function connectAcpWs({ port, path: reqPath = '/api/acp/ws', headers = {} }) {
  return new Promise((resolve, reject) => {
    const key = crypto.randomBytes(16).toString('base64');
    const socket = net.createConnection({ host: '127.0.0.1', port });
    let headerBuf = Buffer.alloc(0);
    let upgraded = false;
    let frameBuf = Buffer.alloc(0);
    const inbox = [];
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
        } else if (opcode === 0x8) {
          closed = true;
          try { socket.end(); } catch { /* ignore */ }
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
          const finish = () => {
            let json = null;
            try { json = JSON.parse(bodyBuf.toString('utf8')); } catch { /* ignore */ }
            resolve({ upgraded: false, status, headers: respHeaders, body: bodyBuf.toString('utf8'), json });
          };
          socket.on('data', (d) => { bodyBuf = Buffer.concat([bodyBuf, d]); });
          socket.once('end', finish);
          socket.once('close', finish);
          return;
        }
        upgraded = true;
        frameBuf = rest;
        const client = {
          upgraded: true,
          status: 101,
          headers: respHeaders,
          inbox,
          sendJson: (obj) => sendRawFrame(0x1, Buffer.from(JSON.stringify(obj), 'utf8')),
          waitFor: (pred, timeoutMs = 5000) => {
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
          closeGracefully: () => new Promise((resC) => {
            if (closed) return resC();
            closed = true;
            socket.once('close', () => resC());
            try {
              const closePayload = Buffer.alloc(2);
              closePayload.writeUInt16BE(1000, 0);
              sendRawFrame(0x8, closePayload);
              socket.end();
            } catch {
              try { socket.destroy(); } catch { /* ignore */ }
              resC();
            }
          }),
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

function extractChatCookieToken(setCookieHeader) {
  const list = Array.isArray(setCookieHeader) ? setCookieHeader : (setCookieHeader ? [setCookieHeader] : []);
  for (const raw of list) {
    const m = /(?:^|;\s*)as_chat=([^;]+)/.exec(String(raw));
    if (m && m[1]) return decodeURIComponent(m[1].trim());
  }
  return '';
}

function makeMemsyncRow(row, type, text) {
  const r = {
    row,
    t: '2026-12-14T08:00:00+08:00',
    type,
    text,
    ref: null,
    feel: null,
    by: 'mob01a2b',
    audience: 'self',
    scene: 'direct',
  };
  r.hash = rowHash(r);
  return r;
}

async function waitUntil(fn, timeoutMs = 2000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await fn()) return true;
    await new Promise((r) => setTimeout(r, 25));
  }
  return false;
}

describe('v4.2.1 移动端 ↔ PC Core 全链路 E2E（配对 → MEMSYNC → ACP WS → 控制面热切换与只读门禁）', () => {
  it('完整模拟移动端全生命周期与 PC Core 控制面遥测/热切换/只读 fail-closed', async () => {
    // 0. 静态鉴权与写面登记契约先核验
    assert.equal(needsAuth('/api/pairing/status', 'GET'), true);
    assert.equal(needsAuth('/api/pairing/acp', 'POST'), true);
    assert.equal(classifyHttp('GET', '/api/pairing/status').verdict, 'read');
    assert.equal(classifyHttp('POST', '/api/pairing/acp').verdict, 'write');

    const dataDir = path.join(ROOT_TMP, 'e2e-core');
    fs.mkdirSync(dataDir, { recursive: true });

    const store = new SessionStore(dataDir);
    const tools = new ToolRegistry();
    const qstore = createQuestionStore({ file: path.join(dataDir, 'questions.json') });
    const ledgerService = createLedgerService({ dbPath: path.join(dataDir, 'meta.sqlite') });

    // 预置 PC 本机《墨》账本数据（供 MEMSYNC 拉取与主动想起引用）
    await ledgerService.append({ type: 'fact', text: 'PC 本机偏好：调试完必跑隐私门禁', sessionId: SYSTEM_SEED_SESSION_ID });
    await ledgerService.append({ type: 'gain', text: 'ACP v1 远程灵魂协议已对齐移动端 FFI 18', sessionId: SYSTEM_SEED_SESSION_ID });

    const config = {
      dataDir,
      host: '127.0.0.1',
      port: 0,
      quiet: true,
      chat: {
        enabled: true,
        host: '127.0.0.1',
        port: 0,
        auth: 'pairing',
        memorySync: { accept: 'both', label: 'E2E测试电脑' },
        remoteAcp: { enabled: true, approvalTimeoutMs: 15_000 },
      },
      harness: { defaultPermissionMode: 'default' },
    };

    const runtime = createHarnessRuntime({
      loop: { async turn() { throw new Error('native loop unused in e2e'); } },
      store,
      tools,
      questionStore: qstore,
      config,
    });

    runtime.registerTurnBackend({
      id: 'acp-v421-e2e-mock',
      providerId: 'acp:e2e',
      name: 'E2E Mock Backend',
      protocol: 'acp-v1',
      listModels: () => [{
        provider: 'acp:e2e',
        providerName: 'E2E Mock Backend',
        model: 'e2e-m1',
        label: 'E2E M1',
        supportsReasoning: true,
        reasoningEfforts: ['low', 'high'],
      }],
      async runTurn(ctx) {
        ctx.onEvent({ kind: 'delta', type: 'reasoning', delta: '检索记忆并准备审批…' });
        ctx.onEvent({ kind: 'hmm_push', ptr: '墨:1', snippet: 'PC 本机偏好：调试完必跑隐私门禁', weight: 0.94 });
        const approval = await ctx.requestApproval({
          title: 'run_shell: node --version',
          detail: 'command: node --version',
          options: ['允许一次', '本会话允许同类', '拒绝'],
        });
        const reply = approval && approval.ok
          ? `远程回合完成（审批已放行：${approval.answer}）`
          : `远程回合中止（审批拒绝：${approval?.decision}）`;
        ctx.onEvent({ kind: 'delta', type: 'text', delta: reply });
        return { ok: true, text: reply, steps: 2 };
      },
    });

    let mobileChat = null;
    const coreServer = createServer({
      store,
      loop: null,
      tools,
      config,
      harnessRuntime: runtime,
      ledgerService,
      getMobileChat: () => mobileChat,
    });

    await new Promise((r) => coreServer.listen(0, '127.0.0.1', r));
    const corePort = coreServer.address().port;
    const soulToken = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();
    assert.ok(soulToken.length >= 24, '主服务应生成有效 X-Soul-Token');

    mobileChat = await startMobileChat({
      store,
      loop: null,
      config,
      host: '127.0.0.1',
      port: 0,
      harnessRuntime: runtime,
      questionStore: qstore,
      ledgerService,
    });
    assert.equal(mobileChat.started, true);
    const mobilePort = mobileChat.port;

    try {
      // ── 阶段 1：PC 生成 6 位一次性配对码 → 移动端 HTTP 兑换设备 Bearer token ──
      const pairCodeObj = mobileChat.pairing.newCode();
      assert.match(pairCodeObj.code, /^\d{6}$/);

      // 配对码存在期间查询 /api/pairing/status 绝不能回显 6 位配对码明文
      const stBeforePair = await httpReq({
        port: corePort,
        method: 'GET',
        path: '/api/pairing/status',
        headers: { 'X-Soul-Token': soulToken },
      });
      assert.equal(stBeforePair.status, 200);
      assert.ok(stBeforePair.json.pendingCode, '应标示存在未用配对码元数据');
      assert.ok(!stBeforePair.text.includes(pairCodeObj.code), '绝不能泄露 6 位配对码明文');

      // 移动端 POST /api/pair 兑换凭证
      const redeemRes = await httpReq({
        port: mobilePort,
        method: 'POST',
        path: '/api/pair',
        body: { code: pairCodeObj.code, label: 'Pixel-9-Pro-E2E' },
      });
      assert.equal(redeemRes.status, 200);
      assert.equal(redeemRes.json?.ok, true);
      assert.equal(redeemRes.json?.device?.label, 'Pixel-9-Pro-E2E');
      const mobileBearerToken = extractChatCookieToken(redeemRes.headers['set-cookie']);
      assert.ok(mobileBearerToken.length >= 32, '应从 Set-Cookie 拿到移动端设备凭证');

      // 同一 6 位配对码二次兑换必须失败（一次性）
      const replayCode = await httpReq({
        port: mobilePort,
        method: 'POST',
        path: '/api/pair',
        body: { code: pairCodeObj.code, label: 'Replay-Phone' },
      });
      assert.equal(replayCode.status, 403);
      assert.equal(replayCode.json?.error, 'PAIRING_FAILED');

      // ── 阶段 2：查询 GET /api/pairing/status 验证 remoteAcp 字段真实非空且零凭据泄露 ──
      const unauthStatus = await httpReq({ port: corePort, method: 'GET', path: '/api/pairing/status' });
      assert.equal(unauthStatus.status, 401, '未带 X-Soul-Token 访问 /api/pairing/status 必须 401');

      const pairStatus = await httpReq({
        port: corePort,
        method: 'GET',
        path: '/api/pairing/status',
        headers: { 'X-Soul-Token': soulToken },
      });
      assert.equal(pairStatus.status, 200);
      assert.equal(pairStatus.json.ok, true);
      assert.equal(pairStatus.json.started, true);
      assert.equal(pairStatus.json.devices.length, 1);
      assert.equal(pairStatus.json.devices[0].label, 'Pixel-9-Pro-E2E');

      const acp = pairStatus.json.remoteAcp;
      assert.ok(acp && typeof acp === 'object', 'remoteAcp 对象必须存在');
      assert.equal(acp.enabled, true);
      assert.equal(acp.wsPath, '/api/acp/ws');
      assert.equal(acp.protocolVersion, 1);
      assert.equal(acp.activeConnections, 0);
      assert.equal(acp.activeSessions, 0);
      assert.equal(acp.pendingApprovals, 0);
      assert.ok(Array.isArray(acp.lanUrls) && acp.lanUrls.length >= 1, 'lanUrls 应非空');
      assert.equal(acp.memsyncEnabled, true);

      // 零凭据泄露断言
      assert.ok(!pairStatus.text.includes(pairCodeObj.code), '严禁泄露配对码');
      assert.ok(!pairStatus.text.includes(mobileBearerToken), '严禁泄露移动端 Bearer token');
      assert.ok(!pairStatus.text.includes(soulToken), '严禁泄露主服务 X-Soul-Token');
      assert.ok(!/"tokenHash"|"privateKey"|"secret"/i.test(pairStatus.text), '严禁暴露哈希或私钥字段');

      // ── 阶段 3：MEMSYNC 双向增量同步（status → export → import）与幂等/内容去重 ──
      const mobileInstanceId = 'a1b2c3d4'.repeat(4);
      const memStatus0 = await httpReq({
        port: mobilePort,
        method: 'GET',
        path: `/api/memory/status?instance=${mobileInstanceId}`,
        headers: { 'X-Chat-Token': mobileBearerToken },
      });
      assert.equal(memStatus0.status, 200);
      assert.equal(memStatus0.json.format, MEMSYNC_FORMAT);
      assert.equal(memStatus0.json.accept, 'both');
      assert.match(memStatus0.json.firstRowHash, /^[0-9a-f]{64}$/);
      assert.equal(memStatus0.json.received, null);

      const memExport1 = await httpReq({
        port: mobilePort,
        method: 'GET',
        path: '/api/memory/export?after=0&limit=50',
        headers: { 'X-Chat-Token': mobileBearerToken },
      });
      assert.equal(memExport1.status, 200);
      assert.equal(memExport1.json.format, MEMSYNC_FORMAT);
      assert.equal(memExport1.json.rows.length, 2);
      for (const r of memExport1.json.rows) {
        assert.equal(r.hash, rowHash(r), 'PC 导出行 hash 必须符合 MEMSYNC canonical 规范');
      }

      const mobRow1 = makeMemsyncRow(1, 'fact', '手机端记录：地铁上灵感先落盘');
      const mobRow2 = makeMemsyncRow(2, 'gain', '手机端已跑通 FFI 18 远程协议');
      const mobFirstRowHash = crypto.createHash('sha256')
        .update(`${mobRow1.t}\n${mobRow1.type}\n${mobRow1.text}`)
        .digest('hex');

      const pushPage1 = {
        format: MEMSYNC_FORMAT,
        origin: {
          instanceId: mobileInstanceId,
          kind: 'mobile',
          label: 'Pixel-9-Pro-E2E',
          firstRowHash: mobFirstRowHash,
        },
        after: 0,
        next: 2,
        hasMore: false,
        rows: [mobRow1, mobRow2],
        skipped: [],
        filtered: 0,
      };
      const pushRaw1 = Buffer.from(JSON.stringify(pushPage1), 'utf8');

      const imp1 = await httpReq({
        port: mobilePort,
        method: 'POST',
        path: '/api/memory/import',
        headers: { 'X-Chat-Token': mobileBearerToken },
        body: pushRaw1,
      });
      assert.equal(imp1.status, 200);
      assert.deepEqual(imp1.json, { ok: true, imported: 2, skipped: [], lastRow: 2, replayed: false });

      // 整页重放幂等去重
      const impReplay = await httpReq({
        port: mobilePort,
        method: 'POST',
        path: '/api/memory/import',
        headers: { 'X-Chat-Token': mobileBearerToken },
        body: pushRaw1,
      });
      assert.equal(impReplay.status, 200);
      assert.equal(impReplay.json.replayed, true);
      assert.equal(impReplay.json.imported, 0);

      // 不同 row 但相同 type+text → DUP_CONTENT 去重
      const dupContentRow = makeMemsyncRow(3, 'fact', '手机端记录：地铁上灵感先落盘');
      const pushPage2 = {
        ...pushPage1,
        after: 2,
        next: 3,
        rows: [dupContentRow],
      };
      const impDupContent = await httpReq({
        port: mobilePort,
        method: 'POST',
        path: '/api/memory/import',
        headers: { 'X-Chat-Token': mobileBearerToken },
        body: pushPage2,
      });
      assert.equal(impDupContent.status, 200);
      assert.equal(impDupContent.json.imported, 0);
      assert.deepEqual(impDupContent.json.skipped, [{ row: 3, reason: 'DUP_CONTENT' }]);

      // 验证防回声：导入行绝不再被导出，同时 status 返回最新进度
      const memExport2 = await httpReq({
        port: mobilePort,
        method: 'GET',
        path: '/api/memory/export?after=0&limit=50',
        headers: { 'X-Chat-Token': mobileBearerToken },
      });
      assert.equal(memExport2.json.rows.length, 2);
      assert.ok(memExport2.json.filtered >= 2, '手机导入行必须被防回声过滤');

      const memStatus1 = await httpReq({
        port: mobilePort,
        method: 'GET',
        path: `/api/memory/status?instance=${mobileInstanceId}`,
        headers: { 'X-Chat-Token': mobileBearerToken },
      });
      assert.equal(memStatus1.json.received.rows, 2);
      assert.equal(memStatus1.json.received.lastRow, 3);

      // ── 阶段 4：移动端携 Bearer token 连接 /api/acp/ws → 完整对话+主动想起+审批 → 实时遥测跳变与归零 ──
      const ws = await connectAcpWs({
        port: mobilePort,
        headers: { Authorization: `Bearer ${mobileBearerToken}` },
      });
      assert.equal(ws.upgraded, true);
      assert.ok(ws.headers['acp-connection-id']?.startsWith('acp_'));

      // 连接建立后 activeConnections 跳变为 1
      assert.equal(mobileChat.getAcpStatus().activeConnections, 1);
      assert.equal(mobileChat.getAcpStatus().activeSessions, 0);

      const initRes = await ws.rpc(1, 'initialize', { protocolVersion: 1, clientCapabilities: {} });
      assert.equal(initRes.result.protocolVersion, 1);
      assert.ok(initRes.result.agentCapabilities._meta['dev.agentsoul/ext'].notifications.includes('_dev.agentsoul/memory_recall'));

      const newSessRes = await ws.rpc(2, 'session/new', { cwd: dataDir, mcpServers: [] });
      const sid = newSessRes.result.sessionId;
      assert.ok(sid);

      // 会话创建后 activeSessions 跳变为 1，并在 /api/pairing/status 实时可见
      const stActive = await httpReq({
        port: corePort,
        method: 'GET',
        path: '/api/pairing/status',
        headers: { 'X-Soul-Token': soulToken },
      });
      assert.equal(stActive.json.remoteAcp.activeConnections, 1);
      assert.equal(stActive.json.remoteAcp.activeSessions, 1);

      await ws.rpc(3, 'session/set_config_option', {
        sessionId: sid,
        configId: 'model',
        value: 'acp:e2e::e2e-m1',
      });

      ws.sendJson({
        jsonrpc: '2.0',
        id: 4,
        method: 'session/prompt',
        params: {
          sessionId: sid,
          prompt: [{ type: 'text', text: '帮我检查一下 node 版本' }],
          _meta: { 'dev.agentsoul/requestId': 'e2e-req-001' },
        },
      });

      // 捕获主动想起通知与工具审批请求
      const recallNotice = await ws.waitFor((m) => m.method === '_dev.agentsoul/memory_recall');
      assert.equal(recallNotice.params.sessionId, sid);
      assert.equal(recallNotice.params.items[0].ptr, '墨:1');

      const permReq = await ws.waitFor((m) => m.method === 'session/request_permission');
      assert.deepEqual(permReq.params.options.map((o) => o.kind), ['allow_once', 'reject_once']);

      // 审批挂起期间 pendingApprovals 跳变为 1
      assert.equal(mobileChat.getAcpStatus().pendingApprovals, 1);
      const stPending = await httpReq({
        port: corePort,
        method: 'GET',
        path: '/api/pairing/status',
        headers: { 'X-Soul-Token': soulToken },
      });
      assert.equal(stPending.json.remoteAcp.pendingApprovals, 1);

      // 移动端放行一次性审批
      ws.sendJson({
        jsonrpc: '2.0',
        id: permReq.id,
        result: { outcome: { outcome: 'selected', optionId: 'allow' } },
      });

      const msgChunk = await ws.waitFor(
        (m) => m.method === 'session/update' && m.params?.update?.sessionUpdate === 'agent_message_chunk'
      );
      assert.ok(msgChunk.params.update.content.text.includes('审批已放行'));

      const promptDone = await ws.waitFor((m) => m.id === 4 && 'result' in m);
      assert.equal(promptDone.result.stopReason, 'end_turn');
      assert.equal(mobileChat.getAcpStatus().pendingApprovals, 0);

      // 正常关闭 WS 后，连接数与会话数均实时归零
      await ws.closeGracefully();
      const settledZero = await waitUntil(() => {
        const s = mobileChat.getAcpStatus();
        return s.activeConnections === 0 && s.activeSessions === 0 && s.pendingApprovals === 0;
      });
      assert.equal(settledZero, true, 'WS 关闭后 activeConnections/activeSessions/pendingApprovals 必须归零');

      const stAfterClose = await httpReq({
        port: corePort,
        method: 'GET',
        path: '/api/pairing/status',
        headers: { 'X-Soul-Token': soulToken },
      });
      assert.equal(stAfterClose.json.remoteAcp.activeConnections, 0);
      assert.equal(stAfterClose.json.remoteAcp.activeSessions, 0);
      assert.equal(stAfterClose.json.remoteAcp.pendingApprovals, 0);

      // ── 阶段 5：POST /api/pairing/acp 热切换 enabled:false + 持久化 + 鉴权/只读门禁 ──
      // 5a) 鉴权与输入校验
      const noTokPost = await httpReq({
        port: corePort,
        method: 'POST',
        path: '/api/pairing/acp',
        body: { enabled: false },
      });
      assert.equal(noTokPost.status, 401);

      const queryTokPost = await httpReq({
        port: corePort,
        method: 'POST',
        path: `/api/pairing/acp?token=${encodeURIComponent(soulToken)}`,
        body: { enabled: false },
      });
      assert.equal(queryTokPost.status, 401);
      assert.equal(queryTokPost.json?.code, 'QUERY_TOKEN_FORBIDDEN');

      const badBodyPost = await httpReq({
        port: corePort,
        method: 'POST',
        path: '/api/pairing/acp',
        headers: { 'X-Soul-Token': soulToken },
        body: { enabled: 'false' },
      });
      assert.equal(badBodyPost.status, 400);
      assert.equal(badBodyPost.json?.code, 'INVALID_ENABLED');

      // 5b) 热切换 enabled: false 并持久化
      const toggleOff = await httpReq({
        port: corePort,
        method: 'POST',
        path: '/api/pairing/acp',
        headers: { 'X-Soul-Token': soulToken },
        body: { enabled: false },
      });
      assert.equal(toggleOff.status, 200);
      assert.equal(toggleOff.json.ok, true);
      assert.equal(toggleOff.json.persisted, true);
      assert.equal(toggleOff.json.remoteAcp.enabled, false);

      // 持久化文件已真实落盘
      const persistedOff = readRemoteAcpState(dataDir);
      assert.ok(persistedOff && persistedOff.enabled === false, 'remote-acp-state.json 必须持久化 enabled=false');

      // 新 WS 握手必须立刻被拒（404 NOT_FOUND）
      const wsRejected = await connectAcpWs({
        port: mobilePort,
        headers: { Authorization: `Bearer ${mobileBearerToken}` },
      });
      assert.equal(wsRejected.upgraded, false);
      assert.equal(wsRejected.status, 404);
      assert.equal(wsRejected.json?.code, 'NOT_FOUND');

      // 5c) AGENT_SOUL_READONLY=1 时 POST /api/pairing/acp 严格 403 fail-closed（GET /api/pairing/status 仍可读）
      process.env.AGENT_SOUL_READONLY = '1';
      try {
        const roPost = await httpReq({
          port: corePort,
          method: 'POST',
          path: '/api/pairing/acp',
          headers: { 'X-Soul-Token': soulToken },
          body: { enabled: true },
        });
        assert.equal(roPost.status, 403);
        assert.equal(roPost.json?.code, 'SOUL_READONLY');
        assert.equal(roPost.json?.reason, 'UNAVAILABLE');
        assert.equal(readRemoteAcpState(dataDir)?.enabled, false, '只读拒绝后绝不能改盘');

        const roGet = await httpReq({
          port: corePort,
          method: 'GET',
          path: '/api/pairing/status',
          headers: { 'X-Soul-Token': soulToken },
        });
        assert.equal(roGet.status, 200);
        assert.equal(roGet.json.remoteAcp.enabled, false);
      } finally {
        delete process.env.AGENT_SOUL_READONLY;
      }

      // 5d) 退出只读后重新开启 enabled: true → 新 WS 握手立刻恢复 101
      const toggleOn = await httpReq({
        port: corePort,
        method: 'POST',
        path: '/api/pairing/acp',
        headers: { 'X-Soul-Token': soulToken },
        body: { enabled: true },
      });
      assert.equal(toggleOn.status, 200);
      assert.equal(toggleOn.json.remoteAcp.enabled, true);
      assert.equal(readRemoteAcpState(dataDir)?.enabled, true);

      const wsReopened = await connectAcpWs({
        port: mobilePort,
        headers: { Authorization: `Bearer ${mobileBearerToken}` },
      });
      assert.equal(wsReopened.upgraded, true);
      await wsReopened.closeGracefully();
    } finally {
      try { mobileChat?.stop?.(); } catch { /* ignore */ }
      await new Promise((r) => coreServer.close(r));
      try { ledgerService.close(); } catch { /* ignore */ }
      try { store.closeAll?.(); } catch { /* ignore */ }
    }
  });
});
