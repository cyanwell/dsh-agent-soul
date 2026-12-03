// Powertools 价格表：默认空表（不编造）、校验、部分更新、持久化与花费计算。
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import {
  createPricingStore, applyPricingPatch, defaultPricing, resolveRates, costOfTokens, costOfRecord, normalizeStored,
} from '../src/powertools/pricing.mjs';

const ROW = {
  group: 'DeepSeek', model: 'deepseek-chat', thinkingTags: ['Low', 'High', 'High'],
  standard: { input: 0.27, cacheRead: 0.07, cacheWrite: null, output: 1.1 },
  discount: { input: 0.135, cacheRead: null, cacheWrite: null, output: 0.55 },
  discountUntil: '2026-12-31', url: 'https://example.com/pricing', note: '示例行',
};

function tmp() { return fs.mkdtempSync(path.join(os.tmpdir(), 'as-pt-price-')); }

test('默认：空表 + 提示，不读也不写文件之外的东西；GET 不创建文件', () => {
  const dir = tmp();
  try {
    const p = createPricingStore({ dataDir: dir });
    const v = p.view();
    assert.equal(v.currency, 'USD');
    assert.equal(v.mode, 'standard');
    assert.deepEqual(v.models, []);
    assert.equal(v.source, 'default');
    assert.ok(v.notes.some((n) => /默认留空/.test(n)), '空表时给出填写提示');
    assert.ok(!fs.existsSync(path.join(dir, 'powertools', 'pricing.json')), '读不该写盘');
    assert.deepEqual(defaultPricing().models, []);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('保存整张表与部分更新都会持久化，换一个实例读回一致', () => {
  const dir = tmp();
  try {
    const p = createPricingStore({ dataDir: dir });
    const r1 = p.update({ models: [ROW] });
    assert.equal(r1.ok, true);
    assert.deepEqual(r1.table.models[0].thinkingTags, ['Low', 'High'], '重复标签去重');
    assert.equal(r1.table.models[0].discount.cacheRead, null);
    const r2 = p.update({ mode: 'discount' });
    assert.equal(r2.ok, true);
    assert.equal(r2.table.mode, 'discount');
    assert.equal(r2.table.models.length, 1, '部分更新不动 models');
    const file = path.join(dir, 'powertools', 'pricing.json');
    assert.ok(fs.existsSync(file));
    const again = createPricingStore({ dataDir: dir }).view();
    assert.equal(again.mode, 'discount');
    assert.equal(again.source, 'file');
    assert.equal(again.models[0].model, 'deepseek-chat');
    assert.ok(Number.isFinite(again.updatedAt));
    assert.ok(!again.notes.some((n) => /默认留空/.test(n)), '有行之后不再提示空表');
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('校验：负数 / 超界 / 重复模型 / 未知字段 / 非法口径与币种 / 非 http 网址 / 坏日期都拒绝，并指出字段', () => {
  const cases = [
    [{ models: [{ ...ROW, standard: { input: -1, output: 1 } }] }, 'models[0].standard.input'],
    [{ models: [{ ...ROW, standard: { input: 1, output: 20000 } }] }, 'models[0].standard.output'],
    [{ models: [{ ...ROW, standard: { input: 'abc', output: 1 } }] }, 'models[0].standard.input'],
    [{ models: [ROW, { ...ROW, model: 'DeepSeek-Chat' }] }, 'models[1].model'],
    [{ models: [{ ...ROW, model: '   ' }] }, 'models[0].model'],
    [{ models: 'nope' }, 'models'],
    [{ mode: 'cheap' }, 'mode'],
    [{ currency: 'EUR' }, 'currency'],
    [{ notes: 'x' }, 'notes'],
    [{ models: [{ ...ROW, url: 'javascript:alert(1)' }] }, 'models[0].url'],
    [{ models: [{ ...ROW, discountUntil: '12/31' }] }, 'models[0].discountUntil'],
    [{ models: [{ ...ROW, thinkingTags: 'High' }] }, 'models[0].thinkingTags'],
    [{ evil: 1 }, 'evil'],
  ];
  for (const [body, field] of cases) {
    const r = applyPricingPatch(defaultPricing(), body);
    assert.equal(r.ok, false, JSON.stringify(body));
    assert.equal(r.field, field, JSON.stringify(body) + ' → ' + r.error);
    assert.ok(r.error && r.error.length < 200);
  }
  assert.equal(applyPricingPatch(defaultPricing(), {}).ok, false, '空体拒绝');
  assert.equal(applyPricingPatch(defaultPricing(), []).ok, false, '数组拒绝');
  const ok = applyPricingPatch(defaultPricing(), { models: [{ model: 'm', standard: { input: '1.5', output: 3 } }] });
  assert.equal(ok.ok, true);
  assert.equal(ok.table.models[0].standard.input, 1.5, '数字字符串转数字');
  assert.equal(ok.table.models[0].discount, null, '全空的优惠价收成 null');
});

test('整表回写：把 GET 的响应原样 POST 回来（带 source / updatedAt / seenModels）也能存；系统提示不被存成备注', () => {
  const dir = tmp();
  try {
    const p = createPricingStore({ dataDir: dir });
    // ① 空表时 GET 的 notes 里有「默认留空」提示；客户端整表回写时会把它原样带回来
    const empty = { ...p.view(), seenModels: [{ model: 'm', requests: 3, thinking: [], priced: false }] };
    assert.ok(empty.notes.some((n) => /默认留空/.test(n)));
    const r1 = p.update({ ...empty, models: [ROW] });
    assert.equal(r1.ok, true, r1.error);
    assert.ok(!r1.table.notes.some((n) => /默认留空/.test(n)), '系统提示不该被当成用户备注存下来');
    // ② 再 GET 一次（带 updatedAt / source=file），改一个价格整表回写
    const got = { ...p.view(), seenModels: [] };
    assert.equal(got.source, 'file');
    assert.ok(Number.isFinite(got.updatedAt));
    got.models[0].standard.input = 0.3;
    got.notes = ['自己写的备注'];
    const r2 = p.update(got);
    assert.equal(r2.ok, true, r2.error);
    assert.equal(r2.table.models[0].standard.input, 0.3);
    assert.deepEqual(r2.table.notes, ['自己写的备注']);
    const disk = JSON.parse(fs.readFileSync(path.join(dir, 'powertools', 'pricing.json'), 'utf8'));
    assert.ok(!('seenModels' in disk) && !('source' in disk), '只读字段不落盘');
    // ③ 真正不认识的字段仍然拒绝；只带只读字段 = 空体
    assert.equal(applyPricingPatch(defaultPricing(), { ...got, evil: 1 }).field, 'evil');
    assert.equal(applyPricingPatch(defaultPricing(), { source: 'file', updatedAt: 1 }).ok, false);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('花费：缓存读取单独计价，缓存写入留空按输入价；优惠口径逐字段回退', () => {
  const table = { ...defaultPricing(), models: [normalizeStored({ models: [ROW] }).models[0]] };
  const std = resolveRates(table, 'DEEPSEEK-CHAT');
  assert.deepEqual(std, { input: 0.27, output: 1.1, cacheRead: 0.07, cacheWrite: 0.27, discounted: false });
  // input 含缓存：未命中 = 2000 − 1500 − 0 = 500
  const usd = costOfTokens(std, { input: 2000, output: 100, cacheRead: 1500, cacheWrite: 0 });
  assert.equal(usd, Math.round(((500 * 0.27 + 1500 * 0.07 + 100 * 1.1) / 1e6) * 1e6) / 1e6);
  const disc = resolveRates({ ...table, mode: 'discount' }, 'deepseek-chat');
  assert.equal(disc.input, 0.135);
  assert.equal(disc.output, 0.55);
  assert.equal(disc.cacheRead, 0.07, '优惠价缺 cacheRead → 回退标准价');
  assert.equal(disc.discounted, true);
  assert.equal(resolveRates(table, 'unknown-model'), null);
  assert.equal(resolveRates({ ...table, models: [{ model: 'half', standard: { input: 1, output: null } }] }, 'half'), null, '缺输出价 = 未定价');

  const rec = { model: 'deepseek-chat', inputTokens: 2000, outputTokens: 100, cacheReadTokens: 1500, cacheWriteTokens: 0 };
  assert.equal(costOfRecord(rec, table), usd);
  assert.equal(costOfRecord({ ...rec, model: 'nope' }, table), null, '没定价 → null，不是 0');
  assert.equal(costOfRecord({ ...rec, inputTokens: null, outputTokens: null }, table), null, '没用量 → null');
});

test('磁盘上的表被手改坏：坏行丢弃，其余照常', () => {
  const dir = tmp();
  try {
    const file = path.join(dir, 'powertools', 'pricing.json');
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, JSON.stringify({ mode: 'discount', models: [ROW, { model: '' }, { ...ROW, model: 'b', standard: { input: -3 } }] }));
    const v = createPricingStore({ dataDir: dir }).view();
    assert.equal(v.mode, 'discount');
    assert.deepEqual(v.models.map((m) => m.model), ['deepseek-chat']);
    fs.writeFileSync(file, '{not json');
    const v2 = createPricingStore({ dataDir: dir }).view();
    assert.deepEqual(v2.models, []);
    assert.equal(v2.source, 'default');
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});
