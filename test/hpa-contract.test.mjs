import { test } from 'node:test';
import assert from 'node:assert';
import {
  PLUGIN_ID_RE,
  KNOWN_CAPABILITIES,
  ERROR_CODES,
  makeError,
  validateDescriptor,
  normalizeDescriptor,
  isKnownCapability,
  verifyDeclarations,
  validateConfig,
  negotiate,
} from '../src/hpa/contract.mjs';

test('PLUGIN_ID_RE 规则', () => {
  assert.ok(PLUGIN_ID_RE.test('my-plugin'));
  assert.ok(PLUGIN_ID_RE.test('a1'));
  assert.ok(PLUGIN_ID_RE.test('a_b-c'));
  assert.ok(!PLUGIN_ID_RE.test('-a'));        // 不能以 - 开头
  assert.ok(!PLUGIN_ID_RE.test('A'));         // 不能大写
  assert.ok(!PLUGIN_ID_RE.test('my plugin')); // 不能有空格
  assert.ok(!PLUGIN_ID_RE.test('x'.repeat(65)));
});

test('makeError 结构固定', () => {
  const e = makeError('CODE_X', '人话说明', 'plug-1', { a: 1 });
  assert.deepEqual(e, { ok: false, code: 'CODE_X', message: '人话说明', pluginId: 'plug-1', detail: { a: 1 } });
  const e2 = makeError('CODE_Y', 'msg');
  assert.strictEqual(e2.detail, undefined);
});

test('validateDescriptor：最小合法插件通过', () => {
  const r = validateDescriptor({ id: 'hello', activate() {} });
  assert.strictEqual(r.ok, true);
  assert.deepStrictEqual(r.errors, []);
});

test('validateDescriptor：缺 id 失败', () => {
  const r = validateDescriptor({ activate() {} });
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.errors[0].code, ERROR_CODES.PLUGIN_ID_INVALID);
});

test('validateDescriptor：缺 activate 失败', () => {
  const r = validateDescriptor({ id: 'x' });
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.errors[0].code, ERROR_CODES.PLUGIN_ACTIVATE_FAILED);
});

test('validateDescriptor：未知能力失败', () => {
  const r = validateDescriptor({ id: 'x', activate() {}, capabilities: ['tool', 'nonsense'] });
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.errors[0].code, ERROR_CODES.CAPABILITY_DENIED);
  assert.match(r.errors[0].detail, /nonsense/);
});

test('validateDescriptor：组织命名空间能力通过', () => {
  const r = validateDescriptor({ id: 'x', activate() {}, capabilities: ['org:acme.tray'] });
  assert.strictEqual(r.ok, true);
});

test('validateDescriptor：契约版本过高被拒', () => {
  const r = validateDescriptor({ id: 'x', activate() {}, spc: '9.0' });
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.errors[0].code, ERROR_CODES.SPC_VERSION_UNSUPPORTED);
});

test('validateDescriptor：永远不抛异常', () => {
  for (const bad of [null, undefined, 42, 'str', [], {}, { id: {} }]) {
    assert.doesNotThrow(() => validateDescriptor(bad));
  }
});

test('normalizeDescriptor：补全默认值且不改入参', () => {
  const raw = { id: 'x', activate() {} };
  const n = normalizeDescriptor(raw);
  assert.strictEqual(n.id, 'x');
  assert.strictEqual(n.name, 'x');           // 缺省 = id
  assert.strictEqual(n.version, '0.0.0');
  assert.strictEqual(n.category, 'core');
  assert.strictEqual(n.enabled, true);
  assert.deepStrictEqual(n.capabilities, []);
  assert.strictEqual(n.isolation, 'worker'); // [L] 默认 worker
  assert.strictEqual(n.spc, '1.0');
  assert.strictEqual(raw.name, undefined);   // 入参未被修改
});

test('normalizeDescriptor：非法 isolation 回落到默认', () => {
  const n = normalizeDescriptor({ id: 'x', activate() {}, isolation: 'magic' });
  assert.strictEqual(n.isolation, 'worker');
});

test('isKnownCapability', () => {
  assert.ok(isKnownCapability('tool'));
  assert.ok(isKnownCapability('ui.notification'));
  assert.ok(isKnownCapability('org:foo'));
  assert.ok(!isKnownCapability('org:'));
  assert.ok(!isKnownCapability('whatever'));
});

test('verifyDeclarations：声明 tool 但没注册 → 声明失真', () => {
  const r = verifyDeclarations(['tool'], { tools: 0 });
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.warnings[0].code, 'CAPABILITY_UNUSED');
});

test('verifyDeclarations：注册了 tool 但没声明 → 未声明', () => {
  const r = verifyDeclarations([], { tools: 4 });
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.warnings[0].code, 'CAPABILITY_UNDECLARED');
});

test('verifyDeclarations：一致时无警告', () => {
  const r = verifyDeclarations(['tool', 'route'], { tools: 2, routes: 1 });
  assert.strictEqual(r.ok, true);
  assert.deepStrictEqual(r.warnings, []);
});

test('validateConfig：填默认值', () => {
  const schema = {
    type: 'object',
    properties: {
      interval: { type: 'number', default: 60, minimum: 10 },
      mode: { type: 'string', enum: ['fast', 'safe'], default: 'safe' },
    },
  };
  const r = validateConfig(schema, {});
  assert.strictEqual(r.ok, true);
  assert.strictEqual(r.value.interval, 60);
  assert.strictEqual(r.value.mode, 'safe');
});

test('validateConfig：required 缺失失败', () => {
  const schema = { type: 'object', properties: { apiKey: { type: 'string' } }, required: ['apiKey'] };
  const r = validateConfig(schema, {});
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.errors[0].field, 'apiKey');
});

test('validateConfig：minimum 越界失败', () => {
  const schema = { type: 'object', properties: { n: { type: 'number', minimum: 10 } } };
  const r = validateConfig(schema, { n: 5 });
  assert.strictEqual(r.ok, false);
});

test('validateConfig：enum 越界失败', () => {
  const schema = { type: 'object', properties: { m: { type: 'string', enum: ['a', 'b'] } } };
  const r = validateConfig(schema, { m: 'z' });
  assert.strictEqual(r.ok, false);
});

test('negotiate：required 全满足 → loaded', () => {
  const r = negotiate(
    { requires: ['service:llm'] },
    { capabilities: ['tool'], services: ['llm'] }
  );
  assert.strictEqual(r.loaded, true);
  assert.strictEqual(r.degraded, false);
});

test('negotiate：required 缺失 → 不加载', () => {
  const r = negotiate(
    { requires: ['service:tts'] },
    { capabilities: ['tool'], services: ['llm'] }
  );
  assert.strictEqual(r.loaded, false);
  assert.deepStrictEqual(r.missingRequired, ['service:tts']);
});

test('negotiate：only optional 缺失 → 降级但加载', () => {
  const r = negotiate(
    { requires: ['service:llm'], optional: ['service:tts'] },
    { capabilities: ['tool'], services: ['llm'] }
  );
  assert.strictEqual(r.loaded, true);
  assert.strictEqual(r.degraded, true);
  assert.deepStrictEqual(r.missingOptional, ['service:tts']);
});

test('契约层无副作用：多次调用结果一致', () => {
  const raw = { id: 'x', activate() {}, capabilities: ['tool'] };
  const a = normalizeDescriptor(raw);
  const b = normalizeDescriptor(raw);
  assert.deepStrictEqual(a.capabilities, b.capabilities);
  assert.strictEqual(a.id, b.id);
});
