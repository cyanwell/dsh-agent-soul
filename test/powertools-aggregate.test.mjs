// Powertools 聚合（371 格热力图 / 32 桶健康轨 / 环比 / 分布）与请求事件查询（筛选 / 分页 / cacheDrop）。
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { createRequestStore, localDateKey, isCacheDrop, CACHE_DROP, monthFileName as monthFileFor } from '../src/powertools/store.mjs';
import { normalizeRecord } from '../src/powertools/telemetry.mjs';
import { computeOverview, queryEvents, formatCompact, formatUsd, HEATMAP_CELLS, HEALTH_BUCKETS, bucketState, HEALTH_ERROR_SHARE } from '../src/powertools/aggregate.mjs';
import { defaultPricing } from '../src/powertools/pricing.mjs';

const H = 3600 * 1000;
const D = 24 * H;
// 固定在一个本地日期的中午，避免跨日边界让断言随运行时间漂移
const NOW = new Date(2026, 11, 3, 12, 0, 0).getTime();

function rec(over) {
  return normalizeRecord({
    ts: NOW - H, status: 'ok', source: 'harness', sessionId: 's1', provider: 'deepseek-official', model: 'deepseek-chat',
    inputTokens: 1000, outputTokens: 100, cacheReadTokens: 800, cacheWriteTokens: 0, durationMs: 2000, latencyMs: 500,
    ...over,
  });
}

function storeWith(records) {
  const s = createRequestStore({ now: () => NOW });
  for (const r of records) s.add(r);
  return s;
}

const PRICED = {
  ...defaultPricing(),
  models: [{
    group: 'DeepSeek', model: 'deepseek-chat', thinkingTags: [], note: '', url: '', discountUntil: '',
    standard: { input: 1, cacheRead: 0.1, cacheWrite: null, output: 2 }, discount: null,
  }],
};

test('overview：371 格热力图，最后一格是今天，level 0–4；24h/7d/30d 的 series 段数', () => {
  const store = storeWith([
    rec({ ts: NOW - H }),
    rec({ ts: NOW - 2 * H }),
    rec({ ts: NOW - 3 * D }),
    rec({ ts: NOW - 300 * D, model: 'old-model' }),
  ]);
  const ov = computeOverview({ store, pricing: defaultPricing(), range: '7d', now: NOW });
  assert.equal(ov.heatmap.cells.length, HEATMAP_CELLS);
  assert.equal(ov.heatmap.cells.at(-1).date, localDateKey(NOW));
  assert.equal(ov.heatmap.cells[0].date, localDateKey(new Date(2026, 11, 3 - 370, 12).getTime()));
  const today = ov.heatmap.cells.at(-1);
  assert.equal(today.requests, 2);
  assert.equal(today.level, 4);
  assert.equal(ov.heatmap.max, 2);
  const old = ov.heatmap.cells.find((c) => c.date === localDateKey(NOW - 300 * D));
  assert.equal(old.requests, 1);
  assert.equal(old.level, 2, 'ceil(1/2×4)=2');
  assert.ok(ov.heatmap.cells.every((c) => c.level >= 0 && c.level <= 4));
  assert.ok(ov.heatmap.cells.filter((c) => c.requests === 0).every((c) => c.level === 0));
  assert.deepEqual(ov.heatmap.axis.map((a) => a.index), [0, 92, 185, 278, 370]);
  for (const [range, n] of [['24h', 24], ['7d', 28], ['30d', 30]]) {
    const o = computeOverview({ store, pricing: defaultPricing(), range, now: NOW });
    assert.equal(o.range, range);
    for (const k of o.kpis.filter((x) => x.key !== 'cost')) assert.equal(k.series.length, n, range + ' ' + k.key);
  }
});

