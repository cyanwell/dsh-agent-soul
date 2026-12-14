/*
 * 灵境舞台的网格形变和小动作（纯逻辑，不碰界面）：照安卓 ui/stage/StageMesh.kt 一比一翻译。
 *
 * 出处：电脑端 native/agent-soul-desktop/src/stage/micro_motion.rs（v2.6.1 @8dd2015）的 MicroMotionActor::step：
 * - 主网格形变（呼吸、视差、头部侧倾、底边钉死、边缘衰减）：2548-2632 行；常数是 50-52、66-77 行的默认值；
 * - 情绪点头：2415-2417、2559-2563 行；小动作的头部晃动：2569-2574 行；整身上弹：2556-2557、2624 行；
 * - 红晕：2506-2538 行（情绪调制、摸头计时、动作计时三路取最大，再平滑）；动作附带的红晕：2960-3041 行 trigger_motion。
 *
 * 和 Kotlin 不一样的地方（只是语言写法）：
 * - Compose 的 Offset 换成本文件的 StageOffset（x、y）；
 * - StageMeshOverlay 的 operator plus / times 改成方法 plus() / times()；data class 的 == 改成 equals()；
 * - object StageMesh / StageMotions 改成只有静态成员的 class；
 * - StageMotionKind 的 durationSec 改成查表函数 stageMotionDurationSec；entries 改成 STAGE_MOTION_KINDS；
 * - StageMotionPlayer 的两个 play 重载拆成 play(motionId, ...)（按动作 id）和 playKind(kind, ...)（按小动作）；
 * - Float 一律 number（双精度）。网格上的值和 Kotlin（f32）在 1e-4 像素量级以内一致。
 */
import { AffectiveModulation, clampNum, ktTrim } from './AffectiveDirector';

/** 二维点（替代 Compose Offset）。 */
export class StageOffset {
  readonly x: number;
  readonly y: number;

  constructor(x: number, y: number) {
    this.x = x;
    this.y = y;
  }
}

/**
 * 叠加位移，单位是立绘像素（和立绘宽高同一套），在 StageMesh.displace 里按部位加权：
 * - headDx、headDy：头部平移，乘头部权重（v < 0.10 全量，到 0.36 平滑降到 0）；
 * - tilt：头部侧倾，v = 0 处为全量，往下线性减到脖子（v = 0.34）为 0；
 * - bodyDx、bodyDy：整身平移；底边照样钉死，所以是「身子动、脚不动」。
 * 构造参数按 Kotlin 字段顺序（headDx, headDy, tilt, bodyDx, bodyDy），都默认 0。
 */
export class StageMeshOverlay {
  readonly headDx: number;
  readonly headDy: number;
  readonly tilt: number;
  readonly bodyDx: number;
  readonly bodyDy: number;

  constructor(headDx: number = 0, headDy: number = 0, tilt: number = 0, bodyDx: number = 0, bodyDy: number = 0) {
    this.headDx = headDx;
    this.headDy = headDy;
    this.tilt = tilt;
    this.bodyDx = bodyDx;
    this.bodyDy = bodyDy;
  }

  static readonly ZERO: StageMeshOverlay = new StageMeshOverlay();

  /** Kotlin operator plus。 */
  plus(o: StageMeshOverlay): StageMeshOverlay {
    return new StageMeshOverlay(this.headDx + o.headDx, this.headDy + o.headDy, this.tilt + o.tilt,
      this.bodyDx + o.bodyDx, this.bodyDy + o.bodyDy);
  }

  /** Kotlin operator times。 */
  times(k: number): StageMeshOverlay {
    return new StageMeshOverlay(this.headDx * k, this.headDy * k, this.tilt * k, this.bodyDx * k, this.bodyDy * k);
  }

  equals(o: StageMeshOverlay): boolean {
    return this.headDx === o.headDx && this.headDy === o.headDy && this.tilt === o.tilt &&
      this.bodyDx === o.bodyDx && this.bodyDy === o.bodyDy;
  }
}

/** 立绘在画布里的摆放：等比缩放、水平居中、脚底贴底（电脑端 stage/mod.rs 的 compute_grounded_contain_rect，bottom_reserve = 0）。 */
export class StagePortraitFit {
  readonly left: number;
  readonly top: number;
  readonly scale: number;
  readonly width: number;
  readonly height: number;

