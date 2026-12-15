/*
 * 灵境舞台的情绪契约和进程内唯一的情绪导演入口：照安卓 ui/stage/StageMood.kt 一比一翻译。
 *
 * 三方共用：
 * - 情绪导演（D16）实现 StageMood，对应电脑端 affective.rs 的 AffectiveDirector；
 * - 舞台 / 点按 / 对话页伴随舞台（D08、D17）只读 StageMood；
 *
 * 和 Kotlin 不一样的地方：
 * - StageAction、AffectiveState、AffectiveModulation 定义在 AffectiveDirector.ets（避免循环引用），本文件原样再导出。
 * - object StageMood 改成只有静态成员的 class。Kotlin 的 StateFlow / SharedFlow 换成本文件的 StageValueFlow / StageCueFlow：
 *   - StageMood.state.value、StageMood.ttsSpeaking.value 读当前值，subscribe(fn) 订阅变化（返回取消订阅的函数）；
 *   - StageMood.cues.subscribe(fn) 收指令。没人订阅时发的指令直接丢掉（同 SharedFlow replay = 0）。
 *   - 回调在每个入口（feed、setZen、setTtsSpeaking、tick、modulation）做完自己的事之后同步调用：先按顺序发完这次的指令，
 *     再发 state 变化（同 Kotlin 的发出顺序）。回调里可以再调 StageMood。
 * - ArkTS 只有一个 JS 线程，不加锁。
 * - feed 吃的是中立的 StageTurnInput（接线层从 TurnUpdate 组装），不是安卓的 TurnUiState；turnViewOf 做同样的映射。
 * - TurnView / ToolView / feedView / replyWhisperOf / cleanReplyForSpeechOrWhisper / resetForTest 在 Kotlin 是 internal，这里导出。
 * - 时钟：Kotlin 默认 System.nanoTime()；这里默认 systemDateTime.getUptime(STARTUP, true)（开机以来的纳秒，单调）。
 *   resetForTest(clock) 照样能换假时钟（纳秒）。
 */
import systemDateTime from '@ohos.systemDateTime';
import { EmotionTint, applyEmotionBase } from './EmotionTint';
import {
  AffectiveDirector,
  AffectiveDirective,
  AffectiveModulation,
  AffectiveState,
  StageAction,
  codePointCount
} from './AffectiveDirector';

export {
  StageAction,
  STAGE_ACTIONS,
  stageActionLabelZh,
  AffectiveState,
  AFFECTIVE_STATES,
  affectiveStateLabelZh,
  AffectiveModulation
} from './AffectiveDirector';

/**
 * 离散指令（电脑端 AffectiveDirective 编上 seq）：切态时下发一次。
 * - motion：动作 id 照电脑端：free_idle、think_chin、point_explain、wave_hello、happy_cheer、heart_hands、wink_playful、shy_fidget 等；
 *   舞台不认识的就只换姿态、不演动作。
 * - whisper：轻语气泡里的一句话，可以为 null。
 * - seq：单调递增，用来区分两条一样的指令。
 */
export class StageCue {
  readonly seq: number;
  readonly state: AffectiveState;
  readonly action: StageAction;
  readonly motion: string | null;
  readonly whisper: string | null;

  constructor(seq: number, state: AffectiveState, action: StageAction, motion: string | null, whisper: string | null) {
    this.seq = seq;
    this.state = state;
    this.action = action;
    this.motion = motion;
    this.whisper = whisper;
  }
}

/** 替代 Kotlin StateFlow：有当前值，值变了（!==）才通知。 */
export class StageValueFlow<T> {
  private v: T;
  private listeners: Array<(v: T) => void> = [];

  constructor(initial: T) {
    this.v = initial;
  }

  get value(): T {
    return this.v;
  }

  /** 订阅变化；返回取消订阅的函数。订阅时不会立刻回调当前值（要当前值读 value）。 */
  subscribe(listener: (v: T) => void): () => void {
    this.listeners.push(listener);
    return () => {
      const i = this.listeners.indexOf(listener);
      if (i >= 0) {
        this.listeners.splice(i, 1);
      }
    };
  }

