// 助手回复的 Markdown 渲染（G03，样式语义照安卓 MarkdownView.kt / 电脑端 workspace/markdown.rs）。
// - MarkdownView：text 变了就全量重解析（流式时每批文字一次）；块的 key 带内容散列，变了的块整个重建；
// - 代码块：语言、行数、「复制代码」（pasteboard），行号栏，等宽、可横向滚动，简单高亮；
// - 表格：可横向滚动，表头淡底加粗，隔行条纹；
// - 行内：粗体、斜体、删除线、行内代码、链接（http(s) 点了用浏览器打开，别的只显示地址）。
import common from '@ohos.app.ability.common';
import Want from '@ohos.app.ability.Want';
import pasteboard from '@ohos.pasteboard';
import promptAction from '@ohos.promptAction';
import {
  CodeTok,
  MdAlign,
  MdBlock,
  MdKind,
  MdSpan,
  TokKind,
  blockKey,
  codeTokens,
  columnWidths,
  isWebLink,
  lineNumbers,
  parseInline,
  parseMarkdown
} from '../../common/chat/Markdown';
import { Palette, paletteFor } from '../../common/Theme';

const TRANSPARENT: string = '#00000000';

/** 用系统浏览器打开 http(s) 链接；打不开就提示一句。 */
function openLink(url: string): void {
  if (!isWebLink(url)) {
    return;
  }
  try {
    const ctx = getContext() as common.UIAbilityContext;
    const want: Want = { action: 'ohos.want.action.viewData', entities: ['entity.system.browsable'], uri: url };
    ctx.startAbility(want).catch((e: Error) => {
      promptAction.showToast({ message: `打不开链接：${e.message}` });
    });
  } catch (e) {
    promptAction.showToast({ message: `打不开链接：${(e as Error).message}` });
  }
}

function spanColor(s: MdSpan, base: string, p: Palette): string {
  if (s.code) {
    return p.accentSecondary;
  }
  if (s.link.length > 0) {
    return p.accentPrimary;
  }
  if (s.note || s.strike) {
    return p.textMuted;
  }
  return base;
}

function spanDecoration(s: MdSpan): TextDecorationType {
  if (s.strike) {
    return TextDecorationType.LineThrough;
  }
  if (s.link.length > 0) {
    return TextDecorationType.Underline;
  }
  return TextDecorationType.None;
}

function textAlignOf(a: MdAlign): TextAlign {
  if (a === MdAlign.Center) {
    return TextAlign.Center;
  }
  if (a === MdAlign.Right) {
    return TextAlign.End;
  }
  return TextAlign.Start;
}

function headingSize(level: number): number {
  if (level === 1) {
    return 20;
  }
  if (level === 2) {
    return 18;
  }
  if (level === 3) {
    return 16;
  }
  return 15;
}

/**
 * 一段行内文字：每个样式片段一个 Span。全局 @Builder（表格单元格也用）；参数按值传，
 * 调用方的块 key 带内容散列，文字变了整块重建，所以这里不需要响应参数变化。
 */
@Builder
function inlineText(text: string, size: number, color: string, bold: boolean, p: Palette, w: Length,
  align: TextAlign) {
  Text() {
    ForEach(parseInline(text), (s: MdSpan) => {
      Span(s.text)
        .fontColor(spanColor(s, color, p))
        .fontWeight(s.bold || bold ? FontWeight.Bold : FontWeight.Normal)
        .fontStyle(s.italic ? FontStyle.Italic : FontStyle.Normal)
        .fontFamily(s.code ? 'monospace' : 'HarmonyOS Sans')
        .decoration({ type: spanDecoration(s), color: spanColor(s, color, p) })
        .textBackgroundStyle({ color: s.code ? p.surface2 : TRANSPARENT, radius: 3 })
        .onClick(() => {
          openLink(s.link);
        })
    }, (s: MdSpan, i: number) => `${i}|${s.text}`)
  }
  .fontSize(size)
  .fontColor(color)
  .lineHeight(Math.round(size * 1.5))
  .textAlign(align)
  .width(w)
  .copyOption(CopyOptions.LocalDevice)
}

