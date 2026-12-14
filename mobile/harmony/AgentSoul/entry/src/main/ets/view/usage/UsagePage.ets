// 设置 → 用量与花费（E35，契约 §1.17 D），照安卓 ui/usage/UsageScreen.kt。电脑端 powertools 的手机精简版：
// 区间预设（今天 / 近 7 天 / 近 30 天 / 本月）、分组（天 / 模型 / 供应商 / 会话 / 发起方）、汇总、每天的柱子（按天时）、
// 分组列表，再加最近的请求明细（按时间倒序，用 before 往前翻，可以只看失败的）。
// 有请求没有价目、或者没有统一币种时写清楚花费没算全，并引导去「模型价格」。
// 进页面、从价格页回来都重读汇总；引擎重启（engineGeneration 变了）汇总和明细都重取。
//
// 挂法：SettingsView 的 navDestination 里 `if (name === USAGE_ROUTE) { UsagePage() }`（本组件自带 NavDestination）。
// 「模型价格」默认推同一个导航栈里的 PRICING_ROUTE（导航栈在 onReady 里取）；宿主也可以传 onOpenPricing 自己处理。
import {
  EngineApi,
  EngineError,
  RequestEventInfo,
  RequestQueryInput,
  UsageGroupKind,
  UsageOverviewInfo,
  UsageRangeInput,
  UsageRowInfo,
  UsageTotalsInfo,
  describeError
} from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';
import { Palette, paletteFor } from '../../common/Theme';
import { ErrorLine, mixColor } from '../Widgets';
import { MemBadge, MemChip, MemKpi } from '../ledger/MemWidgets';
import {
  GROUP_TABS,
  GroupTab,
  PRICING_ROUTE,
  PresetInfo,
  USAGE_PRESETS,
  UsagePreset,
  emptyTotals,
  fmtLatency,
  fmtMoney,
  fmtTime,
  fmtTokens,
  groupTabLabel,
  localDay,
  originKeyLabel,
  originLabel,
  presetLabel,
  presetSpan,
  totalTokens
} from './UsageFormat';

/** 请求明细每页多少条（契约 RequestQuery.limit ≤ 500）。 */
const EVENTS_PAGE: number = 100;
/** 分组列表默认先列多少行，多了点「全部」。 */
const ROWS_PREVIEW: number = 20;
/** 柱子区的高度（vp）。 */
const CHART_HEIGHT: number = 112;

/** 柱子的高度按哪一项算。 */
enum ChartMetric {
  Tokens = 1,
  Requests = 2,
  Cost = 3
}

/** 图上的一天：完整日期、横轴短标签、当天的合计（没有请求是 undefined）。 */
interface DayPoint {
  day: string;
  short: string;
  totals?: UsageTotalsInfo;
}

function emptyOverview(): UsageOverviewInfo {
  const o: UsageOverviewInfo = { totals: emptyTotals(), rows: [], unpricedRequests: 0 };
  return o;
}

/** 同一条请求的比较键（翻页边界上同一时刻的请求可能两页都带上，去一下重）。 */
function eventKey(e: RequestEventInfo): string {
  return `${e.t}|${e.turnId}|${e.provider}|${e.model}|${e.promptTokens}|${e.completionTokens}|${e.latencyMs}|${e.ok ? 1 : 0}`;
}

/** 汇总失败的说法：日期参数不对时点明是哪一项。 */
function usageFailure(e: Error): string {
  if (e instanceof EngineError) {
    const ee = e as EngineError;
    if (ee.field === 'since') {
      return `开始日期（since）不对：${ee.message}`;
    }
    if (ee.field === 'until') {
      return `结束日期（until）不对：${ee.message}`;
    }
    return ee.message;
  }
  return describeError(e);
}

/** 一组的各项数写成一行。 */
function totalsDetail(t: UsageTotalsInfo): string {
  return `请求 ${t.requests}` + (t.failures > 0 ? ` · 失败 ${t.failures}` : '') +
    ` · 输入 ${fmtTokens(t.promptTokens)} · 输出 ${fmtTokens(t.completionTokens)}` +
    ` · 缓存命中 ${fmtTokens(t.cachedTokens)}` +
    (t.cacheWriteTokens > 0 ? ` · 缓存写入 ${fmtTokens(t.cacheWriteTokens)}` : '') +
    (t.reasoningTokens > 0 ? ` · 思考 ${fmtTokens(t.reasoningTokens)}` : '');
}

