/*
 * 灵境立绘资源：按主题取图、读 rawfile 解码、头像裁切，以及动效档（照安卓 ui/stage/SoulStage.kt 的 stageAssetFor /
 * stageAvatarAssetFor / loadStageBitmap、CompanionStage.kt 的 loadAvatar、ThemePrefs.kt 的 effectiveMotion）。
 *
 * - 资源放在 entry/src/main/resources/rawfile/stage/ 下，名字和安卓 assets 一样（stage/xxx.png），
 *   CompanionPolicy.avatarCrop 的头脸表就按这个名字查。
 * - 主题 id：鸿蒙 Palette.id 就是电脑端 slug，直接交给 StageTaps.themeOf。
 * - 鲸歌 MicroRig 是第二期，这里只有单图。
 */
import common from '@ohos.app.ability.common';
import image from '@ohos.multimedia.image';
import settings from '@ohos.settings';
import { SoulThemeId, StageTaps } from '../logic/StageTaps';
import { CompanionPolicy, MotionMode } from '../logic/CompanionPolicy';

export const ABYSSAL_ASSET: string = 'stage/abyssal-biolume.png';
export const STARCAT_ASSET: string = 'stage/gemini-starcat.png';
export const P3R_ASSET: string = 'stage/p3r-deepseek-whale.png';

/** 高超过这个数就按 2 的幂缩小解码（同安卓 MAX_DECODE_HEIGHT）。 */
const MAX_DECODE_HEIGHT: number = 1024;

/** 头像位图的最大边长（像素）：36vp 在 4x 屏上是 144（同安卓 AVATAR_PX）。 */
const AVATAR_PX: number = 160;

/** 主题 → 单图立绘资源（安卓 stageAssetFor(theme)）。 */
export function stageAssetForTheme(theme: SoulThemeId): string {
  if (theme === SoulThemeId.Starcat) {
    return STARCAT_ASSET;
  }
  // P3R：电脑端找不到专属立绘，落到 Web 头像 avatars/deepseek-whale/base.png
  if (theme === SoulThemeId.P3rReload) {
    return P3R_ASSET;
  }
  return ABYSSAL_ASSET;
}

/** 主题 id（鸿蒙 Palette.id）→ 单图立绘资源。鲸歌、天青和其余主题都兜底到鲸歌立绘。 */
export function stageAssetFor(themeId: string): string {
  return stageAssetForTheme(StageTaps.themeOf(themeId));
}

/**
 * 伴随条头像从哪张图里裁：鲸歌主题用 deepseek-whale（和电脑端 MicroRig 主立绘是同一张画），其余同 stageAssetFor。
 */
export function stageAvatarAssetFor(themeId: string): string {
  const t = StageTaps.themeOf(themeId);
  if (t === SoulThemeId.Abyssal) {
    return P3R_ASSET;
  }
  return stageAssetForTheme(t);
}

/** 两颊红晕：左右脸颊中心（立绘归一化坐标）和半径（占立绘宽度）。照安卓 cheeksFor。 */
export class CheekSpots {
  readonly lu: number;
  readonly lv: number;
  readonly ru: number;
  readonly rv: number;
  readonly radius: number;

  constructor(lu: number, lv: number, ru: number, rv: number, radius: number) {
    this.lu = lu;
    this.lv = lv;
    this.ru = ru;
    this.rv = rv;
    this.radius = radius;
  }
}

export function cheeksFor(asset: string): CheekSpots | null {
  // 768×1024：左颊 (336, 171)、右颊 (389, 157)；头往右上歪，两颊不等高
  if (asset === ABYSSAL_ASSET) {
    return new CheekSpots(0.437, 0.167, 0.507, 0.153, 0.020);
  }
  // 583×1280：左颊 (250, 212)、右颊 (325, 212)
  if (asset === STARCAT_ASSET) {
    return new CheekSpots(0.429, 0.166, 0.557, 0.166, 0.030);
  }
  // 896×1200：左颊 (366, 236)、右颊 (434, 216)
  if (asset === P3R_ASSET) {
    return new CheekSpots(0.408, 0.197, 0.484, 0.180, 0.018);
  }
  return null;
}

function copyBuffer(bytes: Uint8Array): ArrayBuffer {
  const out = new ArrayBuffer(bytes.length);
  new Uint8Array(out).set(bytes);
  return out;
}

/**
 * 读立绘（rawfile 下的 name，如 stage/abyssal-biolume.png），每次都解一张新的 PixelMap。
 * 缩小规则同安卓 loadStageBitmap：`while (h / (sample * 2) >= 1024) sample *= 2`，即解出来的高不低于 1024。
 * 读不到返回 null（不显示角色，不报错）。
 */
export async function loadStageImage(ctx: common.Context, name: string): Promise<image.PixelMap | null> {
  let src: image.ImageSource | null = null;
  try {
    const bytes: Uint8Array = await ctx.resourceManager.getRawFileContent(name);
    src = image.createImageSource(copyBuffer(bytes));
    if (src === undefined || src === null) {
      return null;
    }
    const info: image.ImageInfo = await src.getImageInfo();
    const w = info.size.width;
    const h = info.size.height;
    if (w <= 0 || h <= 0) {
      return null;
    }
    let sample = 1;
    while (h / (sample * 2) >= MAX_DECODE_HEIGHT) {
      sample *= 2;
    }
    if (sample === 1) {
      return await src.createPixelMap();
    }
    const opts: image.DecodingOptions = {
      desiredSize: { width: Math.max(1, Math.floor(w / sample)), height: Math.max(1, Math.floor(h / sample)) }
    };
    return await src.createPixelMap(opts);
  } catch (e) {
    console.warn(`AgentSoul 读灵境立绘出错（${name}）：${(e as Error).message}`);
    return null;
  } finally {
    if (src !== null && src !== undefined) {
      src.release();
    }
  }
}

