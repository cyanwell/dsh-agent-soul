/*
 * 灵境点按互动（D08）的纯逻辑：热点表、连击计数、台词挑选。照安卓 ui/stage/StageTaps.kt 一比一翻译，台词逐字照抄。
 *
 * 电脑端单击立绘（live2d.rs:2973-3042，v2.6.1 @8dd2015）分三级，手机没有 SoulRig，用后两级：
 * 1. SoulRig 清单热点——手机没有；
 * 2. 舞台演员自己的热点：命中就 pat_count + 1、按这一块的计数轮换轻语、头 / 脸颊红晕、演这一块的动作；
 * 3. 都没命中，退到旧热点：鬓边发饰、摸头（第 2 次起接「摸头连击」编舞）、身体。
 * 没有连击时间窗（pat_count 只增不减），没有冷却（新的轻语直接顶掉上一句）。
 *
 * 和 Kotlin 不一样的地方：
 * - 安卓 ui/theme 的 SoulThemeId 鸿蒙没有，定义在本文件（成员名、slug 照抄）；slug 就是鸿蒙 Palette.id，
 *   用 StageTaps.themeOf(palette.id) 换成 SoulThemeId。带属性的 enum 改成查表：soulThemeSlug / soulThemeDisplayName /
 *   soulThemeShortLabel，fromSlug 改成 soulThemeFromSlug，DEFAULT 改成 SOUL_THEME_DEFAULT，entries 改成 SOUL_THEME_IDS。
 * - Compose Offset 换成 StageOffset；object 改成只有静态成员的 class。
 * - headCenter 的两个重载：headCenter(theme) 照旧；按热点表的那个改名 headCenterOf(regions)。
 * - 鲸歌 MicroRig（第二期）的 MicroHitOutcome 先在本文件定义一份同名同字段的类，tapWithActor 照搬。
 * - StageHitRegion / StageTapReaction 等 data class 改成 class；需要比较时自己比字段。
 */
import { StageMesh, StageOffset } from './StageMesh';
import { StageCue, StageMood } from './StageMood';
import { stageWhisperHoldMs } from './StageWhisper';
import { StageAction, ktTrim } from './AffectiveDirector';

// ———————————————————————— 主题 id（安卓 ui/theme/SoulPalette.kt 的 SoulThemeId） ————————————————————————

export enum SoulThemeId {
  Abyssal = 'Abyssal',
  Prism = 'Prism',
  Astral = 'Astral',
  Celadon = 'Celadon',
  Sunlit = 'Sunlit',
  Astrolabe = 'Astrolabe',
  Dusk = 'Dusk',
  Starcat = 'Starcat',
  P3rReload = 'P3rReload',
  HorizonPorcelain = 'HorizonPorcelain',
  HorizonVoid = 'HorizonVoid',
  TideLetterR2 = 'TideLetterR2'
}

/** 同 Kotlin SoulThemeId.entries（顺序同电脑端 ThemeId::ALL，也同鸿蒙 ALL_PALETTES）。 */
export const SOUL_THEME_IDS: SoulThemeId[] = [
  SoulThemeId.Abyssal, SoulThemeId.Prism, SoulThemeId.Astral, SoulThemeId.Celadon, SoulThemeId.Sunlit,
  SoulThemeId.Astrolabe, SoulThemeId.Dusk, SoulThemeId.Starcat, SoulThemeId.P3rReload,
  SoulThemeId.HorizonPorcelain, SoulThemeId.HorizonVoid, SoulThemeId.TideLetterR2
];

/** 电脑端默认主题是深海鲸歌（Kotlin SoulThemeId.DEFAULT）。 */
export const SOUL_THEME_DEFAULT: SoulThemeId = SoulThemeId.Abyssal;

/** Kotlin SoulThemeId.slug（= 鸿蒙 Palette.id）。 */
export function soulThemeSlug(t: SoulThemeId): string {
  switch (t) {
    case SoulThemeId.Abyssal:
      return 'abyssal-biolume';
    case SoulThemeId.Prism:
      return 'obsidian-prism';
    case SoulThemeId.Astral:
      return 'spatial-astral-study';
    case SoulThemeId.Celadon:
      return 'neo-celadon-editorial';
    case SoulThemeId.Sunlit:
      return 'sunlit-conservatory';
    case SoulThemeId.Astrolabe:
      return 'astrolabe-lattice';
    case SoulThemeId.Dusk:
      return 'golden-dusk-study';
    case SoulThemeId.Starcat:
      return 'gemini-starcat';
    case SoulThemeId.P3rReload:
      return 'p3r-reload';
    case SoulThemeId.HorizonPorcelain:
      return 'horizon-porcelain';
    case SoulThemeId.HorizonVoid:
      return 'horizon-void';
    case SoulThemeId.TideLetterR2:
      return 'tide-letter-r2';
    default:
      return 'abyssal-biolume';
  }
}

