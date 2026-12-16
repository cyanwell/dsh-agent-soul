// src/team/codex-cost-radar.mjs —— DeepSeek UTC+8 分时电价雷达与三池成本/省钱估算器（纯零依赖）
//
// 参考口径（CNY / 1M tokens）：
// - DeepSeek V4.1-Flash（北京时间 UTC+8 阶梯电价）：
//   - 闲时（周末全天、工作日 12:00-14:00 & 18:00-09:00，0.5x）：
//     cache hit: ¥0.02/M, cache miss: ¥1.00/M, output: ¥4.00/M
//   - 高峰（工作日 09:00-12:00 & 14:00-18:00，1.0x）：
//     cache hit: ¥0.04/M, cache miss: ¥2.00/M, output: ¥8.00/M
// - SSLL GPT-6.3 参考基线：
//     cache hit: ¥1.20/M, cache miss: ¥12.00/M, output: ¥48.00/M
// - Official 官方订阅池：边际现金成本 ¥0（计入订阅额度），相对 SSLL 基线记为节省额。

const GPT_BASELINE_RATES_CNY = Object.freeze({
  cacheHit: 1.2,
  cacheMiss: 12.0,
  output: 48.0,
});

const DEEPSEEK_PEAK_RATES_CNY = Object.freeze({
  cacheHit: 0.04,
  cacheMiss: 2.0,
  output: 8.0,
});

const DEEPSEEK_OFFPEAK_RATES_CNY = Object.freeze({
  cacheHit: 0.02,
  cacheMiss: 1.0,
  output: 4.0,
});

export function getBeijingParts(date = new Date()) {
  const d0 = date instanceof Date ? date : new Date(date);
  const ms = Number.isFinite(d0.getTime()) ? d0.getTime() : Date.now();
  const bj = new Date(ms + 8 * 3600 * 1000);
  return {
    dayOfWeek: bj.getUTCDay(), // 0=Sun .. 6=Sat
    hour: bj.getUTCHours(),
    minute: bj.getUTCMinutes(),
  };
}

function formatCountdownMinutes(totalMinutes) {
  const m = Math.max(1, Math.round(totalMinutes));
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  const rem = m % 60;
  return rem > 0 ? `${h}h${rem}m` : `${h}h`;
}

/**
 * 计算 DeepSeek 北京时间（UTC+8）分时电价状态。
 * 工作日 09:00-12:00 & 14:00-18:00 为高峰 1x，其余时段与周末全天为闲时 0.5x。
 */
export function getDeepSeekPricingStatus(now = new Date()) {
  const { dayOfWeek, hour, minute } = getBeijingParts(now);
  const isWeekend = dayOfWeek === 0 || dayOfWeek === 6;
  const isPeak = !isWeekend && ((hour >= 9 && hour < 12) || (hour >= 14 && hour < 18));
  const nowMin = hour * 60 + minute;
  const bjTime = `${String(hour).padStart(2, '0')}:${String(minute).padStart(2, '0')}`;

  if (isPeak) {
    const nextSwitchText =
      hour < 12
        ? `${formatCountdownMinutes(12 * 60 - nowMin)}后进午间闲时`
        : `${formatCountdownMinutes(18 * 60 - nowMin)}后进夜间闲时`;
    return {
      tier: 'peak',
      window: 'peak',
      multiplier: 1.0,
      label: '高峰 1x',
      shortLabel: '高峰',
      nextSwitchText,
      nextChangeHint: nextSwitchText,
      detail: '工作日高峰时段 (09:00-12:00 / 14:00-18:00)，DeepSeek 计费翻倍且易排队，遇 429 自动升 GPT',
      ratesPerMillionCny: { ...DEEPSEEK_PEAK_RATES_CNY },
      bjTime,
    };
  }

  let nextSwitchText = '09:00 进早间高峰';
  if (isWeekend) {
    nextSwitchText = '周末全天闲时';
  } else if (dayOfWeek === 5 && hour >= 18) {
    nextSwitchText = '已进周末连续闲时（至周一 09:00）';
  } else if (hour >= 12 && hour < 14) {
    nextSwitchText = `${formatCountdownMinutes(14 * 60 - nowMin)}后进下午高峰`;
  } else if (hour < 9) {
    nextSwitchText = `${formatCountdownMinutes(9 * 60 - nowMin)}后进早间高峰`;
  } else if (hour >= 18) {
    nextSwitchText = `${formatCountdownMinutes((24 + 9) * 60 - nowMin)}后进次日早间高峰`;
  }

  return {
    tier: 'offpeak',
    window: 'offpeak',
    multiplier: 0.5,
    label: '闲时 0.5x',
    shortLabel: '闲时半价',
    nextSwitchText,
    nextChangeHint: nextSwitchText,
    detail: 'DeepSeek 闲时半价时段（缓存命中 ¥0.02/M，输出 ¥4/M），适合高并发苦力/单测/扫描',
    ratesPerMillionCny: { ...DEEPSEEK_OFFPEAK_RATES_CNY },
    bjTime,
  };
}