/** 一条请求的明细行（第二行）。 */
function eventDetail(e: RequestEventInfo, currency: string): string {
  return (e.provider.length > 0 ? e.provider + ' · ' : '') +
    `输入 ${fmtTokens(e.promptTokens)} · 输出 ${fmtTokens(e.completionTokens)}` +
    (e.cachedTokens > 0 ? ` · 缓存命中 ${fmtTokens(e.cachedTokens)}` : '') +
    (e.cacheWriteTokens > 0 ? ` · 缓存写入 ${fmtTokens(e.cacheWriteTokens)}` : '') +
    (e.reasoningTokens > 0 ? ` · 思考 ${fmtTokens(e.reasoningTokens)}` : '') +
    ` · ${fmtLatency(e.latencyMs)}` +
    ` · 花费 ${fmtMoney(e.cost, currency)}`;
}

@Component
export struct UsagePage {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** 引擎代数（EngineHolder.ENGINE_GENERATION_KEY）：变了汇总和明细都重取。 */
  @StorageProp('engineGeneration') @Watch('onEngineGeneration') engineGen: number = 0;
  /** 点「模型价格」时怎么走；不给（undefined）就推导航栈里的 PRICING_ROUTE。 */
  onOpenPricing: (() => void) | undefined = undefined;
  @State preset: UsagePreset = UsagePreset.Last7;
  @State group: UsageGroupKind = UsageGroupKind.Day;
  // —— 汇总（连同它对应的区间和分组一起存：页签切得快时，不会拿旧数据配新标题） ——
  @State loaded: boolean = false;
  @State overview: UsageOverviewInfo = emptyOverview();
  @State shownPreset: UsagePreset = UsagePreset.Last7;
  @State shownGroup: UsageGroupKind = UsageGroupKind.Day;
  @State shownSince: string = '';
  @State shownUntil: string = '';
  /** 每换一次汇总加一：列表 key 带上它。 */
  @State shownSerial: number = 0;
  @State showAllRows: boolean = false;
  @State chartMetric: ChartMetric = ChartMetric.Tokens;
  /** 点中的那一天（下标）；-1 = 没点。 */
  @State chartPick: number = -1;
  @State error: string = '';
  // —— 请求明细 ——
  @State events: RequestEventInfo[] = [];
  @State failedOnly: boolean = false;
  /** 再往前已经没有了。 */
  @State eventsEnd: boolean = false;
  @State eventsLoading: boolean = false;
  // 每发一次请求加一；结果回来时号码对不上就丢掉（用户已经切到别的区间或开关了）
  private ovSeq: number = 0;
  private evSeq: number = 0;
  private stack: NavPathStack | null = null;
  private shownOnce: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  get engine(): EngineApi {
    return getEngine();
  }

  aboutToAppear(): void {
    this.loadOverview();
    this.reloadEvents();
  }

  onEngineGeneration(): void {
    // 换了数据根：用量记录跟着数据根走，汇总和明细都重取
    this.error = '';
    this.loadOverview();
    this.reloadEvents();
  }

  /** 从价格页回来：花费可能变了，重读汇总（明细已经有了就不重取，免得翻过的页丢掉）。 */
  onPageShown(): void {
    if (!this.shownOnce) {
      this.shownOnce = true;
      return;
    }
    this.loadOverview();
  }

  openPricing(): void {
    const cb = this.onOpenPricing;
    if (cb !== undefined) {
      cb();
      return;
    }
    if (this.stack !== null) {
      this.stack.pushPathByName(PRICING_ROUTE, '');
    }
  }

  setPreset(p: UsagePreset): void {
    this.preset = p;
    this.loadOverview();
  }

  setGroup(g: UsageGroupKind): void {
    this.group = g;
    this.loadOverview();
  }

