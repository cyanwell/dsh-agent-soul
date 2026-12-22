// 几个通用的小组件：错误行、可折叠的文字块、工具调用组、只读告警横幅。
import { ToolRun, ToolRunStatus } from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { toolGroupSummary, toolStatusLabel } from '../common/Logic';
import { Palette, paletteFor } from '../common/Theme';

function hex2(n: number): string {
  const s = Math.max(0, Math.min(255, Math.round(n))).toString(16).toUpperCase();
  return s.length < 2 ? `0${s}` : s;
}

/** 两个 #AARRGGBB 颜色按比例混（t = 0 全是 a，1 全是 b），结果不透明（#FFRRGGBB）。 */
export function mixColor(a: string, b: string, t: number): string {
  const ca = parseInt(a.substring(a.length - 6), 16);
  const cb = parseInt(b.substring(b.length - 6), 16);
  const ch = (c: number, shift: number): number => (c >> shift) & 0xFF;
  const r = ch(ca, 16) + (ch(cb, 16) - ch(ca, 16)) * t;
  const g = ch(ca, 8) + (ch(cb, 8) - ch(ca, 8)) * t;
  const bl = ch(ca, 0) + (ch(cb, 0) - ch(ca, 0)) * t;
  return `#FF${hex2(r)}${hex2(g)}${hex2(bl)}`;
}

/**
 * 只读告警横幅（G02，照安卓 ReadOnlyBanner、契约 §3.2「只读告警：常驻提示」）：绑 EngineBus 的只读级别和现成文案。
 * 整体只读用错误色，账本只读用警示色。点「怎么办」展开说明，可以「重新检查」（按引擎重取一次状态）；
 * 主界面里还给「去心跳体检」（canCheck = true 时，由 onCheck 跳到设置 → 灵魂机制）。没有只读时什么都不显示。
 */
@Component
export struct ReadOnlyBanner {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** EngineBus.BUS_READ_ONLY_LEVEL_KEY（装饰器里写字面值，免得编译器不认常量）。 */
  @StorageProp('busReadOnlyLevel') level: number = 0;
  /** EngineBus.BUS_READ_ONLY_TEXT_KEY。 */
  @StorageProp('busReadOnlyText') text: string = '';
  @State helpOpen: boolean = false;
  @State checking: boolean = false;
  /** 有没有「去心跳体检」入口（主界面有，首启向导里没有）。 */
  canCheck: boolean = false;
  onCheck: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  whole(): boolean {
    return this.level >= 2;
  }

  tone(): string {
    return this.whole() ? this.p.err : this.p.warn;
  }

  helpText(): string {
    if (this.whole()) {
      return '这份数据正被另一个打开者占着（多半是上次没退干净，或者系统还留着旧进程），引擎只好整体只读：能看，不能写。' +
        '数据没有丢。先把 AgentSoul 从最近任务里划掉、完全退出，再重新打开；还不行就重启手机。';
    }
    return '账本暂时写不进去（原因见上），对话、收件箱照常能用。存储空间不够的话，清出一些空间后重新打开 App；' +
      '账本或导入批次校验没过的话，先别动数据，可以去「设置 → 灵魂方舟」导出一份备份，再把上面这句话反馈给我们。' +
      '做一次心跳会把各项重新体检一遍。';
  }

  async recheck(): Promise<void> {
    this.checking = true;
    try {
      await getEngine().refreshEvents();
    } catch (e) {
      console.warn(`AgentSoul 重查只读状态出错：${(e as Error).message}`);
    }
    this.checking = false;
  }

  build() {
    Column() {
      if (this.level > 0 && this.text.length > 0) {
        Column({ space: 6 }) {
          Row({ space: 8 }) {
            Text('●')
              .fontSize(10)
              .fontColor(this.tone())
            Text(this.text)
              .fontSize(12)
              .fontColor(this.p.textPrimary)
              .layoutWeight(1)
              .id('readonly_text')
            Text(this.helpOpen ? '收起' : '怎么办')
              .fontSize(12)
              .fontColor(this.p.accentPrimary)
              .padding({ left: 6, top: 2, bottom: 2 })
              .onClick(() => {
                this.helpOpen = !this.helpOpen;
              })
              .id('readonly_help')
          }
          .width('100%')
          if (this.helpOpen) {
            Text(this.helpText())
              .fontSize(12)
              .fontColor(this.p.textSecondary)
              .width('100%')
              .id('readonly_help_text')
            Row({ space: 8 }) {
              Button(this.checking ? '正在重查…' : '重新检查')
                .fontSize(12)
                .height(28)
                .backgroundColor(this.p.surface2)
                .fontColor(this.p.textPrimary)
                .enabled(!this.checking)
                .onClick(() => {
                  this.recheck();
                })
                .id('readonly_recheck')
              if (this.canCheck) {
                Button('去心跳体检')
                  .fontSize(12)
                  .height(28)
                  .backgroundColor(this.p.surface2)
                  .fontColor(this.p.textPrimary)
                  .onClick(() => {
                    this.onCheck();
                  })
                  .id('readonly_go_check')
              }
            }
          }
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
        .padding({ left: 12, right: 12, top: 8, bottom: 8 })
        .backgroundColor(mixColor(this.p.surface1, this.tone(), this.p.isLight ? 0.12 : 0.18))
        .id('readonly_banner')
      }
    }
    .width('100%')
  }
}

/** 一行错误提示，带「知道了」。 */
@Component
export struct ErrorLine {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @Prop text: string = '';
  onDismiss: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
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
  @StorageProp('themeId') themeId: string = '';
  @Prop title: string = '';
  @Prop body: string = '';
  @State expanded: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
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
  @StorageProp('themeId') themeId: string = '';
  @Prop calls: ToolRun[] = [];
  @State expanded: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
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