/** Kotlin SoulThemeId.displayName。 */
export function soulThemeDisplayName(t: SoulThemeId): string {
  switch (t) {
    case SoulThemeId.Abyssal:
      return '深海鲸歌 · Abyssal';
    case SoulThemeId.Prism:
      return '玄曜棱镜 · Prism';
    case SoulThemeId.Astral:
      return '星穹液璃 · Astral';
    case SoulThemeId.Celadon:
      return '天青宋韵 · Celadon';
    case SoulThemeId.Sunlit:
      return '白昼温室 · Sunlit';
    case SoulThemeId.Astrolabe:
      return '星象仪轨 · Astrolabe';
    case SoulThemeId.Dusk:
      return '暖暮书斋 · Dusk';
    case SoulThemeId.Starcat:
      return 'Gemini 星语猫娘 · Starcat';
    case SoulThemeId.P3rReload:
      return '午夜电青 · P3R Reload';
    case SoulThemeId.HorizonPorcelain:
      return '视界瓷白 · Horizon Porcelain';
    case SoulThemeId.HorizonVoid:
      return '事件视界 · Horizon Void';
    case SoulThemeId.TideLetterR2:
      return '潮汐来信 · Tide R2';
    default:
      return '深海鲸歌 · Abyssal';
  }
}

/** Kotlin SoulThemeId.shortLabel。 */
export function soulThemeShortLabel(t: SoulThemeId): string {
  switch (t) {
    case SoulThemeId.Abyssal:
      return '鲸歌';
    case SoulThemeId.Prism:
      return '棱镜';
    case SoulThemeId.Astral:
      return '星穹';
    case SoulThemeId.Celadon:
      return '天青';
    case SoulThemeId.Sunlit:
      return '温室';
    case SoulThemeId.Astrolabe:
      return '星象';
    case SoulThemeId.Dusk:
      return '暖暮';
    case SoulThemeId.Starcat:
      return '星语猫娘';
    case SoulThemeId.P3rReload:
      return 'P3R电青';
    case SoulThemeId.HorizonPorcelain:
      return '视界瓷白';
    case SoulThemeId.HorizonVoid:
      return '事件视界';
    case SoulThemeId.TideLetterR2:
      return '潮汐来信';
    default:
      return '鲸歌';
  }
}

/** Kotlin SoulThemeId.fromSlug：认不出返回 null。 */
export function soulThemeFromSlug(s: string | null | undefined): SoulThemeId | null {
  if (s === null || s === undefined) {
    return null;
  }
  for (const t of SOUL_THEME_IDS) {
    if (soulThemeSlug(t) === s) {
      return t;
    }
  }
  return null;
}

// ———————————————————————— 热点 ————————————————————————

/** 一块触控热点（micro_motion.rs:202-213 MicroHitRegion）。矩形是立绘归一化坐标 [x0, y0, x1, y1]，两端都算命中。 */
export class StageHitRegion {
  readonly id: string;
  readonly label: string;
  readonly x0: number;
  readonly y0: number;
  readonly x1: number;
  readonly y1: number;
  readonly motionId: string | null;
  readonly whispers: string[];

  constructor(id: string, label: string, x0: number, y0: number, x1: number, y1: number, motionId: string | null,
    whispers: string[]) {
    this.id = id;
    this.label = label;
    this.x0 = x0;
    this.y0 = y0;
    this.x1 = x1;
    this.y1 = y1;
    this.motionId = motionId;
    this.whispers = whispers;
  }

  contains(nx: number, ny: number): boolean {
    return nx >= Math.min(this.x0, this.x1) && nx <= Math.max(this.x0, this.x1) &&
      ny >= Math.min(this.y0, this.y1) && ny <= Math.max(this.y0, this.y1);
  }
}

/** 电脑端旧热点（live2d.rs:243-248 HotspotZone）。 */
export enum StageHotspot {
  HeadPat = 'HeadPat',
  HairpinButterfly = 'HairpinButterfly',
  Body = 'Body'
}

/** 一句轻语：点按后 atSec 秒显示（摸头连击是三句接着出）。 */
export class StageTapLine {
  readonly atSec: number;
  readonly text: string;

  constructor(atSec: number, text: string) {
    this.atSec = atSec;
    this.text = text;
  }
}

/**
 * 一次单击的反应。
 * - regionId：命中的热点（演员热点的 id；旧热点是 legacy_head_pat / legacy_hairpin / legacy_body；摸头连击是 head_pat_combo）；
 * - motions：要演的小动作 id（StageMotions 认的那套）；dir：晃动先往哪边（±1）；
 * - blushSec：摸头 / 戳脸红晕的时长，0 表示不脸红；
 * - lines：轻语。
 */
