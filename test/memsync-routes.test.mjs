// 记忆同步三条路由（手机通道，随机端口）+ 7310 管理口的 accept / 纪元重置
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { Readable } from 'node:stream';

const ROOT_TMP = fs.mkdtempSync(path.join(os.tmpdir(), 'as-memsync-routes-'));
process.env.AGENT_SOUL_DATA = path.join(ROOT_TMP, 'data');
process.env.DSH_HOME = path.join(ROOT_TMP, 'dsh');
process.env.AURABOT_DATA_DIR = path.join(ROOT_TMP, 'aurabot');
process.env.AURABOT_WORKSPACE = path.join(ROOT_TMP, 'aurabot-ws');
process.env.AGENT_SOUL_SYNC = 'off';
process.env.AURABOT_NO_CONNECT = '1';
process.env.AGENT_SOUL_NO_UPDATE_CHECK = '1';
delete process.env.AGENT_SOUL_READONLY;

const { createLedgerService, SYSTEM_SEED_SESSION_ID } = await import('../src/organs/ledger-service.mjs');
const { createChatPairing } = await import('../src/chat/pairing.mjs');
const { createMobileServer } = await import('../src/chat/mobile.mjs');
const { handleChatAdmin, isChatAdminPath } = await import('../src/chat/admin-http.mjs');
const { MEMSYNC_FORMAT, rowHash, readMemsyncState } = await import('../src/chat/memsync.mjs');
const { needsAuth } = await import('../src/web/auth.mjs');
const { classifyHttp } = await import('../src/security/write-manifest.mjs');

test.after(() => { try { fs.rmSync(ROOT_TMP, { recursive: true, force: true }); } catch {} });

const PHONE = 'c3'.repeat(16);

function request(port, method, p, { token, body, headers = {} } = {}) {
  return new Promise((resolve, reject) => {
    const data = body === undefined ? null : (Buffer.isBuffer(body) ? body : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body)));
    const req = http.request({
      host: '127.0.0.1', port, method, path: p,
      headers: {
        ...(token ? { 'X-Chat-Token': token } : {}),
        ...(data ? { 'Content-Type': 'application/json', 'Content-Length': data.length } : {}),
        ...headers,
      },
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch {}
        resolve({ status: res.statusCode, json, text });
      });
    });
    req.on('error', (e) => (e.code === 'ECONNRESET' || e.code === 'EPIPE' ? resolve({ status: 0, error: e.code }) : reject(e)));
    if (data) req.write(data);
    req.end();
  });
}

function mkRow(row, text) {
  const r = { row, t: '2026-12-10T10:00:00+08:00', type: 'fact', text, ref: null, feel: null, by: 'p1ab2c3d', audience: 'self', scene: 'direct' };
  r.hash = rowHash(r);
  return r;
}
const mkPage = (instanceId, rows, firstRowHash = 'e'.repeat(64)) => ({
  format: MEMSYNC_FORMAT, origin: { instanceId, kind: 'mobile', label: '路由测试手机', firstRowHash },
  after: 0, next: rows.reduce((m, r) => Math.max(m, r.row), 0), hasMore: false, rows, skipped: [], filtered: 0,
});

let n = 0;
async function setup({ accept } = {}) {
  const dir = path.join(ROOT_TMP, 'srv-' + (++n));
  fs.mkdirSync(dir, { recursive: true });
  const svc = createLedgerService({ dbPath: path.join(dir, 'meta.sqlite') });
  await svc.append({ type: 'fact', text: '电脑上的一条事实', sessionId: SYSTEM_SEED_SESSION_ID });
  await svc.append({ type: 'gain', text: '电脑上的收获', sessionId: SYSTEM_SEED_SESSION_ID });
  const config = { dataDir: dir, chat: accept ? { memorySync: { accept, label: '测试电脑' } } : {} };
  const pairing = createChatPairing({ dataDir: dir });
  const paired = pairing.redeem(pairing.newCode().code, 'test phone');
  const store = { list: () => [], dir: (id) => path.join(dir, String(id)) };
  const server = createMobileServer({ store, loop: null, config, pairing, ledgerService: svc });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const port = server.address().port;
  const close = async () => { await new Promise((r) => server.close(r)); svc.close(); };
  return { dir, svc, config, pairing, token: paired.token, deviceId: paired.device.id, server, port, close };
}