  constructor(left: number, top: number, scale: number, width: number, height: number) {
    this.left = left;
    this.top = top;
    this.scale = scale;
    this.width = width;
    this.height = height;
  }
}

/** 单图立绘的网格形变（micro_motion.rs:2548-2632）。Kotlin object。 */
export class StageMesh {
  /** 网格 12 列 × 16 行（micro_motion.rs:50-52）。顶点数 (12+1)×(16+1)。 */
  static readonly GRID_COLS: number = 12;
  static readonly GRID_ROWS: number = 16;

  // 下面几个照 micro_motion.rs:66-77 的默认值
  static readonly BREATH_AMP_Y: number = 0.0052;
  static readonly BREATH_AMP_X: number = 0.0065;
  static readonly BREATH_PERIOD_SEC: number = 3.8;
  static readonly PARALLAX_PX_X: number = 13.5;
  static readonly PARALLAX_PX_Y: number = 8.5;

  /** 底部羽化：最下面 8.5% 渐隐（电脑端 feather_uv 0.085）。 */
  static readonly FEATHER_UV: number = 0.085;

  /** 把 imgW×imgH 的立绘放进 viewW×viewH 的画布：等比缩放、水平居中、脚底贴底。 */
  static fit(viewW: number, viewH: number, imgW: number, imgH: number): StagePortraitFit {
    const f = Math.min(viewW / imgW, viewH / imgH);
    const dw = imgW * f;
    const dh = imgH * f;
    return new StagePortraitFit((viewW - dw) / 2, viewH - dh, f, dw, dh);
  }

  /**
   * 立绘上一点的位移（立绘像素，还没乘缩放）。u、v 是立绘归一化坐标，可以是任意点，不限网格顶点。
   * - cw、ch：立绘宽高（像素）；
   * - breathPhase：呼吸相位（弧度，0..2π）；
   * - gazeX、gazeY：平滑后的视线，+x 向右、+y 向上，大致在 [-1, 1]；
   * - scale：动效系数，Full 1、Reduced 0.35、Off 0；
   * - overlay：叠加位移（调用方已乘动效系数）。
   * 画网格时顶点 = (fit.left + (u·cw + d.x)·fit.scale, fit.top + (v·ch + d.y)·fit.scale)。
   */
  static displace(
    u: number,
    v: number,
    cw: number,
    ch: number,
    breathPhase: number,
    gazeX: number,
    gazeY: number,
    scale: number,
    overlay: StageMeshOverlay = StageMeshOverlay.ZERO
  ): StageOffset {
    // 非对称胸廓呼吸波形（吸气快、呼气慢），乘动效系数
    const raw = Math.sin(breathPhase - 0.24 * Math.sin(breathPhase));
    const breath = raw * scale;
    const pxX = StageMesh.PARALLAX_PX_X * scale;
    const pxY = StageMesh.PARALLAX_PX_Y * scale;
    // 底边 v ∈ [0.86, 1] 平滑钉死，立绘落地不漂
    const pinBottom = 1 - StageMesh.smoothstep(0.86, 1, v);
    // 胸肩呼吸纵向包络（峰值在 v = 0.34）
    const dvChest = (v - 0.34) / 0.19;
    const chestVEnv = Math.exp(-dvChest * dvChest);
    // 头部权重：v < 0.10 全量，到 0.36 平滑降到 0
    const headEnv = 1 - StageMesh.smoothstep(0.10, 0.36, v);
    // 胸廓横向包络（中心 u = 0.49，略带侧身）
    const duChest = (u - 0.49) / 0.28;
    const chestW = chestVEnv * Math.exp(-duChest * duChest);
    // 四周边缘衰减，视差不拉扯画布外框
    const borderSoft = 0.45 + 0.55 * Math.sqrt(clampNum(4 * u * (1 - u), 0, 1));
    const dxBreath = (u - 0.49) * cw * StageMesh.BREATH_AMP_X * chestW * breath;
    const dyBreath = -ch * StageMesh.BREATH_AMP_Y * (0.78 * chestW + 0.32 * headEnv) * breath;
    // 2.5D 伪深度视差
    const depthFocus = (0.35 + 0.65 * (1 - Math.min(Math.hypot(u - 0.5, (v - 0.28) * 0.8), 1))) * borderSoft;
    const dxPar = gazeX * 0.65 * pxX * depthFocus;
    const dyPar = -gazeY * 0.65 * pxY * depthFocus;
    // 头部随视线侧倾：离脖子越高偏得越多
    const neck = Math.max(0.34 - v, 0);
    const headTilt = neck * gazeX * (cw * 0.008) * borderSoft * scale;
    // 叠加位移放在最后加
    const ox = overlay.headDx * headEnv + overlay.tilt * (neck / 0.34) * borderSoft + overlay.bodyDx;
    const oy = overlay.headDy * headEnv + overlay.bodyDy;
    return new StageOffset((dxBreath + dxPar + headTilt + ox) * pinBottom, (dyBreath + dyPar + oy) * pinBottom);
  }