  /** 只给 StageMood 用：换值，变了就通知。 */
  publish(next: T): void {
    if (next === this.v) {
      return;
    }
    this.v = next;
    const ls = this.listeners.slice();
    for (const l of ls) {
      l(next);
    }
  }
}

/** 替代 Kotlin SharedFlow<StageCue>（replay 0）：没人订阅时发的直接丢掉。 */
export class StageCueFlow {
  private listeners: Array<(c: StageCue) => void> = [];

  /** 订阅指令；返回取消订阅的函数。 */
  subscribe(listener: (c: StageCue) => void): () => void {
    this.listeners.push(listener);
    return () => {
      const i = this.listeners.indexOf(listener);
      if (i >= 0) {
        this.listeners.splice(i, 1);
      }
    };
  }

  /** 只给 StageMood 用。 */
  publish(c: StageCue): void {
    const ls = this.listeners.slice();
    for (const l of ls) {
      l(c);
    }
  }
}

/** 导演关心的那部分回合状态（安卓 TurnView，internal data class）。由 turnViewOf 映射，单元测试也可以直接喂。 */
export interface TurnView {
  /** 还没有 turnId（TurnSession 刚建好）时为 null。 */
  turnId: string | null;
  /** 整轮累加的思考文本。 */
  reasoning: string;
  /** 整轮累加的正文（各步连在一起）。 */
  text: string;
  tools: ToolView[];
  /** 待回答的 askId；没有为 null。 */
  askId: string | null;
  /** 待批准的 requestId；没有为 null。 */
  approvalId: string | null;
  finished: boolean;
  /** 结束了且不是正常完成（取消、出错、中断、结果不明、步数上限、重复熔断）。 */
  failed: boolean;
}

/** 安卓 ToolView。running = 这个工具此刻在运行（安卓是 phase == STARTED）。 */
export interface ToolView {
  callId: string;
  name: string;
  running: boolean;
}

/**
 * feed 的中立输入：一个回合到目前为止的累加快照（安卓是 TurnUiState）。接线层从 TurnUpdate 累加出来，每次变化喂一次。
 * - turnId：还没拿到时为 null（这时 feed 什么都不做，等下一次）；
 * - reasoning / text：整轮累加的思考 / 正文（不是增量；正文各步连在一起，不要在步之间清空）；
 * - tools：本轮出现过的工具，按出现顺序；running = 正在跑（鸿蒙 ToolRunStatus.Running），跑完（Ok / Failed / Denied / Done）为 false；
 * - pendingAskId：正在等用户回答的 ask id（AskPrompt.id），答了 / 关了置 null；
 * - pendingApprovalId：正在等批准的 request id（ApprovalPrompt.id），批了 / 拒了置 null；
 * - finished：收到 Finished（TurnEnd）了；
 * - completed：结束方式是正常完成（EndKind.Completed）；
 * - hasError：结束时带错误（安卓 TurnSummary.error != null；鸿蒙 EndKind.Failed 或 TurnEnd.detail 非空）。
 */
export interface StageTurnInput {
  turnId: string | null;
  reasoning: string;
  text: string;
  tools: StageToolInput[];
  pendingAskId: string | null;
  pendingApprovalId: string | null;
  finished: boolean;
  completed: boolean;
  hasError: boolean;
}

/** StageTurnInput 里的一个工具。 */
export interface StageToolInput {
  callId: string;
  name: string;
  running: boolean;
}

/**
 * StageTurnInput → TurnView，尽量薄（安卓 turnViewOf(TurnUiState)）。
 * 结束判定和电脑端有意不同：只有正常完成且没有错误才算成功，步数上限、重复熔断这类没做完的也不庆祝。
 */
export function turnViewOf(s: StageTurnInput): TurnView {
  const tools: ToolView[] = s.tools.map((t: StageToolInput): ToolView => {
    const v: ToolView = { callId: t.callId, name: t.name, running: t.running };
    return v;
  });
  const view: TurnView = {
    turnId: s.turnId,
    reasoning: s.reasoning,
    text: s.text,
    tools: tools,
    askId: s.pendingAskId,
    approvalId: s.pendingApprovalId,
    finished: s.finished,
    failed: s.finished && (!s.completed || s.hasError)
  };
  return view;
}

