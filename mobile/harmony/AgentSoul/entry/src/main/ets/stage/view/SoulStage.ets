/*
 * 灵境舞台（照安卓 ui/stage/SoulStage.kt 的单图分支；鲸歌 MicroRig 是第二期，这里鲸歌也用单图）。
 *
 * 渲染：NodeContainer + 自定义 NodeController + RenderNode，draw 里用 @ohos.graphics.drawing 的
 * Canvas.drawPixelMapMesh 画 12×16 网格（顶点 (12+1)×(16+1)，逐行从上到下、每行从左到右，x、y 交替排）：
 * - 每个顶点 = (fit.left + (u·cw + d.x)·fit.scale, fit.top + (v·ch + d.y)·fit.scale)，d 来自 StageMesh.displace，
 *   摆放来自 StageMesh.fit（等比缩放、水平居中、脚底贴底）。画布单位是 px（DrawContext.sizeInPixel）。
 * - 两颊红晕：径向渐变圆点（中心 alpha = 0.45 × 红晕，0.55 处一半，边缘透明），竖向压扁到 0.62，位置跟着网格走。
 * - 底部羽化：整幅画在 saveLayer 里，最后叠一块 DST_IN 的竖向渐变（立绘最下面 8.5% 从不透明到透明），restore 合成。
 * - 紧凑模式（伴随条小舞台）：推镜到上半身，按安卓 bustFraming：虚拟画布高 = 容器高 × 2.2、宽 = max(容器宽, 高 × 0.8)，
 *   水平居中、顶端对齐，超出容器的部分由 RenderNode.clipToFrame 裁掉。
 *
 * 动作和情绪：小动作、情绪点头、红晕交给 StageMotionPlayer；每帧 StageMood.tick() + modulation()，视线目标
 * 跟手时以手指为准、否则是情绪导演视线偏置 + 小动作视线，按 1 − e^(−6·dt) 平滑。收 StageMood.cues（演动作、说台词）和
 * StageMood.state（回到待机时 player.settle()）。
 *
 * 交互：按住不动超过 500ms 开始跟手（视线跟着手指，松手回正）；判定前滑出 8vp 当作在滑页面，放弃。
 * 长按判定前松手、没滑出阈值就是单击：换算成立绘归一化坐标交给 StageTapState.tap，演反应、说台词（台词交给 onWhisper）。
 *
 * 帧率：displaySync 期望 30 帧（建不起来退回 setInterval(33)），两次推进至少隔 0.030 秒（同安卓 FRAME_MIN_DT）。
 * 动效 Off（motionScale = 0）不逐帧画，只画静态立绘；组件不可见（onVisibleAreaChange）、App 进后台（busAppVisible）、
 * 组件消失（aboutToDisappear）时停掉驱动。
 */
import common from '@ohos.app.ability.common';
import image from '@ohos.multimedia.image';
import drawing from '@ohos.graphics.drawing';
import displaySync from '@ohos.graphics.displaySync';
import { DrawContext, FrameNode, NodeController, RenderNode, Size } from '@ohos.arkui.node';
import { UIContext } from '@ohos.arkui.UIContext';
import { paletteFor } from '../../common/Theme';
import { clampNum } from '../logic/AffectiveDirector';
import { CompanionPolicy } from '../logic/CompanionPolicy';
import { StageMesh, StageMeshOverlay, StageMotionKind, StageMotionPlayer } from '../logic/StageMesh';
import { AffectiveState, StageAction, StageCue, StageMood } from '../logic/StageMood';
import { SoulThemeId, StageLines, StageTapLine, StageTapState, StageTaps } from '../logic/StageTaps';
import { stageWhisperHoldMs } from '../logic/StageWhisper';
import { CheekSpots, cheeksFor, stageAssetFor, stageImageCached, stageImagePeek } from './StageAssets';

const COLS: number = StageMesh.GRID_COLS;
const ROWS: number = StageMesh.GRID_ROWS;
const VERT_FLOATS: number = (COLS + 1) * (ROWS + 1) * 2;

/** 两次推进之间至少隔多久（同安卓 FRAME_MIN_DT）。 */
const FRAME_MIN_DT: number = 0.030;
/** 长按判定（同安卓 viewConfiguration.longPressTimeoutMillis 的常见值）。 */
const LONG_PRESS_MS: number = 500;
/** 触摸阈值（vp，同安卓 touchSlop 8dp）。 */
const TOUCH_SLOP_VP: number = 8;
/** 退回 setInterval 时的间隔。 */
const FALLBACK_INTERVAL_MS: number = 33;