export class StageTapReaction {
  readonly regionId: string;
  readonly motions: string[];
  readonly dir: number;
  readonly blushSec: number;
  readonly lines: StageTapLine[];

  constructor(regionId: string, motions: string[], dir: number, blushSec: number, lines: StageTapLine[]) {
    this.regionId = regionId;
    this.motions = motions;
    this.dir = dir;
    this.blushSec = blushSec;
    this.lines = lines;
  }
}

/** 鲸歌 MicroRig 演员点中热区的结果（安卓 microrig/MicroRigMotion.kt 的 MicroHitOutcome；第二期接演员时可挪走）。 */
export class MicroHitOutcome {
  readonly regionId: string;
  readonly label: string;
  readonly motionId: string | null;
  readonly whisper: string | null;

  constructor(regionId: string, label: string, motionId: string | null, whisper: string | null) {
    this.regionId = regionId;
    this.label = label;
    this.motionId = motionId;
    this.whisper = whisper;
  }
}

/** 把画布（srcW×srcH）上的矩形换到立绘（dstW×dstH）上：像素坐标锚点对齐后按 k 缩放，再归一化、夹到 [0, 1]。 */
function remapRegion(r: StageHitRegion, srcW: number, srcH: number, dstW: number, dstH: number, srcAx: number,
  srcAy: number, dstAx: number, dstAy: number, k: number): StageHitRegion {
  const mx = (n: number): number => Math.min(Math.max((dstAx + k * (n * srcW - srcAx)) / dstW, 0), 1);
  const my = (n: number): number => Math.min(Math.max((dstAy + k * (n * srcH - srcAy)) / dstH, 0), 1);
  return new StageHitRegion(r.id, r.label, mx(r.x0), my(r.y0), mx(r.x1), my(r.y1), r.motionId, r.whispers);
}

/** 单图微动立绘的默认热点（micro_motion.rs:285-319 default_portrait_hit_regions）。 */
const DEFAULT_PORTRAIT_REGIONS: StageHitRegion[] = [
  new StageHitRegion(
    'head_pat', '头顶轻抚', 0.26, 0.04, 0.68, 0.22, 'shy_fidget',
    ['收到轻抚互动，微风与呼吸节律已共鸣。', '星潮轻拂发梢，随时听候调度。']
  ),
  new StageHitRegion(
    'hairpin_butterfly', '晶蝶发饰', 0.68, 0.05, 0.88, 0.24, 'butterfly_twirl',
    ['银蝶发饰轻颤，流苏已随微风起舞。']
  ),
  new StageHitRegion(
    'cheek_poke', '轻戳脸颊', 0.32, 0.22, 0.68, 0.36, 'wink_playful',
    ['视线已锁定，正在专注倾听。']
  ),
  new StageHitRegion(
    'shoulder_tap', '肩侧轻拍', 0.20, 0.36, 0.80, 0.68, 'happy_cheer',
    ['状态满格，随时准备出发。']
  )
];

/** 鲸歌 .microrig 的热点，矩形在它的 master 画布（896×1200）上（清单 hit_regions，顺序照抄）。 */
const ABYSSAL_RIG_REGIONS: StageHitRegion[] = [
  new StageHitRegion(
    'head_pat', '呆毛轻抚', 0.30, 0.01, 0.62, 0.14, 'shy_fidget',
    ['呜哇，呆毛翘起来啦！深海信号满格！', '摸头充电完成，随时可以下潜巡航！']
  ),
  new StageHitRegion(
    'cheek_poke', '轻戳脸颊', 0.34, 0.14, 0.56, 0.25, 'wink_playful',
    ['嘿嘿，找到你啦！今天要一起写什么代码？']
  ),
  new StageHitRegion(
    'whale_tail_tap', '轻触鲸尾', 0.56, 0.66, 0.92, 0.93, 'happy_cheer',
    ['尾巴很敏感的啦！噗通溅起深海荧光浪花~']
  ),
  new StageHitRegion(
    'shoulder_tap', '肩侧轻拍', 0.24, 0.26, 0.72, 0.64, 'wave_hello',
    ['DeepSeek 鲸歌核心就绪，随时待命！']
  )
];