function fakeReq(method, url, body) {
  const r = Readable.from(body === undefined ? [] : [Buffer.from(JSON.stringify(body))]);
  r.method = method;
  r.url = url;
  r.headers = {};
  return r;
}
function fakeRes() {
  return {
    code: 0, body: null, headersSent: false,
    writeHead(c) { this.code = c; this.headersSent = true; },
    end(b) { this.body = b ? JSON.parse(b) : null; },
  };
}
async function admin(method, url, body, deps) {
  const res = fakeRes();
  const p = new URL(url, 'http://localhost').pathname;
  await handleChatAdmin(fakeReq(method, url, body), res, p, deps);
  return res;
}

test('manifest / auth wiring: import is a write, admin memsync paths are behind the main token', () => {
  assert.equal(classifyHttp('POST', '/api/memory/import').verdict, 'write');
  assert.equal(classifyHttp('GET', '/api/memory/export').verdict, 'read');
  assert.equal(classifyHttp('GET', '/api/memory/status').verdict, 'read');
  assert.equal(classifyHttp('POST', '/api/chat/memsync').verdict, 'write');
  assert.equal(classifyHttp('POST', '/api/chat/memsync/reset-epoch').verdict, 'write');
  assert.equal(needsAuth('/api/chat/memsync', 'POST'), true);
  assert.equal(needsAuth('/api/chat/memsync/reset-epoch', 'POST'), true);
  assert.equal(isChatAdminPath('/api/chat/memsync'), true);
});

test('routes: paired phone does status → export → import; /api/status lists the three routes', async () => {
  const s = await setup({ accept: 'both' });
  try {
    const st = await request(s.port, 'GET', '/api/status', { token: s.token });
    for (const r of ['GET /api/memory/status', 'GET /api/memory/export', 'POST /api/memory/import']) assert.ok(st.json.routes.includes(r), r);

    const status = await request(s.port, 'GET', '/api/memory/status?instance=' + PHONE, { token: s.token });
    assert.equal(status.status, 200);
    assert.equal(status.json.ok, true);
    assert.equal(status.json.format, MEMSYNC_FORMAT);
    assert.match(status.json.instanceId, /^[0-9a-f]{32}$/);
    assert.equal(status.json.accept, 'both');
    assert.equal(status.json.label, '测试电脑');
    assert.match(status.json.firstRowHash, /^[0-9a-f]{64}$/);
    assert.equal(status.json.received, null);

    const exp = await request(s.port, 'GET', '/api/memory/export?after=0&limit=50', { token: s.token });
    assert.equal(exp.status, 200);
    assert.equal(exp.json.rows.length, 2);
    assert.equal(exp.json.origin.instanceId, status.json.instanceId);
    assert.equal(exp.json.hasMore, false);

    const page = mkPage(PHONE, [mkRow(1, '手机上的事实'), mkRow(2, '手机上的另一条')]);
    const imp = await request(s.port, 'POST', '/api/memory/import', { token: s.token, body: page });
    assert.equal(imp.status, 200);
    assert.deepEqual(imp.json, { ok: true, imported: 2, skipped: [], lastRow: 2, replayed: false });
    const replay = await request(s.port, 'POST', '/api/memory/import', { token: s.token, body: page });
    assert.equal(replay.json.replayed, true);

    const status2 = await request(s.port, 'GET', '/api/memory/status?instance=' + PHONE, { token: s.token });
    assert.deepEqual(status2.json.received, { lastRow: 2, rows: 2, firstRowHash: 'e'.repeat(64) });
    assert.equal(readMemsyncState(s.dir).bindings[s.deviceId], PHONE, '实例绑定按服务端拿到的设备 id 存');

    // 导入的行不会被再导出（防回声）
    const exp2 = await request(s.port, 'GET', '/api/memory/export?after=0', { token: s.token });
    assert.equal(exp2.json.rows.length, 2);
    assert.equal(exp2.json.filtered, 2);

    // SELF_LOOP / BAD_PAGE / 实例绑定
    const loop = await request(s.port, 'POST', '/api/memory/import', { token: s.token, body: mkPage(status.json.instanceId, [mkRow(1, 'x')]) });
    assert.equal(loop.status, 409);
    assert.equal(loop.json.error, 'MEMSYNC_SELF_LOOP');
    const bad = await request(s.port, 'POST', '/api/memory/import', { token: s.token, body: '{"format":1' });
    assert.equal(bad.status, 400);
    assert.equal(bad.json.error, 'MEMSYNC_BAD_PAGE');
    const other = await request(s.port, 'POST', '/api/memory/import', { token: s.token, body: mkPage('d4'.repeat(16), [mkRow(1, '换了实例')]) });
    assert.equal(other.status, 403);
    assert.equal(other.json.error, 'MEMSYNC_INSTANCE_MISMATCH');
    const changed = await request(s.port, 'POST', '/api/memory/import', { token: s.token, body: mkPage(PHONE, [mkRow(3, '新纪元')], '9'.repeat(64)) });
    assert.equal(changed.status, 409);
    assert.equal(changed.json.error, 'MEMSYNC_ORIGIN_CHANGED');
    for (const r of [loop, bad, other, changed]) assert.deepEqual(Object.keys(r.json).sort(), ['error', 'hint', 'ok']);
  } finally { await s.close(); }
});