// —— 进程内缓存：灵境页、伴随条小舞台、全屏弹层共用一张（PixelMap 只读，不改它） ——

const ART_CACHE: Map<string, image.PixelMap> = new Map<string, image.PixelMap>();
const ART_PENDING: Map<string, Promise<image.PixelMap | null>> = new Map<string, Promise<image.PixelMap | null>>();

/** 舞台用的立绘：先查缓存，没有再解（同一张同时只解一次）。 */
export function stageImageCached(ctx: common.Context, name: string): Promise<image.PixelMap | null> {
  const hit = ART_CACHE.get(name);
  if (hit !== undefined) {
    return Promise.resolve(hit);
  }
  const pending = ART_PENDING.get(name);
  if (pending !== undefined) {
    return pending;
  }
  const p = loadStageImage(ctx, name).then((pm: image.PixelMap | null) => {
    ART_PENDING.delete(name);
    if (pm !== null) {
      ART_CACHE.set(name, pm);
    }
    return pm;
  });
  ART_PENDING.set(name, p);
  return p;
}

/** 已经解好的立绘（没有返回 null），换主题、切页回来时先用它，不闪。 */
export function stageImagePeek(name: string): image.PixelMap | null {
  const hit = ART_CACHE.get(name);
  return hit === undefined ? null : hit;
}

const AVATARS: Map<string, image.PixelMap> = new Map<string, image.PixelMap>();

/** 已经裁好的头像（没有返回 null）。 */
export function stageAvatarPeek(asset: string): image.PixelMap | null {
  const hit = AVATARS.get(asset);
  return hit === undefined ? null : hit;
}

/**
 * 头像：读立绘（单独解一张，裁切会改 PixelMap 本身，不能动舞台缓存里那张），裁出头脸（CompanionPolicy.avatarCrop），
 * 缩到最多 AVATAR_PX 见方。按资源名缓存。读不到返回 null。
 */
export async function loadStageAvatar(ctx: common.Context, asset: string): Promise<image.PixelMap | null> {
  const hit = AVATARS.get(asset);
  if (hit !== undefined) {
    return hit;
  }
  const pm = await loadStageImage(ctx, asset);
  if (pm === null) {
    return null;
  }
  try {
    const info: image.ImageInfo = pm.getImageInfoSync();
    const c = CompanionPolicy.avatarCrop(asset, info.size.width, info.size.height);
    if (c.size <= 0) {
      pm.release();
      return null;
    }
    const region: image.Region = { x: c.x, y: c.y, size: { width: c.size, height: c.size } };
    pm.cropSync(region);
    const k = Math.min(1, AVATAR_PX / c.size);
    if (k < 1) {
      pm.scaleSync(k, k);
    }
    AVATARS.set(asset, pm);
    return pm;
  } catch (e) {
    console.warn(`AgentSoul 裁灵境头像出错（${asset}）：${(e as Error).message}`);
    pm.release();
    return null;
  }
}

// —— 动效档 ——

/**
 * App 自己的动效偏好（AppStorage 键，值是 'Full' / 'Reduced' / 'Off'）。鸿蒙这一版还没有设置入口，
 * 没设时跟随系统（同安卓 ThemePrefs.effectiveMotion：用户选过的优先，否则跟随系统）。
 */
export const STAGE_MOTION_PREF_KEY: string = 'motionMode';

/** 系统「移除动画」：动画时长缩放设成 0（同安卓 systemAnimationsOff）。读不到当没关。 */
export function systemAnimationsOff(ctx: common.Context): boolean {
  try {
    const v = settings.getValueSync(ctx, settings.display.ANIMATOR_DURATION_SCALE, '1');
    const f = parseFloat(v);
    return !Number.isNaN(f) && f === 0;
  } catch (e) {
    return false;
  }
}

/**
 * 低功耗（U-05，照电脑端 3.1.0 纯白极简低功耗；安卓 ThemePrefs.lowPower、iOS LowPowerPrefs 是同一件事）：
 * 开着时动效一律按 Off，灵境和伴随条静止、不再空转刷新。只是盖在上面的一层，不改 motionMode 本身。
 * AppStorage 键，PersistentStorage 落盘，默认 false。
 */
export const LOW_POWER_KEY: string = 'lowPower';

/** 登记低功耗键（PersistentStorage 要先于第一次读；重复登记无害）。 */
export function persistLowPower(): void {
  PersistentStorage.persistProp(LOW_POWER_KEY, false);
}

/** 实际生效的动效档：低功耗时一律 Off；否则 App 偏好优先，再否则系统关了动画就是 Off，最后 Full。 */
export function stageMotionMode(ctx: common.Context): MotionMode {
  if (AppStorage.get<boolean>(LOW_POWER_KEY) === true) {
    return MotionMode.Off;
  }
  const pref = AppStorage.get<string>(STAGE_MOTION_PREF_KEY);
  if (pref === 'Full') {
    return MotionMode.Full;
  }
  if (pref === 'Reduced') {
    return MotionMode.Reduced;
  }
  if (pref === 'Off') {
    return MotionMode.Off;
  }
  return systemAnimationsOff(ctx) ? MotionMode.Off : MotionMode.Full;
}