/** 星语猫娘 .microrig 的热点，矩形在 master 画布（896×1280）上（清单 hit_regions，顺序照抄）。 */
const STARCAT_RIG_REGIONS: StageHitRegion[] = [
  new StageHitRegion(
    'head_pat', '猫耳轻抚', 0.3, 0.03, 0.7, 0.16, 'shy_fidget',
    ['喵呜~ 猫耳尖好痒，星轨信号瞬间拉满啦！', '被摸头了……今天也要一起观测双星轨喵！']
  ),
  new StageHitRegion(
    'cheek_poke', '轻戳脸颊', 0.36, 0.16, 0.64, 0.27, 'shy_fidget',
    ['唔呀！突然戳脸颊犯规啦喵~', '异色瞳星光锁定你啦，今天想先做哪件事？']
  ),
  new StageHitRegion(
    'star_chest', '星徽轻点', 0.34, 0.27, 0.66, 0.56, 'wave_hello',
    ['双星轨脉冲全速在线，星语猫娘随时待命！', '星盘已校准，随时可以出发哦喵~']
  ),
  new StageHitRegion(
    'tail_tap', '轻触星尾', 0.54, 0.62, 0.9, 0.88, 'happy_cheer',
    ['呀！银河尾巴很敏感的啦，星尘都要抖出来咯~', '蹭蹭你的手背，星尾给你充点幸运值喵！']
  )
];

/** 星语猫娘：手机立绘（583×1280）就是 master（896×1280）左右各裁掉 156 像素，只做 x 平移换算，超出的夹到 [0, 1]。 */
const STARCAT_ON_PORTRAIT_REGIONS: StageHitRegion[] = STARCAT_RIG_REGIONS.map(
  (r: StageHitRegion): StageHitRegion => remapRegion(r, 896, 1280, 583, 1280, 156, 0, 0, 0, 1)
);

/**
 * 鲸歌：手机立绘（768×1024）和 .microrig 的 master（896×1200）是同一角色的两种构图。
 * 以双眼中点对齐（master (395.5, 203) ↔ 手机 (361.5, 145)），按 0.70 缩放。
 */
const ABYSSAL_ON_PORTRAIT_REGIONS: StageHitRegion[] = ABYSSAL_RIG_REGIONS.map(
  (r: StageHitRegion): StageHitRegion => remapRegion(r, 896, 1200, 768, 1024, 395.5, 203, 361.5, 145, 0.70)
);

/** 热点表、坐标换算、命中判断。Kotlin object。 */
export class StageTaps {
  static readonly DEFAULT_PORTRAIT: StageHitRegion[] = DEFAULT_PORTRAIT_REGIONS;
  static readonly ABYSSAL_RIG: StageHitRegion[] = ABYSSAL_RIG_REGIONS;
  static readonly STARCAT_RIG: StageHitRegion[] = STARCAT_RIG_REGIONS;
  static readonly STARCAT_ON_PORTRAIT: StageHitRegion[] = STARCAT_ON_PORTRAIT_REGIONS;
  static readonly ABYSSAL_ON_PORTRAIT: StageHitRegion[] = ABYSSAL_ON_PORTRAIT_REGIONS;

  /** 这个主题的舞台演员热点（第 2 级）。 */
  static regionsFor(theme: SoulThemeId): StageHitRegion[] {
    if (theme === SoulThemeId.Abyssal) {
      return ABYSSAL_ON_PORTRAIT_REGIONS;
    }
    if (theme === SoulThemeId.Starcat) {
      return STARCAT_ON_PORTRAIT_REGIONS;
    }
    return DEFAULT_PORTRAIT_REGIONS;
  }

  /** 主题 id → 主题；认几个别名，不认识的按默认主题（深海鲸歌）。鸿蒙直接传 Palette.id。 */
  static themeOf(themeId: string): SoulThemeId {
    const s = ktTrim(themeId).toLowerCase();
    if (s === 'gemini_starcat' || s === 'starcat') {
      return SoulThemeId.Starcat;
    }
    if (s === 'p3r_reload' || s === 'p3r') {
      return SoulThemeId.P3rReload;
    }
    if (s === 'tide_letter_r2' || s === 'tide-r2') {
      return SoulThemeId.TideLetterR2;
    }
    const hit = soulThemeFromSlug(s);
    return hit === null ? SOUL_THEME_DEFAULT : hit;
  }

  /**
   * 画布上的点 → 立绘归一化坐标（立绘等比缩放、水平居中、脚底贴底，同 StageMesh.fit）。
   * 网格当下的位移忽略不计。点在立绘矩形外返回 null。
   */
  static toPortraitUv(x: number, y: number, viewW: number, viewH: number, imgW: number, imgH: number): StageOffset | null {
    if (!(viewW > 0 && viewH > 0 && imgW > 0 && imgH > 0)) {
      return null;
    }
    const f = StageMesh.fit(viewW, viewH, imgW, imgH);
    const nx = (x - f.left) / f.width;
    const ny = (y - f.top) / f.height;
    return (nx >= 0 && nx <= 1 && ny >= 0 && ny <= 1) ? new StageOffset(nx, ny) : null;
  }

  /** 第 2 级命中：按表的顺序找第一块包含这一点的（micro_motion.rs:3043-3058）。 */
  static hitRegion(regions: StageHitRegion[], nx: number, ny: number): StageHitRegion | null {
    if (!Number.isFinite(nx) || !Number.isFinite(ny)) {
      return null;
    }
    for (const r of regions) {
      if (r.contains(nx, ny)) {
        return r;
      }
    }
    return null;
  }