  static smoothstep(e0: number, e1: number, x: number): number {
    const t = clampNum((x - e0) / (e1 - e0), 0, 1);
    return t * t * (3 - 2 * t);
  }
}

/**
 * 单图能近似的小动作：电脑端的 3D / 分层动作在网格层面的替身。时长（stageMotionDurationSec）都 ≤ 1.5 秒，结束时位移回到 0。
 * 幅度参照电脑端：头部晃动 cw × 0.008（micro_motion.rs:2571）、点头 ch × 0.0038（2560）；上弹比电脑端略大。
 */
export enum StageMotionKind {
  /** think_chin：头微侧、视线上抬。1.5 秒。 */
  Think = 'Think',
  /** wave_hello / happy_cheer：轻快上弹两下。0.7 秒。 */
  Hop = 'Hop',
  /** heart_hands / shy_fidget / wink_playful：左右轻晃（红晕另记）。1.4 秒。 */
  Sway = 'Sway',
  /** point_explain：头往前点一下。0.6 秒。 */
  Point = 'Point',
  /** 警觉（指令的 action 是 Alert）：快速小幅抖一下。0.5 秒。 */
  Shake = 'Shake',
  /** butterfly_twirl（点发饰）：发饰轻颤，头部快速小晃。1.0 秒。 */
  Twirl = 'Twirl',
  /** 点身体（电脑端旧热点 Body，live2d.rs:1158-1173）：身子轻晃、小弹一下。1.2 秒。 */
  BodySway = 'BodySway'
}

/** 同 Kotlin StageMotionKind.entries（声明顺序）。 */
export const STAGE_MOTION_KINDS: StageMotionKind[] = [
  StageMotionKind.Think, StageMotionKind.Hop, StageMotionKind.Sway, StageMotionKind.Point,
  StageMotionKind.Shake, StageMotionKind.Twirl, StageMotionKind.BodySway
];

/** Kotlin StageMotionKind.durationSec。 */
export function stageMotionDurationSec(kind: StageMotionKind): number {
  switch (kind) {
    case StageMotionKind.Think:
      return 1.5;
    case StageMotionKind.Hop:
      return 0.7;
    case StageMotionKind.Sway:
      return 1.4;
    case StageMotionKind.Point:
      return 0.6;
    case StageMotionKind.Shake:
      return 0.5;
    case StageMotionKind.Twirl:
      return 1.0;
    case StageMotionKind.BodySway:
      return 1.2;
    default:
      return 0;
  }
}

/** 小动作某一时刻的样子：叠加位移（立绘像素，没乘动效系数）和额外的视线偏置（+y 向上）。 */
export class StageMotionSample {
  readonly overlay: StageMeshOverlay;
  readonly gazeX: number;
  readonly gazeY: number;

  constructor(overlay: StageMeshOverlay, gazeX: number = 0, gazeY: number = 0) {
    this.overlay = overlay;
    this.gazeX = gazeX;
    this.gazeY = gazeY;
  }

  static readonly NONE: StageMotionSample = new StageMotionSample(StageMeshOverlay.ZERO);
}

const PI_F: number = Math.PI;
const TAU_F: number = 2 * Math.PI;
const HOP_SEC: number = 0.35;

function normMotion(motionId: string | null | undefined): string {
  if (motionId === null || motionId === undefined) {
    return '';
  }
  // Kotlin trim().lowercase()
  return ktTrim(motionId).toLowerCase();
}

