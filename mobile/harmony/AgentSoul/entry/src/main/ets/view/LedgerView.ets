// 底栏「记忆」：两个页签——账本（页签名就是账本名）和检索（ECHO，FFI 17；照安卓 MemoryScreen 的「检索」页签）。
// 账本页（照安卓 ui/ledger/LedgerPage.kt）：整页一个列表，依次是写一条（G08）、账本概况和按类型筛选（F10 / F14）、
// 关键字检索、各行（新的在上，「再往前翻」接着翻）。账本只追加、不能改；长文折叠，可以展开全文。
// 从界面写的算你本人的操作，promise 的人签由引擎置位；闸门（MO_NO_LEAD、PROMISE_HUMAN_REQUIRED …）都由引擎判，界面只把结果给人看。
// 门牌（引用、当前主导那一行）点开是门牌原文抽屉（view/echo/EchoOpenSheet.ets）。
// 引擎重启（engineGeneration 变了）：账本、会话都换了，整页重取。
import promptAction from '@ohos.promptAction';
import {
  EngineApi,
  LedgerDraftInput,
  LedgerFilter,
  LedgerRow,
  LedgerStatsInfo,
  SessionItem,
  describeError
} from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { DEFAULT_LEDGER_NAME, displayRef, ledgerTypeLabel } from '../common/Logic';
import { sessionTitle } from '../common/SessionTitles';
import { Palette, paletteFor } from '../common/Theme';
import { ErrorLine } from './Widgets';
import { BlindspotsView } from './ffi20/Ffi20Views';
import { HygieneView } from './ffi21/Ffi21Views';
import { EchoOpenSheet } from './echo/EchoOpenSheet';
import { EchoSearchView } from './echo/EchoSearchView';
import { LedgerStatsCard, emptyLedgerStats } from './ledger/LedgerStatsCard';
import { MemBadge, MemRefTag } from './ledger/MemWidgets';

/** 一种账本类型和一句说明。 */
interface LedgerTypeInfo {
  code: string;
  hint: string;
}

/**
 * 账本类型全集（同 soul-core ledger::TYPES 八种；顺序照安卓「写一条」的下拉，container 放最后）。
 * 说明照书房模板 authority/01-echo.md 的分类表。
 */
const LEDGER_TYPES: LedgerTypeInfo[] = [
  { code: 'fact', hint: '记已核实的事实、做过的决定' },
  { code: 'gain', hint: '记做对了、学到的，一句话加证据' },
  { code: 'loss', hint: '记做错了、丢掉的，一句话加证据' },
  { code: 'shelved', hint: '记想做但没做的事，写上原因（未结的活记这里）' },
  { code: 'persona', hint: '记关于性格、偏好、说话方式的自述' },
  { code: 'lead', hint: '记谁是当前主导（只能由人指定）' },
  { code: 'promise', hint: '记对别人做出的承诺（只有当前主导能写）' },
  { code: 'container', hint: '登记运行环境（设备、平台、版本）；首装时已经自动写过一条' }
];

/** 类型下拉的选项（显示「中文（代码）」）。 */
const TYPE_OPTIONS: SelectOption[] = LEDGER_TYPES.map((t: LedgerTypeInfo) => {
  const o: SelectOption = { value: `${ledgerTypeLabel(t.code)}（${t.code}）` };
  return o;
});

/** 写入者会话最多列这么多个（按最近活动排）。 */
const WRITER_SHOWN: number = 8;

/** 页签。 */
const TAB_LEDGER: number = 0;
const TAB_ECHO: number = 1;
/** 我不确定的事（K-14 盲区，FFI 20 §1.20 B）。 */
const TAB_BLIND: number = 2;
/** 整理记忆（K-15 可逆自净，FFI 21 §1.21 A）。 */
const TAB_HYGIENE: number = 3;

