/*
 * 声画情绪导演（D16）：照安卓 ui/stage/AffectiveDirector.kt 一比一翻译（安卓那份是电脑端
 * native/agent-soul-desktop/src/affective.rs v2.6.1 的 AffectiveDirector 逐条移植），纯逻辑，不碰界面。
 *
 * 和 Kotlin 不一样的地方（只是语言写法，行为相同）：
 * - 契约类型 StageAction、AffectiveState、AffectiveModulation 在安卓是 StageMood.kt 里定义的；这里为了避免
 *   StageMood.ets ↔ AffectiveDirector.ets 循环引用，定义在本文件，StageMood.ets 原样再导出（两处 import 都行）。
 * - 带属性的 enum：labelZh 改成查表函数 stageActionLabelZh / affectiveStateLabelZh；entries 改成 STAGE_ACTIONS / AFFECTIVE_STATES。
 * - AffectiveModulation 的扩展函数 approach / isActive 改成实例方法；data class 的 == 改成 equals()。
 * - Float 一律 number（双精度），和 Kotlin 的 f32 在小数点后六七位上可能不同，常数、公式、时序都照抄。
 *
 * 为了和 Rust / Kotlin 逐字一致做的文本处理放在本文件末尾（导出给同目录其他文件用）：
 * - 「字符」按 Unicode 码点数（Rust chars），emoji 算一个字；
 * - 小写只转 ASCII（Rust to_ascii_lowercase）；
 * - trim / isBlank 用 Kotlin 的空白定义（Char.isWhitespace），不用 JS 的 String.trim（两者在 U+001C–U+001F、U+FEFF 上不同）。
 */

// ———————————————————————— 契约类型（安卓 StageMood.kt） ————————————————————————

/** 立绘姿态 7 态（电脑端 live2d.rs 的 Live2DAction；文案照抄 label_zh，见 stageActionLabelZh）。 */
export enum StageAction {
  Idle = 'Idle',
  Happy = 'Happy',
  Think = 'Think',
  Focus = 'Focus',
  Butterfly = 'Butterfly',
  Alert = 'Alert',
  Sleepy = 'Sleepy'
}

/** 同 Kotlin StageAction.entries（声明顺序）。 */
export const STAGE_ACTIONS: StageAction[] = [
  StageAction.Idle, StageAction.Happy, StageAction.Think, StageAction.Focus,
  StageAction.Butterfly, StageAction.Alert, StageAction.Sleepy
];

/** Kotlin StageAction.labelZh。 */
export function stageActionLabelZh(a: StageAction): string {
  switch (a) {
    case StageAction.Idle:
      return '待机';
    case StageAction.Happy:
      return '开心';
    case StageAction.Think:
      return '思考';
    case StageAction.Focus:
      return '专注';
    case StageAction.Butterfly:
      return '蝶讯';
    case StageAction.Alert:
      return '警觉';
    case StageAction.Sleepy:
      return '小憩';
    default:
      return '待机';
  }
}

/** 情绪 6 态 + 待机（电脑端 AffectiveState；文案照抄 label_zh，见 affectiveStateLabelZh）。 */
export enum AffectiveState {
  Idle = 'Idle',
  Reasoning = 'Reasoning',
  ToolWorking = 'ToolWorking',
  Speaking = 'Speaking',
  Success = 'Success',
  Affection = 'Affection',
  NeedsApproval = 'NeedsApproval'
}

/** 同 Kotlin AffectiveState.entries（声明顺序）。 */
export const AFFECTIVE_STATES: AffectiveState[] = [
  AffectiveState.Idle, AffectiveState.Reasoning, AffectiveState.ToolWorking, AffectiveState.Speaking,
  AffectiveState.Success, AffectiveState.Affection, AffectiveState.NeedsApproval
];

/** Kotlin AffectiveState.labelZh。 */
export function affectiveStateLabelZh(s: AffectiveState): string {
  switch (s) {
    case AffectiveState.Idle:
      return '待机';
    case AffectiveState.Reasoning:
      return '思索';
    case AffectiveState.ToolWorking:
      return '专注';
    case AffectiveState.Speaking:
      return '诉说';
    case AffectiveState.Success:
      return '欣喜';
    case AffectiveState.Affection:
      return '温情';
    case AffectiveState.NeedsApproval:
      return '待拍板';
    default:
      return '待机';
  }
}

