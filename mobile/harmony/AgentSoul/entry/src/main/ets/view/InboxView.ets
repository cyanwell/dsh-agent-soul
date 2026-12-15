// 底栏「事件」：收件箱（G10，照安卓 Pages.kt 的 InboxScreen）。分身的上报经心跳读进来、过宪章闸后放在这里。
// - 每条显示状态、层级、标题、事实、为什么、宪章判定、审核截止和超时标记；
// - 待处理的可以「标已读」（inboxAck），没被宪章拦下的可以「回复」（inboxReply(id, 文字)）；
// - 顶部可以直接给灵魂留一句话，不针对哪一条（inboxReply(null, 文字)）；
// - 未读数由 EngineBus 维护（底栏角标绑同一个值），变了就重取列表。
import { EngineApi, HeartbeatKind, InboxEntry, InboxState, describeError } from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { Palette, paletteFor } from '../common/Theme';
import { ErrorLine } from './Widgets';

@Extend(Button)
function smallButton(p: Palette) {
  .backgroundColor(p.surface2)
  .fontColor(p.textPrimary)
  .fontSize(13)
  .height(30)
}

function stateLabel(s: InboxState): string {
  if (s === InboxState.Pending) {
    return '未读';
  }
  if (s === InboxState.Seen) {
    return '已读';
  }
  if (s === InboxState.Replied) {
    return '已回复';
  }
  return '宪章拦下';
}

/** 宪章判定的中文：pass / ask / unchecked / block。 */
function charterLabel(c: string): string {
  if (c === 'pass') {
    return '通过';
  }
  if (c === 'ask') {
    return '要问你';
  }
  if (c === 'unchecked') {
    return '没查';
  }
  if (c === 'block') {
    return '拦下';
  }
  return c;
}