/** 腮红颜色 (251, 113, 133)，中心不透明度上限 0.45，竖向压扁到 0.62（同安卓）。 */
const BLUSH_RGB: number = 0xFB7185;
const BLUSH_PEAK_ALPHA: number = 0.45;
const BLUSH_SQUASH: number = 0.62;

const TAU: number = 2 * Math.PI;

function argb(alpha: number, rgb: number): number {
  const a = Math.round(clampNum(alpha, 0, 1) * 255);
  return a * 0x1000000 + rgb;
}

/** 虚拟画布（紧凑模式推镜用）：左边距、宽、高（单位跟调用方给的一样）。 */
class StageCanvasBox {
  readonly left: number;
  readonly w: number;
  readonly h: number;

  constructor(left: number, w: number, h: number) {
    this.left = left;
    this.w = w;
    this.h = h;
  }
}

function canvasBoxOf(viewW: number, viewH: number, bust: boolean): StageCanvasBox {
  if (!bust) {
    return new StageCanvasBox(0, viewW, viewH);
  }
  const h = viewH * CompanionPolicy.BUST_ZOOM;
  const w = Math.max(viewW, h * 0.8);
  return new StageCanvasBox((viewW - w) / 2, w, h);
}

/** 真正画立绘的 RenderNode。字段由 SoulStage 每帧写，写完 invalidate()。 */
class StageArtNode extends RenderNode {
  artPm: image.PixelMap | null = null;
  artW: number = 1;
  artH: number = 1;
  cheeks: CheekSpots | null = null;
  breathPhase: number = 0;
  gazeX: number = 0;
  gazeY: number = 0;
  motionK: number = 1;
  overlay: StageMeshOverlay = StageMeshOverlay.ZERO;
  blushLevel: number = 0;
  bust: boolean = false;
  private verts: number[] = new Array<number>(VERT_FLOATS).fill(0);

  draw(context: DrawContext): void {
    const pm = this.artPm;
    if (pm === null) {
      return;
    }
    const canvas = context.canvas;
    const px: Size = context.sizeInPixel;
    const viewW = px.width;
    const viewH = px.height;
    if (!(viewW > 0 && viewH > 0)) {
      return;
    }
    const cw = this.artW;
    const ch = this.artH;
    const box = canvasBoxOf(viewW, viewH, this.bust);
    const fit = StageMesh.fit(box.w, box.h, cw, ch);
    const left = box.left + fit.left;
    const top = fit.top;
    const k = fit.scale;
    const ov = this.motionK > 0 ? this.overlay : StageMeshOverlay.ZERO;
    let i = 0;
    for (let r = 0; r <= ROWS; r++) {
      const v = r / ROWS;
      for (let c = 0; c <= COLS; c++) {
        const u = c / COLS;
        const d = StageMesh.displace(u, v, cw, ch, this.breathPhase, this.gazeX, this.gazeY, this.motionK, ov);
        this.verts[i] = left + (u * cw + d.x) * k;
        this.verts[i + 1] = top + (v * ch + d.y) * k;
        i += 2;
      }
    }
    // 整幅画在一个图层里，最后用 DST_IN 渐变做底部羽化
    canvas.saveLayer(null, null);
    canvas.drawPixelMapMesh(pm, COLS, ROWS, this.verts, 0, [], 0);

    const level = this.motionK > 0 ? this.blushLevel : 0;
    const cheeks = this.cheeks;
    if (level > 0.01 && cheeks !== null) {
      const radius = cheeks.radius * cw * k;
      const a = clampNum(BLUSH_PEAK_ALPHA * level, 0, 1);
      for (let s = 0; s <= 1; s++) {
        const u = s === 0 ? cheeks.lu : cheeks.ru;
        const v = s === 0 ? cheeks.lv : cheeks.rv;
        const d = StageMesh.displace(u, v, cw, ch, this.breathPhase, this.gazeX, this.gazeY, this.motionK, ov);
        const cx = left + (u * cw + d.x) * k;
        const cy = top + (v * ch + d.y) * k;
        const brush = new drawing.Brush();
        brush.setAntiAlias(true);
        brush.setShaderEffect(drawing.ShaderEffect.createRadialGradient({ x: cx, y: cy }, radius,
          [argb(a, BLUSH_RGB), argb(a * 0.55, BLUSH_RGB), argb(0, BLUSH_RGB)], drawing.TileMode.CLAMP, [0, 0.55, 1]));
        canvas.save();
        canvas.translate(cx, cy);
        canvas.scale(1, BLUSH_SQUASH);
        canvas.translate(-cx, -cy);
        canvas.attachBrush(brush);
        canvas.drawCircle(cx, cy, radius);
        canvas.detachBrush();
        canvas.restore();
      }
    }

    // 底部羽化：立绘最下面 8.5% 渐隐（电脑端 feather_uv 0.085）
    const feather = new drawing.Brush();
    feather.setShaderEffect(drawing.ShaderEffect.createLinearGradient({ x: 0, y: top }, { x: 0, y: top + fit.height },
      [0xFF000000, 0xFF000000, 0x00000000], drawing.TileMode.CLAMP, [0, 1 - StageMesh.FEATHER_UV, 1]));
    feather.setBlendMode(drawing.BlendMode.DST_IN);
    canvas.attachBrush(feather);
    canvas.drawRect(0, 0, viewW, viewH);
    canvas.detachBrush();
    canvas.restore();
  }
}