/**
 * 每帧叠加到立绘上的连续调制（电脑端 AffectiveModulation；静谧时全为 0）。不可变：字段只读，变化都返回新对象。
 * - gazeX / gazeY：视线偏移，+x 向右，+y 向上，大致在 [-1, 1]；
 * - nod：诉说时的微点头幅度 [0, 1]；blush：脸颊红晕 [0, 1]；smile：笑眼 [0, 1]。
 * 构造参数按 Kotlin 的字段顺序（gazeX, gazeY, nod, blush, smile），都默认 0。
 */
export class AffectiveModulation {
  readonly gazeX: number;
  readonly gazeY: number;
  readonly nod: number;
  readonly blush: number;
  readonly smile: number;

  constructor(gazeX: number = 0, gazeY: number = 0, nod: number = 0, blush: number = 0, smile: number = 0) {
    this.gazeX = gazeX;
    this.gazeY = gazeY;
    this.nod = nod;
    this.blush = blush;
    this.smile = smile;
  }

  static readonly ZERO: AffectiveModulation = new AffectiveModulation();

  /** Kotlin data class 的 ==（逐字段相等）。 */
  equals(o: AffectiveModulation): boolean {
    return this.gazeX === o.gazeX && this.gazeY === o.gazeY && this.nod === o.nod &&
      this.blush === o.blush && this.smile === o.smile;
  }

  /** 是否有任何一项明显非零（affective.rs:90-97 is_active；电脑端也没用到，照搬备查）。Kotlin 是扩展函数。 */
  isActive(): boolean {
    return Math.abs(this.gazeX) > 1e-3 || Math.abs(this.gazeY) > 1e-3 || this.nod > 1e-3 || this.blush > 1e-3 ||
      this.smile > 1e-3;
  }

  /**
   * 舞台端每帧把「当前显示的调制」向导演给的目标靠拢（电脑端 soulrig_stage.rs:3647-3658：k = 1 − e^(−7.5·dt)，五项同一个 k）。
   * 用法：cur = cur.approach(StageMood.modulation(), dt)。dt 不是有限正数时原样返回。Kotlin 是扩展函数。
   */
  approach(target: AffectiveModulation, dt: number): AffectiveModulation {
    if (!Number.isFinite(dt) || dt <= 0) {
      return this;
    }
    const k = 1 - Math.exp(-7.5 * dt);
    return new AffectiveModulation(
      this.gazeX + (target.gazeX - this.gazeX) * k,
      this.gazeY + (target.gazeY - this.gazeY) * k,
      this.nod + (target.nod - this.nod) * k,
      this.blush + (target.blush - this.blush) * k,
      this.smile + (target.smile - this.smile) * k
    );
  }
}

// ———————————————————————— 导演 ————————————————————————

/** 离散声画切换指令（affective.rs:100-107 AffectiveDirective）。 */
export class AffectiveDirective {
  readonly state: AffectiveState;
  /** 电脑端 Live2DAction。 */
  readonly action: StageAction;
  /** 动作 id（think_chin、wave_hello……）；null 表示只换姿态、不演动作。 */
  readonly motionId: string | null;
  /** 轻语气泡里的一句话。 */
  readonly whisper: string | null;

  constructor(state: AffectiveState, action: StageAction, motionId: string | null, whisper: string | null) {
    this.state = state;
    this.action = action;
    this.motionId = motionId;
    this.whisper = whisper;
  }
}

/** 全局普通动作最小防抖间隔（秒）（affective.rs:15-16）。 */
const DEFAULT_MOTION_COOLDOWN_SEC: number = 4.5;
/** 温情表演专属防抖间隔（秒）（affective.rs:17-18）。 */
const DEFAULT_AFFECTION_COOLDOWN_SEC: number = 18.0;
/** 待拍板提醒防抖间隔（秒）（affective.rs:19-20）。 */
const DEFAULT_APPROVAL_COOLDOWN_SEC: number = 6.0;
/** 增量短句滑窗字符上限，绝不回扫整篇正文（affective.rs:21-22）。 */
const RECENT_DELTA_WINDOW_CHARS: number = 48;

