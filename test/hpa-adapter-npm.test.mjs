// HPA npm 适配器 —— 包目录 → HPA 描述符（含 inline 与 worker 两条装载路径）
// 运行方式：node test/hpa-adapter-npm.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { createNpmAdapter, NPM_ADAPTER_ID } from '../src/hpa/adapters/npm.mjs';
import { createAdapterPipeline, createDefaultAdapters } from '../src/hpa/adapters/index.mjs';
import { validateDescriptor, ERROR_CODES } from '../src/hpa/contract.mjs';
import { Host } from '../src/hpa/host.mjs';
import { Loader } from '../src/hpa/loader.mjs';
import { WorkerSandbox } from '../src/hpa/sandbox/worker.mjs';

const adapter = createNpmAdapter();
const FIXTURE_DIR = path.dirname(fileURLToPath(new URL('./fixtures/npm-plugin/package.json', import.meta.url)));

/* ── matches ── */

test('认领包目录 / packageJson / kind=npm', () => {
  assert.strictEqual(adapter.matches({ dir: FIXTURE_DIR }), true);
  assert.strictEqual(adapter.matches({ packageJson: { name: 'x' } }), true);
  assert.strictEqual(adapter.matches({ kind: 'npm' }), true);
});

test('不抢 cordis / legacy 的活', () => {
  assert.strictEqual(adapter.matches({ apply() {} }), false);
  assert.strictEqual(adapter.matches({ activate() {} }), false);
  assert.strictEqual(adapter.matches(null), false);
});

/* ── toSpc ── */

test('从真实包目录读出描述符', () => {
  const spc = adapter.toSpc({ dir: FIXTURE_DIR });
  const r = validateDescriptor(spc);
  assert.strictEqual(r.ok, true, JSON.stringify(r.errors));

  assert.strictEqual(spc.id, 'hpa-test-word-counter');   // @hpa-test/word-counter
  assert.strictEqual(spc.version, '1.2.3');
  assert.deepStrictEqual(spc.capabilities, ['tool']);
  assert.strictEqual(spc.isolation, 'worker');           // 第三方默认隔离
  assert.strictEqual(spc.meta.hasManifest, true);
  assert.strictEqual(spc.meta.manifestFrom, 'hpa');
  assert.strictEqual(spc.meta.package, '@hpa-test/word-counter');
  assert.ok(spc.meta.entry && path.isAbsolute(spc.meta.entry));
});

test('没有 hpa 声明时靠 package.json 兜底，并标记 hasManifest=false', () => {
  const spc = adapter.toSpc({
    packageJson: { name: 'plain-plugin', version: '0.0.1', main: 'index.mjs' },
    dir: '/tmp/whatever',
  });
  assert.strictEqual(spc.id, 'plain-plugin');
  assert.strictEqual(spc.version, '0.0.1');
  assert.strictEqual(spc.meta.hasManifest, false);
  assert.strictEqual(spc.meta.manifestFrom, null);
  assert.deepStrictEqual(spc.capabilities, []);
});

test('既没 package.json 也没 entry → 抛错（不猜）', () => {
  assert.throws(() => adapter.toSpc({}), /无法确定/);
});

test('包名非法字符被归一', () => {
  const spc = adapter.toSpc({ packageJson: { name: '@Scope/Weird Name!', version: '1.0.0' }, dir: '/tmp/x' });
  assert.match(spc.id, /^[a-z0-9][a-z0-9_-]{0,63}$/);
});

/* ── verify ── */

test('无声明包 → ADAPTER_PARTIAL（全靠推断）', () => {
  const spc = adapter.toSpc({ packageJson: { name: 'plain', version: '1.0.0' }, dir: '/tmp/plain' });
  const v = adapter.verify(spc);
  assert.strictEqual(v.ok, true);
  assert.ok(v.warnings.some((w) => w.code === ERROR_CODES.ADAPTER_PARTIAL));
});

