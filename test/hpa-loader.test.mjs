// HPA Loader —— 发现 → 适配 → 校验 → 注册（含 adapter 端到端）
// 运行方式：node test/hpa-loader.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';

import { Host } from '../src/hpa/host.mjs';
import { Loader } from '../src/hpa/loader.mjs';
import { createAdapterPipeline, createDefaultAdapters } from '../src/hpa/adapters/index.mjs';
import { ERROR_CODES } from '../src/hpa/contract.mjs';

const newLoader = () => {
  const host = new Host({ logger: () => {} });
  return { host, loader: new Loader({ host }) };
};

/** 一个最小的 cordis 风格上游插件 */
const cordisSource = (file = 'demo-plugin.mjs') => ({
  file,
  module: {
    name: '演示上游插件',
    meta: { version: '1.2.3', description: '测试用 cordis 插件' },
    inject: ['tools'],
    apply(ctx) {
      ctx.tools.register({ name: 'cordis_echo', handler: (a) => ({ echo: a.text }) });
      ctx.effect(() => { /* 这里本该清理点什么 */ });
    },
  },
});

/* ── 管道 ── */

test('默认管道：cordis 优先，legacy 兜底', () => {
  const p = createAdapterPipeline(createDefaultAdapters());
  assert.deepStrictEqual(p.list(), ['adapter-cordis', 'adapter-entrypoint', 'adapter-legacy', 'adapter-npm']);
});

test('管道拒绝没有 adapter.matches 的东西', () => {
  const p = createAdapterPipeline();
  const r = p.add({ id: 'bad-adapter' });
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, ERROR_CODES.ADAPTER_NO_MATCH);
});

test('管道拒绝重复 id 的适配器', () => {
  const p = createAdapterPipeline(createDefaultAdapters());
  const r = p.add(createDefaultAdapters()[0]);
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, ERROR_CODES.SERVICE_DUPLICATE);
});

test('没人认领的来源 → ADAPTER_NO_MATCH', () => {
  const { loader } = newLoader();
  const r = loader.pipeline.apply({ nothing: true });
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, ERROR_CODES.ADAPTER_NO_MATCH);
});

/* ── 加载 ── */

test('load 一个 cordis 插件：适配 → 校验 → 注册 → 激活', async () => {
  const { host, loader } = newLoader();
  const r = await loader.load(cordisSource());

  assert.strictEqual(r.ok, true, JSON.stringify(r));
  assert.strictEqual(r.adapterId, 'adapter-cordis');
  assert.strictEqual(r.id, 'demo-plugin');
  assert.strictEqual(r.state, 'active');

  const rec = host.registry.get('demo-plugin');
  assert.strictEqual(rec.name, '演示上游插件');
  assert.strictEqual(rec.version, '1.2.3');
  assert.deepStrictEqual(rec.registered.tools, ['cordis_echo']);
});

test('适配后的插件真的能调工具（bridge 把 ctx.tools.register 接到了宿主上）', async () => {
  const { host, loader } = newLoader();
  await loader.load(cordisSource());
  const out = await host.invokeTool('cordis_echo', { text: 'hi' });
  assert.strictEqual(out.ok, true);
  assert.deepStrictEqual(out.value, { echo: 'hi' });
});

test('activate:false → 只注册不激活', async () => {
  const { host, loader } = newLoader();
  const r = await loader.load(cordisSource(), { activate: false });
  assert.strictEqual(r.ok, true);
  assert.strictEqual(r.state, 'registered');
  assert.strictEqual(host.registry.get('demo-plugin').state, 'registered');
});

test('上游 id 非法时由适配器归一成合法 id（不把非法 id 带进契约层）', async () => {
  const { loader } = newLoader();
  const r = await loader.load({
    file: 'x.mjs',
    id: 'ILLEGAL ID!',
    module: { apply() {} },
  });
  assert.strictEqual(r.ok, true);
  assert.strictEqual(r.id, 'illegal-id');
});

test('没有 apply 的来源 → ADAPTER_NO_MATCH', async () => {
  const { loader } = newLoader();
  const r = await loader.load({ file: 'y.mjs' });
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, ERROR_CODES.ADAPTER_NO_MATCH);
});

test('replace 不了 id 的重复加载 → PLUGIN_ID_DUPLICATE', async () => {
  const { loader } = newLoader();
  await loader.load(cordisSource());
  const again = await loader.load(cordisSource());
  assert.strictEqual(again.ok, false);
  assert.strictEqual(again.code, ERROR_CODES.PLUGIN_ID_DUPLICATE);
});

/* ── 批量 ── */

test('loadAll：一个失败不拦其余', async () => {
  const { host, loader } = newLoader();
  const r = await loader.loadAll([
    cordisSource('good-one.mjs'),
    { file: 'no-apply.mjs' },
    cordisSource('good-two.mjs'),
  ]);
  assert.strictEqual(r.loaded.length, 2);
  assert.strictEqual(r.failed.length, 1);
  assert.strictEqual(r.ok, false);
  assert.strictEqual(host.registry.all().length, 2);
});

/* ── 适配提示透传到加载结果 ── */

test('第 4 层界面提示会随加载结果返回', async () => {
  const { loader } = newLoader();
  const src = cordisSource('ui-plugin.mjs');
  src.cordisPatchYml = 'dom:\n  mount: "#app"\n';
  const r = await loader.load(src);
  assert.strictEqual(r.ok, true);
  assert.ok(r.warnings.some((w) => w.code === ERROR_CODES.UI_LAYER4_UNSUPPORTED));
});

test('resolve 能说出这个来源归哪个适配器', () => {
  const { loader } = newLoader();
  assert.strictEqual(loader.resolve(cordisSource()).id, 'adapter-cordis');
  assert.strictEqual(loader.resolve({ nope: 1 }), null);
});
