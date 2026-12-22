/*
 * 对话页伴随灵境（D17，照安卓 ui/stage/CompanionStage.kt）：对话页消息列表上方的一条，收起 / 展开 / 全屏三种形态。
 *
 * - 收起（默认）：一行 48vp。左边圆形头像（立绘上部的头脸，静态）、当前情绪、最近一句轻语（单行省略，6～8 秒后淡出），
 *   右边「展开」「全屏」。点这一行的空白处也是展开。
 * - 展开：小舞台，高约 200vp、不超过屏高 30%，画紧凑模式的 SoulStage（推镜到上半身）。情绪徽章在左上，「收起」「全屏」在右上，
 *   轻语在底部，播报（Speaking）时顶上有一道光丝。小舞台上点按出的轻语也进底部这条；导演指令的轻语由伴随条自己收。
 * - 全屏：底部弹层（bindSheet）里放完整的舞台槽 StageSlot（自带轻语气泡和点按互动），「收起」或下滑关掉；
 *   弹层开着时这一行不冒导演的轻语（由弹层里的气泡说，免得同一句出现两次），后面的小舞台停在静止姿态。
 * - 朗读时不冒轻语（电脑端导演轻语、回复轻语只在没有语音播放时显示）。
 * - 键盘：弹出后剩下的高度不够时整条先藏起来；够的话展开态临时收成一行（偏好不改）。收起态点「展开」会先收键盘。
 * - 开关：「设置 → 外观 → 对话页显示伴随灵境」（StagePrefs，CompanionSettingCard），关掉时这里什么都不画。
 *
 * 和安卓不一样：展开 / 收起不做高度动画（直接切换）；图标用几块描边拼出来（不引图标资源）。
 * 组件 id：整条 companion_stage，展开 / 收起按钮 companion_expand，全屏按钮 companion_fullscreen，弹层的收起 companion_close；
 * 另有 companion_avatar、companion_mood、companion_whisper、companion_expanded、companion_soul_stage、companion_sheet；
 * 外观开关卡 companion_setting_card、开关 appearance_companion。
 */
import image from '@ohos.multimedia.image';
import window from '@ohos.window';
import { Palette, paletteFor } from '../../common/Theme';
import { mixColor } from '../../view/Widgets';
import { CompanionForm, CompanionPolicy, CompanionWhisper, MotionMode } from '../logic/CompanionPolicy';
import { StagePrefs, persistStagePrefs } from '../logic/StagePrefs';
import { AffectiveState, StageCue, StageMood, affectiveStateLabelZh } from '../logic/StageMood';
import { SoulStage } from '../view/SoulStage';
import { StageSlot, screenSizeVp } from '../view/StagePage';
import {
  LOW_POWER_KEY,
  loadStageAvatar,
  persistLowPower,
  stageAvatarAssetFor,
  stageAvatarPeek,
  stageMotionMode
} from '../view/StageAssets';
import { motionTweenMs, withAlpha } from '../view/StageWhisperBubble';

const AVATAR_VP: number = 36;
/** 播报脉冲半个周期（毫秒）：安卓 motionPulse(5.2f)，约 1.2 秒一呼一吸。 */
const PULSE_HALF_MS: number = 600;

// 先登记两个偏好键再让下面的 @StorageLink 去绑（PersistentStorage 要先于第一次读）
persistStagePrefs();
persistLowPower();

/** 情绪的点缀色（徽章、头像描边）。鸿蒙调色板没有 accentWarm，用 warn 和 err 各半。 */
export function companionTint(m: AffectiveState, p: Palette): string {
  switch (m) {
    case AffectiveState.Idle:
      return p.textMuted;
    case AffectiveState.Reasoning:
      return p.accentSecondary;
    case AffectiveState.ToolWorking:
      return p.info;
    case AffectiveState.Speaking:
      return p.accentPrimary;
    case AffectiveState.Success:
      return p.ok;
    case AffectiveState.Affection:
      return mixColor(p.warn, p.err, 0.5);
    case AffectiveState.NeedsApproval:
      return p.warn;
    default:
      return p.textMuted;
  }
}

