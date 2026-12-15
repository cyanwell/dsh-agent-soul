/*
 * 灵境页（照安卓 ui/StageScreen.kt）：上面是舞台（StageSlot：SoulStage + 轻语气泡），下面是遥测卡「灵魂遥测」。
 * - 舞台高度：竖屏按 3:4，不超过可视高度的 60%、不超过 520vp，最少 160vp。
 * - 动效档换算成 motion_scale（Full 1 / Reduced 0.35 / Off 0）；静谧跟着动效档（Off 时 StageMood.setZen(true)）。
 * - 遥测：安卓 StageVm 取 status / 会话数 / 内核版本；鸿蒙 AppStatus 字段少一些，正在跑的回合、待续跑、未读、只读、
 *   体检都从 EngineBus 取（全局状态，不在对话页时也准）。回合开始 / 结束（EngineBus.onTurnStarted / onTurnEnded）时重取一次
 *   会话数和账本行数。情绪读数绑 StageMood.state。
 */
import display from '@ohos.display';
import {
  ActiveTurn,
  DoctorReportInfo,
  Readiness,
  ReadOnlyInfo,
  SessionItem,
  StepLevel,
  TurnEndedEvent,
  describeError
} from '../../engine/EngineApi';
import { lastDoctorReport, onTurnEnded, onTurnStarted, readOnlyState } from '../../engine/EngineBus';
import { getEngine } from '../../engine/EngineHolder';
import { Palette, paletteFor } from '../../common/Theme';
import { mixColor } from '../../view/Widgets';
import { CompanionPolicy, MotionMode } from '../logic/CompanionPolicy';
import { AffectiveState, StageMood, affectiveStateLabelZh } from '../logic/StageMood';
import { StageWhisperState } from '../logic/StageWhisper';
import { persistLowPower, stageMotionMode } from './StageAssets';
import { SoulStage } from './SoulStage';
import { StageWhisperBubble } from './StageWhisperBubble';
import { PersonalitySection } from '../../view/ffi21/Ffi21Views';

/** 灵境页的遥测数据（安卓 StageTelemetry；只取鸿蒙引擎有的）。 */
class StageTelemetry {
  readonly coreVersion: string;
  readonly llm: Readiness;
  readonly ledgerName: string;
  readonly ledgerRows: number;
  readonly sessions: number;
  readonly archived: number;

  constructor(coreVersion: string, llm: Readiness, ledgerName: string, ledgerRows: number, sessions: number,
    archived: number) {
    this.coreVersion = coreVersion;
    this.llm = llm;
    this.ledgerName = ledgerName;
    this.ledgerRows = ledgerRows;
    this.sessions = sessions;
    this.archived = archived;
  }
}

/** 情绪读数的点色：待机灰，思索 / 专注 / 诉说用强调色，欣喜绿，温情印红（鸿蒙调色板没有 sealRed，用 err），待拍板黄。 */
export function stageMoodColor(m: AffectiveState, p: Palette): string {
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
      return p.err;
    case AffectiveState.NeedsApproval:
      return p.warn;
    default:
      return p.textMuted;
  }
}

/** 屏幕宽高（vp）。读不到给一个常见竖屏尺寸。 */
export function screenSizeVp(): number[] {
  try {
    const d = display.getDefaultDisplaySync();
    return [px2vp(d.width), px2vp(d.height)];
  } catch (e) {
    return [360, 780];
  }
}

// 低功耗键（U-05）先登记再让 StageSlot 的 @StorageProp 去绑
persistLowPower();

/**
 * 舞台槽（安卓 StageSlot）：SoulStage + 上方的轻语气泡，点按和情绪指令的轻语都显示在这里。
 * 灵境页和伴随条的「全屏」弹层都用它；同时在台上时用 slotKey / slotStageKey / slotWhisperKey 区分组件 id。
 */
