// 电脑上的会话（UI-CONTRACT §1.18 B、H，照安卓 ui/remote/RemoteSessions.kt）：盖在远程对话页上的抽屉。
// 和手机本机的会话分开列，每项标「来自 <电脑名>」。
// - 打开时取第一页，「加载更多」按 nextCursor 往下取；对方不支持 session/list 时给说明，仍然可以新建；
// - 新建先不填 cwd；对方没给默认目录（REMOTE_CWD_REQUIRED）时请用户填，或者从列表里某个会话的 cwd 选；
// - 点某个会话（或新建成功）调 onOpen，载入由调用方做（store.openFromSheet）。
import { RemoteHello, RemoteSessionItem } from '../../engine/EngineApi';
import { Palette, paletteFor } from '../../common/Theme';
import { MemBadge, MemChip } from '../ledger/MemWidgets';
import { mixColor } from '../Widgets';
import { remoteStore, RemoteSoulStore } from './RemoteSoulStore';

@Extend(Button)
function sheetButton(bg: string, fg: string) {
  .backgroundColor(bg)
  .fontColor(fg)
  .fontSize(13)
  .height(34)
}

/** updatedAt 是电脑端给的 ISO 8601 原文：换成本地时间；解析不了就原样显示。 */
function updatedText(raw: string): string {
  const t = new Date(raw);
  if (isNaN(t.getTime())) {
    return `更新于 ${raw}`;
  }
  const pad = (n: number): string => n < 10 ? `0${n}` : `${n}`;
  const md = `${t.getMonth() + 1}月${t.getDate()}日 ${pad(t.getHours())}:${pad(t.getMinutes())}`;
  return t.getFullYear() === new Date().getFullYear() ? `更新于 ${md}` : `更新于 ${t.getFullYear()}年${md}`;
}

/** 会话 id 的尾巴。 */
function tail(id: string, n: number): string {
  return id.length > n ? id.substring(id.length - n) : id;
}

