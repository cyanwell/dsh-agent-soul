import { test } from 'node:test';
import assert from 'node:assert';
import { createEntryPathAdapter, matchesEntryPath, ENTRY_ADAPTER_ID } from '../src/hpa/adapters/entrypoint.mjs';
import { Loader } from '../src/hpa/loader.mjs';
import { Host } from '../src/hpa/host.mjs';
import { normalizeDescriptor, normalizeCapabilityName, isKnownCapability, CAPABILITY_ALIASES } from '../src/hpa/contract.mjs';

// ── 能力别名 ──

test('别名：复数能力被判为已知', () => {
  assert.ok(isKnownCapability('routes'));
  assert.ok(isKnownCapability('services'));
  assert.ok(isKnownCapability('events'));
  assert.ok(isKnownCapability('tools'));
  assert.ok(!isKnownCapability('routez'));
});

test('别名：归一化成单数', () => {
  assert.strictEqual(normalizeCapabilityName('routes'), 'route');
  assert.strictEqual(normalizeCapabilityName('services'), 'service');
  assert.strictEqual(normalizeCapabilityName('route'), 'route');
  assert.strictEqual(normalizeCapabilityName('org:acme.tray'), 'org:acme.tray');
  assert.strictEqual(normalizeCapabilityName(''), '');
});

test('别名：normalizeDescriptor 去重并归一化', () => {
  const n = normalizeDescriptor({
    id: 'x',
    activate() {},
    capabilities: ['mcp', 'routes', 'services', 'events', 'routes'],
  });
  assert.deepStrictEqual(n.capabilities, ['mcp', 'route', 'service', 'event']);
});

test('别名：CAPABILITY_ALIASES 对象被冻结', () => {
  assert.ok(Object.isFrozen(CAPABILITY_ALIASES));
});

// ── entryPath 适配器 ──

test('matchesEntryPath：认 entryPath + 有预加载', () => {
  assert.strictEqual(matchesEntryPath({ entryPath: '/a/b.mjs', __preloaded: { module: {} } }), true);
});

test('matchesEntryPath：已有 activate 的不认领（留给 legacy）', () => {
  assert.strictEqual(
    matchesEntryPath({ entryPath: '/a/b.mjs', activate() {}, __preloaded: { module: {} } }),
    false
  );
});

test('matchesEntryPath：没预加载不认', () => {
  assert.strictEqual(matchesEntryPath({ entryPath: '/a/b.mjs' }), false);
});

test('matchesEntryPath：不是对象返回 false', () => {
  assert.strictEqual(matchesEntryPath(null), false);
  assert.strictEqual(matchesEntryPath('x'), false);
});

test('toSpc：从预加载模块取 activate，并补 tool 能力', () => {
  const src = {
    id: 'soul-swarm',
    name: '蜂群',
    version: '0.5.1',
    description: '多智能体',
    category: 'plugin',
    capabilities: ['mcp', 'routes', 'services', 'events'],
    requires: [],
    entryPath: 'D:/fake/index.mjs',
    __preloaded: { module: { activate() {} } },
  };
  const adapter = createEntryPathAdapter();
  const spc = adapter.adapter.toSpc(src);
  assert.strictEqual(spc.id, 'soul-swarm');
  assert.strictEqual(typeof spc.activate, 'function');
  // tool 被补齐，且复数别名被保留（归一化在 contract 层做）
  assert.ok(spc.capabilities.includes('tool'));
  assert.strictEqual(spc.meta.entryPath, 'D:/fake/index.mjs');
});

test('toSpc：模块没有 activate 时抛错', () => {
  const adapter = createEntryPathAdapter();
  assert.throws(
    () => adapter.adapter.toSpc({ id: 'x', entryPath: '/a', __preloaded: { module: {} } }),
    /没有导出 activate/
  );
});

test('toSpc：没预加载时抛错', () => {
  const adapter = createEntryPathAdapter();
  assert.throws(() => adapter.adapter.toSpc({ id: 'x', entryPath: '/a' }), /不是 entryPath 形式/);
});

test('适配器自身是合法的 HPA 描述符', () => {
  const a = createEntryPathAdapter();
  assert.strictEqual(a.id, ENTRY_ADAPTER_ID);
  assert.strictEqual(a.category, 'adapter');
  assert.deepStrictEqual(a.capabilities, ['adapter']);
  assert.strictEqual(typeof a.adapter.matches, 'function');
  assert.strictEqual(typeof a.adapter.toSpc, 'function');
  assert.strictEqual(typeof a.adapter.verify, 'function');
});

test('verify：缺 description 和 entryPath 给 warning', () => {
  const a = createEntryPathAdapter();
  const r = a.adapter.verify({ id: 'x', description: '', meta: {} });
  assert.strictEqual(r.ok, true);
  assert.strictEqual(r.warnings.length, 2);
});