  /** 第 3 级命中：旧热点（live2d.rs:1079-1094 原样）。 */
  static hitLegacy(nx: number, ny: number): StageHotspot | null {
    if (!(nx >= 0.10 && nx <= 0.90) || !(ny >= 0.02 && ny <= 0.98)) {
      return null;
    }
    // 左右鬓发饰（经典左鬓、墨曜蝶影右鬓蓝紫晶蝶发饰）
    if ((nx >= 0.14 && nx <= 0.43 && ny >= 0.15 && ny <= 0.34) || (nx >= 0.56 && nx <= 0.72 && ny >= 0.06 && ny <= 0.22)) {
      return StageHotspot.HairpinButterfly;
    }
    if (ny < 0.27 && nx >= 0.24 && nx <= 0.76) {
      return StageHotspot.HeadPat;
    }
    return StageHotspot.Body;
  }

  /** 读屏用户点不准：双击舞台就当摸头，点这个主题 head_pat 那一块的中心。 */
  static headCenter(theme: SoulThemeId): StageOffset {
    const c = StageTaps.headCenterOf(StageTaps.regionsFor(theme));
    return c === null ? new StageOffset(0.5, 0.12) : c;
  }

  /** Kotlin headCenter(regions: List<MicroHitRegion>)：按热点表找 head_pat 的中心；没有返回 null。 */
  static headCenterOf(regions: StageHitRegion[]): StageOffset | null {
    for (const r of regions) {
      if (r.id === 'head_pat') {
        return new StageOffset((r.x0 + r.x1) / 2, (r.y0 + r.y1) / 2);
      }
    }
    return null;
  }
}

// ———————————————————————— 点按计数 ————————————————————————

const INT_MAX: number = 2147483647;

/**
 * 点按计数：电脑端 Live2DState 的 pat_count、butterfly_count（只增不减）和舞台演员每块热点的 hit_counters。
 * 手机舞台换主题时新建一个。
 */
export class StageTapState {
  private patN: number = 0;
  private butterflyN: number = 0;
  private readonly hitCounts: Map<string, number> = new Map<string, number>();

  /** 摸头计数（live2d.rs:578）。 */
  get patCount(): number {
    return this.patN;
  }

  /** 点发饰计数（live2d.rs:579）。 */
  get butterflyCount(): number {
    return this.butterflyN;
  }

  /** 单击立绘归一化坐标 (nx, ny)。没有反应（点在立绘四周空白处）返回 null。 */
  tap(nx: number, ny: number, theme: SoulThemeId): StageTapReaction | null {
    if (!Number.isFinite(nx) || !Number.isFinite(ny)) {
      return null;
    }
    const hit = StageTaps.hitRegion(StageTaps.regionsFor(theme), nx, ny);
    if (hit !== null) {
      return this.onRegion(hit);
    }
    return this.tapLegacy(nx, ny, theme);
  }

  /**
   * 鲸歌 MicroRig 在台上时的单击：第 2 级交给演员自己的热点（interact 就是 actor.interact），没点中再退到旧热点。
   * 返回的反应里演员热点那一种不带动作和红晕（演员已经演了），只带轻语。
   */
  tapWithActor(nx: number, ny: number, theme: SoulThemeId,
    interact: (x: number, y: number) => MicroHitOutcome | null): StageTapReaction | null {
    if (!Number.isFinite(nx) || !Number.isFinite(ny)) {
      return null;
    }
    const hit = interact(nx, ny);
    if (hit !== null) {
      this.patN += 1; // live2d.rs:3011：演员热点也算一次摸头计数
      const lines: StageTapLine[] = [];
      const w = hit.whisper;
      if (w !== null && ktTrim(w).length > 0) {
        lines.push(new StageTapLine(0, w));
      }
      return new StageTapReaction(hit.regionId, [], 1, 0, lines);
    }
    return this.tapLegacy(nx, ny, theme);
  }

  /** 第 3 级：旧热点（live2d.rs:1079-1175）。 */
  private tapLegacy(nx: number, ny: number, theme: SoulThemeId): StageTapReaction | null {
    const h = StageTaps.hitLegacy(nx, ny);
    if (h === StageHotspot.HeadPat) {
      return this.onHeadPat(theme);
    }
    if (h === StageHotspot.HairpinButterfly) {
      this.butterflyN += 1;
      // live2d.rs:1134-1156：发饰共鸣，身子往回一缩
      return new StageTapReaction('legacy_hairpin', ['butterfly_twirl'], -1, 0, [new StageTapLine(0, StageLines.hairpin(theme))]);
    }
    if (h === StageHotspot.Body) {
      return new StageTapReaction('legacy_body', ['body_sway'], 1, 0, [new StageTapLine(0, StageLines.body(theme))]);
    }
    return null;
  }

