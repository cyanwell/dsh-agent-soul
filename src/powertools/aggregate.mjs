// src/powertools/aggregate.mjs —— 仪表盘的聚合（overview）与请求事件查询（events）
//
// ★ 口径（docs/powertools-api.md 里有同一份说明）：
//   · range = 24h / 7d / 30d：当前区间 = [now − range, now]，环比区间 = 紧挨着的上一个等长区间；
//     数据来自 5 分钟时间桶，桶按起点归属区间（边界误差 ≤ 5 分钟）。
//   · kpis.series：24h 分 24 段、7d 分 28 段、30d 分 30 段，给 sparkline 用。
//   · heatmap：固定 371 格（53 周 × 7 天），最后一格是今天（本地时区），与 range 无关。
//     level 0 = 当天没有请求；1–4 = ceil(请求数 / 最大值 × 4)，对应设计稿的四档主色。
//   · health：每个模型 32 个时间桶，覆盖所选 range；最多给请求数前 8 的模型。
//     桶的 state 按错误占比分档（见 bucketState）：ok / mixed（< 50%）/ error（≥ 50%）/ empty。
//   · 花费按**当前**价格表与口径现算；没定价的模型不进花费，计数放在 unpriced。
//   · 发出前就失败的调用（preflight：没配 key 等）不算请求、不进成功率和健康轨，单独给 preflight 计数。

import { emptyCounters, mergeCounters, localDateKey } from './store.mjs';
import { resolveRates, costOfTokens, costOfRecord } from './pricing.mjs';

export const RANGES = Object.freeze({
  '24h': { ms: 24 * 3600 * 1000, series: 24, label: '最近 24 小时' },
  '7d': { ms: 7 * 24 * 3600 * 1000, series: 28, label: '最近 7 天' },
  '30d': { ms: 30 * 24 * 3600 * 1000, series: 30, label: '最近 30 天' },
});
export const HEATMAP_CELLS = 371;
export const HEALTH_BUCKETS = 32;
export const HEALTH_MAX_MODELS = 8;
export const EVENTS_MAX_LIMIT = 200;
export const EVENTS_DEFAULT_LIMIT = 50;

const SOURCE_LABEL = { harness: 'Harness', chat: '对话', huanqi: '换气', autonomy: '自主', other: '其他' };
const STATUS_LABEL = { ok: '成功', error: '错误', aborted: '中止' };

function trimNum(x, digits) {
  return String(parseFloat(x.toFixed(digits)));
}

/** 35130000 → 35.13M；169610 → 169.61K；363 → 363。 */
export function formatCompact(n) {
  if (n == null || !Number.isFinite(n)) return '—';
  const a = Math.abs(n);
  if (a >= 1e9) return trimNum(n / 1e9, 2) + 'B';
  if (a >= 1e6) return trimNum(n / 1e6, 2) + 'M';
  if (a >= 1e3) return trimNum(n / 1e3, 2) + 'K';
  return String(Math.round(n));
}

export function formatCount(n) {
  if (n == null || !Number.isFinite(n)) return '—';
  return n >= 10000 ? formatCompact(n) : String(Math.round(n));
}

/** $16.08；不到 1 美分的给 4 位小数；null → —。 */
export function formatUsd(v) {
  if (v == null || !Number.isFinite(v)) return '—';
  if (v === 0) return '$0.00';
  if (Math.abs(v) < 0.01) return '$' + trimNum(v, 4);
  return '$' + v.toFixed(2);
}

function round1(x) { return Math.round(x * 10) / 10; }

function deltaPct(cur, prev) {
  if (cur == null || prev == null || !Number.isFinite(cur) || !Number.isFinite(prev) || prev <= 0) return null;
  return round1(((cur - prev) / prev) * 100);
}

function countersCost(model, c, table) {
  if (!c || !c.usage) return null;
  const rates = resolveRates(table, model);
  if (!rates) return null;
  return costOfTokens(rates, { input: c.input, output: c.output, cacheRead: c.cacheRead, cacheWrite: c.cacheWrite });
}