/** NodeContainer 的控制器：根 FrameNode 下挂一个 StageArtNode，尺寸跟着容器走。 */
class StageNodeController extends NodeController {
  readonly art: StageArtNode = new StageArtNode();
  private root: FrameNode | null = null;

  makeNode(uiContext: UIContext): FrameNode | null {
    // 容器重建时会再要一次节点：先从旧的根上摘下来，免得一个 RenderNode 挂两个父节点
    const old = this.root;
    if (old !== null) {
      const oldRender = old.getRenderNode();
      if (oldRender !== null) {
        oldRender.removeChild(this.art);
      }
    }
    const root = new FrameNode(uiContext);
    const rn = root.getRenderNode();
    if (rn !== null) {
      rn.appendChild(this.art);
    }
    this.root = root;
    return root;
  }

  aboutToResize(sz: Size): void {
    this.art.frame = { x: 0, y: 0, width: sz.width, height: sz.height };
    this.art.clipToFrame = true;
    this.art.invalidate();
  }
}

@Component
export struct SoulStage {
  @StorageProp('isDark') @Watch('onThemeInput') isDark: boolean = false;
  @StorageProp('themeId') @Watch('onThemeInput') themeId: string = '';
  /** EngineBus.BUS_APP_VISIBLE_KEY：App 在前台。进后台停帧。 */
  @StorageProp('busAppVisible') @Watch('onRunGate') appShown: boolean = true;
  /** 主题 id（Palette.id）；空串 = 跟着当前调色板（安卓 SoulStage 的 themeId 参数）。 */
  @Prop @Watch('onThemeInput') stageThemeId: string = '';
  /** 动效系数：1 = Full，0.35 = Reduced，0 = Off（Off 只画静态立绘）。 */
  @Prop @Watch('onMotionInput') motionScale: number = 1;
  /** false 时情绪指令的台词不往外交（对话页伴随条自己收指令里的轻语）。 */
  @Prop cueWhispers: boolean = true;
  /** 紧凑模式（伴随条小舞台）：推镜到上半身。 */
  @Prop @Watch('onCompactInput') compact: boolean = false;
  /** 组件 id：灵境页用默认的 soul_stage；同时在台上的别的舞台传别的，免得重名。 */
  @Prop stageKey: string = 'soul_stage';
  /** 轻语出口（安卓 onWhisper）：text、停留毫秒。null 表示不说话。 */
  onWhisper: ((text: string, holdMs: number) => void) | null = null;

  private ctrl: StageNodeController = new StageNodeController();
  private player: StageMotionPlayer = new StageMotionPlayer();
  private taps: StageTapState = new StageTapState();
  private theme: SoulThemeId = SoulThemeId.Abyssal;
  private asset: string = '';
  private ctx: common.Context | null = null;
  private gone: boolean = false;
  /** 组件在屏幕上（onVisibleAreaChange）。 */
  private onScreen: boolean = true;
  // —— 帧驱动 ——
  private sync: displaySync.DisplaySync | null = null;
  private timer: number = -1;
  private ticking: boolean = false;
  private lastNs: number = 0;
  // —— 视线 ——
  private gazeX: number = 0;
  private gazeY: number = 0;
  private fingerOn: boolean = false;
  private fingerX: number = 0;
  private fingerY: number = 0;
  // —— 手势 ——
  private boxW: number = 0;
  private boxH: number = 0;
  private pressing: boolean = false;
  private pressId: number = -1;
  private downX: number = 0;
  private downY: number = 0;
  private tapOk: boolean = false;
  private following: boolean = false;
  private pressTimer: number = -1;
  // —— 台词串、订阅 ——
  private lineTimers: number[] = [];
  private offCue: () => void = () => {};
  private offState: () => void = () => {};

