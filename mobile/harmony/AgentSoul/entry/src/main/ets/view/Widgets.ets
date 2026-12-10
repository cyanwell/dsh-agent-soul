// 几个通用的小组件：错误行、可折叠的文字块、工具调用组。
import { ToolRun, ToolRunStatus } from '../engine/EngineApi';
import { toolGroupSummary, toolStatusLabel } from '../common/Logic';
import { Palette, paletteFor } from '../common/Theme';

/** 一行错误提示，带「知道了」。 */
@Component
export struct ErrorLine {
  @StorageProp('isDark') isDark: boolean = false;
  @Prop text: string = '';
  onDismiss: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  build() {
    Column() {
      if (this.text.length > 0) {
        Row({ space: 8 }) {
          Text(this.text)
            .fontSize(13)
            .fontColor(this.p.err)
            .layoutWeight(1)
            .id('error_text')
          Button('知道了')
            .fontSize(13)
            .height(28)
            .backgroundColor(this.p.surface2)
            .fontColor(this.p.textPrimary)
            .onClick(() => {
              this.onDismiss();
            })
        }
        .width('100%')
        .padding({ top: 6, bottom: 6 })
      }
    }
    .width('100%')
  }
}

/** 可折叠的文字块（思考过程、换气检查点）：默认折叠。 */
@Component
export struct Collapsible {
  @StorageProp('isDark') isDark: boolean = false;
  @Prop title: string = '';
  @Prop body: string = '';
  @State expanded: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  build() {
    Column({ space: 4 }) {
      Row({ space: 6 }) {
        Text(this.expanded ? '▾' : '▸')
          .fontSize(13)
          .fontColor(this.p.textMuted)
        Text(this.title)
          .fontSize(13)
          .fontColor(this.p.textSecondary)
          .layoutWeight(1)
      }
      .width('100%')
      .onClick(() => {
        this.expanded = !this.expanded;
      })
      if (this.expanded) {
        Text(this.body)
          .fontSize(13)
          .fontColor(this.p.textMuted)
          .copyOption(CopyOptions.LocalDevice)
          .width('100%')
      }
    }
    .padding(10)
    .backgroundColor(this.p.surface1)
    .borderRadius(10)
    .width('100%')
  }
}

/** 一组工具调用：默认折叠，标题是「执行耗时 … · N 次工具调用」。 */
@Component
export struct ToolGroup {
  @StorageProp('isDark') isDark: boolean = false;
  @Prop calls: ToolRun[] = [];
  @State expanded: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  statusColor(s: ToolRunStatus): string {
    if (s === ToolRunStatus.Running) {
      return this.p.info;
    }
    if (s === ToolRunStatus.Failed) {
      return this.p.err;
    }
    if (s === ToolRunStatus.Denied) {
      return this.p.warn;
    }
    return this.p.ok;
  }

  build() {
    Column({ space: 6 }) {
      Row({ space: 6 }) {
        Text(this.expanded ? '▾' : '▸')
          .fontSize(13)
          .fontColor(this.p.textMuted)
        Text(toolGroupSummary(this.calls))
          .fontSize(13)
          .fontColor(this.p.textSecondary)
          .layoutWeight(1)
      }
      .width('100%')
      .onClick(() => {
        this.expanded = !this.expanded;
      })
      if (this.expanded) {
        ForEach(this.calls, (c: ToolRun) => {
          Column({ space: 2 }) {
            Row() {
              Text(c.name)
                .fontSize(13)
                .fontFamily('monospace')
                .fontColor(this.p.textPrimary)
                .layoutWeight(1)
              Text(toolStatusLabel(c.status))
                .fontSize(11)
                .fontColor(this.statusColor(c.status))
            }
            .width('100%')
            if (c.args.length > 0) {
              Text('入参：' + c.args)
                .fontSize(12)
                .fontColor(this.p.textMuted)
                .maxLines(3)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }
            if (c.result !== undefined && c.result.length > 0) {
              Text('摘要：' + c.result)
                .fontSize(12)
                .fontColor(this.p.textSecondary)
                .maxLines(4)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }
            if (c.level !== undefined) {
              Text('能力等级 ' + c.level)
                .fontSize(11)
                .fontColor(this.p.textMuted)
            }
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')
        }, (c: ToolRun) => c.id + ':' + c.status)
      }
    }
    .padding(10)
    .backgroundColor(this.p.surface1)
    .borderRadius(10)
    .width('100%')
    .id('tool_group')
  }
}
