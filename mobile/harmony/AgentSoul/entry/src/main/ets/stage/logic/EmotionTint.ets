// 内核情绪当灵境的「底色」（K-21，FFI 21 §1.21 B），照安卓 ui/stage/EmotionTint.kt：
// D16 导演照旧管 6 态、动作、轻语、冷却；情绪只把连续调制往上叠一点，静谧时归零。系数是界面层的事，设备上看观感再调。
import { AffectiveModulation } from './AffectiveDirector';

export interface EmotionTint {
  /** -1..1 */
  valence: number;
  /** 0..1 */
  arousal: number;
  dominant: string;
}

export const SMILE_K: number = 0.15;
export const BLUSH_K: number = 0.10;

function clamp(x: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, x));
}

/** 把底色叠到导演给的调制上；没有底色原样返回。 */
export function applyEmotionBase(m: AffectiveModulation, t: EmotionTint | null): AffectiveModulation {
  if (t === null) {
    return m;
  }
  const v = clamp(t.valence, 0, 1);
  const a = clamp(t.arousal, 0, 1);
  return new AffectiveModulation(m.gazeX, m.gazeY, m.nod, clamp(m.blush + BLUSH_K * v * (1 - a), 0, 1), clamp(m.smile + SMILE_K * v, 0, 1));
}

/** 待机呼吸 / 摆动幅度的倍数；没有底色是 1。 */
export function idleAmplitude(t: EmotionTint | null): number {
  return t === null ? 1 : 0.85 + 0.3 * clamp(t.arousal, 0, 1);
}

/** 待机时眼睛要不要略眯。 */
export function sleepyEyes(t: EmotionTint | null): boolean {
  return t !== null && t.dominant === 'sleepy';
}