  /** 第 2 级：演员热点（micro_motion.rs:3060-3152 + live2d.rs:3010-3023）。 */
  private onRegion(region: StageHitRegion): StageTapReaction {
    const prev = this.hitCounts.get(region.id);
    const base = prev === undefined ? 0 : prev;
    const count = base < INT_MAX ? base + 1 : base;
    this.hitCounts.set(region.id, count);
    this.patN += 1;
    const lines: StageTapLine[] = [];
    if (region.whispers.length > 0) {
      lines.push(new StageTapLine(0, region.whispers[(count - 1) % region.whispers.length]));
    }
    const id = region.id.toLowerCase();
    const head = id.includes('head_pat') || id === 'head';
    const cheek = !head && (id.includes('cheek') || id.includes('face'));
    // 身体弹簧的冲量方向：摸头往右、戳脸往左；摸头 2.8 秒、戳脸 2 秒红晕
    const blushSec = head ? 2.8 : (cheek ? 2.0 : 0);
    return new StageTapReaction(
      region.id,
      [region.motionId === null ? 'interact_pulse' : region.motionId],
      cheek ? -1 : 1,
      blushSec,
      lines
    );
  }

  /** 第 3 级摸头（live2d.rs:1098-1133）：台词按 pat_count 轮换；pat_count ≥ 2 接摸头连击。 */
  private onHeadPat(theme: SoulThemeId): StageTapReaction {
    this.patN += 1;
    const dir: number = this.patN % 2 === 0 ? 1 : -1;
    if (this.patN >= 2) {
      // 连击编舞第一步的台词立刻顶掉这一句，所以直接说编舞那三句
      return new StageTapReaction('head_pat_combo', ['shy_fidget', 'happy_cheer'], dir, 2.8, StageLines.HEAD_PAT_COMBO);
    }
    const lines = StageLines.pat(theme);
    return new StageTapReaction('legacy_head_pat', ['shy_fidget'], dir, 2.8, [new StageTapLine(0, lines[this.patN % lines.length])]);
  }
}

// ———————————————————————— 台词 ————————————————————————

/**
 * 舞台要说的一句：text、停留 holdMs 毫秒，voiced 表示嘴要跟着动
 * （电脑端 speak() 会推高 talk_until，show_bubble_silent 不会，live2d.rs:1053-1065）。
 */
export class StageSay {
  readonly text: string;
  readonly holdMs: number;
  readonly voiced: boolean;

  constructor(text: string, holdMs: number, voiced: boolean) {
    this.text = text;
    this.holdMs = holdMs;
    this.voiced = voiced;
  }
}