const AFFECTION_MOTIONS: string[] = ['heart_hands', 'wink_playful', 'shy_fidget'];
const SUCCESS_MOTIONS: string[] = ['wave_hello', 'happy_cheer'];
/** 句末标点（按 UTF-16 单元比较，同 Kotlin 的 Char）。 */
const SENTENCE_ENDS: string = '。！？!?\n';

/** 温情 / 表扬 / 鼓励关键词（affective.rs:559-585，顺序照抄）。 */
const AFFECTION_KEYS: string[] = [
  '谢谢你',
  '多谢你',
  '辛苦啦',
  '辛苦了',
  '真棒',
  '太棒了',
  '好厉害',
  '干得漂亮',
  '很温暖',
  '温暖',
  '陪着你',
  '一直都在',
  '喜欢你',
  '比心',
  '害羞',
  '脸红',
  '俏皮',
  '心动',
  '夸你',
  'thank you',
  'appreciate you',
  'well done',
  'proud of you',
  'heart',
  'blush'
];

/** Kotlin Math.floorMod。 */
function floorMod(a: number, n: number): number {
  return ((a % n) + n) % n;
}

/**
 * 声画情绪闭环导演（affective.rs:109-550）。
 * - 回合事件：onTurnStart、onReasoningDelta、onToolWorking、onSpeakingDelta、onTurnSuccess、onNeedsApproval、onApprovalResolved；
 *   外部状态：setZenMode、onTtsSpeaking。
 * - 时间：advance 推进逻辑时钟（单次最多 0.25 秒）并让短暂的欣喜 / 温情 / 诉说自然回落待机。
 * - 输出：takeDirective 取走待下发的离散指令（只有一个槽位，没取走就会被下一条覆盖，同电脑端）；
 *   currentModulation 给出当前帧的连续调制目标值（平滑在舞台端做，见 AffectiveModulation.approach）。
 * 本类不看钟：时间只由 advance 推进（StageMood 按单调时钟分段喂进来）。
 */
export class AffectiveDirector {
  /** 全局普通动作最小防抖间隔（秒）。 */
  static readonly DEFAULT_MOTION_COOLDOWN_SEC: number = DEFAULT_MOTION_COOLDOWN_SEC;
  /** 温情表演专属防抖间隔（秒）。 */
  static readonly DEFAULT_AFFECTION_COOLDOWN_SEC: number = DEFAULT_AFFECTION_COOLDOWN_SEC;
  /** 待拍板提醒防抖间隔（秒）。 */
  static readonly DEFAULT_APPROVAL_COOLDOWN_SEC: number = DEFAULT_APPROVAL_COOLDOWN_SEC;
  /** 增量短句滑窗字符上限。 */
  static readonly RECENT_DELTA_WINDOW_CHARS: number = RECENT_DELTA_WINDOW_CHARS;

  /** 6 个活跃态（affective.rs:45-53；电脑端也没用到，照搬备查）。Kotlin 是 companion 的常量，这里是静态方法（免得模块加载顺序问题）。 */
  static activeSix(): AffectiveState[] {
    return [
      AffectiveState.Reasoning,
      AffectiveState.ToolWorking,
      AffectiveState.Speaking,
      AffectiveState.Success,
      AffectiveState.Affection,
      AffectiveState.NeedsApproval
    ];
  }

  private state: AffectiveState = AffectiveState.Idle;
  private zenMode: boolean = false;
  /** 预留充裕初始时钟偏移，保证首轮首次事件不被冷启动 0.0 误挡（affective.rs:147）。 */
  private nowSec: number = 100.0;
  private stateEnteredSec: number = 100.0;
  private lastMotionSec: number = 0.0;
  private lastAffectionSec: number = 0.0;
  private lastApprovalSec: number = 0.0;

  private readonly motionCooldownSec: number = DEFAULT_MOTION_COOLDOWN_SEC;
  private readonly affectionCooldownSec: number = DEFAULT_AFFECTION_COOLDOWN_SEC;
  private readonly approvalCooldownSec: number = DEFAULT_APPROVAL_COOLDOWN_SEC;

  private turnActive: boolean = false;
  private reasoningMotionFiredThisTurn: boolean = false;
  private affectionFiredThisTurn: boolean = false;
  private ttsSpeaking: boolean = false;
  private affectionCycle: number = 0;
  private successCycle: number = 0;

