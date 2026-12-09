import { test } from 'node:test';
import assert from 'node:assert';
import { negotiate, normalizeCapabilityName, isKnownCapability, CAPABILITY_ALIASES } from '../src/hpa/contract.mjs';

// ── plugin: 前缀依赖 ──

test('negotiate：plugin: 前缀查已加载插件', () => {
  const r = negotiate(
    { requires: ['plugin:soul-swarm'] },
    { capabilities: [], services: [], plugins: ['soul-swarm'] }
  );
  assert.strictEqual(r.loaded, true);
  assert.deepStrictEqual(r.missingRequired, []);
});

test('negotiate：plugin: 目标不存在则缺依赖', () => {
  const r = negotiate(
    { requires: ['plugin:soul-swarm'] },
    { capabilities: [], services: [], plugins: [] }
  );
  assert.strictEqual(r.loaded, false);
  assert.deepStrictEqual(r.missingRequired, ['plugin:soul-swarm']);
});

test('negotiate：裸插件 id 兜底能命中（agent-committee 的真实写法）', () => {
  const r = negotiate(
    { requires: ['soul-swarm'] },
    { capabilities: ['tool'], services: [], plugins: ['soul-swarm'] }
  );
  assert.strictEqual(r.loaded, true);
});

test('negotiate：裸名先当能力查，能力命中也算满足', () => {
  const r = negotiate(
    { requires: ['tool'] },
    { capabilities: ['tool'], services: [], plugins: [] }
  );
  assert.strictEqual(r.loaded, true);
});

test('negotiate：裸名既不是能力也不是插件 → 缺依赖', () => {
  const r = negotiate(
    { requires: ['nonexistent-thing'] },
    { capabilities: ['tool'], services: [], plugins: [] }
  );
  assert.strictEqual(r.loaded, false);
  assert.deepStrictEqual(r.missingRequired, ['nonexistent-thing']);
});

test('negotiate：service: 仍然走服务表', () => {
  const r = negotiate(
    { requires: ['service:llm'] },
    { capabilities: [], services: ['llm'], plugins: [] }
  );
  assert.strictEqual(r.loaded, true);
});

test('negotiate：optional 缺失 → degraded 但仍加载', () => {
  const r = negotiate(
    { requires: ['plugin:soul-swarm'], optional: ['service:tts'] },
    { capabilities: [], services: [], plugins: ['soul-swarm'] }
  );
  assert.strictEqual(r.loaded, true);
  assert.strictEqual(r.degraded, true);
  assert.deepStrictEqual(r.missingOptional, ['service:tts']);
});

// ── 能力别名与归一化 ──

test('别名：复数被判为已知', () => {
  assert.ok(isKnownCapability('routes'));
  assert.ok(isKnownCapability('services'));
  assert.ok(isKnownCapability('events'));
  assert.ok(isKnownCapability('tools'));
  assert.ok(!isKnownCapability('routez'));
});

test('别名：归一化映射正确', () => {
  assert.strictEqual(normalizeCapabilityName('routes'), 'route');
  assert.strictEqual(normalizeCapabilityName('services'), 'service');
  assert.strictEqual(normalizeCapabilityName('events'), 'event');
  assert.strictEqual(normalizeCapabilityName('tools'), 'tool');
  assert.strictEqual(normalizeCapabilityName('route'), 'route');
});

test('别名：org: 命名空间不被改写', () => {
  assert.strictEqual(normalizeCapabilityName('org:acme.tray'), 'org:acme.tray');
  assert.strictEqual(normalizeCapabilityName('org:routes'), 'org:routes');
});

test('别名：空值与非法输入返回空串', () => {
  assert.strictEqual(normalizeCapabilityName(''), '');
  assert.strictEqual(normalizeCapabilityName(null), '');
  assert.strictEqual(normalizeCapabilityName(undefined), '');
});

test('别名：表本身被冻结', () => {
  assert.ok(Object.isFrozen(CAPABILITY_ALIASES));
});
