// HPA Stage A —— 三个内置插件的描述符合法性 + 契约新增能力（spc 协商）
// 运行方式：node test/hpa-plugins.test.mjs
// （本机沙箱下 node --test 会 spawn EPERM，必须逐文件直跑）
import test from 'node:test';
import assert from 'node:assert/strict';

import {
  validateDescriptor,
  normalizeDescriptor,
  negotiateSpc,
  isSpcSupported,
  SUPPORTED_SPC,
  CURRENT_SPC,
  ERROR_CODES,
} from '../src/hpa/contract.mjs';

import {
  createSoulEchoTelemetryPlugin,
  createBuiltinPluginDescriptors,
} from '../src/plugins/index.mjs';
import { createDshHarnessPlugin } from '../src/plugins/dsh-harness-plugin.mjs';
import { createPeerWatchdogPlugin } from '../src/plugins/peer-watchdog-plugin.mjs';

const soulEcho = () => createSoulEchoTelemetryPlugin();
const dshHarness = () => createDshHarnessPlugin({});
const peerWatchdog = () => createPeerWatchdogPlugin({});

/* ── 1. 三个描述符都过契约校验 ── */

test('soul-echo-telemetry 描述符合法', () => {
  const r = validateDescriptor(soulEcho());
  assert.strictEqual(r.ok, true, JSON.stringify(r.errors));
});

test('dsh-external-harness 描述符合法', () => {
  const r = validateDescriptor(dshHarness());
  assert.strictEqual(r.ok, true, JSON.stringify(r.errors));
});

test('peer-watchdog 描述符合法', () => {
  const r = validateDescriptor(peerWatchdog());
  assert.strictEqual(r.ok, true, JSON.stringify(r.errors));
});

/* ── 2. HPA 新增字段就位 ── */

for (const [label, factory, iso] of [
  ['soul-echo-telemetry', soulEcho, 'inline'],
  ['dsh-external-harness', dshHarness, 'worker'],
  ['peer-watchdog', peerWatchdog, 'worker'],
]) {
  test(label + ' 带 ns / spc / isolation / optional', () => {
    const d = factory();
    assert.strictEqual(d.ns, 'standard');
    assert.strictEqual(d.spc, '1.0');
    assert.strictEqual(d.isolation, iso);
    assert.ok(Array.isArray(d.optional), 'optional 必须是数组');
  });
}

/* ── 3. 各插件特有断言 ── */

test('soul-echo 能力声明是 5 个', () => {
  const d = soulEcho();
  assert.deepStrictEqual(
    d.capabilities.slice().sort(),
    ['event', 'mcp', 'route', 'service', 'tool']
  );
});

test('dsh-harness 补齐 description / enabled / capabilities，且不再是空声明', () => {
  const d = dshHarness();
  assert.ok(d.description && d.description.length > 10);
  assert.strictEqual(d.enabled, true);
  assert.deepStrictEqual(d.capabilities, ['tool', 'route']);
});

test('dsh-harness 顶层不再有非标 status 字段（已收进 meta.statusView）', () => {
  const d = dshHarness();
  assert.strictEqual(d.status, undefined);
  assert.strictEqual(typeof d.meta.statusView, 'function');
});

test('peer-watchdog 的 routes / tools 只作声明性文档放在 meta', () => {
  const d = peerWatchdog();
  assert.strictEqual(d.routes, undefined);
  assert.strictEqual(d.tools, undefined);
  assert.ok(Array.isArray(d.meta.routes) && d.meta.routes.length > 0);
  assert.ok(Array.isArray(d.meta.tools) && d.meta.tools.length > 0);
});

/* ── 4. 归一化补默认值 ── */

test('最小描述符归一化后带齐 HPA 默认值', () => {
  const n = normalizeDescriptor({ id: 'minimal', activate() {} });
  assert.strictEqual(n.ns, 'standard');
  assert.strictEqual(n.spc, CURRENT_SPC);
  assert.strictEqual(n.isolation, 'worker');
  assert.ok(Array.isArray(n.optional));
});

/* ── 5. 新旧并存：旧归一化器不能吞掉 HPA 字段 ── */

test('createBuiltinPluginDescriptors 装载四个内置插件且保留 HPA 字段', () => {
  const list = createBuiltinPluginDescriptors({
    dshHarnessPlugin: dshHarness(),
    peerWatchdogPlugin: peerWatchdog(),
  });
  const ids = list.map((d) => d.id).sort();
  assert.deepStrictEqual(ids, ['companion-what-to-eat', 'dsh-external-harness', 'peer-watchdog', 'soul-echo-telemetry']);
  for (const d of list) {
    assert.strictEqual(d.spc, '1.0', d.id + ' 丢失 spc');
    assert.strictEqual(d.ns, 'standard', d.id + ' 丢失 ns');
    assert.ok(['inline', 'worker', 'process'].includes(d.isolation), d.id + ' isolation 非法');
  }
});

/* ── 6. §4.4 spc 协商四例 ── */

test('spc 未声明 → 补当前代次', () => {
  const r = negotiateSpc(undefined);
  assert.strictEqual(r.ok, true);
  assert.strictEqual(r.defaulted, true);
  assert.strictEqual(r.version, CURRENT_SPC);
});

test('spc 精确命中支持集', () => {
  const r = negotiateSpc('1.0');
  assert.strictEqual(r.ok, true);
  assert.strictEqual(r.defaulted, false);
});

test('spc 代次过高 → SPC_VERSION_UNSUPPORTED / too-new', () => {
  const r = negotiateSpc('9.0');
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, ERROR_CODES.SPC_VERSION_UNSUPPORTED);
  assert.strictEqual(r.detail.reason, 'too-new');
});

test('spc 不在支持集（已弃用/过低）→ SPC_VERSION_UNSUPPORTED / unsupported', () => {
  const r = negotiateSpc('0.9');
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.detail.reason, 'unsupported');
  assert.deepStrictEqual(r.detail.supported, SUPPORTED_SPC.slice());
});

test('isSpcSupported 只认白名单里的精确值', () => {
  assert.strictEqual(isSpcSupported('1.0'), true);
  assert.strictEqual(isSpcSupported('1.0.0'), false);
  assert.strictEqual(isSpcSupported('2.0'), false);
});

test('validateDescriptor 对已弃用代次同样报 SPC_VERSION_UNSUPPORTED', () => {
  const r = validateDescriptor({ id: 'x', activate() {}, spc: '0.9' });
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.errors[0].code, ERROR_CODES.SPC_VERSION_UNSUPPORTED);
});
