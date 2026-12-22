/*
 * 灵境轻语气泡（照安卓 ui/stage/StageWhisper.kt 的 StageWhisperBubble）：舞台上方显示最近一条轻语，来源是情绪指令或点按。
 * 电脑端 draw_speech_bubble：0.24 秒缓动淡入并微微上浮（6vp），到点前 0.35 秒淡出；毛玻璃底、主题色描边、左侧一道强调条。
 * 手机按字数停留 2.5–4 秒，最多两行。
 * 动效档：Full 淡入 + 上浮；Reduced 90 毫秒线性淡入淡出、不上浮；Off 直接出现、直接消失。
 * 不接收触摸（hitTestBehavior None），点按穿过它落到立绘上。
 * 状态用逻辑层的 StageWhisperState：父组件建一个，舞台的 onWhisper 往里 show，这里接 onChange。
 */
import { Palette, paletteFor } from '../../common/Theme';
import { mixColor } from '../../view/Widgets';
import { MotionMode } from '../logic/CompanionPolicy';
import { StageWhisper, StageWhisperState } from '../logic/StageWhisper';
import { stageMotionMode } from './StageAssets';

const ENTER_MS: number = 240;
const EXIT_MS: number = 350;
const REDUCED_FADE_MS: number = 90;
const LIFT_VP: number = 6;

/** #AARRGGBB 换透明度（0..1）。 */
export function withAlpha(color: string, alpha: number): string {
  const a = Math.max(0, Math.min(255, Math.round(alpha * 255))).toString(16).toUpperCase();
  return `#${a.length < 2 ? '0' + a : a}${color.substring(color.length - 6)}`;
}

/** 安卓 motionTween：Full 用给定时长，Reduced 90ms，Off 直接到位。 */
export function motionTweenMs(mode: MotionMode, fullMs: number): number {
  if (mode === MotionMode.Full) {
    return fullMs;
  }
  if (mode === MotionMode.Reduced) {
    return REDUCED_FADE_MS;
  }
  return 0;
}

@Component
export struct StageWhisperBubble {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** 轻语状态（父组件建、舞台往里塞）。 */
  whisper: StageWhisperState = new StageWhisperState();
  /** 组件 id：灵境页默认 stage_whisper；同时在台上的别的气泡传别的。 */
  @Prop bubbleKey: string = 'stage_whisper';
  @State line: string = '';
  @State shown: boolean = false;
  @State fade: number = 0;
  @State lift: number = 0;
  private mode: MotionMode = MotionMode.Full;
  private holdTimer: number = -1;
  private exitTimer: number = -1;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.mode = stageMotionMode(getContext(this));
    this.whisper.onChange = (w: StageWhisper | null) => {
      this.onWhisperChange(w);
    };
    const cur = this.whisper.current;
    if (cur !== null) {
      this.onWhisperChange(cur);
    }
  }

  aboutToDisappear(): void {
    this.whisper.onChange = null;
    this.clearTimers();
  }

  clearTimers(): void {
    if (this.holdTimer >= 0) {
      clearTimeout(this.holdTimer);
      this.holdTimer = -1;
    }
    if (this.exitTimer >= 0) {
      clearTimeout(this.exitTimer);
      this.exitTimer = -1;
    }
  }

  /** 新的一句从头淡入（电脑端 speak() 也是把 speech_shown_at 拨回当下，重新走 0.24 秒入场）。 */
  onWhisperChange(w: StageWhisper | null): void {
    this.clearTimers();
    if (w === null) {
      this.shown = false;
      this.fade = 0;
      return;
    }
    const full = this.mode === MotionMode.Full;
    const enterMs = motionTweenMs(this.mode, ENTER_MS);
    const exitMs = motionTweenMs(this.mode, EXIT_MS);
    this.line = w.text;
    this.shown = true;
    animateTo({ duration: 0 }, () => {
      this.fade = 0;
      this.lift = full ? 1 : 0;
    });
    animateTo({ duration: enterMs, curve: full ? Curve.FastOutSlowIn : Curve.Linear }, () => {
      this.fade = 1;
      this.lift = 0;
    });
    const seq = w.seq;
    this.holdTimer = setTimeout(() => {
      this.holdTimer = -1;
      animateTo({ duration: exitMs, curve: full ? Curve.FastOutSlowIn : Curve.Linear }, () => {
        this.fade = 0;
      });
      this.exitTimer = setTimeout(() => {
        this.exitTimer = -1;
        this.whisper.dismiss(seq);
      }, exitMs);
    }, enterMs + w.holdMs);
  }

  build() {
    Column() {
      if (this.shown) {
        Text(this.line)
          .fontSize(12)
          .fontColor(this.p.textPrimary)
          .maxLines(2)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .constraintSize({ maxWidth: 320 })
          .backgroundColor(withAlpha(this.p.surface1, 0.92))
          // 左侧强调条（电脑端 left_bar）用加粗的左边框画
          .border({
            width: { left: 3, right: 1, top: 1, bottom: 1 },
            color: {
              left: this.p.accentPrimary,
              right: mixColor(this.p.hairline, this.p.accentPrimary, 0.45),
              top: mixColor(this.p.hairline, this.p.accentPrimary, 0.45),
              bottom: mixColor(this.p.hairline, this.p.accentPrimary, 0.45)
            },
            radius: 14
          })
          .padding({ left: 11, right: 12, top: 7, bottom: 7 })
          .opacity(this.fade)
          .translate({ y: this.lift * LIFT_VP })
          .id(this.bubbleKey)
      }
    }
    .hitTestBehavior(HitTestMode.None)
  }
}
