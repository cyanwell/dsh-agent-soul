// 主动想起（FFI 17，契约 §1.17 C）在对话页上的线索卡（照安卓 chat/RecallCard.kt，电脑端「HMM 图脉冲线索」）：
// 一张小卡，左上强调色徽章「想起了」，后面等宽小字的门牌和分值；下面一行来源 · 来自 … · 时间；再下面是正文片段（最多 160 字）。
// 底色是表面色混 8% 强调色，强调色描边。整张卡可点，点开看门牌原文（对话页弹 EchoOpenSheet）。
// 门牌原样显示（这就是模型看到、能拿去回取的写法），账本行另在来源里说成「<账本名> 第 N 行」。
// 文字都由对话页算好传进来（common/chat/Recalls.ets 的 recallScore / recallMeta / recallSnippet），这里只画。
import { RECALL_BADGE } from '../../common/chat/Recalls';
import { Palette, paletteFor } from '../../common/Theme';
import { mixColor } from '../Widgets';

@Component
export struct RecallCard {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** 门牌原文。 */
  @Prop ptr: string = '';
  /** 分值（两位小数）。 */
  @Prop score: string = '';
  /** 来源 · 来自 … · 时间。 */
  @Prop meta: string = '';
  /** 正文片段（已经压过空白、截到 160 字）。 */
  @Prop snippet: string = '';
  onOpen: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  build() {
    Column({ space: 3 }) {
      Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) {
        Text(RECALL_BADGE)
          .fontSize(11)
          .fontColor(this.p.accentPrimary)
          .padding({ left: 6, right: 6, top: 1, bottom: 1 })
          .borderRadius(4)
          .border({ width: 1, color: this.p.accentPrimary })
          .margin({ right: 8, top: 1, bottom: 1 })
          .id('recall_card_badge')
        Text(this.ptr)
          .fontSize(11)
          .fontFamily('monospace')
          .fontColor(this.p.textSecondary)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .margin({ right: 8, top: 1, bottom: 1 })
          .id('recall_card_ptr')
        Text(`分值 ${this.score}`)
          .fontSize(11)
          .fontFamily('monospace')
          .fontColor(this.p.textSecondary)
          .maxLines(1)
          .margin({ top: 1, bottom: 1 })
          .id('recall_card_score')
      }
      .width('100%')
      if (this.meta.length > 0) {
        Text(this.meta)
          .fontSize(11)
          .fontColor(this.p.textMuted)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .width('100%')
          .id('recall_card_source')
      }
      if (this.snippet.length > 0) {
        Text(this.snippet)
          .fontSize(13)
          .fontColor(this.p.textPrimary)
          .width('100%')
          .id('recall_card_snippet')
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    // 内边距照电脑端：左 14、右 11、上下 7
    .padding({ left: 14, right: 11, top: 7, bottom: 7 })
    .backgroundColor(mixColor(this.p.surface2, this.p.accentPrimary, 0.08))
    .border({ width: 1, color: this.p.accentPrimary })
    .borderRadius(10)
    .onClick(() => {
      this.onOpen();
    })
    .id('recall_card')
  }
}