@Component
export struct MarkdownView {
  // 换了明暗也重解析一次：块的 key 带上明暗，整块重建（颜色是按值传进行内 Builder 的）
  @StorageProp('isDark') @Watch('reparse') isDark: boolean = false;
  @StorageProp('themeId') @Watch('reparse') themeId: string = '';
  @Prop @Watch('reparse') text: string = '';
  @State blocks: MdBlock[] = [];

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.reparse();
  }

  reparse(): void {
    this.blocks = parseMarkdown(this.text);
  }

  @Builder
  listItem(b: MdBlock) {
    Row() {
      if (b.ordered) {
        Text(b.marker)
          .fontSize(14)
          .fontFamily('monospace')
          .fontColor(this.p.accentPrimary)
          .constraintSize({ minWidth: 22 })
          .padding({ top: 2 })
      } else {
        Column() {
          Column()
            .width(5)
            .height(5)
            .borderRadius(3)
            .backgroundColor(this.p.accentPrimary)
        }
        .width(22)
        .padding({ top: 9 })
        .alignItems(HorizontalAlign.Start)
      }
      Column() {
        inlineText(b.text, 15, this.p.textPrimary, false, this.p, '100%', TextAlign.Start)
      }
      .layoutWeight(1)
    }
    .alignItems(VerticalAlign.Top)
    .width('100%')
    .padding({ left: b.indent * 14 })
  }

  @Builder
  blockView(b: MdBlock) {
    if (b.kind === MdKind.Heading) {
      Column({ space: 4 }) {
        inlineText(b.text, headingSize(b.level), this.p.textPrimary, true, this.p, '100%', TextAlign.Start)
        if (b.level === 1) {
          Divider()
            .color(this.p.hairline)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
    } else if (b.kind === MdKind.Code) {
      MdCodeBlock({ code: b.text, lang: b.lang, closed: b.closed })
    } else if (b.kind === MdKind.Table) {
      MdTable({ header: b.header, aligns: b.aligns, rows: b.rows })
    } else if (b.kind === MdKind.Quote) {
      Column() {
        inlineText(b.text, 14, this.p.textSecondary, false, this.p, '100%', TextAlign.Start)
      }
      .padding({ left: 12, right: 10, top: 8, bottom: 8 })
      .width('100%')
      .backgroundColor(this.p.surface2)
      .borderRadius(6)
      .border({ width: { left: 3 }, color: this.p.accentSecondary })
      .id('md_quote')
    } else if (b.kind === MdKind.ListItem) {
      this.listItem(b)
    } else if (b.kind === MdKind.Rule) {
      Divider()
        .color(this.p.hairline)
        .margin({ top: 4, bottom: 4 })
    } else {
      inlineText(b.text, 15, this.p.textPrimary, false, this.p, '100%', TextAlign.Start)
    }
  }

  build() {
    Column({ space: 8 }) {
      ForEach(this.blocks, (b: MdBlock) => {
        this.blockView(b)
      }, (b: MdBlock, i: number) => `${blockKey(b, i)}:${this.isDark ? 'd' : 'l'}`)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .id('md')
  }
}

/** 围栏代码块：语言、行数、「复制代码」；行号栏；横向滚动；简单高亮（电脑端 markdown.rs:887-1067）。 */
@Component
export struct MdCodeBlock {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  // 下面三项只在创建时给一次：内容变了外层会换 key 重建这个组件
  code: string = '';
  lang: string = '';
  closed: boolean = true;
  @State copied: boolean = false;
  private toks: CodeTok[] = [];
  private lineCount: number = 0;
  private numbers: string = '';

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.lineCount = this.code.split('\n').length;
    this.numbers = lineNumbers(this.lineCount);
    this.toks = codeTokens(this.code, this.lang);
  }

  tokColor(k: TokKind): string {
    if (k === TokKind.Keyword) {
      return this.p.accentPrimary;
    }
    if (k === TokKind.Str) {
      return this.p.ok;
    }
    if (k === TokKind.Comment) {
      return this.p.textMuted;
    }
    if (k === TokKind.Num) {
      return this.p.warn;
    }
    if (k === TokKind.TypeName) {
      return this.p.accentSecondary;
    }
    return this.p.textPrimary;
  }

  async copy(): Promise<void> {
    try {
      const data = pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, this.code);
      await pasteboard.getSystemPasteboard().setData(data);
      this.copied = true;
      setTimeout(() => {
        this.copied = false;
      }, 1600);
    } catch (e) {
      promptAction.showToast({ message: `没能复制：${(e as Error).message}` });
    }
  }

  build() {
    Column() {
      Row({ space: 8 }) {
        Text(this.lang.length > 0 ? this.lang : 'text')
          .fontSize(11)
          .fontFamily('monospace')
          .fontColor(this.p.accentSecondary)
          .padding({ left: 6, right: 6, top: 1, bottom: 1 })
          .borderRadius(4)
          .border({ width: 1, color: this.p.accentSecondary })
        Text(`${this.lineCount} 行${this.closed ? '' : ' · 输出中'}`)
          .fontSize(11)
          .fontColor(this.p.textMuted)
        Blank()
        Text(this.copied ? '已复制' : '复制代码')
          .fontSize(12)
          .fontColor(this.copied ? this.p.ok : this.p.accentPrimary)
          .padding({ left: 8, right: 8, top: 6, bottom: 6 })
          .onClick(() => {
            this.copy();
          })
          .id('md_copy_code')
      }
      .width('100%')
      .padding({ left: 10, right: 2 })
      .backgroundColor(this.p.surface2)

      // 内容比宽度窄时也从左边排起（Row 撑满可视宽度）
      Scroll() {
        Row() {
          Text(this.numbers)
            .fontSize(12)
            .lineHeight(18)
            .fontFamily('monospace')
            .fontColor(this.p.textMuted)
            .textAlign(TextAlign.End)
            .constraintSize({ minWidth: 18 })
            .margin({ left: 8, right: 8 })
          Text() {
            ForEach(this.toks, (t: CodeTok) => {
              Span(t.text)
                .fontColor(this.tokColor(t.kind))
                .fontWeight(t.kind === TokKind.Keyword ? FontWeight.Bold : FontWeight.Normal)
                .fontStyle(t.kind === TokKind.Comment ? FontStyle.Italic : FontStyle.Normal)
            }, (t: CodeTok, i: number) => `${i}`)
          }
          .fontSize(12)
          .lineHeight(18)
          .fontFamily('monospace')
          .fontColor(this.p.textPrimary)
          .margin({ right: 12 })
          .copyOption(CopyOptions.LocalDevice)
        }
        .alignItems(VerticalAlign.Top)
        .justifyContent(FlexAlign.Start)
        .constraintSize({ minWidth: '100%' })
      }
      .scrollable(ScrollDirection.Horizontal)
      .scrollBar(BarState.Off)
      .width('100%')
      .padding({ top: 8, bottom: 8 })
    }
    .width('100%')
    .backgroundColor(this.p.surface0)
    .borderRadius(10)
    .border({ width: 1, color: this.p.hairline })
    .clip(true)
    .id('md_code_block')
  }
}