  aboutToAppear(): void {
    this.ctx = getContext(this);
    this.ctrl.art.bust = this.compact;
    this.ctrl.art.motionK = Math.max(0, Math.min(1, this.motionScale));
    this.offCue = StageMood.cues.subscribe((c: StageCue) => {
      this.onCue(c);
    });
    this.offState = StageMood.state.subscribe((s: AffectiveState) => {
      if (s === AffectiveState.Idle) {
        this.player.settle();
      }
    });
    this.applyTheme();
  }

  aboutToDisappear(): void {
    this.gone = true;
    this.stopLoop();
    this.cancelLines();
    this.cancelPress();
    this.offCue();
    this.offState();
  }

  // —— 输入变化 ——

  onThemeInput(): void {
    this.applyTheme();
  }

  onCompactInput(): void {
    this.ctrl.art.bust = this.compact;
    this.ctrl.art.invalidate();
  }

  onMotionInput(): void {
    const k = this.scaleNow();
    this.ctrl.art.motionK = k;
    if (k <= 0) {
      // 动效关成 Off：正在演的全清掉，之后不逐帧推进（静态立绘）
      this.player.clear();
      this.gazeX = 0;
      this.gazeY = 0;
      this.ctrl.art.overlay = StageMeshOverlay.ZERO;
      this.ctrl.art.blushLevel = 0;
      this.ctrl.art.gazeX = 0;
      this.ctrl.art.gazeY = 0;
      this.ctrl.art.invalidate();
    }
    this.updateLoop();
  }

  onRunGate(): void {
    this.updateLoop();
  }

  scaleNow(): number {
    return Math.max(0, Math.min(1, this.motionScale));
  }

  /** 这个舞台此刻看得见（在屏幕上、App 在前台、还没消失）。 */
  visibleNow(): boolean {
    return !this.gone && this.onScreen && this.appShown;
  }

  applyTheme(): void {
    const id = this.stageThemeId.length > 0 ? this.stageThemeId : paletteFor(this.isDark, this.themeId).id;
    const t = StageTaps.themeOf(id);
    if (t !== this.theme) {
      // 点按计数跟着主题走（电脑端换主题会换舞台演员，热点计数从头来）
      this.taps = new StageTapState();
      this.theme = t;
    }
    const asset = stageAssetFor(id);
    if (asset === this.asset) {
      return;
    }
    this.asset = asset;
    const cached = stageImagePeek(asset);
    if (cached !== null) {
      this.setArt(cached, asset);
      return;
    }
    const ctx = this.ctx;
    if (ctx === null) {
      return;
    }
    stageImageCached(ctx, asset).then((pm: image.PixelMap | null) => {
      if (!this.gone && pm !== null && this.asset === asset) {
        this.setArt(pm, asset);
      }
    });
  }

  setArt(pm: image.PixelMap, asset: string): void {
    let w = 1;
    let h = 1;
    try {
      const info = pm.getImageInfoSync();
      w = Math.max(1, info.size.width);
      h = Math.max(1, info.size.height);
    } catch (e) {
      console.warn(`AgentSoul 灵境立绘尺寸读不出：${(e as Error).message}`);
      return;
    }
    const art = this.ctrl.art;
    art.artPm = pm;
    art.artW = w;
    art.artH = h;
    art.cheeks = cheeksFor(asset);
    art.invalidate();
    this.updateLoop();
  }

  // —— 帧驱动 ——

  updateLoop(): void {
    const want = this.scaleNow() > 0 && this.visibleNow() && this.ctrl.art.artPm !== null;
    if (want && !this.ticking) {
      this.startLoop();
    } else if (!want && this.ticking) {
      this.stopLoop();
    }
  }

  startLoop(): void {
    this.ticking = true;
    this.lastNs = 0;
    try {
      const s = displaySync.create();
      const range: ExpectedFrameRateRange = { min: 30, max: 30, expected: 30 };
      s.setExpectedFrameRateRange(range);
      s.on('frame', (info: displaySync.IntervalInfo) => {
        this.onFrame(info.timestamp);
      });
      s.start();
      this.sync = s;
    } catch (e) {
      console.warn(`AgentSoul 灵境帧同步建不起来，改用定时器：${(e as Error).message}`);
      this.sync = null;
      this.timer = setInterval(() => {
        this.onFrame(Date.now() * 1e6);
      }, FALLBACK_INTERVAL_MS);
    }
  }