  /** 只缓存最新增量短句（滑窗 ≤ 48 字，句末标点截断旧句，绝不扫全文）。 */
  private recentDeltaBuf: string = '';
  private pendingDirective: AffectiveDirective | null = null;

  /** affective.rs:166-169。 */
  currentState(): AffectiveState {
    return this.state;
  }

  /** affective.rs:171-174。 */
  isZenMode(): boolean {
    return this.zenMode;
  }

  /** 切换静谧：开启时立即收敛为端庄待机，并静默抑制所有新声画表演（affective.rs:176-193）。 */
  setZenMode(zen: boolean): void {
    if (this.zenMode === zen) {
      return;
    }
    this.zenMode = zen;
    if (zen) {
      this.state = AffectiveState.Idle;
      this.stateEnteredSec = this.nowSec;
      this.recentDeltaBuf = '';
      this.pendingDirective = new AffectiveDirective(AffectiveState.Idle, StageAction.Idle, 'free_idle', null);
    }
  }

  /**
   * 推进逻辑时钟（秒），让短暂的欣喜 / 温情 / 诉说在收尾后平滑回到待机（affective.rs:195-221）。
   * 单次最多前进 0.25 秒（电脑端的单帧安全夹紧）；手机上长间隔怎么喂见 StageMood 的 catchUp。
   */
  advance(dt: number): void {
    if (!Number.isFinite(dt) || dt <= 0) {
      return;
    }
    this.nowSec += Math.min(Math.max(dt, 0), 0.25);
    if (this.zenMode) {
      this.state = AffectiveState.Idle;
      return;
    }
    const elapsedInState = this.nowSec - this.stateEnteredSec;
    if (this.state === AffectiveState.Success && elapsedInState >= 4.2 && !this.ttsSpeaking) {
      this.backToIdle();
    } else if (this.state === AffectiveState.Affection && elapsedInState >= 4.5 && !this.turnActive && !this.ttsSpeaking) {
      this.backToIdle();
    } else if (this.state === AffectiveState.Speaking && !this.turnActive && !this.ttsSpeaking && elapsedInState >= 1.4) {
      this.backToIdle();
    }
  }

  private backToIdle(): void {
    this.state = AffectiveState.Idle;
    this.stateEnteredSec = this.nowSec;
  }

  /** 取出待下发给舞台的离散指令（affective.rs:223-226）。 */
  takeDirective(): AffectiveDirective | null {
    const d = this.pendingDirective;
    this.pendingDirective = null;
    return d;
  }

  /** 当前帧的连续调制：视线偏置 / 朗读微点头 / 红晕 / 笑眼（affective.rs:228-283）。静谧时全为 0。 */
  currentModulation(): AffectiveModulation {
    if (this.zenMode) {
      return AffectiveModulation.ZERO;
    }
    const age = Math.max(this.nowSec - this.stateEnteredSec, 0.0);
    switch (this.state) {
      case AffectiveState.Idle:
        return AffectiveModulation.ZERO;
      case AffectiveState.Reasoning:
        // 托腮思索时眼神自然微上抬
        return new AffectiveModulation(0.16, 0.30);
      case AffectiveState.ToolWorking:
        // 专注微倾并轻微追视活跃工作区
        return new AffectiveModulation(-0.20, -0.14);
      case AffectiveState.Speaking:
        return new AffectiveModulation(0, 0.02, 0.62, 0, 0.16);
      case AffectiveState.Success: {
        const fade = clampNum(1 - age / 4.2, 0, 1);
        return new AffectiveModulation(0, 0.05 * fade, 0, 0.18 * fade, 0.72 * fade);
      }
      case AffectiveState.Affection: {
        const fade = clampNum(1 - age / 4.8, 0.25, 1);
        return new AffectiveModulation(
          0,
          0.04 * fade,
          (this.turnActive || this.ttsSpeaking) ? 0.38 : 0,
          0.68 * fade,
          0.78 * fade
        );
      }
      case AffectiveState.NeedsApproval:
        return new AffectiveModulation(0, 0.10);
      default:
        return AffectiveModulation.ZERO;
    }
  }