/** 顺序：待机、开心、思考、专注、蝶讯、警觉、小憩。 */
function actionLines(theme: SoulThemeId): string[] {
  switch (theme) {
    // 星穹液璃用 default_speech（live2d.rs:134-144）
    case SoulThemeId.Astral:
      return [
        '星穹液璃已澄澈映照，随时听候调度。',
        '太好了，今天也一起稳稳推进吧。',
        '嗯……让我梳理一下记忆图谱里的线索。',
        '进入专注模式，六层核心指标实时盯守中。',
        '蓝紫晶蝶起翼——跨平台联邦信使待命！',
        '检测到异常波动，请留意体征与双核看护。',
        '夜色静谧……进入轻度休眠巡航。'
      ];
    case SoulThemeId.Starcat:
      return [
        '午夜星穹已连线，异色双星轨静候你的指令。',
        '星辉在耳畔闪烁——今天也要一起愉快前行！',
        '喵……让我沿着星语星座梳理一下记忆线索。',
        '进入星穹专注态，六层核心遥测实时守望中。',
        '星光双轨共鸣——跨平台记忆信使正在传讯！',
        '星轨捕捉到异常波动，请留意体征与双核看护。',
        '午夜极光轻落……进入轻度星海小憩模式。'
      ];
    case SoulThemeId.Abyssal:
      return [
        '深海极光水殿已点亮，大肥鱼随时待命！',
        '噗噜噗噜——今天也元气满满地一起探索吧！',
        '唔……让我沿着深海星潮翻找一下记忆贝壳。',
        '进入深潜专注姿态，六层体征指标实时盯守中。',
        '小蓝鲸起跃啦——泡泡信使正穿过星潮传讯！',
        '捕捉到洋流异常波动，请留意体征与双核看护。',
        '海潮轻轻拍打……进入午夜深海巡航小憩。'
      ];
    case SoulThemeId.Prism:
      return [
        '玄曜棱镜核芯已锁定，零噪战术仪轨待命。',
        '指标全绿，按既定轨迹高效推进。',
        '正在交叉校验记忆拓扑与执行链路……',
        '翡翠棱镜聚焦态已激活，六层遥测实时监控中。',
        '战术信号脉冲已发出，跨端联邦链路同步中。',
        '信号橙告警触发，请立即核查体征与核心负载。',
        '进入低功耗静默值守模式，随时一键唤醒。'
      ];
    case SoulThemeId.Celadon:
      return [
        '月白宣纸已铺展，青釉清辉伴你静心工作。',
        '清风拂过青瓷案头，今天也顺顺利利！',
        '且停笔思索片刻，梳理眼前脉络与记事。',
        '心澄如影青琉璃，全神贯注守望六层体征。',
        '青瓷玉蝶轻掠案头，灵讯畅通无阻！',
        '案头铃声微响，检测到指标波动，请留意。',
        '茶烟袅袅……暂歇片刻再启程。'
      ];
    case SoulThemeId.Sunlit:
      return [
        '温室暖阳正落在活页手账上，今天想先从哪一页开始？',
        '花房微风正好，灵感像新芽一样冒出来啦！',
        '翻开燕尾书签记下的那一页，让我帮你理理思路。',
        '阳光静静洒在木桌边，六层状态已安稳守好。',
        '日光花房的信使振翅出发，跨端消息正在同步！',
        '温室风铃轻响，检测到指标有轻微波动，请查看。',
        '午后暖阳正好……泡杯花茶小憩一会儿吧。'
      ];
    case SoulThemeId.Astrolabe:
      return [
        '黄铜浑天仪轨已完成校准，星穹坐标随时听候测绘。',
        '星轨合相，今天的一切运转皆如精密天文钟般顺畅。',
        '转动星盘刻度……正在推演记忆星图中的隐藏关联。',
        '天文台观测镜已锁定目标，六层核芯遥测持续记录中。',
        '香槟星金脉冲沿天球经纬扩散，联邦信使正在传讯。',
        '星象仪检测到轨道偏移，请留意系统体征告警。',
        '深靛天穹归于静谧……天文台切入夜间低速巡航。'
      ];
    case SoulThemeId.Dusk:
      return [
        '黄昏电车的暖橘余晖照进书斋，随时陪你慢慢聊。',
        '暮色温柔，今天也把想做的事一件件稳稳收好吧。',
        '伴着窗外夕阳与微声波，让我替你理清思绪。',
        '书斋暖灯点亮，正为你安静盯守六层核心指标。',
        '落日金霞化作轻盈信使，正在同步跨端讯息。',
        '暖灯轻闪提醒：捕获到轻微波动，记得看一眼体征。',
        '晚霞渐入暮云……安心歇息片刻，我一直都在。'
      ];
    case SoulThemeId.P3rReload:
      return [
        '午夜电青战术面板已就位，随时听候总攻击指令。',
        '全员同步率极佳，今天也一鼓作气突破目标。',
        '正在交叉检索记忆图谱与战术节点……',
        '冰电青专注态已锁定，六层核心体征全频监守中。',
        '绯红战术信标已触发，跨端联邦链路同步中。',
        '检测到高优先级波动信号，请立即核查体征与双核状态。',
        '午夜钟声渐缓……切入静默值守模式，随时一键唤醒。'
      ];
    case SoulThemeId.HorizonPorcelain:
      return [
        '视界瓷白晴空已澄明展开，空间工作台随时待命。',
        '清澈通透的节奏正好，今天也一起稳稳推进。',
        '正在沿着星轨梳理记忆脉络与上下文关联……',
        '进入瓷白空间聚焦态，六层核心指标静谧守望中。',
        '光学信使沿轨道掠过，跨端联邦讯息同步中。',
        '轨道检测到异常波动，请留意体征与系统告警。',
        '日光渐柔……暂入低功耗静息巡航。'
      ];
    case SoulThemeId.HorizonVoid:
      return [
        '事件视界深空环已校准，引力透镜静候你的指令。',
        '吸积盘流光平稳如常，今天的一切运转顺畅。',
        '沿着深空星环检索记忆奇点中的隐含线索……',
        '深空视界聚焦态已开启，六层遥测实时守望中。',
        '蓝移星环脉冲已发射，跨端联邦链路正在传讯。',
        '引力红移告警触发，请立即查看体征与双核看护。',
        '深空归于静谧……切入低功耗轨道巡航模式。'
      ];
    // v4.2.3：live2d.rs:239-247 @v4.2.4-preview.1
    case SoulThemeId.TideLetterR2:
      return [
        '海岸邮局信笺已铺好，克莱因蓝刻度线静候来信。',
        '今天的潮汐与航线都恰到好处，邮戳落印清朗。',
        '正在翻阅信纸档案与海图航线，核对线索……',
        '海岸邮局专注态已开启，六层核心指标安静守望。',
        '潮汐信笺正在跨端投递，联邦航线顺畅同步中。',
        '海面观测到异常告警信号，请留意体征与系统状态。',
        '潮水渐退、灯塔微明……暂入低功耗静息巡航。'
      ];
    default:
      return actionLines(SoulThemeId.Abyssal);
  }
}

