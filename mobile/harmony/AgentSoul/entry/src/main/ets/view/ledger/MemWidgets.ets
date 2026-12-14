// 「记忆与数据」几页（记忆检索、账本、用量、价格）共用的小组件：选择片、小徽章、一格数字、门牌小标签。
// 都做成 @Component + @Prop：@Builder 的参数按值传，状态变了里面不会刷新（选中态、数字都会变）。
import { Palette, paletteFor } from '../../common/Theme';
import { mixColor } from '../Widgets';

/** 选择片（同安卓 SoulChip）：选中时实底，可以整片置灰。 */
@Component
export struct MemChip {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @Prop label: string = '';
  @Prop selected: boolean = false;
  /** 置灰、不能点。 */
  @Prop off: boolean = false;
  /** 选中时的底色；空串用主强调色。 */
  @Prop accent: string = '';
  /** 组件 id（调用方给，别重名）。 */
  @Prop chipId: string = '';
  onTap: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  tone(): string {
    return this.accent.length > 0 ? this.accent : this.p.accentPrimary;
  }

  build() {
    Text(this.label)
      .fontSize(13)
      .maxLines(1)
      .textOverflow({ overflow: TextOverflow.Ellipsis })
      .fontColor(this.selected ? this.p.onAccent : this.p.textPrimary)
      .backgroundColor(this.selected ? this.tone() : this.p.surface2)
      .borderRadius(14)
      .padding({ left: 10, right: 10, top: 5, bottom: 5 })
      .margin({ right: 6, bottom: 6 })
      .opacity(this.off ? 0.45 : 1)
      .enabled(!this.off)
      .onClick(() => {
        this.onTap();
      })
      .id(this.chipId)
  }
}

/** 小徽章（同安卓 SemanticBadge）：淡底、描边、彩字。 */
@Component
export struct MemBadge {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @Prop text: string = '';
  /** 徽章颜色（#AARRGGBB）；空串用弱化文字色。 */
  @Prop badgeColor: string = '';
  @Prop badgeId: string = '';

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  tone(): string {
    return this.badgeColor.length > 0 ? this.badgeColor : this.p.textMuted;
  }

  build() {
    Text(this.text)
      .fontSize(11)
      .maxLines(1)
      .textOverflow({ overflow: TextOverflow.Ellipsis })
      .fontColor(this.tone())
      .backgroundColor(mixColor(this.p.surface1, this.tone(), this.p.isLight ? 0.12 : 0.18))
      .border({ width: 1, color: mixColor(this.p.hairline, this.tone(), 0.45), radius: 4 })
      .padding({ left: 6, right: 6, top: 1, bottom: 1 })
      .margin({ right: 6, bottom: 4 })
      .id(this.badgeId)
  }
}

/** 门牌小标签：等宽字、次强调色、淡底；给人看的是 label，点的时候交出去的是门牌原文 ptr。 */
@Component
export struct MemRefTag {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @Prop ptr: string = '';
  @Prop label: string = '';
  @Prop tagId: string = '';
  onOpen: (ptr: string) => void = (ptr: string) => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  build() {
    Text(this.label)
      .fontSize(12)
      .fontFamily('monospace')
      .maxLines(1)
      .textOverflow({ overflow: TextOverflow.Ellipsis })
      .fontColor(this.p.accentSecondary)
      .backgroundColor(mixColor(this.p.surface2, this.p.accentSecondary, this.p.isLight ? 0.12 : 0.18))
      .border({ width: 1, color: mixColor(this.p.hairline, this.p.accentSecondary, 0.45), radius: 4 })
      .padding({ left: 6, right: 6, top: 1, bottom: 1 })
      .onClick(() => {
        this.onOpen(this.ptr);
      })
      .id(this.tagId)
  }
}

/** 一格数字（KPI）：小字标题 + 数，字多时省略。放进 Row 时由调用方加 .layoutWeight(1)。 */
@Component
export struct MemKpi {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @Prop label: string = '';
  @Prop value: string = '';
  @Prop kpiId: string = '';

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  build() {
    Column({ space: 2 }) {
      Text(this.label)
        .fontSize(11)
        .fontColor(this.p.textMuted)
      Text(this.value)
        .fontSize(16)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .id(this.kpiId)
  }
}