/** 动作 id → 小动作；动作附带的红晕。动作 id 照电脑端（affective.rs、micro_motion.rs:2960-3041）。Kotlin object。 */
export class StageMotions {
  /** 动作 id → 小动作；回正指令和不认识的 id 返回 null（契约：舞台不认识的就不演）。 */
  static kindOf(motionId: string | null | undefined): StageMotionKind | null {
    switch (normMotion(motionId)) {
      case 'think_chin':
      case 'think':
      case 'think_curious':
        return StageMotionKind.Think;
      case 'wave_hello':
      case 'happy_cheer':
      case 'happy':
      case 'bow_greet':
        return StageMotionKind.Hop;
      case 'heart_hands':
      case 'shy_fidget':
      case 'shy':
      case 'wink_playful':
      case 'wink':
      case 'head_pat':
      case 'cheek_poke':
        return StageMotionKind.Sway;
      case 'point_explain':
        return StageMotionKind.Point;
      case 'alert':
      case 'alert_spark':
        return StageMotionKind.Shake;
      case 'butterfly_twirl':
      case 'butterfly':
        return StageMotionKind.Twirl;
      case 'body_sway':
        return StageMotionKind.BodySway;
      default:
        return null;
    }
  }

  /** 回正：free_idle（电脑端进入静谧时下发），以及 micro_motion.rs:2953 认的 idle / reset。 */
  static isReset(motionId: string | null | undefined): boolean {
    const n = normMotion(motionId);
    return n === 'free_idle' || n === 'idle' || n === 'reset';
  }

  /** 动作附带的「摸头红晕」秒数（micro_motion.rs:2971-2974：shy_fidget → pat_blush_timer 2.8）。 */
  static patBlushSec(motionId: string | null | undefined): number {
    const n = normMotion(motionId);
    return (n === 'shy_fidget' || n === 'shy') ? 2.8 : 0;
  }

  /**
   * 动作附带的「动作红晕」秒数（micro_motion.rs:2961-2964 happy_cheer / wave_hello 1.8；3018-3022 wink_playful 1.5）。
   * heart_hands 在电脑端单图上走默认分支、不脸红；手机按「比心 → 红晕」给 1.8 秒。
   */
  static actionBlushSec(motionId: string | null | undefined): number {
    const n = normMotion(motionId);
    if (n === 'happy_cheer' || n === 'happy' || n === 'wave_hello' || n === 'heart_hands') {
      return 1.8;
    }
    if (n === 'wink_playful' || n === 'wink') {
      return 1.5;
    }
    return 0;
  }

  /** 动作开始后 t 秒的样子；dir = ±1 决定先往哪边。t 超出时长（或不是数）返回 StageMotionSample.NONE（同一个对象）。 */
  static sample(kind: StageMotionKind, t: number, cw: number, ch: number, dir: number = 1): StageMotionSample {
    if (!(t >= 0) || t >= stageMotionDurationSec(kind)) {
      return StageMotionSample.NONE;
    }
    const s: number = dir < 0 ? -1 : 1;
    switch (kind) {
      case StageMotionKind.Think: {
        const env = StageMesh.smoothstep(0, 0.3, t) * (1 - StageMesh.smoothstep(0.9, 1.5, t));
        return new StageMotionSample(new StageMeshOverlay(0, 0, -s * cw * 0.006 * env), 0, 0.35 * env);
      }
      case StageMotionKind.Hop: {
        const h = t < HOP_SEC ? Math.sin(PI_F * t / HOP_SEC) : 0.6 * Math.sin(PI_F * (t - HOP_SEC) / HOP_SEC);
        return new StageMotionSample(new StageMeshOverlay(0, 0, 0, 0, -ch * 0.0075 * h));
      }
      case StageMotionKind.Sway: {
        const env = 1 - StageMesh.smoothstep(0.35, 1.4, t);
        return new StageMotionSample(new StageMeshOverlay(s * cw * 0.008 * Math.sin(TAU_F * t / 0.7) * env));
      }
      case StageMotionKind.Point:
        return new StageMotionSample(new StageMeshOverlay(0, ch * 0.006 * Math.sin(PI_F * t / 0.6)));
      case StageMotionKind.Shake:
        return new StageMotionSample(new StageMeshOverlay(0, 0, 0, s * cw * 0.004 * Math.sin(TAU_F * t / 0.11) * (1 - t / 0.5)));
      case StageMotionKind.Twirl: {
        const env = 1 - StageMesh.smoothstep(0.2, 1.0, t);
        return new StageMotionSample(new StageMeshOverlay(s * cw * 0.005 * Math.sin(TAU_F * t / 0.4) * env));
      }
      case StageMotionKind.BodySway: {
        const sway = s * cw * 0.006 * Math.sin(TAU_F * t / 0.9) * (1 - StageMesh.smoothstep(0.3, 1.2, t));
        const hop = t < 0.45 ? -ch * 0.004 * Math.sin(PI_F * t / 0.45) : 0;
        return new StageMotionSample(new StageMeshOverlay(0, 0, 0, sway, hop));
      }
      default:
        return StageMotionSample.NONE;
    }
  }
}

