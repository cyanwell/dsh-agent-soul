// 底栏「对话」：当前会话、历史帧、进行中的回合（流式、停止、插话）、思考和工具折叠、ask_user、审批、会话列表。
// 红线（同安卓）：结果不明永不自动重发；一个会话同时只有一个回合，回合进行中再发是插话。
import {
  ApprovalPrompt,
  AskPrompt,
  AskReply,
  AskReplyKind,
  EndKind,
  EngineApi,
  FrameItem,
  PhaseKind,
  SessionItem,
  ToolRun,
  TurnControl,
  TurnEnd,
  TurnPhase,
  TurnSink,
  TurnUpdate,
  UpdateKind,
  askReply,
  describeError,
  phaseOf
} from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { beginTurnBackground, endTurnBackground } from '../common/BackgroundTurn';
import { ChatItem, eventLabel, groupFrames, mergeTool, phaseLabel, shortTime } from '../common/Logic';
import { forgetSession, renameSession, sessionTitle } from '../common/SessionTitles';
import { Palette, paletteFor } from '../common/Theme';
import { Collapsible, ErrorLine, ToolGroup } from './Widgets';

@Extend(Button)
function primaryButton(p: Palette) {
  .backgroundColor(p.accentPrimary)
  .fontColor(p.onAccent)
  .fontSize(14)
  .height(36)
}

@Extend(Button)
function plainButton(p: Palette) {
  .backgroundColor(p.surface2)
  .fontColor(p.textPrimary)
  .fontSize(13)
  .height(32)
}

const EMPTY_ASK: AskPrompt = { id: '', question: '', options: [], allowFreeText: true };

function endMessage(end: TurnEnd | undefined): string {
  if (end === undefined) {
    return '';
  }
  if (end.kind === EndKind.Failed) {
    return `出错了：${end.detail.length > 0 ? end.detail : '回合失败'}`;
  }
  if (end.kind === EndKind.Interrupted) {
    return '上一个回合被中断了（不会自动重发）';
  }
  if (end.kind === EndKind.Unconfirmed) {
    return '上一次请求发出后结果不明（不会自动重发）';
  }
  if (end.kind === EndKind.StepLimit) {
    return '步数到了本轮上限';
  }
  if (end.kind === EndKind.LoopFused) {
    return '检测到重复调用，已熔断';
  }
  return '';
}

@Component
export struct ChatView {
  @StorageProp('isDark') isDark: boolean = false;
  goSettings: () => void = () => {};

  @State sessions: SessionItem[] = [];
  @State currentId: string = '';
  @State items: ChatItem[] = [];
  @State liveOn: boolean = false;
  @State liveUser: string = '';
  @State livePhase: TurnPhase = phaseOf(PhaseKind.Queued, 0, '');
  @State liveText: string = '';
  @State liveReasoning: string = '';
  @State liveTools: ToolRun[] = [];
  @State error: string = '';
  @State readinessLoaded: boolean = false;
  @State ready: boolean = false;
  @State notReadyReason: string = '';
  @State input: string = '';
  @State showSessions: boolean = false;
  @State askOn: boolean = false;
  @State ask: AskPrompt = EMPTY_ASK;
  @State askText: string = '';
  @State titlesVersion: number = 0;
  @State renamingId: string = '';
  @State renameText: string = '';
  @State deletingId: string = '';
  @State deleteText: string = '';

  private engine: EngineApi = getEngine();
  private scroller: Scroller = new Scroller();
  private control: TurnControl | null = null;
  private started: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  aboutToAppear(): void {
    this.start();
  }

  // —— 逻辑 ——

  async start(): Promise<void> {
    await this.refreshReadiness();
    if (this.started) {
      return;
    }
    this.started = true;
    await this.reloadSessions();
    if (this.currentId.length === 0) {
      if (this.sessions.length > 0) {
        await this.open(this.sessions[0].id);
      } else {
        await this.newSession();
      }
    }
  }