@Component
export struct StageSlot {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** App 回到前台时重读一次动效档（系统设置可能改过）。 */
  @StorageProp('busAppVisible') @Watch('onAppShown') appShown: boolean = true;
  /** 低功耗（U-05，LOW_POWER_KEY）：一变就重读动效档。 */
  @StorageProp('lowPower') @Watch('onAppShown') lowPower: boolean = false;
  @Prop slotKey: string = 'stage_slot';
  @Prop slotStageKey: string = 'soul_stage';
  @Prop slotWhisperKey: string = 'stage_whisper';
  @State motion: MotionMode = MotionMode.Full;
  private whisper: StageWhisperState = new StageWhisperState();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.motion = stageMotionMode(getContext(this));
    // 静谧：动效关闭时情绪导演不发动作、调制全 0（电脑端 affective.rs set_zen_mode）
    StageMood.setZen(this.motion === MotionMode.Off);
  }

  onAppShown(): void {
    if (!this.appShown) {
      return;
    }
    const m = stageMotionMode(getContext(this));
    if (m !== this.motion) {
      this.motion = m;
      StageMood.setZen(m === MotionMode.Off);
    }
  }

  build() {
    Stack({ alignContent: Alignment.Top }) {
      SoulStage({
        motionScale: CompanionPolicy.motionScale(this.motion),
        stageKey: this.slotStageKey,
        onWhisper: (text: string, holdMs: number) => {
          this.whisper.show(text, holdMs);
        }
      })
        .width('100%')
        .height('100%')
      StageWhisperBubble({ whisper: this.whisper, bubbleKey: this.slotWhisperKey })
        .margin({ top: 12, left: 16, right: 16 })
    }
    .width('100%')
    .height('100%')
    .clip(true)
    .borderRadius(this.p.cardRadius)
    .backgroundColor(mixColor(this.p.surface1, this.p.accentPrimary, 0.04))
    .id(this.slotKey)
  }
}

