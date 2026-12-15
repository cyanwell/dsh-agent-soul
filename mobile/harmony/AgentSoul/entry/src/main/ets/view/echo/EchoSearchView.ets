// 记忆检索（ECHO，契约 §1.17 A；B02 / B04 / F11），照安卓 ui/echo/EchoSearch.kt、EchoText.kt。
// 查会话原文、账本、书房三个面：关键词；查哪几个面（不选 = 全部）；全部词都命中 / 部分命中也算；时间范围（本地日期 since / until）。
// 每条结果给片段（命中词高亮）、来源、时间、分值、是否归档、来源电脑（origin）；点开是门牌原文抽屉
// （view/echo/EchoOpenSheet.ets，对话页子代理建，签名见那边）。
// 空查询不发请求；日期先在本地查一遍格式，引擎报 Invalid 时写明是开始日期（since）还是结束日期（until）。
// 引擎重启（engineGeneration 变了）：关掉抽屉（旧门牌可能已经不在了），按上次的条件重查一遍。
import {
  ECHO_DEFAULT_LIMIT,
  ECHO_MAX_LIMIT,
  EchoHitItem,
  EchoWhyInfo,
  EchoQueryInput,
  EchoResultInfo,
  EchoSurfaceKind,
  EngineApi,
  EngineError,
  SearchModeKind,
  describeError
} from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';
import promptAction from '@ohos.promptAction';
import { DEFAULT_LEDGER_NAME, ledgerTypeLabel } from '../../common/Logic';
import { Palette, paletteFor } from '../../common/Theme';
import { mixColor } from '../Widgets';
import { MemBadge, MemChip } from '../ledger/MemWidgets';
import { daysAgo, fmtShortTime, isValidDay } from '../usage/UsageFormat';
import { EchoOpenSheet } from './EchoOpenSheet';
import {
  temporalWindowText,
  verdictText,
  whyChannels,
  whyFormula,
  whyMatchLine,
  whyMissed,
  whyTemporalReason
} from '../../common/chat/TimelineText';

const TRANSPARENT: string = '#00000000';

/** 三个面，按界面上的顺序。 */
const SURFACES: EchoSurfaceKind[] = [EchoSurfaceKind.Sessions, EchoSurfaceKind.Ledger, EchoSurfaceKind.Docs];

/** 面的中文名。 */
export function echoSurfaceLabel(s: EchoSurfaceKind): string {
  if (s === EchoSurfaceKind.Ledger) {
    return '账本';
  }
  if (s === EchoSurfaceKind.Docs) {
    return '书房';
  }
  return '会话';
}

/** 组件 id 里用的面名（同安卓 testTag echo_surface_<name>）。 */
function surfaceTag(s: EchoSurfaceKind): string {
  if (s === EchoSurfaceKind.Ledger) {
    return 'ledger';
  }
  if (s === EchoSurfaceKind.Docs) {
    return 'docs';
  }
  return 'sessions';
}

/** 面的颜色：会话用主强调色，账本用暖色（这里的主题没有单独的暖色，用警示色），书房用次强调色。 */
function surfaceColor(s: EchoSurfaceKind, p: Palette): string {
  if (s === EchoSurfaceKind.Ledger) {
    return p.warn;
  }
  if (s === EchoSurfaceKind.Docs) {
    return p.accentSecondary;
  }
  return p.accentPrimary;
}

/** 命中的类型：账本用账本类型的中文名，会话帧用帧类型的中文名；认不得的原样显示。 */
export function echoKindLabel(surface: EchoSurfaceKind, kind: string): string {
  if (surface === EchoSurfaceKind.Ledger) {
    return ledgerTypeLabel(kind);
  }
  if (kind === 'user') {
    return '你';
  }
  if (kind === 'assistant') {
    return '回复';
  }
  if (kind === 'summary') {
    return '摘要';
  }
  if (kind === 'tool_call') {
    return '工具调用';
  }
  if (kind === 'tool_result') {
    return '工具结果';
  }
  if (kind === 'event') {
    return '事件';
  }
  if (kind === 'error') {
    return '出错';
  }
  if (kind === 'doc') {
    return '书房';
  }
  return kind;
}

/** 书房门牌 `file:<路径>:<行>` 给人看：去掉开头的 `soul/`，带行号写「第 N 行」；不是书房门牌原样给。 */
function docTitle(ptr: string): string {
  const p = ptr.trim();
  if (!p.startsWith('file:')) {
    return ptr;
  }
  let rest = p.substring(5);
  let line = '';
  const cut = rest.lastIndexOf(':');
  if (cut > 0 && /^[0-9]+(-[0-9]+)?$/.test(rest.substring(cut + 1))) {
    line = rest.substring(cut + 1);
    rest = rest.substring(0, cut);
  }
  const path = rest.startsWith('soul/') ? rest.substring(5) : rest;
  return line.length > 0 ? `${path} 第 ${line} 行` : path;
}

/** 结果的来源：会话标题、账本第几行、书房文件。 */
/** 命中的内容面（FFI 20）：dialogue 不打标签，injection「系统注入」，secondhand_transcript「转录」，认不出的原样。 */
function contentClassLabel(c?: string): string | undefined {
  if (c === undefined || c === '' || c === 'dialogue') {
    return undefined;
  }
  if (c === 'injection') {
    return '系统注入';
  }
  if (c === 'secondhand_transcript') {
    return '转录';
  }
  return c;
}