/** 跟着的回合里，已经交给导演的部分。 */
class Track {
  readonly turnId: string;
  reasoningLen: number = 0;
  textLen: number = 0;
  /** callId → 上次看到时是否在运行（只增不删：重新挂 observer 后工具列表从空开始，旧的不算新的）。 */
  readonly tools: Map<string, boolean> = new Map<string, boolean>();
  askId: string | null = null;
  approvalId: string | null = null;
  finished: boolean = false;
  /** 正文分段点：每出现一个新工具时的正文长度（电脑端每调一次工具就把助手消息切成新的一条）。 */
  segmentStarts: number[] = [];

  constructor(turnId: string) {
    this.turnId = turnId;
  }
}

const NO_TIME: number = Number.NEGATIVE_INFINITY;
const STEP_SEC: number = 0.25;
const MAX_CATCH_UP_SEC: number = 30.0;
const ASK_REASON: string = '收到待拍板的确认问题，请查看并决定';

function defaultClock(): number {
  return systemDateTime.getUptime(systemDateTime.TimeType.STARTUP, true);
}

/**
 * 进程内唯一的情绪导演入口（Kotlin object StageMood）。
 * - 输入：feed（正在跟的回合快照；null 表示不再跟）、setTtsSpeaking（本机朗读开始 / 结束）、setZen（静谧，动效档 Off 时为 true）。
 * - 输出：state（当前状态）、cues（离散指令）、modulation()（当前连续调制目标值，舞台每帧读一次）、ttsSpeaking。
 * - 时间：内部按单调时钟推进。舞台在画时每帧调 tick；没有舞台在画时，各入口会先推进到当前时刻。
 */
export class StageMood {
  static readonly state: StageValueFlow<AffectiveState> = new StageValueFlow<AffectiveState>(AffectiveState.Idle);
  static readonly cues: StageCueFlow = new StageCueFlow();
  /**
   * 本机正在朗读（由 setTtsSpeaking 驱动，静谧时也照实反映）。
   * 电脑端朗读时不冒轻语气泡，朗读期间来的那句直接丢掉，不排队。
   */
  static readonly ttsSpeaking: StageValueFlow<boolean> = new StageValueFlow<boolean>(false);

  /**
   * 回复轻语显示多久（毫秒）：电脑端 show_bubble_silent(whisper, 5.2)（main.rs:8251-8255）。
   * 回复轻语是单独一条 StageCue：回合正常完成（不静谧）时，紧跟在这一轮的收尾指令后面发；
   * whisper 是清洗过的最新回复（最多 96 字，超出加 "..."），motion 为 null，state 是导演当前状态，
   * action 沿用上一条指令的姿态（不换姿态，不会是 Alert）。
   */
  static readonly REPLY_WHISPER_MS: number = 5200;

  /** 单调时钟（纳秒）。单元测试用 resetForTest 换成假时钟。 */
  static clock: () => number = defaultClock;

  private static director: AffectiveDirector = new AffectiveDirector();
  private static tint: EmotionTint | null = null;
  private static zen: boolean = false;
  private static lastNanos: number = NO_TIME;
  private static seq: number = 0;
  /** 上一条发出的指令的姿态：回复轻语沿用它，不换姿态。 */
  private static lastAction: StageAction = StageAction.Idle;
  /** 正在跟的回合；null 表示没在跟。 */
  private static track: Track | null = null;
  /** 最近一个已经演完结束的回合：它的状态再被喂进来（哪怕中间 feed(null) 过）也不重演。 */
  private static lastFinishedId: string | null = null;
  /** 这次入口里攒下、还没发出去的指令（入口做完再按顺序发）。 */
  private static outbox: StageCue[] = [];

  /**
   * 当前连续调制（舞台每帧读）。给的是目标值，切态时会跳变；舞台自己用 AffectiveModulation.approach 平滑。
   */
  static modulation(): AffectiveModulation {
    StageMood.catchUp();
    // 内核情绪当底色（FFI 21 §1.21 B）：静谧时不叠，和导演的静谧一致
    const m = applyEmotionBase(StageMood.director.currentModulation(), StageMood.zen ? null : StageMood.tint);
    StageMood.finishEntry();
    return m;
  }