  async loadOverview(): Promise<void> {
    this.ovSeq += 1;
    const mine = this.ovSeq;
    const preset = this.preset;
    const group = this.group;
    const span = presetSpan(preset);
    const range: UsageRangeInput = { since: span.since, until: span.until, groupBy: group };
    try {
      const o = await this.engine.usageOverview(range);
      if (mine !== this.ovSeq) {
        return;
      }
      this.overview = o;
      this.shownPreset = preset;
      this.shownGroup = group;
      this.shownSince = span.since;
      this.shownUntil = span.until;
      this.shownSerial += 1;
      this.showAllRows = false;
      this.chartPick = -1;
      if (this.chartMetric === ChartMetric.Cost && o.currency === undefined) {
        this.chartMetric = ChartMetric.Tokens;
      }
      this.loaded = true;
    } catch (e) {
      if (mine !== this.ovSeq) {
        return;
      }
      this.error = usageFailure(e as Error);
    }
  }

  setFailedOnly(on: boolean): void {
    if (this.failedOnly === on) {
      return;
    }
    this.failedOnly = on;
    this.reloadEvents();
  }

  /** 从最新的一条重新取。 */
  reloadEvents(): void {
    this.evSeq += 1;
    this.events = [];
    this.eventsEnd = false;
    this.eventsLoading = false;
    this.loadMoreEvents();
  }

  /** 再往前取一页：before 填已经拿到的最早一条的时间。 */
  async loadMoreEvents(): Promise<void> {
    if (this.eventsLoading || this.eventsEnd) {
      return;
    }
    this.eventsLoading = true;
    const mine = this.evSeq;
    const before = this.events.length > 0 ? this.events[this.events.length - 1].t : undefined;
    const q: RequestQueryInput = { limit: EVENTS_PAGE, failedOnly: this.failedOnly, before: before };
    try {
      const page = await this.engine.requestEvents(q);
      if (mine !== this.evSeq) {
        return;
      }
      const seen = new Set<string>(this.events.map((e: RequestEventInfo) => eventKey(e)));
      const add = page.filter((e: RequestEventInfo) => !seen.has(eventKey(e)));
      this.events = this.events.concat(add);
      if (page.length < EVENTS_PAGE) {
        this.eventsEnd = true;
      }
    } catch (e) {
      if (mine !== this.evSeq) {
        return;
      }
      this.error = describeError(e as Error);
    }
    this.eventsLoading = false;
  }

  // —— 显示用的小算式 ——

  currency(): string | undefined {
    return this.overview.currency;
  }

  spanText(): string {
    if (this.shownSince.length === 0) {
      return '';
    }
    return this.shownSince === this.shownUntil ? this.shownSince : `${this.shownSince} 至 ${this.shownUntil}`;
  }

  failuresText(): string {
    const t = this.overview.totals;
    if (t.requests > 0 && t.failures > 0) {
      return `${t.failures}（${Math.floor(t.failures * 100 / t.requests)}%）`;
    }
    return `${t.failures}`;
  }

  /** 花费没算全时的那句话；算全了是空串。 */
  unpricedText(): string {
    const n = this.overview.unpricedRequests;
    const noCurrency = this.overview.currency === undefined;
    if (n > 0) {
      return `有 ${n} 次请求没有价目，花费未计入` +
        (noCurrency ? '（所以花费显示「—」）。' : '（上面的花费只算了有价目的请求）。') + '去「模型价格」补上价目就能算进来。';
    }
    if (noCurrency && this.overview.totals.requests > 0 && totalTokens(this.overview.totals) > 0) {
      return '花费显示「—」：这段时间的请求混了不同币种的价目，没法加在一起。可以去「模型价格」把币种统一。';
    }
    return '';
  }

  /** 分组列表：按天时最近的在上面。 */
  sortedRows(): UsageRowInfo[] {
    const rows = this.overview.rows.slice();
    if (this.shownGroup === UsageGroupKind.Day) {
      rows.sort((a: UsageRowInfo, b: UsageRowInfo) => (a.key < b.key ? 1 : (a.key > b.key ? -1 : 0)));
    }
    return rows;
  }