/** 高亮用的词：有归因时用内核切的命中词（§1.19 B），否则用查询原文。 */
function hitQuery(h: EchoHitItem, query: string): string {
  const e = h.explain;
  if (e !== undefined && e.matchedTermList.length > 0) {
    return e.matchedTermList.join(' ');
  }
  return query;
}

function hitTitle(h: EchoHitItem, ledgerName: string): string {
  if (h.surface === EchoSurfaceKind.Ledger) {
    return h.row !== undefined ? `${ledgerName} 第 ${h.row} 行` : ledgerName;
  }
  if (h.surface === EchoSurfaceKind.Docs) {
    return docTitle(h.ptr);
  }
  const title = h.sessionTitle !== undefined ? h.sessionTitle.trim() : '';
  if (title.length > 0) {
    return title;
  }
  const sid = h.sessionId !== undefined ? h.sessionId : '';
  return sid.length > 0 ? `会话 ${sid.substring(Math.max(0, sid.length - 10))}` : '会话';
}

/** 第几帧、类型、时间（有的才写）。 */
function hitMeta(h: EchoHitItem): string {
  const parts: string[] = [];
  if (h.surface === EchoSurfaceKind.Sessions && h.seq !== undefined) {
    parts.push(`第 ${h.seq} 帧`);
  }
  if (h.surface !== EchoSurfaceKind.Docs && h.kind.trim().length > 0) {
    parts.push(echoKindLabel(h.surface, h.kind));
  }
  const t = fmtShortTime(h.t);
  if (t.length > 0) {
    parts.push(t);
  }
  return parts.join(' · ');
}

/** 片段里的一截：命中词（on）或普通文字。 */
interface HlPart {
  text: string;
  on: boolean;
}