function sumModels(byModel, table) {
  const t = emptyCounters();
  let cost = 0;
  let priced = 0;
  let unpriced = 0;
  for (const [model, c] of byModel) {
    mergeCounters(t, c);
    const usd = countersCost(model, c, table);
    if (usd != null) { cost += usd; priced += c.usage; }
    else unpriced += c.usage;
  }
  return { ...t, cost: Math.round(cost * 1e6) / 1e6, priced, unpriced };
}

function getOr(map, key, make) {
  let v = map.get(key);
  if (!v) { v = make(); map.set(key, v); }
  return v;
}

function localDateAt(now, daysAgo) {
  const d = new Date(now);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() - daysAgo, 12, 0, 0, 0);
}

function mmdd(dateKey) { return dateKey.slice(5, 7) + '/' + dateKey.slice(8, 10); }

/** 健康轨分档：桶内错误占比达到这个值记 error，低于它记 mixed（两端约定，原生端按同一档渲染）。 */
export const HEALTH_ERROR_SHARE = 0.5;

/**
 * 健康轨单桶的 state：
 *   没有成功也没有错误 → empty（中止不算成败，只有中止的桶也是 empty，桶上的 aborted 计数照给）；
 *   没有错误 → ok；错误 ÷（成功 + 错误）≥ 0.5 → error；低于 0.5 → mixed。
 * ★ 以前「有错就红」：一个桶里 30 次成功、1 次 429 也画成红格，看不出是偶发还是真挂了。
 */
export function bucketState(b) {
  const ok = (b && b.ok) || 0;
  const error = (b && b.error) || 0;
  if (ok + error === 0) return 'empty';
  if (error === 0) return 'ok';
  return error / (ok + error) >= HEALTH_ERROR_SHARE ? 'error' : 'mixed';
}

/**
 * GET /api/powertools/overview 的主体。
 * @param {{ store, pricing, range?: '24h'|'7d'|'30d', now?: number, historyLoaded?: boolean }} p
 */
