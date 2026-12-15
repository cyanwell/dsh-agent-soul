// 门牌原文抽屉（FFI 17 echoOpen，契约 §1.17 A；照安卓 ui/echo/EchoOpenSheet.kt）。
// 给一个门牌，从底部弹出它指的原文和前后文：按段显示，门牌指的那段高亮；内容被截断、会话在归档里时给提示；
// 打不开时说人话（门牌不对、东西不在了不给重试，别的能「重试」）。
// 操作：复制门牌、复制这段正文、前后多看一些（3 → 10 → 20）、到对话里看（会话门牌，给了 onOpenSession 才有）、
// 到账本看（墨: 门牌，给了 onOpenLedgerRow 才有）。引擎重启（engineGeneration 变了）时正开着的门牌重取一次。
//
// 怎么用（自绘的盖层，不用 bindSheet）：调用方在自己最外层的 Stack 里按条件放它，关掉时把条件清掉——
//   if (this.echoPtr.length > 0) {
//     EchoOpenSheet({
//       pointer: this.echoPtr,                       // 门牌原文，必填
//       title: this.echoTitle,                       // 可选：标题（比如会话标题），显示在门牌上面
//       onClose: () => { this.echoPtr = ''; },
//       onOpenSession: (sessionId: string, seq: number) => { ... }   // 可选；seq 是门牌指的第一帧，拆不出来是 -1
//     })
//   }
// 它自己铺满父容器（半透明底 + 底部面板，占 85% 高），点空白处或「关闭」调 onClose。
// 点「到对话里看」「到账本看」时先调 onClose，再调对应的回调（调用方不用自己再关）。
// pointer 换了会重取（前后文回到默认 3）。账本名自己向引擎要（门牌 `墨:12` 说成「<账本名> 第 12 行」）。
import pasteboard from '@ohos.pasteboard';
import promptAction from '@ohos.promptAction';
import { EchoOpenedInfo, EchoSegmentItem, EchoTargetKind } from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';
import { DEFAULT_LEDGER_NAME } from '../../common/Logic';
import { Palette, paletteFor } from '../../common/Theme';
import {
  docDisplayPath,
  docOfPtr,
  echoOpenFailure,
  ledgerRowOfPtr,
  sessionOfPtr,
  surfaceColor,
  surfaceLabel,
  surfaceOfTarget
} from '../../common/chat/EchoText';
import { mixColor } from '../Widgets';

/** 打开门牌时默认前后各取几帧 / 几行。 */
export const ECHO_CONTEXT_DEFAULT: number = 3;

/** 「前后多看一些」的档位；契约上限 20（ECHO_MAX_CONTEXT）。 */
const CONTEXT_STEPS: number[] = [ECHO_CONTEXT_DEFAULT, 10, 20];

const TRANSPARENT: string = '#00000000';
const SCRIM: string = '#80000000';

const EMPTY_OPENED: EchoOpenedInfo = {
  ptr: '',
  kind: EchoTargetKind.Frames,
  source: '',
  archived: false,
  segments: [],
  truncated: false
};

@Extend(Text)
function echoBadge(color: string) {
  .fontSize(11)
  .fontColor(color)
  .padding({ left: 6, right: 6, top: 1, bottom: 1 })
  .borderRadius(4)
  .border({ width: 1, color: color })
  .margin({ right: 6, bottom: 4 })
}

@Extend(Button)
function echoButton(p: Palette) {
  .backgroundColor(p.surface2)
  .fontColor(p.textPrimary)
  .fontSize(13)
  .height(32)
  .margin({ right: 8, bottom: 6 })
}

@Component
export struct EchoOpenSheet {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** 引擎代数（EngineHolder.ENGINE_GENERATION_KEY）：变了就把正开着的门牌重取一次。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') generation: number = 0;
  /** 门牌原文。 */
  @Prop @Watch('onPointer') pointer: string = '';
  /** 可选的标题（比如会话标题），显示在门牌上面。 */
  @Prop title: string = '';
  onClose: () => void = () => {};
  /** 到对话里看：会话 id、门牌指的第一帧（拆不出来是 -1）。不给就不显示这个按钮。 */
  onOpenSession?: (sessionId: string, seq: number) => void;
  /** 到账本看：账本行号。不给就不显示这个按钮。 */
  onOpenLedgerRow?: (row: number) => void;