  /** 新一轮对话开始：重置本轮一次性计数与增量短句滑窗（affective.rs:285-291）。 */
  onTurnStart(): void {
    this.turnActive = true;
    this.reasoningMotionFiredThisTurn = false;
    this.affectionFiredThisTurn = false;
    this.recentDeltaBuf = '';
  }

  /** 1. 深度思考增量：Reasoning → think_chin 托腮思索 + 视线微上抬（affective.rs:293-324）。 */
  onReasoningDelta(delta: string): void {
    if (ktIsBlank(delta)) {
      return;
    }
    this.turnActive = true;
    if (this.zenMode) {
      return;
    }
    const enteredNewly = this.state !== AffectiveState.Reasoning;
    if (enteredNewly) {
      this.state = AffectiveState.Reasoning;
      this.stateEnteredSec = this.nowSec;
    }
    if (!this.reasoningMotionFiredThisTurn && this.canFireMotion()) {
      this.reasoningMotionFiredThisTurn = true;
      this.lastMotionSec = this.nowSec;
      this.pendingDirective = new AffectiveDirective(AffectiveState.Reasoning, StageAction.Think, 'think_chin', null);
    } else if (enteredNewly) {
      this.pendingDirective = new AffectiveDirective(AffectiveState.Reasoning, StageAction.Think, null, null);
    }
  }

  /** 2. 执行工具：ToolWorking → 专注微倾 + 瞳孔微追视活跃区；ask_user / request_approval 直接当待拍板（affective.rs:326-348）。 */
  onToolWorking(toolName: string): void {
    this.turnActive = true;
    const lower = asciiLowercase(ktTrim(toolName));
    if (lower === 'ask_user' || lower.includes('ask_user') || lower.includes('request_approval')) {
      this.onNeedsApproval('有待拍板的确认问题，请查看对话区');
      return;
    }
    if (this.zenMode) {
      return;
    }
    const enteredNewly = this.state !== AffectiveState.ToolWorking;
    if (enteredNewly) {
      this.state = AffectiveState.ToolWorking;
      this.stateEnteredSec = this.nowSec;
      this.pendingDirective = new AffectiveDirective(AffectiveState.ToolWorking, StageAction.Focus, null, null);
    }
  }

  /**
   * 3 & 5. 流式正文增量（affective.rs:350-405）：
   * - 只扫最新增量短句（滑窗 ≤ 48 字），命中温情 / 表扬信号且冷却已过时触发一次 Affection（每轮最多一次 + 18 秒冷却）；
   * - 其余常规吐字进入 Speaking（自然微点头）。
   */
  onSpeakingDelta(delta: string): void {
    if (delta.length === 0) {
      return;
    }
    this.turnActive = true;
    this.pushRecentDelta(delta);
    if (this.zenMode) {
      return;
    }

    if (!this.affectionFiredThisTurn && this.canFireAffection() &&
      AffectiveDirector.containsAffectionSignal(this.recentDeltaBuf)) {
      this.affectionFiredThisTurn = true;
      this.lastAffectionSec = this.nowSec;
      this.lastMotionSec = this.nowSec;
      this.state = AffectiveState.Affection;
      this.stateEnteredSec = this.nowSec;
      const mid = AFFECTION_MOTIONS[floorMod(this.affectionCycle, AFFECTION_MOTIONS.length)];
      this.affectionCycle += 1;
      this.pendingDirective = new AffectiveDirective(AffectiveState.Affection, StageAction.Happy, mid, null);
      return;
    }

    // 正处于短时 Affection 展示期（< 3.2 秒）：不立刻把红晕 / 笑眼抹掉
    if (this.state === AffectiveState.Affection && (this.nowSec - this.stateEnteredSec) < 3.2) {
      return;
    }

    if (this.state !== AffectiveState.Speaking) {
      this.state = AffectiveState.Speaking;
      this.stateEnteredSec = this.nowSec;
      this.pendingDirective = new AffectiveDirective(AffectiveState.Speaking, StageAction.Idle, null, null);
    }
  }