/** 按空白和常见标点切词。 */
const TERM_SPLIT: RegExp = /[\s,.;:!?'"()\[\]{}<>|\/\\，。；：、！？“”‘’（）【】《》「」]+/;

function isCjkCode(c: number): boolean {
  return (c >= 0x2E80 && c <= 0x9FFF) || (c >= 0xF900 && c <= 0xFAFF) || (c >= 0xFF00 && c <= 0xFFEF);
}

function hasCjk(s: string): boolean {
  for (let i = 0; i < s.length; i++) {
    if (isCjkCode(s.charCodeAt(i))) {
      return true;
    }
  }
  return false;
}

/**
 * 在片段里把关键词标出来（同安卓 highlightSnippet）。按空白和标点切词，不分大小写；某个中文词整串没出现时，
 * 按两字一组补标（引擎就是两字一组算命中的，部分命中的结果里常常只有其中几组）。
 */
export function highlightParts(text: string, query: string): HlPart[] {
  const whole: HlPart = { text: text, on: false };
  if (text.length === 0) {
    return [whole];
  }
  const terms: string[] = [];
  for (const raw of query.split(TERM_SPLIT)) {
    const t = raw.trim().toLowerCase();
    if (t.length > 0 && !terms.includes(t) && terms.length < 12) {
      terms.push(t);
    }
  }
  const lower = text.toLowerCase();
  // 转小写后长度变了（极少数字符）就不标，免得标错位置
  if (terms.length === 0 || lower.length !== text.length) {
    return [whole];
  }
  const marks: boolean[] = [];
  for (let i = 0; i < text.length; i++) {
    marks.push(false);
  }
  const mark = (t: string): boolean => {
    let found = false;
    let at = lower.indexOf(t);
    while (at >= 0) {
      found = true;
      for (let k = at; k < Math.min(at + t.length, text.length); k++) {
        marks[k] = true;
      }
      at = lower.indexOf(t, at + t.length);
    }
    return found;
  };
  for (const t of terms) {
    if (!mark(t) && t.length >= 3 && hasCjk(t)) {
      for (let k = 0; k + 2 <= t.length; k++) {
        if (isCjkCode(t.charCodeAt(k)) && isCjkCode(t.charCodeAt(k + 1))) {
          mark(t.substring(k, k + 2));
        }
      }
    }
  }
  if (!marks.includes(true)) {
    return [whole];
  }
  const out: HlPart[] = [];
  let i = 0;
  while (i < text.length) {
    const on = marks[i];
    let j = i;
    while (j < text.length && marks[j] === on) {
      j++;
    }
    const part: HlPart = { text: text.substring(i, j), on: on };
    out.push(part);
    i = j;
  }
  return out;
}

/** 检索失败的说法：参数不对时点明是哪一项（since → 开始日期，until → 结束日期）。 */
function searchFailure(e: Error): string {
  if (e instanceof EngineError) {
    const ee = e as EngineError;
    if (ee.field === 'since') {
      return `开始日期（since）不对：${ee.message}。日期写成 YYYY-MM-DD，例如 ${daysAgo(6)}。`;
    }
    if (ee.field === 'until') {
      return `结束日期（until）不对：${ee.message}。日期写成 YYYY-MM-DD，例如 ${daysAgo(0)}。`;
    }
    if (ee.field === 'query') {
      return `检索词不对：${ee.message}`;
    }
    if (ee.field.length > 0) {
      return `检索条件不对（${ee.field}）：${ee.message}`;
    }
    return ee.message;
  }
  return describeError(e);
}

/** 发出去的一次检索：关键词、条件、条数。重试、换条件重查、多取一些都从它来。 */
class EchoRequest {
  text: string = '';
  /** 空 = 三个面都查。 */
  surfaces: EchoSurfaceKind[] = [];
  mode: SearchModeKind = SearchModeKind.All;
  /** 本地日期 YYYY-MM-DD；空串 = 不限。 */
  since: string = '';
  until: string = '';
  limit: number = ECHO_DEFAULT_LIMIT;
  /** 也查注入面 / 二手转录（FFI 20 §1.20 C），默认不查。 */
  includeInjected: boolean = false;
  includeTranscripts: boolean = false;

  copyWith(limit: number): EchoRequest {
    const r = new EchoRequest();
    r.text = this.text;
    r.surfaces = this.surfaces.slice();
    r.mode = this.mode;
    r.since = this.since;
    r.until = this.until;
    r.limit = limit;
    r.includeInjected = this.includeInjected;
    r.includeTranscripts = this.includeTranscripts;
    return r;
  }

  toQuery(): EchoQueryInput {
    const q: EchoQueryInput = {
      query: this.text,
      surfaces: this.surfaces.slice(),
      mode: this.mode,
      since: this.since.length > 0 ? this.since : undefined,
      until: this.until.length > 0 ? this.until : undefined,
      limit: this.limit,
      fresh: true,
      // 白盒归因（U-20，§1.19 B）：每条命中带上 explain，「为什么命中」抽屉用
      explain: true,
      includeInjected: this.includeInjected,
      includeTranscripts: this.includeTranscripts
    };
    return q;
  }
}

/** 时间范围快捷项：不限、最近 7 天、最近 30 天（都只填开始日期）；自己填的日期不属于这几项。 */
enum RangePreset {
  Any = 0,
  Week = 1,
  Month = 2,
  Custom = 3
}

/**
 * 记忆检索区。放在记忆页（LedgerView）的「检索」页签里，也可以单独放（自己铺满父容器，门牌抽屉盖在自己上面）。
 * ledgerName：账本名（账本命中写成「<账本名> 第 N 行」）。
 * onOpenSession：抽屉里「到对话里看」；不给（undefined）时抽屉里不出这个按钮。
 * onOpenLedgerRow：抽屉里「到账本看」；不给时不出这个按钮。
 */
@Component
export struct EchoSearchView {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** 引擎代数（EngineHolder.ENGINE_GENERATION_KEY，装饰器里写字面值）。 */
  @StorageProp('engineGeneration') @Watch('onEngineGeneration') engineGen: number = 0;
  @Prop ledgerName: string = DEFAULT_LEDGER_NAME;
  onOpenSession: ((sessionId: string, seq: number) => void) | undefined = undefined;
  /** 抽屉里「到账本看」（账本门牌）；不给时抽屉里不出这个按钮。 */
  onOpenLedgerRow: ((row: number) => void) | undefined = undefined;

  // —— 条件 ——
  @State text: string = '';
  @State surfaces: EchoSurfaceKind[] = [];
  @State mode: SearchModeKind = SearchModeKind.All;
  /** 也查注入面 / 二手转录（FFI 20 §1.20 C）。 */
  @State includeInjected: boolean = false;
  @State includeTranscripts: boolean = false;
  @State since: string = '';
  @State until: string = '';
  /** 本地查出来的日期错误（没发请求）。 */
  @State dateError: string = '';
  /** 标红哪一格日期：since / until / 空串。 */
  @State badField: string = '';

  // —— 结果 ——
  @State running: boolean = false;
  /** 最近发出的一次（有没有发过看 hasReq）。 */
  @State req: EchoRequest = new EchoRequest();
  @State hasReq: boolean = false;
  /** 当前列着的结果是哪一次检索查出来的。 */
  @State shown: EchoRequest = new EchoRequest();
  @State hasResult: boolean = false;
  @State hits: EchoHitItem[] = [];
  @State elapsedMs: number = 0;
  /** 失败时给人看的一句话；非空就显示失败卡。 */
  @State failure: string = '';
  /** 索引状态（来自最近一次检索结果）。 */
  @State hasIndexInfo: boolean = false;
  @State indexedUnits: number = 0;
  /** 白盒（U-20）：查询里解析出的时间窗、CRAG 裁决（这一版内核恒为 undefined）；空串不显示。 */
  @State temporalLine: string = '';
  @State verdictLine: string = '';
  @State verdictColor: string = '';
  /** 展开了归因抽屉的命中下标。 */
  @State whyOpen: number[] = [];
  @State indexUpdatedAt: string = '';
  /** 每出一次结果加一：列表 key 带上它，同一门牌换了关键词也重画高亮。 */
  @State resultSeq: number = 0;
  /** 抽屉里打开的门牌；空串 = 没打开。 */
  @State openPtr: string = '';
  /** 抽屉标题（结果的来源：会话标题、账本第几行、书房文件）。 */
  @State openTitle: string = '';
  /** 每发一次请求加一；结果回来时号码对不上就丢掉（只认最新发出的那一次）。 */
  private seq: number = 0;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  get engine(): EngineApi {
    return getEngine();
  }

  onEngineGeneration(): void {
    // 换了数据根：旧门牌可能已经不在了，关掉抽屉，按原条件重查
    this.closeSheet();
    if (this.hasReq) {
      this.launch(this.req);
    }
  }

  rangePreset(): RangePreset {
    if (this.since.length === 0 && this.until.length === 0) {
      return RangePreset.Any;
    }
    if (this.until.length === 0 && this.since === daysAgo(6)) {
      return RangePreset.Week;
    }
    if (this.until.length === 0 && this.since === daysAgo(29)) {
      return RangePreset.Month;
    }
    return RangePreset.Custom;
  }

  /** 按现在的条件拼一次检索；日期不对时在本地拦下（标红那一格），返回 null。 */
  buildRequest(text: string, limit: number): EchoRequest | null {
    const since = this.since.trim();
    const until = this.until.trim();
    this.dateError = '';
    this.badField = '';
    if (since.length > 0 && !isValidDay(since)) {
      this.dateError = `开始日期（since）要写成 YYYY-MM-DD，例如 ${daysAgo(6)}；现在是「${since}」`;
      this.badField = 'since';
      return null;
    }
    if (until.length > 0 && !isValidDay(until)) {
      this.dateError = `结束日期（until）要写成 YYYY-MM-DD，例如 ${daysAgo(0)}；现在是「${until}」`;
      this.badField = 'until';
      return null;
    }
    if (since.length > 0 && until.length > 0 && until < since) {
      this.dateError = `结束日期（until）${until} 早于开始日期（since）${since}，这样什么都查不到`;
      this.badField = 'until';
      return null;
    }
    const r = new EchoRequest();
    r.text = text;
    r.surfaces = SURFACES.filter((s: EchoSurfaceKind) => this.surfaces.includes(s));
    r.mode = this.mode;
    r.since = since;
    r.until = until;
    r.limit = limit;
    r.includeInjected = this.includeInjected;
    r.includeTranscripts = this.includeTranscripts;
    return r;
  }

  /** 用输入框里的字查；空的不发请求。 */
  search(): void {
    const q = this.text.trim();
    if (q.length === 0) {
      return;
    }
    const r = this.buildRequest(q, ECHO_DEFAULT_LIMIT);
    if (r !== null) {
      this.launch(r);
    }
  }

  /** 改了条件：已经查过的话，用上次的关键词按新条件重查。 */
  rerun(): void {
    if (!this.hasReq) {
      return;
    }
    const r = this.buildRequest(this.req.text, ECHO_DEFAULT_LIMIT);
    if (r !== null) {
      this.launch(r);
    }
  }

  /** 「别再用这条」（FFI 21 §1.21 A）：手动隔离这个门牌，原话不删，记忆页「整理」里能恢复；隔离完按原条件重查。 */
  confirmQuarantine(ptr: string): void {
    AlertDialog.show({
      title: '别再用这条？',
      message: '以后检索、主动想起、模型查资料都不再用它；原话一个字不删，在记忆页「整理」里随时能恢复。',
      autoCancel: true,
      primaryButton: {
        value: '算了',
        action: () => {
        }
      },
      secondaryButton: {
        value: '别再用',
        action: () => {
          this.quarantine(ptr);
        }
      }
    });
  }

  async quarantine(ptr: string): Promise<void> {
    try {
      const n = await this.engine.hygieneQuarantine([ptr]);
      promptAction.showToast({ message: n > 0 ? '以后不再用这条了，可以在「整理」里恢复' : '这条已经隔离过了' });
    } catch (e) {
      promptAction.showToast({ message: describeError(e as Error) });
    }
    this.retry();
  }

  retry(): void {
    if (this.hasReq) {
      this.launch(this.req);
    }
  }

  /** 结果条数到顶时多取一些（最多 200 条）。 */
  more(): void {
    if (this.hasReq) {
      this.launch(this.req.copyWith(ECHO_MAX_LIMIT));
    }
  }

  async launch(r: EchoRequest): Promise<void> {
    this.seq += 1;
    const mine = this.seq;
    this.req = r;
    this.hasReq = true;
    this.running = true;
    this.failure = '';
    const started = Date.now();
    try {
      const res: EchoResultInfo = await this.engine.echoSearch(r.toQuery());
      if (mine !== this.seq) {
        return;
      }
      this.hits = res.hits;
      this.whyOpen = [];
      const tw = res.temporal;
      this.temporalLine = tw !== undefined ? (temporalWindowText(tw.startMs, tw.endMs, tw.phrases) ?? '') : '';
      const vt = verdictText(res.verdict);
      this.verdictLine = vt !== undefined ? (`裁决：${vt}` + (res.verdictReason !== undefined ? `：${res.verdictReason}` : '')) : '';
      this.verdictColor = res.verdict === 'correct' ? this.p.ok : (res.verdict === 'incorrect' ? this.p.err : this.p.warn);
      this.indexedUnits = res.indexedUnits;
      this.indexUpdatedAt = res.indexUpdatedAt !== undefined ? res.indexUpdatedAt : '';
      this.hasIndexInfo = true;
      this.elapsedMs = Date.now() - started;
      this.shown = r;
      this.hasResult = true;
      this.resultSeq += 1;
    } catch (e) {
      if (mine !== this.seq) {
        return;
      }
      const err = e as Error;
      this.failure = searchFailure(err);
      if (err instanceof EngineError) {
        const f = (err as EngineError).field;
        if (f === 'since' || f === 'until') {
          this.badField = f;
        }
      }
      this.hits = [];
      this.hasResult = false;
    }
    this.running = false;
  }

  toggleSurface(s: EchoSurfaceKind): void {
    const now = this.surfaces.includes(s) ?
      this.surfaces.filter((x: EchoSurfaceKind) => x !== s) : this.surfaces.concat([s]);
    // 三个都选上等于全部
    this.surfaces = now.length === SURFACES.length ? [] : now;
    this.rerun();
  }

  setRange(r: RangePreset): void {
    if (r === RangePreset.Any) {
      this.since = '';
    } else if (r === RangePreset.Week) {
      this.since = daysAgo(6);
    } else if (r === RangePreset.Month) {
      this.since = daysAgo(29);
    }
    this.until = '';
    this.rerun();
  }

  closeSheet(): void {
    this.openPtr = '';
    this.openTitle = '';
  }

  openSession(sessionId: string, seq: number): void {
    this.closeSheet();
    const cb = this.onOpenSession;
    if (cb !== undefined) {
      cb(sessionId, seq);
    }
  }

  openLedgerRow(row: number): void {
    this.closeSheet();
    const cb = this.onOpenLedgerRow;
    if (cb !== undefined) {
      cb(row);
    }
  }

  /** 空结果时能不能建议「改成部分命中」：全部词命中、而且不止两个字（中文按两字一组算词）。 */
  canTryAny(): boolean {
    return this.shown.mode === SearchModeKind.All && this.shown.text.replace(/\s/g, '').length > 2;
  }

  indexLine(): string {
    if (!this.hasIndexInfo) {
      return '索引状态：检索一次后显示';
    }
    if (this.indexedUnits === 0) {
      return '索引还是空的';
    }
    const at = fmtShortTime(this.indexUpdatedAt);
    return `索引 ${this.indexedUnits} 条` + (at.length > 0 ? `（更新于 ${at}）` : '（还没提交过）');
  }

  statsLine(): string {
    const n = this.hits.length;
    const capped = n >= this.shown.limit;
    return `命中 ${n} 条` + (capped ? `（只取了前 ${this.shown.limit} 条）` : '') + ` · 用时 ${this.elapsedMs} 毫秒`;
  }

  showMore(): boolean {
    return this.hasResult && !this.running && this.hits.length > 0 && this.hits.length >= this.shown.limit &&
      this.shown.limit < ECHO_MAX_LIMIT;
  }

  @Builder
  caption(text: string) {
    Text(text)
      .fontSize(12)
      .fontColor(this.p.textMuted)
      .margin({ top: 4 })
  }

  @Builder
  form() {
    Column({ space: 6 }) {
      Row({ space: 8 }) {
        TextInput({ text: this.text, placeholder: '查会话、账本、书房里说过的话' })
          .layoutWeight(1)
          .enterKeyType(EnterKeyType.Search)
          .onChange((v: string) => {
            this.text = v;
          })
          .onSubmit(() => {
            this.search();
          })
          .id('echo_query')
        Button('检索')
          .fontSize(14)
          .height(36)
          .backgroundColor(this.p.accentPrimary)
          .fontColor(this.p.onAccent)
          .enabled(this.text.trim().length > 0)
          .onClick(() => {
            this.search();
          })
          .id('echo_search')
      }
      .width('100%')

      this.caption('查哪里（不选就是全部）')
      Flex({ wrap: FlexWrap.Wrap }) {
        MemChip({
          label: '全部',
          selected: this.surfaces.length === 0,
          chipId: 'echo_surface_all',
          onTap: () => {
            this.surfaces = [];
            this.rerun();
          }
        })
        ForEach(SURFACES, (s: EchoSurfaceKind) => {
          MemChip({
            label: echoSurfaceLabel(s),
            selected: this.surfaces.includes(s),
            chipId: `echo_surface_${surfaceTag(s)}`,
            onTap: () => {
              this.toggleSurface(s);
            }
          })
        }, (s: EchoSurfaceKind) => `${surfaceTag(s)}|${this.surfaces.includes(s) ? 1 : 0}`)
      }
      .width('100%')

      this.caption('怎么算命中')
      Flex({ wrap: FlexWrap.Wrap }) {
        MemChip({
          label: '每个词都要中',
          selected: this.mode === SearchModeKind.All,
          chipId: 'echo_mode_all',
          onTap: () => {
            this.mode = SearchModeKind.All;
            this.rerun();
          }
        })
        MemChip({
          label: '部分命中也算',
          selected: this.mode === SearchModeKind.Any,
          chipId: 'echo_mode_any',
          onTap: () => {
            this.mode = SearchModeKind.Any;
            this.rerun();
          }
        })
      }
      .width('100%')

      // 内容面（FFI 20 §1.20 C）：默认屏蔽注入块和二手转录，免得检索被系统文字、别处转来的聊天淹没
      this.caption('也查这些')
      Flex({ wrap: FlexWrap.Wrap }) {
        MemChip({
          label: '系统注入',
          selected: this.includeInjected,
          chipId: 'echo_include_injected',
          onTap: () => {
            this.includeInjected = !this.includeInjected;
            this.rerun();
          }
        })
        MemChip({
          label: '二手转录',
          selected: this.includeTranscripts,
          chipId: 'echo_include_transcripts',
          onTap: () => {
            this.includeTranscripts = !this.includeTranscripts;
            this.rerun();
          }
        })
      }
      .width('100%')

      this.caption('时间（本地日期，含首尾两天）')
      Flex({ wrap: FlexWrap.Wrap }) {
        MemChip({
          label: '不限时间',
          selected: this.rangePreset() === RangePreset.Any,
          chipId: 'echo_range_any',
          onTap: () => {
            this.setRange(RangePreset.Any);
          }
        })
        MemChip({
          label: '最近 7 天',
          selected: this.rangePreset() === RangePreset.Week,
          chipId: 'echo_range_week',
          onTap: () => {
            this.setRange(RangePreset.Week);
          }
        })
        MemChip({
          label: '最近 30 天',
          selected: this.rangePreset() === RangePreset.Month,
          chipId: 'echo_range_month',
          onTap: () => {
            this.setRange(RangePreset.Month);
          }
        })
      }
      .width('100%')
      Row({ space: 8 }) {
        TextInput({ text: this.since, placeholder: '从 YYYY-MM-DD' })
          .layoutWeight(1)
          .fontSize(14)
          .border({ width: this.badField === 'since' ? 1 : 0, color: this.p.err, radius: 8 })
          .onChange((v: string) => {
            this.since = v;
            if (this.badField === 'since') {
              this.badField = '';
              this.dateError = '';
            }
          })
          .onSubmit(() => {
            this.rerun();
          })
          .id('echo_since')
        Text('至')
          .fontSize(13)
          .fontColor(this.p.textMuted)
        TextInput({ text: this.until, placeholder: '到 YYYY-MM-DD' })
          .layoutWeight(1)
          .fontSize(14)
          .border({ width: this.badField === 'until' ? 1 : 0, color: this.p.err, radius: 8 })
          .onChange((v: string) => {
            this.until = v;
            if (this.badField === 'until') {
              this.badField = '';
              this.dateError = '';
            }
          })
          .onSubmit(() => {
            this.rerun();
          })
          .id('echo_until')
      }
      .width('100%')
      if (this.dateError.length > 0) {
        Text(this.dateError)
          .fontSize(12)
          .fontColor(this.p.err)
          .id('echo_date_error')
      }
      if (this.rangePreset() !== RangePreset.Any) {
        Text('书房里的文件没有时间，不受时间范围影响。改了日期再点「检索」。')
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('echo_form')
  }

  /** 检索中 / 失败卡 / 命中数 / 说明。 */
  @Builder
  status() {
    Column({ space: 6 }) {
      if (this.failure.length > 0) {
        Column({ space: 6 }) {
          Text('没查成')
            .fontSize(15)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.p.err)
          Text(this.failure)
            .fontSize(14)
            .fontColor(this.p.textPrimary)
            .id('echo_failure_text')
          Text('账本和会话原文都没动，重试不会写任何东西。')
            .fontSize(12)
            .fontColor(this.p.textMuted)
          Button('重试')
            .fontSize(13)
            .height(30)
            .backgroundColor(this.p.surface2)
            .fontColor(this.p.textPrimary)
            .enabled(!this.running)
            .onClick(() => {
              this.retry();
            })
            .id('echo_retry')
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
        .padding(12)
        .backgroundColor(mixColor(this.p.surface1, this.p.err, this.p.isLight ? 0.08 : 0.12))
        .borderRadius(this.p.cardRadius)
        .id('echo_failure')
      } else if (this.running) {
        Row({ space: 8 }) {
          LoadingProgress()
            .width(18)
            .height(18)
          Text(`正在查「${this.req.text}」…`)
            .fontSize(12)
            .fontColor(this.p.textMuted)
        }
        .id('echo_running')
      } else if (this.hasResult) {
        Text(this.statsLine())
          .fontSize(12)
          .fontColor(this.p.textMuted)
          .id('echo_stats')
        if (this.temporalLine.length > 0) {
          Text(this.temporalLine)
            .fontSize(12)
            .fontColor(this.p.accentSecondary)
            .id('echo_temporal')
        }
        if (this.verdictLine.length > 0) {
          Text(this.verdictLine)
            .fontSize(12)
            .fontColor(this.verdictColor)
            .id('echo_verdict')
        }
      } else {
        Column({ space: 4 }) {
          Text('输入几个关键词，查会话原文、账本和书房。点结果能看门牌指的原文和前后文。')
            .fontSize(14)
            .fontColor(this.p.textPrimary)
          Text('「每个词都要中」只要每个词都出现的；「部分命中也算」会把沾边的也找出来，结果更多但更杂。')
            .fontSize(12)
            .fontColor(this.p.textMuted)
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
        .padding(12)
        .backgroundColor(this.p.surface1)
        .borderRadius(this.p.cardRadius)
        .id('echo_intro')
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  /** 空结果：说清楚可能的原因，给能直接点的放宽办法。 */
  @Builder
  emptyCard() {
    Column({ space: 6 }) {
      Text(`没找到「${this.shown.text}」`)
        .fontSize(15)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      Text('可以换个说法，或者只留一两个最关键的词（中文至少两个字）。')
        .fontSize(13)
        .fontColor(this.p.textSecondary)
      if (this.indexedUnits === 0) {
        Text('索引里还没有内容：刚装好或刚还原时，要等引擎把会话和账本收进索引。最新的几句对话不进索引也能查到。')
          .fontSize(12)
          .fontColor(this.p.textMuted)
      }
      Flex({ wrap: FlexWrap.Wrap }) {
        if (this.canTryAny()) {
          MemChip({
            label: '改成部分命中',
            chipId: 'echo_try_any',
            onTap: () => {
              this.mode = SearchModeKind.Any;
              this.rerun();
            }
          })
        }
        if (this.shown.since.length > 0 || this.shown.until.length > 0) {
          MemChip({
            label: '不限时间',
            chipId: 'echo_widen_range',
            onTap: () => {
              this.setRange(RangePreset.Any);
            }
          })
        }
        if (this.shown.surfaces.length > 0) {
          MemChip({
            label: '三个面都查',
            chipId: 'echo_all_surfaces',
            onTap: () => {
              this.surfaces = [];
              this.rerun();
            }
          })
        }
      }
      .width('100%')
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('echo_empty')
  }

  /** 白盒归因抽屉：名次和匹配方式、命中的词和没中的个数、分数算式、时间加分的原因、检索路数。 */
  @Builder
  explainDrawer(e: EchoWhyInfo, score: number, color: string, i: number) {
    Column({ space: 4 }) {
      Text(`第 ${e.rank} 名 · ${whyMatchLine(e.matchKind, e.matchedTerms, e.totalTerms)}`)
        .fontSize(12)
        .fontColor(this.p.textPrimary)
      if (e.matchedTermList.length > 0) {
        Flex({ wrap: FlexWrap.Wrap }) {
          ForEach(e.matchedTermList, (term: string, k: number) => {
            MemBadge({ text: term, badgeColor: this.p.ok, badgeId: `echo_term_${i}_${k}` })
          }, (term: string, k: number) => `${k}|${term}`)
          if (whyMissed(e.matchedTerms, e.totalTerms) > 0) {
            MemBadge({ text: `没中 ${whyMissed(e.matchedTerms, e.totalTerms)} 个`, badgeColor: this.p.textMuted, badgeId: `echo_missed_${i}` })
          }
        }
        .width('100%')
      }
      Text(whyFormula(e.lexicalScore, e.temporalBoost, score))
        .fontSize(12)
        .fontFamily('monospace')
        .fontColor(this.p.textSecondary)
        .id(`echo_formula_${i}`)
      if (whyTemporalReason(e.temporalReason) !== undefined) {
        Text(`时间：${whyTemporalReason(e.temporalReason)}`)
          .fontSize(12)
          .fontColor(this.p.textSecondary)
      }
      Text(`检索路数：${whyChannels(e.channels)}（手机只有词面一路，没有向量和精排）`)
        .fontSize(11)
        .fontColor(this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(8)
    .borderRadius(8)
    .backgroundColor(mixColor(this.p.surface1, color, this.p.isLight ? 0.06 : 0.10))
    .id(`echo_explain_${i}`)
  }

  /** 一条命中：面、来源、分值；第几帧、类型、时间；片段（命中词高亮）；归档、来源电脑。点开看原文。 */
  @Builder
  hitCard(h: EchoHitItem, i: number) {
    Column({ space: 4 }) {
      Row({ space: 6 }) {
        MemBadge({ text: echoSurfaceLabel(h.surface), badgeColor: surfaceColor(h.surface, this.p), badgeId: `echo_hit_surface_${i}` })
        Text(hitTitle(h, this.ledgerName))
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
        Text(`分值 ${h.score.toFixed(2)}`)
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }
      .width('100%')
      if (hitMeta(h).length > 0) {
        Text(hitMeta(h))
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }
      Text() {
        // 有归因时按内核切的词高亮（§1.19 B：不要自己再切一遍）
        ForEach(highlightParts(h.snippet, hitQuery(h, this.shown.text)), (s: HlPart) => {
          Span(s.text)
            .fontColor(s.on ? this.p.textPrimary : this.p.textSecondary)
            .fontWeight(s.on ? FontWeight.Bold : FontWeight.Normal)
            .textBackgroundStyle({
              color: s.on ? mixColor(this.p.surface1, surfaceColor(h.surface, this.p), this.p.isLight ? 0.22 : 0.30) :
                TRANSPARENT,
              radius: 2
            })
        }, (s: HlPart, k: number) => `${k}|${s.on ? 1 : 0}|${s.text}`)
      }
      .fontSize(14)
      .lineHeight(21)
      .maxLines(6)
      .textOverflow({ overflow: TextOverflow.Ellipsis })
      .width('100%')
      if (h.archived || h.origin !== undefined || contentClassLabel(h.contentClass) !== undefined) {
        Flex({ wrap: FlexWrap.Wrap }) {
          if (h.archived) {
            MemBadge({ text: '已归档', badgeColor: this.p.warn, badgeId: `echo_hit_archived_${i}` })
          }
          if (h.origin !== undefined) {
            MemBadge({ text: h.origin ?? '', badgeColor: this.p.info, badgeId: `echo_hit_origin_${i}` })
          }
          // 内容面（FFI 20）：开了「也查这些」才会出现
          if (contentClassLabel(h.contentClass) !== undefined) {
            MemBadge({ text: contentClassLabel(h.contentClass) ?? '', badgeColor: this.p.info, badgeId: `echo_class_${i}` })
          }
        }
        .width('100%')
      }
      // 白盒归因抽屉（U-20）：为什么命中、各项分数怎么加出来的
      if (h.explain !== undefined) {
        Text(this.whyOpen.includes(i) ? '收起归因' : '为什么命中')
          .fontSize(12)
          .fontColor(this.p.accentPrimary)
          .padding({ top: 2, bottom: 2 })
          .onClick(() => {
            this.whyOpen = this.whyOpen.includes(i) ? this.whyOpen.filter((x: number) => x !== i) : this.whyOpen.concat([i]);
          })
          .id(`echo_why_${i}`)
        if (this.whyOpen.includes(i)) {
          this.explainDrawer(h.explain as EchoWhyInfo, h.score, surfaceColor(h.surface, this.p), i)
        }
      }
      // 书房的文档不归记忆隔离管
      if (h.surface !== EchoSurfaceKind.Docs) {
        Text('别再用这条')
          .fontSize(12)
          .fontColor(this.p.textMuted)
          .padding({ top: 2, bottom: 2 })
          .onClick(() => {
            this.confirmQuarantine(h.ptr);
          })
          .id(`echo_quarantine_${i}`)
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .border({
      width: { left: 3 },
      color: { left: h.archived ? this.p.textMuted : surfaceColor(h.surface, this.p) }
    })
    .onClick(() => {
      this.openTitle = hitTitle(h, this.ledgerName);
      this.openPtr = h.ptr;
    })
    .id(`echo_hit_${i}`)
  }

  /**
   * 门牌原文抽屉（对话页子代理的 EchoOpenSheet，自绘盖层，放在最外层 Stack 里）。
   * 宿主给了「到对话里看」「到账本看」才传对应的回调（抽屉按有没有回调决定出不出按钮）。
   */
  @Builder
  sheet() {
    if (this.onOpenSession !== undefined && this.onOpenLedgerRow !== undefined) {
      EchoOpenSheet({
        pointer: this.openPtr,
        title: this.openTitle,
        onClose: () => {
          this.closeSheet();
        },
        onOpenSession: (sessionId: string, seq: number) => {
          this.openSession(sessionId, seq);
        },
        onOpenLedgerRow: (row: number) => {
          this.openLedgerRow(row);
        }
      })
    } else if (this.onOpenSession !== undefined) {
      EchoOpenSheet({
        pointer: this.openPtr,
        title: this.openTitle,
        onClose: () => {
          this.closeSheet();
        },
        onOpenSession: (sessionId: string, seq: number) => {
          this.openSession(sessionId, seq);
        }
      })
    } else if (this.onOpenLedgerRow !== undefined) {
      EchoOpenSheet({
        pointer: this.openPtr,
        title: this.openTitle,
        onClose: () => {
          this.closeSheet();
        },
        onOpenLedgerRow: (row: number) => {
          this.openLedgerRow(row);
        }
      })
    } else {
      EchoOpenSheet({
        pointer: this.openPtr,
        title: this.openTitle,
        onClose: () => {
          this.closeSheet();
        }
      })
    }
  }

  build() {
    Stack({ alignContent: Alignment.Bottom }) {
      List({ space: 10 }) {
        // 顶上一行：索引状态（检索单元数、最后提交时间；来自最近一次检索的结果）
        ListItem() {
          Row({ space: 6 }) {
            Text('●')
              .fontSize(9)
              .fontColor(this.hasIndexInfo && this.indexedUnits > 0 ? this.p.ok : this.p.textMuted)
            Text(this.indexLine())
              .fontSize(12)
              .fontColor(this.p.textMuted)
              .layoutWeight(1)
          }
          .width('100%')
          .id('echo_index')
        }
        ListItem() {
          this.form()
        }
        ListItem() {
          this.status()
        }
        if (this.hasResult && !this.running && this.failure.length === 0 && this.hits.length === 0) {
          ListItem() {
            this.emptyCard()
          }
        }
        ForEach(this.hits, (h: EchoHitItem, i: number) => {
          ListItem() {
            this.hitCard(h, i)
          }
        }, (h: EchoHitItem, i: number) => `${this.resultSeq}|${i}|${h.ptr}`)
        if (this.showMore()) {
          ListItem() {
            Button(`只取了前 ${this.shown.limit} 条 · 多取一些（最多 ${ECHO_MAX_LIMIT} 条）`)
              .fontSize(13)
              .height(34)
              .width('100%')
              .backgroundColor(this.p.surface2)
              .fontColor(this.p.textPrimary)
              .onClick(() => {
                this.more();
              })
              .id('echo_more')
          }
        }
      }
      .width('100%')
      .height('100%')
      .padding({ left: 12, right: 12, top: 10, bottom: 10 })
      .id('echo_page')

      if (this.openPtr.length > 0) {
        this.sheet()
      }
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.p.surface0)
  }
}