  async refreshReadiness(): Promise<void> {
    try {
      const s = await this.engine.status();
      this.ready = s.llm.ready;
      this.notReadyReason = s.llm.reason ?? '模型没配好';
      this.readinessLoaded = true;
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  async reloadSessions(): Promise<void> {
    try {
      this.sessions = await this.engine.listSessions();
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  async open(id: string): Promise<void> {
    if (this.liveOn) {
      return;
    }
    if (this.currentId !== id) {
      this.currentId = id;
      this.items = [];
      this.error = '';
    }
    await this.loadFrames();
  }

  async loadFrames(): Promise<void> {
    if (this.currentId.length === 0) {
      return;
    }
    try {
      const b = await this.engine.frames(this.currentId, 200);
      this.items = groupFrames(b.frames);
      this.scrollToBottom();
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  async newSession(): Promise<void> {
    if (this.liveOn) {
      return;
    }
    try {
      const s = await this.engine.createSession();
      await this.reloadSessions();
      await this.open(s.id);
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  async confirmDelete(s: SessionItem): Promise<void> {
    const title = sessionTitle(s);
    const typed = this.deleteText.trim();
    this.deletingId = '';
    if (typed !== title) {
      this.error = '输入的会话名对不上，没有删。';
      return;
    }
    try {
      await this.engine.deleteSession(s.id);
      forgetSession(s.id);
      this.titlesVersion += 1;
      await this.reloadSessions();
      if (this.currentId === s.id) {
        this.currentId = '';
        this.items = [];
        if (this.sessions.length > 0) {
          await this.open(this.sessions[0].id);
        } else {
          await this.newSession();
        }
      }
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  currentTitle(): string {
    const v = this.titlesVersion;
    const s = this.sessions.find((x: SessionItem) => x.id === this.currentId);
    if (s === undefined || v < 0) {
      return '对话';
    }
    return sessionTitle(s);
  }

  placeholder(): string {
    if (!this.ready) {
      return '模型没配好';
    }
    return this.liveOn ? '插话纠偏……' : '说点什么';
  }

  scrollToBottom(): void {
    setTimeout(() => {
      this.scroller.scrollEdge(Edge.Bottom);
    }, 30);
  }

  /** 发送：没有回合在跑就开新回合；回合在跑就是插话。 */
  send(): void {
    const text = this.input.trim();
    if (text.length === 0 || this.currentId.length === 0) {
      return;
    }
    if (this.liveOn) {
      if (this.control !== null) {
        try {
          this.control.steer(text);
          this.input = '';
        } catch (e) {
          this.error = describeError(e as Error);
        }
      }
      return;
    }
    this.input = '';
    this.error = '';
    this.liveUser = text;
    this.liveText = '';
    this.liveReasoning = '';
    this.liveTools = [];
    this.livePhase = phaseOf(PhaseKind.Queued, 0, '');
    this.liveOn = true;
    // 回合进行中切到后台：申请短时任务把这一轮跑完，回合结束时归还
    beginTurnBackground();
    this.runTurn(this.currentId, text);
  }

  async runTurn(sessionId: string, text: string): Promise<void> {
    const sink: TurnSink = {
      onUpdate: (u: TurnUpdate) => {
        this.apply(u);
      }
    };
    try {
      this.control = await this.engine.startTurn(sessionId, text, sink);
    } catch (e) {
      this.error = describeError(e as Error);
      // 没开起来：原文还回输入框（不自动重发）
      if (this.input.length === 0) {
        this.input = text;
      }
      await this.finishLive();
    }
  }

  apply(u: TurnUpdate): void {
    if (!this.liveOn) {
      return;
    }
    if (u.kind === UpdateKind.Phase && u.phase !== undefined) {
      this.livePhase = u.phase as TurnPhase;
    } else if (u.kind === UpdateKind.Text) {
      this.liveText = this.liveText + (u.text ?? '');
      this.scrollToBottom();
    } else if (u.kind === UpdateKind.Reasoning) {
      this.liveReasoning = this.liveReasoning + (u.text ?? '');
    } else if (u.kind === UpdateKind.Tool && u.tool !== undefined) {
      this.liveTools = mergeTool(this.liveTools, u.tool as ToolRun);
    } else if (u.kind === UpdateKind.Ask && u.ask !== undefined) {
      this.ask = u.ask as AskPrompt;
      this.askText = '';
      this.askOn = true;
    } else if (u.kind === UpdateKind.Approval && u.approval !== undefined) {
      this.showApproval(u.approval as ApprovalPrompt);
    } else if (u.kind === UpdateKind.Finished) {
      this.error = endMessage(u.end);
      this.finishLive();
    }
  }

  async finishLive(): Promise<void> {
    endTurnBackground();
    this.control = null;
    this.liveOn = false;
    this.askOn = false;
    await this.loadFrames();
    await this.reloadSessions();
    await this.refreshReadiness();
  }

  stop(): void {
    if (this.control !== null) {
      this.control.cancel();
    }
  }

  answer(r: AskReply): void {
    this.askOn = false;
    if (this.control === null) {
      return;
    }
    try {
      this.control.answer(this.ask.id, r);
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  approve(id: string, allow: boolean): void {
    if (this.control === null) {
      return;
    }
    try {
      this.control.approve(id, allow);
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  showApproval(a: ApprovalPrompt): void {
    AlertDialog.show({
      title: `需要你批准（${a.level}）`,
      message: `工具：${a.tool}\n${a.argsPreview}\n${a.expiresInSec} 秒内有效；批准一次只对这一次调用有效。`,
      autoCancel: false,
      primaryButton: {
        value: '批准',
        action: () => {
          this.approve(a.id, true);
        }
      },
      secondaryButton: {
        value: '拒绝',
        action: () => {
          this.approve(a.id, false);
        }
      }
    });
  }

  // —— 界面 ——

  @Builder
  userBubble(text: string, steer: boolean) {
    Column({ space: 2 }) {
      if (steer) {
        Text('实时插话')
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }
      Text(text)
        .fontSize(15)
        .fontColor(this.p.onAccent)
        .padding({ left: 12, right: 12, top: 8, bottom: 8 })
        .backgroundColor(this.p.accentPrimary)
        .borderRadius(14)
        .copyOption(CopyOptions.LocalDevice)
    }
    .alignItems(HorizontalAlign.End)
    .width('100%')
    .padding({ left: 40 })
    .id('user_bubble')
  }

  @Builder
  assistantText(text: string, streaming: boolean) {
    Text(text)
      .fontSize(15)
      .fontColor(this.p.textPrimary)
      .padding({ left: 12, right: 12, top: 8, bottom: 8 })
      .backgroundColor(this.p.surface1)
      .borderRadius(14)
      .width('100%')
      .copyOption(CopyOptions.LocalDevice)
      .id(streaming ? 'assistant_streaming' : 'assistant_text')
  }

  @Builder
  notice(title: string, text: string, color: string) {
    Column({ space: 4 }) {
      Text(title)
        .fontSize(13)
        .fontWeight(FontWeight.Bold)
        .fontColor(color)
      if (text.length > 0) {
        Text(text)
          .fontSize(13)
          .fontColor(this.p.textSecondary)
          .copyOption(CopyOptions.LocalDevice)
      }
    }
    .alignItems(HorizontalAlign.Start)
    .padding(10)
    .width('100%')
    .backgroundColor(this.p.surface1)
    .borderRadius(10)
    .border({ width: { left: 3 }, color: color })
    .id('notice_card')
  }

  @Builder
  frameView(f: FrameItem) {
    if (f.kind === 'user') {
      this.userBubble(f.text, f.steer)
    } else if (f.kind === 'assistant') {
      this.assistantText(f.text, false)
    } else if (f.kind === 'error') {
      this.notice('出错了', f.text, this.p.err)
    } else if (f.kind === 'summary') {
      Collapsible({ title: `检查点 · 上下文换气整理（${f.text.length} 字）`, body: f.text })
    } else if (f.kind === 'event') {
      this.notice(eventLabel(f.subKind), f.text, this.p.info)
    }
  }

  @Builder
  itemView(it: ChatItem) {
    if (it.tools !== undefined) {
      ToolGroup({ calls: it.tools as ToolRun[] })
    } else if (it.frame !== undefined) {
      this.frameView(it.frame as FrameItem)
    }
  }

  @Builder
  liveView() {
    Column({ space: 10 }) {
      // liveUser 在 liveOn 变真之前就设好了，这里按值传没问题
      this.userBubble(this.liveUser, false)
      if (this.liveReasoning.length > 0) {
        Collapsible({ title: `深度思考 · 推理中（${this.liveReasoning.length} 字）`, body: this.liveReasoning })
      }
      if (this.liveTools.length > 0) {
        ToolGroup({ calls: this.liveTools })
      }
      if (this.liveText.length === 0) {
        Row({ space: 6 }) {
          LoadingProgress()
            .width(18)
            .height(18)
          Text('正在组织回复')
            .fontSize(13)
            .fontColor(this.p.textMuted)
        }
      } else {
        // 直接读 this.liveText（@Builder 参数按值传，流式文字不会刷新进去）
        Text(this.liveText)
          .fontSize(15)
          .fontColor(this.p.textPrimary)
          .padding({ left: 12, right: 12, top: 8, bottom: 8 })
          .backgroundColor(this.p.surface1)
          .borderRadius(14)
          .width('100%')
          .copyOption(CopyOptions.LocalDevice)
          .id('assistant_streaming')
      }
    }
    .width('100%')
    .id('live_turn')
  }

  @Builder
  sessionRow(s: SessionItem) {
    Column({ space: 6 }) {
      Row({ space: 6 }) {
        Column({ space: 2 }) {
          Text(sessionTitle(s))
            .fontSize(15)
            .fontColor(s.id === this.currentId ? this.p.accentPrimary : this.p.textPrimary)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
          Text(`${s.frames} 帧 · ${s.activeTurn !== undefined ? '生成中' : shortTime(s.updatedAt)}`)
            .fontSize(12)
            .fontColor(this.p.textMuted)
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)
        .onClick(() => {
          if (this.liveOn && s.id !== this.currentId) {
            return;
          }
          this.showSessions = false;
          this.open(s.id);
        })
        Button('重命名')
          .plainButton(this.p)
          .onClick(() => {
            this.deletingId = '';
            this.renamingId = s.id;
            this.renameText = sessionTitle(s);
          })
        Button('删除')
          .plainButton(this.p)
          .fontColor(this.p.err)
          .onClick(() => {
            this.renamingId = '';
            this.deletingId = s.id;
            this.deleteText = '';
          })
      }
      .width('100%')
      if (this.renamingId === s.id) {
        Column({ space: 6 }) {
          Text('只改这台手机上的显示名（最多 40 字），不改会话本身；清空就恢复原标题。')
            .fontSize(12)
            .fontColor(this.p.textMuted)
          TextInput({ text: this.renameText, placeholder: '会话名' })
            .onChange((v: string) => {
              this.renameText = v;
            })
            .id('rename_field')
          Row({ space: 8 }) {
            Button('保存')
              .primaryButton(this.p)
              .onClick(() => {
                renameSession(s.id, this.renameText);
                this.renamingId = '';
                this.titlesVersion += 1;
              })
            Button('取消')
              .plainButton(this.p)
              .onClick(() => {
                this.renamingId = '';
              })
          }
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
      }
      if (this.deletingId === s.id) {
        Column({ space: 6 }) {
          Text(`删掉就找不回来了。请输入会话名「${sessionTitle(s)}」确认。`)
            .fontSize(12)
            .fontColor(this.p.err)
          TextInput({ text: this.deleteText, placeholder: '会话名' })
            .onChange((v: string) => {
              this.deleteText = v;
            })
            .id('delete_confirm_field')
          Row({ space: 8 }) {
            Button('删除')
              .primaryButton(this.p)
              .backgroundColor(this.p.err)
              .onClick(() => {
                this.confirmDelete(s);
              })
            Button('算了')
              .plainButton(this.p)
              .onClick(() => {
                this.deletingId = '';
              })
          }
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
      }
    }
    .padding(10)
    .backgroundColor(this.p.surface1)
    .borderRadius(10)
    .width('100%')
  }

  @Builder
  sessionsPanel() {
    Column({ space: 8 }) {
      Row() {
        Text('会话列表')
          .fontSize(18)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
        Button('关闭')
          .plainButton(this.p)
          .onClick(() => {
            this.showSessions = false;
          })
      }
      .width('100%')
      Button('+ 新会话')
        .primaryButton(this.p)
        .enabled(!this.liveOn)
        .onClick(() => {
          this.showSessions = false;
          this.newSession();
        })
        .id('sessions_new')
      List({ space: 6 }) {
        if (this.sessions.length === 0) {
          ListItem() {
            Text('暂无匹配会话，点「+ 新会话」开启对话')
              .fontSize(13)
              .fontColor(this.p.textMuted)
          }
        }
        ForEach(this.sessions, (s: SessionItem) => {
          ListItem() {
            this.sessionRow(s)
          }
        }, (s: SessionItem) => `${s.id}|${this.titlesVersion}|${s.updatedAt}|${s.frames}`)
      }
      .layoutWeight(1)
      .width('100%')
    }
    .padding(12)
    .width('100%')
    .height('100%')
    .backgroundColor(this.p.surface0)
    .id('sessions_panel')
  }

  @Builder
  askPanel() {
    Column({ space: 10 }) {
      Text('待你拍板 · ask_user')
        .fontSize(13)
        .fontColor(this.p.textMuted)
      Text(this.ask.question)
        .fontSize(16)
        .fontColor(this.p.textPrimary)
      ForEach(this.ask.options, (o: string, i: number) => {
        Button(o)
          .plainButton(this.p)
          .width('100%')
          .onClick(() => {
            this.answer(askReply(AskReplyKind.Choice, i, ''));
          })
          .id(`ask_option_${i}`)
      }, (o: string, i: number) => `${i}:${o}`)
      if (this.ask.allowFreeText || this.ask.options.length === 0) {
        TextArea({ text: this.askText, placeholder: '输入自定义回答…' })
          .onChange((v: string) => {
            this.askText = v;
          })
          .id('ask_text')
        Button('回答')
          .primaryButton(this.p)
          .enabled(this.askText.trim().length > 0)
          .onClick(() => {
            this.answer(askReply(AskReplyKind.Text, 0, this.askText));
          })
          .id('ask_submit')
      }
      Button('不回答')
        .plainButton(this.p)
        .onClick(() => {
          this.answer(askReply(AskReplyKind.Dismissed, 0, ''));
        })
    }
    .alignItems(HorizontalAlign.Start)
    .padding(24)
    .width('100%')
    .height('100%')
    .backgroundColor(this.p.surface0)
    .id('ask_panel')
  }

  build() {
    Stack() {
      Column() {
        Row({ space: 8 }) {
          Button('会话')
            .plainButton(this.p)
            .onClick(() => {
              this.showSessions = true;
            })
            .id('chat_sessions')
          Text(this.currentTitle())
            .fontSize(17)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.p.textPrimary)
            .textAlign(TextAlign.Center)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .layoutWeight(1)
          Button('新会话')
            .plainButton(this.p)
            .enabled(!this.liveOn)
            .onClick(() => {
              this.newSession();
            })
            .id('chat_new_session')
        }
        .width('100%')
        .padding({ left: 12, right: 12, top: 8, bottom: 8 })

        if (this.readinessLoaded && !this.ready) {
          Row({ space: 8 }) {
            Column({ space: 2 }) {
              Text('还不能对话')
                .fontSize(14)
                .fontWeight(FontWeight.Bold)
                .fontColor(this.p.warn)
              Text(this.notReadyReason)
                .fontSize(12)
                .fontColor(this.p.warn)
            }
            .alignItems(HorizontalAlign.Start)
            .layoutWeight(1)
            Button('去设置')
              .plainButton(this.p)
              .onClick(() => {
                this.goSettings();
              })
              .id('chat_go_settings')
          }
          .width('100%')
          .padding(10)
          .backgroundColor(this.p.surface2)
          .id('chat_not_ready')
        }

        List({ scroller: this.scroller, space: 10 }) {
          if (this.items.length === 0 && !this.liveOn) {
            ListItem() {
              Text('新对话空间')
                .fontSize(15)
                .fontColor(this.p.textMuted)
                .width('100%')
                .textAlign(TextAlign.Center)
                .margin({ top: 40 })
            }
          }
          ForEach(this.items, (it: ChatItem) => {
            ListItem() {
              this.itemView(it)
            }
          }, (it: ChatItem) => it.key)
          if (this.liveOn) {
            ListItem() {
              this.liveView()
            }
          }
        }
        .layoutWeight(1)
        .width('100%')
        .padding({ left: 12, right: 12 })
        .id('chat_list')

        if (this.liveOn) {
          Text(phaseLabel(this.livePhase))
            .fontSize(12)
            .fontColor(this.p.textMuted)
            .width('100%')
            .padding({ left: 12, right: 12 })
            .id('chat_phase')
        }
        ErrorLine({
          text: this.error,
          onDismiss: () => {
            this.error = '';
          }
        })
          .padding({ left: 12, right: 12 })

        Row({ space: 8 }) {
          TextArea({ placeholder: this.placeholder(), text: this.input })
            .layoutWeight(1)
            .constraintSize({ maxHeight: 120 })
            .enabled(this.ready)
            .onChange((v: string) => {
              this.input = v;
            })
            .id('chat_input')
          if (this.liveOn) {
            Button('停止')
              .plainButton(this.p)
              .fontColor(this.p.err)
              .onClick(() => {
                this.stop();
              })
              .id('chat_stop')
          }
          Button(this.liveOn ? '插话' : '发送')
            .primaryButton(this.p)
            .enabled(this.ready && this.input.trim().length > 0)
            .onClick(() => {
              this.send();
            })
            .id('chat_send')
        }
        .width('100%')
        .padding({ left: 12, right: 12, top: 8, bottom: 8 })
        .backgroundColor(this.p.surface1)
      }
      .width('100%')
      .height('100%')
      .backgroundColor(this.p.surface0)

      if (this.showSessions) {
        this.sessionsPanel()
      }
      if (this.askOn) {
        this.askPanel()
      }
    }
    .width('100%')
    .height('100%')
  }
}