  stopLoop(): void {
    this.ticking = false;
    const s = this.sync;
    this.sync = null;
    if (s !== null) {
      try {
        s.stop();
        s.off('frame');
      } catch (e) {
        console.warn(`AgentSoul 停灵境帧同步出错：${(e as Error).message}`);
      }
    }
    if (this.timer >= 0) {
      clearInterval(this.timer);
      this.timer = -1;
    }
  }

  onFrame(nowNs: number): void {
    if (!this.ticking) {
      return;
    }
    if (this.lastNs === 0) {
      this.lastNs = nowNs;
    }
    const dt = clampNum((nowNs - this.lastNs) / 1e9, 0, 0.1);
    if (dt < FRAME_MIN_DT) {
      return;
    }
    this.lastNs = nowNs;
    StageMood.tick();
    const target = StageMood.modulation();
    const art = this.ctrl.art;
    const scale = this.scaleNow();
    art.breathPhase = (art.breathPhase + (TAU / StageMesh.BREATH_PERIOD_SEC) * dt) % TAU;
    const f = this.player.step(dt, target, art.artW, art.artH, scale);
    // 视线目标：跟手时以手指为准；否则是情绪导演的视线偏置加小动作的视线
    const goalX = this.fingerOn ? this.fingerX : clampNum(f.gazeX, -1, 1);
    const goalY = this.fingerOn ? this.fingerY : clampNum(f.gazeY, -1, 1);
    const k = 1 - Math.exp(-6 * dt);
    this.gazeX += (goalX - this.gazeX) * k;
    this.gazeY += (goalY - this.gazeY) * k;
    art.gazeX = this.gazeX;
    art.gazeY = this.gazeY;
    art.overlay = f.overlay;
    art.blushLevel = f.blush;
    art.motionK = scale;
    art.invalidate();
  }

  // —— 情绪指令 ——

  /** 情绪指令：演动作、说一句。舞台看不见时不演（同安卓舞台不在台上时收不到）。 */
  onCue(cue: StageCue): void {
    if (!this.visibleNow()) {
      return;
    }
    // 电脑端 set_action 会停掉正在跑的编舞：摸头连击说到一半也停
    this.cancelLines();
    if (this.scaleNow() > 0) {
      this.player.play(cue.motion, 1, true);
      if (cue.action === StageAction.Alert) {
        this.player.playKind(StageMotionKind.Shake, 1, true);
      }
    }
    if (this.cueWhispers) {
      const s = StageLines.forCue(cue, this.theme, StageMood.ttsSpeaking.value);
      if (s !== null) {
        this.say(s.text, s.holdMs);
      }
    }
  }

  // —— 台词 ——

  say(text: string, holdMs: number): void {
    const sink = this.onWhisper;
    if (sink !== null) {
      sink(text, holdMs);
    }
  }

  /** 说一句或一串（摸头连击是三句接着出）；新的顶掉没说完的旧串。 */
  speak(lines: StageTapLine[]): void {
    this.cancelLines();
    if (this.onWhisper === null || lines.length === 0) {
      return;
    }
    if (lines.length === 1 && lines[0].atSec <= 0) {
      this.say(lines[0].text, stageWhisperHoldMs(lines[0].text));
      return;
    }
    for (const l of lines) {
      const text = l.text;
      if (l.atSec <= 0) {
        this.say(text, stageWhisperHoldMs(text));
        continue;
      }
      const id = setTimeout(() => {
        if (!this.gone) {
          this.say(text, stageWhisperHoldMs(text));
        }
      }, Math.round(l.atSec * 1000));
      this.lineTimers.push(id);
    }
  }

  cancelLines(): void {
    for (const id of this.lineTimers) {
      clearTimeout(id);
    }
    this.lineTimers = [];
  }

  // —— 点按 ——

  /** 单击立绘归一化坐标（nx, ny）。动效关闭时只说话。 */
  react(nx: number, ny: number): void {
    const r = this.taps.tap(nx, ny, this.theme);
    if (r === null) {
      return;
    }
    if (this.scaleNow() > 0) {
      for (const m of r.motions) {
        this.player.play(m, r.dir);
      }
      this.player.blush(r.blushSec);
    }
    this.speak(r.lines);
  }