test('overview：KPI 环比、健康轨 32 桶与 state、分布占比', () => {
  const cur = [
    rec({ ts: NOW - 1 * H }),
    rec({ ts: NOW - 2 * H, status: 'error', inputTokens: null, outputTokens: null, cacheReadTokens: null }),
    rec({ ts: NOW - 2 * H + 60000 }),
    rec({ ts: NOW - 30 * H, model: 'other-model', provider: 'mockp' }),
    rec({ ts: NOW - 50 * H, status: 'aborted', inputTokens: null, outputTokens: null, cacheReadTokens: null }),
    rec({ ts: NOW - 5 * D }),
  ];
  const prev = [rec({ ts: NOW - 8 * D }), rec({ ts: NOW - 9 * D }), rec({ ts: NOW - 10 * D }), rec({ ts: NOW - 13 * D })];
  const store = storeWith([...prev, ...cur, rec({ ts: NOW - 20 * D })]);
  const ov = computeOverview({ store, pricing: defaultPricing(), range: '7d', now: NOW });
  const k = Object.fromEntries(ov.kpis.map((x) => [x.key, x]));
  assert.equal(k.requests.value, 6);
  assert.equal(k.requests.deltaPct, 50, '6 vs 4 → +50%');
  assert.equal(k.requests.ok, 4);
  assert.equal(k.requests.error, 1);
  assert.equal(k.requests.aborted, 1);
  assert.equal(k.tokens.value, 4 * 1100);
  assert.equal(k.tokens.deltaPct, 0, '4400 vs 4400');
  assert.equal(k.tokens.display, '4.4K');
  assert.equal(ov.cacheHitRatio, 0.8);
  // 没有价格 → 花费未定价（null），series 为空，unpriced 计数
  assert.equal(k.cost.value, null);
  assert.equal(k.cost.display, '未定价');
  assert.deepEqual(k.cost.series, []);
  assert.equal(k.cost.unpriced, 4);

  assert.equal(ov.health.length, 2);
  for (const h of ov.health) assert.equal(h.buckets.length, HEALTH_BUCKETS);
  const ds = ov.health.find((h) => h.model === 'deepseek-chat');
  assert.equal(ds.provider, 'deepseek-official');
  assert.equal(ds.okRatio, 0.75, '3 ok / (3 ok + 1 error)');
  const states = ds.buckets.map((b) => b.state);
  assert.ok(states.includes('mixed'), '同一桶里有成功也有错误 → mixed');
  assert.ok(states.includes('empty'));
  const sumBuckets = ds.buckets.reduce((n, b) => n + b.ok + b.error + b.aborted, 0);
  assert.equal(sumBuckets, 5);
  assert.equal(ds.buckets[0].start, NOW - 7 * D);
  assert.equal(ds.buckets[31].end, NOW);

  assert.equal(ov.distribution.length, 2);
  const share = ov.distribution.reduce((n, d) => n + d.share, 0);
  assert.ok(Math.abs(share - 1) < 1e-3);
  assert.equal(ov.distribution[0].model, 'deepseek-chat');
  assert.equal(ov.distribution[0].requests, 5);
  assert.equal(ov.empty, false);
});