  /** 本机朗读状态同步：播报期间进入 Speaking 自然点头；不发指令（affective.rs:407-418）。 */
  onTtsSpeaking(active: boolean): void {
    const prev = this.ttsSpeaking;
    this.ttsSpeaking = active;
    if (this.zenMode) {
      return;
    }
    if (active && !prev && this.state !== AffectiveState.Affection && this.state !== AffectiveState.NeedsApproval) {
      this.state = AffectiveState.Speaking;
      this.stateEnteredSec = this.nowSec;
    }
  }

  /**
   * 4. 回合结束（affective.rs:420-469）：正常完成 → Success（wave_hello / happy_cheer 轮换 + 笑眼）；
   * 异常中止或正在等拍板 → 不误播庆祝动作。
   */
  onTurnSuccess(hadErrorOrAbort: boolean): void {
    this.turnActive = false;
    this.recentDeltaBuf = '';
    if (this.zenMode) {
      this.state = AffectiveState.Idle;
      return;
    }
    if (hadErrorOrAbort) {
      if (this.state !== AffectiveState.NeedsApproval) {
        this.state = AffectiveState.Idle;
        this.stateEnteredSec = this.nowSec;
        this.pendingDirective = new AffectiveDirective(AffectiveState.Idle, StageAction.Idle, null, null);
      }
      return;
    }
    if (this.state === AffectiveState.NeedsApproval) {
      return;
    }
    // 刚在本轮尾声展示过 Affection（< 3.5 秒）：保持温柔收尾，不抢镜打断
    if (this.state === AffectiveState.Affection && (this.nowSec - this.stateEnteredSec) < 3.5) {
      return;
    }

    this.state = AffectiveState.Success;
    this.stateEnteredSec = this.nowSec;
    let motionId: string | null = null;
    if (this.canFireMotion()) {
      this.lastMotionSec = this.nowSec;
      motionId = SUCCESS_MOTIONS[floorMod(this.successCycle, SUCCESS_MOTIONS.length)];
      this.successCycle += 1;
    }
    this.pendingDirective = new AffectiveDirective(AffectiveState.Success, StageAction.Happy, motionId, null);
  }

  /** 6. 出现 ask_user / 待批准 → NeedsApproval（轻微警觉提醒，6 秒内重复的不再提醒）（affective.rs:471-504）。 */
  onNeedsApproval(reason: string): void {
    if (this.zenMode) {
      return;
    }
    if ((this.nowSec - this.lastApprovalSec) < this.approvalCooldownSec && this.state === AffectiveState.NeedsApproval) {
      return;
    }
    this.lastApprovalSec = this.nowSec;
    this.state = AffectiveState.NeedsApproval;
    this.stateEnteredSec = this.nowSec;
    const trimmed = ktTrim(reason);
    const whisper = trimmed.length === 0 ? '有待拍板的事项，等待你的确认。' : takeCodePoints(trimmed, 48);
    let motionId: string | null = null;
    if (this.canFireMotion()) {
      this.lastMotionSec = this.nowSec;
      motionId = 'point_explain';
    }
    this.pendingDirective = new AffectiveDirective(AffectiveState.NeedsApproval, StageAction.Alert, motionId, whisper);
  }

  /** 拍板 / 审阅完成后解除 NeedsApproval（affective.rs:506-520）。 */
  onApprovalResolved(): void {
    if (this.state === AffectiveState.NeedsApproval) {
      this.state = AffectiveState.Idle;
      this.stateEnteredSec = this.nowSec;
      if (!this.zenMode) {
        this.pendingDirective = new AffectiveDirective(AffectiveState.Idle, StageAction.Idle, null, null);
      }
    }
  }

  /** affective.rs:522-524。 */
  private canFireMotion(): boolean {
    return (this.nowSec - this.lastMotionSec) >= this.motionCooldownSec;
  }

  /** affective.rs:526-528。 */
  private canFireAffection(): boolean {
    return (this.nowSec - this.lastAffectionSec) >= this.affectionCooldownSec;
  }

  /** 维护最新增量短句滑窗：上一句已以句末标点或换行收尾就从新句开始，只留最后 48 个字（affective.rs:530-549）。 */
  private pushRecentDelta(delta: string): void {
    const n = this.recentDeltaBuf.length;
    if (n > 0 && SENTENCE_ENDS.indexOf(this.recentDeltaBuf.charAt(n - 1)) >= 0) {
      this.recentDeltaBuf = '';
    }
    this.recentDeltaBuf += delta;
    const charCount = codePointCount(this.recentDeltaBuf);
    if (charCount > RECENT_DELTA_WINDOW_CHARS) {
      const skip = charCount - RECENT_DELTA_WINDOW_CHARS;
      this.recentDeltaBuf = this.recentDeltaBuf.substring(offsetByCodePoints(this.recentDeltaBuf, 0, skip));
    }
  }