export function computeOverview({ store, pricing, range = '7d', now = Date.now(), historyLoaded = true }) {
  const R = RANGES[range] || RANGES['7d'];
  const end = now;
  const start = end - R.ms;
  const prevStart = start - R.ms;
  const cur = new Map();
  const prev = new Map();
  const seriesW = R.ms / R.series;
  const healthW = R.ms / HEALTH_BUCKETS;
  const series = Array.from({ length: R.series }, () => ({ requests: 0, tokens: 0, cost: 0, priced: 0 }));
  const health = new Map();

  for (const [slotStart, byModel] of store.slots()) {
    if (slotStart < prevStart || slotStart > end) continue;
    const isCur = slotStart >= start;
    for (const [model, c] of byModel) {
      mergeCounters(getOr(isCur ? cur : prev, model, emptyCounters), c);
      if (!isCur) continue;
      const si = Math.min(R.series - 1, Math.max(0, Math.floor((slotStart - start) / seriesW)));
      series[si].requests += c.requests;
      series[si].tokens += c.input + c.output;
      const usd = countersCost(model, c, pricing);
      if (usd != null) { series[si].cost += usd; series[si].priced += c.usage; }
      const hi = Math.min(HEALTH_BUCKETS - 1, Math.max(0, Math.floor((slotStart - start) / healthW)));
      const rail = getOr(health, model, () => Array.from({ length: HEALTH_BUCKETS }, () => ({ ok: 0, error: 0, aborted: 0 })));
      rail[hi].ok += c.ok;
      rail[hi].error += c.error;
      rail[hi].aborted += c.aborted;
    }
  }

  const T = sumModels(cur, pricing);
  const P = sumModels(prev, pricing);
  const tokens = T.input + T.output;
  const prevTokens = P.input + P.output;
  const costValue = T.priced > 0 ? T.cost : (T.unpriced > 0 ? null : 0);
  const prevCost = P.priced > 0 ? P.cost : null;
  const anyPricedSeries = series.some((s) => s.priced > 0);
  const hit = T.hitInput > 0 ? Math.round((T.hitRead / T.hitInput) * 10000) / 10000 : null;

  const kpis = [
    {
      key: 'requests', label: '请求', value: T.requests, display: formatCount(T.requests),
      deltaPct: deltaPct(T.requests, P.requests), series: series.map((s) => s.requests),
      ok: T.ok, error: T.error, aborted: T.aborted, preflight: T.preflight,
    },
    {
      key: 'tokens', label: 'Token', value: tokens, display: formatCompact(tokens),
      deltaPct: deltaPct(tokens, prevTokens), series: series.map((s) => s.tokens),
      input: T.input, output: T.output, cacheRead: T.cacheRead, cacheWrite: T.cacheWrite,
      cacheHitRatio: hit, withUsage: T.usage,
    },
    {
      key: 'cost', label: '花费', value: costValue, display: costValue == null ? '未定价' : formatUsd(costValue),
      deltaPct: costValue != null && prevCost != null ? deltaPct(costValue, prevCost) : null,
      series: anyPricedSeries ? series.map((s) => Math.round(s.cost * 1e6) / 1e6) : [],
      unpriced: T.unpriced, priced: T.priced,
      avgUsd: T.priced > 0 ? Math.round((T.cost / T.priced) * 1e6) / 1e6 : null,
    },
  ];

  // ── 371 格热力图（与 range 无关，按本地日期） ──
  const days = store.days();
  const cells = [];
  let max = 0;
  let maxTokens = 0;
  let maxCost = 0;
  for (let i = 0; i < HEATMAP_CELLS; i++) {
    const date = localDateKey(localDateAt(now, HEATMAP_CELLS - 1 - i).getTime());
    const byModel = days.get(date);
    let requests = 0;
    let tok = 0;
    let cost = null;
    if (byModel) {
      const s = sumModels(byModel, pricing);
      requests = s.requests;
      tok = s.input + s.output;
      cost = s.priced > 0 ? s.cost : null;
    }
    if (requests > max) max = requests;
    if (tok > maxTokens) maxTokens = tok;
    if (cost != null && cost > maxCost) maxCost = cost;
    cells.push({ date, requests, tokens: tok, costUsd: cost, level: 0 });
  }
  for (const c of cells) c.level = c.requests > 0 && max > 0 ? Math.min(4, Math.max(1, Math.ceil((c.requests / max) * 4))) : 0;
  const axis = [0, 92, 185, 278, 370].map((index) => ({ index, label: mmdd(cells[index].date) }));

  // ── 32 桶健康轨：请求数前 8 的模型（只有发出前失败的模型不算有请求，不上榜） ──
  const ranked = [...cur.entries()].filter(([, c]) => c.requests > 0).sort((a, b) => b[1].requests - a[1].requests);
  const healthRows = ranked.slice(0, HEALTH_MAX_MODELS).map(([model, c]) => {
    const rail = health.get(model) || Array.from({ length: HEALTH_BUCKETS }, () => ({ ok: 0, error: 0, aborted: 0 }));
    const judged = c.ok + c.error;
    return {
      model,
      provider: store.providerOf(model),
      requests: c.requests,
      okRatio: judged > 0 ? Math.round((c.ok / judged) * 10000) / 10000 : null,
      buckets: rail.map((b, i) => ({
        start: Math.round(start + i * healthW),
        end: Math.round(start + (i + 1) * healthW),
        ok: b.ok, error: b.error, aborted: b.aborted,
        state: bucketState(b),
      })),
    };
  });
  const judgedAll = T.ok + T.error;

  // ── 分布：share 按请求数（约定），另给 tokenShare / costShare ──
  const distribution = ranked.map(([model, c]) => {
    const usd = countersCost(model, c, pricing);
    return {
      model,
      provider: store.providerOf(model),
      requests: c.requests,
      tokens: c.input + c.output,
      costUsd: usd,
      share: T.requests > 0 ? Math.round((c.requests / T.requests) * 10000) / 10000 : 0,
      tokenShare: tokens > 0 ? Math.round(((c.input + c.output) / tokens) * 10000) / 10000 : 0,
      costShare: usd != null && T.cost > 0 ? Math.round((usd / T.cost) * 10000) / 10000 : (usd != null ? 0 : null),
    };
  });

  return {
    range: Object.keys(RANGES).find((k) => RANGES[k] === R),
    generatedAt: now,
    window: { start, end, label: R.label, prevStart },
    kpis,
    cacheHitRatio: hit,
    heatmap: { cells, max, maxTokens, maxCostUsd: Math.round(maxCost * 1e6) / 1e6, axis, start: cells[0].date, end: cells[HEATMAP_CELLS - 1].date },
    health: healthRows,
    healthOkRatio: judgedAll > 0 ? Math.round((T.ok / judgedAll) * 10000) / 10000 : null,
    distribution,
    totals: {
      requests: T.requests, ok: T.ok, error: T.error, aborted: T.aborted, preflight: T.preflight,
      inputTokens: T.input, outputTokens: T.output, cacheReadTokens: T.cacheRead, cacheWriteTokens: T.cacheWrite,
      costUsd: costValue, priced: T.priced, unpriced: T.unpriced,
    },
    priceMode: (pricing && pricing.mode) || 'standard',
    empty: T.requests === 0,
    historyLoaded,
  };
}

