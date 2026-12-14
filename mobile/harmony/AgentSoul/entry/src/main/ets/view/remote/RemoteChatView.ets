// 远程模式下的对话页（UI-CONTRACT §1.18，照安卓 ui/remote/RemoteChatScreen.kt）：对话在电脑上的 soul 那边跑，手机只当界面。
// - 当前会话取 AppStorage 的 remoteSession；进页面时没连上就用记下的地址自动连（store.ensureConnected），
//   连上后载入当前会话。冷启动在远程模式下也走这条路；
// - 电脑离线时显示断开、重连倒计时、Paused 和原因，绝不落回本机灵魂（H 节）；要用本机灵魂，用户自己点顶栏的切换；
// - 只发文字；结果不明时不自动重发，给手动「重发」（同一个 requestId，对方没声明扩展时先确认「可能会重复发送」）。
// 状态都在 RemoteSoulStore 里，这里只读它（绑 AppStorage 的 remoteRev）、经它做动作。引擎重启时它会清状态并重连。
// 会话抽屉、配置项选择、重发确认都画成盖在页面上的面板（安卓是 BottomSheet / Dropdown / AlertDialog）。
// 和设置页的「远程灵魂」可能同时在树上（底栏各页都留着）：这页的保护等级、错误行用 remote_chat_* 的 id，免得重名。
import {
  ElicitReply,
  RemoteChoiceInfo,
  RemoteConfigInfo,
  RemoteElicitationInfo,
  RemoteHello,
  RemoteItemType,
  RemoteLinkState,
  RemoteLinkStatus,
  RemoteOptionInfo,
  RemotePermissionInfo,
  RemotePlanStep,
  RemoteProtectionKind,
  RemoteSessionItem,
  RemoteTurnEndInfo
} from '../../engine/EngineApi';
import { Palette, paletteFor } from '../../common/Theme';
import { MemBadge, MemChip } from '../ledger/MemWidgets';
import { mixColor } from '../Widgets';
import { RemoteElicitationCard, RemotePermissionCard } from './RemoteCards';
import { guessProtection, protectionLabel } from './RemoteConnectPage';
import { RemoteFormState } from './RemoteForm';
import { RemoteSessionsSheet } from './RemoteSessions';
import {
  RemoteRow,
  RemoteSoulStore,
  RemoteTimeline,
  newRequestId,
  rememberSentText,
  remoteCodeText,
  remoteStore,
  sentText
} from './RemoteSoulStore';
import { RemotePlanCard, RemoteTimelineItem, remoteUsageText } from './RemoteTimelineItems';
import { SoulModeSwitch } from './SoulModeSwitch';

/** 「载入前先列一页会话」最多等多久：列不出来也照样载入，缺 cwd 时错误横幅会说明。 */
const LIST_WAIT_MS: number = 5000;
/** 自动载入前最多等手上的动作多久。 */
const IDLE_WAIT_MS: number = 15000;
/** 引擎认为表单不合规、什么都没发（§1.18 E）。 */
const CODE_FORM_INVALID: string = 'REMOTE_FORM_INVALID';

@Extend(Button)
function rcButton(bg: string, fg: string) {
  .backgroundColor(bg)
  .fontColor(fg)
  .fontSize(13)
  .height(32)
}

/** 配置项的一个可选值。boolean 项合成「开 / 关」两项（值是 "true" / "false"）。 */
class ChoiceView {
  value: string;
  name: string;
  description: string;
  group: string;

  constructor(value: string, name: string, description: string, group: string) {
    this.value = value;
    this.name = name;
    this.description = description;
    this.group = group;
  }
}

/** 选择面板的一行：分组标题（choice 为 null）或一个选项。 */
class ChoiceRow {
  header: string;
  choice: ChoiceView | null;

  constructor(header: string, choice: ChoiceView | null) {
    this.header = header;
    this.choice = choice;
  }
}

function choicesOf(o: RemoteOptionInfo): ChoiceView[] {
  if (o.kind === 'boolean') {
    return [new ChoiceView('true', '开', '', ''), new ChoiceView('false', '关', '', '')];
  }
  return o.choices.map((c: RemoteChoiceInfo) => new ChoiceView(c.value, c.name, c.description ?? '', c.group ?? ''));
}

function configValueLabel(o: RemoteOptionInfo): string {
  const c = choicesOf(o).find((x: ChoiceView) => x.value === o.current);
  return c !== undefined ? c.name : o.current;
}

/** 按分组排（分组按第一次出现的顺序），没分组的在前面、不出标题。 */
function choiceRows(o: RemoteOptionInfo): ChoiceRow[] {
  const groups: string[] = [];
  const all = choicesOf(o);
  all.forEach((c: ChoiceView) => {
    if (!groups.includes(c.group)) {
      groups.push(c.group);
    }
  });
  const rows: ChoiceRow[] = [];
  groups.forEach((g: string) => {
    if (g.length > 0) {
      rows.push(new ChoiceRow(g, null));
    }
    all.filter((c: ChoiceView) => c.group === g).forEach((c: ChoiceView) => {
      rows.push(new ChoiceRow('', c));
    });
  });
  return rows;
}

function tail(id: string, n: number): string {
  return id.length > n ? id.substring(id.length - n) : id;
}

/** 横幅的种类。 */
enum NoticeTone {
  Info = 1,
  Warn = 2,
  Error = 3
}

