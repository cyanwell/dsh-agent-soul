// 底栏「对话」：当前会话、历史帧（「加载更早」往前翻）、进行中的回合（流式、停止、插话；打开会话时接回在跑的回合）、
// 思考和工具折叠、助手回复按 Markdown 渲染、ask_user、审批、续跑 / 放弃横幅、肺活量条和换气、贴图、会话列表。
// 红线（同安卓）：结果不明永不自动重发（只有用户点了「续跑」才动）；一个会话同时只有一个回合，回合进行中再发是插话。
// 回合怎么跟：开新回合（startTurn）、续跑（resolveInterrupted）、继续执行（continueTurn）、接回（attachTurn）都走同一条显示路径：
// beginLive 拿一个跟随号 → sinkFor(号) 收更新 → adopt 记下控制；切会话、页面销毁时 detachLive 只放掉更新，回合照常跑。
// FFI 17（照安卓 ui/chat/*）：
// - 主动想起的线索卡（UpdateKind.MemoryRecall）：不落帧，按「会话 + turnId」留在 common/chat/Recalls.ets，
//   挂在这一轮的用户消息下面、回复上面；还没对上号时先放在进行中回合的最上面。点卡打开门牌原文抽屉（view/echo/EchoOpenSheet）。
// - 步数到顶（StepLimit）横幅和「继续执行（+80 步）」；输入区选本轮步数（跟随设置 / 120 / 300 / 不封顶）。
// - 会话级模型：右上「⋯」菜单或标题下面那行打开，可以跟随全局或单独选供应商、模型、思考强度。
// - 会话列表的检索：标题、ID 当场筛，2 个字起再查正文（searchSessions），点命中打开那个会话并滚到那一帧。
// - 历史 assistant 帧的思考（reasoning）默认折叠显示。
// - 引擎重启（AppStorage engineGeneration 变了）整页重载，原来的会话还在就留在它上面；线索一起清空。
import image from '@ohos.multimedia.image';
import promptAction from '@ohos.promptAction';
import {
  ActiveTurn,
  ApprovalPrompt,
  AskPrompt,
  AskReply,
  AskReplyKind,
  ContextSlotsInfo,
  EMPTY_SLOTS,
  ContextVitalsInfo,
  EndKind,
  EngineApi,
  EngineError,
  FrameItem,
  ImageBytes,
  MAX_IMAGES,
  MemoryRecallInfo,
  ModelChoice,
  PendingTurn,
  PendingTurnKind,
  PhaseKind,
  ResolveAction,
  SessionItem,
  ToolRun,
  TurnControl,
  TurnEnd,
  TurnEndedEvent,
  TurnOriginKind,
  TurnPhase,
  TurnSink,
  TurnUpdate,
  UNLIMITED_STEPS,
  UpdateKind,
  askReply,
  checkImages,
  checkMaxSteps,
  describeError,
  endOf,
  phaseOf,
  RewindNoteInfo,
  RewindOutcomeInfo
} from '../engine/EngineApi';
import { onTurnEnded, onTurnStarted } from '../engine/EngineBus';
import { getEngine } from '../engine/EngineHolder';
import { beginTurnBackground, settleTurnBackground, watchTurnsForBackground } from '../common/BackgroundTurn';
import { ChatItem, DEFAULT_LEDGER_NAME, eventLabel, groupFrames, mergeTool, phaseLabel, shortTime } from '../common/Logic';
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
import { ChatOpenRequest, parseChatOpen } from '../common/chat/ChatJump';
import {
  sessionFoldLabel,
  sessionHasFoldToggle,
  sessionRelativeTime,
  sessionVisibleCount
} from '../common/chat/SessionListRules';
import {
  RecallMark,
  anchorLooseRecalls,
  anchorTurnRecalls,
  bindRecallTurn,
  clearRecalls,
  forgetSessionRecalls,
  lastUserSeq,
  nextFollowToken,
  noteRecall,
  placeRecalls,
  recallMeta,
  recallScore,
  recallSheetTitle,
  recallSnippet
} from '../common/chat/Recalls';
import {
  StepCap,
  effortSuffix,
  itemIndexOfSeq,
  loadStepCap,
  saveStepCap,
  stepCapOf,
  stepCapToast,
  withReasoning
} from '../common/chat/TurnControls';
import { Collapsible, ErrorLine, ToolGroup } from './Widgets';
import { FrameThumb, ImageViewer, PicThumb } from './chat/ChatImages';
import { LungBar } from './chat/LungBar';
import { CheckpointTimeline } from './chat/CheckpointTimeline';
import { CompilePanel, FocusPanel } from './ffi20/Ffi20Views';
import { rewindDividerText, timelineError } from '../common/chat/TimelineText';
import { MarkdownView } from './chat/MarkdownView';
import { RecallCard } from './chat/RecallCard';
import { SessionModelPanel } from './chat/SessionModelPanel';
import { BODY_MIN_CHARS, SessionBodySearch } from './chat/SessionSearch';
import { StepCapChip, StepLimitBanner } from './chat/TurnControls';
import { EchoOpenSheet } from './echo/EchoOpenSheet';
import { SoulModeSwitch } from './remote/SoulModeSwitch';
import { CompanionStage } from '../stage/companion/CompanionStage';
import { stageTurnInputOf } from '../stage/feed/StageFeed';
import { StageMood } from '../stage/logic/StageMood';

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
/** 检索点进来、命中的那一帧不在已加载的页里时，最多往前翻几页（每页 FIRST_PAGE 帧，同安卓 JUMP_PAGES）。 */
const JUMP_PAGES: number = 5;
/** 主动想起推来后查这一轮用户消息时取最近几帧。 */
const RECALL_PROBE_FRAMES: number = 50;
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
  @StorageProp('themeId') themeId: string = '';
  goSettings: () => void = () => {};
  /** 去「设置 → 远程灵魂」（顶上的本机 / 远程切换条切到远程、还没配地址时用；MainTabs 传进来）。 */
  goRemote: () => void = () => {};
  /** 远程灵魂（§1.18 H）：记过的远程地址（RemoteSoulStore 的 REMOTE_URL_KEY）和模式（REMOTE_MODE_KEY）。切换条只在记过地址或已在远程模式时出现。 */
  @StorageProp('remoteUrl') remoteUrl: string = '';
  @StorageProp('remoteMode') remoteOn: boolean = false;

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
  /** 上一轮的上下文统计（三段式肺活量、六槽）。 */
  @State lungStats: ContextSlotsInfo = EMPTY_SLOTS;
  @State compacting: boolean = false;
  // —— 贴图（G06）：图的字节和缩略图放在 picStore（不进 @State），界面只绑 key 列表 ——
  @State visionOff: boolean = false;
  @State visionGate: boolean = false;
  @State picKeys: string[] = [];
  @State picking: boolean = false;
  @State viewerOn: boolean = false;
  /** 引擎代数（EngineHolder.ENGINE_GENERATION_KEY）：重启成功 +1，变了就整页重载。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') engineGen: number = 0;
  /** 别的页面让这里打开某个会话（common/chat/ChatJump.ets 的 CHAT_OPEN_REQUEST_KEY，装饰器里写字面值）。 */
  @StorageProp('chatOpenRequest') @Watch('onOpenRequest') openRequest: string = '';
  /** 账本的显示名：线索卡把 `墨:12` 说成「<账本名> 第 12 行」。 */
  @State ledgerName: string = DEFAULT_LEDGER_NAME;
  // —— 主动想起（FFI 17）：当前会话已经对上号、用户帧在已加载页里的线索；进行中回合还没对上号的线索 ——
  @State recallView: RecallMark[] = [];
  @State recallLive: RecallMark[] = [];
  // —— 门牌原文抽屉（点线索卡打开） ——
  @State echoPtr: string = '';
  @State echoTitle: string = '';
  // —— 步数到顶（A33）：上一轮以 StepLimit 结束，对话末尾给「继续执行」 ——
  @State limitOn: boolean = false;
  @State limitSteps: number = 0;
  // —— 本轮步数上限（A32）：STEP_CAPS 的 key，记在本机 ——
  @State stepCapKey: string = 'follow';
  // —— 会话级模型（A31）：smProvider 为空 = 这个会话跟随全局；g* 是全局选的 ——
  @State smProvider: string = '';
  @State smModel: string = '';
  @State smEffort: string = '';
  @State gModel: string = '';
  @State gEffort: string = '';
  @State modelPanelOn: boolean = false;
  // —— 会话列表的检索（F02） ——
  @State sessionQuery: string = '';
  /** 会话超过 10 条时是否全部展开（默认折叠，U-07）。 */
  @State sessionsShowAll: boolean = false;
  // —— 检查点时间旅行（U-24） ——
  @State timelineOn: boolean = false;
  /** 聚焦面板、编译清单面板（FFI 20 §1.20 A、D），盖在对话页上。 */
  @State focusOn: boolean = false;
  @State compileOn: boolean = false;
  /** 刚做完的一次回溯：底部给「撤销」；发了新消息、换了会话、撤销过就收起。 */
  @State rewoundOn: boolean = false;
  @State rewoundTitle: string = '';
  @State rewoundHidden: number = 0;
  private rewoundSid: string = '';
  private rewoundSafety: string = '';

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
  /** 步数到顶横幅属于哪个会话（换了会话就不显示）。 */
  private limitSid: string = '';
  /** 页面还没起来时收到的「打开会话」请求（start 里第一次打开会话时照办）。 */
  private pendingOpen: ChatOpenRequest | null = null;
  private offStarted: () => void = () => {};
  private offEnded: () => void = () => {};
  /** 灵境情绪喂入（stage/feed/StageFeed.ets）：这一次跟随用的回合键（空串 = 还没定），审批弹窗挂着的 id。 */
  private stageTurnKey: string = '';
  private stageApprovalId: string | null = null;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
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
    this.stepCapKey = loadStepCap();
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
    const req = this.pendingOpen;
    this.pendingOpen = null;
    if (req !== null) {
      await this.openAt(req.sessionId, req.seq);
      return;
    }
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
      this.noteGlobal(s.ledgerName, s.llm.model, s.llm.reasoningEffort ?? '');
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  /** 记下账本名和全局选的模型（标题下面那行「全局：…」用）。 */
  noteGlobal(ledgerName: string, model: string, effort: string): void {
    this.ledgerName = ledgerName.length > 0 ? ledgerName : DEFAULT_LEDGER_NAME;
    this.gModel = model;
    this.gEffort = effort;
  }

  /** 这个会话单独用的模型（null = 跟随全局）记进界面状态。 */
  setSessionModelState(c: ModelChoice | null): void {
    this.smProvider = c !== null ? c.provider : '';
    this.smModel = c !== null ? c.model : '';
    this.smEffort = c !== null ? (c.reasoningEffort ?? '') : '';
  }

  /**
   * 取一次就绪状态、当前模型能力（视觉门禁）和水位。时机按契约 §1.10：切会话、回合结束后、换气后、
   * 选模型后（切回对话页时）；不轮询。模型能力查不到（比如模型名为空）就当不知道：不置灰贴图，由引擎在发送时把关。
   * 会话单独选了模型（FFI 17）时，看图门禁按会话的模型算。
   */
  async refreshHarness(): Promise<void> {
    const sid = this.currentId;
    try {
      const s = await this.engine.status();
      this.ready = s.llm.ready;
      this.notReadyReason = s.llm.reason ?? '模型没配好';
      this.readinessLoaded = true;
      this.noteGlobal(s.ledgerName, s.llm.model, s.llm.reasoningEffort ?? '');
      let sm: ModelChoice | null = null;
      if (sid.length > 0) {
        try {
          sm = await this.engine.sessionModel(sid);
        } catch (e) {
          sm = null;
        }
        if (sid === this.currentId) {
          this.setSessionModelState(sm);
        }
      }
      const provider = sm !== null ? sm.provider : s.llm.provider;
      const model = sm !== null ? sm.model : s.llm.model;
      let off = false;
      if (provider.length > 0 && model.length > 0) {
        try {
          const prof = await this.engine.modelProfile(provider, model);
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
          // 体征刷新的同时重读上一轮的上下文统计（三段式肺活量、六槽，U-01 / U-23）；拿不到就是一整段
          const s = await this.engine.contextStats(sid);
          if (sid === this.currentId) {
            this.lungStats = s ?? EMPTY_SLOTS;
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
      // 到顶横幅、会话模型都跟着会话走：换了会话先收起（会话模型随后由 refreshHarness 重读）
      this.limitOn = false;
      this.rewoundOn = false;
      this.setSessionModelState(null);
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
    // 历史 assistant 帧的思考（FFI 17）：同一轮各步的思考攒到这一轮显示出来的回复上
    this.items = withReasoning(groupFrames(list), list);
    this.refreshRecalls();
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
      this.anchorFallback(sid);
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
    return this.items.length === 0 && !this.liveOn && !this.showEarlier() && !this.showLimit();
  }

  /** 步数到顶横幅（A33）：只认当前会话的；有回合在跑时不显示。 */
  showLimit(): boolean {
    return this.limitOn && !this.liveOn && this.limitSid === this.currentId;
  }

  /** List 里的条目数（顺序同 build：加载更早、空白占位、条目、进行中的回合、到顶横幅）。 */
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
    if (this.showLimit()) {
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
      // 会话删了，它的线索也不留（门牌已经打不开了）
      forgetSessionRecalls(s.id);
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

  /** 会话列表一行下面的小字：帧数 · 生成中 / 更新时间 · 会话单独用的模型。 */
  sessionMetaLine(s: SessionItem): string {
    const m = s.model;
    const own = m !== undefined ? ` · 会话模型 ${m.model}` : '';
    return `${s.frames} 帧 · ${s.activeTurn !== undefined ? '生成中' : shortTime(s.updatedAt)}${own}`;
  }

  sessionKey(s: SessionItem): string {
    const m = s.model;
    return `${s.id}|${this.titlesVersion}|${s.updatedAt}|${s.frames}|${m !== undefined ? m.model : ''}`;
  }

  /** 会话列表按检索词筛标题（本机改过的名字）和 ID，不分大小写。 */
  filteredSessions(): SessionItem[] {
    const q = this.sessionQuery.trim().toLowerCase();
    if (q.length === 0) {
      return this.sessions;
    }
    return this.sessions.filter((s: SessionItem) =>
      sessionTitle(s).toLowerCase().includes(q) || s.id.toLowerCase().includes(q));
  }

  /** 会话列表实际显示的几条：超过 10 条时默认只列前 10 条（U-07）。 */
  shownSessions(): SessionItem[] {
    const all = this.filteredSessions();
    return all.slice(0, sessionVisibleCount(all.length, this.sessionsShowAll, this.sessionQuery.trim().length > 0));
  }

  /** 检索词够长了：会话列表下面再查正文。 */
  bodySearchOn(): boolean {
    return this.sessionQuery.trim().length >= BODY_MIN_CHARS;
  }

  /** 能不能对话：全局模型配好了，或者这个会话单独选了模型（A31：全局没配好不影响它）。 */
  canTalk(): boolean {
    return this.ready || this.smProvider.length > 0;
  }

  /** 标题下面那行：这个会话用的是哪个模型（「会话：…」单独选的，「全局：…」跟随全局）。 */
  modelLine(): string {
    if (this.smProvider.length > 0) {
      return `会话：${this.smModel}${effortSuffix(this.smEffort)}`;
    }
    if (this.ready && this.gModel.length > 0) {
      return `全局：${this.gModel}${effortSuffix(this.gEffort)}`;
    }
    return '模型没配好';
  }

  /** 「跟随全局」后面括号里写的全局模型。 */
  globalModelLabel(): string {
    return this.gModel.length > 0 ? `${this.gModel}${effortSuffix(this.gEffort)}` : '';
  }

  placeholder(): string {
    if (!this.canTalk()) {
      return '模型没配好';
    }
    if (this.liveOn) {
      return '插话纠偏……';
    }
    return this.picKeys.length > 0 ? '说点什么（也可以只发图）' : '说点什么';
  }

  /** 发送键能不能点：换气途中不能发（同一会话会报忙）；回合在跑时只能插文字。 */
  canSend(): boolean {
    if (!this.canTalk() || this.compacting || this.currentId.length === 0) {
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
    // 本轮步数上限（A32）：输入区选的；「跟随设置」不传，用设置里的 maxSteps
    const cap = stepCapOf(this.stepCapKey);
    if (cap.steps >= 0) {
      const bad = checkMaxSteps(cap.steps);
      if (bad.length > 0) {
        this.error = bad;
        return;
      }
    }
    this.input = '';
    this.error = '';
    const token = this.beginLive(text, images.length, '');
    this.runTurn(token, sid, text, images, cap.steps);
  }

  /** maxSteps：本轮步数上限，-1 = 跟随设置（不传）。 */
  async runTurn(token: number, sessionId: string, text: string, images: ImageBytes[], maxSteps: number): Promise<void> {
    try {
      const c = await this.engine.startTurn(sessionId, text, this.sinkFor(token), images.length > 0 ? images : undefined,
        maxSteps >= 0 ? maxSteps : undefined);
      // 开起来了：图已经交出去；用户直接发新消息 = 放弃待处理的中断（引擎处理），横幅收起；到顶横幅也不再显示
      if (images.length > 0) {
        this.clearPics();
      }
      this.pendingOn = false;
      this.visionGate = false;
      if (this.limitSid === sessionId) {
        this.limitOn = false;
      }
      // 发了新消息：回溯的「撤销」条收起（撤销仍可以在时间轴里对保护点再回溯）
      this.rewoundOn = false;
      this.adopt(token, c);
    } catch (e) {
      const err = e as Error;
      this.error = describeError(err);
      if (err instanceof EngineError && err.code === 'MODEL_NO_VISION') {
        // 引擎说当前模型不收图：入口置灰，给去设置的提示（图留着，用户自己删）
        this.visionOff = true;
        this.visionGate = true;
      }
      if (err instanceof EngineError && err.code === 'PROVIDER_UNCONFIGURED' && this.smProvider.length > 0) {
        // 会话单独选的供应商后来没了 key（FFI 17）：给改回跟随全局的路
        this.error = `这个会话单独选的供应商现在没有可用的 key：${err.message}。到供应商页填 key，或者点右上「⋯」→「这个会话用哪个模型」改回「跟随全局」。`;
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
    // 跟随号全局递增（主动想起的线索按它认是不是这一轮，对话页组件重建了也不会撞号）
    this.followToken = nextFollowToken();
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
    this.stageTurnKey = '';
    this.stageApprovalId = null;
    this.refreshRecalls();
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
    // 开回合时引擎可能在 startTurn 返回之前就推来了主动想起：那时还不知道回合 id，这里补上
    bindRecallTurn(token, c.turnId);
    if (token !== this.followToken || !this.liveOn) {
      c.detach();
      return;
    }
    this.control = c;
    this.followTurnId = c.turnId;
    this.refreshRecalls();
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
      this.stageApprovalId = (u.approval as ApprovalPrompt).id;
      this.showApproval(u.approval as ApprovalPrompt);
    } else if (u.kind === UpdateKind.Usage) {
      // 用量变了：借这个时机重取一次水位（契约 §1.10「刷新时机」）
      this.refreshVitals();
    } else if (u.kind === UpdateKind.MemoryRecall && u.recall !== undefined) {
      this.onRecall(u.recall as MemoryRecallInfo, token);
    } else if (u.kind === UpdateKind.Finished) {
      const end = u.end;
      // 灵境：回合结束（Finished 没带结果按没做完算，不庆祝）
      this.feedStage(end !== undefined ? end : endOf(EndKind.Interrupted, ''));
      if (end !== undefined && end.kind === EndKind.StepLimit) {
        // 步数到顶（A33）：不当错误报，对话末尾给「继续执行」横幅
        this.error = '';
        this.showStepLimit(this.currentId, end.steps ?? 0);
      } else {
        this.error = endMessage(end);
      }
      this.finishLive(token);
    }
    // 灵境情绪喂入：回合快照变了就喂一次（结束那一下在 Finished 里喂过）
    if (u.kind === UpdateKind.Phase || u.kind === UpdateKind.Text || u.kind === UpdateKind.Reasoning ||
      u.kind === UpdateKind.Tool || u.kind === UpdateKind.Ask || u.kind === UpdateKind.Approval) {
      this.feedStage(null);
    }
  }

  /**
   * 把正在跟的回合喂给灵境情绪导演（照安卓 ChatViewModel.follow 里的 StageMood.feed(st)）。end 为 null 表示还没结束。
   * 回合键：接回 / 续跑时开头就知道真回合 id 就用它；新开的回合拿到控制之前还不知道，用跟随号拼一个，同一次跟随里不换。
   */
  feedStage(end: TurnEnd | null): void {
    if (this.stageTurnKey.length === 0) {
      this.stageTurnKey = this.followTurnId.length > 0 ? this.followTurnId : `chat-follow-${this.followToken}`;
    }
    StageMood.feed(stageTurnInputOf(this.stageTurnKey, this.liveReasoning, this.liveText, this.liveTools,
      this.askOn ? this.ask.id : null, this.stageApprovalId, end));
  }

  // —— 主动想起（FFI 17，契约 §1.17 C） ——

  /**
   * 回合推来一条线索：按「会话 + turnId」记下（接回时补发的同一条不重复记），先显示在进行中回合的最上面，
   * 再去查这一轮的用户消息是哪一帧，挂上去（回合结束重读历史后就显示在那条用户消息下面）。
   */
  onRecall(r: MemoryRecallInfo, token: number): void {
    const sid = this.currentId;
    const turnId = this.followTurnId;
    if (!noteRecall(sid, turnId, token, r)) {
      return;
    }
    this.refreshRecalls();
    this.scrollToBottom(false);
    this.anchorRecalls(sid, token, turnId);
  }

  /**
   * 想起只在用户回合第 1 步推，这时这一轮的用户消息已经落盘，而且是会话里最后一条用户发的消息（插话不算）。
   * 开回合时不能先算：用户帧可能还没落盘。查不到也不报错：回合结束重读历史时再挂到最后一条用户消息下面（anchorFallback）。
   */
  async anchorRecalls(sid: string, token: number, turnId: string): Promise<void> {
    try {
      const b = await this.engine.frames(sid, RECALL_PROBE_FRAMES);
      if (anchorTurnRecalls(sid, token, turnId, lastUserSeq(b.frames)) && sid === this.currentId) {
        this.refreshRecalls();
      }
    } catch (e) {
      // 查不到先不管：线索还显示在进行中的回合里
    }
  }

  /** 推来时没查到用户帧的线索（很少见）：回合已经不在跟了，就挂到这一页最后一条用户消息下面（同安卓 open 里的兜底）。 */
  anchorFallback(sid: string): void {
    if (!this.liveOn && anchorLooseRecalls(sid, lastUserSeq(this.frames))) {
      this.refreshRecalls();
    }
  }

  /**
   * 重新摆线索（common/chat/Recalls.placeRecalls）：用户帧在已加载页里的挂在那条消息下面（recallView）；
   * 进行中回合还没对上号的摆到进行中回合的最上面（recallLive）。挂的那条用户消息在更早的历史里就先不显示，往前翻到了自然出来。
   */
  refreshRecalls(): void {
    const pl = placeRecalls(this.currentId, this.frames, this.liveOn, this.followToken, this.followTurnId);
    if (pl.under.length > 0 || this.recallView.length > 0) {
      this.recallView = pl.under;
    }
    if (pl.live.length > 0 || this.recallLive.length > 0) {
      this.recallLive = pl.live;
    }
  }

  /** 挂在帧号 seq 那条用户消息下面的线索。 */
  recallsUnder(seq: number): RecallMark[] {
    return this.recallView.filter((m: RecallMark) => m.anchor === seq);
  }

  /** 会话 id → 显示的标题（本机改过名的用本机的）；不在列表里给空串。 */
  sessionTitleOf(sid: string): string {
    const v = this.titlesVersion;
    const s = this.sessions.find((x: SessionItem) => x.id === sid);
    return s !== undefined && v >= 0 ? sessionTitle(s) : '';
  }

  recallMetaOf(m: RecallMark): string {
    return recallMeta(m.recall, this.ledgerName, this.sessionTitleOf(m.recall.sessionId ?? ''));
  }

  /** 点了线索卡：打开门牌原文抽屉。 */
  openRecall(m: RecallMark): void {
    this.echoTitle = recallSheetTitle(m.recall, this.sessionTitleOf(m.recall.sessionId ?? ''));
    this.echoPtr = m.recall.ptr;
  }

  /**
   * 门牌抽屉「到对话里看」、会话检索点进来：打开那个会话，命中的帧不在已加载的页里就往前翻，最多 JUMP_PAGES 页；
   * 翻到了滚过去，翻不到就提示在更早的地方，列表滚到最上面「加载更早的历史」那里。seq < 0 只打开会话。
   */
  async openAt(sid: string, seq: number): Promise<void> {
    this.showSessions = false;
    await this.open(sid);
    if (seq < 0 || sid !== this.currentId) {
      return;
    }
    let pages = 0;
    while (pages < JUMP_PAGES && sid === this.currentId && this.frames.length > 0 && this.frames[0].seq > seq &&
      this.hasMore && this.frames.length < MAX_FRAMES) {
      try {
        const b = await this.engine.framesBefore(sid, this.frames[0].seq, FIRST_PAGE);
        if (sid !== this.currentId) {
          return;
        }
        const seen = new Set<number>(this.frames.map((f: FrameItem) => f.seq));
        const older = b.frames.filter((f: FrameItem) => !seen.has(f.seq));
        this.setFrames(older.concat(this.frames), b.hasMore && older.length > 0);
        if (older.length === 0) {
          break;
        }
      } catch (e) {
        this.error = describeError(e as Error);
        break;
      }
      pages += 1;
    }
    if (sid !== this.currentId) {
      return;
    }
    if (this.frames.length > 0 && this.frames[0].seq > seq && this.hasMore) {
      promptAction.showToast({ message: `第 ${seq} 帧在更早的位置，往上点「加载更早的历史」能翻到`, duration: 3000 });
      this.keepPosition(0);
      return;
    }
    const idx = itemIndexOfSeq(this.items, seq);
    if (idx >= 0) {
      this.keepPosition(idx + (this.showEarlier() ? 1 : 0));
    }
  }

  /** 别的页面（记忆、检索、体检的门牌抽屉）让这里打开某个会话：页面已经起来就马上跳，没起来就等 start。 */
  onOpenRequest(): void {
    const req = parseChatOpen(this.openRequest);
    if (req === null) {
      return;
    }
    if (!this.started) {
      this.pendingOpen = req;
      return;
    }
    this.echoPtr = '';
    this.modelPanelOn = false;
    this.openAt(req.sessionId, req.seq);
  }

  // —— 步数到顶（A33，FFI 17 continueTurn） ——

  showStepLimit(sid: string, steps: number): void {
    this.limitSid = sid;
    this.limitSteps = steps;
    this.limitOn = true;
    this.scrollToBottom(false);
  }

  /**
   * 「继续执行」：引擎在会话末尾落一条用户帧「请继续完成上一轮没做完的工作。」再开回合，这里不另加消息；
   * 开起来后和续跑一样跟。返回 null 表示回合在接上之前已经跑完了：刷新帧就能看到结果。
   * 先收起横幅再继续：连点两下也只继续一次。会话里已经有回合在跑（TURN_ACTIVE）就不用再给横幅了；别的错误把横幅留着好再点。
   */
  async continueAfterLimit(maxSteps: number): Promise<void> {
    const sid = this.currentId;
    if (!this.showLimit() || this.compacting || sid.length === 0) {
      return;
    }
    this.limitOn = false;
    this.error = '';
    const token = this.beginLive('', 0, maxSteps === UNLIMITED_STEPS ? '正在继续执行（不封顶）' : '正在继续执行（+80 步）');
    try {
      const c = await this.engine.continueTurn(sid, this.sinkFor(token), maxSteps);
      if (c === null) {
        // 已经跑完：帧里有结果
        promptAction.showToast({ message: '这一轮已经跑完了', duration: 2000 });
        await this.finishLive(token);
      } else {
        this.adopt(token, c);
      }
    } catch (e) {
      const err = e as Error;
      this.error = describeError(err);
      await this.finishLive(token);
      const busy = err instanceof EngineError && err.code === 'TURN_ACTIVE';
      if (!busy && sid === this.currentId) {
        this.limitSid = sid;
        this.limitOn = true;
      }
    }
  }

  // —— 本轮步数上限（A32） ——

  pickStepCap(c: StepCap): void {
    if (c.key === this.stepCapKey) {
      return;
    }
    this.stepCapKey = c.key;
    saveStepCap(c.key);
    promptAction.showToast({ message: stepCapToast(c), duration: 2000 });
  }

  // —— 会话级模型（A31） ——

  /** 右上「⋯」菜单。 */
  chatMenu(): MenuElement[] {
    const out: MenuElement[] = [];
    out.push({
      value: '这个会话用哪个模型…',
      action: () => {
        this.openModelPanel();
      }
    });
    out.push({
      value: '会话列表与检索…',
      action: () => {
        this.showSessions = true;
      }
    });
    return out;
  }

  openModelPanel(): void {
    if (this.currentId.length === 0) {
      this.goSettings();
      return;
    }
    this.modelPanelOn = true;
  }

  /** 会话模型存好了：标题下面那行、会话列表里的小字、看图门禁和水位都跟上。 */
  async applySessionModel(c: ModelChoice | null): Promise<void> {
    this.setSessionModelState(c);
    await this.reloadSessions();
    await this.refreshHarness();
  }

  // —— 引擎重启（FFI 17） ——

  /**
   * 引擎重启成功（engineGeneration 变了）：旧引擎上正在跟的回合、线索、横幅全部作废，整页重载。
   * 原来的会话在新数据根里还在就留在它上面，否则回到第一个会话（没有就新建一个）。
   */
  onGeneration(): void {
    this.detachLive();
    clearRecalls();
    this.engine = getEngine();
    this.limitOn = false;
    this.echoPtr = '';
    this.modelPanelOn = false;
    this.askOn = false;
    this.renamingId = '';
    this.deletingId = '';
    this.error = '';
    if (this.started) {
      this.reloadAll();
    }
  }

  async reloadAll(): Promise<void> {
    const keep = this.currentId;
    await this.refreshReadiness();
    await this.reloadSessions();
    this.currentId = '';
    this.setFrames([], false);
    this.pendingOn = false;
    this.vitalsOn = false;
    this.setSessionModelState(null);
    const hit = this.sessions.find((x: SessionItem) => x.id === keep);
    if (hit !== undefined) {
      await this.open(keep);
    } else if (this.sessions.length > 0) {
      await this.open(this.sessions[0].id);
    } else {
      await this.newSession();
    }
  }

  /** 这一轮收尾（回合流收到 Finished、开不起来、接回时已经跑完）：只认当前的跟随号。 */
  async finishLive(token: number): Promise<void> {
    if (token !== this.followToken || !this.liveOn) {
      return;
    }
    this.followToken = nextFollowToken();
    this.settledTurnId = this.followTurnId;
    this.followTurnId = '';
    this.control = null;
    this.liveOn = false;
    this.askOn = false;
    // 灵境：不再跟这个回合（已经喂过结束的就什么都不做；没开起来的按中止安静收尾）
    StageMood.feed(null);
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
    this.followToken = nextFollowToken();
    this.followTurnId = '';
    this.control = null;
    this.liveOn = false;
    this.askOn = false;
    // 灵境：放掉回合（同安卓 ChatViewModel.detach 里的 StageMood.feed(null)）
    StageMood.feed(null);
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
    // 这一轮之前推过的线索（切走前记下的）：用户帧已经在刚刷的帧里就挂在它下面，否则放在进行中回合的最上面
    this.refreshRecalls();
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
        this.feedStage(endOf(e.outcome, e.detail));
        if (e.outcome === EndKind.StepLimit) {
          this.error = '';
          this.showStepLimit(e.sessionId, e.steps);
        } else {
          this.error = endMessage(endOf(e.outcome, e.detail));
        }
        this.finishLive(this.followToken);
      }
      return;
    }
    this.settledTurnId = e.turnId;
    // 没在跟的用户回合步数到顶了（比如接回没成功）：也给「继续执行」；自主回合不给
    if (e.outcome === EndKind.StepLimit && e.origin !== TurnOriginKind.Autonomy) {
      this.showStepLimit(e.sessionId, e.steps);
    }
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
    if (this.liveOn) {
      // 灵境：待回答解除
      this.feedStage(null);
    }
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
    if (this.stageApprovalId === id) {
      // 灵境：待批准解除
      this.stageApprovalId = null;
      if (this.liveOn) {
        this.feedStage(null);
      }
    }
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
      // 原因（FFI 21 §1.21 C）放在最前面：先说为什么要批准，再说是哪个工具
      message: (a.reason !== undefined && a.reason.length > 0 ? `${a.reason}\n\n` : '') + `工具：${a.tool}\n${a.argsPreview}\n${a.expiresInSec} 秒内有效；批准一次只对这一次调用有效。`,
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
  assistantText(text: string, reasoning: string) {
    Column({ space: 6 }) {
      // 历史帧的思考（FFI 17）：和进行中回合一样默认折叠；同一轮各步的思考已经由 withReasoning 攒到这条回复上
      if (reasoning.length > 0) {
        Column() {
          Collapsible({ title: `深度思考 · 推理过程（${reasoning.length} 字）`, body: reasoning })
        }
        .width('100%')
        .id('assistant_reasoning')
      }
      Column() {
        MarkdownView({ text: text })
      }
      .padding({ left: 12, right: 12, top: 8, bottom: 8 })
      .backgroundColor(this.p.surface1)
      .borderRadius(14)
      .width('100%')
      .id('assistant_text')
    }
    .width('100%')
  }

  /** 一张主动想起的线索卡（文字现算：会话改了名、账本名取到了都跟着变）。 */
  @Builder
  recallCardView(m: RecallMark) {
    RecallCard({
      ptr: m.recall.ptr,
      score: recallScore(m.recall.score),
      meta: this.recallMetaOf(m),
      snippet: recallSnippet(m.recall.snippet),
      onOpen: () => {
        this.openRecall(m);
      }
    })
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
      this.assistantText(f.text, f.reasoning ?? '')
    } else if (f.kind === 'error') {
      this.notice('出错了', f.text, this.p.err)
    } else if (f.kind === 'summary') {
      Collapsible({ title: `检查点 · 上下文换气整理（${f.text.length} 字）`, body: f.text })
    } else if (f.kind === 'event') {
      this.notice(eventLabel(f.subKind), f.text, this.p.info)
    } else if (f.kind === 'rewind' && f.rewind !== undefined) {
      this.rewindDivider(rewindDividerText((f.rewind as RewindNoteInfo).label, (f.rewind as RewindNoteInfo).hiddenFrames))
    }
  }

  /** 对话里的回溯分隔线（U-24，kind = rewind 的控制帧）。 */
  @Builder
  rewindDivider(text: string) {
    Row({ space: 8 }) {
      Divider().layoutWeight(1).color(this.p.warn).opacity(0.5)
      Text(text)
        .fontSize(11)
        .fontColor(this.p.warn)
      Divider().layoutWeight(1).color(this.p.warn).opacity(0.5)
    }
    .width('100%')
    .padding({ top: 6, bottom: 6 })
    .id('rewind_divider')
  }

  /** 回溯成功（时间轴弹层交回来）：关弹层、记下撤销要用的保护点、重读帧和水位。 */
  async didRewind(title: string, r: RewindOutcomeInfo, hidden: number): Promise<void> {
    const sid = this.currentId;
    this.timelineOn = false;
    this.rewoundSid = sid;
    this.rewoundSafety = r.safetyCheckpointId;
    this.rewoundTitle = title;
    this.rewoundHidden = hidden;
    this.rewoundOn = true;
    promptAction.showToast({ message: `已回溯到「${title}」，跳过 ${hidden} 帧`, duration: 3000 });
    if (sid === this.currentId) {
      await this.loadFrames(true);
      await this.refreshHarness();
    }
  }

  /** 撤销刚才那次回溯：对它自动打的保护点再回溯一次（用户已经点了「撤销」，不再二次确认）。 */
  async undoRewind(): Promise<void> {
    const sid = this.rewoundSid;
    if (!this.rewoundOn || sid.length === 0) {
      return;
    }
    try {
      const t = await this.engine.rewindPreview(sid, this.rewoundSafety);
      await this.engine.rewindToCheckpoint(sid, t.checkpointId, t.confirmToken);
      this.rewoundOn = false;
      promptAction.showToast({ message: '已撤销回溯，回到回溯前的对话', duration: 3000 });
      if (sid === this.currentId) {
        await this.loadFrames(true);
        await this.refreshHarness();
      }
    } catch (e) {
      promptAction.showToast({ message: `没能撤销：${timelineError(e as Error)}`, duration: 3000 });
    }
  }

  /** 换气时间轴弹层（U-24）。 */
  @Builder
  timelineSheet() {
    CheckpointTimeline({
      sessionId: this.currentId,
      busy: this.liveOn || this.compacting,
      onRewound: (title: string, r: RewindOutcomeInfo, hidden: number) => {
        this.didRewind(title, r, hidden);
      },
      onClose: () => {
        this.timelineOn = false;
      }
    })
  }

  /** 对话页底部：刚回溯过，给「撤销」。 */
  @Builder
  rewoundStrip() {
    Row({ space: 8 }) {
      Text(`已回溯到「${this.rewoundTitle}」，跳过 ${this.rewoundHidden} 帧（原话还在）`)
        .fontSize(12)
        .fontColor(this.p.textPrimary)
        .maxLines(2)
        .layoutWeight(1)
      Button('撤销')
        .plainButton(this.p)
        .onClick(() => {
          this.undoRewind();
        })
        .id('rewind_undo')
      Text('知道了')
        .fontSize(12)
        .fontColor(this.p.textSecondary)
        .onClick(() => {
          this.rewoundOn = false;
        })
    }
    .width('100%')
    .padding({ left: 12, right: 12, top: 6, bottom: 6 })
    .backgroundColor(this.p.surface2)
    .border({ width: { left: 3 }, color: this.p.warn })
    .id('rewound_strip')
  }

  @Builder
  itemView(it: ChatItem) {
    if (it.tools !== undefined) {
      ToolGroup({ calls: it.tools as ToolRun[] })
    } else if (it.frame !== undefined && (it.frame as FrameItem).kind === 'user') {
      // 用户消息和挂在它下面的主动想起线索放在同一项里：列表项数不变，检索跳转、滚到底的下标都不受影响
      Column({ space: 6 }) {
        this.frameView(it.frame as FrameItem)
        ForEach(this.recallsUnder((it.frame as FrameItem).seq), (m: RecallMark) => {
          this.recallCardView(m)
        }, (m: RecallMark) => m.key)
      }
      .width('100%')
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
      // 主动想起：这一轮的用户帧还没对上号（或者还没刷出来）时，线索放在进行中回合的最上面——用户消息下面、回复上面
      ForEach(this.recallLive, (m: RecallMark) => {
        this.recallCardView(m)
      }, (m: RecallMark) => m.key)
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
          Row({ space: 6 }) {
            Text(sessionTitle(s))
              .fontSize(15)
              .fontColor(s.id === this.currentId ? this.p.accentPrimary : this.p.textPrimary)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .layoutWeight(1)
            // 低饱和相对时间（U-07）：刚刚 / 5m / 7h / 2d
            Text(sessionRelativeTime(s.updatedAt, Date.now()))
              .fontSize(12)
              .fontFamily('monospace')
              .fontColor(this.p.textMuted)
              .id(`session_when_${s.id}`)
          }
          .width('100%')
          Text(this.sessionMetaLine(s))
            .fontSize(12)
            .fontColor(this.p.textMuted)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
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
      // 检索（F02）：标题、ID 当场筛；2 个字起，标题匹配下面再列「正文里提到的」（searchSessions，停 400ms 再查）
      TextInput({ text: this.sessionQuery, placeholder: '检索会话标题、ID 或正文…' })
        .onChange((v: string) => {
          this.sessionQuery = v;
        })
        .id('drawer_search')
      List({ space: 6 }) {
        if (this.filteredSessions().length === 0) {
          ListItem() {
            Text(this.bodySearchOn() ? '标题和 ID 里没有匹配的会话' : '暂无匹配会话，点「+ 新会话」开启对话')
              .fontSize(13)
              .fontColor(this.p.textMuted)
          }
        }
        ForEach(this.shownSessions(), (s: SessionItem) => {
          ListItem() {
            this.sessionRow(s)
          }
        }, (s: SessionItem) => this.sessionKey(s))
        // 超过 10 条：其余收进「展开更多」（U-07，同电脑端左栏）；搜索时全部列出
        if (sessionHasFoldToggle(this.filteredSessions().length, this.sessionQuery.trim().length > 0)) {
          ListItem() {
            Text(sessionFoldLabel(this.filteredSessions().length, this.sessionsShowAll))
              .fontSize(13)
              .fontColor(this.p.accentPrimary)
              .padding({ top: 6, bottom: 6 })
              .onClick(() => {
                this.sessionsShowAll = !this.sessionsShowAll;
              })
              .id('sessions_fold')
          }
        }
        if (this.bodySearchOn()) {
          ListItem() {
            SessionBodySearch({
              query: this.sessionQuery.trim(),
              titleOf: (sid: string): string => this.sessionTitleOf(sid),
              onOpenHit: (sid: string, seq: number) => {
                this.openAt(sid, seq);
              }
            })
          }
        }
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
          Column({ space: 1 }) {
            Text(this.currentTitle())
              .fontSize(17)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.p.textPrimary)
              .textAlign(TextAlign.Center)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .width('100%')
            // 会话级模型（A31）：这个会话用的是哪个；点一下打开选择面板
            Text(this.modelLine())
              .fontSize(11)
              .fontColor(this.smProvider.length > 0 ? this.p.accentPrimary : (this.canTalk() ? this.p.textMuted : this.p.warn))
              .textAlign(TextAlign.Center)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .width('100%')
              .onClick(() => {
                this.openModelPanel();
              })
              .id('chat_model_line')
          }
          .layoutWeight(1)
          Button('新会话')
            .plainButton(this.p)
            .onClick(() => {
              this.newSession();
            })
            .id('chat_new_session')
          Button('⋯')
            .plainButton(this.p)
            .bindMenu(this.chatMenu())
            .id('chat_menu')
        }
        .width('100%')
        .padding({ left: 12, right: 12, top: 8, bottom: 8 })

        // 本机灵魂 / 远程灵魂的显式切换（UI-CONTRACT §1.18 H）：第一行已经放满，单独一窄行，不挤标题和按钮。
        // 只在记过远程地址（连上过一次）或已在远程模式时出现：没用过远程灵魂的人不需要它，也不占对话页的高度
        if (this.remoteUrl.trim().length > 0 || this.remoteOn) {
          Row() {
            SoulModeSwitch({ openConnect: this.goRemote })
          }
          .width('100%')
          .padding({ left: 12, right: 12, bottom: 4 })
        }

        // 肺活量（G07）：有窗口才显示
        if (this.vitalsOn && this.vitals.windowTokens > 0) {
          LungBar({
            vitals: this.vitals,
            stats: this.lungStats,
            compacting: this.compacting,
            busy: this.liveOn,
            onCompact: (useModel: boolean) => {
              this.compact(useModel);
            },
            // 换气时间轴 · 检查点时间旅行（U-24）
            onTimeline: () => {
              this.timelineOn = true;
            },
            // FFI 20 §1.20 A、D
            openFocus: () => {
              this.focusOn = true;
            },
            openCompile: () => {
              this.compileOn = true;
            }
          })
        }

        // 这个会话单独选了模型（A31）时，全局没配好不影响它
        if (this.readinessLoaded && !this.canTalk()) {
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

        // 伴随灵境（D17，stage/companion/CompanionStage.ets）：横幅之下、消息列表之上的一条，能展开 / 全屏，外观里能关
        CompanionStage()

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
            // 被回溯跳过的帧（U-24）：照常显示、画灰，原话不删
            .opacity(it.away === true ? 0.45 : 1)
          }, (it: ChatItem) => `${it.key}|${it.away === true}`)
          if (this.liveOn) {
            ListItem() {
              this.liveView()
            }
          }
          // 步数到顶（A33）：放在对话末尾
          if (this.showLimit()) {
            ListItem() {
              StepLimitBanner({
                steps: this.limitSteps,
                canPress: !this.compacting && !this.liveOn,
                compacting: this.compacting,
                onContinue: (maxSteps: number) => {
                  this.continueAfterLimit(maxSteps);
                },
                onDismiss: () => {
                  this.limitOn = false;
                }
              })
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
        // 刚回溯过（U-24）：给「撤销」
        if (this.rewoundOn && this.rewoundSid === this.currentId) {
          this.rewoundStrip()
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
          // 本轮步数上限（A32）：发新消息时填 maxSteps。回合在跑时发的是插话，用不上，收起来
          if (!this.liveOn) {
            Row() {
              StepCapChip({
                capKey: this.stepCapKey,
                onPick: (c: StepCap) => {
                  this.pickStepCap(c);
                }
              })
            }
            .width('100%')
            .padding({ left: 12, right: 12, top: 6 })
          }
          Row({ space: 8 }) {
            // 贴图（G06）：模型不收图时置灰，点了只给提示；回合在跑时不能加图（插话只能是文字）
            Button(this.picking ? '读取中' : '贴图')
              .plainButton(this.p)
              .fontColor(this.visionOff || this.liveOn || this.picKeys.length >= MAX_IMAGES ? this.p.textMuted : this.p.textPrimary)
              .enabled(this.canTalk() && !this.liveOn && !this.picking)
              .onClick(() => {
                this.pickImages();
              })
              .id('chat_pick_image')
            TextArea({ placeholder: this.placeholder(), text: this.input })
              .layoutWeight(1)
              .constraintSize({ maxHeight: 120 })
              .enabled(this.canTalk())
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
      // 换气时间轴 · 检查点时间旅行（U-24）：盖在对话页上面，「关闭」收起
      if (this.timelineOn && this.currentId.length > 0) {
        this.timelineSheet()
      }
      if (this.focusOn && this.currentId.length > 0) {
        FocusPanel({
          sessionId: this.currentId,
          onClose: () => {
            this.focusOn = false;
          }
        })
      }
      if (this.compileOn && this.currentId.length > 0) {
        CompilePanel({
          sessionId: this.currentId,
          onClose: () => {
            this.compileOn = false;
          }
        })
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
      // 会话级模型（A31）
      if (this.modelPanelOn) {
        SessionModelPanel({
          sessionId: this.currentId,
          curProvider: this.smProvider,
          curModel: this.smModel,
          curEffort: this.smEffort,
          globalLabel: this.globalModelLabel(),
          globalEffort: this.gEffort,
          running: this.liveOn,
          onClose: () => {
            this.modelPanelOn = false;
          },
          onSaved: (c: ModelChoice | null) => {
            this.applySessionModel(c);
          },
          onManage: () => {
            this.goSettings();
          }
        })
      }
      // 门牌原文抽屉（点主动想起的线索卡打开）。「到对话里看」就在对话页里跳过去；对话页跳不到账本页，不给「到账本看」
      if (this.echoPtr.length > 0) {
        EchoOpenSheet({
          pointer: this.echoPtr,
          title: this.echoTitle,
          onClose: () => {
            this.echoPtr = '';
            this.echoTitle = '';
          },
          onOpenSession: (sid: string, seq: number) => {
            this.openAt(sid, seq);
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
