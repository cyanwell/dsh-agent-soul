// HPA cordis 适配器 —— matches / toSpc / verify / analyzeUiLayers
// 运行方式：node test/hpa-adapter-cordis.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';

import { createCordisAdapter, analyzeUiLayers, CORDIS_ADAPTER_ID } from '../src/hpa/adapters/cordis.mjs';
import { validateDescriptor } from '../src/hpa/contract.mjs';

const adapter = createCordisAdapter();

/* ── matches：只判断，不改状态 ── */

test('认领带 apply() 的模块', () => {
  assert.strictEqual(adapter.matches({ apply() {} }), true);
});

test('认领被包在 module / default 里的模块', () => {
  assert.strictEqual(adapter.matches({ module: { apply() {} } }), true);
  assert.strictEqual(adapter.matches({ default: { apply() {} } }), true);
});

test('不认领没有 apply 的东西', () => {
  assert.strictEqual(adapter.matches({}), false);
  assert.strictEqual(adapter.matches(null), false);
  assert.strictEqual(adapter.matches({ apply: 1 }), false);
});

/* ── toSpc：只转换 ── */

test('toSpc 产出合法 HPA 描述符并过契约校验', () => {
  const spc = adapter.toSpc({
    file: 'demo-plugin.mjs',
    module: { apply() {}, inject: ['tools'], meta: { version: '2.1.0', name: '演示插件' } },
  });
  const r = validateDescriptor(spc);
  assert.strictEqual(r.ok, true, JSON.stringify(r.errors));
  assert.strictEqual(spc.id, 'demo-plugin');
  assert.strictEqual(spc.name, '演示插件');
  assert.strictEqual(spc.version, '2.1.0');
});

test('inject 映射成能力，对不上的降为 optional', () => {
  const spc = adapter.toSpc({
    file: 'mix.mjs',
    module: { apply() {}, inject: ['tools', 'routes', 'weirdService'] },
  });
  assert.deepStrictEqual(spc.capabilities.sort(), ['route', 'tool']);
  assert.deepStrictEqual(spc.optional, ['service:weirdService']);
  assert.deepStrictEqual(spc.meta.unmappedInject, ['weirdService']);
});

test('Config schema 原样带过去当 config', () => {
  const Config = { type: 'object', properties: { token: { type: 'string' } } };
  const spc = adapter.toSpc({ file: 'c.mjs', module: { apply() {}, Config } });
  assert.deepStrictEqual(spc.config, Config);
});

test('非法文件名也能得到合法 id', () => {
  const spc = adapter.toSpc({ file: 'C:\\weird path\\插件 名!.ts', module: { apply() {} } });
  assert.match(spc.id, /^[a-z0-9][a-z0-9_-]{0,63}$/);
});

test('上游代码默认按 worker 隔离', () => {
  const spc = adapter.toSpc({ file: 'w.mjs', module: { apply() {} } });
  assert.strictEqual(spc.isolation, 'worker');
});

/* ── analyzeUiLayers：分层识别（首版规则） ── */

test('空 yml → 没有层', () => {
  assert.deepStrictEqual(analyzeUiLayers(''), []);
  assert.deepStrictEqual(analyzeUiLayers(null), []);
});

test('命令类 → 第 1 层', () => {
  assert.deepStrictEqual(analyzeUiLayers('command:\n  toggle: {}\n'), [1]);
});

test('dom 类 → 第 4 层', () => {
  assert.deepStrictEqual(analyzeUiLayers('dom:\n  mount: "#app"\n'), [4]);
});

test('混合 → 多层升序', () => {
  assert.deepStrictEqual(analyzeUiLayers('command:\n  x: {}\ndom:\n  y: {}\n'), [1, 4]);
});

test('有内容但规则认不出 → 保守按第 4 层', () => {
  assert.deepStrictEqual(analyzeUiLayers('somethingUnknown:\n  a: 1\n'), [4]);
});

/* ── verify：只校验，永远不抛 ── */

test('第 4 层界面 → UI_LAYER4_UNSUPPORTED', () => {
  const spc = { meta: { patchYmlText: 'dom:\n  x: {}\n' } };
  const v = adapter.verify(spc);
  assert.strictEqual(v.ok, true);
  assert.ok(v.warnings.some((w) => w.code === 'UI_LAYER4_UNSUPPORTED'));
});

test('第 1 层界面 → 转成 info 提示', () => {
  const spc = { meta: { patchYmlText: 'commands:\n  toggle: {}\n' } };
  const v = adapter.verify(spc);
  const w = v.warnings.find((x) => x.code === 'UI_LAYER1_CONVERTED');
  assert.ok(w);
  assert.strictEqual(w.level, 'info');
});

test('没有前端 → 不产生 UI 警告', () => {
  const v = adapter.verify({ meta: {} });
  assert.deepStrictEqual(v.warnings, []);
});

test('inject 未映射时给一条信息级警告', () => {
  const v = adapter.verify({ meta: { unmappedInject: ['foo'] } });
  assert.ok(v.warnings.some((w) => w.code === 'ADAPTER_INJECT_UNMAPPED'));
});

/* ── 适配器自身也是一张合法插件描述符（§6.2） ── */

test('适配器本身过契约校验', () => {
  const r = validateDescriptor(adapter);
  assert.strictEqual(r.ok, true, JSON.stringify(r.errors));
  assert.strictEqual(adapter.id, CORDIS_ADAPTER_ID);
  assert.deepStrictEqual(adapter.capabilities, ['adapter']);
});
