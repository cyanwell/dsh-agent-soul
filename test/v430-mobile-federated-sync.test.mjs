// test/v430-mobile-federated-sync.test.mjs
// AgentSoul v4.3 移动端联邦记忆召回、门牌只读回取、ACP 混合检索升级与配对 QR 载荷协议单测
import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { createChatPairing, buildPairingQrPayload, presentedChatTokens } from '../src/chat/pairing.mjs';
import { createMobileServer } from '../src/chat/mobile.mjs';
import { handleChatAdmin } from '../src/chat/admin-http.mjs';
import { createExtensionsHandler, sanitizeOutboundText } from '../src/acp-server/extensions.mjs';
import { redactBeforePersist } from '../src/security/audience-policy.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { createLedgerService, SYSTEM_SEED_SESSION_ID } from '../src/organs/ledger-service.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function cleanupDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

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

describe('v4.3 移动端联邦记忆、门牌只读回取与配对 QR 协议', () => {
  it('4.4 paired automatic delivery keeps the pointer without changing a manual search',async()=>{
    const dataDir=makeTmpDir('echo-440-paired-');
    const store=new SessionStore(dataDir);
    const pairing=createChatPairing({dataDir});
    const {code}=pairing.newCode();
    const {token}=pairing.redeem(code,'Fixture phone');
    const config={dataDir,chat:{host:'127.0.0.1',port:0,auth:'pairing'}};
    const dbPath=path.join(dataDir,'meta.sqlite');
    const db=openMetaStore({path:dbPath,mode:'readwrite'});db.close();
    const ledgerService=createLedgerService({dbPath});
    const fact='AuroraStageGallery 海湾舞台艺术展览馆于2016年正式关闭。';
    await ledgerService.append({type:'fact',text:fact,sessionId:SYSTEM_SEED_SESSION_ID});
    const server=createMobileServer({store,loop:null,config,pairing,ledgerService});
    try{
      await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
      async function lookup(event,automatic=false){
        const res=await httpReq({port:server.address().port,method:'POST',path:'/api/memory/recall',
          headers:{'X-Chat-Token':token},
          body:{query:'AuroraStageGallery 海湾舞台艺术展览馆何时'+event+'？',limit:4,mode:'hybrid',
            ...(automatic?{delivery:'automatic'}:{})}});
        assert.equal(res.status,200);
        assert(res.json?.items?.length);
        return res.json;
      }
      const manual=await lookup('成立');
      const held=await lookup('成立',true);
      const direct=await lookup('关闭',true);
      assert.match(manual.items[0].snippet,/2016/);
      assert.equal(held.items[0].snippet,manual.items[0].snippet);
      assert.equal(held.items[0].answerCaution,'event');
      assert.equal(manual.items[0].answerCaution,undefined);
      assert.equal(held.deliveryReview.held,0);
      assert.equal(held.deliveryReview.advisories.event,1);
      assert.equal(held.items[0].ptr,manual.items[0].ptr);
      assert.equal(held.items[0].score,manual.items[0].score);
      assert.match(direct.items[0].snippet,/2016/);
      assert.match((await lookup('成立')).items[0].snippet,/2016/);
    } finally {
      server.acpWsServer?.dispose();server.close();store.closeAll();ledgerService.close?.();cleanupDir(dataDir);
    }
  });

  it('1. POST /api/memory/recall：鉴权（X-Chat-Token / Bearer）、CSRF 拦截、混合检索、脱敏与只读放行', async () => {
    const dir = makeTmpDir('soul-v430-recall-');
    let server;
    const prevRo = process.env.AGENT_SOUL_READONLY;
    try {
      // 准备 meta.sqlite + SQLite 账本《墨》
      const dbPath = path.join(dir, 'meta.sqlite');
      const meta = openMetaStore({ path: dbPath, mode: 'readwrite' });
      meta.close();
      const ledger = createLedgerService({ dbPath });
      const fakeKey1 = 'sk-test-example-abcdefghijklmnop';
      const fakeWinPath = ['C:', 'Users', 'example', 'vault', 'secret.txt'].join('\\');
      const fakeWinHomePrefix = ['C:', 'Users', 'example'].join('\\');
      await ledger.append({
        type: 'fact',
        text: `星云跃迁协议代号 AURORA_V43，凭证样本 ${fakeKey1} 与路径 ${fakeWinPath}`,
        sessionId: SYSTEM_SEED_SESSION_ID,
      });

      const store = new SessionStore(dir);
      const created = store.create('联邦架构讨论');
      store.append(created.id, FRAME.USER, {
        text: '我们决定用星云跃迁协议 AURORA_V43 做三态联邦记忆同步',
      });
      store.append(created.id, FRAME.ASSISTANT, {
        text: '收到，AURORA_V43 以电脑端记忆为主，离线时手机独立运行。',
      });

      const pairing = createChatPairing({ dataDir: dir });
      const { code } = pairing.newCode();
      const { token } = pairing.redeem(code, 'Galaxy Z Fold5');
      assert.ok(token);

      // 验证 presentedChatTokens 同时支持 Bearer 与 X-Chat-Token
      assert.deepEqual(
        presentedChatTokens({ headers: { authorization: `Bearer ${token}` } }),
        [token],
      );

      const cfg = { dataDir: dir, chat: { host: '127.0.0.1', port: 0, auth: 'pairing' } };
      server = createMobileServer({ store, loop: null, config: cfg, pairing, ledgerService: ledger });
      await new Promise((r) => server.listen(0, '127.0.0.1', r));
      const port = server.address().port;

      // (a) 未配对 -> 401 PAIRING_REQUIRED
      const r401 = await httpReq({
        port, method: 'POST', path: '/api/memory/recall',
        body: { query: 'AURORA_V43' },
      });
      assert.equal(r401.status, 401);
      assert.equal(r401.json?.error, 'PAIRING_REQUIRED');

      // (b) 异源 Origin -> 403 CROSS_ORIGIN
      const r403 = await httpReq({
        port, method: 'POST', path: '/api/memory/recall',
        headers: { Origin: 'https://evil.example.com', 'X-Chat-Token': token },
        body: { query: 'AURORA_V43' },
      });
      assert.equal(r403.status, 403);
      assert.equal(r403.json?.error, 'CROSS_ORIGIN');

      // (c) 空 query -> 400 INVALID_QUERY
      const r400 = await httpReq({
        port, method: 'POST', path: '/api/memory/recall',
        headers: { 'X-Chat-Token': token },
        body: { query: '   ' },
      });
      assert.equal(r400.status, 400);
      assert.equal(r400.json?.error, 'INVALID_QUERY');

      // (d) 合法 X-Chat-Token 调用：命中 PC 记忆 + 出站脱敏（无 sk-... 明文与无用户目录路径）
      const rOk = await httpReq({
        port, method: 'POST', path: '/api/memory/recall',
        headers: { 'X-Chat-Token': token },
        body: { query: 'AURORA_V43', limit: 6, mode: 'hybrid' },
      });
      assert.equal(rOk.status, 200);
      assert.equal(rOk.json?.ok, true);
      assert.equal(rOk.json?.authority, 'pc');
      assert.ok(typeof rOk.json?.ms === 'number' && rOk.json.ms >= 0);
      assert.ok(Array.isArray(rOk.json?.items) && rOk.json.items.length >= 1, '应至少命中 1 条 PC 记忆');
      for (const it of rOk.json.items) {
        assert.equal(it.attributedTo, 'pc');
        assert.ok(it.ptr);
        assert.ok(Array.isArray(it.channels) && it.channels.length >= 1);
        assert.ok(!it.snippet.includes(fakeKey1), '密钥字面量必须被脱敏');
        assert.ok(!it.snippet.includes(fakeWinHomePrefix), '用户绝对路径必须被脱敏');
      }

      // (e) Authorization: Bearer 同样通过 + 只读模式放行只读联邦召回
      process.env.AGENT_SOUL_READONLY = '1';
      const rBearer = await httpReq({
        port, method: 'POST', path: '/api/memory/recall',
        headers: { Authorization: `Bearer ${token}` },
        body: { query: 'AURORA_V43', limit: 4, mode: 'lexical' },
      });
      assert.equal(rBearer.status, 200);
      assert.equal(rBearer.json?.ok, true);
      assert.equal(rBearer.json?.authority, 'pc');
      assert.ok(rBearer.json.items.length >= 1);
    } finally {
      if (prevRo === undefined) delete process.env.AGENT_SOUL_READONLY;
      else process.env.AGENT_SOUL_READONLY = prevRo;
      if (server) {
        try { server.acpWsServer?.dispose(); } catch {}
        try { server.close(); } catch {}
      }
      cleanupDir(dir);
    }
  });

  it('2. GET /api/pointer/open：合法门牌只读回取、脱敏零路径泄露、路径穿越硬拦截', async () => {
    const dir = makeTmpDir('soul-v430-ptr-');
    let server;
    try {
      const dbPath = path.join(dir, 'meta.sqlite');
      const meta = openMetaStore({ path: dbPath, mode: 'readwrite' });
      meta.close();
      const ledger = createLedgerService({ dbPath });
      const fakeKey2 = 'sk-mock-example-9999999999999999';
      const appended = await ledger.append({
        type: 'fact',
        text: '账本第一条：电脑主库真相源路径在 ' + path.join(dir, 'secret.txt') + ' 且禁止泄露 ' + fakeKey2,
        sessionId: SYSTEM_SEED_SESSION_ID,
      });
      const moRowId = appended.rowId ?? appended.row?.rowId ?? ledger.all()[0]?.rowId;
      assert.ok(Number.isInteger(moRowId) && moRowId >= 1, `应写入账本行，实际: ${JSON.stringify(appended)}`);

      const store = new SessionStore(dir);
      const sess = store.create('门牌测试会话');
      const f1 = store.append(sess.id, FRAME.USER, { text: '第一句对话正文：星轨折叠屏适配' });
      store.append(sess.id, FRAME.ASSISTANT, { text: '第二句回复：已记录' });

      const pairing = createChatPairing({ dataDir: dir });
      const { code } = pairing.newCode();
      const { token } = pairing.redeem(code, 'Fold5');
      const cfg = { dataDir: dir, chat: { host: '127.0.0.1', port: 0, auth: 'pairing' } };
      server = createMobileServer({ store, loop: null, config: cfg, pairing, ledgerService: ledger });
      await new Promise((r) => server.listen(0, '127.0.0.1', r));
      const port = server.address().port;

      // (a) 未鉴权 -> 401
      const r401 = await httpReq({ port, path: `/api/pointer/open?ptr=${encodeURIComponent(`墨:${moRowId}`)}` });
      assert.equal(r401.status, 401);

      // (b) 打开账本门牌 墨:<row>
      const rMo = await httpReq({
        port,
        path: `/api/pointer/open?ptr=${encodeURIComponent(`墨:${moRowId}`)}`,
        headers: { 'X-Chat-Token': token },
      });
      assert.equal(rMo.status, 200);
      assert.equal(rMo.json?.ok, true);
      assert.equal(rMo.json?.ptr, `墨:${moRowId}`);
      assert.ok(rMo.json.text.includes('电脑主库真相源'));
      assert.ok(!rMo.text.includes(dir), '响应绝不能暴露本机 dataDir 绝对路径');
      assert.ok(!rMo.text.includes(fakeKey2), '密钥必须被脱敏');
      assert.equal(rMo.json?.meta?.kind, 'ledger');

      // (c) 打开会话帧门牌 v4log:<sid>#seq=1（含 context）
      const rFrame = await httpReq({
        port,
        path: `/api/pointer/open?ptr=${encodeURIComponent(`v4log:${sess.id}#seq=${f1.seq}`)}&context=1`,
        headers: { Authorization: `Bearer ${token}` },
      });
      assert.equal(rFrame.status, 200);
      assert.equal(rFrame.json?.ok, true);
      assert.ok(rFrame.json.text.includes('星轨折叠屏适配'));
      assert.ok(Array.isArray(rFrame.json?.meta?.segments) && rFrame.json.meta.segments.length >= 2);

      // (d) 路径穿越与非法门牌前缀一律 400 INVALID_POINTER
      const badPtrs = [
        'file:soul/../chat-devices.json:1',
        'file:soul/notes.md:1',
        '../../etc/passwd',
        'v4log:../evil#seq=1',
        'idx:../../meta.sqlite',
        '墨:0',
        '墨:-1',
        'http://127.0.0.1:7310/api/config',
      ];
      for (const bad of badPtrs) {
        const res = await httpReq({
          port,
          path: `/api/pointer/open?ptr=${encodeURIComponent(bad)}`,
          headers: { 'X-Chat-Token': token },
        });
        assert.equal(res.status, 400, `非法门牌必须被拦截: ${bad}`);
        assert.equal(res.json?.error, 'INVALID_POINTER', `错误码应为 INVALID_POINTER: ${bad}`);
      }

      // (e) 不存在的门牌 -> 404 NOT_FOUND
      const r404 = await httpReq({
        port,
        path: `/api/pointer/open?ptr=${encodeURIComponent('墨:999999')}`,
        headers: { 'X-Chat-Token': token },
      });
      assert.equal(r404.status, 404);
      assert.equal(r404.json?.error, 'NOT_FOUND');
    } finally {
      if (server) {
        try { server.acpWsServer?.dispose(); } catch {}
        try { server.close(); } catch {}
      }
      cleanupDir(dir);
    }
  });

  it('3. ACP _dev.agentsoul/echo/search 升级（含 score/channels/crag 与混合平滑回落）与 /api/chat/pair-code qrPayload', async () => {
    const dir = makeTmpDir('soul-v430-ext-');
    try {
      const store = new SessionStore(dir);
      const sess = store.create('ACP检索升级测试');
      store.append(sess.id, FRAME.USER, { text: '验证 HYBRID_ACP_TOKEN 升级兼容字段' });
      const mockLedger = {
        all: () => [{ rowId: 1, t: '2026-12-16T08:00:00Z', type: 'fact', text: 'HYBRID_ACP_TOKEN 写入账本测试' }],
        getByRowId: (id) => (id === 1 ? { rowId: 1, t: '2026-12-16T08:00:00Z', type: 'fact', text: 'HYBRID_ACP_TOKEN 写入账本测试' } : null),
      };

      const ext = createExtensionsHandler({ store, ledgerService: mockLedger, config: { dataDir: dir } });
      // 同步 ACP 请求路径（保持与 ws-endpoint 100% 同步兼容，并带 score/channels/crag）
      const syncRes = ext.handleExtensionRequest('_dev.agentsoul/echo/search', {
        query: 'HYBRID_ACP_TOKEN',
        surfaces: ['sessions', 'ledger'],
        limit: 10,
      });
      assert.ok(Array.isArray(syncRes.hits) && syncRes.hits.length === 2);
      assert.ok(syncRes.crag && typeof syncRes.crag.verdict === 'string');
      assert.ok(Array.isArray(syncRes.channels));
      for (const h of syncRes.hits) {
        assert.ok(h.ptr && h.snippet);
        assert.ok(typeof h.score === 'number');
        assert.ok(Array.isArray(h.channels));
        assert.ok(h.crag && typeof h.crag.verdict === 'string');
      }

      // 异步混合检索路径（无 meta.sqlite 时自动平滑回落）
      const hybridRes = await ext.handleEchoSearchHybrid({ query: 'HYBRID_ACP_TOKEN', limit: 5 });
      assert.ok(hybridRes.items.length >= 2);
      assert.equal(hybridRes.items[0].attributedTo, 'pc');
      assert.ok(hybridRes.crag);

      // /api/chat/pair-code 返回结构化 qrPayload（含 pc-primary 推荐）
      const pairing = createChatPairing({ dataDir: dir });
      const fakeUrls = ['http://192.168.1.20:8898/'];
      let statusCode = 0;
      let rawBody = '';
      const fakeRes = {
        writeHead(code) { statusCode = code; },
        end(body) { rawBody = String(body || ''); },
      };
      handleChatAdmin(
        { method: 'POST', url: '/api/chat/pair-code' },
        fakeRes,
        '/api/chat/pair-code',
        { mobileChat: { started: true, pairing, urls: fakeUrls }, config: { dataDir: dir } },
      );
      assert.equal(statusCode, 200);
      const parsed = JSON.parse(rawBody);
      assert.equal(parsed.ok, true);
      assert.match(parsed.code, /^\d{6}$/);
      assert.deepEqual(parsed.urls, fakeUrls);
      assert.ok(parsed.qrPayload);
      assert.equal(parsed.qrPayload.v, 1);
      assert.equal(parsed.qrPayload.code, parsed.code);
      assert.deepEqual(parsed.qrPayload.urls, fakeUrls);
      assert.equal(parsed.qrPayload.wsPath, '/api/acp/ws');
      assert.equal(parsed.qrPayload.recallPath, '/api/memory/recall');
      assert.equal(parsed.qrPayload.memsyncPath, '/api/memory');
      assert.equal(parsed.qrPayload.syncRole, 'pc-primary');
      assert.equal(parsed.qrPayload.expiresAt, parsed.expiresAt);

      // 直接验证 buildPairingQrPayload 导出函数
      const directQr = buildPairingQrPayload({ code: '654321', expiresAt: '2026-12-16T15:00:00Z', urls: ['https://soul.example.com/'] });
      assert.equal(directQr.syncRole, 'pc-primary');
      assert.equal(directQr.v, 1);
    } finally {
      cleanupDir(dir);
    }
  });

  it('4. [P0-19] 撤销设备配对与禁用远程 ACP 立即踢断存量 WS，入站 RPC 实时复验授权', async () => {
    const dir = makeTmpDir('soul-v430-p019-');
    let server;
    const connectWs = ({ port, headers = {} }) => new Promise((resolve, reject) => {
      const key = crypto.randomBytes(16).toString('base64');
      const socket = net.createConnection({ host: '127.0.0.1', port });
      let headerBuf = Buffer.alloc(0);
      let upgraded = false;
      let frameBuf = Buffer.alloc(0);
      const inbox = [];
      let closed = false;
      const closeWaiters = [];
      const markClosed = () => {
        if (closed) return;
        closed = true;
        while (closeWaiters.length) closeWaiters.shift()();
      };
      const sendRawFrame = (opcode, payloadBuf) => {
        const len = payloadBuf.length;
        const mask = crypto.randomBytes(4);
        const head = len < 126
          ? Buffer.from([0x80 | opcode, 0x80 | len])
          : Buffer.from([0x80 | opcode, 0x80 | 126, (len >> 8) & 0xff, len & 0xff]);
        const masked = Buffer.allocUnsafe(len);
        for (let i = 0; i < len; i++) masked[i] = payloadBuf[i] ^ mask[i & 3];
        socket.write(Buffer.concat([head, mask, masked]));
      };
      const drain = () => {
        while (frameBuf.length >= 2) {
          const opcode = frameBuf[0] & 0x0f;
          let len = frameBuf[1] & 0x7f;
          let off = 2;
          if (len === 126) { if (frameBuf.length < 4) return; len = frameBuf.readUInt16BE(2); off = 4; }
          if (frameBuf.length < off + len) return;
          const payload = frameBuf.subarray(off, off + len);
          frameBuf = frameBuf.subarray(off + len);
          if (opcode === 0x1) { try { inbox.push(JSON.parse(payload.toString('utf8'))); } catch {} }
          else if (opcode === 0x8) { markClosed(); try { socket.end(); } catch {} }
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
        let raw = 'GET /api/acp/ws HTTP/1.1\r\n';
        for (const [k, v] of Object.entries(hdrs)) raw += `${k}: ${v}\r\n`;
        socket.write(raw + '\r\n');
      });
      socket.on('data', (chunk) => {
        if (!upgraded) {
          headerBuf = Buffer.concat([headerBuf, chunk]);
          const sep = headerBuf.indexOf('\r\n\r\n');
          if (sep < 0) return;
          const headText = headerBuf.subarray(0, sep).toString('utf8');
          const status = Number((/^HTTP\/1\.\d\s+(\d+)/.exec(headText) || [])[1] || 0);
          if (status !== 101) {
            resolve({ upgraded: false, status });
            socket.destroy();
            return;
          }
          upgraded = true;
          frameBuf = headerBuf.subarray(sep + 4);
          drain();
          resolve({
            upgraded: true,
            status: 101,
            inbox,
            isClosed: () => closed,
            waitClosed: (ms = 2000) => closed ? Promise.resolve(true) : new Promise((r) => {
              const t = setTimeout(() => r(false), ms);
              closeWaiters.push(() => { clearTimeout(t); r(true); });
            }),
            sendJson: (obj) => sendRawFrame(0x1, Buffer.from(JSON.stringify(obj), 'utf8')),
            close: () => { markClosed(); try { socket.destroy(); } catch {} },
          });
          return;
        }
        frameBuf = Buffer.concat([frameBuf, chunk]);
        drain();
      });
      socket.once('close', markClosed);
      socket.once('end', markClosed);
      socket.once('error', (e) => { if (!upgraded) reject(e); else markClosed(); });
    });

    try {
      const store = new SessionStore(dir);
      const pairing = createChatPairing({ dataDir: dir });
      const devA = pairing.redeem(pairing.newCode().code, 'Phone-A');
      const devB = pairing.redeem(pairing.newCode().code, 'Phone-B');
      const cfg = { dataDir: dir, chat: { host: '127.0.0.1', port: 0, auth: 'pairing', remoteAcp: { enabled: true } } };
      server = createMobileServer({ store, loop: null, config: cfg, pairing });
      await new Promise((r) => server.listen(0, '127.0.0.1', r));
      const port = server.address().port;

      const wsA = await connectWs({ port, headers: { Authorization: `Bearer ${devA.token}` } });
      const wsB = await connectWs({ port, headers: { Authorization: `Bearer ${devB.token}` } });
      assert.equal(wsA.upgraded, true);
      assert.equal(wsB.upgraded, true);
      assert.equal(server.acpWsServer.connections.size, 2);

      // 通过 admin-http 撤销设备 A → 立即踢断 wsA，wsB 保持在线
      const fakeRes = { code: 0, body: null, writeHead(c) { this.code = c; }, end(b) { this.body = JSON.parse(b); } };
      handleChatAdmin(
        { method: 'POST', url: `/api/chat/revoke?id=${devA.device.id}` },
        fakeRes,
        '/api/chat/revoke',
        { mobileChat: { started: true, pairing, server, urls: [] }, config: cfg },
      );
      assert.equal(fakeRes.code, 200);
      assert.equal(await wsA.waitClosed(1500), true, '撤销设备 A 必须立即踢断存量 WS 连接');
      assert.equal(wsB.isClosed(), false, '未撤销的设备 B 连接不受影响');
      assert.equal(server.acpWsServer.connections.size, 1);

      // 关闭远程 ACP → 同步踢断设备 B 的存量 WS
      server.setRemoteAcpEnabled(false);
      assert.equal(await wsB.waitClosed(1500), true, '关闭远程 ACP 必须立即踢断全部存量远端 WS');
      assert.equal(server.acpWsServer.connections.size, 0);
      wsA.close();
      wsB.close();
    } finally {
      if (server) {
        try { server.acpWsServer?.dispose(); } catch {}
        try { server.close(); } catch {}
      }
      cleanupDir(dir);
    }
  });

  it('5. [P0-20] ACP file: 门牌使用 realpathSync 与逐段重解析点检查彻底防御中间目录符号链接/Junction 穿越', () => {
    const dir = makeTmpDir('soul-v430-p020-');
    const outsideDir = makeTmpDir('soul-v430-outside-');
    try {
      const soulRoot = path.join(dir, 'soul');
      fs.mkdirSync(soulRoot, { recursive: true });
      fs.writeFileSync(path.join(soulRoot, 'safe.md'), '合法书房文档内容\n', 'utf8');
      fs.writeFileSync(path.join(outsideDir, 'secret.md'), 'ROOT_OUTSIDE_SECRET_LINE\n', 'utf8');

      // 在 soulRoot 内部创建指向外部目录的符号链接 / Windows Junction
      const linkDir = path.join(soulRoot, 'escape-dir');
      fs.symlinkSync(outsideDir, linkDir, process.platform === 'win32' ? 'junction' : 'dir');

      const ext = createExtensionsHandler({ store: null, config: { dataDir: dir }, docRoots: [soulRoot] });
      // 合法文件仍可读
      const okDoc = ext.handleExtensionRequest('_dev.agentsoul/pointer/open', { ptr: 'file:soul/safe.md:1', context: 0 });
      assert.equal(okDoc.kind, 'doc');
      assert.ok(okDoc.segments[0].text.includes('合法书房文档内容'));

      // 经由中间目录 symlink/junction 穿越读取外部文件必须被 FORBIDDEN_PATH 拒绝
      assert.throws(
        () => ext.handleExtensionRequest('_dev.agentsoul/pointer/open', { ptr: 'file:soul/escape-dir/secret.md:1', context: 0 }),
        (err) => err && err.dataCode === 'FORBIDDEN_PATH',
        '中间目录重解析点/Junction 越界必须抛出 FORBIDDEN_PATH',
      );
    } finally {
      cleanupDir(dir);
      cleanupDir(outsideDir);
    }
  });

  it('6. [P0-21] JSON 带引号凭据、Cookie、Bearer、X-Chat-Token 统一出站脱敏，先脱敏再截断，HTTP 异常零泄露 e.message', async () => {
    const dir = makeTmpDir('soul-v430-p021-');
    let server;
    try {
      // 1) 正则单元测试：JSON 带双引号键 + Cookie + Bearer + X-Chat-Token
      const rawJson = JSON.stringify({
        token: 'SYNTHETIC_EXAMPLE_VALUE_999',
        apiKey: 'SYNTHETIC_API_KEY_888',
        Authorization: 'Bearer SYNTHETIC_BEARER_777',
        'X-Chat-Token': 'SYNTHETIC_XCHAT_666',
        cookie: 'as_chat=SYNTHETIC_COOKIE_555; Path=/',
      });
      const red = redactBeforePersist(rawJson);
      for (const leak of [
        'SYNTHETIC_EXAMPLE_VALUE_999',
        'SYNTHETIC_API_KEY_888',
        'SYNTHETIC_BEARER_777',
        'SYNTHETIC_XCHAT_666',
        'SYNTHETIC_COOKIE_555',
      ]) {
        assert.ok(!red.includes(leak), `必须脱敏凭据样本 ${leak}，实际: ${red}`);
      }

      // 2) ACP ledger/list & pointer/open 均经出站脱敏且先脱敏再截断（密钥压在截断边界处绝不泄半截）
      const pad = 'A'.repeat(110);
      const boundarySecret = `${pad} {"token":"SYNTHETIC_BOUNDARY_SECRET_123456"}`;
      const mockLedger = {
        all: () => [{ rowId: 1, t: '2026-12-16T08:00:00Z', type: 'fact', text: boundarySecret }],
        getByRowId: (id) => (id === 1 ? { rowId: 1, t: '2026-12-16T08:00:00Z', type: 'fact', text: boundarySecret } : null),
      };
      const ext = createExtensionsHandler({ store: null, ledgerService: mockLedger, config: { dataDir: dir } });
      const listed = ext.handleExtensionRequest('_dev.agentsoul/ledger/list', { limit: 10 });
      assert.ok(!JSON.stringify(listed).includes('SYNTHETIC_BOUNDARY_SECRET'), 'ACP ledger/list 必须脱敏');
      const opened = ext.handleExtensionRequest('_dev.agentsoul/pointer/open', { ptr: '墨:1', context: 0 });
      assert.ok(!JSON.stringify(opened).includes('SYNTHETIC_BOUNDARY_SECRET'), 'ACP pointer/open 必须脱敏');
      const searched = ext.handleExtensionRequest('_dev.agentsoul/echo/search', { query: 'AAAA', surfaces: ['ledger'], limit: 5 });
      assert.ok(!JSON.stringify(searched).includes('SYNTHETIC_BOUNDARY'), '先脱敏再截断：截断边界处不得泄露密钥前半段');

      // 3) HTTP 异常响应绝不透出原始 e.message（模拟 store.load 抛出带密钥与绝对路径的底层错误）
      const fakeErrPath = ['C:', 'Users', 'example', 'private.db'].join('\\');
      const toxicStore = {
        dataDir: dir,
        list: () => [],
        dir: () => dir,
        load: () => { throw new Error(`ENOENT ${fakeErrPath} token=SYNTHETIC_ERR_LEAK_444`); },
      };
      const pairing = createChatPairing({ dataDir: dir });
      const { token } = pairing.redeem(pairing.newCode().code, 'Fold5');
      server = createMobileServer({
        store: toxicStore,
        loop: null,
        config: { dataDir: dir, chat: { host: '127.0.0.1', port: 0, auth: 'pairing' } },
        pairing,
      });
      await new Promise((r) => server.listen(0, '127.0.0.1', r));
      const port = server.address().port;
      const errResp = await httpReq({
        port,
        path: `/api/pointer/open?ptr=${encodeURIComponent('v4log:s_toxic001#seq=1')}`,
        headers: { 'X-Chat-Token': token },
      });
      assert.equal(errResp.status, 500);
      assert.ok(!errResp.text.includes('SYNTHETIC_ERR_LEAK_444'), 'HTTP 500 绝不能透出 e.message 里的凭据');
      assert.ok(!errResp.text.includes('private.db'), 'HTTP 500 绝不能透出 e.message 里的本机路径');
      assert.equal(sanitizeOutboundText('as_chat=SYNTHETIC_CK_123'), 'as_chat=***');
    } finally {
      if (server) {
        try { server.acpWsServer?.dispose(); } catch {}
        try { server.close(); } catch {}
      }
      cleanupDir(dir);
    }
  });

  it('7. [P0-23 & P1-19 & P1-21 & P2-04] log:/v4log: 严格隔离、歧义不降级、词法回退读 res.words.results、normalizedScore 校准与过滤 file: 门牌', async () => {
    const dir = makeTmpDir('soul-v430-p023-');
    let server;
    try {
      const dbPath = path.join(dir, 'meta.sqlite');
      const meta = openMetaStore({ path: dbPath, mode: 'readwrite' });
      meta.migrate();
      // 插入两条 committed 的 echo_words 源以测试 P1-19（词法回退读 res.words.results）与 P0-23（AMBIGUOUS 不降级）
      const db = meta.db;
      const nowIso = '2026-12-16T10:00:00Z';
      const sha64 = (s) => crypto.createHash('sha256').update(s).digest('hex');
      const insertSrc = db.prepare(
        `INSERT INTO echo_index_sources (
           echo_source_id, source_path, source_version, namespace, generation, state,
           cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,
           source_sha256, source_bytes, built_at, imported_at, importer
         ) VALUES (?, ?, 'echo/1', 'log', 1, 'committed', 1, '{}', 1, 0, 0, ?, 128, ?, ?, 'test')`,
      );
      insertSrc.run('src_alpha', '/virtual/alpha', sha64('src_alpha'), nowIso, nowIso);
      insertSrc.run('src_beta', '/virtual/beta', sha64('src_beta'), nowIso, nowIso);
      const insertWord = db.prepare(
        `INSERT INTO echo_words (
           echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,
           role, kind, content_class, len, truncated, text, content_hash
         ) VALUES (?, 0, 1, ?, ?, 'ws', 1, 1, 'log', 'user', 'user', 'dialogue', ?, 0, ?, ?)`,
      );
      const tAlpha = '星海远征 LEXICAL_ALPHA_TOKEN 词法回退验证正文';
      const tBeta = '星海远征 AMBIGUOUS_BETA_TOKEN 同号歧义正文';
      insertWord.run('src_alpha', nowIso, 's_shared_01', tAlpha.length, tAlpha, sha64(tAlpha));
      insertWord.run('src_beta', nowIso, 's_shared_01', tBeta.length, tBeta, sha64(tBeta));
      // 同步写入 FTS5 表以通过对齐闸检查
      const insertFts = db.prepare(
        `INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq)
         SELECT rowid, text, text, echo_source_id, word_ord, session, seq FROM echo_words`,
      );
      insertFts.run();
      meta.close();

      // 本地 SessionStore 也建一个同名会话 s_shared_01（模拟若 log: 错误混退到本地就会误读它！）
      const store = new SessionStore(dir);
      const localSess = store.create('本地同名会话');
      store.append(localSess.id, FRAME.USER, { text: 'LOCAL_ONLY_V4_TEXT 不应被 log: 读到' });

      // 书房放一个包含相同关键词的文件，验证 P2-04 HTTP /api/memory/recall 绝不返回 file: 门牌
      const soulDir = path.join(dir, 'soul');
      fs.mkdirSync(soulDir, { recursive: true });
      fs.writeFileSync(path.join(soulDir, 'memo.md'), '星海远征 LEXICAL_ALPHA_TOKEN 书房文档行\n', 'utf8');

      const ext = createExtensionsHandler({ store, config: { dataDir: dir }, docRoots: [soulDir] });

      // (a) P1-19: 词法回退从 res.words.results 正确读取 rawText 并保留原 log: 门牌与来源
      const lexRes = ext.handleExtensionRequest('_dev.agentsoul/echo/search', {
        query: 'LEXICAL_ALPHA_TOKEN',
        surfaces: ['sessions'],
        limit: 5,
      });
      assert.ok(lexRes.hits.length >= 1, `应从 echo_words.results 命中，实际: ${JSON.stringify(lexRes)}`);
      assert.equal(lexRes.hits[0].ptr, 'log:s_shared_01#seq=1');
      assert.ok(lexRes.hits[0].snippet.includes('LEXICAL_ALPHA_TOKEN'));

      // (b) P0-23: log: 指向本地 v4 会话 ID（ECHO 中不存在）→ 绝不混退到 SessionStore，必须 404 NOT_FOUND
      assert.throws(
        () => ext.openFederatedPointer(`log:${localSess.id}#seq=1`, 0),
        (err) => err && err.dataCode === 'NOT_FOUND',
        'log: 绝不能降级混退到本地 v4 SessionStore',
      );
      // 对应的 v4log: 可以正常回退 SessionStore 读到本地帧
      const v4Opened = ext.openFederatedPointer(`v4log:${localSess.id}#seq=1`, 0);
      assert.ok(v4Opened.text.includes('LOCAL_ONLY_V4_TEXT'));

      // (c) P0-23: log:s_shared_01#seq=1 命中 src_alpha 与 src_beta 两个来源（歧义）→ 必须报 AMBIGUOUS_POINTER，绝不降级
      assert.throws(
        () => ext.openFederatedPointer('log:s_shared_01#seq=1', 0),
        (err) => err && err.dataCode === 'AMBIGUOUS_POINTER',
        '多来源歧义门牌必须报 AMBIGUOUS_POINTER，绝不降级读本地',
      );

      // (d) P1-21 + P2-04: HTTP /api/memory/recall 输出 normalizedScore（[0,1] 且正常命中 >= 0.60）与 rawScore，且严禁返回 file: 门牌
      const pairing = createChatPairing({ dataDir: dir });
      const { token } = pairing.redeem(pairing.newCode().code, 'Fold5');
      server = createMobileServer({
        store,
        loop: null,
        config: { dataDir: dir, chat: { host: '127.0.0.1', port: 0, auth: 'pairing' } },
        pairing,
        docRoots: [soulDir],
      });
      await new Promise((r) => server.listen(0, '127.0.0.1', r));
      const port = server.address().port;

      const recRes = await httpReq({
        port,
        method: 'POST',
        path: '/api/memory/recall',
        headers: { 'X-Chat-Token': token },
        body: { query: 'LEXICAL_ALPHA_TOKEN', limit: 6, mode: 'hybrid' },
      });
      assert.equal(recRes.status, 200);
      assert.ok(recRes.json.items.length >= 1, `应命中 ECHO 记录: ${recRes.text}`);
      for (const it of recRes.json.items) {
        assert.ok(!it.ptr.startsWith('file:'), `HTTP 联邦召回严禁返回不可回读的 file: 门牌，实际: ${it.ptr}`);
        assert.ok(typeof it.rawScore === 'number', '应返回 rawScore');
        assert.ok(typeof it.normalizedScore === 'number' && it.normalizedScore >= 0.6 && it.normalizedScore <= 1, `正常命中 normalizedScore 应校准在 [0.6, 1]，实际: ${it.normalizedScore}`);
        assert.equal(it.score, it.normalizedScore);
      }

      // (e) HTTP /api/pointer/open 对歧义门牌返回 409 AMBIGUOUS_POINTER
      const rAmb = await httpReq({
        port,
        path: `/api/pointer/open?ptr=${encodeURIComponent('log:s_shared_01#seq=1')}`,
        headers: { 'X-Chat-Token': token },
      });
      assert.equal(rAmb.status, 409);
      assert.equal(rAmb.json?.error, 'AMBIGUOUS_POINTER');
    } finally {
      if (server) {
        try { server.acpWsServer?.dispose(); } catch {}
        try { server.close(); } catch {}
      }
      cleanupDir(dir);
    }
  });

  it('8. [P0-24] Host 白名单与浏览器 CSRF Origin 同源策略严格分离（HTTP + ACP WS 三元组校验）', async () => {
    const dir = makeTmpDir('soul-v430-p024-');
    let server;
    try {
      const store = new SessionStore(dir);
      const pairing = createChatPairing({ dataDir: dir });
      const { token } = pairing.redeem(pairing.newCode().code, 'Fold5');
      // 仅配置 allowedHosts（未配置 allowedOrigins）：不限端口的 Host 白名单绝不能当作 CSRF 同源放行！
      server = createMobileServer({
        store,
        loop: null,
        config: { dataDir: dir, chat: { host: '127.0.0.1', port: 0, auth: 'pairing', allowedHosts: ['proxy.local'] } },
        pairing,
      });
      await new Promise((r) => server.listen(0, '127.0.0.1', r));
      const port = server.address().port;

      // Host=proxy.local 通过 Host 白名单，但跨端口 Origin 必须 403 CROSS_ORIGIN
      const rBadPort = await httpReq({
        port,
        method: 'POST',
        path: '/api/memory/recall',
        headers: {
          Host: 'proxy.local',
          Origin: 'http://proxy.local:9999',
          Cookie: `as_chat=${token}`,
        },
        body: { query: 'test' },
      });
      assert.equal(rBadPort.status, 403);
      assert.equal(rBadPort.json?.error, 'CROSS_ORIGIN');

      // 同 Host 不同协议 Origin 也必须 403 CROSS_ORIGIN
      const rBadScheme = await httpReq({
        port,
        method: 'POST',
        path: '/api/memory/recall',
        headers: {
          Host: `127.0.0.1:${port}`,
          Origin: `https://127.0.0.1:${port}`,
          Cookie: `as_chat=${token}`,
        },
        body: { query: 'test' },
      });
      assert.equal(rBadScheme.status, 403);
      assert.equal(rBadScheme.json?.error, 'CROSS_ORIGIN');

      // 精确匹配 (http, 127.0.0.1, port) 同源放行
      const rSame = await httpReq({
        port,
        method: 'POST',
        path: '/api/memory/recall',
        headers: {
          Host: `127.0.0.1:${port}`,
          Origin: `http://127.0.0.1:${port}`,
          Cookie: `as_chat=${token}`,
        },
        body: { query: 'test' },
      });
      assert.equal(rSame.status, 200);
    } finally {
      if (server) {
        try { server.acpWsServer?.dispose(); } catch {}
        try { server.close(); } catch {}
      }
      cleanupDir(dir);
    }
  });
});