/** 第一段往前翻多少行：不筛选时正好是原来的「最近 100 行」。 */
const FIRST_WINDOW: number = 100;
/** 一段最多翻多少行（引擎 ledgerPage 的 limit 上限是 500）。 */
const MAX_WINDOW: number = 500;
/** 一页凑够这么多条就停。 */
const PAGE_ROWS: number = 100;
/** 一次最多往前翻这么多行：关键字很偏的时候不至于一口气把整本翻完，剩下的点「再往前翻」接着翻。 */
const MAX_SCAN_ROWS: number = 20000;
/** 检索框停手多久才去查。 */
const SEARCH_DEBOUNCE_MS: number = 400;

/** 往前翻出来的一页：行（新的在前）、下一次从哪一行（含）往前翻（0 = 翻完了）、这一行及以前不会再有符合条件的行。 */
interface ScanPage {
  rows: LedgerRow[];
  next: number;
  floor: number;
}

/** 界面上填的引用：只填行号就按门牌 `墨:<行号>` 写（和电脑端通用），别的原样交给引擎校验；空串 = 不引用（同安卓 refFromInput）。 */
export function refFromInput(raw: string): string | undefined {
  const s = raw.trim();
  if (s.length === 0) {
    return undefined;
  }
  if (/^[0-9]+$/.test(s)) {
    const n = s.replace(/^0+/, '');
    return `墨:${n.length > 0 ? n : '0'}`;
  }
  return s;
}

/** 「#行号 · 类型 · 时间」，同步进来的写「来自 <电脑名>（电脑端第 N 行）」，本人签的写「人签」。 */
function rowMeta(r: LedgerRow): string {
  let s = `#${r.rowId} · ${ledgerTypeLabel(r.entryType)} · ${r.t}`;
  if (r.imported) {
    s += ' · ' + (r.origin ?? '导入');
    if (r.legacyLine !== undefined) {
      s += `（电脑端第 ${r.legacyLine} 行）`;
    }
  }
  if (r.byUser) {
    s += ' · 人签';
  }
  return s;
}

/** 一行账本：长文先折 6 行，点「展开全文」看全部（不截断原文）。引用是能点的门牌。 */
@Component
struct LedgerRowView {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @Prop row: LedgerRow = {
    rowId: 0, t: '', entryType: '', text: '', byUser: false, imported: false
  };
  @Prop ledgerName: string = '';
  /** 这一行是当前主导。 */
  @Prop isLead: boolean = false;
  @State expanded: boolean = false;
  onOpenRef: (ptr: string) => void = (ptr: string) => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  long(): boolean {
    return this.row.text.length > 120 || this.row.text.split('\n').length > 6;
  }

