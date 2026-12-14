/*
 * 口型和「导演指令 / 情绪态 → 演员每帧输入」的纯逻辑：照安卓 ui/stage/StageRig.kt 一比一翻译。
 *
 * 和 Kotlin 不一样的地方：
 * - 安卓 microrig/MicroRigMotion.kt 的 MicroRigInput（StageRigDriver.frame 的返回值）鸿蒙还没有（MicroRig 是第二期），
 *   先在本文件定义一份同名同字段的类；第二期接演员时可挪走。
 * - var x private set 改成只读 getter（mouth、action、modulation）。
 * - fingerX / fingerY 的 Float? 改成 number | null。
 */
import { StageCue } from './StageMood';
import { StageMotions } from './StageMesh';
import { AffectiveModulation, AffectiveState, StageAction, clampNum, ktTrim } from './AffectiveDirector';

/** 电脑端 drive_streaming_lip_sync 在能量未知（≤ 0.01）时用的值（live2d.rs:890-898）。 */
const SPEECH_ENERGY_FALLBACK: number = 0.62;

/**
 * 口型开合 0..1（电脑端 live2d.rs 的 mouth_val，交给演员当 lip_energy）。两路来源：
 * 1. 流式说话 / 朗读（step 的 streaming = true）：live2d.rs:886-923 的多频音节包络（主音节 8.2、次共振峰 13.7、语流起伏 2.55 弧度/秒），
 *    能量用电脑端「能量未知」时的兜底值 0.62；
 * 2. 说台词：talk(seconds) 把嘴动的截止推到最多 2.6 秒后，期间按 live2d.rs:1624-1630 的包络开合；轻语（不张嘴的）不调 talk。
 * 静谧 / 动效 Off：舞台不推进、口型为 0（调 reset）。
 */
export class StageLipSync {
  private mouthV: number = 0;
  private energy: number = 0;
  private phase: number = 0;
  private clock: number = 0;
  private talkUntil: number = 0;

  /** 当前开合 0..1。 */
  get mouth(): number {
    return this.mouthV;
  }

  /** 说一句台词：嘴跟着动 seconds 秒，至少 1.2、最多 2.6（live2d.rs:1054-1055）。 */
  talk(seconds: number): void {
    if (!Number.isFinite(seconds)) {
      return;
    }
    this.talkUntil = Math.max(this.talkUntil, this.clock + Math.min(Math.max(seconds, 1.2), 2.6));
  }

  /** 推进 dt 秒，返回本帧开合。streaming 为 true 表示正在流式说话或朗读。 */
  step(dt: number, streaming: boolean): number {
    const d = (Number.isFinite(dt) && dt > 0) ? clampNum(dt, 0.001, 0.05) : 1 / 60;
    this.clock += d;
    if (streaming) {
      // live2d.rs:889-912
      this.energy += (SPEECH_ENERGY_FALLBACK - this.energy) * (1 - Math.exp(-d * 12));
      this.phase += d;
      const syllable = Math.sin(this.phase * 8.2) * 0.5 + 0.5;
      const overtone = Math.sin(this.phase * 13.7 + 0.9) * 0.5 + 0.5;
      const cadence = 0.35 + 0.65 * Math.pow(Math.sin(this.phase * 2.55 + 0.4) * 0.5 + 0.5, 0.65);
      const target = clampNum(this.energy * cadence * (0.28 + 0.52 * syllable + 0.20 * overtone), 0.06, 0.96);
      this.mouthV += (target - this.mouthV) * (1 - Math.exp(-d * 16.5));
    } else {
      const decay = 1 - Math.exp(-d * 13.5);
      this.energy += (0 - this.energy) * decay;
      if (this.clock < this.talkUntil) {
        // live2d.rs:1624-1630：说台词时的开合
        const p = this.clock;
        const env = (0.35 + 0.65 * (Math.sin(p * 3.1) * 0.5 + 0.5)) *
          (0.34 + 0.46 * (Math.sin(p * 9.8) * 0.5 + 0.5) + 0.20 * (Math.cos(p * 15.2) * 0.5 + 0.5));
        this.mouthV += (clampNum(env, 0.08, 0.88) - this.mouthV) * (1 - Math.exp(-d * 14.5));
      } else {
        this.mouthV += (0 - this.mouthV) * decay;
        if (this.mouthV < 0.005) {
          this.mouthV = 0;
        }
      }
    }
    // 闭上嘴、也不在说的时候把相位和秒表归零，免得长时间运行后浮点精度不够（电脑端不归零）
    if (!streaming && this.mouthV === 0 && this.clock >= this.talkUntil) {
      this.phase = 0;
      this.clock = 0;
      this.talkUntil = 0;
    }
    return this.mouthV;
  }

