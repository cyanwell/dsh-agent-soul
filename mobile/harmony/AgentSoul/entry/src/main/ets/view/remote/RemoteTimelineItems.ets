// 远程对话页的时间线项（UI-CONTRACT §1.18 F，照安卓 ui/remote/RemoteTimelineItems.kt）：用户消息、回复、思考、工具调用，
// 外加门牌和附件个数；以及计划卡、上下文用量。时间线由 RemoteSoulStore 按 item.key upsert，这里只管怎么画。
// 回复用本机对话页同一个 MarkdownView，思考用同一个 Collapsible，两边看起来一样。
// 列表里会重复出现的控件，id 带上调用方给的后缀（第一项不带，和安卓 testTag 同名），免得重名。
import { RemoteItemType, RemotePlanStep, RemoteTimelineEntry, RemoteUsageInfo } from '../../engine/EngineApi';
import { Palette, paletteFor } from '../../common/Theme';
import { MemBadge } from '../ledger/MemWidgets';
import { MarkdownView } from '../chat/MarkdownView';
import { fmtMoney, fmtTokens } from '../usage/UsageFormat';
import { Collapsible, mixColor } from '../Widgets';

/** 时间线项的组件 id 前缀：`remote_item_<kind 小写>`。 */
export function remoteItemTag(kind: RemoteItemType): string {
  if (kind === RemoteItemType.User) {
    return 'remote_item_user';
  }
  if (kind === RemoteItemType.Thought) {
    return 'remote_item_thought';
  }
  if (kind === RemoteItemType.Tool) {
    return 'remote_item_tool';
  }
  return 'remote_item_agent';
}

/** 工具种类（ACP ToolKind）的中文名；不认识的原样给。 */
export function toolKindLabel(kind: string): string {
  switch (kind) {
    case 'read':
      return '读取';
    case 'edit':
      return '编辑';
    case 'delete':
      return '删除';
    case 'move':
      return '移动';
    case 'search':
      return '搜索';
    case 'execute':
      return '执行';
    case 'think':
      return '思考';
    case 'fetch':
      return '联网获取';
    case 'other':
      return '其他';
    default:
      return kind;
  }
}

/** 工具状态的中文名：pending / in_progress / completed / failed，以后新增的原样给。 */
export function remoteToolStatusLabel(status: string | undefined): string {
  if (status === undefined) {
    return '状态未知';
  }
  switch (status) {
    case 'pending':
      return '等待中';
    case 'in_progress':
      return '运行中';
    case 'completed':
      return '已完成';
    case 'failed':
      return '失败';
    default:
      return status;
  }
}

function toolStatusColor(status: string | undefined, p: Palette): string {
  if (status === 'pending') {
    return p.accentSecondary;
  }
  if (status === 'in_progress') {
    return p.warn;
  }
  if (status === 'completed') {
    return p.ok;
  }
  if (status === 'failed') {
    return p.err;
  }
  return p.textMuted;
}

/** 上下文用量一行：「上下文 1.2 万 / 20.0 万（6%）· 花费 ¥0.42」。没有价目时不写花费。 */
export function remoteUsageText(u: RemoteUsageInfo): string {
  const used = u.used;
  const total = u.size;
  const ctx = total > 0 ? `上下文 ${fmtTokens(used)} / ${fmtTokens(total)}（${Math.floor(used * 100 / total)}%）` :
    `上下文 ${fmtTokens(used)}`;
  // 币种不明时只写数（fmtMoney 收空串）
  const cost = u.costAmount !== undefined ? ' · 花费 ' + fmtMoney(u.costAmount, u.costCurrency !== undefined ? u.costCurrency : '') : '';
  return ctx + cost;
}

/**
 * 时间线的一项。entry 按值传：列表的 key 带修订号，内容变了这一项整个重建。
 * streaming：这一项可能还在长（这台手机发的回合还没收尾、它又是最后一项）。
 * highlighted：有审批或提问挂在这个工具调用上（toolKey 对上了），醒目标出来。
 */
@Component
export struct RemoteTimelineItem {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  entry: RemoteTimelineEntry = {
    key: '', kind: RemoteItemType.Agent, text: '', attachments: 0, pointers: []
  };
  /** 回复上写的名字（电脑名）。 */
  @Prop agentName: string = '';
  @Prop streaming: boolean = false;
  @Prop highlighted: boolean = false;
  /** 组件 id 的后缀（列表里第几项），避免重名。 */
  @Prop tagSuffix: string = '';
  @State outputOpen: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  toolEdge(): string {
    return this.highlighted ? this.p.warn : toolStatusColor(this.entry.toolStatus, this.p);
  }