  build() {
    Column({ space: 4 }) {
      Text(rowMeta(this.row))
        .fontSize(11)
        .fontColor(this.p.textMuted)
      if (this.isLead) {
        MemBadge({ text: '当前主导', badgeColor: this.p.accentPrimary, badgeId: `ledger_row_current_lead_${this.row.rowId}` })
      }
      Text(this.row.text)
        .fontSize(15)
        .fontColor(this.p.textPrimary)
        .maxLines(this.expanded ? 10000 : 6)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .copyOption(CopyOptions.LocalDevice)
      if (this.long()) {
        Text(this.expanded ? '收起' : '展开全文')
          .fontSize(12)
          .fontColor(this.p.accentPrimary)
          .onClick(() => {
            this.expanded = !this.expanded;
          })
          .id('expand_toggle')
      }
      if (this.row.ledgerRef !== undefined) {
        Row({ space: 4 }) {
          Text('引用：')
            .fontSize(11)
            .fontColor(this.p.textSecondary)
          MemRefTag({
            ptr: this.row.ledgerRef ?? '',
            label: displayRef(this.row.ledgerRef ?? '', this.ledgerName),
            tagId: `ledger_ref_${this.row.rowId}`,
            onOpen: (ptr: string) => {
              this.onOpenRef(ptr);
            }
          })
        }
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding({ top: 6, bottom: 6 })
    .id(`ledger_row_${this.row.rowId}`)
  }
}

@Component
export struct LedgerView {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** 只读级别（EngineBus.BUS_READ_ONLY_LEVEL_KEY，装饰器里写字面值）：1 账本只读、2 整体只读，都写不了账本。 */
  @StorageProp('busReadOnlyLevel') roLevel: number = 0;
  /** 引擎代数（EngineHolder.ENGINE_GENERATION_KEY）：变了整页重取。 */
  @StorageProp('engineGeneration') @Watch('onEngineGeneration') engineGen: number = 0;
  /**
   * 门牌抽屉里「到对话里看」：跳到对话页的这个会话（seq 是门牌指的那一帧）。由宿主（MainTabs）给；
   * 不给时抽屉里不出这个按钮。
   */
  onOpenSession: ((sessionId: string, seq: number) => void) | undefined = undefined;
  @State tab: number = TAB_LEDGER;
  @State rows: LedgerRow[] = [];
  @State total: number = 0;
  @State name: string = DEFAULT_LEDGER_NAME;
  @State error: string = '';
  @State loading: boolean = false;
  // —— 概况、筛选、翻页 ——
  @State stats: LedgerStatsInfo = emptyLedgerStats();
  @State statsLoaded: boolean = false;
  /** 按类型筛；空串 = 全部。 */
  @State filterType: string = '';
  /** 生效的关键字（去抖之后）；空串 = 不检索。 */
  @State keyword: string = '';
  /** 检索框里正在打的字。 */
  @State query: string = '';
  /** 往前还有多少行没翻（0 = 翻完了）。 */
  @State remaining: number = 0;
  /** 抽屉里打开的门牌；空串 = 没打开。 */
  @State openPtr: string = '';
  // —— 写一条 ——
  @State typeIndex: number = 0;
  @State draftText: string = '';
  @State draftRef: string = '';
  @State draftFeel: string = '';
  /** 能当写入者的会话（没归档的，最近活动的在前）。 */
  @State writers: SessionItem[] = [];
  @State writerId: string = '';
  @State pickingWriter: boolean = false;
  @State writing: boolean = false;
  @State formError: string = '';
  @State formNotice: string = '';
  /** 下一次往前翻从这一行（含）往前翻；0 = 翻完了。 */
  private cursor: number = 0;
  /** 这一行及以前不会再有符合条件的行（筛选时由第一次探查得出）。 */
  private floor: number = 0;
  /** 每重取一次列表加一：旧的翻页结果晚回来不拼进新条件的列表。 */
  private listSeq: number = 0;
  private debounceTimer: number = -1;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  get engine(): EngineApi {
    return getEngine();
  }

  aboutToAppear(): void {
    this.refresh();
  }

  aboutToDisappear(): void {
    this.cancelDebounce();
  }

  onEngineGeneration(): void {
    // 换了数据根：旧门牌可能已经不在了，关掉抽屉；账本、写入者都重取
    this.openPtr = '';
    this.error = '';
    this.formError = '';
    this.formNotice = '';
    this.refresh();
  }

  /** 账本名、统计、列表、写入者候选一起重取。 */
  async refresh(): Promise<void> {
    await this.reload();
    await this.loadWriters();
  }

  /** 当前的筛选条件；不筛选时是 undefined。 */
  currentFilter(): LedgerFilter | undefined {
    if (this.filterType.length === 0 && this.keyword.length === 0) {
      return undefined;
    }
    const f: LedgerFilter = {
      entryType: this.filterType.length > 0 ? this.filterType : undefined,
      keyword: this.keyword.length > 0 ? this.keyword : undefined
    };
    return f;
  }

  /** 统计和列表一起重取：总行数以统计为准，列表从最新一行往前翻第一页。 */
  async reload(): Promise<void> {
    this.listSeq += 1;
    const mine = this.listSeq;
    this.loading = true;
    try {
      const head = await this.engine.ledgerPage(0, 1);
      const st = await this.engine.ledgerStats();
      if (mine !== this.listSeq) {
        return;
      }
      this.name = head.name.length > 0 ? head.name : DEFAULT_LEDGER_NAME;
      this.stats = st;
      this.statsLoaded = true;
      this.total = st.total;
      const page = await this.firstPage(st.total);
      if (mine !== this.listSeq) {
        return;
      }
      this.rows = page.rows;
      this.cursor = page.next;
      this.floor = page.floor;
      this.remaining = page.next > page.floor ? page.next - page.floor : 0;
    } catch (e) {
      if (mine !== this.listSeq) {
        return;
      }
      // 筛选条件可能已经换了：旧条件下列出的行不能留着，免得和新条件的下一页拼在一起
      this.rows = [];
      this.cursor = 0;
      this.floor = 0;
      this.remaining = 0;
      this.error = describeError(e as Error);
    }
    this.loading = false;
  }

  /**
   * 第一页。筛选时先用 afterRow = 0 从头取一页符合条件的：hasMore 为 false 说明符合条件的全在这一页（筛选的常见情形），
   * 倒过来列就行；不止一页时从最新一行往前一段段翻，最早那条符合条件的行之前不用再翻。
   */
  async firstPage(total: number): Promise<ScanPage> {
    const f = this.currentFilter();
    if (f === undefined) {
      return this.scan(total, 0, undefined);
    }
    const probe = await this.engine.ledgerPage(0, PAGE_ROWS, f);
    if (probe.rows.length === 0) {
      const none: ScanPage = { rows: [], next: 0, floor: 0 };
      return none;
    }
    if (probe.hasMore === false) {
      const all = probe.rows.slice();
      all.sort((a: LedgerRow, b: LedgerRow) => b.rowId - a.rowId);
      const done: ScanPage = { rows: all, next: 0, floor: 0 };
      return done;
    }
    let oldest = probe.rows[0].rowId;
    for (const r of probe.rows) {
      oldest = Math.min(oldest, r.rowId);
    }
    return this.scan(total, oldest - 1, f);
  }

  /**
   * 从 start 这一行（含）往前一段一段地翻，凑够一页、翻到 floor、或者这一次翻的行数到了上限就停（同安卓 LedgerVm.scan）。
   * 每段用 afterRow = 这段的起点、limit = 这段的行数去查：一段里最多也就 limit 行，符合条件的都会全部给回来，一条不漏；
   * 超过这段终点的（上一段已经列过）丢掉。没有匹配的段会越翻越大，最大 500 行一段。不筛选时第一段就是最近 100 行。
   */
  async scan(start: number, floor: number, f: LedgerFilter | undefined): Promise<ScanPage> {
    const out: LedgerRow[] = [];
    let upto = start;
    let win = FIRST_WINDOW;
    let scanned = 0;
    while (upto > floor && out.length < PAGE_ROWS && scanned < MAX_SCAN_ROWS) {
      const from = Math.max(floor, upto > win ? upto - win : 0);
      const page = await this.engine.ledgerPage(from, upto - from, f);
      const end = upto;
      const got = page.rows.filter((r: LedgerRow) => r.rowId > from && r.rowId <= end);
      got.sort((a: LedgerRow, b: LedgerRow) => b.rowId - a.rowId);
      for (const r of got) {
        out.push(r);
      }
      scanned += upto - from;
      upto = from;
      win = Math.min(win * 2, MAX_WINDOW);
    }
    const p: ScanPage = { rows: out, next: upto > floor ? upto : 0, floor: floor };
    return p;
  }

  /** 接着往前翻一页。 */
  async loadOlder(): Promise<void> {
    if (this.cursor <= this.floor || this.loading) {
      return;
    }
    const mine = this.listSeq;
    this.loading = true;
    try {
      const page = await this.scan(this.cursor, this.floor, this.currentFilter());
      if (mine !== this.listSeq) {
        return;
      }
      this.rows = this.rows.concat(page.rows);
      this.cursor = page.next;
      this.remaining = page.next > page.floor ? page.next - page.floor : 0;
    } catch (e) {
      if (mine !== this.listSeq) {
        return;
      }
      this.error = describeError(e as Error);
    }
    this.loading = false;
  }

  /** 按类型筛选；空串 = 全部。 */
  setType(t: string): void {
    if (this.filterType === t) {
      return;
    }
    this.filterType = t;
    this.reload();
  }

  cancelDebounce(): void {
    if (this.debounceTimer >= 0) {
      clearTimeout(this.debounceTimer);
      this.debounceTimer = -1;
    }
  }

  /** 检索框改了：停手 400ms 才查；清空时马上回到不检索。 */
  scheduleKeyword(): void {
    this.cancelDebounce();
    if (this.query.trim().length === 0) {
      this.applyKeyword();
      return;
    }
    this.debounceTimer = setTimeout(() => {
      this.debounceTimer = -1;
      this.applyKeyword();
    }, SEARCH_DEBOUNCE_MS);
  }

  applyKeyword(): void {
    this.cancelDebounce();
    const k = this.query.trim();
    if (k === this.keyword) {
      return;
    }
    this.keyword = k;
    this.reload();
  }

  /** 列表上方一句话：在翻、没找到、按什么条件列出了几条、往前还剩多少。不筛选、有行时不占地方。 */
  headLine(): string {
    const conds: string[] = [];
    if (this.filterType.length > 0) {
      conds.push(`「${ledgerTypeLabel(this.filterType)}」`);
    }
    if (this.keyword.length > 0) {
      conds.push(`含「${this.keyword}」`);
    }
    const cond = conds.join('、');
    const active = conds.length > 0;
    if (this.loading && this.rows.length === 0) {
      return '读取中…';
    }
    if (!this.statsLoaded) {
      return '';
    }
    if (this.rows.length === 0 && active) {
      return this.remaining > 0 ? `筛选 ${cond}：往前翻了一段还没找到，可以接着往前翻` : `筛选 ${cond}：没找到`;
    }
    if (this.rows.length === 0) {
      return '账本还是空的';
    }
    if (active) {
      return `筛选 ${cond}：列出 ${this.rows.length} 条` +
        (this.remaining > 0 ? `（往前还有 ${this.remaining} 行没翻）` : '（已经翻到头了）');
    }
    return '';
  }

  /** 取会话列表当写入者候选；默认最近活动的那个（之前选过、还在的就不换）。 */
  async loadWriters(): Promise<void> {
    try {
      const all = await this.engine.listSessions();
      const live = all.filter((s: SessionItem) => !s.archived);
      live.sort((a: SessionItem, b: SessionItem) => b.updatedAt - a.updatedAt);
      this.writers = live;
      const keep = live.find((s: SessionItem) => s.id === this.writerId);
      this.writerId = keep !== undefined ? keep.id : (live.length > 0 ? live[0].id : '');
    } catch (e) {
      this.formError = describeError(e as Error);
    }
  }

  typeCode(): string {
    return LEDGER_TYPES[this.typeIndex].code;
  }

  writerTitle(): string {
    const s = this.writers.find((x: SessionItem) => x.id === this.writerId);
    return s !== undefined ? sessionTitle(s) : '';
  }

  /** 账本只读（含整体只读）时不能写。 */
  ledgerWritable(): boolean {
    return this.roLevel < 1;
  }

  canAppend(): boolean {
    return this.draftText.trim().length > 0 && this.writerId.length > 0 && !this.writing && this.ledgerWritable();
  }

  async append(): Promise<void> {
    const feel = this.draftFeel.trim();
    const draft: LedgerDraftInput = {
      entryType: this.typeCode(),
      text: this.draftText,
      ledgerRef: refFromInput(this.draftRef),
      feel: feel.length > 0 ? feel : undefined,
      sessionId: this.writerId
    };
    this.writing = true;
    this.formError = '';
    this.formNotice = '';
    try {
      const r = await this.engine.ledgerAppend(draft);
      // 写成功才清空；被闸门拦下时原文留着，改了再交
      this.draftText = '';
      this.draftRef = '';
      this.draftFeel = '';
      this.formNotice = `已写入第 ${r.rowId} 行（${ledgerTypeLabel(r.entryType)}）`;
      // 写了主导（lead）会换掉「谁是当前主导」，统计、写入者候选也一起重取
      await this.refresh();
    } catch (e) {
      this.formError = describeError(e as Error);
    }
    this.writing = false;
  }

  openSession(sessionId: string, seq: number): void {
    this.openPtr = '';
    const cb = this.onOpenSession;
    if (cb !== undefined) {
      cb(sessionId, seq);
    }
  }

  /** 检索抽屉里「到账本看」：切到账本页签（同安卓：列表还不会滚到指定行，提示一句）。 */
  showLedgerRow(row: number): void {
    this.tab = TAB_LEDGER;
    try {
      promptAction.showToast({ message: `已切到${this.name}，找第 ${row} 行`, duration: 2000 });
    } catch (e) {
      console.warn(`AgentSoul 提示出错：${(e as Error).message}`);
    }
  }

  @Builder
  form() {
    Column({ space: 8 }) {
      Row({ space: 8 }) {
        Text('写一条：')
          .fontSize(15)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
        Select(TYPE_OPTIONS)
          .selected(this.typeIndex)
          .value(`${ledgerTypeLabel(this.typeCode())}（${this.typeCode()}）`)
          .font({ size: 14 })
          .onSelect((index: number, value: string) => {
            this.typeIndex = index;
          })
          .id('ledger_type')
      }
      Text(LEDGER_TYPES[this.typeIndex].hint)
        .fontSize(12)
        .fontColor(this.p.textMuted)
        .id('ledger_type_hint')
      if (this.typeCode() === 'promise') {
        Text('承诺：从这里写算你本人签字。它必须由当前主导（lead）的会话写，否则闸门会拦下。')
          .fontSize(12)
          .fontColor(this.p.warn)
          .id('ledger_promise_hint')
      }
      if (this.typeCode() === 'lead') {
        Text('主导要写明「第 N 代」，并引用一行（下面填行号，如 1）。')
          .fontSize(12)
          .fontColor(this.p.warn)
          .id('ledger_lead_hint')
      }
      TextArea({ text: this.draftText, placeholder: '正文' })
        .height(96)
        .onChange((v: string) => {
          this.draftText = v;
        })
        .id('ledger_text')
      TextInput({ text: this.draftRef, placeholder: '引用（可选）：填行号，如 1；也可以填别的门牌，如 墨:12' })
        .onChange((v: string) => {
          this.draftRef = v;
        })
        .id('ledger_ref')
      if (refFromInput(this.draftRef) !== undefined) {
        Text('引用：' + displayRef(refFromInput(this.draftRef) as string, this.name))
          .fontSize(11)
          .fontColor(this.p.textSecondary)
      }
      TextInput({ text: this.draftFeel, placeholder: '感受（可空：这件事你有感觉就写，没有就不写）' })
        .onChange((v: string) => {
          this.draftFeel = v;
        })
        .id('ledger_feel')
      if (this.writers.length === 0) {
        Text('还没有会话：先去对话页开一个')
          .fontSize(12)
          .fontColor(this.p.warn)
          .id('ledger_writer_none')
      } else {
        Row({ space: 8 }) {
          Text(`写入者：会话「${this.writerTitle()}」的身份`)
            .fontSize(12)
            .fontColor(this.p.textSecondary)
            .layoutWeight(1)
            .id('ledger_writer')
          if (this.writers.length > 1) {
            Text(this.pickingWriter ? '收起' : '换一个')
              .fontSize(12)
              .fontColor(this.p.accentPrimary)
              .onClick(() => {
                this.pickingWriter = !this.pickingWriter;
              })
              .id('ledger_writer_change')
          }
        }
        .width('100%')
        if (this.pickingWriter) {
          Column({ space: 4 }) {
            ForEach(this.writers.slice(0, WRITER_SHOWN), (s: SessionItem) => {
              Text((s.id === this.writerId ? '● ' : '○ ') + sessionTitle(s))
                .fontSize(13)
                .fontColor(s.id === this.writerId ? this.p.accentPrimary : this.p.textPrimary)
                .padding({ top: 4, bottom: 4 })
                .width('100%')
                .onClick(() => {
                  this.writerId = s.id;
                  this.pickingWriter = false;
                })
                .id(`ledger_writer_${s.id}`)
            }, (s: SessionItem) => s.id)
          }
          .width('100%')
        }
      }
      if (!this.ledgerWritable()) {
        Text('账本现在只读，写不进去（原因看顶部横幅）')
          .fontSize(12)
          .fontColor(this.p.err)
          .id('ledger_readonly_note')
      }
      Button(this.writing ? '正在写…' : '追加')
        .fontSize(14)
        .height(36)
        .backgroundColor(this.p.accentPrimary)
        .fontColor(this.p.onAccent)
        .enabled(this.canAppend())
        .onClick(() => {
          this.append();
        })
        .id('ledger_append')
      ErrorLine({
        text: this.formError,
        onDismiss: () => {
          this.formError = '';
        }
      })
      if (this.formNotice.length > 0) {
        Text(this.formNotice)
          .fontSize(12)
          .fontColor(this.p.ok)
          .id('ledger_notice')
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .margin({ top: 6, bottom: 6 })
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .opacity(this.ledgerWritable() ? 1 : 0.6)
    .id('ledger_form')
  }

  /** 关键字检索框（正文、感受、引用、写入者，不分大小写），去抖之后才查。 */
  @Builder
  searchBox() {
    Row({ space: 8 }) {
      TextInput({ text: this.query, placeholder: '检索：正文、感受、引用、写入者，不分大小写' })
        .layoutWeight(1)
        .fontSize(14)
        .enterKeyType(EnterKeyType.Search)
        .onChange((v: string) => {
          this.query = v;
          this.scheduleKeyword();
        })
        .onSubmit(() => {
          this.applyKeyword();
        })
        .id('ledger_search')
      if (this.query.length > 0) {
        Text('清空')
          .fontSize(13)
          .fontColor(this.p.accentPrimary)
          .padding({ left: 4, right: 4, top: 6, bottom: 6 })
          .onClick(() => {
            this.query = '';
            this.applyKeyword();
          })
          .id('ledger_search_clear')
      }
    }
    .width('100%')
    .padding({ top: 2, bottom: 6 })
  }

  /** 账本页签的内容：标题、错误行、整页一个列表（写一条、概况与筛选、检索框、各行一起滚）。 */
  @Builder
  ledgerPane() {
    Column() {
      Row() {
        Text(`${this.name} · 共 ${this.total} 行 · 只追加、不能改`)
          .fontSize(15)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
          .id('ledger_title')
        Button('刷新')
          .fontSize(13)
          .height(30)
          .backgroundColor(this.p.surface2)
          .fontColor(this.p.textPrimary)
          .enabled(!this.loading)
          .onClick(() => {
            this.refresh();
          })
          .id('ledger_refresh')
      }
      .width('100%')
      .padding({ left: 12, right: 12, top: 10, bottom: 6 })

      ErrorLine({
        text: this.error,
        onDismiss: () => {
          this.error = '';
        }
      })
        .padding({ left: 12, right: 12 })

      List({ space: 2 }) {
        // 整页一个列表：写一条、概况、各行一起滚（小屏或键盘弹出时，列表不会被表单挤没；同安卓）
        ListItem() {
          this.form()
        }
        ListItem() {
          LedgerStatsCard({
            stats: this.stats,
            loaded: this.statsLoaded,
            ledgerName: this.name,
            filterType: this.filterType,
            onType: (t: string) => {
              this.setType(t);
            },
            onOpenRef: (ptr: string) => {
              this.openPtr = ptr;
            }
          })
        }
        ListItem() {
          this.searchBox()
        }
        if (this.headLine().length > 0) {
          ListItem() {
            Text(this.headLine())
              .fontSize(12)
              .fontColor(this.p.textMuted)
              .padding({ top: 4, bottom: 4 })
              .id('ledger_list_head')
          }
        }
        ForEach(this.rows, (r: LedgerRow) => {
          ListItem() {
            LedgerRowView({
              row: r,
              ledgerName: this.name,
              isLead: this.stats.currentLeadRow === r.rowId,
              onOpenRef: (ptr: string) => {
                this.openPtr = ptr;
              }
            })
          }
        }, (r: LedgerRow) => `${r.rowId}|${this.stats.currentLeadRow === r.rowId ? 1 : 0}`)
        if (this.remaining > 0) {
          ListItem() {
            Button(this.loading ? '正在翻…' : `再往前翻（还有 ${this.remaining} 行没翻）`)
              .fontSize(13)
              .height(34)
              .margin({ top: 6, bottom: 12 })
              .backgroundColor(this.p.surface2)
              .fontColor(this.p.textPrimary)
              .enabled(!this.loading)
              .onClick(() => {
                this.loadOlder();
              })
              .id('ledger_more')
          }
        }
      }
      .divider({ strokeWidth: 1, color: this.p.surface2 })
      .layoutWeight(1)
      .width('100%')
      .padding({ left: 12, right: 12 })
      .id('ledger_list')
    }
    .width('100%')
    .height('100%')
  }

  /** 页签头：账本（用账本名）和检索。 */
  @Builder
  tabHead(index: number, tabId: string) {
    Column() {
      Text(index === TAB_LEDGER ? this.name : (index === TAB_ECHO ? '检索' : (index === TAB_BLIND ? '盲区' : '整理')))
        .fontSize(15)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .fontColor(this.tab === index ? this.p.accentPrimary : this.p.textSecondary)
        .fontWeight(this.tab === index ? FontWeight.Medium : FontWeight.Normal)
        .padding({ top: 10, bottom: 8 })
      Divider()
        .strokeWidth(2)
        .color(this.tab === index ? this.p.accentPrimary : this.p.surface1)
    }
    .layoutWeight(1)
    .onClick(() => {
      this.tab = index;
    })
    .id(tabId)
  }

  /** 门牌原文抽屉（对话页子代理的 EchoOpenSheet）。有「到对话里看」的宿主才传 onOpenSession。 */
  @Builder
  sheet() {
    if (this.onOpenSession !== undefined) {
      EchoOpenSheet({
        pointer: this.openPtr,
        onClose: () => {
          this.openPtr = '';
        },
        onOpenSession: (sessionId: string, seq: number) => {
          this.openSession(sessionId, seq);
        }
      })
    } else {
      EchoOpenSheet({
        pointer: this.openPtr,
        onClose: () => {
          this.openPtr = '';
        }
      })
    }
  }

  build() {
    Stack({ alignContent: Alignment.Bottom }) {
      Column() {
        Row() {
          this.tabHead(TAB_LEDGER, 'tab_ledger')
          this.tabHead(TAB_ECHO, 'tab_echo')
          this.tabHead(TAB_BLIND, 'tab_blindspots')
          this.tabHead(TAB_HYGIENE, 'tab_hygiene')
        }
        .width('100%')
        .backgroundColor(this.p.surface1)

        // 两个页签都留着（切走再回来，检索条件和结果还在），用 visibility 切换
        Column() {
          this.ledgerPane()
        }
        .layoutWeight(1)
        .width('100%')
        .visibility(this.tab === TAB_LEDGER ? Visibility.Visible : Visibility.None)

        Column() {
          EchoSearchView({
            ledgerName: this.name,
            onOpenSession: this.onOpenSession,
            onOpenLedgerRow: (row: number) => {
              this.showLedgerRow(row);
            }
          })
        }
        .layoutWeight(1)
        .width('100%')
        .visibility(this.tab === TAB_ECHO ? Visibility.Visible : Visibility.None)

        // 盲区：切到这一页才建（每次进来重读一遍）
        if (this.tab === TAB_BLIND) {
          Column() {
            BlindspotsView({ ledgerName: this.name })
          }
          .layoutWeight(1)
          .width('100%')
        }

        // 整理：同样切到这一页才建
        if (this.tab === TAB_HYGIENE) {
          Column() {
            HygieneView()
          }
          .layoutWeight(1)
          .width('100%')
        }
      }
      .width('100%')
      .height('100%')

      if (this.openPtr.length > 0) {
        this.sheet()
      }
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.p.surface0)
  }
}