  @State around: number = ECHO_CONTEXT_DEFAULT;
  @State loading: boolean = false;
  @State hasOpened: boolean = false;
  @State opened: EchoOpenedInfo = EMPTY_OPENED;
  @State failTitle: string = '';
  @State failDetail: string = '';
  @State failRetry: boolean = false;
  @State ledgerName: string = DEFAULT_LEDGER_NAME;
  /** 每取一次加一：晚回来的旧结果不用（换门牌、加大前后文时）。 */
  private reqSeq: number = 0;
  private scroller: Scroller = new Scroller();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.loadLedgerName();
    this.load(ECHO_CONTEXT_DEFAULT);
  }

  aboutToDisappear(): void {
    this.reqSeq += 1;
  }

  onPointer(): void {
    this.hasOpened = false;
    this.opened = EMPTY_OPENED;
    this.load(ECHO_CONTEXT_DEFAULT);
  }

  onGeneration(): void {
    this.loadLedgerName();
    this.load(this.around);
  }

  async loadLedgerName(): Promise<void> {
    try {
      const s = await getEngine().status();
      if (s.ledgerName.length > 0) {
        this.ledgerName = s.ledgerName;
      }
    } catch (e) {
      // 取不到就用默认名，不影响打开门牌
    }
  }

  /** 取一次。同一个门牌加大前后文时先留着已经显示的内容，取回来再换，不闪成空白。 */
  async load(context: number): Promise<void> {
    const ptr = this.pointer.trim();
    this.reqSeq += 1;
    const mine = this.reqSeq;
    this.around = context;
    this.failTitle = '';
    this.failDetail = '';
    this.failRetry = false;
    if (ptr.length === 0) {
      this.loading = false;
      this.failTitle = '这个门牌打不开';
      this.failDetail = '没有门牌。';
      return;
    }
    this.loading = true;
    try {
      const o = await getEngine().echoOpen(ptr, context);
      if (mine !== this.reqSeq) {
        return;
      }
      this.opened = o;
      this.hasOpened = true;
      this.scrollToFocus();
    } catch (e) {
      if (mine !== this.reqSeq) {
        return;
      }
      const f = echoOpenFailure(e as Error);
      this.failTitle = f.title;
      this.failDetail = f.detail;
      this.failRetry = f.retryable;
    }
    this.loading = false;
  }

  /** 打开或加大前后文后，滚到门牌指的那段（上面留一段前文）。 */
  scrollToFocus(): void {
    const i = this.opened.segments.findIndex((s: EchoSegmentItem) => s.focus);
    if (i < 0) {
      return;
    }
    setTimeout(() => {
      this.scroller.scrollToIndex(Math.max(0, i - 1));
    }, 30);
  }

  async copy(text: string, done: string): Promise<void> {
    try {
      const data = pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, text);
      await pasteboard.getSystemPasteboard().setData(data);
      promptAction.showToast({ message: done, duration: 1500 });
    } catch (e) {
      promptAction.showToast({ message: `没能复制：${(e as Error).message}` });
    }
  }

  shownPtr(): string {
    return this.hasOpened && this.opened.ptr.length > 0 ? this.opened.ptr : this.pointer;
  }

  /** 门牌指的那段正文（范围门牌可能有好几段，空行隔开）。 */
  focusText(): string {
    if (!this.hasOpened) {
      return '';
    }
    return this.opened.segments.filter((s: EchoSegmentItem) => s.focus).map((s: EchoSegmentItem) => s.text).join('\n\n');
  }

  unitLabel(): string {
    return this.opened.kind === EchoTargetKind.Frames ? '帧' : '行';
  }

  /** 来源：会话标题（或会话 id 尾巴）、账本第几行、书房文件路径。 */
  sourceLabel(): string {
    const o = this.opened;
    if (o.kind === EchoTargetKind.Ledger) {
      return `${this.ledgerName} 第 ${o.source} 行`;
    }
    if (o.kind === EchoTargetKind.File) {
      return docDisplayPath(o.source);
    }
    if (this.title.trim().length > 0) {
      return this.title;
    }
    return `会话 ${o.source.substring(Math.max(0, o.source.length - 10))}`;
  }

  /** 整个书房文件（门牌没带行号）没有前后文可加。 */
  wholeFile(): boolean {
    if (!this.hasOpened || this.opened.kind !== EchoTargetKind.File) {
      return false;
    }
    const doc = docOfPtr(this.opened.ptr);
    return doc !== null && doc.line < 0;
  }

  /** 下一档前后文；已经最多了是 -1。 */
  nextContext(): number {
    const hit = CONTEXT_STEPS.find((c: number) => c > this.around);
    return hit !== undefined ? hit : -1;
  }

  canGoChat(): boolean {
    return this.hasOpened && this.opened.kind === EchoTargetKind.Frames && this.onOpenSession !== undefined;
  }

  ledgerRow(): number {
    if (!this.hasOpened || this.opened.kind !== EchoTargetKind.Ledger) {
      return -1;
    }
    const row = ledgerRowOfPtr(this.opened.ptr);
    if (row >= 0) {
      return row;
    }
    const n = parseInt(this.opened.source, 10);
    return Number.isNaN(n) ? -1 : n;
  }

  canGoLedger(): boolean {
    return this.onOpenLedgerRow !== undefined && this.ledgerRow() >= 0;
  }

  goChat(): void {
    const go = this.onOpenSession;
    if (go === undefined) {
      return;
    }
    const ps = sessionOfPtr(this.opened.ptr);
    const sid = ps !== null ? ps.sessionId : this.opened.source;
    const seq = ps !== null ? ps.seq : -1;
    this.onClose();
    go(sid, seq);
  }

  goLedger(): void {
    const go = this.onOpenLedgerRow;
    const row = this.ledgerRow();
    if (go === undefined || row < 0) {
      return;
    }
    this.onClose();
    go(row);
  }

  /** 一段原文：标签（如「#12 · user」）加正文；门牌指的那段左边加色条、底色略亮。正文可以长按选中复制。 */
  @Builder
  segmentView(s: EchoSegmentItem, i: number) {
    Column({ space: 4 }) {
      Row({ space: 6 }) {
        Text(s.label)
          .fontSize(11)
          .fontColor(this.p.textMuted)
          .maxLines(2)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
        if (s.focus) {
          Text('门牌指的这段')
            .echoBadge(this.p.accentPrimary)
            .margin({ right: 0, bottom: 0 })
            .id('echo_focus_badge')
        }
      }
      .width('100%')
      Text(s.text)
        .fontSize(s.focus ? 14 : 13)
        .fontColor(s.focus ? this.p.textPrimary : this.p.textSecondary)
        .copyOption(CopyOptions.LocalDevice)
        .width('100%')
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding({ left: 11, right: 10, top: 6, bottom: 6 })
    .backgroundColor(s.focus ? mixColor(this.p.surface2, this.p.accentPrimary, this.p.isLight ? 0.10 : 0.16) : TRANSPARENT)
    .border({ width: { left: 3 }, color: s.focus ? this.p.accentPrimary : this.p.hairline })
    .id(`echo_seg_${i}`)
  }

  build() {
    Stack({ alignContent: Alignment.Bottom }) {
      // 半透明底：点空白处关掉
      Column()
        .width('100%')
        .height('100%')
        .backgroundColor(SCRIM)
        .onClick(() => {
          this.onClose();
        })

      Column({ space: 8 }) {
        Row({ space: 8 }) {
          Text('门牌原文')
            .fontSize(17)
            .fontWeight(FontWeight.Bold)
            .fontColor(this.p.textPrimary)
            .layoutWeight(1)
          if (this.loading) {
            LoadingProgress()
              .width(18)
              .height(18)
          }
          Button('关闭')
            .echoButton(this.p)
            .margin({ right: 0, bottom: 0 })
            .onClick(() => {
              this.onClose();
            })
            .id('echo_sheet_close')
        }
        .width('100%')

        if (this.title.trim().length > 0) {
          Text(this.title)
            .fontSize(14)
            .fontColor(this.p.textPrimary)
            .maxLines(2)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .width('100%')
            .id('echo_sheet_title')
        }
        // 门牌可以长按选中复制一部分；整条复制用下面的按钮
        Text(this.shownPtr())
          .fontSize(12)
          .fontFamily('monospace')
          .fontColor(this.p.textSecondary)
          .copyOption(CopyOptions.LocalDevice)
          .width('100%')
          .id('echo_sheet_ptr')

        if (this.hasOpened) {
          Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) {
            Text(surfaceLabel(surfaceOfTarget(this.opened.kind)))
              .echoBadge(surfaceColor(surfaceOfTarget(this.opened.kind), this.p))
            Text(this.sourceLabel())
              .echoBadge(this.p.textSecondary)
              .id('echo_sheet_source')
            if (this.opened.archived) {
              Text('会话在归档里')
                .echoBadge(this.p.warn)
                .id('echo_sheet_archived')
            }
            Text(`前后各 ${this.around} ${this.unitLabel()}`)
              .echoBadge(this.p.textMuted)
          }
          .width('100%')
          if (this.opened.truncated) {
            Text('太长了，只显示了一部分。（门牌指的这段最多 12000 字，前后文每段最多 1500 字，合计最多 40000 字；一次最多 50 帧。）')
              .fontSize(12)
              .fontColor(this.p.warn)
              .width('100%')
              .id('echo_sheet_truncated')
          }
        }

        if (this.failTitle.length > 0) {
          Column({ space: 6 }) {
            Text(this.failTitle)
              .fontSize(14)
              .fontWeight(FontWeight.Bold)
              .fontColor(this.p.err)
            if (this.failDetail.length > 0) {
              Text(this.failDetail)
                .fontSize(13)
                .fontColor(this.p.textPrimary)
                .copyOption(CopyOptions.LocalDevice)
                .width('100%')
            }
            if (this.failRetry) {
              Button(this.loading ? '正在重试…' : '重试')
                .echoButton(this.p)
                .margin({ right: 0, bottom: 0 })
                .enabled(!this.loading)
                .onClick(() => {
                  this.load(this.around);
                })
                .id('echo_sheet_retry')
            }
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')
          .padding(10)
          .backgroundColor(this.p.surface2)
          .border({ width: { left: 3 }, color: this.p.err })
          .id('echo_sheet_error')
        }

        // 操作
        Flex({ wrap: FlexWrap.Wrap }) {
          Button('复制门牌')
            .echoButton(this.p)
            .onClick(() => {
              this.copy(this.shownPtr(), '已复制门牌');
            })
            .id('echo_copy_ptr')
          if (this.focusText().length > 0) {
            Button('复制这段正文')
              .echoButton(this.p)
              .onClick(() => {
                this.copy(this.focusText(), '已复制这段正文');
              })
              .id('echo_copy_text')
          }
          if (this.hasOpened && !this.wholeFile() && this.nextContext() > 0) {
            Button('前后多看一些')
              .echoButton(this.p)
              .enabled(!this.loading)
              .onClick(() => {
                this.load(this.nextContext());
              })
              .id('echo_more_context')
          }
          if (this.canGoChat()) {
            Button('到对话里看')
              .echoButton(this.p)
              .onClick(() => {
                this.goChat();
              })
              .id('echo_goto_chat')
          }
          if (this.canGoLedger()) {
            Button('到账本看')
              .echoButton(this.p)
              .onClick(() => {
                this.goLedger();
              })
              .id('echo_goto_ledger')
          }
        }
        .width('100%')
        if (this.hasOpened && !this.wholeFile() && this.nextContext() < 0) {
          Text(`前后文已经是最多的了（各 ${this.around} 条）。`)
            .fontSize(11)
            .fontColor(this.p.textMuted)
            .width('100%')
        }
        Divider()
          .color(this.p.hairline)

        if (!this.hasOpened && this.loading) {
          Text('正在取原文…')
            .fontSize(13)
            .fontColor(this.p.textMuted)
            .width('100%')
            .padding({ top: 8, bottom: 8 })
        }
        if (this.hasOpened && this.opened.segments.length === 0) {
          Text('这个门牌下面没有正文。')
            .fontSize(13)
            .fontColor(this.p.textMuted)
            .width('100%')
            .padding({ top: 8, bottom: 8 })
        }
        if (this.hasOpened && this.opened.segments.length > 0) {
          List({ scroller: this.scroller, space: 8 }) {
            ForEach(this.opened.segments, (s: EchoSegmentItem, i: number) => {
              ListItem() {
                this.segmentView(s, i)
              }
            }, (s: EchoSegmentItem, i: number) => `${this.opened.ptr}|${this.around}|${i}|${s.ptr}`)
          }
          .layoutWeight(1)
          .width('100%')
          .id('echo_segments')
        } else {
          Blank()
            .layoutWeight(1)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .height('85%')
      .padding({ left: 16, right: 16, top: 14, bottom: 16 })
      .backgroundColor(this.p.surface1)
      .borderRadius({ topLeft: 16, topRight: 16 })
      .id('echo_sheet')
    }
    .width('100%')
    .height('100%')
  }
}
