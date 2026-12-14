// 用量页、价格页、花费胶囊、记忆检索共用的小工具（照安卓 usage/UsageFormat.kt；契约 §1.17 D）。
// 只管怎么显示，怎么算由内核定。
import { TurnOriginKind, UsageGroupKind, UsageTotalsInfo } from '../../engine/EngineApi';

/** 设置导航栈里用量页、价格页的路由名（SettingsView 的 navDestination 按这两个名字挂）。 */
export const USAGE_ROUTE: string = 'usage';
export const PRICING_ROUTE: string = 'pricing';

/** 输入 + 输出。缓存命中、思考是不是已经含在里面由服务商的口径决定，这里不再加，免得重复算。 */
export function totalTokens(t: UsageTotalsInfo): number {
  return t.promptTokens + t.completionTokens;
}

/** 币种符号。空串或不填表示币种不明，只写数不写符号。 */
export function currencySymbol(currency: string | undefined): string {
  if (currency === undefined || currency.length === 0) {
    return '';
  }
  const c = currency.toUpperCase();
  if (c === 'CNY') {
    return '¥';
  }
  if (c === 'USD') {
    return '$';
  }
  return `${currency} `;
}

/** 整数加千分位：12345 → 12,345。 */
function groupThousands(n: number): string {
  const s = `${Math.round(n)}`;
  let out = '';
  for (let i = 0; i < s.length; i++) {
    if (i > 0 && (s.length - i) % 3 === 0) {
      out += ',';
    }
    out += s.charAt(i);
  }
  return out;
}

/**
 * 花费：`¥0.42`；不到一分写四位小数，再小写 `<¥0.0001`；没有价目（cost 或 currency 不填）写「—」。
 * currency 传空串表示币种不明，只写数。
 */
export function fmtMoney(cost: number | undefined, currency: string | undefined): string {
  if (cost === undefined || currency === undefined) {
    return '—';
  }
  const s = currencySymbol(currency);
  if (cost <= 0) {
    return `${s}0`;
  }
  if (cost < 0.0001) {
    return `<${s}0.0001`;
  }
  if (cost < 0.01) {
    return s + cost.toFixed(4);
  }
  if (cost < 10000) {
    return s + cost.toFixed(2);
  }
  return s + groupThousands(cost);
}

/** token 数：一万以内原样，往上写「1.2 万」「3.45 亿」。 */
export function fmtTokens(n: number): string {
  if (n < 10000) {
    return `${n}`;
  }
  if (n < 100000000) {
    return `${(n / 10000).toFixed(1)} 万`;
  }
  return `${(n / 100000000).toFixed(2)} 亿`;
}

/** 耗时：一秒以内写毫秒，往上写秒。 */
export function fmtLatency(ms: number): string {
  if (ms < 1000) {
    return `${ms} 毫秒`;
  }
  return `${(ms / 1000).toFixed(1)} 秒`;
}

function pad2(n: number): string {
  return n < 10 ? `0${n}` : `${n}`;
}

/** 本地日期 YYYY-MM-DD。 */
export function localDay(d: Date): string {
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
}

/** 今天往前 n 天的本地日期（n = 0 是今天）。 */
export function daysAgo(n: number): string {
  const now = new Date();
  return localDay(new Date(now.getFullYear(), now.getMonth(), now.getDate() - n));
}

/** 是不是一个真实存在的本地日期 YYYY-MM-DD（2026-02-30 这种不算）。 */
export function isValidDay(s: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(s)) {
    return false;
  }
  const y = Number(s.substring(0, 4));
  const m = Number(s.substring(5, 7));
  const d = Number(s.substring(8, 10));
  const dt = new Date(y, m - 1, d);
  return dt.getFullYear() === y && dt.getMonth() === m - 1 && dt.getDate() === d;
}

/** ISO 时间换成本机时区的「12-09 14:03:27」；解析不了就原样给。 */
export function fmtTime(iso: string): string {
  const ms = Date.parse(iso);
  if (Number.isNaN(ms)) {
    return iso;
  }
  const d = new Date(ms);
  return `${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}:` +
    `${pad2(d.getSeconds())}`;
}