  reset(): void {
    this.mouthV = 0;
    this.energy = 0;
    this.phase = 0;
    this.clock = 0;
    this.talkUntil = 0;
  }
}

/** 演员每帧输入（安卓 microrig MicroRigInput，同名同字段同默认值；构造参数按字段顺序）。 */
export class MicroRigInput {
  readonly gazeX: number;
  readonly gazeY: number;
  readonly speechEnergy: number;
  readonly speaking: boolean;
  readonly modulation: AffectiveModulation;
  readonly action: StageAction;
  readonly affectiveState: AffectiveState;
  readonly motionScale: number;

  constructor(
    gazeX: number = 0,
    gazeY: number = 0,
    speechEnergy: number = 0,
    speaking: boolean = false,
    modulation: AffectiveModulation = AffectiveModulation.ZERO,
    action: StageAction = StageAction.Idle,
    affectiveState: AffectiveState = AffectiveState.Idle,
    motionScale: number = 1
  ) {
    this.gazeX = gazeX;
    this.gazeY = gazeY;
    this.speechEnergy = speechEnergy;
    this.speaking = speaking;
    this.modulation = modulation;
    this.action = action;
    this.affectiveState = affectiveState;
    this.motionScale = motionScale;
  }
}

/**
 * 情绪导演 → 鲸歌演员的每帧输入（电脑端 main.rs:8227-8248 sync_companion_input）。只在 UI 线程用。
 */
export class StageRigDriver {
  private actionV: StageAction = StageAction.Idle;
  private modulationV: AffectiveModulation = AffectiveModulation.ZERO;

  readonly lip: StageLipSync = new StageLipSync();

  /** 立绘姿态：取最近一条指令的。 */
  get action(): StageAction {
    return this.actionV;
  }

  /** 平滑后的情绪调制。 */
  get modulation(): AffectiveModulation {
    return this.modulationV;
  }

  /**
   * 收到一条导演指令：记下姿态，返回要交给 actor.triggerMotion 的动作 id（没有就 null）。
   * - 回正指令（free_idle 等）不交给演员；
   * - 待拍板（Alert）没带动作时交 "alert"。
   */
  onCue(cue: StageCue): string | null {
    this.actionV = cue.action;
    const m = cue.motion === null ? '' : ktTrim(cue.motion);
    if (m.length > 0) {
      return StageMotions.isReset(m) ? null : m;
    }
    if (cue.action === StageAction.Alert) {
      return 'alert';
    }
    return null;
  }

  /** 情绪态变了：回到待机时姿态也回待机（有意和电脑端不同）。 */
  onState(state: AffectiveState): void {
    if (state === AffectiveState.Idle) {
      this.actionV = StageAction.Idle;
    }
  }

  /**
   * 推进一帧，给出演员输入。
   * - target：StageMood.modulation() 这一帧的目标值；state：StageMood.state.value；ttsSpeaking：正在朗读；
   * - fingerX / fingerY：长按跟手时手指对应的视线（-1..1，+y 向上），null 表示没在跟手；
   * - scale：动效系数。0 时口型清零。
   */
  frame(
    dt: number,
    target: AffectiveModulation,
    state: AffectiveState,
    ttsSpeaking: boolean,
    fingerX: number | null,
    fingerY: number | null,
    scale: number
  ): MicroRigInput {
    this.modulationV = this.modulationV.approach(target, dt);
    const streaming = state === AffectiveState.Speaking || ttsSpeaking;
    let mouth = 0;
    if (scale > 0) {
      mouth = this.lip.step(dt, streaming);
    } else {
      this.lip.reset();
    }
    const following = fingerX !== null && fingerY !== null;
    const m = this.modulationV;
    return new MicroRigInput(
      following ? (fingerX as number) : 0,
      following ? (fingerY as number) : 0,
      mouth,
      // 电脑端 from_live2d：speaking = streaming_speaking || mouth_val > 0.015
      (streaming && scale > 0) || mouth > 0.015,
      following ? new AffectiveModulation(0, 0, m.nod, m.blush, m.smile) : m,
      this.actionV,
      state,
      scale
    );
  }
}