  visibleRows(): UsageRowInfo[] {
    const rows = this.sortedRows();
    return this.showAllRows ? rows : rows.slice(0, ROWS_PREVIEW);
  }

  rowName(r: UsageRowInfo): string {
    if (this.shownGroup === UsageGroupKind.Origin) {
      return originKeyLabel(r.key, r.label);
    }
    return r.label.trim().length > 0 ? r.label : r.key;
  }

  /** 按天的行补齐成连续的日子（没请求的天画空位）；key 不是日期时就按 key 排一下原样画。 */
  dayPoints(): DayPoint[] {
    const rows = this.overview.rows;
    const allDays = rows.every((r: UsageRowInfo) => /^\d{4}-\d{2}-\d{2}/.test(r.key));
    if (!allDays || this.shownSince.length === 0) {
      const sorted = rows.slice();
      sorted.sort((a: UsageRowInfo, b: UsageRowInfo) => (a.key < b.key ? -1 : (a.key > b.key ? 1 : 0)));
      return sorted.map((r: UsageRowInfo) => {
        const pt: DayPoint = { day: r.label, short: r.label, totals: r.totals };
        return pt;
      });
    }
    const byDay = new Map<string, UsageTotalsInfo>();
    for (const r of rows) {
      byDay.set(r.key.substring(0, 10), r.totals);
    }
    const out: DayPoint[] = [];
    const y = Number(this.shownSince.substring(0, 4));
    const m = Number(this.shownSince.substring(5, 7));
    const d = Number(this.shownSince.substring(8, 10));
    for (let i = 0; i < 367; i++) {
      const day = localDay(new Date(y, m - 1, d + i));
      if (day > this.shownUntil) {
        break;
      }
      const pt: DayPoint = { day: day, short: day.substring(5), totals: byDay.get(day) };
      out.push(pt);
    }
    return out;
  }

  pointValue(pt: DayPoint): number {
    const t = pt.totals;
    if (t === undefined) {
      return 0;
    }
    if (this.chartMetric === ChartMetric.Requests) {
      return t.requests;
    }
    if (this.chartMetric === ChartMetric.Cost) {
      return t.cost !== undefined ? t.cost : 0;
    }
    return totalTokens(t);
  }

  chartMax(): number {
    let max = 0;
    for (const pt of this.dayPoints()) {
      max = Math.max(max, this.pointValue(pt));
    }
    return max;
  }

  barHeight(pt: DayPoint): number {
    const max = this.chartMax();
    const v = this.pointValue(pt);
    if (max <= 0 || v <= 0) {
      return 0;
    }
    return Math.max(2, Math.round(v / max * CHART_HEIGHT));
  }

  fmtValue(v: number): string {
    if (this.chartMetric === ChartMetric.Requests) {
      return `${v} 次`;
    }
    if (this.chartMetric === ChartMetric.Cost) {
      return fmtMoney(v, this.currency());
    }
    return `${fmtTokens(v)} token`;
  }

  chartInfo(): string {
    const pts = this.dayPoints();
    if (this.chartPick >= 0 && this.chartPick < pts.length) {
      const pt = pts[this.chartPick];
      const t = pt.totals;
      if (t === undefined || t.requests === 0) {
        return `${pt.day}：没有请求`;
      }
      return `${pt.day}：请求 ${t.requests} · 输入 ${fmtTokens(t.promptTokens)} · 输出 ${fmtTokens(t.completionTokens)}` +
        ` · 花费 ${fmtMoney(t.cost, this.currency())}`;
    }
    return `最高一天 ${this.fmtValue(this.chartMax())}。点一根柱子看那天的数。`;
  }

  firstDayLabel(): string {
    const pts = this.dayPoints();
    return pts.length > 0 ? pts[0].short : '';
  }

  lastDayLabel(): string {
    const pts = this.dayPoints();
    return pts.length > 1 ? pts[pts.length - 1].short : '';
  }

  // —— 界面 ——