test('健康轨分档：按桶内错误占比给 ok / mixed / error / empty（中止不算成败，preflight 不计入）', () => {
  // 纯判定
  const cases = [
    [{ ok: 0, error: 0, aborted: 0 }, 'empty'],
    [{ ok: 0, error: 0, aborted: 3 }, 'empty'],
    [{ ok: 5, error: 0, aborted: 0 }, 'ok'],
    [{ ok: 5, error: 0, aborted: 2 }, 'ok'],
    [{ ok: 9, error: 1, aborted: 0 }, 'mixed'],
    [{ ok: 3, error: 2, aborted: 9 }, 'mixed', '中止不进分母：2 / 5 < 0.5'],
    [{ ok: 1, error: 1, aborted: 0 }, 'error', '恰好 0.5 记 error'],
    [{ ok: 2, error: 3, aborted: 0 }, 'error'],
    [{ ok: 0, error: 4, aborted: 0 }, 'error'],
  ];
  for (const [b, want, why] of cases) assert.equal(bucketState(b), want, why || JSON.stringify(b));
  assert.equal(HEALTH_ERROR_SHARE, 0.5);

  // 经 overview 的整条链路：24h 区间一个桶 45 分钟，四个桶各放一种情况
  const W = (24 * H) / HEALTH_BUCKETS;
  const at = (bucket, k) => NOW - 24 * H + bucket * W + 60000 + k * 1000;
  const err = { status: 'error', httpStatus: 500, error: 'HTTP 500', inputTokens: null, outputTokens: null, cacheReadTokens: null };
  const pre = { status: 'error', httpStatus: null, error: 'LLM 未配置：缺 baseUrl 或 apiKey（provider=x）', preflight: true, inputTokens: null, outputTokens: null, cacheReadTokens: null };
  const store = storeWith([
    // 桶 2：30 成功 + 1 错误 → mixed（以前会画成红格）
    ...Array.from({ length: 30 }, (_, k) => rec({ ts: at(2, k) })), rec({ ts: at(2, 40), ...err }),
    // 桶 5：1 成功 + 1 错误 → error
    rec({ ts: at(5, 0) }), rec({ ts: at(5, 1), ...err }),
    // 桶 8：1 成功 + 3 次发出前失败 → 仍是 ok
    rec({ ts: at(8, 0) }), rec({ ts: at(8, 1), ...pre }), rec({ ts: at(8, 2), ...pre }), rec({ ts: at(8, 3), ...pre }),
    // 桶 11：只有中止 → empty，aborted 计数照给
    rec({ ts: at(11, 0), status: 'aborted', inputTokens: null, outputTokens: null, cacheReadTokens: null }),
  ]);
  const ov = computeOverview({ store, pricing: defaultPricing(), range: '24h', now: NOW });
  const b = ov.health[0].buckets;
  assert.equal(b[2].state, 'mixed');
  assert.deepEqual([b[2].ok, b[2].error], [30, 1]);
  assert.equal(b[5].state, 'error');
  assert.equal(b[8].state, 'ok');
  assert.equal(b[8].error, 0, 'preflight 不进健康轨');
  assert.equal(b[11].state, 'empty');
  assert.equal(b[11].aborted, 1);
  assert.ok(b.every((x) => ['ok', 'mixed', 'error', 'empty'].includes(x.state)));
});

test('overview：有定价时按当前价格表现算花费，环比与单次均价', () => {
  const store = storeWith([rec({ ts: NOW - H }), rec({ ts: NOW - 2 * H }), rec({ ts: NOW - 8 * D })]);
  const ov = computeOverview({ store, pricing: PRICED, range: '7d', now: NOW });
  const cost = ov.kpis.find((x) => x.key === 'cost');
  // 每条：未命中 200×1 + 命中 800×0.1 + 输出 100×2 = 480 → $0.00048
  assert.equal(cost.value, 0.00096);
  assert.equal(cost.priced, 2);
  assert.equal(cost.unpriced, 0);
  assert.equal(cost.deltaPct, 100);
  assert.equal(cost.avgUsd, 0.00048);
  assert.equal(cost.series.length, 28);
  assert.equal(ov.distribution[0].costUsd, 0.00096);
  assert.equal(ov.distribution[0].costShare, 1);
  const today = ov.heatmap.cells.at(-1);
  assert.equal(today.costUsd, 0.00096);
});