/** 一帧的结果：叠加位移（已乘动效系数）、视线偏置（情绪调制 + 小动作，+y 向上，未夹）、红晕 [0, 1]。 */
export class StageMotionFrame {
  readonly overlay: StageMeshOverlay;
  readonly gazeX: number;
  readonly gazeY: number;
  readonly blush: number;

  constructor(overlay: StageMeshOverlay, gazeX: number, gazeY: number, blush: number) {
    this.overlay = overlay;
    this.gazeX = gazeX;
    this.gazeY = gazeY;
    this.blush = blush;
  }
}

class RunningMotion {
  readonly kind: StageMotionKind;
  readonly start: number;
  readonly dir: number;
  readonly fromCue: boolean;
  releaseAt: number = NaN;

  constructor(kind: StageMotionKind, start: number, dir: number, fromCue: boolean) {
    this.kind = kind;
    this.start = start;
    this.dir = dir;
    this.fromCue = fromCue;
  }
}

/** 红晕计时（秒）：摸头类 pat（最后 0.65 秒淡出）、动作类 action（最后 0.5 秒淡出，峰值 0.85）——micro_motion.rs:2510-2511。 */
class BlushTimers {
  pat: number = 0;
  action: number = 0;

  tick(dt: number): void {
    this.pat = Math.max(0, this.pat - dt);
    this.action = Math.max(0, this.action - dt);
  }

  level(): number {
    return Math.max(StageMesh.smoothstep(0, 0.65, this.pat), StageMesh.smoothstep(0, 0.5, this.action) * 0.85);
  }

  /** 只留淡出段：剩下的时间截到淡出段的长度，自然收掉。 */
  settle(): void {
    this.pat = Math.min(this.pat, 0.65);
    this.action = Math.min(this.action, 0.5);
  }

  clear(): void {
    this.pat = 0;
    this.action = 0;
  }
}

const MAX_RUNNING: number = 4;
const RELEASE_SEC: number = 0.25;
const NOD_RAD_PER_SEC: number = 3.5;
const TAU: number = 2 * Math.PI;

/**
 * 舞台上的小动作、情绪点头和红晕：点按和情绪指令共用一套。
 * 时钟只在 step 里走；动效关闭时舞台不逐帧调 step，什么都不演。
 */
export class StageMotionPlayer {
  private running: RunningMotion[] = [];
  private readonly tapBlush: BlushTimers = new BlushTimers();
  private readonly cueBlush: BlushTimers = new BlushTimers();
  private clock: number = 0;
  private mod: AffectiveModulation = AffectiveModulation.ZERO;
  private nodPhase: number = 0;
  private blushLevel: number = 0;

  /** 正在演的动作数。 */
  get runningCount(): number {
    return this.running.length;
  }

  /**
   * 按动作 id 演一次：回正指令收掉所有动作；不认识的 id 不演（但照样记动作附带的红晕）。
   * fromCue 区分情绪指令和点按（回到待机时只收前者）。Kotlin 的 play(motionId: String?, ...)。
   */
  play(motionId: string | null, dir: number = 1, fromCue: boolean = false): void {
    if (StageMotions.isReset(motionId)) {
      this.release();
      return;
    }
    const kind = StageMotions.kindOf(motionId);
    if (kind !== null) {
      this.playKind(kind, dir, fromCue);
    }
    const timers = fromCue ? this.cueBlush : this.tapBlush;
    timers.pat = Math.max(timers.pat, StageMotions.patBlushSec(motionId));
    timers.action = Math.max(timers.action, StageMotions.actionBlushSec(motionId));
  }

  /** 演一个小动作；同一种正在演就从头再来，不叠两份。Kotlin 的 play(kind: StageMotionKind, ...)。 */
  playKind(kind: StageMotionKind, dir: number = 1, fromCue: boolean = false): void {
    this.running = this.running.filter((r: RunningMotion) => r.kind !== kind);
    if (this.running.length >= MAX_RUNNING) {
      this.running.splice(0, 1);
    }
    this.running.push(new RunningMotion(kind, this.clock, dir < 0 ? -1 : 1, fromCue));
  }