test('routes: unpaired → 401; accept off → 403 MEMSYNC_DISABLED; cross-origin import → 403; >64KB → 413', async () => {
  const s = await setup();
  try {
    for (const [m, p] of [['GET', '/api/memory/status'], ['GET', '/api/memory/export'], ['POST', '/api/memory/import']]) {
      const r = await request(s.port, m, p, m === 'POST' ? { body: mkPage(PHONE, []) } : {});
      assert.equal(r.status, 401, p);
      assert.equal(r.json.error, 'PAIRING_REQUIRED');
      const fake = await request(s.port, m, p, { token: 'FAKE-test-token-not-paired', ...(m === 'POST' ? { body: mkPage(PHONE, []) } : {}) });
      assert.equal(fake.status, 401);
    }
    const st = await request(s.port, 'GET', '/api/memory/status', { token: s.token });
    assert.equal(st.status, 200);
    assert.equal(st.json.accept, 'off', '默认关');
    const exp = await request(s.port, 'GET', '/api/memory/export', { token: s.token });
    assert.equal(exp.status, 403);
    assert.equal(exp.json.error, 'MEMSYNC_DISABLED');
    const imp = await request(s.port, 'POST', '/api/memory/import', { token: s.token, body: mkPage(PHONE, [mkRow(1, 'x')]) });
    assert.equal(imp.status, 403);
    assert.equal(imp.json.error, 'MEMSYNC_DISABLED');

    // 从管理口打开 push，再测 CSRF 与体积上限
    const on = await admin('POST', '/api/chat/memsync', { accept: 'push' }, { mobileChat: { started: true, pairing: s.pairing, server: s.server }, config: s.config });
    assert.equal(on.code, 200);
    const csrf = await request(s.port, 'POST', '/api/memory/import', { token: s.token, body: mkPage(PHONE, [mkRow(1, 'x')]), headers: { Origin: 'http://evil.example' } });
    assert.equal(csrf.status, 403);
    assert.equal(csrf.json.error, 'CROSS_ORIGIN');
    const huge = await request(s.port, 'POST', '/api/memory/import', { token: s.token, body: Buffer.alloc(70 * 1024, 0x20) });
    assert.ok(huge.status === 413 || huge.status === 0, 'status ' + huge.status);
    if (huge.status) assert.equal(huge.json.error, 'BODY_TOO_LARGE');
    const exp2 = await request(s.port, 'GET', '/api/memory/export', { token: s.token });
    assert.equal(exp2.status, 403, 'push 不含 pull');
  } finally { await s.close(); }
});

test('routes: readonly deployment rejects import via the write manifest; status / export still work', async () => {
  const s = await setup({ accept: 'both' });
  try {
    const st0 = await request(s.port, 'GET', '/api/memory/status', { token: s.token });   // 先生成实例 ID
    assert.equal(st0.status, 200);
    process.env.AGENT_SOUL_READONLY = '1';
    const imp = await request(s.port, 'POST', '/api/memory/import', { token: s.token, body: mkPage(PHONE, [mkRow(1, '只读时推')]) });
    assert.equal(imp.status, 403);
    assert.equal(imp.json.reason, 'UNAVAILABLE');
    const st = await request(s.port, 'GET', '/api/memory/status', { token: s.token });
    assert.equal(st.status, 200);
    assert.equal(st.json.instanceId, st0.json.instanceId);
    const exp = await request(s.port, 'GET', '/api/memory/export', { token: s.token });
    assert.equal(exp.status, 200);
    assert.equal(exp.json.rows.length, 2);
    assert.equal(s.svc.stats().importedCount, 0);
  } finally {
    delete process.env.AGENT_SOUL_READONLY;
    await s.close();
  }
});