@Component
export struct RemoteSessionsSheet {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** RemoteSoulStore 的 REMOTE_REV_KEY。 */
  @StorageProp('remoteRev') @Watch('onRev') rev: number = 0;
  /** RemoteSoulStore 的 REMOTE_SESSION_KEY：当前会话。 */
  @StorageProp('remoteSession') currentSid: string = '';
  /** 点了「新建会话」、还没有结果。 */
  @State creating: boolean = false;
  @State askCwd: boolean = false;
  @State cwdText: string = '';
  onOpen: (sessionId: string) => void = (sessionId: string) => {};
  onDismiss: () => void = () => {};
  private store: RemoteSoulStore = remoteStore();
  /** 上次看到的「连上了、对方能列会话」：从否变成是时取第一页。 */
  private wasReady: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.store.syncEngine();
    // 打开抽屉、连上以后取第一页（每次打开都重取，列表跟着电脑走）
    this.maybeLoad();
  }

  onRev(): void {
    this.maybeLoad();
  }

  maybeLoad(): void {
    const ready = this.store.connected() && this.canList();
    if (ready && !this.wasReady) {
      this.store.loadSessions(false);
    }
    this.wasReady = ready;
  }

  /** 读一次 rev 建立依赖。 */
  hello(): RemoteHello | null {
    return this.rev >= 0 ? this.store.info : null;
  }

  isConnected(): boolean {
    return this.rev >= 0 && this.store.connected();
  }

  /** 握手时就知道对方支不支持 session/list；还没握手过时先试着取。 */
  canList(): boolean {
    const i = this.hello();
    return i === null || i.listSessions;
  }

  /** 对方既不能载入历史也不能接回：只能看本次连接里开的会话。 */
  cannotLoad(): boolean {
    const i = this.hello();
    return i !== null && !i.loadSession && !i.resume;
  }

  fromName(): string {
    const n = this.rev >= 0 ? this.store.desktopName() : null;
    return n !== null ? n : '电脑';
  }

  /** 当前会话：App 自己记的（open / newSession 立刻写）优先；status 里的只在连接状态变时更新，可能是旧的。 */
  current(): string {
    if (this.currentSid.length > 0) {
      return this.currentSid;
    }
    const s = this.rev >= 0 ? this.store.status : null;
    return s !== null && s.currentSessionId !== undefined ? s.currentSessionId : '';
  }

  /** 按 sessionId 去重：对方一页里给了重复的 id 时，列表的 key 重复会出错。 */
  rows(): RemoteSessionItem[] {
    if (this.rev < 0) {
      return [];
    }
    const seen = new Set<string>();
    const out: RemoteSessionItem[] = [];
    for (const s of this.store.sessions) {
      if (!seen.has(s.sessionId)) {
        seen.add(s.sessionId);
        out.push(s);
      }
    }
    return out;
  }

  rowEnabled(s: RemoteSessionItem): boolean {
    // 不能载入的对方：只有本次连接里开过（内存里有）的才点得开
    return !this.cannotLoad() || this.store.timeline(s.sessionId).loaded;
  }

  rowKey(s: RemoteSessionItem): string {
    return `${s.sessionId}|${s.sessionId === this.current()}|${this.rowEnabled(s)}|${s.title ?? ''}|${s.updatedAt ?? ''}`;
  }

  errorText(): string {
    return this.rev >= 0 ? this.store.error : '';
  }

  emptyText(): string {
    if (this.rows().length > 0 || !this.isConnected() || !this.canList()) {
      return '';
    }
    if (this.store.sessionsLoaded) {
      return '电脑上还没有会话，点「新建会话」开一个。';
    }
    return this.store.busy() ? '读取中……' : '';
  }

  hasMore(): boolean {
    return this.rev >= 0 && this.store.nextCursor !== null;
  }

  /** 可选的目录：列表里各会话的 cwd（§1.18 B：界面可以拿 remoteSessions 里某个会话的 cwd 来填）。 */
  cwdPicks(): string[] {
    const out: string[] = [];
    for (const s of this.rows()) {
      if (s.cwd.trim().length > 0 && !out.includes(s.cwd) && out.length < 6) {
        out.push(s.cwd);
      }
    }
    return out;
  }

  async create(cwd: string | null): Promise<void> {
    this.store.dismissError();
    this.creating = true;
    const id = await this.store.newSession(cwd);
    this.creating = false;
    if (id !== null) {
      this.onOpen(id);
      return;
    }
    // 新建失败：对方没给默认工作目录（REMOTE_CWD_REQUIRED）就请用户填，别的错照常显示
    if (this.store.errorCode === 'REMOTE_CWD_REQUIRED') {
      this.store.dismissError();
      this.cwdText = '';
      this.askCwd = true;
    }
  }

  /** 一行远程会话：标题、cwd、更新时间，标「来自 <电脑名>」；当前会话高亮。 */
  @Builder
  sessionRow(s: RemoteSessionItem, index: number) {
    Row({ space: 10 }) {
      Column({ space: 2 }) {
        Text(s.title !== undefined && s.title.trim().length > 0 ? s.title : `未命名会话 · ${tail(s.sessionId, 8)}`)
          .fontSize(15)
          .fontColor(this.rowEnabled(s) ? this.p.textPrimary : this.p.textMuted)
          .fontWeight(s.sessionId === this.current() ? FontWeight.Bold : FontWeight.Normal)
          .maxLines(2)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
        if (s.cwd.trim().length > 0) {
          Text(s.cwd)
            .fontSize(11)
            .fontFamily('monospace')
            .fontColor(this.p.textMuted)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
        }
        Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) {
          MemBadge({ text: `来自 ${this.fromName()}`, badgeColor: this.p.accentSecondary })
          if (s.updatedAt !== undefined) {
            Text(updatedText(s.updatedAt ?? ''))
              .fontSize(11)
              .fontColor(this.p.textMuted)
              .maxLines(1)
              .margin({ right: 6, bottom: 4 })
          }
          if (!this.rowEnabled(s)) {
            Text('打不开')
              .fontSize(11)
              .fontColor(this.p.warn)
              .margin({ bottom: 4 })
          }
        }
      }
      .alignItems(HorizontalAlign.Start)
      .layoutWeight(1)
      if (s.sessionId === this.current()) {
        MemBadge({ text: '当前', badgeColor: this.p.accentPrimary })
      }
    }
    .width('100%')
    .constraintSize({ minHeight: 56 })
    .padding({ left: 12, right: 12, top: 8, bottom: 8 })
    .backgroundColor(s.sessionId === this.current() ? mixColor(this.p.surface2, this.p.accentPrimary, 0.14) : this.p.surface2)
    .borderRadius(10)
    .border({ width: { left: s.sessionId === this.current() ? 3 : 0 }, color: this.p.accentPrimary, radius: 10 })
    .enabled(this.rowEnabled(s))
    .onClick(() => {
      this.onOpen(s.sessionId);
    })
    .id(`remote_session_${index}`)
  }

  /** 新会话开在电脑上哪个目录（安卓是 AlertDialog；这里盖在抽屉上）。 */
  @Builder
  cwdDialog() {
    Column() {
      Column({ space: 8 }) {
        Text('新会话开在电脑上哪个目录')
          .fontSize(17)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.textPrimary)
        Text(`「${this.fromName()}」没给默认工作目录。填一个电脑上的目录，或者从已有会话用过的目录里选一个。`)
          .fontSize(13)
          .fontColor(this.p.textSecondary)
        Text('工作目录（电脑上的完整路径）')
          .fontSize(13)
          .fontColor(this.p.textSecondary)
        TextInput({ text: this.cwdText })
          .onChange((v: string) => {
            this.cwdText = v;
          })
          .id('remote_cwd_input')
        if (this.cwdPicks().length > 0) {
          Text('已有会话用过的目录')
            .fontSize(11)
            .fontColor(this.p.textMuted)
          ForEach(this.cwdPicks(), (c: string, i: number) => {
            MemChip({
              label: c,
              selected: c === this.cwdText,
              chipId: `remote_cwd_pick_${i}`,
              onTap: () => {
                this.cwdText = c;
              }
            })
          }, (c: string, i: number) => `${i}:${c}`)
        }
        Row({ space: 8 }) {
          Button('新建')
            .sheetButton(this.p.accentPrimary, this.p.onAccent)
            .enabled(this.cwdText.trim().length > 0)
            .opacity(this.cwdText.trim().length > 0 ? 1 : 0.45)
            .onClick(() => {
              this.askCwd = false;
              this.create(this.cwdText.trim());
            })
            .id('remote_cwd_confirm')
          Button('算了')
            .sheetButton(this.p.surface2, this.p.textPrimary)
            .onClick(() => {
              this.askCwd = false;
            })
            .id('remote_cwd_cancel')
        }
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .padding(16)
      .backgroundColor(this.p.surface1)
      .borderRadius(this.p.cardRadius)
      .id('remote_cwd_dialog')
    }
    .width('100%')
    .height('100%')
    .justifyContent(FlexAlign.Center)
    .padding(20)
    .backgroundColor('#80000000')
    .hitTestBehavior(HitTestMode.Block)
    .onClick(() => {
      // 只为挡住下面的抽屉
    })
  }

  build() {
    Stack() {
      Column({ space: 8 }) {
        Row({ space: 8 }) {
          Column({ space: 2 }) {
            Text('电脑上的会话')
              .fontSize(18)
              .fontWeight(FontWeight.Bold)
              .fontColor(this.p.textPrimary)
            Text('和手机本机的会话分开列')
              .fontSize(12)
              .fontColor(this.p.textMuted)
          }
          .alignItems(HorizontalAlign.Start)
          .layoutWeight(1)
          Button(this.creating ? '新建中…' : '+ 新建会话')
            .sheetButton(this.p.accentPrimary, this.p.onAccent)
            .enabled(this.isConnected() && !this.creating)
            .opacity(this.isConnected() && !this.creating ? 1 : 0.45)
            .onClick(() => {
              this.create(null);
            })
            .id('remote_new_session')
          Button('关闭')
            .sheetButton(this.p.surface2, this.p.textPrimary)
            .onClick(() => {
              this.onDismiss();
            })
            .id('remote_sessions_close')
        }
        .width('100%')

        List({ space: 8 }) {
          if (!this.isConnected()) {
            ListItem() {
              Text('还没连上电脑：连上以后才能列出、新建会话。')
                .fontSize(13)
                .fontColor(this.p.warn)
                .id('remote_sessions_offline')
            }
          }
          if (!this.canList()) {
            ListItem() {
              Text(`「${this.fromName()}」上的 agent 不支持列出会话（session/list）：看不到电脑上已有的会话，这里只有这次连接里新开的；仍然可以新建。`)
                .fontSize(13)
                .fontColor(this.p.warn)
                .id('remote_sessions_unsupported')
            }
          }
          if (this.cannotLoad()) {
            ListItem() {
              Text(`「${this.fromName()}」上的 agent 不能载入历史、也不能接回会话：只能看这次连接里开的会话。`)
                .fontSize(13)
                .fontColor(this.p.warn)
            }
          }
          if (this.errorText().length > 0) {
            ListItem() {
              Row({ space: 8 }) {
                Text(this.errorText())
                  .fontSize(13)
                  .fontColor(this.p.err)
                  .layoutWeight(1)
                  .id('remote_sessions_error')
                Button('知道了')
                  .sheetButton(this.p.surface2, this.p.textPrimary)
                  .onClick(() => {
                    this.store.dismissError();
                  })
              }
              .width('100%')
            }
          }
          ForEach(this.rows(), (s: RemoteSessionItem, i: number) => {
            ListItem() {
              this.sessionRow(s, i)
            }
          }, (s: RemoteSessionItem) => this.rowKey(s))
          if (this.emptyText().length > 0) {
            ListItem() {
              Text(this.emptyText())
                .fontSize(13)
                .fontColor(this.p.textSecondary)
                .id('remote_sessions_empty')
            }
          }
          if (this.hasMore()) {
            ListItem() {
              Button('加载更多')
                .sheetButton(this.p.surface2, this.p.accentPrimary)
                .enabled(this.isConnected() && !this.store.busy())
                .onClick(() => {
                  this.store.loadSessions(true);
                })
                .id('remote_sessions_more')
            }
          }
        }
        .layoutWeight(1)
        .width('100%')
        .id('remote_sessions')
      }
      .padding(12)
      .width('100%')
      .height('100%')
      .backgroundColor(this.p.surface0)
      .id('remote_sessions_sheet')

      if (this.askCwd) {
        this.cwdDialog()
      }
    }
    .width('100%')
    .height('100%')
  }
}