  /** 摸头 / 戳脸的红晕（电脑端 pat_blush_timer，micro_motion.rs:3074、3093）。 */
  blush(seconds: number): void {
    if (seconds > 0) {
      this.tapBlush.pat = Math.max(this.tapBlush.pat, seconds);
    }
  }

  /** 回正（free_idle）：所有动作 0.25 秒内淡出，红晕计时清零（显示中的红晕照常平滑褪去）。 */
  release(): void {
    for (const r of this.running) {
      if (Number.isNaN(r.releaseAt)) {
        r.releaseAt = this.clock;
      }
    }
    this.tapBlush.clear();
    this.cueBlush.clear();
  }

  /** 情绪回到待机（只改 state、不发指令）：情绪指令带来的动作淡出、红晕走完淡出段；点按的反应照常演完。 */
  settle(): void {
    for (const r of this.running) {
      if (r.fromCue && Number.isNaN(r.releaseAt)) {
        r.releaseAt = this.clock;
      }
    }
    this.cueBlush.settle();
  }

  /** 全部清掉（动效关成 Off 时）。 */
  clear(): void {
    this.running = [];
    this.tapBlush.clear();
    this.cueBlush.clear();
    this.mod = AffectiveModulation.ZERO;
    this.nodPhase = 0;
    this.blushLevel = 0;
  }

  /**
   * 推进 dt 秒。target 是 StageMood.modulation() 当前给的目标值（切态时会跳，这里自己平滑）；
   * cw、ch 是立绘宽高（像素）；scale 是动效系数，叠加位移整体乘它（Reduced 0.35）。
   */
  step(dt: number, target: AffectiveModulation, cw: number, ch: number, scale: number): StageMotionFrame {
    const d = Number.isFinite(dt) ? clampNum(dt, 0, 0.1) : 0;
    // 没有动作在演时把秒表归零，免得长时间运行后浮点精度不够
    if (this.running.length === 0) {
      this.clock = 0;
    }
    this.clock += d;
    this.tapBlush.tick(d);
    this.cueBlush.tick(d);
    // 导演给的是目标值，切态时会跳：用 approach 平滑（电脑端 soulrig_stage.rs:3647-3658，7.5/秒）
    this.mod = this.mod.approach(target, d);
    // 情绪点头（micro_motion.rs:2415-2417：nod_phase 每秒 3.5 弧度）
    if (this.mod.nod > 0.01) {
      this.nodPhase = (this.nodPhase + NOD_RAD_PER_SEC * d) % TAU;
    }
    let ov = StageMeshOverlay.ZERO;
    let gx = this.mod.gazeX;
    let gy = this.mod.gazeY;
    const keep: RunningMotion[] = [];
    for (const r of this.running) {
      const fade = Number.isNaN(r.releaseAt) ? 1 : 1 - StageMesh.smoothstep(0, RELEASE_SEC, this.clock - r.releaseAt);
      const t = this.clock - r.start;
      if (t >= stageMotionDurationSec(r.kind) || fade <= 0) {
        continue;
      }
      keep.push(r);
      const s = StageMotions.sample(r.kind, t, cw, ch, r.dir);
      ov = ov.plus(s.overlay.times(fade));
      gx += s.gazeX * fade;
      gy += s.gazeY * fade;
    }
    this.running = keep;
    // 点头幅度 nod × ch × 0.0038，乘头部权重（micro_motion.rs:2559-2563、2622）
    if (this.mod.nod > 0.01) {
      ov = ov.plus(new StageMeshOverlay(0, this.mod.nod * (ch * 0.0038) * Math.sin(this.nodPhase)));
    }
    // 红晕：情绪调制、点按、情绪指令三路取最大，再按 1 − e^(−10·dt) 平滑（micro_motion.rs:2506-2538）
    const want = Math.max(clampNum(this.mod.blush, 0, 1), this.tapBlush.level(), this.cueBlush.level());
    this.blushLevel += (want - this.blushLevel) * (1 - Math.exp(-10 * d));
    return new StageMotionFrame(ov.times(scale), gx, gy, this.blushLevel);
  }
}