@Component
export struct RemoteChatView {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** RemoteSoulStore 的 REMOTE_REV_KEY：状态每变一次加一。 */
  @StorageProp('remoteRev') @Watch('onRev') rev: number = 0;
  /** RemoteSoulStore 的 REMOTE_MODE_KEY。 */
  @StorageProp('remoteMode') @Watch('onMode') remoteOn: boolean = false;
  /** RemoteSoulStore 的 REMOTE_SESSION_KEY：当前会话（空串 = 还没选）。 */
  @StorageProp('remoteSession') @Watch('onSession') currentSid: string = '';
  /** EngineHolder.ENGINE_GENERATION_KEY：引擎重启过，状态中心清状态、按需重连。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') generation: number = 0;
  @State inputText: string = '';
  /** 正在送出的一条（requestId；空串 = 没有）：防连点；没发出去时据此把原文还回输入框。 */
  @State sendingRid: string = '';
  /** 正在答的提问；上一次答失败的提问（失败说明写在那张卡上，卡片留着）。 */
  @State answeringKey: string = '';
  @State failedKey: string = '';
  /** 用户点过「知道了」的那一轮收尾横幅（按 requestId）。 */
  @State dismissedEnd: string = '';
  @State confirmEnd: RemoteTurnEndInfo | null = null;
  @State sessionsOpen: boolean = false;
  /** 打开着选择面板的配置项 id（空串 = 没开）。 */
  @State pickerId: string = '';
  @State moreOpen: boolean = false;
  /** 只支持 resume 的对方：本页看到的第一次连上时间、用户点过「知道了」的那次。 */
  @State firstOk: string = '';
  @State gapSeen: string = '';
  /** Reconnecting 时离下一次重试还有多少毫秒；-1 = 不在重连。 */
  @State retryLeftMs: number = -1;
  @State atBottom: boolean = true;
  /** 去「设置 → 远程灵魂」。 */
  openConnect: () => void = () => {};
  private store: RemoteSoulStore = remoteStore();
  private scroller: Scroller = new Scroller();
  /** 表单的填写状态按 requestKey 留在页面上：卡片滚出屏幕再滚回来，填的东西不丢；卡片收起后丢掉。 */
  private forms: Map<string, RemoteFormState> = new Map<string, RemoteFormState>();
  /** 自动载入上次看的条件（会话、连没连上、载没载入、能不能载入）：变了才再试一次。 */
  private lastLoadKey: string = '';
  private autoLoading: boolean = false;
  private lastStatus: RemoteLinkStatus | null = null;
  private retryDeadline: number = 0;
  private timer: number = -1;
  private seenResets: number = -1;
  private seenPending: number = 0;
  private seenSig: string = '';
  private lastErr: string = '';

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.store.syncEngine();
    this.store.refreshStatus();
    // 没连上、记过地址就连；已连上 / 在连 / 在重连 / 已暂停时 ensureConnected 什么都不做
    if (this.remoteOn) {
      this.store.ensureConnected();
    }
    this.onRev();
    this.timer = setInterval(() => {
      this.tick();
    }, 1000);
  }

  aboutToDisappear(): void {
    if (this.timer >= 0) {
      clearInterval(this.timer);
      this.timer = -1;
    }
  }

  onGeneration(): void {
    this.store.syncEngine();
  }

  onMode(): void {
    if (this.remoteOn) {
      this.store.ensureConnected();
    }
  }

  onSession(): void {
    // 换了会话：滚动状态重来
    this.seenResets = -1;
    this.seenPending = 0;
    this.seenSig = '';
    this.atBottom = true;
    this.onRev();
  }

  onRev(): void {
    const s = this.store.status;
    if (s !== this.lastStatus) {
      this.lastStatus = s;
      if (s !== null && s.state === RemoteLinkState.Reconnecting && s.retryInMs !== undefined) {
        this.retryDeadline = Date.now() + s.retryInMs;
        this.retryLeftMs = s.retryInMs;
      } else {
        this.retryDeadline = 0;
        this.retryLeftMs = -1;
      }
      if (this.firstOk.length === 0 && s !== null && s.lastOkAt !== undefined) {
        this.firstOk = s.lastOkAt;
      }
    }
    // 错误被点掉后，卡片上的说明也收起
    const err = this.store.error;
    if (err.length === 0 && this.lastErr.length > 0) {
      this.failedKey = '';
    }
    this.lastErr = err;
    this.pruneForms();
    this.maybeLoad();
    this.followScroll();
  }

  /** Reconnecting 时离下一次重试还有多少毫秒：按 retryInMs 在本地每秒倒数。 */
  tick(): void {
    if (this.retryDeadline <= 0) {
      return;
    }
    this.retryLeftMs = Math.max(0, this.retryDeadline - Date.now());
  }

  // —— 读状态（先读 rev 建立依赖） ——

  sid(): string {
    return this.currentSid;
  }

  tl(): RemoteTimeline {
    if (this.rev < 0 || this.currentSid.length === 0) {
      return new RemoteTimeline();
    }
    return this.store.timeline(this.currentSid);
  }

  linkStatus(): RemoteLinkStatus | null {
    return this.rev >= 0 ? this.store.status : null;
  }

  hello(): RemoteHello | null {
    return this.rev >= 0 ? this.store.info : null;
  }

  isConnected(): boolean {
    return this.rev >= 0 && this.store.connected();
  }

  /** 还没握手过时按能载入算；两样都不支持的对方只能看本次连接里开的会话（§1.18 B）。 */
  canLoad(): boolean {
    const i = this.hello();
    return i === null || i.loadSession || i.resume;
  }

  /** 只能接回、不能载入：断线期间的内容看不到（§1.18 F、H）。 */
  resumeOnly(): boolean {
    const i = this.hello();
    return i !== null && i.resume && !i.loadSession;
  }

  hasEndpoint(): boolean {
    return this.rev >= 0 && this.store.endpoint() !== null;
  }

  agentName(): string {
    const n = this.rev >= 0 ? this.store.desktopName() : null;
    if (n !== null) {
      return n;
    }
    const s = this.linkStatus();
    return s !== null && s.agentName !== undefined ? s.agentName : '';
  }

  titleText(): string {
    const id = this.sid();
    if (id.length === 0 || this.rev < 0) {
      return '远程灵魂';
    }
    const s = this.store.sessions.find((x: RemoteSessionItem) => x.sessionId === id);
    if (s !== undefined && s.title !== undefined && s.title.trim().length > 0) {
      return s.title;
    }
    return `电脑上的会话 · ${tail(id, 6)}`;
  }

  /** 当前地址的保护等级：引擎给的优先；还没问过引擎时按记下的地址推（ws 明文、wss 带 pin 已钉、否则公共证书）。 */
  protection(): RemoteProtectionKind | null {
    const s = this.linkStatus();
    if (s !== null && s.protection !== undefined) {
      return s.protection;
    }
    const ep = this.rev >= 0 ? this.store.endpoint() : null;
    return ep !== null ? guessProtection(ep.url, ep.pin) : null;
  }

  protectionColor(): string {
    const pr = this.protection();
    if (pr === RemoteProtectionKind.Plaintext) {
      return this.p.warn;
    }
    return pr === null ? this.p.textMuted : this.p.ok;
  }

  config(): RemoteConfigInfo | null {
    return this.tl().config;
  }

  optionById(id: string): RemoteOptionInfo | null {
    const c = this.config();
    if (c === null || id.length === 0) {
      return null;
    }
    const o = c.options.find((x: RemoteOptionInfo) => x.id === id);
    return o !== undefined ? o : null;
  }

  modelOption(): RemoteOptionInfo | null {
    const c = this.config();
    return c !== null && c.modelOptionId !== undefined ? this.optionById(c.modelOptionId) : null;
  }

  thoughtOption(): RemoteOptionInfo | null {
    const c = this.config();
    return c !== null && c.thoughtLevelOptionId !== undefined ? this.optionById(c.thoughtLevelOptionId) : null;
  }

  /** 模型、思考档位以外的 select / boolean 项：收进「更多设置」。 */
  otherOptions(): RemoteOptionInfo[] {
    const c = this.config();
    if (c === null) {
      return [];
    }
    const m = this.modelOption();
    const t = this.thoughtOption();
    return c.options.filter((o: RemoteOptionInfo) => (m === null || o.id !== m.id) && (t === null || o.id !== t.id) &&
      (o.kind === 'select' || o.kind === 'boolean'));
  }

  modeText(): string {
    const c = this.config();
    return c !== null && c.mode !== undefined ? c.mode : '';
  }

  hasConfigRow(): boolean {
    return this.modelOption() !== null || this.thoughtOption() !== null || this.otherOptions().length > 0 ||
      this.modeText().length > 0;
  }

  configEnabled(): boolean {
    return this.isConnected() && this.sid().length > 0;
  }

  rows(): RemoteRow[] {
    return this.tl().items;
  }

  permissions(): RemotePermissionInfo[] {
    return this.tl().permissions;
  }

  elicitations(): RemoteElicitationInfo[] {
    return this.tl().elicitations;
  }

  looseElicitations(): RemoteElicitationInfo[] {
    return this.rev >= 0 ? this.store.looseElicitations : [];
  }

  plan(): RemotePlanStep[] {
    return this.tl().plan;
  }

  running(): boolean {
    return this.tl().inflight.length > 0;
  }

  /** 挂着审批或提问的工具调用：高亮。 */
  waitingTools(): string[] {
    const out: string[] = [];
    this.permissions().forEach((r: RemotePermissionInfo) => {
      if (r.toolKey !== undefined) {
        out.push(r.toolKey);
      }
    });
    this.elicitations().forEach((r: RemoteElicitationInfo) => {
      if (r.toolKey !== undefined) {
        out.push(r.toolKey);
      }
    });
    return out;
  }

  isStreaming(row: RemoteRow, i: number): boolean {
    return this.running() && i === this.rows().length - 1 && row.entry.kind !== RemoteItemType.Tool;
  }

  isHighlighted(row: RemoteRow): boolean {
    return row.entry.kind === RemoteItemType.Tool && this.waitingTools().includes(row.entry.key);
  }

  rowKey(row: RemoteRow, i: number): string {
    return `i:${row.entry.key}#${row.rev}#${this.isStreaming(row, i) ? 1 : 0}${this.isHighlighted(row) ? 1 : 0}`;
  }

  /** 审批卡对应的工具调用在时间线里的位置；没有是 -1。 */
  toolIndex(r: RemotePermissionInfo): number {
    const k = r.toolKey;
    if (k === undefined) {
      return -1;
    }
    return this.rows().findIndex((x: RemoteRow) => x.entry.key === k);
  }

  pendingCount(): number {
    return this.permissions().length + this.elicitations().length;
  }

  listCount(): number {
    const n = this.rows().length;
    return n + (n === 0 ? 1 : 0) + this.pendingCount() + 1;
  }

  emptyHint(): string {
    const loaded = this.tl().loaded;
    if (loaded && this.resumeOnly()) {
      return '电脑端只接回会话、不回放历史：以前的内容要到电脑上看。在下面说点什么接着聊。';
    }
    if (loaded) {
      return '这个会话还没有内容，在下面说点什么。';
    }
    if (!this.canLoad()) {
      return '电脑上的 agent 不能载入会话：只能看这次连接里开的会话。点左上角开个新会话。';
    }
    if (!this.isConnected()) {
      return '连上电脑后显示这个会话。';
    }
    return '正在载入会话……';
  }

  lastUserText(): string | null {
    const rows = this.rows();
    for (let i = rows.length - 1; i >= 0; i--) {
      if (rows[i].entry.kind === RemoteItemType.User) {
        return rows[i].entry.text;
      }
    }
    return null;
  }

  /** 上一轮收尾的结果（点过「知道了」的不算）。 */
  lastEnd(): RemoteTurnEndInfo | null {
    const e = this.tl().lastEnd;
    return e !== null && e.requestId !== this.dismissedEnd ? e : null;
  }

  /** 要显示的收尾横幅（0 或 1 项）。 */
  lastEnds(): RemoteTurnEndInfo[] {
    const e = this.lastEnd();
    return e !== null ? [e] : [];
  }

  /** 要显示的重发确认（0 或 1 项）。 */
  confirmEnds(): RemoteTurnEndInfo[] {
    const e = this.confirmEnd;
    return e !== null ? [e] : [];
  }

  /** 打开着选择面板的配置项（0 或 1 项）。 */
  pickerOptions(): RemoteOptionInfo[] {
    const o = this.optionById(this.pickerId);
    return o !== null ? [o] : [];
  }

  /** 现在不能重发的原因；空串表示可以。 */
  resendBlocked(end: RemoteTurnEndInfo): string {
    if (!this.isConnected()) {
      return '连上电脑后才能重发';
    }
    if (this.running() || this.sendingRid.length > 0) {
      return '等这一轮结束再重发';
    }
    if (sentText(end.requestId) === null && this.lastUserText() === null) {
      return '找不到这条的原文，没法重发';
    }
    return '';
  }

  /** 发不了的原因（没选会话、没连上、在载入）；空串表示可以发。 */
  blockedText(): string {
    if (this.sid().length === 0) {
      return '先打开电脑上的会话';
    }
    if (!this.isConnected()) {
      return '没连上电脑，发不出去（不会改用本机灵魂回答）';
    }
    if (!this.tl().loaded) {
      return this.canLoad() ? '正在载入会话……' : '这个会话这次连接里打不开，先开个新会话';
    }
    return '';
  }

  canSend(): boolean {
    return this.blockedText().length === 0 && !this.running() && this.sendingRid.length === 0 &&
      this.inputText.trim().length > 0;
  }

  storeError(): string {
    return this.rev >= 0 ? this.store.error : '';
  }

  busyNow(): boolean {
    return this.rev >= 0 && this.store.busy();
  }

  usageText(): string {
    const u = this.tl().usage;
    return u !== null ? remoteUsageText(u) : '';
  }

  showGapNotice(): boolean {
    const s = this.linkStatus();
    const okAt = s !== null && s.lastOkAt !== undefined ? s.lastOkAt : '';
    return this.resumeOnly() && this.isConnected() && okAt.length > 0 && this.firstOk.length > 0 && okAt !== this.firstOk &&
      this.gapSeen !== okAt;
  }

  /** 提问卡的后缀：不挂会话的排在前面，和会话里的一起编号；第一张不带后缀。 */
  looseSuffix(i: number): string {
    return i === 0 ? '' : `_${i}`;
  }

  sessionElicitSuffix(j: number): string {
    const n = this.looseElicitations().length + j;
    return n === 0 ? '' : `_${n}`;
  }

  permSuffix(j: number): string {
    return j === 0 ? '' : `_${j}`;
  }

  formFor(e: RemoteElicitationInfo): RemoteFormState {
    const f = this.forms.get(e.requestKey);
    if (f !== undefined) {
      return f;
    }
    const n = RemoteFormState.of(e);
    this.forms.set(e.requestKey, n);
    return n;
  }

  pruneForms(): void {
    const live: string[] = [];
    this.looseElicitations().forEach((e: RemoteElicitationInfo) => {
      live.push(e.requestKey);
    });
    this.elicitations().forEach((e: RemoteElicitationInfo) => {
      live.push(e.requestKey);
    });
    const dead: string[] = [];
    this.forms.forEach((v: RemoteFormState, k: string) => {
      if (!live.includes(k)) {
        dead.push(k);
      }
    });
    dead.forEach((k: string) => {
      this.forms.delete(k);
    });
  }

  elicitError(key: string): string {
    const err = this.rev >= 0 ? this.store.error : '';
    if (this.failedKey !== key || err.length === 0) {
      return '';
    }
    // 引擎按 schema 校验没过（REMOTE_FORM_INVALID）时什么都没发：卡片留着，改好再交
    return this.store.errorCode === CODE_FORM_INVALID ? `没发出去：${err}。看一遍、改好再提交。` : `没答上：${err}`;
  }

  // —— 自动载入、滚动 ——

  /**
   * 载入当前会话（冷启动也走这里）。条件（会话、连没连上、载没载入、能不能载入）变了才再看一次：
   * 先等会话抽屉手上的动作做完（免得同一个会话载两遍，引擎报 REMOTE_BUSY）；对方支持 session/list、这次还没列过时
   * 先列一页，让引擎认得这个会话的 cwd（§1.18 B）。
   */
  async maybeLoad(): Promise<void> {
    const id = this.currentSid;
    const connected = this.store.connected();
    const loaded = id.length > 0 && this.store.timeline(id).loaded;
    const i = this.store.info;
    const canLoad = i === null || i.loadSession || i.resume;
    const key = `${id}|${connected}|${loaded}|${canLoad}`;
    if (key === this.lastLoadKey) {
      return;
    }
    this.lastLoadKey = key;
    if (id.length === 0 || !connected || loaded || !canLoad || this.autoLoading) {
      return;
    }
    this.autoLoading = true;
    try {
      await this.store.waitIdle(IDLE_WAIT_MS);
      if (!this.store.connected() || this.store.timeline(id).loaded) {
        return;
      }
      const info = this.store.info;
      if (info !== null && info.listSessions && !this.store.sessionsLoaded) {
        this.store.loadSessions(false);
        await this.store.waitSessions(LIST_WAIT_MS);
      }
      if (!this.store.timeline(id).loaded) {
        await this.store.open(id);
      }
    } finally {
      this.autoLoading = false;
    }
  }

  /** 滚到底（等这一帧排完版再滚）。 */
  scrollToEnd(): void {
    setTimeout(() => {
      this.scroller.scrollEdge(Edge.Bottom);
    }, 60);
  }

  /** 停在底部附近就跟着新内容走，往上翻了就不动；整份重放、新来一张卡时滚到底。 */
  followScroll(): void {
    const t = this.tl();
    const pending = t.permissions.length + t.elicitations.length;
    const last = t.items.length > 0 ? t.items[t.items.length - 1] : null;
    const sig = `${t.items.length}|${last !== null ? last.entry.text.length : 0}|${pending}`;
    if (t.resets !== this.seenResets) {
      this.seenResets = t.resets;
      this.atBottom = true;
      this.scrollToEnd();
    } else if (pending > this.seenPending) {
      // 新来一张卡：回合在等用户，滚过去
      this.atBottom = true;
      this.scrollToEnd();
    } else if (sig !== this.seenSig && this.atBottom) {
      this.scrollToEnd();
    }
    this.seenPending = pending;
    this.seenSig = sig;
  }

  // —— 动作 ——

  async sendText(): Promise<void> {
    const id = this.sid();
    const text = this.inputText.trim();
    if (id.length === 0 || text.length === 0) {
      return;
    }
    // 每次发送都生成新的 requestId；原文记下来给「重发」用
    const rid = newRequestId();
    rememberSentText(rid, text);
    this.sendingRid = rid;
    this.inputText = '';
    this.atBottom = true;
    this.scrollToEnd();
    this.store.dismissError();
    const ok = await this.store.send(id, text, rid);
    if (!ok) {
      const t = this.store.timeline(id);
      const end = t.lastEnd;
      // 明确没发出去（「在跑」标记已撤、也没有收尾结果）：原文还回输入框；发出后结果不明的交给「重发」
      if (t.inflight !== rid && (end === null || end.requestId !== rid) && this.inputText.trim().length === 0) {
        this.inputText = sentText(rid) ?? '';
      }
    }
    if (this.sendingRid === rid) {
      this.sendingRid = '';
    }
  }

  /** 手动重发同一条：用同一个 requestId，电脑端据此去重（§1.18 C）。 */
  async resend(end: RemoteTurnEndInfo): Promise<void> {
    let text = sentText(end.requestId);
    if (text === null) {
      text = this.lastUserText();
    }
    if (text === null) {
      return;
    }
    this.sendingRid = end.requestId;
    this.dismissedEnd = '';
    this.atBottom = true;
    this.scrollToEnd();
    this.store.dismissError();
    await this.store.send(end.sessionId, text, end.requestId);
    if (this.sendingRid === end.requestId) {
      this.sendingRid = '';
    }
  }

  onResend(end: RemoteTurnEndInfo): void {
    // 对方没声明扩展时，电脑端不一定认 requestId：先提示「可能会重复发送」
    const i = this.hello();
    if (i === null || i.ext === undefined) {
      this.confirmEnd = end;
    } else {
      this.resend(end);
    }
  }

  async answerElicitation(sessionId: string | null, e: RemoteElicitationInfo, action: ElicitReply,
    contentJson: string | null): Promise<void> {
    this.store.dismissError();
    this.failedKey = '';
    this.answeringKey = e.requestKey;
    const ok = await this.store.answerElicitation(sessionId, e.requestKey, action, contentJson);
    if (!ok) {
      this.failedKey = e.requestKey;
    }
    if (this.answeringKey === e.requestKey) {
      this.answeringKey = '';
    }
  }

  setOption(configId: string, value: string): void {
    const id = this.sid();
    if (id.length > 0) {
      this.store.setConfig(id, configId, value);
    }
  }

  // —— 顶栏 ——

  /** 配置项当前值的显示名（按 id 现取：@Builder 的参数按值传，不能把配置项对象传进去）。 */
  optionValueLabel(id: string): string {
    const o = this.optionById(id);
    return o !== null ? configValueLabel(o) : '';
  }

  /** 一个配置项的选择器：chip 写当前值，点开面板只列电脑给的选项（按分组），绝不填列表外的值。 */
  @Builder
  configChip(optId: string, label: string, chipId: string) {
    MemChip({
      label: `${label}：${this.optionValueLabel(optId)}`,
      selected: false,
      off: !this.configEnabled(),
      chipId: chipId,
      onTap: () => {
        this.pickerId = optId;
      }
    })
  }

  modelOptionId(): string {
    const o = this.modelOption();
    return o !== null ? o.id : '';
  }

  thoughtOptionId(): string {
    const o = this.thoughtOption();
    return o !== null ? o.id : '';
  }

  /** 配置项一行：模型、思考档位各一个选择器，其余 select / boolean 项收进「更多设置」；电脑端会话模式只显示（§1.18 I）。 */
  @Builder
  configRow() {
    Scroll() {
      Row() {
        // 配置项的 id 变了（换了会话、电脑端推来新配置）整个重建
        ForEach([this.modelOptionId()], (id: string) => {
          if (id.length > 0) {
            this.configChip(id, '模型', 'remote_config_model')
          }
        }, (id: string) => `model:${id}`)
        ForEach([this.thoughtOptionId()], (id: string) => {
          if (id.length > 0) {
            this.configChip(id, '思考', 'remote_config_thought')
          }
        }, (id: string) => `thought:${id}`)
        if (this.otherOptions().length > 0) {
          MemChip({
            label: `更多设置（${this.otherOptions().length}）`,
            selected: false,
            chipId: 'remote_config_more',
            onTap: () => {
              this.moreOpen = true;
            }
          })
        }
        if (this.modeText().length > 0) {
          MemBadge({ text: `模式：${this.modeText()}`, badgeColor: this.p.accentSecondary, badgeId: 'remote_config_mode' })
        }
      }
      .padding({ left: 10, right: 10, top: 4 })
    }
    .scrollable(ScrollDirection.Horizontal)
    .scrollBar(BarState.Off)
    .width('100%')
  }

  /** 顶栏：切会话、标题和「来自 <电脑名>」、保护等级、本机 / 远程切换；下面一行是配置项。 */
  @Builder
  topBar() {
    Column() {
      Row({ space: 6 }) {
        Button('会话')
          .rcButton(this.p.surface2, this.p.textSecondary)
          .accessibilityText('切换电脑上的会话')
          .onClick(() => {
            this.sessionsOpen = true;
          })
          .id('remote_sessions_button')
        Column({ space: 2 }) {
          Row({ space: 6 }) {
            Text(this.titleText())
              .fontSize(16)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.p.textPrimary)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .flexShrink(1)
              .id('remote_title')
            if (this.busyNow()) {
              Column()
                .width(6)
                .height(6)
                .borderRadius(3)
                .backgroundColor(this.p.accentPrimary)
                .id('remote_busy')
            }
          }
          Row({ space: 6 }) {
            Text(`来自 ${this.agentName().length > 0 ? this.agentName() : '电脑'}`)
              .fontSize(11)
              .fontColor(this.p.textMuted)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .flexShrink(1)
              .id('remote_from')
            // 保护等级常驻标清楚（§1.18 A）：局域网明文 / 公共证书 / 已钉证书
            MemBadge({
              text: protectionLabel(this.protection(), '没有地址'),
              badgeColor: this.protectionColor(),
              badgeId: 'remote_chat_protection'
            })
          }
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)
        // 电脑名长时别把标题挤没：开关最宽 220，里面的电脑名自己省略
        Row() {
          SoulModeSwitch({ openConnect: this.openConnect })
        }
        .constraintSize({ maxWidth: 220 })
      }
      .width('100%')
      .padding({ left: 8, right: 8, top: 6, bottom: 4 })
      if (this.protection() === RemoteProtectionKind.Plaintext) {
        Text('局域网明文传输：只在自己信得过的网络里用')
          .fontSize(11)
          .fontColor(this.p.warn)
          .padding({ left: 12, right: 12, bottom: 4 })
          .id('remote_plaintext_hint')
      }
      if (this.hasConfigRow()) {
        this.configRow()
      }
      Divider()
        .color(this.p.hairline)
        .margin({ top: 4 })
    }
    .width('100%')
    .backgroundColor(this.p.surface1)
  }

  // —— 横幅 ——

  toneColor(t: NoticeTone): string {
    if (t === NoticeTone.Error) {
      return this.p.err;
    }
    if (t === NoticeTone.Warn) {
      return this.p.warn;
    }
    return this.p.info;
  }

  bannerTitle(): string {
    if (!this.hasEndpoint()) {
      return '还没设置电脑地址';
    }
    const s = this.linkStatus();
    const st = s !== null ? s.state : null;
    if (st === RemoteLinkState.Connecting) {
      return '正在连接电脑……';
    }
    if (st === RemoteLinkState.Reconnecting) {
      return '连接断了，正在重连';
    }
    if (st === RemoteLinkState.Paused) {
      return '连接已暂停';
    }
    return '没连上电脑';
  }

  reasonText(): string {
    const s = this.linkStatus();
    if (s === null || s.errorCode === undefined) {
      return '';
    }
    return remoteCodeText(s.errorCode, s.errorDetail);
  }

  bannerDetail(): string {
    if (!this.hasEndpoint()) {
      return '到「设置 → 远程灵魂」填电脑上 soul 的地址，连上后才能对话。';
    }
    const s = this.linkStatus();
    const st = s !== null ? s.state : null;
    const reason = this.reasonText();
    if (st === RemoteLinkState.Connecting) {
      return '';
    }
    if (st === RemoteLinkState.Reconnecting) {
      const left = this.retryLeftMs;
      return (left > 0 ? `${Math.ceil(left / 1000)} 秒后再试一次。` : '正在重试。') +
        (reason.length > 0 ? `上次的原因：${reason}` : '');
    }
    if (st === RemoteLinkState.Paused) {
      return '切到后台时断开了，回到前台会自动重连。';
    }
    return reason.length > 0 ? reason : '还没连上。';
  }

  bannerTone(): NoticeTone {
    if (!this.hasEndpoint()) {
      return NoticeTone.Warn;
    }
    const s = this.linkStatus();
    const st = s !== null ? s.state : null;
    if (st === RemoteLinkState.Connecting || st === RemoteLinkState.Paused) {
      return NoticeTone.Info;
    }
    if (st === RemoteLinkState.Reconnecting) {
      return NoticeTone.Warn;
    }
    return this.reasonText().length > 0 ? NoticeTone.Error : NoticeTone.Warn;
  }

  /**
   * 连接横幅：没连上时常驻（断开、连接中、重连倒计时、Paused、错误原因），给「去设置」。
   * 远程模式下绝不落回本机灵魂（§1.18 H），这里写明白。连上了就不画。
   */
  @Builder
  connectionBanner() {
    Column({ space: 4 }) {
      Text(this.bannerTitle())
        .fontSize(14)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.toneColor(this.bannerTone()))
      if (this.bannerDetail().length > 0) {
        Text(this.bannerDetail())
          .fontSize(13)
          .fontColor(this.p.textPrimary)
      }
      Text('远程模式下不会改用本机灵魂回答；要用本机灵魂，点顶上的「本机灵魂」切回去。')
        .fontSize(11)
        .fontColor(this.p.textMuted)
      Button('去设置')
        .rcButton(this.p.surface2, this.p.accentPrimary)
        .onClick(() => {
          this.openConnect();
        })
        .id('remote_conn_settings')
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding({ left: 12, right: 12, top: 8, bottom: 8 })
    .backgroundColor(mixColor(this.p.surface1, this.toneColor(this.bannerTone()), this.p.isLight ? 0.1 : 0.15))
    .id('remote_conn_banner')
  }

  /** stopReason 的中文说明；正常收尾（end_turn）和没有时为空串。 */
  stopReasonText(reason: string | undefined): string {
    if (reason === undefined || reason === 'end_turn') {
      return '';
    }
    if (reason === 'max_tokens') {
      return '回复到了长度上限，后面被截断了';
    }
    if (reason === 'max_turn_requests') {
      return '这一轮的请求次数到了电脑端的上限';
    }
    if (reason === 'refusal') {
      return '对方拒绝回答这一轮';
    }
    if (reason === 'cancelled') {
      return '这一轮已停下';
    }
    return `这一轮结束了（${reason}）`;
  }

  stopReasonTone(reason: string | undefined): NoticeTone {
    return reason === 'cancelled' || (reason !== 'max_tokens' && reason !== 'max_turn_requests' && reason !== 'refusal') ?
      NoticeTone.Info : NoticeTone.Warn;
  }

  endErrorText(end: RemoteTurnEndInfo): string {
    const e = end.error;
    return e !== undefined ? remoteCodeText(e.code, e.detail) : '';
  }

  @Builder
  dismissButton(end: RemoteTurnEndInfo) {
    Button('知道了')
      .rcButton(this.p.surface2, this.p.textPrimary)
      .onClick(() => {
        this.dismissedEnd = end.requestId;
      })
  }

  /**
   * 上一轮收尾的横幅：结果不明 → 「已发出，结果不明，重连后看结果」+ 手动「重发」（不自动重发）；
   * 出错 → 错误码的人话；其余按 stopReason 说明。
   */
  @Builder
  turnEndBanner(end: RemoteTurnEndInfo) {
    if (end.unconfirmed) {
      Column({ space: 4 }) {
        Text('已发出，结果不明，重连后看结果')
          .fontSize(14)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.warn)
        Text('这条已经发出去了，但连接断了或超时，不知道电脑收没收到、跑完没有。不会自动重发：重连后先看时间线里有没有结果，再决定要不要重发。' +
          (this.endErrorText(end).length > 0 ? `（${this.endErrorText(end)}）` : ''))
          .fontSize(13)
          .fontColor(this.p.textPrimary)
        Row({ space: 8 }) {
          Button('重发')
            .rcButton(this.p.accentPrimary, this.p.onAccent)
            .enabled(this.resendBlocked(end).length === 0)
            .opacity(this.resendBlocked(end).length === 0 ? 1 : 0.45)
            .onClick(() => {
              this.onResend(end);
            })
            .id('remote_resend')
          this.dismissButton(end)
        }
        if (this.resendBlocked(end).length > 0) {
          Text(this.resendBlocked(end))
            .fontSize(11)
            .fontColor(this.p.textMuted)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .padding({ left: 12, right: 12, top: 8, bottom: 8 })
      .backgroundColor(mixColor(this.p.surface1, this.p.warn, this.p.isLight ? 0.1 : 0.15))
      .id('remote_unconfirmed')
    } else if (this.endErrorText(end).length > 0) {
      Column({ space: 4 }) {
        Text('这一轮出错了')
          .fontSize(14)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.err)
        Text(this.endErrorText(end))
          .fontSize(13)
          .fontColor(this.p.textPrimary)
        this.dismissButton(end)
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .padding({ left: 12, right: 12, top: 8, bottom: 8 })
      .backgroundColor(mixColor(this.p.surface1, this.p.err, this.p.isLight ? 0.1 : 0.15))
      .id('remote_turn_error')
    } else if (this.stopReasonText(end.stopReason).length > 0) {
      Row({ space: 8 }) {
        Text(this.stopReasonText(end.stopReason))
          .fontSize(14)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.toneColor(this.stopReasonTone(end.stopReason)))
          .layoutWeight(1)
        this.dismissButton(end)
      }
      .width('100%')
      .padding({ left: 12, right: 12, top: 6, bottom: 6 })
      .backgroundColor(mixColor(this.p.surface1, this.toneColor(this.stopReasonTone(end.stopReason)), this.p.isLight ? 0.1 : 0.15))
      .id('remote_turn_end')
    }
  }

  // —— 时间线 ——

  /** 还没选会话：提示「打开电脑上的会话」，点了打开会话抽屉。 */
  @Builder
  noSessionHint() {
    Column({ space: 10 }) {
      Text('打开电脑上的会话')
        .fontSize(18)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.p.textPrimary)
      Text('远程模式下，对话在电脑上的 soul 那边跑，手机只当界面。先选一个电脑上的会话，或者在会话列表里新开一个。' +
        (this.isConnected() ? '' : '（现在还没连上电脑，连上以后才能列出会话。）'))
        .fontSize(13)
        .fontColor(this.p.textSecondary)
      Button('打开电脑上的会话')
        .rcButton(this.p.accentPrimary, this.p.onAccent)
        .onClick(() => {
          this.sessionsOpen = true;
        })
        .id('remote_open_sessions')
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .layoutWeight(1)
    .padding({ left: 20, right: 20, top: 28, bottom: 28 })
    .id('remote_no_session')
  }

  /**
   * 时间线列表：按 item.key 稳定渲染；挂着的审批卡、提问卡排在末尾。
   * 停在底部附近就跟着新内容走，往上翻了就不动（同本机对话页）。
   */
  @Builder
  messageList() {
    Stack({ alignContent: Alignment.BottomEnd }) {
      List({ scroller: this.scroller, space: 8 }) {
        ForEach(this.rows(), (row: RemoteRow, i: number) => {
          ListItem() {
            RemoteTimelineItem({
              entry: row.entry,
              agentName: this.agentName().length > 0 ? this.agentName() : '电脑上的灵魂',
              streaming: this.isStreaming(row, i),
              highlighted: this.isHighlighted(row),
              tagSuffix: `_${i}`
            })
          }
        }, (row: RemoteRow, i: number) => this.rowKey(row, i))
        if (this.rows().length === 0) {
          ListItem() {
            Text(this.emptyHint())
              .fontSize(13)
              .fontColor(this.p.textSecondary)
              .padding({ left: 8, right: 8, top: 24, bottom: 24 })
              .id('remote_empty')
          }
        }
        ForEach(this.permissions(), (req: RemotePermissionInfo, j: number) => {
          ListItem() {
            RemotePermissionCard({
              request: req,
              // 有 toolKey 且时间线里有那一项：给「看是哪一步」
              canLocate: this.toolIndex(req) >= 0,
              tagSuffix: this.permSuffix(j),
              onAnswer: (allow: boolean) => {
                this.store.answerPermission(this.sid(), req.requestKey, allow);
              },
              onLocate: () => {
                const idx = this.toolIndex(req);
                if (idx >= 0) {
                  this.scroller.scrollToIndex(idx, true);
                }
              }
            })
          }
        }, (req: RemotePermissionInfo, j: number) => `p:${req.requestKey}:${j}`)
        ForEach(this.elicitations(), (e: RemoteElicitationInfo, j: number) => {
          ListItem() {
            RemoteElicitationCard({
              request: e,
              form: this.formFor(e),
              errorText: this.elicitError(e.requestKey),
              answering: this.answeringKey === e.requestKey,
              tagSuffix: this.sessionElicitSuffix(j),
              onAnswer: (action: ElicitReply, contentJson: string | null) => {
                this.answerElicitation(this.sid(), e, action, contentJson);
              }
            })
          }
        }, (e: RemoteElicitationInfo, j: number) => `e:${e.requestKey}:${this.sessionElicitSuffix(j)}`)
        ListItem() {
          Column()
            .width('100%')
            .height(4)
        }
      }
      .width('100%')
      .height('100%')
      .padding({ left: 12, right: 12 })
      .onScrollIndex((start: number, end: number) => {
        this.atBottom = end >= this.listCount() - 1;
      })
      .id('remote_chat_list')

      if (!this.atBottom && this.listCount() > 1) {
        Row() {
          MemChip({
            label: this.pendingCount() > 0 ? `有 ${this.pendingCount()} 项等你处理` : '回到底部',
            selected: true,
            accent: this.pendingCount() > 0 ? this.p.warn : this.p.accentPrimary,
            chipId: 'remote_to_bottom',
            onTap: () => {
              this.atBottom = true;
              this.scrollToEnd();
            }
          })
        }
        .padding(12)
      }
    }
    .width('100%')
    .layoutWeight(1)
  }

  // —— 输入区 ——

  /** 输入区：只发文字（远程模式下没有附图入口）。在跑时给「停止」。发不了时置灰并写明原因。 */
  @Builder
  composer() {
    Column() {
      if (this.blockedText().length > 0) {
        Text(this.blockedText())
          .fontSize(11)
          .fontColor(this.p.warn)
          .padding({ left: 10, right: 10, top: 4, bottom: 4 })
          .id('remote_send_blocked')
      }
      TextArea({
        placeholder: this.running() ? '这一轮还在电脑上跑……' : '发给电脑上的灵魂（只发文字）',
        text: this.inputText
      })
        .constraintSize({ minHeight: 52, maxHeight: 160 })
        .backgroundColor('#00000000')
        .onChange((v: string) => {
          this.inputText = v;
        })
        .id('remote_input')
      Row({ space: 4 }) {
        Text(this.usageText())
          .fontSize(11)
          .fontFamily('monospace')
          .fontColor(this.p.textMuted)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
          .padding({ left: 10 })
          .id('remote_usage')
        if (this.running()) {
          Button('停止')
            .rcButton(this.p.surface1, this.p.err)
            .onClick(() => {
              const id = this.sid();
              if (id.length > 0) {
                this.store.cancel(id);
              }
            })
            .id('remote_stop')
        }
        Button('发送')
          .rcButton(this.p.accentPrimary, this.p.onAccent)
          .enabled(this.canSend())
          .opacity(this.canSend() ? 1 : 0.45)
          .onClick(() => {
            this.sendText();
          })
          .id('remote_send')
      }
      .width('100%')
      .padding({ bottom: 4 })
    }
    .width('100%')
    .padding({ left: 6, right: 6, top: 4, bottom: 4 })
    .backgroundColor(this.p.surface1)
    .border({
      width: { top: this.running() ? 1.2 : 1 },
      color: this.running() ? this.p.accentPrimary : this.p.hairline
    })
  }

  // —— 盖在页面上的面板 ——

  /** 对方没声明扩展时的重发确认（安卓是 AlertDialog）。 */
  @Builder
  resendConfirm(end: RemoteTurnEndInfo) {
    Column() {
      Column({ space: 10 }) {
        Text('可能会重复发送')
          .fontSize(17)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.textPrimary)
        Text('电脑端没有声明 AgentSoul 扩展，不一定认得这条消息的编号。如果它其实已经收到了，重发会让它再处理一遍。还要重发吗？')
          .fontSize(14)
          .fontColor(this.p.textSecondary)
        Row({ space: 8 }) {
          Button('仍然重发')
            .rcButton(this.p.accentPrimary, this.p.onAccent)
            .onClick(() => {
              this.confirmEnd = null;
              this.resend(end);
            })
            .id('remote_resend_confirm')
          Button('算了')
            .rcButton(this.p.surface2, this.p.textPrimary)
            .onClick(() => {
              this.confirmEnd = null;
            })
            .id('remote_resend_cancel')
        }
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .padding(16)
      .backgroundColor(this.p.surface1)
      .borderRadius(this.p.cardRadius)
    }
    .width('100%')
    .height('100%')
    .justifyContent(FlexAlign.Center)
    .padding(20)
    .backgroundColor('#80000000')
    .hitTestBehavior(HitTestMode.Block)
    .onClick(() => {
      // 只为挡住下面的页面
    })
  }

  /** 一个配置项的选项面板（安卓是 DropdownMenu）：只列电脑给的选项，按分组。 */
  @Builder
  choicePanel(o: RemoteOptionInfo) {
    Column() {
      Column({ space: 6 }) {
        Text(o.name)
          .fontSize(17)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.textPrimary)
        List({ space: 4 }) {
          ForEach(choiceRows(o), (r: ChoiceRow) => {
            ListItem() {
              if (r.choice === null) {
                Text(r.header)
                  .fontSize(11)
                  .fontColor(this.p.accentPrimary)
                  .padding({ top: 6 })
              } else {
                this.choiceItem(o, r.choice as ChoiceView)
              }
            }
          }, (r: ChoiceRow) => r.choice === null ? `g:${r.header}` : `c:${(r.choice as ChoiceView).value}:${o.current}`)
        }
        .constraintSize({ maxHeight: 420 })
        .width('100%')
        Button('关闭')
          .rcButton(this.p.surface2, this.p.textPrimary)
          .onClick(() => {
            this.pickerId = '';
          })
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .padding(16)
      .backgroundColor(this.p.surface1)
      .borderRadius(this.p.cardRadius)
    }
    .width('100%')
    .height('100%')
    .justifyContent(FlexAlign.Center)
    .padding(20)
    .backgroundColor('#80000000')
    .hitTestBehavior(HitTestMode.Block)
    .onClick(() => {
      this.pickerId = '';
    })
  }

  @Builder
  choiceItem(o: RemoteOptionInfo, c: ChoiceView) {
    Row({ space: 8 }) {
      Text(c.value === o.current ? '✓' : '')
        .fontSize(15)
        .width(18)
        .fontColor(this.p.accentPrimary)
      Column({ space: 2 }) {
        Text(c.name)
          .fontSize(15)
          .fontWeight(c.value === o.current ? FontWeight.Bold : FontWeight.Normal)
          .fontColor(this.p.textPrimary)
        if (c.description.length > 0) {
          Text(c.description)
            .fontSize(11)
            .fontColor(this.p.textMuted)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .layoutWeight(1)
    }
    .width('100%')
    .padding({ top: 6, bottom: 6 })
    .enabled(this.configEnabled())
    .onClick(() => {
      this.pickerId = '';
      if (c.value !== o.current) {
        this.setOption(o.id, c.value);
      }
    })
    .id(`remote_choice_${o.id}_${c.value}`)
  }

  /** 「更多设置」（安卓是 AlertDialog）：其余 select / boolean 项。 */
  @Builder
  morePanel() {
    Column() {
      Column({ space: 12 }) {
        Text('更多设置')
          .fontSize(17)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.textPrimary)
        Scroll() {
          Column({ space: 12 }) {
            ForEach(this.otherOptions(), (o: RemoteOptionInfo) => {
              Column({ space: 4 }) {
                Text(o.name)
                  .fontSize(15)
                  .fontWeight(FontWeight.Bold)
                  .fontColor(this.p.textPrimary)
                if ((o.description ?? '').length > 0) {
                  Text(o.description ?? '')
                    .fontSize(11)
                    .fontColor(this.p.textMuted)
                }
                if (o.kind === 'boolean') {
                  Toggle({ type: ToggleType.Switch, isOn: o.current === 'true' })
                    .enabled(this.configEnabled())
                    .onChange((on: boolean) => {
                      this.setOption(o.id, on ? 'true' : 'false');
                    })
                    .id(`remote_config_${o.id}`)
                } else {
                  this.configChip(o.id, o.name, `remote_config_${o.id}`)
                }
              }
              .alignItems(HorizontalAlign.Start)
              .width('100%')
            }, (o: RemoteOptionInfo) => `${o.id}:${o.current}`)
            if (this.modeText().length > 0) {
              Text(`电脑端会话模式「${this.modeText()}」只能在电脑上改。`)
                .fontSize(11)
                .fontColor(this.p.textMuted)
            }
            Text('这些设置作用在电脑上的这个会话，只能从电脑给的选项里选。')
              .fontSize(11)
              .fontColor(this.p.textMuted)
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')
        }
        .constraintSize({ maxHeight: 420 })
        .align(Alignment.TopStart)
        Button('关闭')
          .rcButton(this.p.surface2, this.p.textPrimary)
          .onClick(() => {
            this.moreOpen = false;
          })
      }
      .alignItems(HorizontalAlign.Start)
      .width('100%')
      .padding(16)
      .backgroundColor(this.p.surface1)
      .borderRadius(this.p.cardRadius)
    }
    .width('100%')
    .height('100%')
    .justifyContent(FlexAlign.Center)
    .padding(20)
    .backgroundColor('#80000000')
    .hitTestBehavior(HitTestMode.Block)
    .onClick(() => {
      // 只为挡住下面的页面
    })
  }

  build() {
    Stack() {
      Column() {
        this.topBar()
        if (!this.isConnected()) {
          this.connectionBanner()
        }
        if (this.showGapNotice()) {
          Row({ space: 8 }) {
            Column({ space: 2 }) {
              Text('重新连上了')
                .fontSize(14)
                .fontWeight(FontWeight.Bold)
                .fontColor(this.p.info)
              Text('这台电脑只支持接回会话、不回放：断线期间的内容要到电脑上看。')
                .fontSize(13)
                .fontColor(this.p.textPrimary)
            }
            .alignItems(HorizontalAlign.Start)
            .layoutWeight(1)
            Button('知道了')
              .rcButton(this.p.surface2, this.p.textPrimary)
              .onClick(() => {
                const s = this.linkStatus();
                this.gapSeen = s !== null && s.lastOkAt !== undefined ? s.lastOkAt : '';
              })
          }
          .width('100%')
          .padding({ left: 12, right: 12, top: 8, bottom: 8 })
          .backgroundColor(mixColor(this.p.surface1, this.p.info, this.p.isLight ? 0.1 : 0.15))
          .id('remote_gap_notice')
        }
        // 不挂在会话上的提问：放在顶上，高度有限，自己滚
        if (this.looseElicitations().length > 0) {
          Scroll() {
            Column({ space: 6 }) {
              ForEach(this.looseElicitations(), (e: RemoteElicitationInfo, i: number) => {
                RemoteElicitationCard({
                  request: e,
                  form: this.formFor(e),
                  errorText: this.elicitError(e.requestKey),
                  answering: this.answeringKey === e.requestKey,
                  tagSuffix: this.looseSuffix(i),
                  onAnswer: (action: ElicitReply, contentJson: string | null) => {
                    this.answerElicitation(null, e, action, contentJson);
                  }
                })
              }, (e: RemoteElicitationInfo, i: number) => `l:${e.requestKey}:${i}`)
            }
            .padding({ left: 12, right: 12, top: 4 })
          }
          .constraintSize({ maxHeight: 320 })
          .align(Alignment.TopStart)
          .width('100%')
          .id('remote_loose_elicitations')
        }

        if (this.sid().length === 0) {
          this.noSessionHint()
        } else {
          this.messageList()
        }

        RemotePlanCard({ entries: this.plan() })
        // @Builder 的参数按值传：收尾结果或能不能重发变了，横幅整个重建
        ForEach(this.lastEnds(), (end: RemoteTurnEndInfo) => {
          this.turnEndBanner(end)
        }, (end: RemoteTurnEndInfo) => `${end.requestId}|${end.unconfirmed}|${this.resendBlocked(end)}`)
        if (this.storeError().length > 0) {
          Row({ space: 8 }) {
            Text(this.storeError())
              .fontSize(13)
              .fontColor(this.p.err)
              .layoutWeight(1)
              .id('remote_chat_error')
            Button('知道了')
              .rcButton(this.p.surface2, this.p.textPrimary)
              .onClick(() => {
                this.store.dismissError();
              })
          }
          .width('100%')
          .padding({ left: 12, right: 12, top: 4, bottom: 4 })
        }
        this.composer()
      }
      .width('100%')
      .height('100%')
      .backgroundColor(this.p.surface0)

      if (this.moreOpen) {
        this.morePanel()
      }
      // 选项面板按「哪一项、当前值」重建；重发确认按 requestId 重建（@Builder 的参数按值传）
      ForEach(this.pickerOptions(), (o: RemoteOptionInfo) => {
        this.choicePanel(o)
      }, (o: RemoteOptionInfo) => `${o.id}|${o.current}|${this.configEnabled()}`)
      ForEach(this.confirmEnds(), (end: RemoteTurnEndInfo) => {
        this.resendConfirm(end)
      }, (end: RemoteTurnEndInfo) => end.requestId)
      if (this.sessionsOpen) {
        RemoteSessionsSheet({
          onOpen: (id: string) => {
            this.sessionsOpen = false;
            this.store.openFromSheet(id);
          },
          onDismiss: () => {
            this.sessionsOpen = false;
          }
        })
      }
    }
    .width('100%')
    .height('100%')
    .id('remote_chat_page')
  }
}