@Component
export struct StagePage {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** EngineHolder.ENGINE_GENERATION_KEY：引擎代数，变了就重取。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') generation: number = 0;
  /** EngineBus 的全局状态（装饰器里写字面值）：正在跑的回合数、待续跑数、未读数、只读级别、最近体检时间。 */
  @StorageProp('busActiveTurns') activeTurns: number = 0;
  @StorageProp('busPendingResolutions') pendingCount: number = 0;
  @StorageProp('busInboxUnread') unread: number = 0;
  @StorageProp('busReadOnlyLevel') roLevel: number = 0;
  @StorageProp('busDoctorAt') doctorAt: string = '';
  @State tel: StageTelemetry | null = null;
  @State err: string = '';
  @State mood: AffectiveState = AffectiveState.Idle;
  @State stageH: number = 400;
  private offMood: () => void = () => {};
  private offStarted: () => void = () => {};
  private offEnded: () => void = () => {};
  private gone: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.mood = StageMood.state.value;
    this.offMood = StageMood.state.subscribe((s: AffectiveState) => {
      this.mood = s;
    });
    this.offStarted = onTurnStarted((t: ActiveTurn) => {
      this.refresh();
    });
    this.offEnded = onTurnEnded((e: TurnEndedEvent) => {
      this.refresh();
    });
    const sz = screenSizeVp();
    this.stageH = Math.max(Math.min((sz[0] - 32) * 4 / 3, sz[1] * 0.6, 520), 160);
    this.refresh();
  }

  aboutToDisappear(): void {
    this.gone = true;
    this.offMood();
    this.offStarted();
    this.offEnded();
  }

  onGeneration(): void {
    this.refresh();
  }

  async refresh(): Promise<void> {
    try {
      const e = getEngine();
      const st = await e.status();
      const list: SessionItem[] = await e.listSessions();
      const ab = await e.about();
      if (this.gone) {
        return;
      }
      let live = 0;
      let archived = 0;
      for (const s of list) {
        if (s.archived) {
          archived += 1;
        } else {
          live += 1;
        }
      }
      this.tel = new StageTelemetry(ab.coreVersion, st.llm, st.ledgerName, st.ledgerRows, live, archived);
    } catch (e) {
      if (!this.gone) {
        this.err = describeError(e as Error);
      }
    }
  }

  modelLine(llm: Readiness): string {
    if (llm.ready) {
      return `${llm.provider} / ${llm.model}`;
    }
    const why = llm.reason !== undefined && llm.reason.length > 0 ? llm.reason : '没配好';
    return `还不能对话：${why}`;
  }

  doctorLine(): string {
    const d = this.doctorNow();
    if (d === null) {
      return '';
    }
    return `ok ${d.counts.ok} / warn ${d.counts.warn} / error ${d.counts.error}（${d.at}）`;
  }

  readOnlyLine(): string {
    const r = this.readOnlyNow();
    return r === null ? '' : `${r.code}：${r.reason}`;
  }

  doctorColor(): string {
    const d = this.doctorNow();
    if (d === null) {
      return this.p.textMuted;
    }
    if (d.overall === StepLevel.Ok) {
      return this.p.ok;
    }
    if (d.overall === StepLevel.Warn) {
      return this.p.warn;
    }
    if (d.overall === StepLevel.Error) {
      return this.p.err;
    }
    return this.p.textMuted;
  }

  doctorNow(): DoctorReportInfo | null {
    // 读一下体检时间：它变了才会重画到这里
    return this.doctorAt.length >= 0 ? lastDoctorReport() : null;
  }

  readOnlyNow(): ReadOnlyInfo | null {
    return this.roLevel >= 0 ? readOnlyState() : null;
  }

  @Builder
  reading(label: string, value: string, color: string) {
    Row({ space: 8 }) {
      Circle()
        .width(8)
        .height(8)
        .fill(color)
      Text(label)
        .fontSize(12)
        .fontColor(this.p.textSecondary)
        .layoutWeight(38)
      Text(value)
        .fontSize(14)
        .fontColor(this.p.textPrimary)
        .layoutWeight(62)
    }
    .width('100%')
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  telemetry(t: StageTelemetry) {
    Column({ space: 8 }) {
      Text('灵魂遥测')
        .fontSize(15)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      this.reading('Core', `在线 · v${t.coreVersion}`, this.p.ok)
      this.reading('模型', this.modelLine(t.llm), t.llm.ready ? this.p.ok : this.p.warn)
      this.reading('情绪', affectiveStateLabelZh(this.mood), stageMoodColor(this.mood, this.p))
      this.reading('会话', `${t.sessions} 个活动` + (t.archived > 0 ? ` · ${t.archived} 个归档` : ''), this.p.accentSecondary)
      this.reading('正在跑的回合', `${this.activeTurns}` + (this.pendingCount > 0 ? ` · 待续跑 ${this.pendingCount}` : ''),
        this.activeTurns > 0 ? this.p.ok : this.p.textMuted)
      this.reading(t.ledgerName, `${t.ledgerRows} 行`, this.p.accentSecondary)
      this.reading('收件箱', this.unread > 0 ? `${this.unread} 条未读` : '没有未读', this.unread > 0 ? this.p.warn : this.p.textMuted)
      if (this.doctorNow() !== null) {
        this.reading('体检', this.doctorLine(), this.doctorColor())
      }
      if (this.readOnlyNow() !== null) {
        this.reading('只读', this.readOnlyLine(), this.p.err)
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding({ left: 14, right: 12, top: 12, bottom: 12 })
    .backgroundColor(this.p.surface1)
    .border({
      width: { left: 3 },
      color: { left: this.readOnlyNow() !== null ? this.p.err : this.p.accentPrimary },
      radius: this.p.cardRadius
    })
    .id('stage_telemetry')
  }

  build() {
    Scroll() {
      Column({ space: 12 }) {
        StageSlot()
          .width('100%')
          .height(this.stageH)
        if (this.err.length > 0) {
          Row({ space: 8 }) {
            Text(this.err)
              .fontSize(13)
              .fontColor(this.p.err)
              .layoutWeight(1)
            Button('知道了')
              .fontSize(13)
              .height(28)
              .backgroundColor(this.p.surface2)
              .fontColor(this.p.textPrimary)
              .onClick(() => {
                this.err = '';
              })
          }
          .width('100%')
          .id('stage_error')
        }
        if (this.tel !== null) {
          this.telemetry(this.tel as StageTelemetry)
        }
        // 性格（FFI 21 §1.21 B）：气质预设和当前情绪，打开时拉一次
        PersonalitySection()
      }
      .padding(16)
      .width('100%')
    }
    .width('100%')
    .height('100%')
    .align(Alignment.Top)
    .backgroundColor(this.p.surface0)
    .id('stage_page')
  }
}