  @Builder
  filters() {
    Column({ space: 6 }) {
      Flex({ wrap: FlexWrap.Wrap }) {
        ForEach(USAGE_PRESETS, (pr: PresetInfo) => {
          MemChip({
            label: pr.label,
            selected: this.preset === pr.preset,
            chipId: `usage_range_${pr.tag}`,
            onTap: () => {
              this.setPreset(pr.preset);
            }
          })
        }, (pr: PresetInfo) => `${pr.tag}|${this.preset === pr.preset ? 1 : 0}`)
      }
      .width('100%')
      Flex({ wrap: FlexWrap.Wrap }) {
        ForEach(GROUP_TABS, (g: GroupTab) => {
          MemChip({
            label: g.label,
            selected: this.group === g.group,
            accent: this.p.accentSecondary,
            chipId: `usage_group_${g.tag}`,
            onTap: () => {
              this.setGroup(g.group);
            }
          })
        }, (g: GroupTab) => `${g.tag}|${this.group === g.group ? 1 : 0}`)
      }
      .width('100%')
      Text('模型价格表 ›')
        .fontSize(13)
        .fontColor(this.p.accentPrimary)
        .padding({ top: 2, bottom: 2 })
        .onClick(() => {
          this.openPricing();
        })
        .id('usage_open_pricing')
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
  }

  @Builder
  overviewCard() {
    Column({ space: 8 }) {
      Row() {
        Text(presetLabel(this.shownPreset))
          .fontSize(15)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
        Text(this.spanText())
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }
      .width('100%')
      Row({ space: 12 }) {
        MemKpi({ label: '请求', value: `${this.overview.totals.requests}`, kpiId: 'usage_kpi_requests' })
          .layoutWeight(1)
        MemKpi({ label: '失败', value: this.failuresText(), kpiId: 'usage_kpi_failures' })
          .layoutWeight(1)
      }
      .width('100%')
      Row({ space: 12 }) {
        MemKpi({ label: '输入 token', value: fmtTokens(this.overview.totals.promptTokens), kpiId: 'usage_kpi_prompt' })
          .layoutWeight(1)
        MemKpi({ label: '输出 token', value: fmtTokens(this.overview.totals.completionTokens), kpiId: 'usage_kpi_completion' })
          .layoutWeight(1)
      }
      .width('100%')
      Row({ space: 12 }) {
        MemKpi({ label: '缓存命中', value: fmtTokens(this.overview.totals.cachedTokens), kpiId: 'usage_kpi_cached' })
          .layoutWeight(1)
        MemKpi({ label: '缓存写入', value: fmtTokens(this.overview.totals.cacheWriteTokens), kpiId: 'usage_kpi_cache_write' })
          .layoutWeight(1)
      }
      .width('100%')
      Row({ space: 12 }) {
        MemKpi({ label: '思考 token', value: fmtTokens(this.overview.totals.reasoningTokens), kpiId: 'usage_kpi_reasoning' })
          .layoutWeight(1)
        MemKpi({ label: '花费', value: fmtMoney(this.overview.totals.cost, this.currency()), kpiId: 'usage_kpi_cost' })
          .layoutWeight(1)
      }
      .width('100%')
      if (this.unpricedText().length > 0) {
        Divider()
          .strokeWidth(1)
          .color(this.p.hairline)
        Text(this.unpricedText())
          .fontSize(12)
          .fontColor(this.p.warn)
          .id('usage_unpriced')
        Button('去「模型价格」')
          .fontSize(13)
          .height(32)
          .backgroundColor(this.p.surface2)
          .fontColor(this.p.textPrimary)
          .onClick(() => {
            this.openPricing();
          })
          .id('usage_unpriced_go')
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .border({ width: { left: 3 }, color: { left: this.p.accentPrimary } })
    .id('usage_overview')
  }

  @Builder
  chartCard() {
    Column({ space: 6 }) {
      Row() {
        Text('每天')
          .fontSize(15)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
        MemChip({
          label: 'Token',
          selected: this.chartMetric === ChartMetric.Tokens,
          chipId: 'usage_chart_metric_TOKENS',
          onTap: () => {
            this.chartMetric = ChartMetric.Tokens;
          }
        })
        MemChip({
          label: '请求',
          selected: this.chartMetric === ChartMetric.Requests,
          chipId: 'usage_chart_metric_REQUESTS',
          onTap: () => {
            this.chartMetric = ChartMetric.Requests;
          }
        })
        if (this.currency() !== undefined) {
          MemChip({
            label: '花费',
            selected: this.chartMetric === ChartMetric.Cost,
            chipId: 'usage_chart_metric_COST',
            onTap: () => {
              this.chartMetric = ChartMetric.Cost;
            }
          })
        }
      }
      .width('100%')
      Text(this.chartInfo())
        .fontSize(12)
        .fontColor(this.p.textSecondary)
        .id('usage_chart_info')
      Row({ space: 2 }) {
        ForEach(this.dayPoints(), (pt: DayPoint, i: number) => {
          Column() {
            Column()
              .width('100%')
              .height(this.barHeight(pt))
              .backgroundColor(this.chartPick < 0 || this.chartPick === i ? this.p.accentPrimary :
                mixColor(this.p.surface1, this.p.accentPrimary, 0.38))
              .borderRadius({ topLeft: 3, topRight: 3 })
          }
          .layoutWeight(1)
          .height('100%')
          .justifyContent(FlexAlign.End)
          .onClick(() => {
            this.chartPick = this.chartPick === i ? -1 : i;
          })
        }, (pt: DayPoint, i: number) =>
          `${this.shownSerial}|${pt.day}|${this.chartMetric}|${this.chartPick === i ? 1 : 0}`)
      }
      .width('100%')
      .height(CHART_HEIGHT)
      .alignItems(VerticalAlign.Bottom)
      .border({ width: { bottom: 1 }, color: { bottom: this.p.hairline } })
      .id('usage_chart')
      Row() {
        Text(this.firstDayLabel())
          .fontSize(11)
          .fontColor(this.p.textMuted)
          .layoutWeight(1)
        Text(this.lastDayLabel())
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }
      .width('100%')
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
  }

  @Builder
  rowsCard() {
    Column({ space: 6 }) {
      Text(this.shownGroup === UsageGroupKind.Day ? '逐日明细' : `按${groupTabLabel(this.shownGroup)}`)
        .fontSize(15)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      if (this.overview.rows.length === 0) {
        Text('这段时间没有请求。')
          .fontSize(12)
          .fontColor(this.p.textMuted)
      }
      ForEach(this.visibleRows(), (r: UsageRowInfo, i: number) => {
        Column({ space: 2 }) {
          if (i > 0) {
            Divider()
              .strokeWidth(1)
              .color(this.p.hairline)
              .margin({ bottom: 4 })
          }
          Row({ space: 8 }) {
            Text(this.rowName(r))
              .fontSize(14)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.p.textPrimary)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .layoutWeight(1)
            Text(fmtMoney(r.totals.cost, this.currency()))
              .fontSize(14)
              .fontColor(this.p.textPrimary)
          }
          .width('100%')
          Text(totalsDetail(r.totals))
            .fontSize(12)
            .fontColor(this.p.textSecondary)
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
        .id(`usage_row_${i}`)
      }, (r: UsageRowInfo, i: number) => `${this.shownSerial}|${i}|${r.key}`)
      if (this.overview.rows.length > ROWS_PREVIEW) {
        Text(this.showAllRows ? '收起' : `全部 ${this.overview.rows.length} 行`)
          .fontSize(13)
          .fontColor(this.p.accentPrimary)
          .padding({ top: 4, bottom: 4 })
          .onClick(() => {
            this.showAllRows = !this.showAllRows;
          })
          .id('usage_rows_all')
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('usage_rows')
  }

  @Builder
  eventsHead() {
    Column({ space: 4 }) {
      Row({ space: 8 }) {
        Text('请求明细')
          .fontSize(15)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
        Text('只看失败')
          .fontSize(12)
          .fontColor(this.p.textSecondary)
        Toggle({ type: ToggleType.Switch, isOn: this.failedOnly })
          .selectedColor(this.p.accentPrimary)
          .onChange((on: boolean) => {
            this.setFailedOnly(on);
          })
          .id('usage_failed_only')
      }
      .width('100%')
      Text(`最近的在上面，一页 ${EVENTS_PAGE} 条，往下翻接着取更早的。只记用量，不记提示词和回复正文。`)
        .fontSize(12)
        .fontColor(this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
  }

  /** 请求明细的一条：时间、发起方、模型、成败和错误码；供应商、token、耗时、花费。 */
  @Builder
  eventRow(e: RequestEventInfo, i: number) {
    Column({ space: 4 }) {
      Row({ space: 6 }) {
        Text(fmtTime(e.t))
          .fontSize(12)
          .fontColor(this.p.textSecondary)
        MemBadge({ text: originLabel(e.origin), badgeColor: this.p.accentSecondary, badgeId: `usage_event_origin_${i}` })
        Text(e.model.length > 0 ? e.model : '—')
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
        MemBadge({
          text: e.ok ? '成功' : ('失败' + (e.errorCode !== undefined ? ` · ${e.errorCode}` : '')),
          badgeColor: e.ok ? this.p.ok : this.p.err,
          badgeId: `usage_event_status_${i}`
        })
      }
      .width('100%')
      // 明细本身不带币种：汇总有统一币种时借它的符号，没有就只写数
      Text(eventDetail(e, this.currency() ?? ''))
        .fontSize(12)
        .fontColor(this.p.textSecondary)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(10)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .border({ width: { left: e.ok ? 0 : 3 }, color: { left: this.p.err } })
    .id(`usage_event_${i}`)
  }

  @Builder
  eventsFoot() {
    Row() {
      if (this.eventsLoading) {
        LoadingProgress()
          .width(24)
          .height(24)
          .id('usage_events_loading')
      } else if (this.eventsEnd && this.events.length === 0) {
        Text(this.failedOnly ? '没有失败的请求。' : '还没有请求记录。')
          .fontSize(12)
          .fontColor(this.p.textMuted)
          .id('usage_events_empty')
      } else if (this.eventsEnd) {
        Text('再往前没有了。')
          .fontSize(12)
          .fontColor(this.p.textMuted)
          .id('usage_events_end')
      } else {
        Button('取更早的')
          .fontSize(13)
          .height(32)
          .backgroundColor(this.p.surface2)
          .fontColor(this.p.textPrimary)
          .onClick(() => {
            this.loadMoreEvents();
          })
          .id('usage_events_more')
      }
    }
    .width('100%')
    .justifyContent(FlexAlign.Center)
    .padding({ top: 6, bottom: 16 })
  }

  build() {
    NavDestination() {
      List({ space: 10 }) {
        ListItem() {
          this.filters()
        }
        ListItem() {
          ErrorLine({
            text: this.error,
            onDismiss: () => {
              this.error = '';
            }
          })
        }
        ListItem() {
          if (!this.loaded) {
            Row() {
              LoadingProgress()
                .width(28)
                .height(28)
            }
            .width('100%')
            .justifyContent(FlexAlign.Center)
            .padding(16)
          } else {
            this.overviewCard()
          }
        }
        if (this.loaded && this.shownGroup === UsageGroupKind.Day && this.overview.totals.requests > 0) {
          ListItem() {
            this.chartCard()
          }
        }
        if (this.loaded) {
          ListItem() {
            this.rowsCard()
          }
        }
        ListItem() {
          this.eventsHead()
        }
        ForEach(this.events, (e: RequestEventInfo, i: number) => {
          ListItem() {
            this.eventRow(e, i)
          }
        }, (e: RequestEventInfo, i: number) => `${i}|${eventKey(e)}|${this.currency() ?? ''}`)
        ListItem() {
          this.eventsFoot()
        }
      }
      .width('100%')
      .height('100%')
      .padding({ left: 12, right: 12, top: 10 })
      .backgroundColor(this.p.surface0)
      .onReachEnd(() => {
        // 翻到底自动取下一页
        if (this.events.length > 0) {
          this.loadMoreEvents();
        }
      })
      .id('usage_page')
    }
    .title('用量与花费')
    .onReady((ctx: NavDestinationContext) => {
      this.stack = ctx.pathStack;
    })
    .onShown(() => {
      this.onPageShown();
    })
  }
}