  /** 门牌和附件：门牌只显示成不能点的小标签（远程门牌在电脑上，手机打不开）；附件这一期只写个数。 */
  @Builder
  extras() {
    if (this.entry.pointers.length > 0 || this.entry.attachments > 0) {
      Column({ space: 4 }) {
        if (this.entry.pointers.length > 0) {
          Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) {
            Text('门牌（在电脑上，手机打不开）')
              .fontSize(11)
              .fontColor(this.p.textMuted)
              .margin({ right: 6, bottom: 4 })
            ForEach(this.entry.pointers, (ptr: string) => {
              MemBadge({ text: ptr, badgeColor: this.p.textMuted })
            }, (ptr: string, i: number) => `${i}:${ptr}`)
          }
          .id(`remote_pointers${this.tagSuffix}`)
        }
        if (this.entry.attachments > 0) {
          Text(`含 ${this.entry.attachments} 个附件（这一期不显示）`)
            .fontSize(11)
            .fontColor(this.p.textMuted)
            .id(`remote_attachments${this.tagSuffix}`)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
    }
  }

  @Builder
  userView() {
    Column({ space: 4 }) {
      Text(this.entry.text)
        .fontSize(15)
        .fontColor(this.p.onAccent)
        .padding({ left: 12, right: 12, top: 8, bottom: 8 })
        .backgroundColor(this.p.accentPrimary)
        .borderRadius(14)
        .copyOption(CopyOptions.LocalDevice)
      this.extras()
    }
    .alignItems(HorizontalAlign.End)
    .width('100%')
    .padding({ left: 40 })
  }

  @Builder
  agentView() {
    Column({ space: 4 }) {
      Text(this.agentName)
        .fontSize(11)
        .fontColor(this.p.textMuted)
      Column() {
        MarkdownView({ text: this.entry.text })
        if (this.streaming) {
          Text('…')
            .fontSize(13)
            .fontColor(this.p.accentPrimary)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .padding({ left: 12, right: 12, top: 8, bottom: 8 })
      .backgroundColor(this.p.surface1)
      .borderRadius(14)
      .width('100%')
      this.extras()
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  @Builder
  thoughtView() {
    Column({ space: 4 }) {
      // 思考：默认折叠的「深度思考 · 推理过程（N 字）」，同本机对话页
      Collapsible({
        title: this.streaming ? `深度思考 · 推理中（${this.entry.text.length} 字）` :
          `深度思考 · 推理过程（${this.entry.text.length} 字）`,
        body: this.entry.text
      })
      this.extras()
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  /**
   * 工具调用：标题、种类、状态徽章；输出文字默认折叠（最多 16000 字，引擎已经截好）。
   * 挂着审批或提问时整块换警示色、加描边，并写一句「电脑在等你答复」。
   */
  @Builder
  toolView() {
    Column({ space: 4 }) {
      Row({ space: 6 }) {
        if (this.entry.text.trim().length > 0) {
          Text(this.outputOpen ? '▾' : '▸')
            .fontSize(13)
            .fontColor(this.p.textMuted)
        }
        Column()
          .width(7)
          .height(7)
          .borderRadius(4)
          .backgroundColor(toolStatusColor(this.entry.toolStatus, this.p))
        Text(this.entry.toolTitle !== undefined && this.entry.toolTitle.trim().length > 0 ? this.entry.toolTitle : '工具调用')
          .fontSize(13)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.textPrimary)
          .maxLines(2)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
        if (this.entry.toolKind !== undefined) {
          MemBadge({ text: toolKindLabel(this.entry.toolKind ?? ''), badgeColor: this.p.accentSecondary })
        }
        MemBadge({
          text: remoteToolStatusLabel(this.entry.toolStatus),
          badgeColor: toolStatusColor(this.entry.toolStatus, this.p),
          badgeId: `remote_tool_status${this.tagSuffix}`
        })
      }
      .width('100%')
      .padding({ top: 4, bottom: 4 })
      .onClick(() => {
        if (this.entry.text.trim().length > 0) {
          this.outputOpen = !this.outputOpen;
        }
      })
      .id(`remote_tool_toggle${this.tagSuffix}`)
      if (this.highlighted) {
        Text('电脑在等你答复：见下面的卡片')
          .fontSize(11)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.warn)
          .id(`remote_tool_highlight${this.tagSuffix}`)
      }
      if (this.entry.text.trim().length > 0) {
        if (this.outputOpen) {
          Scroll() {
            Text(this.entry.text)
              .fontSize(12)
              .fontFamily('monospace')
              .fontColor(this.p.textSecondary)
              .copyOption(CopyOptions.LocalDevice)
              .width('100%')
          }
          .constraintSize({ maxHeight: 360 })
          .align(Alignment.TopStart)
          .width('100%')
          .id(`remote_tool_output${this.tagSuffix}`)
        } else {
          Text(`输出 ${this.entry.text.length} 字，点标题展开`)
            .fontSize(11)
            .fontFamily('monospace')
            .fontColor(this.p.textMuted)
        }
      }
      this.extras()
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding({ left: 12, right: 10, top: 4, bottom: 6 })
    .backgroundColor(mixColor(this.p.surface1, this.toolEdge(),
      this.highlighted ? 0.12 : (this.p.isLight ? 0.03 : 0.055)))
    .borderRadius(10)
    .border({
      width: { left: 3, top: this.highlighted ? 1.5 : 0, right: this.highlighted ? 1.5 : 0, bottom: this.highlighted ? 1.5 : 0 },
      color: this.toolEdge(),
      radius: 10
    })
  }

  build() {
    Column() {
      if (this.entry.kind === RemoteItemType.User) {
        this.userView()
      } else if (this.entry.kind === RemoteItemType.Thought) {
        this.thoughtView()
      } else if (this.entry.kind === RemoteItemType.Tool) {
        this.toolView()
      } else {
        this.agentView()
      }
    }
    .width('100%')
    .id(`${remoteItemTag(this.entry.kind)}${this.tagSuffix}`)
  }
}

/**
 * 计划卡（onPlan，整份替换）：默认折叠，标题写完成了几项、正在做哪一项；展开逐条看。
 * status 取 pending / in_progress / completed，priority 取 high / medium / low（ACP PlanEntry）。
 */
@Component
export struct RemotePlanCard {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @Prop entries: RemotePlanStep[] = [];
  @State planOpen: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  doneCount(): number {
    return this.entries.filter((e: RemotePlanStep) => e.status === 'completed').length;
  }

  currentText(): string {
    const c = this.entries.find((e: RemotePlanStep) => e.status === 'in_progress');
    return c !== undefined ? c.content : '';
  }

  mark(status: string): string {
    if (status === 'completed') {
      return '✓';
    }
    if (status === 'in_progress') {
      return '▶';
    }
    if (status === 'pending') {
      return '○';
    }
    return '·';
  }

  markColor(status: string): string {
    if (status === 'in_progress') {
      return this.p.warn;
    }
    return status === 'completed' ? this.p.ok : this.p.textMuted;
  }

  build() {
    Column() {
      if (this.entries.length > 0) {
        Column({ space: 4 }) {
          Row({ space: 6 }) {
            Text(this.planOpen ? '▾' : '▸')
              .fontSize(13)
              .fontColor(this.p.textMuted)
            Text(`计划 · 完成 ${this.doneCount()}/${this.entries.length}`)
              .fontSize(13)
              .fontWeight(FontWeight.Bold)
              .fontColor(this.p.textPrimary)
            Text(this.currentText())
              .fontSize(11)
              .fontColor(this.p.textMuted)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .layoutWeight(1)
          }
          .width('100%')
          .onClick(() => {
            this.planOpen = !this.planOpen;
          })
          if (this.planOpen) {
            Scroll() {
              Column({ space: 4 }) {
                ForEach(this.entries, (e: RemotePlanStep) => {
                  Row({ space: 6 }) {
                    Text(this.mark(e.status))
                      .fontSize(13)
                      .fontColor(this.markColor(e.status))
                    Text(e.content)
                      .fontSize(13)
                      .fontColor(e.status === 'completed' ? this.p.textMuted : this.p.textPrimary)
                      .decoration({ type: e.status === 'completed' ? TextDecorationType.LineThrough : TextDecorationType.None })
                      .layoutWeight(1)
                    if (e.priority === 'high') {
                      MemBadge({ text: '优先', badgeColor: this.p.warn })
                    }
                  }
                  .width('100%')
                }, (e: RemotePlanStep, i: number) => `${i}:${e.status}:${e.content}`)
              }
              .width('100%')
            }
            .constraintSize({ maxHeight: 280 })
            .align(Alignment.TopStart)
            .width('100%')
          }
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
        .padding({ left: 12, right: 10, top: 8, bottom: 8 })
        .backgroundColor(mixColor(this.p.surface1, this.p.accentSecondary, this.p.isLight ? 0.05 : 0.08))
        .borderRadius(10)
        .border({ width: { left: 3 }, color: this.p.accentSecondary, radius: 10 })
        .id('remote_plan')
      }
    }
    .width('100%')
    .padding({ left: 12, right: 12, top: this.entries.length > 0 ? 4 : 0, bottom: this.entries.length > 0 ? 4 : 0 })
  }
}
