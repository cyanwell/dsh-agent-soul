import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createChatPairing, presentedChatToken, chatCookieHeader, PAIR_MAX_ATTEMPTS, PAIR_CODE_TTL_MS } from '../src/chat/pairing.mjs';
import { chatSettings, isLoopbackHost } from '../src/chat/mobile.mjs';
import { handleChatAdmin, isChatAdminPath } from '../src/chat/admin-http.mjs';
import { needsAuth } from '../src/web/auth.mjs';

function tmp() { return fs.mkdtempSync(path.join(os.tmpdir(), 'as-pair-')); }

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
    assert.equal(p.redeem(code).error, 'NO_ACTIVE_CODE');
    const disk = fs.readFileSync(p.file, 'utf8');
    assert.ok(!disk.includes(r.token));
    // 重新加载（模拟重启）后凭证仍然有效
    assert.ok(createChatPairing({ dataDir: dir }).verify(r.token));
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('pairing code expires and burns after too many wrong guesses', () => {
  const dir = tmp();
  try {
    let t = 1_000_000;
    const p = createChatPairing({ dataDir: dir, now: () => t });
    const { code } = p.newCode();
    t += PAIR_CODE_TTL_MS + 1;
    assert.equal(p.redeem(code).error, 'CODE_EXPIRED');
    const c2 = p.newCode().code;
    const wrong = c2 === '000000' ? '000001' : '000000';
    let last;
    for (let i = 0; i < PAIR_MAX_ATTEMPTS; i++) last = p.redeem(wrong);
    assert.equal(last.error, 'CODE_BURNED');
    assert.equal(p.redeem(c2).error, 'NO_ACTIVE_CODE');
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('revokeAll invalidates every device; cookie/header token extraction', () => {
  const dir = tmp();
  try {
    const p = createChatPairing({ dataDir: dir });
    const a = p.redeem(p.newCode().code);
    const b = p.redeem(p.newCode().code);
    assert.equal(p.revokeAll(), 2);
    assert.equal(p.verify(a.token), null);
    assert.equal(p.verify(b.token), null);
    const cookie = chatCookieHeader('abc');
    assert.match(cookie, /HttpOnly/);
    assert.match(cookie, /SameSite=Strict/);
    assert.equal(presentedChatToken({ headers: { cookie: 'x=1; ' + cookie.split(';')[0] } }), 'abc');
    assert.equal(presentedChatToken({ headers: { 'x-chat-token': 'zzz' } }), 'zzz');
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('chat.auth only turns off with the exact value "off"; anything else means pairing', () => {
  assert.equal(chatSettings({}).auth, 'pairing');
  assert.equal(chatSettings({ chat: { auth: 'off' } }).auth, 'off');
  assert.equal(chatSettings({ chat: { auth: 'none' } }).auth, 'pairing');
  assert.equal(chatSettings({ chat: { auth: false } }).auth, 'pairing');
  assert.ok(isLoopbackHost('127.0.0.1') && isLoopbackHost('::1'));
  assert.ok(!isLoopbackHost('0.0.0.0'));
});

function fakeRes() {
  const r = { code: 0, body: null };
  r.writeHead = (c) => { r.code = c; };
  r.end = (b) => { r.body = JSON.parse(b); };
  return r;
}

test('desktop admin endpoints: status / pair-code / revoke, and they require the main token', () => {
  const dir = tmp();
  try {
    assert.ok(isChatAdminPath('/api/chat/pair-code'));
    for (const p of ['/api/chat/status', '/api/chat/pair-code', '/api/chat/revoke']) assert.equal(needsAuth(p, 'GET'), true);
    const notRunning = fakeRes();
    handleChatAdmin({ method: 'POST' }, notRunning, '/api/chat/pair-code', { mobileChat: null, config: {} });
    assert.equal(notRunning.code, 409);
    const pairing = createChatPairing({ dataDir: dir });
    const mobileChat = { started: true, pairing, port: 8898, urls: ['http://192.168.0.2:8898/'] };
    const gen = fakeRes();
    handleChatAdmin({ method: 'POST' }, gen, '/api/chat/pair-code', { mobileChat, config: {} });
    assert.equal(gen.code, 200);
    assert.match(gen.body.code, /^\d{6}$/);
    const st = fakeRes();
    handleChatAdmin({ method: 'GET' }, st, '/api/chat/status', { mobileChat, config: {} });
    assert.equal(st.body.started, true);
    assert.ok(st.body.pendingCode);
    assert.ok(!JSON.stringify(st.body).includes(gen.body.code), 'status 不回显配对码本身');
    const rv = fakeRes();
    handleChatAdmin({ method: 'POST' }, rv, '/api/chat/revoke', { mobileChat, config: {} });
    assert.equal(rv.body.ok, true);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});