/** GFM 表格：横向滚动、表头淡底加粗、隔行条纹（电脑端 markdown.rs:1069-1183）。 */
@Component
export struct MdTable {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  // 只在创建时给一次（同 MdCodeBlock）
  header: string[] = [];
  aligns: MdAlign[] = [];
  rows: string[][] = [];
  private widths: number[] = [];

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.widths = columnWidths(this.header, this.rows);
  }

  widthOf(c: number): number {
    return c < this.widths.length ? this.widths[c] : 64;
  }

  alignAt(c: number): TextAlign {
    return c < this.aligns.length ? textAlignOf(this.aligns[c]) : TextAlign.Start;
  }

  @Builder
  cell(text: string, c: number, head: boolean) {
    Column() {
      inlineText(text, 13, this.p.textPrimary, head, this.p, '100%', this.alignAt(c))
    }
    .width(this.widthOf(c))
    .padding({ left: 8, right: 8, top: 6, bottom: 6 })
  }

  build() {
    // 表比宽度窄时靠左（外面这层 Row 撑满可视宽度），宽了就横向滚动
    Scroll() {
      Row() {
        Column() {
          Row() {
            ForEach(this.header, (h: string, c: number) => {
              this.cell(h, c, true)
            }, (h: string, c: number) => `h${c}`)
          }
          .backgroundColor(this.p.surface2)
          ForEach(this.rows, (row: string[], r: number) => {
            Row() {
              ForEach(row, (v: string, c: number) => {
                this.cell(v, c, false)
              }, (v: string, c: number) => `${r}-${c}`)
            }
            .backgroundColor(r % 2 === 1 ? this.p.surface2 : this.p.surface1)
          }, (row: string[], r: number) => `r${r}`)
        }
        .alignItems(HorizontalAlign.Start)
        .borderRadius(9)
        .border({ width: 1, color: this.p.hairline })
        .clip(true)
      }
      .justifyContent(FlexAlign.Start)
      .constraintSize({ minWidth: '100%' })
    }
    .scrollable(ScrollDirection.Horizontal)
    .scrollBar(BarState.Off)
    .width('100%')
    .id('md_table')
  }
}
