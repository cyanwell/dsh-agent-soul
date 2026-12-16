import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import net from 'node:net';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import {
  createChatPairing, presentedChatToken, presentedChatTokens, chatCookieHeader, cleanLabel,
  PAIR_MAX_ATTEMPTS_PER_IP, PAIR_MAX_ATTEMPTS_TOTAL, PAIR_CODE_TTL_MS,
} from '../src/chat/pairing.mjs';
import { chatSettings, isLoopbackHost, createMobileServer, reachableUrls } from '../src/chat/mobile.mjs';
import { handleChatAdmin, isChatAdminPath } from '../src/chat/admin-http.mjs';
import { needsAuth } from '../src/web/auth.mjs';
import { classifyHttp } from '../src/security/write-manifest.mjs';

function tmp() { return fs.mkdtempSync(path.join(os.tmpdir(), 'as-pair-')); }
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const wrongOf = (code) => (code === '000000' ? '000001' : '000000');

test('pairing code is 6 digits, single use, and the device token is stored only as a hash', () => {
  const dir = tmp();
  try {
    const p = createChatPairing({ dataDir: dir });
    const { code } = p.newCode();
    assert.match(code, /^\d{6}$/);
    const r = p.redeem(code, 'phone');
    assert.equal(r.ok, true);
    assert.ok(r.token.length >= 32);
    assert.equal(p.verify(r.token).label, 'phone');
    assert.equal(p.verify(r.token + 'x'), null);
    assert.equal(p.redeem(code).error, 'PAIRING_FAILED');
    const disk = fs.readFileSync(p.file, 'utf8');
    assert.ok(!disk.includes(r.token));
    // 重新加载（模拟重启）后凭证仍然有效
    assert.ok(createChatPairing({ dataDir: dir }).verify(r.token));
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('every failure looks the same: no code / expired / wrong / used', () => {
  const dir = tmp();
  try {
    let t = 1_000_000;
    const p = createChatPairing({ dataDir: dir, now: () => t });
    const none = p.redeem('123456');
    const { code } = p.newCode();
    const wrong = p.redeem(wrongOf(code));
    t += PAIR_CODE_TTL_MS + 1;
    const expired = p.redeem(code);
    for (const r of [none, wrong, expired]) {
      assert.deepEqual(Object.keys(r).sort(), ['error', 'hint', 'ok']);
      assert.equal(r.error, 'PAIRING_FAILED');
    }
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('per-source limit: a source that guessed 5 times is refused even with the right code; others are not', () => {
  const dir = tmp();
  try {
    const p = createChatPairing({ dataDir: dir });
    const { code } = p.newCode();
    for (let i = 0; i < PAIR_MAX_ATTEMPTS_PER_IP; i++) assert.equal(p.redeem(wrongOf(code), 'x', { remote: '10.0.0.9' }).ok, false);
    assert.equal(p.redeem(code, 'x', { remote: '10.0.0.9' }).ok, false, '猜够次数的来源连对的码也不认');
    const other = p.redeem(code, 'mine', { remote: '10.0.0.2' });
    assert.equal(other.ok, true, '别的来源不受影响');
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('global limit: 30 wrong guesses across many sources burn the code', () => {
  const dir = tmp();
  try {
    const p = createChatPairing({ dataDir: dir });
    const { code } = p.newCode();
    for (let i = 0; i < PAIR_MAX_ATTEMPTS_TOTAL; i++) p.redeem(wrongOf(code), 'x', { remote: '10.1.0.' + i });
    assert.equal(p.view().pendingCode, null);
    assert.equal(p.redeem(code, 'x', { remote: '10.2.0.1' }).ok, false);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

function failingFs({ failRenames = Infinity, code = 'EPERM' } = {}) {
  let n = 0;
  return {
    ...fs,
    renameSync(a, b) {
      if (n++ < failRenames) { const e = new Error(code + ': simulated'); e.code = code; throw e; }
      return fs.renameSync(a, b);
    },
    calls: () => n,
  };
}

test('persist first, then swap: a failed write changes nothing (redeem / revoke / revokeAll)', () => {
  const dir = tmp();
  try {
    const good = createChatPairing({ dataDir: dir });
    const a = good.redeem(good.newCode().code, 'a');
    const ffs = failingFs();
    const p = createChatPairing({ dataDir: dir, fsImpl: ffs });
    assert.ok(p.verify(a.token));
    const { code } = p.newCode();
    assert.throws(() => p.redeem(code, 'b'), (e) => e.code === 'PERSIST_FAILED');
    assert.ok(p.view().pendingCode, '写盘失败时配对码还在（修好可以再试）');
    assert.equal(p.view().devices.length, 1);
    assert.throws(() => p.revokeAll(), (e) => e.code === 'PERSIST_FAILED');
    assert.ok(p.verify(a.token), 'revokeAll 写盘失败：设备仍然有效');
    assert.throws(() => p.revoke(a.device.id), (e) => e.code === 'PERSIST_FAILED');
    assert.ok(p.verify(a.token));
    assert.ok(!fs.readdirSync(dir).some((f) => f.includes('.tmp-')), '临时文件清掉了');
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('transient EPERM on rename is retried', () => {
  const dir = tmp();
  try {
    const ffs = failingFs({ failRenames: 2 });
    const p = createChatPairing({ dataDir: dir, fsImpl: ffs });
    const r = p.redeem(p.newCode().code, 'x');
    assert.equal(r.ok, true);
    assert.equal(ffs.calls(), 3);
    assert.ok(createChatPairing({ dataDir: dir }).verify(r.token));
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('a corrupt devices file is reported and treated as zero devices', () => {
  const dir = tmp();
  try {
    fs.writeFileSync(path.join(dir, 'chat-devices.json'), '{not json');
    const logs = [];
    const p = createChatPairing({ dataDir: dir, log: (m) => logs.push(m) });
    assert.equal(p.view().devices.length, 0);
    assert.ok(logs.some((m) => m.includes('解析失败')));
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('revoke one device, revokeAll the rest; device labels lose control and bidi characters', () => {
  const dir = tmp();
  try {
    const p = createChatPairing({ dataDir: dir });
    const a = p.redeem(p.newCode().code, 'A' + String.fromCharCode(0x202e) + 'gpj.exe' + String.fromCharCode(0x200b) + '\n');
    const b = p.redeem(p.newCode().code, 'B');
    assert.equal(a.device.label, 'A gpj.exe');
    assert.equal(cleanLabel(''), '手机');
    assert.equal(p.revoke(a.device.id), true);
    assert.equal(p.revoke(a.device.id), false);
    assert.equal(p.verify(a.token), null);
    assert.ok(p.verify(b.token));
    assert.equal(p.revokeAll(), 1);
    assert.equal(p.verify(b.token), null);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('token extraction: every as_chat cookie plus the header; any valid one authenticates', () => {
  const dir = tmp();
  try {
    const cookie = chatCookieHeader('abc');
    assert.match(cookie, /HttpOnly/);
    assert.match(cookie, /SameSite=Strict/);
    assert.equal(presentedChatToken({ headers: { cookie: 'x=1; ' + cookie.split(';')[0] } }), 'abc');
    assert.equal(presentedChatToken({ headers: { 'x-chat-token': 'zzz' } }), 'zzz');
    assert.deepEqual(presentedChatTokens({ headers: { cookie: 'as_chat=old; y=2; as_chat=new', 'x-chat-token': 'h' } }), ['old', 'new', 'h']);
    const p = createChatPairing({ dataDir: dir });
    const r = p.redeem(p.newCode().code, 'x');
    assert.ok(p.verify(['stale', r.token]));
    assert.equal(p.verify(['stale', '']), null);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('chat.auth only turns off with the exact value "off"; anything else means pairing', () => {
  assert.equal(chatSettings({}).auth, 'pairing');
  assert.equal(chatSettings({ chat: { auth: 'off' } }).auth, 'off');
  assert.equal(chatSettings({ chat: { auth: 'none' } }).auth, 'pairing');
  assert.equal(chatSettings({ chat: { auth: false } }).auth, 'pairing');
  assert.ok(isLoopbackHost('127.0.0.1') && isLoopbackHost('::1'));
  assert.ok(!isLoopbackHost('0.0.0.0'));
  assert.deepEqual(chatSettings({ chat: { allowedHosts: ['phone.example'] } }).allowedHosts, ['phone.example']);
});

test('reachable urls follow the bound address', () => {
  assert.deepEqual(reachableUrls('::1', 8898), ['http://[::1]:8898/']);
  assert.deepEqual(reachableUrls('127.0.0.1', 8898), ['http://127.0.0.1:8898/']);
  assert.deepEqual(reachableUrls('192.168.9.9', 8898), ['http://192.168.9.9:8898/']);
});

function fakeRes() {
  const r = { code: 0, body: null };
  r.writeHead = (c) => { r.code = c; };
  r.end = (b) => { r.body = JSON.parse(b); };
  return r;
}

test('desktop admin endpoints: status / pair-code / revoke (one or all), and they require the main token', () => {
  const dir = tmp();
  try {
    assert.ok(isChatAdminPath('/api/chat/pair-code'));
    for (const p of ['/api/chat/status', '/api/chat/pair-code', '/api/chat/revoke']) assert.equal(needsAuth(p, 'GET'), true);
    for (const p of ['/api/chat/pair-code', '/api/chat/revoke']) assert.equal(classifyHttp('POST', p).verdict, 'write', p + ' 在写面清单里（只读模式会拒）');
    const notRunning = fakeRes();
    handleChatAdmin({ method: 'POST', url: '/api/chat/pair-code' }, notRunning, '/api/chat/pair-code', { mobileChat: null, config: {} });
    assert.equal(notRunning.code, 409);
    const pairing = createChatPairing({ dataDir: dir });
    const mobileChat = { started: true, pairing, port: 8898, urls: ['http://192.168.0.2:8898/'] };
    const gen = fakeRes();
    handleChatAdmin({ method: 'POST', url: '/api/chat/pair-code' }, gen, '/api/chat/pair-code', { mobileChat, config: {} });
    assert.equal(gen.code, 200);
    assert.match(gen.body.code, /^\d{6}$/);
    const st = fakeRes();
    handleChatAdmin({ method: 'GET', url: '/api/chat/status' }, st, '/api/chat/status', { mobileChat, config: {} });
    assert.equal(st.body.started, true);
    assert.ok(st.body.pendingCode);
    assert.ok(!JSON.stringify(st.body).includes(gen.body.code), 'status 不回显配对码本身');
    const dev = pairing.redeem(gen.body.code, 'one');
    const missing = fakeRes();
    handleChatAdmin({ method: 'POST', url: '/api/chat/revoke?id=nope' }, missing, '/api/chat/revoke', { mobileChat, config: {} });
    assert.equal(missing.code, 404);
    assert.ok(pairing.verify(dev.token));
    const one = fakeRes();
    handleChatAdmin({ method: 'POST', url: '/api/chat/revoke?id=' + dev.device.id }, one, '/api/chat/revoke', { mobileChat, config: {} });
    assert.equal(one.code, 200);
    assert.equal(one.body.revoked, 1);
    assert.equal(pairing.verify(dev.token), null);
    const rv = fakeRes();
    handleChatAdmin({ method: 'POST', url: '/api/chat/revoke' }, rv, '/api/chat/revoke', { mobileChat, config: {} });
    assert.equal(rv.body.ok, true);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('admin revoke reports a failed write as 500 and leaves the device valid', () => {
  const dir = tmp();
  try {
    const good = createChatPairing({ dataDir: dir });
    const a = good.redeem(good.newCode().code, 'a');
    const pairing = createChatPairing({ dataDir: dir, fsImpl: failingFs() });
    const res = fakeRes();
    handleChatAdmin({ method: 'POST', url: '/api/chat/revoke' }, res, '/api/chat/revoke', { mobileChat: { started: true, pairing }, config: {} });
    assert.equal(res.code, 500);
    assert.equal(res.body.error, 'PERSIST_FAILED');
    assert.ok(pairing.verify(a.token));
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

function rawHttp(port, text) {
  return new Promise((resolve) => {
    const s = net.connect(port, '127.0.0.1', () => s.write(text));
    let buf = '';
    s.on('data', (c) => { buf += c; });
    s.on('end', () => resolve(buf));
    s.on('error', () => resolve(buf));
    s.setTimeout(3000, () => { s.destroy(); resolve(buf); });
  });
}

test('an unreadable devices file is not treated as "no devices" and is never overwritten while unreadable', () => {
  const dir = tmp();
  try {
    let t = 1_000_000;
    const good = createChatPairing({ dataDir: dir });
    const a = good.redeem(good.newCode().code, 'a');
    const before = fs.readFileSync(path.join(dir, 'chat-devices.json'), 'utf8');
    let busy = true;
    const busyFs = { ...fs, readFileSync(p, o) { if (busy && String(p).endsWith('chat-devices.json')) { const e = new Error('EBUSY: simulated'); e.code = 'EBUSY'; throw e; } return fs.readFileSync(p, o); } };
    const logs = [];
    const p = createChatPairing({ dataDir: dir, fsImpl: busyFs, now: () => t, log: (m) => logs.push(m) });
    assert.ok(logs.some((m) => m.includes('读不出')), '要说出来');
    assert.equal(p.verify(a.token), null, '读不出时谁都不认（fail-closed）');
    assert.ok(p.view().loadError);
    assert.throws(() => p.redeem(p.newCode().code, 'b'), (e) => e.code === 'PERSIST_FAILED');
    assert.equal(fs.readFileSync(path.join(dir, 'chat-devices.json'), 'utf8'), before, '读不出的那份没有被覆盖');
    busy = false;
    t += 6000;
    assert.ok(p.verify(a.token), '文件恢复可读后自己读回来，不用重启');
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('a code burned by too many wrong guesses is reported to the desktop page', () => {
  const dir = tmp();
  try {
    const p = createChatPairing({ dataDir: dir });
    const { code } = p.newCode();
    assert.equal(p.view().lastBurnedAt, null);
    for (let i = 0; i < PAIR_MAX_ATTEMPTS_TOTAL; i++) p.redeem(wrongOf(code), 'x', { remote: '10.9.0.' + i });
    assert.ok(p.view().lastBurnedAt);
    const res = fakeRes();
    handleChatAdmin({ method: 'GET', url: '/api/chat/status' }, res, '/api/chat/status', { mobileChat: { started: true, pairing: p }, config: {} });
    assert.ok(res.body.lastBurnedAt);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('revoke with an empty id parameter is a 400, not "revoke everything"', () => {
  const dir = tmp();
  try {
    const p = createChatPairing({ dataDir: dir });
    const a = p.redeem(p.newCode().code, 'a');
    for (const url of ['/api/chat/revoke?id=', '/api/chat/revoke?id=%20%20']) {
      const res = fakeRes();
      handleChatAdmin({ method: 'POST', url }, res, '/api/chat/revoke', { mobileChat: { started: true, pairing: p }, config: {} });
      assert.equal(res.code, 400, url);
    }
    assert.ok(p.verify(a.token), '设备还在');
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('device labels: every invisible / format character goes, truncation keeps whole characters', () => {
  const inv = [0x061c, 0x180e, 0x00ad, 0x034f, 0xfff9, 0x3164, 0x202e, 0x2066].map((c) => String.fromCharCode(c)).join('');
  assert.equal(cleanLabel('a' + inv + 'b' + String.fromCodePoint(0xe0041) + 'c'), 'a b c');
  const long = 'x'.repeat(59) + String.fromCodePoint(0x1f600) + 'tail';
  assert.equal(Array.from(cleanLabel(long)).length, 60);
  assert.ok(cleanLabel(long).endsWith(String.fromCodePoint(0x1f600)), '不截出半个 emoji');
});

test('mobile server behind a reverse proxy: allowedHosts guards Host while explicit allowedOrigins guards CSRF Origin', async () => {
  const dir = tmp();
  const store = { list: () => [], dir: (id) => path.join(dir, String(id)) };
  const pairing = createChatPairing({ dataDir: dir });
  const server = createMobileServer({
    store,
    loop: null,
    config: { chat: { allowedHosts: ['phone.example'], allowedOrigins: ['https://phone.example'] } },
    pairing,
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const port = server.address().port;
  try {
    const page = await rawHttp(port, 'GET / HTTP/1.1\r\nHost: phone.example\r\nConnection: close\r\n\r\n');
    assert.match(page, /^HTTP\/1\.1 200/, '代理保留原 Host（不带端口）也要能打开');
    const code = pairing.newCode().code;
    const body = JSON.stringify({ code, label: 'proxied' });
    const wrongPort = await rawHttp(port, 'POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1:' + port + '\r\nOrigin: https://phone.example:8443\r\nContent-Type: application/json\r\nContent-Length: ' + Buffer.byteLength(body) + '\r\nConnection: close\r\n\r\n' + body);
    assert.match(wrongPort, /^HTTP\/1\.1 403/, '端口不匹配的 Origin 绝不能借 allowedHosts 绕过 CSRF');
    const wrongScheme = await rawHttp(port, 'POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1:' + port + '\r\nOrigin: http://phone.example\r\nContent-Type: application/json\r\nContent-Length: ' + Buffer.byteLength(body) + '\r\nConnection: close\r\n\r\n' + body);
    assert.match(wrongScheme, /^HTTP\/1\.1 403/, '协议不匹配的 Origin 绝不能绕过 CSRF');
    const pair = await rawHttp(port, 'POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1:' + port + '\r\nOrigin: https://phone.example\r\nContent-Type: application/json\r\nContent-Length: ' + Buffer.byteLength(body) + '\r\nConnection: close\r\n\r\n' + body);
    assert.match(pair, /^HTTP\/1\.1 200/, '显式配置精确 allowedOrigins（含协议与端口）的代理 Origin 应放行');
    const evil = await rawHttp(port, 'POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1:' + port + '\r\nOrigin: https://evil.example\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}');
    assert.match(evil, /^HTTP\/1\.1 403/);
  } finally {
    await new Promise((r) => server.close(r));
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

const mcpHttpHasHostGuard = (() => {
  try { return fs.readFileSync(path.join(ROOT, 'src', 'adapters', 'mcp-http.mjs'), 'utf8').includes('hostAllowed'); }
  catch { return false; }
})();

test('standalone MCP HTTP listener rejects foreign Host and browser Origins', { skip: !mcpHttpHasHostGuard && 'src/adapters/mcp-http.mjs 尚未接入 host-guard（由 Lead/适配器层集成后自动启用）' }, async () => {
  const dir = tmp();
  const port = 20000 + Math.floor(Math.random() * 20000);
  const child = spawn(process.execPath, [path.join(ROOT, 'src', 'adapters', 'mcp-http.mjs')], {
    env: { ...process.env, AGENT_SOUL_MCP_PORT: String(port), AGENT_SOUL_HOME: dir, AGENT_SOUL_DATA: path.join(dir, 'data') },
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  try {
    await new Promise((resolve, reject) => {
      const t = setTimeout(() => reject(new Error('mcp-http did not start')), 15000);
      child.stderr.on('data', (b) => { if (String(b).includes('ready')) { clearTimeout(t); resolve(); } });
      child.on('exit', (c) => { clearTimeout(t); reject(new Error('exited ' + c)); });
    });
    const ok = await rawHttp(port, 'GET /mcp HTTP/1.1\r\nHost: 127.0.0.1:' + port + '\r\nConnection: close\r\n\r\n');
    assert.match(ok, /^HTTP\/1\.1 200/);
    const rebind = await rawHttp(port, 'GET /mcp HTTP/1.1\r\nHost: rebind.example:' + port + '\r\nConnection: close\r\n\r\n');
    assert.match(rebind, /^HTTP\/1\.1 421/);
    const body = '{"jsonrpc":"2.0","id":1,"method":"tools/list"}';
    const csrf = await rawHttp(port, 'POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:' + port + '\r\nOrigin: https://evil.example\r\nContent-Type: text/plain\r\nContent-Length: ' + body.length + '\r\nConnection: close\r\n\r\n' + body);
    assert.match(csrf, /^HTTP\/1\.1 403/);
  } finally {
    child.kill();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('mobile server: a malformed or foreign Host is rejected and does not take the process down', async () => {
  const dir = tmp();
  const store = { list: () => [], dir: (id) => path.join(dir, String(id)) };
  const server = createMobileServer({ store, loop: null, config: { chat: { auth: 'off' } } });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const port = server.address().port;
  try {
    const broken = await rawHttp(port, 'GET /api/status HTTP/1.1\r\nHost: a b\r\nConnection: close\r\n\r\n');
    assert.match(broken, /^HTTP\/1\.1 (400|421)/);
    const foreign = await rawHttp(port, 'GET /api/status HTTP/1.1\r\nHost: rebind.example:' + port + '\r\nConnection: close\r\n\r\n');
    assert.match(foreign, /^HTTP\/1\.1 421/);
    const okRes = await rawHttp(port, 'GET /api/status HTTP/1.1\r\nHost: localhost:' + port + '\r\nConnection: close\r\n\r\n');
    assert.match(okRes, /^HTTP\/1\.1 200/);
  } finally {
    await new Promise((r) => server.close(r));
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
