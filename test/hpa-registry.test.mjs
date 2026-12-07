import { test } from 'node:test';
import assert from 'node:assert';
import { Registry, STATE } from '../src/hpa/registry.mjs';
import { normalizeDescriptor, DEFAULT_QUOTA, ERROR_CODES } from '../src/hpa/contract.mjs';

function mk(id, extra = {}) {
  return normalizeDescriptor({ id, activate() {}, ...extra });
}

test('register：成功登记，初始状态 registered', () => {
  const r = new Registry();
  const res = r.register(mk('p1'));
  assert.strictEqual(res.ok, true);
  assert.strictEqual(r.get('p1').state, STATE.REGISTERED);
});

test('register：id 重复被拒', () => {
  const r = new Registry();
  r.register(mk('p1'));
  const res = r.register(mk('p1'));
  assert.strictEqual(res.ok, false);
  assert.strictEqual(res.code, ERROR_CODES.PLUGIN_ID_DUPLICATE);
});

test('register：缺 id 被拒', () => {
  const r = new Registry();
  const res = r.register({ activate() {} });
  assert.strictEqual(res.ok, false);
  assert.strictEqual(res.code, ERROR_CODES.PLUGIN_ID_INVALID);
});

test('能力反查', () => {
  const r = new Registry();
  r.register(mk('a', { capabilities: ['tool'] }));
  r.register(mk('b', { capabilities: ['tool', 'route'] }));
  r.register(mk('c', { capabilities: ['route'] }));
  assert.deepStrictEqual(r.byCapability('tool').sort(), ['a', 'b']);
  assert.deepStrictEqual(r.byCapability('route').sort(), ['b', 'c']);
  assert.deepStrictEqual(r.byCapability('nope'), []);
});

test('unregister：清理索引', () => {
  const r = new Registry();
  r.register(mk('a', { capabilities: ['tool'] }));
  assert.deepStrictEqual(r.byCapability('tool'), ['a']);
  r.unregister('a');
  assert.deepStrictEqual(r.byCapability('tool'), []);
  assert.strictEqual(r.get('a'), null);
});

test('状态迁移：registered → activating → active', () => {
  const r = new Registry();
  r.register(mk('p'));
  assert.strictEqual(r.markActivating('p').ok, true);
  assert.strictEqual(r.markActive('p').ok, true);
  assert.strictEqual(r.get('p').state, STATE.ACTIVE);
});

test('状态迁移：非法跳转被拒（registered → active）', () => {
  const r = new Registry();
  r.register(mk('p'));
  const res = r.markActive('p');
  assert.strictEqual(res.ok, false);
  assert.strictEqual(res.code, 'INVALID_TRANSITION');
});

test('状态迁移：任何状态可置 failed', () => {
  const r = new Registry();
  r.register(mk('p'));
  r.markActivating('p');
  r.markActive('p');
  const res = r.markFailed('p', { message: 'boom' });
  assert.strictEqual(res.ok, true);
  assert.strictEqual(r.get('p').state, STATE.FAILED);
  assert.deepStrictEqual(r.get('p').error, { message: 'boom' });
});

test('状态迁移：skipped 可回到 activating', () => {
  const r = new Registry();
  r.register(mk('p'));
  r.markSkipped('p');
  assert.strictEqual(r.get('p').state, STATE.SKIPPED);
  assert.strictEqual(r.markActivating('p').ok, true);
});

test('addTool：配额上限生效', () => {
  const r = new Registry();
  r.register(mk('p'));
  const small = { ...DEFAULT_QUOTA, maxTools: 2 };
  assert.strictEqual(r.addTool('p', 't1', small).ok, true);
  assert.strictEqual(r.addTool('p', 't2', small).ok, true);
  const third = r.addTool('p', 't3', small);
  assert.strictEqual(third.ok, false);
  assert.strictEqual(third.code, ERROR_CODES.QUOTA_EXCEEDED);
});

test('addService：服务名重复被拒', () => {
  const r = new Registry();
  r.register(mk('a'));
  r.register(mk('b'));
  assert.strictEqual(r.addService('a', 'tts').ok, true);
  const dup = r.addService('b', 'tts');
  assert.strictEqual(dup.ok, false);
  assert.strictEqual(dup.code, ERROR_CODES.SERVICE_DUPLICATE);
  assert.strictEqual(r.serviceProvider('tts'), 'a');
});

test('unregister 后服务名释放', () => {
  const r = new Registry();
  r.register(mk('a'));
  r.addService('a', 'tts');
  r.unregister('a');
  assert.strictEqual(r.serviceProvider('tts'), null);
  r.register(mk('b'));
  assert.strictEqual(r.addService('b', 'tts').ok, true);
});

test('stats 统计准确', () => {
  const r = new Registry();
  r.register(mk('a', { capabilities: ['tool'] }));
  r.register(mk('b', { capabilities: ['route'] }));
  r.markActivating('a');
  r.markActive('a');
  r.addTool('a', 't1');
  r.addRoute('b', 'GET /x');
  const s = r.stats();
  assert.strictEqual(s.total, 2);
  assert.strictEqual(s.active, 1);
  assert.strictEqual(s.registered, 1);
  assert.strictEqual(s.tools, 1);
  assert.strictEqual(s.routes, 1);
});

test('auditDeclarations：声明 tool 但没注册 → 降级', () => {
  const r = new Registry();
  r.register(mk('p', { capabilities: ['tool'] }));
  r.markActivating('p');
  r.markActive('p');
  const res = r.auditDeclarations();
  assert.deepStrictEqual(res.degraded, ['p']);
  assert.strictEqual(r.get('p').state, STATE.DEGRADED);
  assert.match(r.get('p').warnings[0].message, /声明失真/);
});

test('auditDeclarations：声明与注册一致 → 不降级', () => {
  const r = new Registry();
  r.register(mk('p', { capabilities: ['tool'] }));
  r.markActivating('p');
  r.markActive('p');
  r.addTool('p', 't1');
  const res = r.auditDeclarations();
  assert.deepStrictEqual(res.degraded, []);
  assert.strictEqual(r.get('p').state, STATE.ACTIVE);
});

test('all() 按注册顺序稳定', () => {
  const r = new Registry();
  r.register(mk('z'));
  r.register(mk('a'));
  r.register(mk('m'));
  assert.deepStrictEqual(r.all().map((x) => x.id), ['z', 'a', 'm']);
});

test('clear 清空全部', () => {
  const r = new Registry();
  r.register(mk('a'));
  r.clear();
  assert.strictEqual(r.all().length, 0);
  assert.deepStrictEqual(r.byCapability('tool'), []);
});