@Component
export struct CompanionStage {
  @StorageProp('isDark') @Watch('onThemeChange') isDark: boolean = false;
  @StorageProp('themeId') @Watch('onThemeChange') themeId: string = '';
  /** StagePrefs 的两个键（装饰器里写字面值）。 */
  @StorageLink('companion_in_chat') inChat: boolean = true;
  @StorageLink('companion_expanded') expandedPref: boolean = false;
  /** App 回到前台时重读动效档。 */
  @StorageProp('busAppVisible') @Watch('onAppShown') appShown: boolean = true;
  /** 低功耗（U-05，LOW_POWER_KEY）：一变就重读动效档。 */
  @StorageProp('lowPower') @Watch('onAppShown') lowPower: boolean = false;
  @State mood: AffectiveState = AffectiveState.Idle;
  @State motion: MotionMode = MotionMode.Full;
  @State imeVp: number = 0;
  @State screenWVp: number = 360;
  @State screenHVp: number = 780;
  @State full: boolean = false;
  @State whisperText: string = '';
  @State whisperAlpha: number = 0;
  @State avatar: image.PixelMap | null = null;
  @State pulse: number = 0;
  private curWhisper: CompanionWhisper | null = null;
  private whisperTimer: number = -1;
  private tapSeq: number = -1;
  private avatarAsset: string = '';
  private pulsing: boolean = false;
  private gone: boolean = false;
  private win: window.Window | null = null;
  private imeCb: ((h: number) => void) | null = null;
  private offCue: () => void = () => {};
  private offState: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.motion = stageMotionMode(getContext(this));
    // 静谧跟着动效档走（同灵境页 StageSlot）：对话页是导演最忙的地方，不能等进了灵境页才同步
    StageMood.setZen(this.motion === MotionMode.Off);
    this.mood = StageMood.state.value;
    this.offState = StageMood.state.subscribe((s: AffectiveState) => {
      this.mood = s;
      this.updatePulse();
    });
    this.offCue = StageMood.cues.subscribe((c: StageCue) => {
      this.onCue(c);
    });
    const sz = screenSizeVp();
    this.screenWVp = sz[0];
    this.screenHVp = sz[1];
    this.watchKeyboard();
    this.loadAvatar();
    this.updatePulse();
  }

  aboutToDisappear(): void {
    this.gone = true;
    this.offCue();
    this.offState();
    if (this.whisperTimer >= 0) {
      clearTimeout(this.whisperTimer);
      this.whisperTimer = -1;
    }
    const w = this.win;
    const cb = this.imeCb;
    this.win = null;
    this.imeCb = null;
    if (w !== null && cb !== null) {
      try {
        w.off('keyboardHeightChange', cb);
      } catch (e) {
        console.warn(`AgentSoul 伴随条退订键盘高度出错：${(e as Error).message}`);
      }
    }
  }

  onThemeChange(): void {
    this.loadAvatar();
  }

  onAppShown(): void {
    if (!this.appShown) {
      return;
    }
    const m = stageMotionMode(getContext(this));
    if (m !== this.motion) {
      this.motion = m;
      StageMood.setZen(m === MotionMode.Off);
      this.updatePulse();
    }
  }

  watchKeyboard(): void {
    window.getLastWindow(getContext(this)).then((w: window.Window) => {
      if (this.gone) {
        return;
      }
      const cb = (h: number): void => {
        this.imeVp = px2vp(h);
      };
      try {
        w.on('keyboardHeightChange', cb);
        this.win = w;
        this.imeCb = cb;
      } catch (e) {
        console.warn(`AgentSoul 伴随条订阅键盘高度出错：${(e as Error).message}`);
      }
    }).catch((e: Error) => {
      console.warn(`AgentSoul 伴随条拿不到窗口：${e.message}`);
    });
  }

  loadAvatar(): void {
    // 鲸歌主题台上（电脑端）是 MicroRig 的主立绘，头像从同一张画里裁（见 stageAvatarAssetFor）
    const asset = stageAvatarAssetFor(this.p.id);
    if (asset === this.avatarAsset) {
      return;
    }
    this.avatarAsset = asset;
    // 先看缓存，切页回来不闪
    const hit = stageAvatarPeek(asset);
    if (hit !== null) {
      this.avatar = hit;
      return;
    }
    loadStageAvatar(getContext(this), asset).then((pm: image.PixelMap | null) => {
      if (!this.gone && this.avatarAsset === asset) {
        this.avatar = pm;
      }
    });
  }

  formNow(): CompanionForm {
    return CompanionPolicy.form(this.expandedPref, this.imeVp, this.screenHVp);
  }

  /** 开关开着、此刻不是 Hidden。 */
  shownNow(): boolean {
    return this.inChat && this.formNow() !== CompanionForm.Hidden;
  }

  canExpand(): boolean {
    return CompanionPolicy.canExpand(this.screenHVp);
  }

  onToggle(): void {
    if (this.formNow() === CompanionForm.Expanded) {
      StagePrefs.get().setCompanionExpanded(false);
      return;
    }
    // 键盘开着时点「展开」：先收键盘（键盘收下去以后小舞台才放得下）
    if (this.imeVp > 0.5) {
      try {
        this.getUIContext().getFocusController().clearFocus();
      } catch (e) {
        console.warn(`AgentSoul 伴随条收键盘出错：${(e as Error).message}`);
      }
    }
    StagePrefs.get().setCompanionExpanded(true);
  }

  openFull(): void {
    this.full = true;
    // 打开全屏时把这一行正在显示的收掉，关上以后也不再冒出旧的那句
    this.hideWhisper(0);
  }

  // —— 轻语 ——

  onCue(cue: StageCue): void {
    // 朗读时不冒；全屏弹层开着时由弹层里的气泡说，这一行不重复同一句
    if (StageMood.ttsSpeaking.value || this.full) {
      return;
    }
    const next = CompanionPolicy.nextWhisper(this.curWhisper, cue);
    if (next !== null && next !== this.curWhisper) {
      this.showWhisper(next);
    }
  }

  /** 展开的小舞台上点按出的轻语：seq 用负数，和导演指令的 seq 错开。 */
  onTapWhisper(text: string): void {
    const w = CompanionPolicy.tapWhisper(this.tapSeq, text);
    this.tapSeq -= 1;
    if (w !== null) {
      this.showWhisper(w);
    }
  }

  /** 每句单独计时，新的一句顶掉旧的：淡入 160ms，停 whisperHoldMs，淡出 400ms（Reduced 90ms、Off 瞬时）。 */
  showWhisper(w: CompanionWhisper): void {
    this.curWhisper = w;
    this.whisperText = w.text;
    if (this.whisperTimer >= 0) {
      clearTimeout(this.whisperTimer);
    }
    animateTo({ duration: motionTweenMs(this.motion, 160) }, () => {
      this.whisperAlpha = 1;
    });
    this.whisperTimer = setTimeout(() => {
      this.whisperTimer = -1;
      this.hideWhisper(motionTweenMs(this.motion, CompanionPolicy.WHISPER_FADE_MS));
    }, CompanionPolicy.whisperHoldMs(w.text));
  }

  hideWhisper(ms: number): void {
    if (this.whisperTimer >= 0) {
      clearTimeout(this.whisperTimer);
      this.whisperTimer = -1;
    }
    animateTo({ duration: ms }, () => {
      this.whisperAlpha = 0;
    });
  }

  // —— 播报脉冲（头像描边呼吸、光丝） ——

  updatePulse(): void {
    const want = this.mood === AffectiveState.Speaking && this.motion !== MotionMode.Off;
    if (want && !this.pulsing) {
      this.pulsing = true;
      animateTo({ duration: 0 }, () => {
        this.pulse = 0;
      });
      animateTo({ duration: PULSE_HALF_MS, curve: Curve.EaseInOut, iterations: -1, playMode: PlayMode.Alternate }, () => {
        this.pulse = 1;
      });
    } else if (!want && this.pulsing) {
      this.pulsing = false;
      animateTo({ duration: 0 }, () => {
        this.pulse = this.motion === MotionMode.Off ? 1 : 0;
      });
    } else if (!want) {
      this.pulse = this.motion === MotionMode.Off ? 1 : 0;
    }
  }

  // —— 小部件 ——

  @Builder
  avatarView() {
    Stack() {
      Column() {
        if (this.avatar !== null) {
          Image(this.avatar as image.PixelMap)
            .width('100%')
            .height('100%')
            .objectFit(ImageFit.Cover)
            .accessibilityText('灵境角色头像')
        }
      }
      .width('100%')
      .height('100%')
      .borderRadius(AVATAR_VP / 2)
      .clip(true)
      .backgroundColor(this.p.surface2)
      // 描边是情绪色，播报时描边跟着呼吸
      Column()
        .width('100%')
        .height('100%')
        .borderRadius(AVATAR_VP / 2)
        .border({
          width: this.mood === AffectiveState.Speaking ? 1.6 : 1.2,
          color: withAlpha(companionTint(this.mood, this.p),
            this.mood === AffectiveState.Speaking ? 0.45 + 0.55 * this.pulse : 0.55),
          radius: AVATAR_VP / 2
        })
    }
    .width(AVATAR_VP)
    .height(AVATAR_VP)
    .id('companion_avatar')
  }

  /** 当前情绪的徽章；glass 为 true 时垫一层玻璃底（叠在立绘上也看得清）。 */
  @Builder
  moodBadge(glass: boolean, badgeId: string) {
    Text(affectiveStateLabelZh(this.mood))
      .fontSize(11)
      .fontColor(companionTint(this.mood, this.p))
      .padding({ left: 8, right: 8, top: 2, bottom: 2 })
      .borderRadius(8)
      .backgroundColor(glass ? withAlpha(this.p.surface1, 0.82) : withAlpha(companionTint(this.mood, this.p), 0.14))
      .id(badgeId)
  }

  /** 轻语：到了淡入，停一会儿淡出（淡出时还显示原来的字）。pill 为 true 时是叠在立绘上的玻璃条。 */
  @Builder
  whisperView(maxLines: number, pill: boolean) {
    if (this.whisperText.length > 0) {
      Text(this.whisperText)
        .fontSize(12)
        .fontColor(this.p.textPrimary)
        .maxLines(maxLines)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .constraintSize({ maxWidth: pill ? 520 : '100%' })
        .padding({ left: pill ? 12 : 0, right: pill ? 12 : 0, top: pill ? 6 : 0, bottom: pill ? 6 : 0 })
        .backgroundColor(pill ? withAlpha(this.p.surface1, 0.86) : '#00000000')
        .border({ width: pill ? 1 : 0, color: this.p.hairline, radius: pill ? 12 : 0 })
        .opacity(this.whisperAlpha)
        .hitTestBehavior(HitTestMode.None)
        .id('companion_whisper')
    }
  }

  /** 「展开」箭头：一个转了 45° 的直角（flipped 时朝上，表示收起）。 */
  @Builder
  chevronIcon(color: string, flipped: boolean) {
    Column()
      .width(9)
      .height(9)
      .border({ width: { right: 2, bottom: 2 }, color: color })
      .rotate({ angle: flipped ? 225 : 45 })
      .margin({ top: flipped ? 4 : -4 })
  }

  /** 「全屏」图标：四角向外（四个小直角）。 */
  @Builder
  fullscreenIcon(color: string) {
    Stack() {
      Column().width(6).height(6).border({ width: { left: 2, top: 2 }, color: color })
        .position({ x: 0, y: 0 })
      Column().width(6).height(6).border({ width: { right: 2, top: 2 }, color: color })
        .position({ x: 10, y: 0 })
      Column().width(6).height(6).border({ width: { left: 2, bottom: 2 }, color: color })
        .position({ x: 0, y: 10 })
      Column().width(6).height(6).border({ width: { right: 2, bottom: 2 }, color: color })
        .position({ x: 10, y: 10 })
    }
    .width(16)
    .height(16)
  }

  /** 伴随条上的小图标按钮（48vp 触控区，34vp 底）。glass 为 true 时垫圆形玻璃底。 */
  @Builder
  iconButton(kind: string, label: string, btnId: string, enabledNow: boolean, glass: boolean, flipped: boolean) {
    Stack() {
      Stack() {
        if (kind === 'chevron') {
          this.chevronIcon(enabledNow ? this.p.textSecondary : withAlpha(this.p.textMuted, 0.5), flipped)
        } else {
          this.fullscreenIcon(enabledNow ? this.p.textSecondary : withAlpha(this.p.textMuted, 0.5))
        }
      }
      .width(34)
      .height(34)
      .borderRadius(17)
      .backgroundColor(glass ? withAlpha(this.p.surface1, 0.78) : '#00000000')
    }
    .width(48)
    .height(48)
    .enabled(enabledNow)
    .accessibilityText(label)
    .onClick(() => {
      if (kind === 'chevron') {
        this.onToggle();
      } else {
        this.openFull();
      }
    })
    .id(btnId)
  }

  /** 播报光丝：舞台顶上居中一道 2.2 高的强调色细条，宽度在 45%～80% 之间呼吸，透明度跟着变。 */
  @Builder
  speakingStrip() {
    Row() {
      Row()
        .width('80%')
        .height(2.2)
        .borderRadius(1)
        .backgroundColor(this.p.accentPrimary)
        .opacity((155 + 95 * this.pulse) / 255)
        .scale({ x: (0.45 + 0.35 * this.pulse) / 0.8, y: 1 })
    }
    .width('100%')
    .height(4)
    .justifyContent(FlexAlign.Center)
    .hitTestBehavior(HitTestMode.None)
  }

  @Builder
  collapsedView() {
    Row({ space: 8 }) {
      this.avatarView()
      this.moodBadge(false, 'companion_mood')
      Column() {
        this.whisperView(1, false)
      }
      .layoutWeight(1)
      .alignItems(HorizontalAlign.Start)
      this.iconButton('chevron', '展开灵境', 'companion_expand', this.canExpand(), false, false)
      this.iconButton('fullscreen', '全屏灵境', 'companion_fullscreen', true, false, false)
    }
    .width('100%')
    .height(CompanionPolicy.COLLAPSED_HEIGHT_DP)
    .padding({ left: 8 })
    .alignItems(VerticalAlign.Center)
    .onClick(() => {
      if (this.canExpand()) {
        this.onToggle();
      }
    })
  }

  @Builder
  expandedView() {
    Stack({ alignContent: Alignment.TopStart }) {
      // 点按出的轻语进底部那条（导演指令的轻语伴随条自己收，舞台这里不再往外交，免得重复）；
      // 全屏弹层盖着时，后面这个小舞台停在静止姿态
      SoulStage({
        compact: true,
        motionScale: this.full ? 0 : CompanionPolicy.motionScale(this.motion),
        cueWhispers: false,
        stageKey: 'companion_soul_stage',
        onWhisper: (text: string, holdMs: number) => {
          this.onTapWhisper(text);
        }
      })
        .width('100%')
        .height('100%')
      if (this.mood === AffectiveState.Speaking) {
        this.speakingStrip()
      }
      Row() {
        this.moodBadge(true, 'companion_mood')
      }
      .margin(8)
      Row() {
        this.iconButton('chevron', '收起灵境', 'companion_expand', true, true, true)
        this.iconButton('fullscreen', '全屏灵境', 'companion_fullscreen', true, true, false)
      }
      .position({ right: 0, top: 0 })
      Row() {
        this.whisperView(2, true)
      }
      .width('100%')
      .justifyContent(FlexAlign.Center)
      .padding({ left: 12, right: 12, bottom: 8 })
      .position({ left: 0, bottom: 0 })
      .hitTestBehavior(HitTestMode.Transparent)
    }
    .width('100%')
    .height(CompanionPolicy.expandedHeightDp(this.screenHVp))
    .id('companion_expanded')
  }

  /** 全屏：底部弹层里放完整的灵境舞台（StageSlot）。 */
  @Builder
  sheetView() {
    Column({ space: 12 }) {
      Row({ space: 8 }) {
        Text('灵境')
          .fontSize(18)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
        this.moodBadge(false, 'companion_sheet_mood')
        Blank()
        Button('收起')
          .fontSize(14)
          .height(32)
          .backgroundColor(this.p.surface2)
          .fontColor(this.p.textPrimary)
          .onClick(() => {
            this.full = false;
          })
          .id('companion_close')
      }
      .width('100%')
      StageSlot({
        slotKey: 'companion_sheet_slot',
        slotStageKey: 'companion_sheet_stage',
        slotWhisperKey: 'companion_sheet_whisper'
      })
        .width('100%')
        .height(CompanionPolicy.sheetStageHeightDp(this.screenWVp, this.screenHVp))
    }
    .width('100%')
    .padding({ left: 16, right: 16, top: 8, bottom: 16 })
    .backgroundColor(this.p.surface1)
    .id('companion_sheet')
  }

  build() {
    Column() {
      if (this.shownNow()) {
        Column() {
          if (this.formNow() === CompanionForm.Expanded) {
            this.expandedView()
          } else {
            this.collapsedView()
          }
        }
        .width('100%')
        .clip(true)
        .borderRadius(this.p.cardRadius)
        .backgroundColor(mixColor(this.p.surface1, this.p.accentPrimary, 0.04))
        .border({ width: 1, color: this.p.hairline, radius: this.p.cardRadius })
        .id('companion_stage')
      }
    }
    .width('100%')
    .padding({ left: this.shownNow() ? 12 : 0, right: this.shownNow() ? 12 : 0, top: this.shownNow() ? 4 : 0, bottom: this.shownNow() ? 4 : 0 })
    .bindSheet(this.full, this.sheetView(), {
      height: SheetSize.FIT_CONTENT,
      dragBar: true,
      backgroundColor: this.p.surface1,
      onDisappear: () => {
        this.full = false;
      }
    })
  }
}