/** ISO 时间换成本机时区的短时间：今年的写「12-09 10:22」，别的年份带上年。不填返回空串，解析不了原样给。 */
export function fmtShortTime(iso: string | undefined): string {
  if (iso === undefined || iso.trim().length === 0) {
    return '';
  }
  const ms = Date.parse(iso);
  if (Number.isNaN(ms)) {
    return iso;
  }
  const d = new Date(ms);
  const hm = `${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
  return d.getFullYear() === new Date().getFullYear() ? hm : `${d.getFullYear()}-${hm}`;
}

/** 发起方的中文名。 */
export function originLabel(o: TurnOriginKind): string {
  if (o === TurnOriginKind.Resume) {
    return '续跑';
  }
  if (o === TurnOriginKind.Autonomy) {
    return '自主';
  }
  return '对话';
}

/** 按发起方分组时，行的 key 是协议里的英文代码，换成中文；认不出的照内核给的 label。 */
export function originKeyLabel(key: string, label: string): string {
  const k = key.toLowerCase();
  if (k === 'user') {
    return '对话';
  }
  if (k === 'resume') {
    return '续跑';
  }
  if (k === 'autonomy') {
    return '自主';
  }
  return label.trim().length > 0 ? label : key;
}

/** 区间预设（since / until 是本地日期，闭区间）。 */
export enum UsagePreset {
  Today = 1,
  Last7 = 2,
  Last30 = 3,
  ThisMonth = 4
}

export interface PresetInfo {
  preset: UsagePreset;
  label: string;
  /** 组件 id 的后缀（同安卓 testTag usage_range_<NAME>）。 */
  tag: string;
}

export const USAGE_PRESETS: PresetInfo[] = [
  { preset: UsagePreset.Today, label: '今天', tag: 'TODAY' },
  { preset: UsagePreset.Last7, label: '近 7 天', tag: 'LAST_7' },
  { preset: UsagePreset.Last30, label: '近 30 天', tag: 'LAST_30' },
  { preset: UsagePreset.ThisMonth, label: '本月', tag: 'THIS_MONTH' }
];

export function presetLabel(p: UsagePreset): string {
  const f = USAGE_PRESETS.find((x: PresetInfo) => x.preset === p);
  return f !== undefined ? f.label : '';
}

/** 一段日期（本地 YYYY-MM-DD，闭区间）。 */
export interface DaySpan {
  since: string;
  until: string;
}

/** 预设对应的日期段（以今天为准）。 */
export function presetSpan(p: UsagePreset): DaySpan {
  const now = new Date();
  const y = now.getFullYear();
  const m = now.getMonth();
  const d = now.getDate();
  const today = localDay(now);
  let since = today;
  if (p === UsagePreset.Last7) {
    since = localDay(new Date(y, m, d - 6));
  } else if (p === UsagePreset.Last30) {
    since = localDay(new Date(y, m, d - 29));
  } else if (p === UsagePreset.ThisMonth) {
    since = localDay(new Date(y, m, 1));
  }
  const s: DaySpan = { since: since, until: today };
  return s;
}

export interface GroupTab {
  group: UsageGroupKind;
  label: string;
  /** 组件 id 的后缀（同安卓 testTag usage_group_<NAME>）。 */
  tag: string;
}

/** 分组页签。 */
export const GROUP_TABS: GroupTab[] = [
  { group: UsageGroupKind.Day, label: '按天', tag: 'DAY' },
  { group: UsageGroupKind.Model, label: '模型', tag: 'MODEL' },
  { group: UsageGroupKind.Provider, label: '供应商', tag: 'PROVIDER' },
  { group: UsageGroupKind.Session, label: '会话', tag: 'SESSION' },
  { group: UsageGroupKind.Origin, label: '发起方', tag: 'ORIGIN' }
];

export function groupTabLabel(g: UsageGroupKind): string {
  const f = GROUP_TABS.find((x: GroupTab) => x.group === g);
  return f !== undefined ? f.label : '';
}

/** 合计全是 0 的一份（还没读到时占位）。 */
export function emptyTotals(): UsageTotalsInfo {
  const t: UsageTotalsInfo = {
    requests: 0,
    failures: 0,
    promptTokens: 0,
    completionTokens: 0,
    cachedTokens: 0,
    cacheWriteTokens: 0,
    reasoningTokens: 0,
    cost: 0
  };
  return t;
}