export const getDeepSeekTimePricing = getDeepSeekPricingStatus;

function calcTokensCostCny(tokens, rates) {
  const input = Math.max(0, Number(tokens?.input) || 0);
  const cached = Math.min(input, Math.max(0, Number(tokens?.cachedInput) || 0));
  const uncached = Math.max(0, input - cached);
  const output = Math.max(0, Number(tokens?.output) || 0);
  return (cached * rates.cacheHit + uncached * rates.cacheMiss + output * rates.output) / 1_000_000;
}

/**
 * 估算单次 Codex 专家成本、相对 SSLL GPT-6.3 基线省钱额与缓存命中率。
 */
export function estimateAgentCost({ provider = 'official', tokens = {}, startedAt = Date.now() } = {}) {
  const input = Math.max(0, Number(tokens?.input) || 0);
  const cached = Math.min(input, Math.max(0, Number(tokens?.cachedInput) || 0));
  const cacheHitPct = input > 0 ? Math.round((cached / input) * 100) : 0;

  const gptBaselineCny = calcTokensCostCny(tokens, GPT_BASELINE_RATES_CNY);

  if (provider === 'official') {
    return {
      costCny: 0,
      gptBaselineCny: Number(gptBaselineCny.toFixed(4)),
      savedCny: Number(gptBaselineCny.toFixed(4)),
      cacheHitPct,
      pricingWindow: 'subscription',
    };
  }

  if (provider === 'deepseek') {
    const pricing = getDeepSeekPricingStatus(new Date(startedAt || Date.now()));
    const costCny = calcTokensCostCny(tokens, pricing.ratesPerMillionCny);
    const savedCny = Math.max(0, gptBaselineCny - costCny);
    return {
      costCny: Number(costCny.toFixed(4)),
      gptBaselineCny: Number(gptBaselineCny.toFixed(4)),
      savedCny: Number(savedCny.toFixed(4)),
      cacheHitPct,
      pricingWindow: pricing.tier,
    };
  }

  return {
    costCny: Number(gptBaselineCny.toFixed(4)),
    gptBaselineCny: Number(gptBaselineCny.toFixed(4)),
    savedCny: 0,
    cacheHitPct,
    pricingWindow: 'ssll_gpt',
  };
}

/**
 * 汇总多代理的三池统计与全局省钱额。
 */
export function summarizePoolSavings(agents = []) {
  const list = Array.isArray(agents) ? agents : [...(agents || [])];
  const makeBucket = () => ({
    runs: 0,
    active: 0,
    inputTokens: 0,
    cachedTokens: 0,
    outputTokens: 0,
    totalTokens: 0,
    cacheHitPct: 0,
    costCny: 0,
    savedCny: 0,
  });

  const pools = {
    official: makeBucket(),
    ssll: makeBucket(),
    deepseek: makeBucket(),
  };

  let totalAgents = 0;
  let runningAgents = 0;
  let totalTokens = 0;
  let totalCostCny = 0;
  let totalSavedCny = 0;

  for (const a of list) {
    if (!a || typeof a !== 'object') continue;
    totalAgents += 1;
    const isRunning = a.status === 'running' || Boolean(a.child);
    if (isRunning) runningAgents += 1;

    const pKey = a.provider === 'ssll' || a.provider === 'deepseek' ? a.provider : 'official';
    const bucket = pools[pKey];
    bucket.runs += 1;
    if (isRunning) bucket.active += 1;

    const inp = Math.max(0, Number(a.tokens?.input) || 0);
    const cached = Math.min(inp, Math.max(0, Number(a.tokens?.cachedInput) || 0));
    const out = Math.max(0, Number(a.tokens?.output) || 0);
    const tot = Math.max(inp + out, Number(a.tokens?.total) || 0);

    bucket.inputTokens += inp;
    bucket.cachedTokens += cached;
    bucket.outputTokens += out;
    bucket.totalTokens += tot;
    totalTokens += tot;

    const est = estimateAgentCost({
      provider: pKey,
      tokens: a.tokens,
      startedAt: a.startedAt,
    });
    bucket.costCny = Number((bucket.costCny + est.costCny).toFixed(4));
    bucket.savedCny = Number((bucket.savedCny + est.savedCny).toFixed(4));
    totalCostCny += est.costCny;
    totalSavedCny += est.savedCny;
  }

  for (const b of Object.values(pools)) {
    b.cacheHitPct = b.inputTokens > 0 ? Math.round((b.cachedTokens / b.inputTokens) * 100) : 0;
  }

  return {
    pools,
    totals: {
      totalAgents,
      runningAgents,
      totalTokens,
      totalCostCny: Number(totalCostCny.toFixed(4)),
      totalSavedCny: Number(totalSavedCny.toFixed(4)),
    },
  };
}