  /** 更新情绪底色：回合结束后、打开灵境页时 emotionState() 拉的。 */
  static setEmotion(t: EmotionTint | null): void {
    StageMood.tint = t;
  }

  /** 当前的情绪底色（静谧时为 null）。 */
  static emotionTint(): EmotionTint | null {
    return StageMood.zen ? null : StageMood.tint;
  }

  /** 推进到当前时刻（舞台每帧调）。 */
  static tick(): void {
    StageMood.catchUp();
    StageMood.finishEntry();
  }

  /** 喂入正在跟的回合状态；null 表示不再跟（换会话、页面销毁）。 */
  static feed(turn: StageTurnInput | null): void {
    StageMood.feedView(turn === null ? null : turnViewOf(turn));
  }

  static setZen(zen: boolean): void {
    StageMood.catchUp();
    StageMood.zen = zen;
    StageMood.act((d: AffectiveDirector) => d.setZenMode(zen));
    StageMood.finishEntry();
  }

  static setTtsSpeaking(active: boolean): void {
    StageMood.catchUp();
    StageMood.act((d: AffectiveDirector) => d.onTtsSpeaking(active));
    StageMood.ttsSpeaking.publish(active);
    StageMood.finishEntry();
  }

  /** feed 的本体：映射之后的一层（Kotlin internal）。 */
  static feedView(view: TurnView | null): void {
    StageMood.catchUp();
    StageMood.applyView(view);
    StageMood.finishEntry();
  }

  /**
   * 把这次的回合状态和上次的比，差异翻译成导演调用。同一个状态重复喂进来没有差异，什么都不发。
   * 一次里有好几处变化时按这个顺序：新回合 → 待拍板解除 → 思考 → 正文 → 工具 → 待拍板出现 → 结束。
   */
  private static applyView(v: TurnView | null): void {
    if (v === null) {
      StageMood.detachQuietly();
      return;
    }
    // 还没有 turnId：状态是累加的，等 turnId 到了，这段内容会一起出现在下一次的状态里，不会丢。
    const id = v.turnId;
    if (id === null) {
      return;
    }
    if (id === StageMood.lastFinishedId) {
      return;
    }
    let t = StageMood.track;
    if (t === null || t.turnId !== id) {
      // 新回合：turnId 变了，或者从没在跟变成在跟
      t = new Track(id);
      StageMood.track = t;
      StageMood.act((d: AffectiveDirector) => d.onTurnStart());
    }
    if (t.finished) {
      return;
    }

    // 1. 待回答 / 待批准 全部消失 → 解除警觉
    const hadPending = t.askId !== null || t.approvalId !== null;
    if (hadPending && v.askId === null && v.approvalId === null) {
      StageMood.act((d: AffectiveDirector) => d.onApprovalResolved());
    }

    // 2. 思考变长 → 新增的部分（变短说明重新挂了 observer、从头累加，只记长度不补发）
    if (v.reasoning.length > t.reasoningLen) {
      const delta = v.reasoning.substring(t.reasoningLen);
      StageMood.act((d: AffectiveDirector) => d.onReasoningDelta(delta));
    }
    t.reasoningLen = v.reasoning.length;

    // 3. 正文变长 → 新增的部分（导演自己只看最新 48 字的短句）
    if (v.text.length > t.textLen) {
      const delta = v.text.substring(t.textLen);
      StageMood.act((d: AffectiveDirector) => d.onSpeakingDelta(delta));
    } else if (v.text.length < t.textLen) {
      t.segmentStarts = []; // 重新挂了 observer、正文从头累加：旧分段点作废
    }
    t.textLen = v.text.length;

    // 4. 新工具，或某个工具变成运行中 → 专注（ask_user 由导演自己转成待拍板）；新工具同时记一个正文分段点
    for (const tool of v.tools) {
      const had = t.tools.has(tool.callId);
      const before = had ? (t.tools.get(tool.callId) as boolean) : false;
      t.tools.set(tool.callId, tool.running);
      const segs = t.segmentStarts;
      if (!had && (segs.length === 0 || segs[segs.length - 1] !== v.text.length)) {
        segs.push(v.text.length);
      }
      if (!had || (tool.running && !before)) {
        const name = tool.name;
        StageMood.act((d: AffectiveDirector) => d.onToolWorking(name));
      }
    }

    // 5. 待回答 / 待批准 出现（换了一个新的也算）→ 待拍板，台词照电脑端
    const newAsk = v.askId !== null && v.askId !== t.askId;
    const newApproval = v.approvalId !== null && v.approvalId !== t.approvalId;
    t.askId = v.askId;
    t.approvalId = v.approvalId;
    if (newAsk) {
      // 电脑端收到新的待拍板问题时的原话（workspace/mod.rs:1979）
      StageMood.act((d: AffectiveDirector) => d.onNeedsApproval(ASK_REASON));
    } else if (newApproval) {
      // 传空串用导演自己的默认台词「有待拍板的事项，等待你的确认。」
      StageMood.act((d: AffectiveDirector) => d.onNeedsApproval(''));
    }

    // 6. 结束：只有正常完成且没有错误才算成功
    if (v.finished) {
      t.finished = true;
      StageMood.lastFinishedId = id;
      StageMood.endTurn(v.failed);
      // 7. 回复轻语：只在正常完成、且不静谧时发
      if (!v.failed && !StageMood.director.isZenMode()) {
        const w = replyWhisperOf(v.text, t.segmentStarts);
        if (w !== null) {
          StageMood.emitReplyWhisper(w);
        }
      }
    }
  }

