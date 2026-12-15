/*
 * 对话页伴随灵境（CompanionStage）里不碰界面的规则：形态、尺寸、轻语清洗和停留时长、头像裁切。
 * 照安卓 ui/stage/CompanionPolicy.kt 一比一翻译。
 *
 * 和 Kotlin 不一样的地方：
 * - 安卓 ui/theme 的 MotionMode（Full / Reduced / Off）鸿蒙没有，定义在本文件（成员名照抄；label 见 motionModeLabel）。
 * - object 改成只有静态成员的 class；Int / Long / Float 一律 number。
 * - cleanWhisper 的 raw 可以是 null / undefined。
 */
import { StageCue } from './StageMood';
import { charCountOf, codePointCount, ktIsBlank, ktIsWhitespace, ktTrim } from './AffectiveDirector';

/** 动效档（安卓 ui/theme/SoulTokens.kt 的 MotionMode）。 */
export enum MotionMode {
  Full = 'Full',
  Reduced = 'Reduced',
  Off = 'Off'
}

/** Kotlin MotionMode.label。 */
export function motionModeLabel(m: MotionMode): string {
  switch (m) {
    case MotionMode.Full:
      return '全动效';
    case MotionMode.Reduced:
      return '减弱动效';
    case MotionMode.Off:
      return '关闭动效';
    default:
      return '全动效';
  }
}

/** 伴随条此刻的样子（「全屏」是另开的底部弹层，不算在这里）。 */
export enum CompanionForm {
  Hidden = 'Hidden',
  Collapsed = 'Collapsed',
  Expanded = 'Expanded'
}

/** 伴随条上的一句轻语。seq 取自 StageCue.seq：两句字一样的轻语也算两次，要重新计时。 */
export class CompanionWhisper {
  readonly seq: number;
  readonly text: string;

  constructor(seq: number, text: string) {
    this.seq = seq;
    this.text = text;
  }
}

/** 头像在立绘里的裁切框（像素，正方形）。size 为 0 表示图是空的、不用裁。 */
export class CompanionAvatarCrop {
  readonly x: number;
  readonly y: number;
  readonly size: number;

  constructor(x: number, y: number, size: number) {
    this.x = x;
    this.y = y;
    this.size = size;
  }
}

/** 头脸位置：中心 x / 宽、中心 y / 高、边长 / 宽。 */
class Face {
  readonly cx: number;
  readonly cy: number;
  readonly side: number;

  constructor(cx: number, cy: number, side: number) {
    this.cx = cx;
    this.cy = cy;
    this.side = side;
  }
}

/**
 * 照 stage 下的立绘量的（深海鲸歌 768×1024、星语猫娘 583×1280、P3R 用的 deepseek-whale 896×1200）：头发顶到下巴都在圆里，脸居中。
 * 键是安卓的资源名（stage/xxx.png），渲染层的 stageAvatarAssetFor 返回同样的名字就能查到。
 */
const FACES: Map<string, Face> = buildFaces();

function buildFaces(): Map<string, Face> {
  const m = new Map<string, Face>();
  m.set('stage/abyssal-biolume.png', new Face(0.484, 0.150, 0.330));
  m.set('stage/gemini-starcat.png', new Face(0.487, 0.140, 0.400));
  m.set('stage/p3r-deepseek-whale.png', new Face(0.448, 0.172, 0.320));
  return m;
}

/** 以后换了别的全身立绘：头一般在上面 15% 左右。 */
const FACE_FALLBACK: Face = new Face(0.5, 0.15, 0.34);

const SKIPPED: string = '`*#>[]';

function isSkipped(cp: number): boolean {
  return cp < 0x80 && SKIPPED.indexOf(String.fromCharCode(cp)) >= 0;
}

/** Unicode 空白（Java Character.isWhitespace || isSpaceChar，对齐 Rust 的 char::is_whitespace 的意图）。 */
function isSpace(cp: number): boolean {
  return ktIsWhitespace(cp);
}

function hasVisibleFrom(s: string, from: number): boolean {
  let j = from;
  while (j < s.length) {
    const cp = s.codePointAt(j) as number;
    j += charCountOf(cp);
    if (!isSkipped(cp) && !isSpace(cp)) {
      return true;
    }
  }
  return false;
}

function clampInt(x: number, lo: number, hi: number): number {
  if (lo > hi) {
    // Kotlin coerceIn 在 lo > hi 时抛异常；这里只在 width / height 为正时调用，到不了
    return lo;
  }
  return Math.min(Math.max(x, lo), hi);
}

/** 对话页伴随灵境的规则。Kotlin object。 */
export class CompanionPolicy {
  /** 收起时那一行的高（vp）。 */
  static readonly COLLAPSED_HEIGHT_DP: number = 48;

  /** 展开的小舞台约 200vp，且不超过屏高的 30%。 */
  static readonly EXPANDED_MAX_DP: number = 200;
  static readonly EXPANDED_MAX_SCREEN_FRACTION: number = 0.30;

  /** 小舞台矮于这个高度就不展开（分屏小窗之类）。 */
  static readonly EXPANDED_MIN_DP: number = 100;

  /** 推镜到上半身：舞台画布按小舞台高的 2.2 倍画、顶端对齐，只露出立绘上面约 45%。 */
  static readonly BUST_ZOOM: number = 2.2;

  /** 键盘弹出后屏幕只剩不到这么高（vp）时，整条先藏起来。 */
  static readonly IME_MIN_ROOM_DP: number = 440;