  /** 温情 / 表扬 / 鼓励信号检测，只作用于最新增量短句（affective.rs:552-587）。Kotlin 是 internal。 */
  static containsAffectionSignal(snippet: string): boolean {
    const trimmed = ktTrim(snippet);
    if (trimmed.length === 0) {
      return false;
    }
    const lower = asciiLowercase(trimmed);
    for (const k of AFFECTION_KEYS) {
      if (lower.includes(k)) {
        return true;
      }
    }
    return false;
  }
}

// ———————————————————————— 共用的小工具（同目录其他文件也用） ————————————————————————

/** Kotlin Float.coerceIn：NaN 原样穿过。 */
export function clampNum(x: number, lo: number, hi: number): number {
  if (x < lo) {
    return lo;
  }
  if (x > hi) {
    return hi;
  }
  return x;
}

/** 码点占几个 UTF-16 单元（同 Java Character.charCount）。 */
export function charCountOf(cp: number): number {
  return cp > 0xFFFF ? 2 : 1;
}

/** 按码点数（同 Java String.codePointCount：孤立代理项算一个）。 */
export function codePointCount(s: string): number {
  let n = 0;
  let i = 0;
  while (i < s.length) {
    const cp = s.codePointAt(i) as number;
    i += charCountOf(cp);
    n++;
  }
  return n;
}

/** 从 UTF-16 下标 from 往后数 n 个码点，返回 UTF-16 下标（同 Java String.offsetByCodePoints，n ≥ 0）。 */
export function offsetByCodePoints(s: string, from: number, n: number): number {
  let i = from;
  let k = 0;
  while (k < n && i < s.length) {
    const cp = s.codePointAt(i) as number;
    i += charCountOf(cp);
    k++;
  }
  return i;
}

/** Rust chars().take(n).collect()：按码点截前 n 个。 */
export function takeCodePoints(s: string, n: number): string {
  if (codePointCount(s) <= n) {
    return s;
  }
  return s.substring(0, offsetByCodePoints(s, 0, n));
}

/** Rust to_ascii_lowercase：只转 A–Z。 */
export function asciiLowercase(s: string): string {
  let out = '';
  let changed = false;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c >= 65 && c <= 90) {
      out += String.fromCharCode(c + 32);
      changed = true;
    } else {
      out += s.charAt(i);
    }
  }
  return changed ? out : s;
}

/**
 * Kotlin Char.isWhitespace / Java Character.isWhitespace(cp) || isSpaceChar(cp)：
 * \t \n \u000B \f \r、U+001C–U+001F，以及 Unicode Zs / Zl / Zp（含不换行空格）。不含 U+0085、U+FEFF。
 */
export function ktIsWhitespace(cp: number): boolean {
  if (cp >= 0x09 && cp <= 0x0D) {
    return true;
  }
  if (cp >= 0x1C && cp <= 0x20) {
    return true;
  }
  if (cp === 0xA0 || cp === 0x1680 || cp === 0x2028 || cp === 0x2029 || cp === 0x202F || cp === 0x205F || cp === 0x3000) {
    return true;
  }
  return cp >= 0x2000 && cp <= 0x200A;
}

/** Kotlin String.trim()（按 UTF-16 单元判 Char.isWhitespace）。 */
export function ktTrim(s: string): string {
  let a = 0;
  let b = s.length;
  while (a < b && ktIsWhitespace(s.charCodeAt(a))) {
    a++;
  }
  while (b > a && ktIsWhitespace(s.charCodeAt(b - 1))) {
    b--;
  }
  return s.substring(a, b);
}

/** Kotlin CharSequence.isBlank()。 */
export function ktIsBlank(s: string): boolean {
  for (let i = 0; i < s.length; i++) {
    if (!ktIsWhitespace(s.charCodeAt(i))) {
      return false;
    }
  }
  return true;
}