/** 摸头连击编舞三步的台词（live2d.rs:321-349 ChoreographyId::HeadPatCombo，每步 1.25 / 1.35 / 1.30 秒）。 */
const HEAD_PAT_COMBO_LINES: StageTapLine[] = [
  new StageTapLine(0, '唔……突然摸头会有点害羞的啦。'),
  new StageTapLine(1.25, '星辉暖暖的……收到你的鼓励，继续加油！'),
  new StageTapLine(2.6, '好啦，重新整理心情，继续为你护航。')
];

/** 台词表，逐字照抄电脑端 live2d.rs。Kotlin object。 */
export class StageLines {
  /** 导演自己带的轻语停多久（电脑端 show_bubble_silent(w, 4.4)；目前只有待拍板会带）。 */
  static readonly DIRECTIVE_WHISPER_MS: number = 4400;

  /** 摸头连击编舞三步的台词。 */
  static readonly HEAD_PAT_COMBO: StageTapLine[] = HEAD_PAT_COMBO_LINES;

  /**
   * 一条导演指令在舞台气泡里说什么：
   * - 正在朗读：不冒（返回 null）；
   * - 回复轻语（whisper 非空、motion 为 null、action 不是 Alert）：停 StageMood.REPLY_WHISPER_MS，不张嘴；
   * - 其余带轻语的（待拍板，action = Alert）：停 DIRECTIVE_WHISPER_MS，张嘴；
   * - 不带轻语：说这个姿态的 7 态台词，按字数停留、张嘴。
   */
  static forCue(cue: StageCue, theme: SoulThemeId, ttsSpeaking: boolean): StageSay | null {
    if (ttsSpeaking) {
      return null;
    }
    const w = cue.whisper === null ? '' : ktTrim(cue.whisper);
    if (w.length === 0) {
      const line = StageLines.action(cue.action, theme);
      return new StageSay(line, stageWhisperHoldMs(line), true);
    }
    if (cue.motion === null && cue.action !== StageAction.Alert) {
      return new StageSay(w, StageMood.REPLY_WHISPER_MS, false);
    }
    return new StageSay(w, StageLines.DIRECTIVE_WHISPER_MS, true);
  }

  /** 7 态台词（live2d.rs:134-240 Live2DAction::speech_for_theme）：舞台换姿态时说的那句。 */
  static action(action: StageAction, theme: SoulThemeId): string {
    let i = 0;
    switch (action) {
      case StageAction.Idle:
        i = 0;
        break;
      case StageAction.Happy:
        i = 1;
        break;
      case StageAction.Think:
        i = 2;
        break;
      case StageAction.Focus:
        i = 3;
        break;
      case StageAction.Butterfly:
        i = 4;
        break;
      case StageAction.Alert:
        i = 5;
        break;
      case StageAction.Sleepy:
        i = 6;
        break;
      default:
        i = 0;
        break;
    }
    return actionLines(theme)[i];
  }

  /** 旧热点摸头的台词（live2d.rs:1114-1125），按 pat_count % 3 轮换。只分鲸歌和其余。 */
  static pat(theme: SoulThemeId): string[] {
    if (theme === SoulThemeId.Abyssal) {
      return [
        '呀！呆毛要弹起来啦，再摸就要冒泡泡了！',
        '噗噜噗噜——大肥鱼元气满格，继续一起潜航！',
        '鲸尾都要摇成小螺旋桨啦……谢谢你的鼓励！'
      ];
    }
    return [
      '唔……突然摸头会有点害羞的啦。',
      '头顶信号良好，今天也要一起加油！',
      '星辉有点发烫呢……收到你的鼓励啦。'
    ];
  }

  /** 旧热点鬓边发饰（live2d.rs:1149、1154）。 */
  static hairpin(theme: SoulThemeId): string {
    return theme === SoulThemeId.Abyssal ? '鲸鳍耳饰共鸣——深海小蓝鲸与气泡环跃动传讯！' : '蓝紫晶蝶发饰共鸣中——双螺旋群蝶正环绕传讯！';
  }

  /** 旧热点身体（live2d.rs:1166、1170）。有意和电脑端不同：只留前半句（手机舞台没有姿态条和剧情连招）。 */
  static body(theme: SoulThemeId): string {
    return theme === SoulThemeId.Abyssal ? '鲸尾正在悠闲摇晃呢！' : '我在认真值守呢。';
  }
}