  /** 回合收尾：on_turn_success，然后如果导演还停在待拍板就解除（手机上回合一结束挂起的 ask / 审批就作废了）。 */
  private static endTurn(failed: boolean): void {
    StageMood.act((d: AffectiveDirector) => d.onTurnSuccess(failed));
    if (StageMood.director.currentState() === AffectiveState.NeedsApproval) {
      StageMood.act((d: AffectiveDirector) => d.onApprovalResolved());
    }
  }

  /** feed(null)：不再跟这个回合。按「中止」收尾——安静回到待机，绝不演成功动作；回合已经结束过就什么都不做。 */
  private static detachQuietly(): void {
    const t = StageMood.track;
    if (t === null) {
      return;
    }
    StageMood.track = null;
    if (t.finished) {
      return;
    }
    StageMood.endTurn(true);
  }

  /** 调导演的一个方法；它产生了指令就编号放进待发队列。 */
  private static act(call: (d: AffectiveDirector) => void): void {
    call(StageMood.director);
    const d: AffectiveDirective | null = StageMood.director.takeDirective();
    if (d === null) {
      return;
    }
    StageMood.seq += 1;
    StageMood.lastAction = d.action;
    StageMood.outbox.push(new StageCue(StageMood.seq, d.state, d.action, d.motionId, d.whisper));
  }

  /** 回复轻语单独发一条 StageCue（形状见 REPLY_WHISPER_MS）。舞台按「后来的盖掉先来的」处理。 */
  private static emitReplyWhisper(whisper: string): void {
    StageMood.seq += 1;
    StageMood.outbox.push(new StageCue(StageMood.seq, StageMood.director.currentState(), StageMood.lastAction, null, whisper));
  }

  /** 入口收尾：先按顺序发这次攒下的指令，再同步 state（Kotlin publishState）。 */
  private static finishEntry(): void {
    const out = StageMood.outbox;
    StageMood.outbox = [];
    for (const c of out) {
      StageMood.cues.publish(c);
    }
    StageMood.state.publish(StageMood.director.currentState());
  }

  /**
   * 按单调时钟把导演推进到当前时刻：按每段 ≤ 0.25 秒连续推进（等价于电脑端这段时间里一直在出帧），
   * 间隔超过 30 秒按 30 秒算。
   */
  private static catchUp(): void {
    const now = StageMood.clock();
    const last = StageMood.lastNanos;
    StageMood.lastNanos = now;
    if (last === NO_TIME || now <= last) {
      return;
    }
    let left = Math.min((now - last) / 1e9, MAX_CATCH_UP_SEC);
    while (left > 0.0) {
      const step = Math.min(left, STEP_SEC);
      StageMood.director.advance(step);
      left -= step;
    }
  }