  tapAt(x: number, y: number): void {
    const art = this.ctrl.art;
    if (art.artPm === null || !(this.boxW > 0 && this.boxH > 0)) {
      return;
    }
    const box = canvasBoxOf(this.boxW, this.boxH, this.compact);
    const uv = StageTaps.toPortraitUv(x - box.left, y, box.w, box.h, art.artW, art.artH);
    if (uv !== null) {
      this.react(uv.x, uv.y);
    }
  }

  aim(x: number, y: number): void {
    if (!(this.boxW > 0 && this.boxH > 0)) {
      return;
    }
    const box = canvasBoxOf(this.boxW, this.boxH, this.compact);
    this.fingerX = clampNum(((x - box.left) / box.w) * 2 - 1, -1, 1);
    this.fingerY = -clampNum((y / box.h) * 2 - 1, -1, 1);
    this.fingerOn = true;
  }

  cancelPress(): void {
    if (this.pressTimer >= 0) {
      clearTimeout(this.pressTimer);
      this.pressTimer = -1;
    }
  }

  endPress(): void {
    this.cancelPress();
    this.pressing = false;
    this.pressId = -1;
    this.following = false;
    this.tapOk = false;
    this.fingerOn = false;
  }

  /**
   * 按住才转向：手指先在原地停一会儿（超过长按判定前不动）；一旦像在滑页面（移动超过触摸阈值）就放弃。
   * 单击：长按判定前松手、没滑出阈值。动效关闭时不跟手，只认单击。
   */
  onStageTouch(e: TouchEvent): void {
    if (e.type === TouchType.Down) {
      if (this.pressing || e.touches.length === 0) {
        return;
      }
      const t = e.changedTouches.length > 0 ? e.changedTouches[0] : e.touches[0];
      this.pressing = true;
      this.pressId = t.id;
      this.downX = t.x;
      this.downY = t.y;
      this.tapOk = true;
      this.following = false;
      this.cancelPress();
      this.pressTimer = setTimeout(() => {
        this.pressTimer = -1;
        if (!this.pressing || !this.tapOk) {
          return;
        }
        // 过了长按时间还没松手：不再算单击；动效开着就开始跟手
        this.tapOk = false;
        if (this.scaleNow() > 0) {
          this.following = true;
          this.aim(this.downX, this.downY);
        }
      }, LONG_PRESS_MS);
      return;
    }
    if (!this.pressing) {
      return;
    }
    let pt: TouchObject | null = null;
    for (const t of e.changedTouches) {
      if (t.id === this.pressId) {
        pt = t;
      }
    }
    if (pt === null) {
      for (const t of e.touches) {
        if (t.id === this.pressId) {
          pt = t;
        }
      }
    }
    if (e.type === TouchType.Move) {
      if (pt === null) {
        return;
      }
      if (this.following) {
        this.aim(pt.x, pt.y);
        e.stopPropagation();
        return;
      }
      if (Math.hypot(pt.x - this.downX, pt.y - this.downY) > TOUCH_SLOP_VP) {
        // 像是在滑页面：放弃（不转向、不算单击）
        this.tapOk = false;
        this.cancelPress();
      }
      return;
    }
    if (e.type === TouchType.Up) {
      const tap = this.tapOk && !this.following && pt !== null &&
        Math.hypot(pt.x - this.downX, pt.y - this.downY) <= TOUCH_SLOP_VP;
      const x = pt !== null ? pt.x : 0;
      const y = pt !== null ? pt.y : 0;
      this.endPress();
      if (tap) {
        this.tapAt(x, y);
      }
      return;
    }
    if (e.type === TouchType.Cancel) {
      this.endPress();
    }
  }

  build() {
    Stack() {
      NodeContainer(this.ctrl)
        .width('100%')
        .height('100%')
    }
    .width('100%')
    .height('100%')
    .clip(true)
    .onAreaChange((oldArea: Area, newArea: Area) => {
      this.boxW = newArea.width as number;
      this.boxH = newArea.height as number;
    })
    .onTouch((e: TouchEvent) => {
      this.onStageTouch(e);
    })
    .onVisibleAreaChange([0.0, 1.0], (isVisible: boolean, currentRatio: number) => {
      this.onScreen = isVisible && currentRatio > 0;
      this.updateLoop();
    })
    .accessibilityText('灵境角色立绘，轻点头部或脸颊互动')
    .id(this.stageKey)
  }
}