@Component
export struct InboxView {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** EngineBus.BUS_INBOX_UNREAD_KEY（装饰器里写字面值）。 */
  @StorageProp('busInboxUnread') @Watch('onUnreadChanged') unread: number = 0;
  /** EngineBus.BUS_READ_ONLY_LEVEL_KEY。 */
  @StorageProp('busReadOnlyLevel') roLevel: number = 0;
  @State items: InboxEntry[] = [];
  @State loaded: boolean = false;
  /** 只看待处理（含被拦下的）；默认连已读、已回复的一起看（同安卓）。 */
  @State onlyPending: boolean = false;
  @State working: boolean = false;
  @State error: string = '';
  @State notice: string = '';
  /** 不针对哪一条的留言。 */
  @State note: string = '';
  /** 正在回复哪一条（id）；空串 = 没在回复。 */
  @State replyTo: string = '';
  @State replyText: string = '';
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.refresh();
  }

  onUnreadChanged(): void {
    // 有新上报读进来、或别处标了已读：重取列表（回复框里的字不动）
    this.refresh();
  }

  /** 整体只读时不能回复、标已读（收件箱的写入也落盘）。 */
  writable(): boolean {
    return this.roLevel < 2;
  }

  async refresh(): Promise<void> {
    try {
      this.items = await this.engine.inbox(!this.onlyPending);
      this.loaded = true;
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  /** 做一件写操作：成功后重取列表、按引擎重算未读（角标）。 */
  async run(body: () => Promise<string>): Promise<void> {
    this.working = true;
    this.error = '';
    try {
      this.notice = await body();
      await this.refresh();
      await this.engine.refreshEvents();
    } catch (e) {
      this.notice = '';
      this.error = describeError(e as Error);
    }
    this.working = false;
  }

  ack(id: string): void {
    this.run(async (): Promise<string> => {
      await this.engine.inboxAck(id);
      return '已标为已读';
    });
  }

  sendReply(id: string): void {
    const text = this.replyText.trim();
    if (text.length === 0) {
      return;
    }
    this.run(async (): Promise<string> => {
      await this.engine.inboxReply(id, text);
      // 发出去了才清空；失败时原文留在框里
      this.replyText = '';
      this.replyTo = '';
      return '回复已发出';
    });
  }

  sendNote(): void {
    const text = this.note.trim();
    if (text.length === 0) {
      return;
    }
    this.run(async (): Promise<string> => {
      await this.engine.inboxReply(null, text);
      this.note = '';
      return '留言已发给灵魂';
    });
  }

  heartbeat(): void {
    this.run(async (): Promise<string> => {
      const r = await this.engine.heartbeat(HeartbeatKind.Manual);
      return r.ran ? '心跳做完了，上报已经读进来' : `心跳跳过：${r.skipped ?? '引擎没说原因'}`;
    });
  }

  stateColor(s: InboxState): string {
    if (s === InboxState.Pending) {
      return this.p.accentPrimary;
    }
    if (s === InboxState.Blocked) {
      return this.p.err;
    }
    return this.p.textMuted;
  }

  @Builder
  itemCard(it: InboxEntry) {
    Column({ space: 4 }) {
      Row({ space: 6 }) {
        Text(`【${stateLabel(it.status)}】`)
          .fontSize(13)
          .fontColor(this.stateColor(it.status))
        Text(it.title)
          .fontSize(15)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
      }
      .width('100%')
      Text((it.tier.length > 0 ? `层级 ${it.tier} · ` : '') + it.at)
        .fontSize(11)
        .fontColor(this.p.textMuted)
      if (it.facts.trim().length > 0) {
        Text(it.facts)
          .fontSize(13)
          .fontColor(this.p.textPrimary)
          .copyOption(CopyOptions.LocalDevice)
      }
      if (it.why.trim().length > 0) {
        Text(`理由：${it.why}`)
          .fontSize(13)
          .fontColor(this.p.textSecondary)
          .copyOption(CopyOptions.LocalDevice)
      }
      if (it.charter !== undefined) {
        Text(`宪章：${charterLabel(it.charter)}（${it.charter}）`)
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }
      if (it.auditDeadline !== undefined) {
        Text(`审核截止：${it.auditDeadline}`)
          .fontSize(11)
          .fontColor(it.overdue ? this.p.err : this.p.textMuted)
      }
      if (it.overdue) {
        Text('审计超时，等你看')
          .fontSize(12)
          .fontColor(this.p.err)
          .id(`inbox_overdue_${it.id}`)
      }
      if (it.status !== InboxState.Blocked) {
        Row({ space: 8 }) {
          if (it.status === InboxState.Pending) {
            Button('标已读')
              .smallButton(this.p)
              .enabled(!this.working && this.writable())
              .onClick(() => {
                this.ack(it.id);
              })
              .id(`inbox_ack_${it.id}`)
          }
          Button(this.replyTo === it.id ? '收起回复' : '回复')
            .smallButton(this.p)
            .enabled(this.writable())
            .onClick(() => {
              if (this.replyTo === it.id) {
                this.replyTo = '';
              } else {
                this.replyTo = it.id;
                this.replyText = '';
              }
            })
            .id(`inbox_reply_${it.id}`)
        }
        .margin({ top: 2 })
      }
      if (this.replyTo === it.id) {
        Column({ space: 6 }) {
          TextArea({ text: this.replyText, placeholder: `回复：${it.title}` })
            .height(80)
            .onChange((v: string) => {
              this.replyText = v;
            })
            .id(`inbox_reply_text_${it.id}`)
          Button('发出')
            .fontSize(13)
            .height(30)
            .backgroundColor(this.p.accentPrimary)
            .fontColor(this.p.onAccent)
            .enabled(this.replyText.trim().length > 0 && !this.working && this.writable())
            .onClick(() => {
              this.sendReply(it.id);
            })
            .id(`inbox_reply_send_${it.id}`)
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id(`inbox_item_${it.id}`)
  }

  build() {
    Column() {
      Column({ space: 8 }) {
        Text('事件 · 收件箱')
          .fontSize(16)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
          .id('inbox_title')
        Text('分身的上报经心跳读进来、过宪章闸后放在这里。')
          .fontSize(12)
          .fontColor(this.p.textMuted)
        Row({ space: 8 }) {
          Button('刷新')
            .smallButton(this.p)
            .enabled(!this.working)
            .onClick(() => {
              this.refresh();
            })
            .id('inbox_refresh')
          Button('立即心跳（读上报）')
            .smallButton(this.p)
            .enabled(!this.working)
            .onClick(() => {
              this.heartbeat();
            })
            .id('inbox_heartbeat')
          Blank()
          Text('只看待处理')
            .fontSize(12)
            .fontColor(this.p.textSecondary)
          Toggle({ type: ToggleType.Switch, isOn: this.onlyPending })
            .onChange((on: boolean) => {
              this.onlyPending = on;
              this.refresh();
            })
            .id('inbox_only_pending')
        }
        .width('100%')
        if (!this.writable()) {
          Text('整体只读：现在不能回复、标已读（看顶部横幅）')
            .fontSize(12)
            .fontColor(this.p.err)
            .id('inbox_readonly_note')
        }
        Row({ space: 8 }) {
          TextArea({ text: this.note, placeholder: '直接给灵魂留一句话（不针对哪一条）' })
            .height(56)
            .layoutWeight(1)
            .onChange((v: string) => {
              this.note = v;
            })
            .id('inbox_note_text')
          Button('发出')
            .fontSize(13)
            .height(32)
            .backgroundColor(this.p.accentPrimary)
            .fontColor(this.p.onAccent)
            .enabled(this.note.trim().length > 0 && !this.working && this.writable())
            .onClick(() => {
              this.sendNote();
            })
            .id('inbox_note_send')
        }
        .width('100%')
        if (this.notice.length > 0) {
          Text(this.notice)
            .fontSize(12)
            .fontColor(this.p.textSecondary)
            .id('inbox_notice')
        }
        ErrorLine({
          text: this.error,
          onDismiss: () => {
            this.error = '';
          }
        })
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .padding({ left: 12, right: 12, top: 10, bottom: 6 })

      List({ space: 8 }) {
        if (this.loaded && this.items.length === 0) {
          ListItem() {
            Text(this.onlyPending ? '没有待处理的。' : '收件箱是空的。分身的上报经心跳读进来、过宪章闸后放在这里。')
              .fontSize(14)
              .fontColor(this.p.textMuted)
              .id('inbox_empty')
          }
        }
        ForEach(this.items, (it: InboxEntry) => {
          ListItem() {
            this.itemCard(it)
          }
        }, (it: InboxEntry) => `${it.id}|${it.status}|${it.overdue}`)
      }
      .layoutWeight(1)
      .width('100%')
      .padding({ left: 12, right: 12, bottom: 12 })
      .id('inbox_list')
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.p.surface0)
  }
}