  /** 单元测试用：换时钟、清空导演和回合跟踪（订阅本身不换，已有的订阅照样收得到）。 */
  static resetForTest(clock?: () => number): void {
    StageMood.clock = clock === undefined ? defaultClock : clock;
    StageMood.director = new AffectiveDirector();
    StageMood.lastNanos = NO_TIME;
    StageMood.seq = 0;
    StageMood.lastAction = StageAction.Idle;
    StageMood.track = null;
    StageMood.lastFinishedId = null;
    StageMood.outbox = [];
    StageMood.tint = null;
    StageMood.zen = false;
    StageMood.state.publish(AffectiveState.Idle);
    StageMood.ttsSpeaking.publish(false);
  }
}

/**
 * 回复轻语的正文：电脑端 latest_assistant_reply_text + sync_reply_emotion_and_whisper。
 * 从最后一段往前找第一段「按 240 字清洗后不为空」的，再把它按 96 字清洗一遍作为轻语。
 * segmentStarts 是新工具出现时的正文长度（UTF-16 下标），把整轮正文切成电脑端的一条条消息。整轮都没有正文就返回 null。
 */
export function replyWhisperOf(text: string, segmentStarts: number[]): string | null {
  let end = text.length;
  for (let k = segmentStarts.length; k >= 0; k--) {
    const rawStart = k === 0 ? 0 : segmentStarts[k - 1];
    const start = Math.min(Math.max(rawStart, 0), end);
    const latest = cleanReplyForSpeechOrWhisper(text.substring(start, end), 240);
    end = start;
    if (latest.length > 0) {
      const w = cleanReplyForSpeechOrWhisper(latest, 96);
      return w.length > 0 ? w : null;
    }
  }
  return null;
}

/**
 * 电脑端 clean_reply_for_speech_or_whisper（workspace/mod.rs:225-252）逐字移植：
 * - 去掉 ` * # > [ ] 六个符号；
 * - 空白（Rust 的 Unicode 空白，含换行、全角空格）折成一个空格，开头的空白不留；
 * - 攒够 maxChars 个字（按码点）就停，两头去空格；
 * - 原文（含被去掉的符号和空白）超过 maxChars 个字就在末尾加 "..."。
 */
export function cleanReplyForSpeechOrWhisper(raw: string, maxChars: number): string {
  let out = '';
  let count = 0;
  let prevSpace = false;
  let i = 0;
  while (i < raw.length) {
    const cp = raw.codePointAt(i) as number;
    const len: number = cp > 0xFFFF ? 2 : 1;
    const ch = raw.substring(i, i + len);
    i += len;
    if (cp === 0x60 || cp === 0x2A || cp === 0x23 || cp === 0x3E || cp === 0x5B || cp === 0x5D) {
      continue;
    }
    if (isRustWhitespace(cp)) {
      if (!prevSpace && count > 0) {
        out += ' ';
        count++;
      }
      prevSpace = true;
    } else {
      out += ch;
      count++;
      prevSpace = false;
    }
    if (count >= maxChars) {
      break;
    }
  }
  // 所有空白都已换成 ' '，Rust 的 trim() 在这里就等于只去两头的 ' '
  let a = 0;
  let b = out.length;
  while (a < b && out.charAt(a) === ' ') {
    a++;
  }
  while (b > a && out.charAt(b - 1) === ' ') {
    b--;
  }
  const trimmed = out.substring(a, b);
  return (codePointCount(raw) > maxChars && trimmed.length > 0) ? trimmed + '...' : trimmed;
}

/** Rust char::is_whitespace（Unicode White_Space）：含 U+0085，不含 U+001C–U+001F。 */
function isRustWhitespace(cp: number): boolean {
  if (cp === 0x09 || cp === 0x0A || cp === 0x0B || cp === 0x0C || cp === 0x0D || cp === 0x20 || cp === 0x85 ||
    cp === 0xA0 || cp === 0x1680 || cp === 0x2028 || cp === 0x2029 || cp === 0x202F || cp === 0x205F || cp === 0x3000) {
    return true;
  }
  return cp >= 0x2000 && cp <= 0x200A;
}
