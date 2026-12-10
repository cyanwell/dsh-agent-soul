// 底栏「对话」：当前会话、历史帧（「加载更早」往前翻）、进行中的回合（流式、停止、插话；打开会话时接回在跑的回合）、
// 思考和工具折叠、助手回复按 Markdown 渲染、ask_user、审批、续跑 / 放弃横幅、肺活量条和换气、贴图、会话列表。
// 红线（同安卓）：结果不明永不自动重发（只有用户点了「续跑」才动）；一个会话同时只有一个回合，回合进行中再发是插话。
// 回合怎么跟：开新回合（startTurn）、续跑（resolveInterrupted）、接回（attachTurn）都走同一条显示路径：
// beginLive 拿一个跟随号 → sinkFor(号) 收更新 → adopt 记下控制；切会话、页面销毁时 detachLive 只放掉更新，回合照常跑。
import image from '@ohos.multimedia.image';
import promptAction from '@ohos.promptAction';
import {
  ActiveTurn,
  ApprovalPrompt,
  AskPrompt,
  AskReply,
  AskReplyKind,
  ContextVitalsInfo,
  EndKind,
  EngineApi,
  EngineError,
  FrameItem,
  ImageBytes,
  MAX_IMAGES,
  PendingTurn,
  PendingTurnKind,
  PhaseKind,
  ResolveAction,
  SessionItem,
  ToolRun,
  TurnControl,
  TurnEnd,
  TurnEndedEvent,
  TurnPhase,
  TurnSink,
  TurnUpdate,
  UpdateKind,
  askReply,
  checkImages,
  describeError,
  endOf,
  phaseOf
} from '../engine/EngineApi';
import { onTurnEnded, onTurnStarted } from '../engine/EngineBus';
import { getEngine } from '../engine/EngineHolder';
import { beginTurnBackground, settleTurnBackground, watchTurnsForBackground } from '../common/BackgroundTurn';
import { ChatItem, eventLabel, groupFrames, mergeTool, phaseLabel, shortTime } from '../common/Logic';
import { forgetSession, renameSession, sessionTitle } from '../common/SessionTitles';
import { Palette, paletteFor } from '../common/Theme';
import {
  EMPTY_VITALS,
  NO_VISION_HINT,
  compactMessage,
  indexList,
  pendingHint,
  pendingTitle
} from '../common/chat/ChatText';
import { PendingPic, decodeImage, pickImageUris, readPickedImage } from '../common/chat/Images';
import { Collapsible, ErrorLine, ToolGroup } from './Widgets';
import { FrameThumb, ImageViewer, PicThumb } from './chat/ChatImages';
import { LungBar } from './chat/LungBar';
import { MarkdownView } from './chat/MarkdownView';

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

/** 打开会话先取最近这么多帧；「加载更早」一次往前翻这么多；内存里最多留这么多（电脑端分页上限 2000）。 */
const FIRST_PAGE: number = 100;
const EARLIER_PAGE: number = 50;
const MAX_FRAMES: number = 2000;
/** 附件缩略图解码时的长边（px）。 */
const PIC_THUMB_EDGE: number = 116;

/** 「放弃」不跟回合，给引擎一个什么都不做的接收方。 */
const NOOP_SINK: TurnSink = {
  onUpdate: (u: TurnUpdate) => {}
};