/**
 * 外观页里的开关「对话页显示伴随灵境」（默认开）。写成一个组件放在这里，设置页只加一行调用。
 */
@Component
export struct CompanionSettingCard {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @StorageLink('companion_in_chat') inChat: boolean = true;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  build() {
    Column({ space: 6 }) {
      Row({ space: 8 }) {
        Text('对话页显示伴随灵境')
          .fontSize(15)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
        Toggle({ type: ToggleType.Switch, isOn: this.inChat })
          .selectedColor(this.p.accentPrimary)
          .onChange((on: boolean) => {
            StagePrefs.get().setCompanionInChat(on);
          })
          .id('appearance_companion')
      }
      .width('100%')
      Text('对话页消息上方的一条：立绘头像、当前情绪、最近一句轻语；能展开成小舞台，或点「全屏」看完整灵境。关掉只影响对话页，灵境页照常。')
        .fontSize(12)
        .fontColor(this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('companion_setting_card')
  }
}

/**
 * 外观页里的开关「低功耗」（U-05，默认关）：灵境和伴随条按动效「关闭」处理、静止不刷新。
 * 和伴随灵境开关放在一起，设置页只加一行调用。
 */
@Component
export struct LowPowerSettingCard {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @StorageLink('lowPower') lowPower: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  build() {
    Column({ space: 6 }) {
      Row({ space: 8 }) {
        Text('低功耗')
          .fontSize(15)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
        Toggle({ type: ToggleType.Switch, isOn: this.lowPower })
          .selectedColor(this.p.accentPrimary)
          .onChange((on: boolean) => {
            AppStorage.setOrCreate<boolean>(LOW_POWER_KEY, on);
          })
          .id('appearance_low_power')
      }
      .width('100%')
      Text('打开后灵境和伴随条停在静止姿态、不再呼吸和刷新，省电也更安静。原来的动效设置照旧保存，关掉低功耗就回到原来的样子。')
        .fontSize(12)
        .fontColor(this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('low_power_setting_card')
  }
}
