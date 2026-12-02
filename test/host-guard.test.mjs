import test from 'node:test';
import assert from 'node:assert/strict';
import os from 'node:os';
import { parseHostHeader, hostAllowed, originAllowed, isLoopbackName, localLanNames } from '../src/web/host-guard.mjs';

test('parseHostHeader: host, port, IPv6 brackets; rejects junk', () => {
  assert.deepEqual(parseHostHeader('127.0.0.1:7310'), { host: '127.0.0.1', port: 7310 });
  assert.deepEqual(parseHostHeader('LocalHost'), { host: 'localhost', port: null });
  assert.deepEqual(parseHostHeader('[::1]:8898'), { host: '::1', port: 8898 });
  assert.deepEqual(parseHostHeader('[fe80::1%25eth0]:8898'), { host: 'fe80::1', port: 8898 });
  for (const bad of ['a b', '::1', 'x:y', 'h:70000', 'h:0', 'user@h', 'h/x', '[::1', '[::1]x', '']) {
    assert.equal(parseHostHeader(bad), null, bad);
  }
});

test('hostAllowed: loopback names on the right port only', () => {
  const o = { port: 7310 };
  for (const h of ['127.0.0.1:7310', 'localhost:7310', '[::1]:7310', '127.8.9.10:7310', 'localhost.:7310']) assert.ok(hostAllowed(h, o), h);
  assert.equal(hostAllowed('127.0.0.1:7311', o), false, '端口不对');
  assert.equal(hostAllowed('127.0.0.1', o), false, '没写端口 = 80，不对');
  assert.ok(hostAllowed('127.0.0.1', { port: 80 }));
  assert.equal(hostAllowed('rebind.example:7310', o), false);
  assert.equal(hostAllowed('a b', o), false);
  assert.ok(hostAllowed(undefined, o), '不带 Host 的只可能是非浏览器客户端');
});

test('hostAllowed: LAN names only when includeLan; extras always', () => {
  const lan = [...localLanNames()].find((n) => !isLoopbackName(n) && !n.includes(':'));
  if (lan) {
    assert.equal(hostAllowed(lan + ':8898', { port: 8898 }), false, '绑回环时不认局域网名字');
    assert.ok(hostAllowed(lan + ':8898', { port: 8898, includeLan: true }));
  }
  const hn = os.hostname().toLowerCase();
  assert.ok(hostAllowed(hn + ':8898', { port: 8898, includeLan: true }), '主机名');
  assert.ok(hostAllowed('Phone.Example:8898', { port: 8898, extra: ['phone.example'] }));
  assert.equal(hostAllowed('phone.example:8898', { port: 8898, extra: [] }), false);
});

test('originAllowed: absent is fine; present must be an allowed local origin', () => {
  const o = { port: 7310 };
  assert.ok(originAllowed(undefined, o));
  assert.ok(originAllowed('http://127.0.0.1:7310', o));
  assert.equal(originAllowed('https://evil.example', o), false);
  assert.equal(originAllowed('null', o), false);
  assert.equal(originAllowed('file://', o), false);
  assert.equal(originAllowed('http://127.0.0.1:8898', o), false, '别的端口上的页面也不行');
});