function idTs(id) {
  const m = /^pt_([0-9a-z]+)_/.exec(String(id || ''));
  if (!m) return null;
  const ts = parseInt(m[1], 36);
  return Number.isFinite(ts) ? ts : null;
}

function haystack(r) {
  return [
    r.model, r.provider, r.source, SOURCE_LABEL[r.source], r.sessionId, r.status, STATUS_LABEL[r.status],
    r.thinking, r.error, r.httpStatus, r.cacheDrop ? '骤降 缓存异常 cachedrop' : '',
    r.preflight ? '未发出 发出前失败 preflight' : '',
  ].filter((x) => x != null && x !== '').join(' ').toLowerCase();
}

function rankDistinct(records, key) {
  const counts = new Map();
  for (const r of records) {
    const v = r[key];
    if (!v) continue;
    counts.set(v, (counts.get(v) || 0) + 1);
  }
  return [...counts.entries()].sort((a, b) => b[1] - a[1] || String(a[0]).localeCompare(String(b[0]))).map(([v]) => v);
}

/**
 * GET /api/powertools/events 的主体（参数已在 http.mjs 校验过）。
 * 按时间倒序；before = 上一页最后一条的 id，返回比它更早的记录。
 */
export function queryEvents({ store, pricing, q = '', model = '', status = 'all', source = '', sessionId = '', cacheDrop = false, limit = EVENTS_DEFAULT_LIMIT, before = '' }) {
  const recs = store.records();
  const needle = String(q || '').trim().toLowerCase();
  const terms = needle ? needle.split(/\s+/).filter(Boolean) : [];
  const match = (r) => {
    if (model && r.model !== model) return false;
    if (status && status !== 'all' && r.status !== status) return false;
    if (source && source !== 'all' && r.source !== source) return false;
    if (sessionId && r.sessionId !== sessionId) return false;
    if (cacheDrop && !r.cacheDrop) return false;
    if (terms.length) {
      const h = haystack(r);
      for (const t of terms) if (!h.includes(t)) return false;
    }
    return true;
  };

  let i = recs.length - 1;
  if (before) {
    let found = -1;
    for (let k = recs.length - 1; k >= 0; k--) if (recs[k].id === before) { found = k; break; }
    if (found >= 0) i = found - 1;
    else {
      const ts = idTs(before);
      if (ts == null) i = -1;
      else while (i >= 0 && recs[i].ts >= ts) i--;
    }
  }

  const items = [];
  let more = false;
  for (; i >= 0; i--) {
    const r = recs[i];
    if (!match(r)) continue;
    if (items.length >= limit) { more = true; break; }
    items.push({ ...r, costUsd: costOfRecord(r, pricing) });
  }

  return {
    items,
    nextBefore: more && items.length ? items[items.length - 1].id : null,
    models: rankDistinct(recs, 'model'),
    sources: rankDistinct(recs, 'source'),
    limit,
    total: recs.length,
  };
}