  /** 轻语最多留多少字。 */
  static readonly WHISPER_MAX_CHARS: number = 48;

  /** 轻语淡出用多久（Full 档；Reduced 90ms、Off 瞬时）。 */
  static readonly WHISPER_FADE_MS: number = 400;

  /** 动效档换算成舞台的 motionScale：Full 1、Reduced 0.35、Off 0。 */
  static motionScale(mode: MotionMode): number {
    switch (mode) {
      case MotionMode.Full:
        return 1;
      case MotionMode.Reduced:
        return 0.35;
      case MotionMode.Off:
        return 0;
      default:
        return 1;
    }
  }

  /** 展开时小舞台的高（vp）：约 200，且不超过屏高 30%。 */
  static expandedHeightDp(screenHeightDp: number): number {
    return Math.min(CompanionPolicy.EXPANDED_MAX_DP, screenHeightDp * CompanionPolicy.EXPANDED_MAX_SCREEN_FRACTION);
  }

  /** 这块屏幕放得下展开的小舞台吗。 */
  static canExpand(screenHeightDp: number): boolean {
    return CompanionPolicy.expandedHeightDp(screenHeightDp) >= CompanionPolicy.EXPANDED_MIN_DP;
  }

  /**
   * 此刻该显示成什么样。
   * - 键盘弹出、剩下的高度不到 IME_MIN_ROOM_DP：整条先藏起来；
   * - 键盘弹出但还够：展开的小舞台临时收成一行（偏好不改）；
   * - 键盘没弹出：按偏好；屏幕太矮时保持一行。
   */
  static form(expandedPref: boolean, imeDp: number, screenHeightDp: number): CompanionForm {
    const imeUp = imeDp > 0.5;
    if (imeUp && screenHeightDp - imeDp < CompanionPolicy.IME_MIN_ROOM_DP) {
      return CompanionForm.Hidden;
    }
    if (expandedPref && !imeUp && CompanionPolicy.canExpand(screenHeightDp)) {
      return CompanionForm.Expanded;
    }
    return CompanionForm.Collapsed;
  }

  /** 「全屏」弹层里舞台的高（vp）：竖屏按 3:4 由宽定，不超过屏高 62%、不超过 560，最少 160。 */
  static sheetStageHeightDp(screenWidthDp: number, screenHeightDp: number): number {
    return Math.max(Math.min((screenWidthDp - 32) * 4 / 3, screenHeightDp * 0.62, 560), 160);
  }

  /** 一句轻语在伴随条上停多久（毫秒）：4.4 秒起每字 80ms，最少 6 秒、最多 8 秒。 */
  static whisperHoldMs(text: string): number {
    return Math.min(Math.max(4400 + 80 * codePointCount(text), 6000), 8000);
  }

  /**
   * 清洗轻语：去掉 ` * # > [ ]，连续空白并成一个空格，最多 maxChars 个字（按码点数）。空了返回 null。
   * 和电脑端有意不同：省略号用「…」；只有确实截掉了看得见的字才加省略号。
   */
  static cleanWhisper(raw: string | null | undefined, maxChars: number = CompanionPolicy.WHISPER_MAX_CHARS): string | null {
    if (raw === null || raw === undefined || ktIsBlank(raw) || maxChars <= 0) {
      return null;
    }
    let out = '';
    let count = 0;
    let prevSpace = false;
    let cut = false;
    let i = 0;
    while (i < raw.length) {
      const cp = raw.codePointAt(i) as number;
      const len = charCountOf(cp);
      const ch = raw.substring(i, i + len);
      i += len;
      if (isSkipped(cp)) {
        continue;
      }
      if (isSpace(cp)) {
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
        cut = hasVisibleFrom(raw, i);
        break;
      }
    }
    const text = ktTrim(out);
    if (text.length === 0) {
      return null;
    }
    return cut ? text + '…' : text;
  }

  /** 收到一条导演指令后伴随条该显示哪句：带了轻语就换成新的（重新计时），没带就还是原来那句。 */
  static nextWhisper(current: CompanionWhisper | null, cue: StageCue): CompanionWhisper | null {
    const w = CompanionPolicy.cleanWhisper(cue.whisper);
    return w === null ? current : new CompanionWhisper(cue.seq, w);
  }

  /** 展开的小舞台上点按出的一句，同样清洗后进伴随条。seq 由调用方给负数，和导演指令的 seq（从 1 起）错开。 */
  static tapWhisper(seq: number, raw: string): CompanionWhisper | null {
    const w = CompanionPolicy.cleanWhisper(raw);
    return w === null ? null : new CompanionWhisper(seq, w);
  }

  /**
   * 头像裁切框：立绘里头脸那一块（正方形），按资源名查表，查不到用通用位置；保证落在图内。
   * width、height 是实际解出来的位图尺寸（可能按 2 的幂缩小过，所以表里存比例）。
   */
  static avatarCrop(asset: string, width: number, height: number): CompanionAvatarCrop {
    if (width <= 0 || height <= 0) {
      return new CompanionAvatarCrop(0, 0, 0);
    }
    const hit = FACES.get(asset);
    const f = hit === undefined ? FACE_FALLBACK : hit;
    // Kotlin roundToInt：.5 往正无穷，同 Math.round
    const size = clampInt(Math.round(f.side * width), 1, Math.min(width, height));
    const x = clampInt(Math.round(f.cx * width - size / 2), 0, width - size);
    const y = clampInt(Math.round(f.cy * height - size / 2), 0, height - size);
    return new CompanionAvatarCrop(x, y, size);
  }
}