test('overview：热力图每格的 costUsd —— 有定价给数，没定价或当天没请求为 null', () => {
  const store = storeWith([rec({ ts: NOW - H }), rec({ ts: NOW - 2 * D, model: 'unpriced-model' })]);
  const priced = computeOverview({ store, pricing: PRICED, range: '7d', now: NOW });
  const day = (ov, ts) => ov.heatmap.cells.find((c) => c.date === localDateKey(ts));
  assert.equal(day(priced, NOW).costUsd, 0.00048);
  assert.equal(day(priced, NOW - 2 * D).costUsd, null, '只有未定价模型的那天 → null，不是 0');
  assert.equal(day(priced, NOW - 5 * D).costUsd, null, '没请求的那天 → null');
  assert.equal(priced.heatmap.maxCostUsd, 0.00048);
  const unpriced = computeOverview({ store, pricing: defaultPricing(), range: '7d', now: NOW });
  assert.ok(unpriced.heatmap.cells.every((c) => c.costUsd === null), '空价格表 → 全部 null（原生端据此禁用「费用」页）');
  assert.ok(unpriced.heatmap.cells.every((c) => 'costUsd' in c));
});

test('preflight（没配 key 等发出前失败）：不算请求、不进成功率 / 健康轨 / 分布，单独计数，事件里照样能查到', () => {
  const pre = (over) => rec({ status: 'error', httpStatus: null, error: 'LLM 未配置：缺 baseUrl 或 apiKey（provider=x）', preflight: true,
    inputTokens: null, outputTokens: null, cacheReadTokens: null, durationMs: 0, latencyMs: null, ...over });
  const store = storeWith([
    rec({ ts: NOW - H }),
    rec({ ts: NOW - 2 * H, status: 'error', httpStatus: 500, error: 'HTTP 500', inputTokens: null, outputTokens: null, cacheReadTokens: null }),
    pre({ ts: NOW - 3 * H }), pre({ ts: NOW - 3 * H + 1000 }),
    pre({ ts: NOW - 4 * H, model: 'never-sent-model' }),
  ]);
  const ov = computeOverview({ store, pricing: defaultPricing(), range: '24h', now: NOW });
  const k = ov.kpis[0];
  assert.equal(k.value, 2, '请求数不含发出前失败');
  assert.equal(k.ok, 1);
  assert.equal(k.error, 1, '错误只算服务商那条');
  assert.equal(k.preflight, 3);
  assert.equal(ov.totals.preflight, 3);
  assert.equal(ov.healthOkRatio, 0.5);
  assert.deepEqual(ov.health.map((h) => h.model), ['deepseek-chat'], '只有发出前失败的模型不上健康轨');
  const errBuckets = ov.health[0].buckets.reduce((n, b) => n + b.error, 0);
  assert.equal(errBuckets, 1);
  assert.deepEqual(ov.distribution.map((d) => d.model), ['deepseek-chat']);
  assert.equal(ov.heatmap.cells.at(-1).requests, 2);
  // 只有发出前失败 → 概览算空，但 preflight 计数还在（界面据此提示去配置）
  const onlyPre = computeOverview({ store: storeWith([pre({ ts: NOW - H })]), pricing: null, range: '24h', now: NOW });
  assert.equal(onlyPre.empty, true);
  assert.equal(onlyPre.totals.preflight, 1);
  // 事件表照常列出，可按「未发出」搜到，结果仍是 error
  assert.equal(queryEvents({ store, pricing: null, status: 'error' }).items.length, 4);
  const hit = queryEvents({ store, pricing: null, q: '未发出' }).items;
  assert.equal(hit.length, 3);
  assert.ok(hit.every((x) => x.preflight === true && x.httpStatus === null));
});