test('admin (pairing.html): GET/POST /api/chat/memsync writes accept to memsync-state.json; reset-epoch clears the epoch only', async () => {
  const s = await setup({ accept: 'pull' });
  const deps = { mobileChat: { started: true, pairing: s.pairing, server: s.server }, config: s.config };
  try {
    const g = await admin('GET', '/api/chat/memsync', undefined, deps);
    assert.equal(g.code, 200);
    assert.equal(g.body.accept, 'pull');
    assert.equal(g.body.source, 'config');
    const bad = await admin('POST', '/api/chat/memsync', { accept: 'everything' }, deps);
    assert.equal(bad.code, 400);
    const w = await admin('POST', '/api/chat/memsync', { accept: 'both' }, deps);
    assert.equal(w.code, 200);
    assert.equal(w.body.accept, 'both');
    assert.equal(w.body.source, 'pairing-page');
    assert.equal(w.body.configDefault, 'pull');
    assert.equal(readMemsyncState(s.dir).accept, 'both');
    const st = await admin('GET', '/api/chat/status', undefined, deps);
    assert.equal(st.body.memorySync.accept, 'both');

    // 手机推一页 → 管理口看到来源；手机账本被换 → ORIGIN_CHANGED → 页面重置纪元 → 再推成功
    const ok = await request(s.port, 'POST', '/api/memory/import', { token: s.token, body: mkPage(PHONE, [mkRow(1, '旧纪元')], '1'.repeat(64)) });
    assert.equal(ok.status, 200);
    const v = await admin('GET', '/api/chat/memsync', undefined, deps);
    assert.equal(v.body.origins.length, 1);
    assert.equal(v.body.origins[0].instanceId, PHONE);
    assert.equal(v.body.origins[0].label, '路由测试手机');
    assert.equal(v.body.origins[0].rows, 1);
    assert.equal(v.body.origins[0].epochRecorded, true);
    const changed = await request(s.port, 'POST', '/api/memory/import', { token: s.token, body: mkPage(PHONE, [mkRow(2, '新纪元')], '2'.repeat(64)) });
    assert.equal(changed.json.error, 'MEMSYNC_ORIGIN_CHANGED');
    const reset = await admin('POST', '/api/chat/memsync/reset-epoch?instance=' + PHONE, {}, deps);
    assert.equal(reset.code, 200);
    assert.equal((await admin('POST', '/api/chat/memsync/reset-epoch?instance=bad', {}, deps)).code, 400);
    const again = await request(s.port, 'POST', '/api/memory/import', { token: s.token, body: mkPage(PHONE, [mkRow(2, '新纪元')], '2'.repeat(64)) });
    assert.equal(again.status, 200);
    assert.equal(again.json.imported, 1);
    assert.equal(readMemsyncState(s.dir).bindings[s.deviceId], PHONE, '实例绑定不动');

    // 手机通道没起时，开关照样能写（只管状态文件）
    const off = await admin('POST', '/api/chat/memsync', { accept: 'off' }, { mobileChat: null, config: s.config });
    assert.equal(off.code, 200);
    const exp = await request(s.port, 'GET', '/api/memory/export', { token: s.token });
    assert.equal(exp.status, 403, '页面关掉后立即生效');
  } finally { await s.close(); }
});

test('pairing.html carries the memory-sync switch, mode select and reset-epoch button', () => {
  const html = fs.readFileSync(new URL('../src/web/pairing.html', import.meta.url), 'utf8');
  for (const needle of ['id="memsyncOn"', 'id="memsyncMode"', 'value="pull"', 'value="push"', 'value="both"', "'/api/chat/memsync'", '/api/chat/memsync/reset-epoch', '重置这台手机的同步纪元']) {
    assert.ok(html.includes(needle), needle);
  }
});