/** 插话没进去时给人看的话（契约 §1.5：收尾时被拒的插话没有进去，原文留在输入框）。 */
function steerError(e: Error): string {
  if (e instanceof EngineError) {
    if (e.code === 'TURN_FINISHING') {
      return '这一轮刚好在收尾，没插进去，原文还在输入框里；等这一轮结束再发';
    }
    if (e.code === 'TURN_GONE') {
      return '这一轮刚结束，没插进去，原文还在输入框里';
    }
  }
  return describeError(e);
}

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
  /** 总线上待处理的「续跑 / 放弃」数（EngineBus.BUS_PENDING_KEY）：变了就按会话重取一次（G01）。 */
  @StorageProp('busPendingResolutions') @Watch('onPendingCount') busPending: number = 0;
  // —— 加载更早（G04） ——
  @State hasMore: boolean = false;
  @State frameCount: number = 0;
  @State loadingEarlier: boolean = false;
  // —— 进行中的回合：附带几张图、续跑 / 接回时的说明 ——
  @State liveImages: number = 0;
  @State liveNote: string = '';
  // —— 续跑 / 放弃横幅（G01） ——
  @State pendingOn: boolean = false;
  @State pendingKind: PendingTurnKind = PendingTurnKind.Interrupted;
  @State pendingDetail: string = '';
  @State resolving: boolean = false;
  // —— 肺活量和换气（G07） ——
  @State vitals: ContextVitalsInfo = EMPTY_VITALS;
  @State vitalsOn: boolean = false;
  @State compacting: boolean = false;
  // —— 贴图（G06）：图的字节和缩略图放在 picStore（不进 @State），界面只绑 key 列表 ——
  @State visionOff: boolean = false;
  @State visionGate: boolean = false;
  @State picKeys: string[] = [];
  @State picking: boolean = false;
  @State viewerOn: boolean = false;

  private engine: EngineApi = getEngine();
  private scroller: Scroller = new Scroller();
  private control: TurnControl | null = null;
  private started: boolean = false;
  /** 当前会话已经取到的帧（按 seq 升序），items 由它分组得来。 */
  private frames: FrameItem[] = [];
  /** 跟随号：每开始 / 结束 / 放掉一次跟随就加一，晚到的旧更新一律不认。 */
  private followToken: number = 0;
  /** 正在跟的回合 id（接回、续跑时可能在拿到控制之前就知道）。 */
  private followTurnId: string = '';
  /** 最近一个由回合流收过尾的回合 id：总线的 turnEnded 再来时不重复刷新。 */
  private settledTurnId: string = '';
  private firstVisible: number = 0;
  private atBottom: boolean = true;
  private picStore: PendingPic[] = [];
  private picSeq: number = 0;
  private viewerSeq: number = 0;
  private viewerIndex: number = 0;
  private viewerTotal: number = 1;
  private vitalsBusy: boolean = false;
  private vitalsAgain: boolean = false;
  private offStarted: () => void = () => {};
  private offEnded: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  aboutToAppear(): void {
    // 续跑、接回的回合也申请短时任务（统一由 EngineBus 的回合开始 / 结束驱动，只订一次）
    watchTurnsForBackground();
    this.offStarted = onTurnStarted((t: ActiveTurn) => {
      this.onBusTurnStarted(t);
    });
    this.offEnded = onTurnEnded((e: TurnEndedEvent) => {
      this.onBusTurnEnded(e);
    });
    this.start();
  }

  aboutToDisappear(): void {
    this.offStarted();
    this.offEnded();
    // 页面没了：只放掉回合的更新，回合照常跑（再打开会话时接回）
    this.detachLive();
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

  /**
   * 取一次就绪状态、当前模型能力（视觉门禁）和水位。时机按契约 §1.10：切会话、回合结束后、换气后、
   * 选模型后（切回对话页时）；不轮询。模型能力查不到（比如模型名为空）就当不知道：不置灰贴图，由引擎在发送时把关。
   */
  async refreshHarness(): Promise<void> {
    const sid = this.currentId;
    try {
      const s = await this.engine.status();
      this.ready = s.llm.ready;
      this.notReadyReason = s.llm.reason ?? '模型没配好';
      this.readinessLoaded = true;
      let off = false;
      if (s.llm.provider.length > 0 && s.llm.model.length > 0) {
        try {
          const prof = await this.engine.modelProfile(s.llm.provider, s.llm.model);
          off = !prof.supportsVision;
        } catch (e) {
          off = false;
        }
      }
      this.visionOff = off;
      if (!off) {
        this.visionGate = false;
      }
    } catch (e) {
      this.error = describeError(e as Error);
    }
    if (sid === this.currentId) {
      await this.refreshVitals();
    }
  }

  /** 只取水位（回合中收到 Usage 更新时用）。同一时间只取一次；取的途中又要了，取完再补一次。 */
  async refreshVitals(): Promise<void> {
    if (this.vitalsBusy) {
      this.vitalsAgain = true;
      return;
    }
    this.vitalsBusy = true;
    let again = true;
    while (again) {
      this.vitalsAgain = false;
      const sid = this.currentId;
      if (sid.length > 0) {
        try {
          const v = await this.engine.contextVitals(sid);
          if (sid === this.currentId) {
            this.vitals = v;
            this.vitalsOn = true;
          }
        } catch (e) {
          if (sid === this.currentId) {
            this.vitalsOn = false;
          }
        }
      }
      again = this.vitalsAgain;
    }
    this.vitalsBusy = false;
  }

  /** 当前会话待处理的「续跑 / 放弃」（G01）。总线上的待处理数变了、切会话、回合结束后各取一次。 */
  async refreshPending(): Promise<void> {
    const sid = this.currentId;
    if (sid.length === 0) {
      this.pendingOn = false;
      return;
    }
    try {
      const list = await this.engine.pendingResolutions();
      if (sid !== this.currentId) {
        return;
      }
      const hit = list.find((x: PendingTurn) => x.sessionId === sid);
      if (hit === undefined) {
        this.pendingOn = false;
        return;
      }
      this.pendingKind = hit.kind;
      this.pendingDetail = hit.detail;
      this.pendingOn = true;
    } catch (e) {
      // 读不到就先不显示横幅，不影响对话
    }
  }

  onPendingCount(): void {
    if (this.started) {
      this.refreshPending();
    }
  }

  /** 切回对话页（比如在设置里选了模型回来）：重取就绪状态、模型能力和水位（契约 §1.10「选模型后」）。 */
  onShown(): void {
    if (this.started && this.currentId.length > 0) {
      this.refreshHarness();
    }
  }

  async reloadSessions(): Promise<void> {
    try {
      this.sessions = await this.engine.listSessions();
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  /**
   * 打开会话：先刷帧，再取横幅、模型能力和水位，最后看它有没有回合在跑，有就接回（G05）。
   * 换会话时先放掉原来那个会话的回合（只 detach，不取消；切回来再接回）。
   */
  async open(id: string): Promise<void> {
    if (this.currentId !== id) {
      this.detachLive();
      this.currentId = id;
      this.setFrames([], false);
      this.error = '';
      this.pendingOn = false;
      this.vitalsOn = false;
    }
    await this.loadFrames(false);
    await this.refreshPending();
    await this.refreshHarness();
    await this.attachRunning();
  }

  setFrames(list: FrameItem[], hasMore: boolean): void {
    this.frames = list;
    this.frameCount = list.length;
    this.hasMore = hasMore;
    this.items = groupFrames(list);
  }

  /** 刷新帧。keep：保留已经往前翻过的历史（回合结束、换气后用），并且只在原来就停在底部时才滚到底。 */
  async loadFrames(keep: boolean): Promise<void> {
    const sid = this.currentId;
    if (sid.length === 0) {
      return;
    }
    const limit = keep ? Math.min(MAX_FRAMES, Math.max(FIRST_PAGE, this.frames.length + 20)) : FIRST_PAGE;
    try {
      const b = await this.engine.frames(sid, limit);
      if (sid !== this.currentId) {
        return;
      }
      this.setFrames(b.frames, b.hasMore);
      this.scrollToBottom(!keep);
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  /** 「加载更早」显示不显示：前面还有、而且还没到内存上限。 */
  showEarlier(): boolean {
    return this.hasMore && this.frameCount > 0 && this.frameCount < MAX_FRAMES;
  }

  /** 会话里一条能显示的都没有时的占位。 */
  showEmpty(): boolean {
    return this.items.length === 0 && !this.liveOn && !this.showEarlier();
  }

  /** List 里的条目数（顺序同 build：加载更早、空白占位、条目、进行中的回合）。 */
  listCount(): number {
    let n = this.items.length;
    if (this.showEarlier()) {
      n += 1;
    }
    if (this.showEmpty()) {
      n += 1;
    }
    if (this.liveOn) {
      n += 1;
    }
    return n;
  }

  /** 加载更早（G04）：用最早一帧的 seq 往前翻一页；翻完把原来顶上那一条留在原处，不跳。 */
  async loadEarlier(): Promise<void> {
    const sid = this.currentId;
    if (!this.showEarlier() || this.loadingEarlier || this.frames.length === 0) {
      return;
    }
    this.loadingEarlier = true;
    try {
      const b = await this.engine.framesBefore(sid, this.frames[0].seq, EARLIER_PAGE);
      if (sid === this.currentId) {
        const seen = new Set<number>(this.frames.map((f: FrameItem) => f.seq));
        const older = b.frames.filter((f: FrameItem) => !seen.has(f.seq));
        // 原来顶上那一条在 items 里的位置（-1 表示顶上是「加载更早」本身）
        const anchor = this.firstVisible - (this.showEarlier() ? 1 : 0);
        const oldCount = this.items.length;
        this.setFrames(older.concat(this.frames), b.hasMore && older.length > 0);
        const added = this.items.length - oldCount;
        this.keepPosition(Math.max(0, anchor + added + (this.showEarlier() ? 1 : 0)));
      }
    } catch (e) {
      this.error = describeError(e as Error);
    }
    this.loadingEarlier = false;
  }

  keepPosition(index: number): void {
    this.atBottom = false;
    setTimeout(() => {
      this.scroller.scrollToIndex(index);
    }, 30);
  }

  async newSession(): Promise<void> {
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
        this.detachLive();
        this.currentId = '';
        this.setFrames([], false);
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
    if (this.liveOn) {
      return '插话纠偏……';
    }
    return this.picKeys.length > 0 ? '说点什么（也可以只发图）' : '说点什么';
  }

  /** 发送键能不能点：换气途中不能发（同一会话会报忙）；回合在跑时只能插文字。 */
  canSend(): boolean {
    if (!this.ready || this.compacting || this.currentId.length === 0) {
      return false;
    }
    if (this.input.trim().length > 0) {
      return true;
    }
    return this.picKeys.length > 0 && !this.liveOn;
  }

  /** 滚到底。force = false 时只在用户本来就停在底部时滚（往上翻着看历史时不打扰）。 */
  scrollToBottom(force: boolean): void {
    if (!force && !this.atBottom) {
      return;
    }
    this.atBottom = true;
    setTimeout(() => {
      this.scroller.scrollEdge(Edge.Bottom);
    }, 30);
  }

  /** 发送：没有回合在跑就开新回合（可以带图）；回合在跑就是插话（只能是文字）。 */
  send(): void {
    const text = this.input.trim();
    const sid = this.currentId;
    if (sid.length === 0) {
      return;
    }
    if (this.liveOn) {
      if (text.length === 0) {
        return;
      }
      if (this.control === null) {
        this.error = '正在接上这一轮，稍等一下再插话';
        return;
      }
      try {
        this.control.steer(text);
        this.input = '';
      } catch (e) {
        // 没插进去（收尾、刚结束）：原文留在输入框，不自动重发
        this.error = steerError(e as Error);
      }
      return;
    }
    const images: ImageBytes[] = this.picStore.map((x: PendingPic) => x.img);
    if (text.length === 0 && images.length === 0) {
      return;
    }
    if (images.length > 0) {
      // 视觉门禁：先按模型能力拦（契约 §1.10），不只靠引擎报 MODEL_NO_VISION
      if (this.visionOff) {
        this.visionGate = true;
        this.error = NO_VISION_HINT;
        return;
      }
      const bad = checkImages(images);
      if (bad.length > 0) {
        this.error = bad;
        return;
      }
    }
    this.input = '';
    this.error = '';
    const token = this.beginLive(text, images.length, '');
    this.runTurn(token, sid, text, images);
  }

  async runTurn(token: number, sessionId: string, text: string, images: ImageBytes[]): Promise<void> {
    try {
      const c = await this.engine.startTurn(sessionId, text, this.sinkFor(token), images.length > 0 ? images : undefined);
      // 开起来了：图已经交出去；用户直接发新消息 = 放弃待处理的中断（引擎处理），横幅收起
      if (images.length > 0) {
        this.clearPics();
      }
      this.pendingOn = false;
      this.visionGate = false;
      this.adopt(token, c);
    } catch (e) {
      const err = e as Error;
      this.error = describeError(err);
      if (err instanceof EngineError && err.code === 'MODEL_NO_VISION') {
        // 引擎说当前模型不收图：入口置灰，给去设置的提示（图留着，用户自己删）
        this.visionOff = true;
        this.visionGate = true;
      }
      // 没开起来：原文还回输入框（不自动重发）
      if (this.input.length === 0) {
        this.input = text;
      }
      await this.finishLive(token);
    }
  }

  /**
   * 开始跟一个回合（开新回合、续跑、接回都走这里）：清掉上一轮的显示，拿一个新的跟随号。
   * 同时申请短时任务（已经有了不重复申请；回合结束时由 EngineBus 的 turnEnded 归还）。
   */
  beginLive(user: string, images: number, note: string): number {
    this.followToken += 1;
    this.followTurnId = '';
    this.liveUser = user;
    this.liveImages = images;
    this.liveNote = note;
    this.liveText = '';
    this.liveReasoning = '';
    this.liveTools = [];
    this.livePhase = phaseOf(PhaseKind.Queued, 0, '');
    this.askOn = false;
    this.liveOn = true;
    // 回合进行中切到后台：申请短时任务把这一轮跑完
    beginTurnBackground();
    this.scrollToBottom(true);
    return this.followToken;
  }

  /** 给一次跟随造接收方：跟随号对不上（已经切走、已经收尾）的更新一律丢掉。 */
  sinkFor(token: number): TurnSink {
    const sink: TurnSink = {
      onUpdate: (u: TurnUpdate) => {
        this.apply(u, token);
      }
    };
    return sink;
  }

  /** 拿到了回合的控制：还在跟就记下；已经切走（或者回合已经收尾）就马上 detach，回合照常跑。 */
  adopt(token: number, c: TurnControl): void {
    if (token !== this.followToken || !this.liveOn) {
      c.detach();
      return;
    }
    this.control = c;
    this.followTurnId = c.turnId;
  }

  apply(u: TurnUpdate, token: number): void {
    if (token !== this.followToken || !this.liveOn) {
      return;
    }
    if (u.kind === UpdateKind.Phase && u.phase !== undefined) {
      this.livePhase = u.phase as TurnPhase;
    } else if (u.kind === UpdateKind.Text) {
      this.liveText = this.liveText + (u.text ?? '');
      this.scrollToBottom(false);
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
    } else if (u.kind === UpdateKind.Usage) {
      // 用量变了：借这个时机重取一次水位（契约 §1.10「刷新时机」）
      this.refreshVitals();
    } else if (u.kind === UpdateKind.Finished) {
      this.error = endMessage(u.end);
      this.finishLive(token);
    }
  }

  /** 这一轮收尾（回合流收到 Finished、开不起来、接回时已经跑完）：只认当前的跟随号。 */
  async finishLive(token: number): Promise<void> {
    if (token !== this.followToken || !this.liveOn) {
      return;
    }
    this.followToken += 1;
    this.settledTurnId = this.followTurnId;
    this.followTurnId = '';
    this.control = null;
    this.liveOn = false;
    this.askOn = false;
    // 没有该保活的回合了才归还短时任务（别的会话的回合可能还在跑）
    settleTurnBackground();
    await this.afterTurn();
  }

  /** 回合结束后的刷新：帧（保留往前翻过的）、会话列表、就绪 / 模型能力 / 水位、待处理的中断。 */
  async afterTurn(): Promise<void> {
    await this.loadFrames(true);
    await this.reloadSessions();
    await this.refreshHarness();
    await this.refreshPending();
  }

  /** 不再跟当前回合（切会话、页面销毁）：只 detach，回合照常跑；短时任务等回合真结束时由总线归还。 */
  detachLive(): void {
    if (!this.liveOn) {
      return;
    }
    const c = this.control;
    this.followToken += 1;
    this.followTurnId = '';
    this.control = null;
    this.liveOn = false;
    this.askOn = false;
    if (c !== null) {
      c.detach();
    }
  }

  /** 接回（G05）：这个会话有回合在跑就接上。引擎先补发当前阶段和挂起的提问 / 审批；之前吐过的字在刚刷的帧里。 */
  async attachRunning(): Promise<void> {
    const sid = this.currentId;
    if (sid.length === 0 || this.liveOn) {
      return;
    }
    let list: ActiveTurn[] = [];
    try {
      list = await this.engine.activeTurns();
    } catch (e) {
      return;
    }
    if (sid !== this.currentId || this.liveOn) {
      return;
    }
    const t = list.find((x: ActiveTurn) => x.sessionId === sid);
    if (t === undefined) {
      return;
    }
    const token = this.beginLive('', 0, '已接上正在跑的这一轮，后面的输出接着显示');
    this.followTurnId = t.turnId;
    try {
      const c = await this.engine.attachTurn(t.turnId, this.sinkFor(token));
      if (c === null) {
        // 刚好跑完了：帧里已经有结果
        await this.finishLive(token);
      } else {
        this.adopt(token, c);
      }
    } catch (e) {
      this.error = describeError(e as Error);
      await this.finishLive(token);
    }
  }

  /**
   * 续跑 / 放弃（G01）。只有用户点了才动（结果不明永不自动重发）。
   * 续跑返回的控制当成新回合跟（同 startTurn 的显示路径）；返回 null 表示续跑在接上之前就跑完了，刷新帧就能看到。
   */
  async resolve(action: ResolveAction): Promise<void> {
    const sid = this.currentId;
    if (sid.length === 0 || this.resolving || this.liveOn) {
      return;
    }
    this.resolving = true;
    this.error = '';
    if (action === ResolveAction.Abandon) {
      try {
        await this.engine.resolveInterrupted(sid, ResolveAction.Abandon, NOOP_SINK);
        if (sid === this.currentId) {
          this.pendingOn = false;
        }
      } catch (e) {
        this.error = describeError(e as Error);
      }
      this.resolving = false;
      await this.refreshPending();
      await this.loadFrames(true);
      return;
    }
    const token = this.beginLive('', 0, '正在续跑上一个回合');
    try {
      const c = await this.engine.resolveInterrupted(sid, ResolveAction.Resume, this.sinkFor(token));
      if (sid === this.currentId) {
        this.pendingOn = false;
      }
      if (c === null) {
        await this.finishLive(token);
      } else {
        this.adopt(token, c);
      }
    } catch (e) {
      this.error = describeError(e as Error);
      await this.finishLive(token);
    }
    this.resolving = false;
  }

  /** 别处开了这个会话的回合（自主回合、从通知续跑……）：页面在、手里没在跟，就接上。 */
  onBusTurnStarted(t: ActiveTurn): void {
    if (this.started && !this.liveOn && t.sessionId === this.currentId) {
      this.attachRunning();
    }
  }

  /** 任何回合结束（总线，恰好一次）：是当前会话的、又不是回合流已经收过尾的，就刷新。 */
  onBusTurnEnded(e: TurnEndedEvent): void {
    if (e.sessionId.length === 0 || e.sessionId !== this.currentId) {
      return;
    }
    if (e.turnId.length > 0 && e.turnId === this.settledTurnId) {
      return;
    }
    if (this.liveOn) {
      if (e.turnId.length > 0 && e.turnId === this.followTurnId) {
        // 回合流没送来 Finished（比如在别处又接回了一次）：按结束处理
        this.error = endMessage(endOf(e.outcome, e.detail));
        this.finishLive(this.followToken);
      }
      return;
    }
    this.settledTurnId = e.turnId;
    this.afterTurn();
  }

  stop(): void {
    if (this.control !== null) {
      this.control.cancel();
      return;
    }
    // 还在接回途中（手里没有控制）：按回合 id 停
    if (this.liveOn && this.followTurnId.length > 0) {
      this.engine.cancelTurn(this.followTurnId).catch((e: Error) => {
        this.error = describeError(e);
      });
    }
  }

  /** 手动换气（G07，契约 §1.11）。useModel = false 是规则版（不联网，毫秒级）；true 用当前模型提炼（最长约 25 秒）。 */
  async compact(useModel: boolean): Promise<void> {
    const sid = this.currentId;
    if (sid.length === 0 || this.compacting || this.liveOn) {
      return;
    }
    this.compacting = true;
    try {
      const r = await this.engine.compactSession(sid, useModel);
      promptAction.showToast({ message: compactMessage(r, useModel), duration: 3000 });
      if (sid === this.currentId) {
        await this.loadFrames(true);
        await this.refreshHarness();
      }
    } catch (e) {
      this.error = describeError(e as Error);
    }
    this.compacting = false;
  }

  // —— 贴图（G06） ——

  /** 选图：模型不收图时不打开图库，只给提示（契约 §1.10：先置灰，不只靠捕获 MODEL_NO_VISION）。 */
  async pickImages(): Promise<void> {
    if (this.visionOff) {
      this.visionGate = true;
      return;
    }
    const room = MAX_IMAGES - this.picStore.length;
    if (room <= 0) {
      this.error = `每次最多 ${MAX_IMAGES} 张图`;
      return;
    }
    if (this.picking) {
      return;
    }
    this.picking = true;
    try {
      const uris = await pickImageUris(room);
      let bad = 0;
      for (const u of uris) {
        if (this.picStore.length >= MAX_IMAGES) {
          break;
        }
        const img = await readPickedImage(u);
        if (img === null) {
          bad += 1;
          continue;
        }
        const thumb = await decodeImage(img, PIC_THUMB_EDGE);
        this.picSeq += 1;
        this.picStore.push(new PendingPic(`p${this.picSeq}`, img, thumb));
      }
      this.picKeys = this.picStore.map((x: PendingPic) => x.key);
      if (bad > 0) {
        this.error = `有 ${bad} 张图读不出来，或者压不到 4MB 以内，没有加上`;
      }
    } catch (e) {
      this.error = `没能打开图库：${(e as Error).message}`;
    }
    this.picking = false;
  }

  removePic(key: string): void {
    this.picStore = this.picStore.filter((x: PendingPic) => x.key !== key);
    this.picKeys = this.picStore.map((x: PendingPic) => x.key);
  }

  clearPics(): void {
    this.picStore = [];
    this.picKeys = [];
  }

  /** 某张附件的缩略图（解不出来是 null）。 */
  thumbOf(key: string): image.PixelMap | null {
    const hit = this.picStore.find((x: PendingPic) => x.key === key);
    return hit !== undefined ? hit.thumb : null;
  }

  openViewer(seq: number, index: number, total: number): void {
    this.viewerSeq = seq;
    this.viewerIndex = index;
    this.viewerTotal = total;
    this.viewerOn = true;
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

  /**
   * 用户消息。images：这一帧带了几张图；seq ≥ 0 是历史帧（显示缩略图，点开看大图），
   * seq < 0 是进行中的回合（图刚交出去，还没有帧号，只写张数）。
   */
  @Builder
  userBubble(text: string, steer: boolean, images: number, seq: number) {
    Column({ space: 4 }) {
      if (steer) {
        Text('实时插话')
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }
      if (images > 0 && seq >= 0) {
        Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.End }) {
          ForEach(indexList(images), (i: number) => {
            Column() {
              FrameThumb({
                sessionId: this.currentId,
                seq: seq,
                index: i,
                onOpen: () => {
                  this.openViewer(seq, i, images);
                }
              })
            }
            .padding(3)
          }, (i: number) => `${seq}-${i}`)
        }
        .width('100%')
        .id('user_images')
      } else if (images > 0) {
        Text(`附了 ${images} 张图`)
          .fontSize(12)
          .fontColor(this.p.textMuted)
      }
      if (text.length > 0) {
        Text(text)
          .fontSize(15)
          .fontColor(this.p.onAccent)
          .padding({ left: 12, right: 12, top: 8, bottom: 8 })
          .backgroundColor(this.p.accentPrimary)
          .borderRadius(14)
          .copyOption(CopyOptions.LocalDevice)
      }
    }
    .alignItems(HorizontalAlign.End)
    .width('100%')
    .padding({ left: 40 })
    .id('user_bubble')
  }

  /** 历史里的助手回复（按 Markdown 渲染）。文字不会再变，按值传参没问题。 */
  @Builder
  assistantText(text: string) {
    Column() {
      MarkdownView({ text: text })
    }
    .padding({ left: 12, right: 12, top: 8, bottom: 8 })
    .backgroundColor(this.p.surface1)
    .borderRadius(14)
    .width('100%')
    .id('assistant_text')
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
      this.userBubble(f.text, f.steer, f.images, f.seq)
    } else if (f.kind === 'assistant') {
      this.assistantText(f.text)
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
      // liveUser / liveImages 在 liveOn 变真之前就设好了，这里按值传没问题。续跑、接回没有这一条（用户那句已经在帧里）
      if (this.liveUser.length > 0 || this.liveImages > 0) {
        this.userBubble(this.liveUser, false, this.liveImages, -1)
      }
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
          Text(this.liveNote.length > 0 ? this.liveNote : '正在组织回复')
            .fontSize(13)
            .fontColor(this.p.textMuted)
            .layoutWeight(1)
        }
        .width('100%')
      } else {
        // 直接读 this.liveText 交给 MarkdownView 的 @Prop（@Builder 参数按值传，流式文字不会刷新进去）；
        // 每批文字到了 MarkdownView 全量重解析一次
        Column() {
          MarkdownView({ text: this.liveText })
        }
        .padding({ left: 12, right: 12, top: 8, bottom: 8 })
        .backgroundColor(this.p.surface1)
        .borderRadius(14)
        .width('100%')
        .id('assistant_streaming')
      }
    }
    .width('100%')
    .id('live_turn')
  }

  /** 续跑 / 放弃横幅（G01，文案同安卓 ChatScreen）：结果不明要写清楚「续跑可能重复执行」。 */
  @Builder
  resumeBanner() {
    Column({ space: 6 }) {
      Text(pendingTitle(this.pendingKind))
        .fontSize(14)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.p.warn)
        .id('resume_title')
      Text(pendingHint(this.pendingKind))
        .fontSize(12)
        .fontColor(this.p.textSecondary)
      if (this.pendingDetail.length > 0) {
        Text(this.pendingDetail)
          .fontSize(12)
          .fontColor(this.p.textMuted)
          .maxLines(3)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .copyOption(CopyOptions.LocalDevice)
      }
      Row({ space: 8 }) {
        Button(this.resolving ? '处理中…' : '续跑')
          .primaryButton(this.p)
          .enabled(!this.resolving)
          .onClick(() => {
            this.resolve(ResolveAction.Resume);
          })
          .id('resume_button')
        Button('放弃')
          .plainButton(this.p)
          .enabled(!this.resolving)
          .onClick(() => {
            this.resolve(ResolveAction.Abandon);
          })
          .id('abandon_button')
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(10)
    .backgroundColor(this.p.surface2)
    .border({ width: { left: 3 }, color: this.p.warn })
    .id('resume_banner')
  }

  /** 视觉门禁：当前模型不收图（附件入口置灰时点了，或者已经选了图又换了模型）。 */
  @Builder
  visionGateStrip() {
    Row({ space: 8 }) {
      Text(NO_VISION_HINT)
        .fontSize(12)
        .fontColor(this.p.warn)
        .layoutWeight(1)
      Button('去设置')
        .plainButton(this.p)
        .onClick(() => {
          this.goSettings();
        })
        .id('vision_gate_open')
    }
    .width('100%')
    .padding({ left: 12, right: 12, top: 6, bottom: 6 })
    .backgroundColor(this.p.surface2)
    .id('vision_gate')
  }

  /** 输入框上方的附件条：缩略图可以横向滑，右上角删掉。 */
  @Builder
  attachStrip() {
    Scroll() {
      Row({ space: 8 }) {
        ForEach(this.picKeys, (k: string) => {
          PicThumb({
            thumb: this.thumbOf(k),
            onRemove: () => {
              this.removePic(k);
            }
          })
        }, (k: string) => k)
      }
      .padding({ left: 12, right: 12, top: 4 })
    }
    .scrollable(ScrollDirection.Horizontal)
    .scrollBar(BarState.Off)
    .width('100%')
    .id('chat_attachments')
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
          // 回合在跑也能切：原来那个会话的回合只放掉更新、照常跑，切回来再接上（G05）
          this.showSessions = false;
          this.open(s.id);
        })
        .id(`session_row_${s.id}`)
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
            .onClick(() => {
              this.newSession();
            })
            .id('chat_new_session')
        }
        .width('100%')
        .padding({ left: 12, right: 12, top: 8, bottom: 8 })

        // 肺活量（G07）：有窗口才显示
        if (this.vitalsOn && this.vitals.windowTokens > 0) {
          LungBar({
            vitals: this.vitals,
            compacting: this.compacting,
            busy: this.liveOn,
            onCompact: (useModel: boolean) => {
              this.compact(useModel);
            }
          })
        }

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

        // 续跑 / 放弃（G01）：只认当前会话的；有回合在跑时不显示
        if (this.pendingOn && !this.liveOn) {
          this.resumeBanner()
        }

        List({ scroller: this.scroller, space: 10 }) {
          if (this.showEarlier()) {
            ListItem() {
              Row() {
                Button(this.loadingEarlier ? '正在加载更早的历史…' : `加载更早的历史（当前 ${this.frameCount} 帧）`)
                  .plainButton(this.p)
                  .enabled(!this.loadingEarlier)
                  .onClick(() => {
                    this.loadEarlier();
                  })
                  .id('chat_load_earlier')
              }
              .width('100%')
              .justifyContent(FlexAlign.Center)
              .padding({ top: 8 })
            }
          }
          if (this.showEmpty()) {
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
        .onScrollIndex((start: number, end: number) => {
          // 记下顶上那一条（加载更早后保持位置）和是不是停在底部（流式时只在底部才跟着滚）
          this.firstVisible = start;
          this.atBottom = end >= this.listCount() - 1;
        })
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

        Column() {
          if (this.picKeys.length > 0) {
            this.attachStrip()
          }
          if (this.visionOff && (this.visionGate || this.picKeys.length > 0)) {
            this.visionGateStrip()
          }
          Row({ space: 8 }) {
            // 贴图（G06）：模型不收图时置灰，点了只给提示；回合在跑时不能加图（插话只能是文字）
            Button(this.picking ? '读取中' : '贴图')
              .plainButton(this.p)
              .fontColor(this.visionOff || this.liveOn || this.picKeys.length >= MAX_IMAGES ? this.p.textMuted : this.p.textPrimary)
              .enabled(this.ready && !this.liveOn && !this.picking)
              .onClick(() => {
                this.pickImages();
              })
              .id('chat_pick_image')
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
              .enabled(this.canSend())
              .onClick(() => {
                this.send();
              })
              .id('chat_send')
          }
          .width('100%')
          .padding({ left: 12, right: 12, top: 8, bottom: 8 })
        }
        .width('100%')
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
      if (this.viewerOn) {
        ImageViewer({
          sessionId: this.currentId,
          seq: this.viewerSeq,
          index: this.viewerIndex,
          total: this.viewerTotal,
          onClose: () => {
            this.viewerOn = false;
          }
        })
      }
    }
    .width('100%')
    .height('100%')
    .onVisibleAreaChange([0.0, 1.0], (visible: boolean, ratio: number) => {
      // 切回对话页（比如在设置里选了模型回来）：重取模型能力和水位，不轮询
      if (visible && ratio > 0) {
        this.onShown();
      }
    })
  }
}