test('第三方声明 inline → 警告崩溃会带走宿主', () => {
  const spc = adapter.toSpc({
    packageJson: { name: 'risky', version: '1.0.0', hpa: { capabilities: ['tool'], isolation: 'inline' } },
    dir: '/tmp/risky',
  });
  const v = adapter.verify(spc);
  assert.ok(v.warnings.some((w) => /带走宿主/.test(w.message)));
});

test('入口文件不存在 → 明确告警', () => {
  const spc = adapter.toSpc({
    packageJson: { name: 'ghost', version: '1.0.0', hpa: { capabilities: ['tool'] } },
    dir: path.join(FIXTURE_DIR, 'not-exist'),
  });
  const v = adapter.verify(spc);
  assert.ok(v.warnings.some((w) => /入口文件不存在/.test(w.message)));
});

test('正常包不产生"入口缺失"告警', () => {
  const v = adapter.verify(adapter.toSpc({ dir: FIXTURE_DIR }));
  assert.ok(!v.warnings.some((w) => /入口文件不存在/.test(w.message)));
});

/* ── 管道顺序 ── */

test('默认管道：cordis → entrypoint → legacy → npm', () => {
  const pipe = createAdapterPipeline(createDefaultAdapters());
  assert.deepStrictEqual(pipe.list(), ['adapter-cordis', 'adapter-entrypoint', 'adapter-legacy', 'adapter-npm']);
  assert.strictEqual(pipe.resolve({ dir: FIXTURE_DIR }).id, NPM_ADAPTER_ID);
});

test('适配器自身也是一张合法描述符', () => {
  const r = validateDescriptor(createNpmAdapter());
  assert.strictEqual(r.ok, true, JSON.stringify(r.errors));
  assert.deepStrictEqual(createNpmAdapter().capabilities, ['adapter']);
});

/* ── 端到端 ①：没沙箱工厂 → inline 兜底仍能跑 ── */

test('端到端 inline：npm 包装进 HPA，工具可调，且警告隔离降级', async (t) => {
  const host = new Host({ logger: () => {} });
  t.after(() => host.deactivate('hpa-test-word-counter'));
  const loader = new Loader({ host });

  const r = await loader.load({ dir: FIXTURE_DIR });
  assert.strictEqual(r.ok, true, JSON.stringify(r));
  assert.strictEqual(r.adapterId, NPM_ADAPTER_ID);
  assert.strictEqual(r.state, 'active');
  assert.ok(r.warnings.some((w) => w.code === 'ISOLATION_FALLBACK'), '应当提示按 inline 执行');

  const out = await host.invokeTool('npm_word_count', { text: '你好 world' });
  assert.strictEqual(out.ok, true);
  assert.deepStrictEqual(out.value, { chinese: 2, english: 1 });
});

/* ── 端到端 ②：有沙箱工厂 → 真隔离 ── */

test('端到端 worker：npm 包在 worker 沙箱里跑，宿主只拿 RPC', async (t) => {
  const host = new Host({
    logger: () => {},
    sandboxFactory: (isolation, opts) => new WorkerSandbox(opts),
  });
  t.after(() => host.deactivate('hpa-test-word-counter'));
  const loader = new Loader({ host });

  const r = await loader.load({ dir: FIXTURE_DIR });
  assert.strictEqual(r.ok, true, JSON.stringify(r));
  assert.strictEqual(r.state, 'active');
  assert.strictEqual(r.isolation, 'worker');
  assert.ok(!r.warnings.some((w) => w.code === 'ISOLATION_FALLBACK'), '真隔离了就不该有降级警告');

  const out = await host.invokeTool('npm_word_count', { text: 'abc 中文' });
  assert.strictEqual(out.ok, true);
  assert.deepStrictEqual(out.value, { chinese: 2, english: 1 });

  await host.deactivate('hpa-test-word-counter');
  assert.ok(!host.snapshot().tools.includes('npm_word_count'));
});
