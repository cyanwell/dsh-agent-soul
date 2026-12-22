/*
 * 灵境轻语（D08）里不涉及界面的部分：照安卓 ui/stage/StageWhisper.kt 的 StageWhisper、stageWhisperHoldMs、StageWhisperState 翻译。
 * 气泡视图（StageWhisperBubble，0.24 秒淡入上浮、到点前 0.35 秒淡出）归渲染层。
 *
 * 和 Kotlin 不一样的地方：
 * - StageWhisperState.current 在安卓是 Compose 的 mutableStateOf；这里是普通字段，变化时调 onChange 回调
 *   （渲染层把它接到自己的 @State 上即可）。rememberStageWhisperState 是 Composable，不翻。
 * - Long 一律 number（毫秒）。
 */
import { codePointCount, ktTrim } from './AffectiveDirector';

/** 一条轻语。seq 单调递增：同一句话再说一次也要重新淡入、重新计时。 */
export class StageWhisper {
  readonly seq: number;
  readonly text: string;
  readonly holdMs: number;

  constructor(seq: number, text: string, holdMs: number) {
    this.seq = seq;
    this.text = text;
    this.holdMs = holdMs;
  }
}

/** 轻语停留时长：按字数 2.5–4 秒（1.6 秒打底，每个字 0.08 秒；按码点数）。 */
export function stageWhisperHoldMs(text: string): number {
  const n = codePointCount(text);
  return Math.min(Math.max(1600 + 80 * n, 2500), 4000);
}

/** 气泡的状态：舞台（SoulStage 的 onWhisper）往里塞，气泡视图显示。只在 UI 线程用。 */
export class StageWhisperState {
  private cur: StageWhisper | null = null;
  private seq: number = 0;

  /** current 变了（新的一句、或收起成 null）时调。 */
  onChange: ((w: StageWhisper | null) => void) | null = null;

  /** 现在显示的那句；null 表示不显示。 */
  get current(): StageWhisper | null {
    return this.cur;
  }

  /** 换成这一句（新的一句顶掉旧的，和电脑端 speak() 一样）；空白不显示。holdMs 省略时按字数算。 */
  show(text: string, holdMs?: number): void {
    const t = ktTrim(text);
    if (t.length === 0) {
      return;
    }
    this.seq += 1;
    const hold = holdMs === undefined ? stageWhisperHoldMs(text) : holdMs;
    this.cur = new StageWhisper(this.seq, t, hold);
    this.notify();
  }

  /** 这一句播完了：还是它就收起（中途换了新的一句就不动）。 */
  dismiss(seq: number): void {
    if (this.cur !== null && this.cur.seq === seq) {
      this.cur = null;
      this.notify();
    }
  }

  private notify(): void {
    const cb = this.onChange;
    if (cb !== null) {
      cb(this.cur);
    }
  }
}
