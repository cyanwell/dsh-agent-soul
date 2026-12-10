// 底栏「记忆」：账本列表（最近 100 行，新的在上）。账本只追加、不能改；长文折叠，可以展开全文。
// 列表最上面是「写一条」（G08，照安卓 Pages.kt 的 LedgerScreen）：类型、正文、引用门牌、感受、写入者会话。
// 从界面写的算你本人的操作，promise 的人签由引擎置位；闸门（MO_NO_LEAD、PROMISE_HUMAN_REQUIRED …）都由引擎判，界面只把结果给人看。
import { EngineApi, LedgerDraftInput, LedgerRow, SessionItem, describeError } from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { DEFAULT_LEDGER_NAME, displayRef, ledgerTypeLabel } from '../common/Logic';
import { sessionTitle } from '../common/SessionTitles';
import { Palette, paletteFor } from '../common/Theme';
import { ErrorLine } from './Widgets';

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

/** 一行账本：长文先折 6 行，点「展开全文」看全部（不截断原文）。 */
@Component
struct LedgerRowView {
  @StorageProp('isDark') isDark: boolean = false;
  @Prop row: LedgerRow = {
    rowId: 0, t: '', entryType: '', text: '', byUser: false, imported: false
  };
  @Prop ledgerName: string = '';
  @State expanded: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  long(): boolean {
    return this.row.text.length > 120 || this.row.text.split('\n').length > 6;
  }

  build() {
    Column({ space: 4 }) {
      Text(rowMeta(this.row))
        .fontSize(11)
        .fontColor(this.p.textMuted)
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
        Text('引用：' + displayRef(this.row.ledgerRef as string, this.ledgerName))
          .fontSize(11)
          .fontColor(this.p.textSecondary)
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
  /** 只读级别（EngineBus.BUS_READ_ONLY_LEVEL_KEY，装饰器里写字面值）：1 账本只读、2 整体只读，都写不了账本。 */
  @StorageProp('busReadOnlyLevel') roLevel: number = 0;
  @State rows: LedgerRow[] = [];
  @State total: number = 0;
  @State name: string = DEFAULT_LEDGER_NAME;
  @State error: string = '';
  @State loading: boolean = false;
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
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  aboutToAppear(): void {
    this.refresh();
  }

  async refresh(): Promise<void> {
    this.loading = true;
    try {
      const head = await this.engine.ledgerPage(0, 1);
      this.total = head.total;
      this.name = head.name;
      const after = head.total > 100 ? head.total - 100 : 0;
      const page = await this.engine.ledgerPage(after, 100);
      this.rows = page.rows.slice().reverse();
    } catch (e) {
      this.error = describeError(e as Error);
    }
    await this.loadWriters();
    this.loading = false;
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
      await this.refresh();
    } catch (e) {
      this.formError = describeError(e as Error);
    }
    this.writing = false;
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

  build() {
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
          .onClick(() => {
            this.refresh();
          })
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
        // 整页一个列表：写一条、各行一起滚（小屏或键盘弹出时，列表不会被表单挤没；同安卓）
        ListItem() {
          this.form()
        }
        if (this.rows.length === 0 && !this.loading) {
          ListItem() {
            Text('账本还是空的')
              .fontSize(14)
              .fontColor(this.p.textMuted)
          }
        }
        ForEach(this.rows, (r: LedgerRow) => {
          ListItem() {
            LedgerRowView({ row: r, ledgerName: this.name })
          }
        }, (r: LedgerRow) => `${r.rowId}`)
      }
      .divider({ strokeWidth: 1, color: this.p.surface2 })
      .layoutWeight(1)
      .width('100%')
      .padding({ left: 12, right: 12 })
      .id('ledger_list')
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.p.surface0)
  }
}