test('回填：旧版本落盘的「LLM 未配置」行没有 preflight 字段，按文案补判', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-pt-pre-'));
  try {
    const ptDir = path.join(dir, 'powertools');
    fs.mkdirSync(ptDir, { recursive: true });
    const { preflight, ...legacy } = rec({ ts: NOW - H, status: 'error', httpStatus: null, error: 'LLM 未配置：缺 baseUrl 或 apiKey（provider=deepseek）', inputTokens: null, outputTokens: null, cacheReadTokens: null });
    const net = rec({ ts: NOW - H + 1, status: 'error', httpStatus: null, error: 'fetch failed', inputTokens: null, outputTokens: null, cacheReadTokens: null });
    const http = rec({ ts: NOW - H + 2, status: 'error', httpStatus: 401, error: 'HTTP 401：LLM 未配置 key', inputTokens: null, outputTokens: null, cacheReadTokens: null });
    // 新版本写了 preflight=false 的行：文案碰巧也像，但以字段为准（字段是记账时按真实错误对象判的）
    const explicitNo = rec({ ts: NOW - H + 3, status: 'error', httpStatus: null, error: 'LLM 未配置：缺 baseUrl 或 apiKey（provider=x）', inputTokens: null, outputTokens: null, cacheReadTokens: null });
    const dns = rec({ ts: NOW - H + 4, status: 'error', httpStatus: null, error: 'fetch failed', inputTokens: null, outputTokens: null, cacheReadTokens: null });
    const { preflight: _p, ...dnsLegacy } = dns;
    assert.equal(preflight, false);
    assert.equal(explicitNo.preflight, false);
    fs.writeFileSync(path.join(ptDir, monthFileFor(NOW)), [legacy, net, http, explicitNo, dnsLegacy].map((x) => JSON.stringify(x)).join('\n') + '\n');
    const s = createRequestStore({ now: () => NOW });
    await s.attachDir(dir);
    assert.deepEqual(s.records().map((r) => r.preflight), [true, false, false, false, false],
      '网络错误、带 HTTP 码的、字段明确为 false 的都不是 preflight；旧行的网络错误也不会被补判成 preflight');
    const ov = computeOverview({ store: s, pricing: null, range: '24h', now: NOW });
    assert.equal(ov.kpis[0].value, 4);
    assert.equal(ov.kpis[0].error, 4, '网络错误照常算错误');
    assert.equal(ov.kpis[0].preflight, 1);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('回填分块读：块边界切在行中间、切在多字节字符中间，结果与整块读一致', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-pt-chunk-'));
  try {
    const ptDir = path.join(dir, 'powertools');
    fs.mkdirSync(ptDir, { recursive: true });
    const lines = [];
    for (let i = 0; i < 40; i++) {
      lines.push(JSON.stringify(rec({ ts: NOW - (50 - i) * 60000, sessionId: '会话-' + i, status: i % 7 ? 'ok' : 'error', error: i % 7 ? null : 'HTTP 500：服务端出错了「重试」', inputTokens: i % 7 ? 1000 : null })));
    }
    fs.writeFileSync(path.join(ptDir, monthFileFor(NOW)), lines.join('\n') + '\n' + '{"id":"pt_half","ts":1');   // 末尾半行
    const whole = createRequestStore({ now: () => NOW });
    await whole.attachDir(dir, { persist: false });
    for (const chunk of [1, 7, 64, 333]) {
      const s = createRequestStore({ now: () => NOW, readChunk: chunk });
      await s.attachDir(dir, { persist: false });
      assert.equal(s.records().length, 40, 'chunk=' + chunk);
      assert.deepEqual(s.records().map((r) => r.sessionId), whole.records().map((r) => r.sessionId), 'chunk=' + chunk);
      assert.equal(s.records()[0].error, 'HTTP 500：服务端出错了「重试」');
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('overview：空库给体面的空结构', () => {
  const ov = computeOverview({ store: createRequestStore({ now: () => NOW }), pricing: defaultPricing(), range: '24h', now: NOW });
  assert.equal(ov.empty, true);
  assert.equal(ov.heatmap.cells.length, 371);
  assert.equal(ov.heatmap.max, 0);
  assert.deepEqual(ov.health, []);
  assert.deepEqual(ov.distribution, []);
  assert.equal(ov.kpis.find((x) => x.key === 'cost').value, 0);
  assert.equal(ov.kpis[0].deltaPct, null, '上一个区间为 0 时不给环比');
  assert.equal(ov.cacheHitRatio, null);
});

test('events：倒序、按模型 / 结果 / 来源 / 关键字筛选，before 游标分页不重不漏', () => {
  const recs = [];
  for (let i = 0; i < 7; i++) recs.push(rec({ ts: NOW - (10 - i) * 60000, model: i % 2 ? 'm-odd' : 'm-even', sessionId: 'sess-' + (i < 4 ? 'a' : 'b') }));
  recs.push(rec({ ts: NOW - 60000, status: 'error', source: 'huanqi', error: 'HTTP 429：rate limited', model: 'm-odd' }));
  const store = storeWith(recs);
  const all = queryEvents({ store, pricing: defaultPricing(), limit: 50 });
  assert.equal(all.items.length, 8);
  for (let i = 1; i < all.items.length; i++) assert.ok(all.items[i - 1].ts >= all.items[i].ts, '按时间倒序');
  assert.equal(all.nextBefore, null);
  assert.deepEqual(all.models.sort(), ['m-even', 'm-odd']);
  assert.ok(all.sources.includes('huanqi'));
  assert.ok(all.items.every((x) => 'costUsd' in x && 'cacheDrop' in x));

  assert.equal(queryEvents({ store, pricing: null, model: 'm-even' }).items.length, 4);
  assert.equal(queryEvents({ store, pricing: null, status: 'error' }).items.length, 1);
  assert.equal(queryEvents({ store, pricing: null, source: 'huanqi' }).items.length, 1);
  assert.equal(queryEvents({ store, pricing: null, q: '错误' }).items.length, 1, '中文结果标签也能搜');
  assert.equal(queryEvents({ store, pricing: null, q: 'SESS-B' }).items.length, 3, '会话 id 大小写不敏感');
  assert.equal(queryEvents({ store, pricing: null, q: 'rate limited' }).items.length, 1, '多个词都要命中');

  const seen = [];
  let before = '';
  let pages = 0;
  do {
    const page = queryEvents({ store, pricing: null, limit: 3, before });
    seen.push(...page.items.map((x) => x.id));
    before = page.nextBefore;
    pages++;
  } while (before && pages < 10);
  assert.equal(pages, 3);
  assert.equal(new Set(seen).size, 8);
  assert.deepEqual(seen, all.items.map((x) => x.id));
});

test('events：before 指向已经滚出内存的 id 时按 id 里的时间继续往前翻', () => {
  const store = storeWith([rec({ ts: NOW - 3 * 60000 }), rec({ ts: NOW - 2 * 60000 }), rec({ ts: NOW - 60000 })]);
  const evicted = 'pt_' + (NOW - 90000).toString(36) + '_00zzabc';
  const page = queryEvents({ store, pricing: null, before: evicted });
  assert.deepEqual(page.items.map((x) => x.ts), [NOW - 2 * 60000, NOW - 3 * 60000]);
  assert.equal(queryEvents({ store, pricing: null, before: 'garbage' }).items.length, 0);
});

test('cacheDrop：同会话同来源同模型、15 分钟内从 ≥75% 掉到 <40% 且输入够大才算', () => {
  const t0 = NOW - 60 * 60000;
  const store = storeWith([
    rec({ ts: t0, inputTokens: 10000, cacheReadTokens: 9000 }),                       // 90%
    rec({ ts: t0 + 60000, inputTokens: 10000, cacheReadTokens: 1000 }),               // 10% → 骤降
    rec({ ts: t0 + 2 * 60000, inputTokens: 10000, cacheReadTokens: 9500 }),           // 95%，恢复
    rec({ ts: t0 + 3 * 60000, inputTokens: 500, cacheReadTokens: 0 }),                // 输入太小，不算
    rec({ ts: t0 + 4 * 60000, inputTokens: 10000, cacheReadTokens: 9500 }),           // 95%
    rec({ ts: t0 + 25 * 60000, inputTokens: 10000, cacheReadTokens: 0 }),             // 隔了 21 分钟，缓存过期不算
    rec({ ts: t0 + 26 * 60000, inputTokens: 10000, cacheReadTokens: 9000 }),          // 90%
    rec({ ts: t0 + 27 * 60000, inputTokens: 10000, cacheReadTokens: 0, model: 'x' }), // 换了模型，不算
    rec({ ts: t0 + 28 * 60000, inputTokens: 10000, cacheReadTokens: 0, source: 'huanqi' }), // 不同来源，不算
    rec({ ts: t0 + 29 * 60000, inputTokens: 10000, cacheReadTokens: 0, sessionId: 's2' }),  // 不同会话，不算
  ]);
  const flags = store.records().map((r) => r.cacheDrop);
  assert.deepEqual(flags, [false, true, false, false, false, false, false, false, false, false]);
  const drops = queryEvents({ store, pricing: null, cacheDrop: true });
  assert.equal(drops.items.length, 1);
  assert.equal(drops.items[0].cacheHitRatio, 0.1);
  assert.equal(queryEvents({ store, pricing: null, q: '骤降' }).items.length, 1);
  assert.equal(isCacheDrop({ ratio: 0.75, ts: 0 }, { cacheHitRatio: 0.39, inputTokens: CACHE_DROP.minInput, ts: 1 }), true);
  assert.equal(isCacheDrop({ ratio: 0.74, ts: 0 }, { cacheHitRatio: 0.1, inputTokens: 5000, ts: 1 }), false);
});

test('落盘：按月文件，回填只读快照长度、不重复计数，超过 13 个月的文件被清掉', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-pt-store-'));
  try {
    const ptDir = path.join(dir, 'powertools');
    fs.mkdirSync(ptDir, { recursive: true });
    const d = new Date(NOW);
    const old = new Date(d.getFullYear(), d.getMonth() - 13, 15);
    const oldName = 'requests-' + old.getFullYear() + String(old.getMonth() + 1).padStart(2, '0') + '.jsonl';
    fs.writeFileSync(path.join(ptDir, oldName), JSON.stringify(rec({ ts: old.getTime() })) + '\n');
    const keep = new Date(d.getFullYear(), d.getMonth() - 12, 15);
    const keepName = 'requests-' + keep.getFullYear() + String(keep.getMonth() + 1).padStart(2, '0') + '.jsonl';
    fs.writeFileSync(path.join(ptDir, keepName), JSON.stringify(rec({ ts: keep.getTime() })) + '\nnot json\n');

    const s1 = createRequestStore({ now: () => NOW });
    s1.add(rec({ ts: NOW - 5000 }));           // 绑定目录之前的记录：绑定时补写
    const loading = s1.attachDir(dir);
    s1.add(rec({ ts: NOW - 1000 }));           // 回填期间的新记录
    await loading;
    assert.ok(!fs.existsSync(path.join(ptDir, oldName)), '13 个月以前的文件应被删除');
    assert.ok(fs.existsSync(path.join(ptDir, keepName)), '第 13 个月的文件保留');
    assert.equal(s1.records().length, 3, '回填 1 条 + 内存 2 条，不重复');
    assert.deepEqual(s1.records().map((r) => r.ts), [keep.getTime(), NOW - 5000, NOW - 1000]);

    const s2 = createRequestStore({ now: () => NOW });
    await s2.attachDir(dir);
    assert.equal(s2.records().length, 3, '坏行跳过，新进程回填到同样的 3 条');
    const ov = computeOverview({ store: s2, pricing: null, range: '24h', now: NOW });
    assert.equal(ov.kpis[0].value, 2);
    assert.equal(ov.heatmap.cells.at(-1).requests, 2);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('格式化：紧凑数字与美元', () => {
  assert.equal(formatCompact(35130000), '35.13M');
  assert.equal(formatCompact(169610), '169.61K');
  assert.equal(formatCompact(2400), '2.4K');
  assert.equal(formatCompact(363), '363');
  assert.equal(formatUsd(16.081), '$16.08');
  assert.equal(formatUsd(0.00048), '$0.0005');
  assert.equal(formatUsd(null), '—');
});
