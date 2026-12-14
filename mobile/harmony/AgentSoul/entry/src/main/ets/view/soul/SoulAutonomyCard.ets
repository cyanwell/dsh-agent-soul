// 设置 → 灵魂机制 →「自主思考」卡（G11，照安卓 Settings.kt SoulMechanismsScreen 的自主那张卡；状态见契约 §1.17 F autonomyStatus）。
// - 开关 autonomy_switch、静默多少分钟算人不在、每天最多几次、安静时段（如 22-7，留空不设）；整份保存（setAutonomy）。
// - 保存后调 HeartbeatTimer 的 startHeartbeatTimer() 重排定时（同安卓「改完要调 WorkScheduler.schedule」），再重取设置（引擎会夹范围）。
// - 现在会不会主动找你：autonomyStatus() 的判定码转成人话（不认识的码照原样显示 reason）、今天跑了几次 / 预算、最近一次尝试和成功的时间。
// 引擎代数（engineGeneration）变了就整卡重取。
import promptAction from '@ohos.promptAction';
import {
  AutonomyConfig,
  AutonomyStatusInfo,
  EngineApi,
  QuietHoursInfo,
  copyAutonomyConfig,
  defaultAutonomyConfig,
  describeError
} from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';
import { shortTime } from '../../common/Logic';
import { Palette, paletteFor } from '../../common/Theme';
import { lastTimerAutonomyAt, startHeartbeatTimer } from '../../common/platform/HeartbeatTimer';
import { autonomyDecisionLabel, isoShort } from './SoulFormat';

const EMPTY_STATUS: AutonomyStatusInfo = { enabled: false, decision: '', reason: '', runsToday: 0, dailyBudget: 0 };

/** 安静时段的写法：「22-7」，也认「22~7」「22到7」。 */
const QUIET_RE: RegExp = /^\s*(\d{1,2})\s*[-~～到至]\s*(\d{1,2})\s*$/;

function quietToText(q: QuietHoursInfo | undefined): string {
  return q !== undefined ? `${q.start}-${q.end}` : '';
}

/** 安静时段写得对不对（留空 = 不设，也算对）。 */
function quietValid(raw: string): boolean {
  if (raw.trim().length === 0) {
    return true;
  }
  const m = raw.match(QUIET_RE);
  if (m === null) {
    return false;
  }
  const a = Number(m[1]);
  const b = Number(m[2]);
  return a >= 0 && a <= 23 && b >= 0 && b <= 23;
}

/** 安静时段；留空或写错是 undefined（先用 quietValid 查过）。 */
function parseQuiet(raw: string): QuietHoursInfo | undefined {
  const m = raw.match(QUIET_RE);
  if (m === null) {
    return undefined;
  }
  const q: QuietHoursInfo = { start: Number(m[1]), end: Number(m[2]) };
  return q;
}

/** 正整数；写错返回 -1。 */
function parseCount(raw: string): number {
  const s = raw.trim();
  if (!/^\d{1,6}$/.test(s)) {
    return -1;
  }
  return Number(s);
}

@Component
export struct SoulAutonomyCard {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** EngineHolder.ENGINE_GENERATION_KEY：引擎代数，变了就整卡重取。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') generation: number = 0;
  /** 保存成功后通知外面（灵魂机制页重取心跳策略）。 */
  onSaved: () => void = () => {};
  @State loaded: boolean = false;
  @State saved: AutonomyConfig = defaultAutonomyConfig();
  /** 编辑中的值（保存前不生效）。 */
  @State autonomyOn: boolean = false;  // 不能叫 enabled：会和组件通用属性 .enabled() 撞名
  @State idleText: string = '';
  @State maxRunsText: string = '';
  @State quietText: string = '';
  @State status: AutonomyStatusInfo = EMPTY_STATUS;
  @State hasStatus: boolean = false;
  @State saving: boolean = false;
  @State error: string = '';
  @State notice: string = '';
  @State lastAuto: number = 0;
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.load();
  }

  onGeneration(): void {
    this.notice = '';
    this.error = '';
    this.load();
  }

  async load(): Promise<void> {
    this.lastAuto = lastTimerAutonomyAt();
    try {
      this.applySaved(await this.engine.autonomySettings());
      this.loaded = true;
    } catch (e) {
      this.error = describeError(e as Error);
    }
    await this.loadStatus();
  }

  applySaved(a: AutonomyConfig): void {
    this.saved = a;
    this.autonomyOn = a.enabled;
    this.idleText = `${a.idleThresholdMinutes}`;
    this.maxRunsText = `${a.maxRunsPerDay}`;
    this.quietText = quietToText(a.quietHours);
  }

  async loadStatus(): Promise<void> {
    try {
      this.status = await this.engine.autonomyStatus();
      this.hasStatus = true;
    } catch (e) {
      console.warn(`AgentSoul 取自主状态出错：${(e as Error).message}`);
    }
  }

  async save(): Promise<void> {
    const idle = parseCount(this.idleText);
    if (idle < 1) {
      this.error = '「静默多少分钟算人不在」要填 1 到 1440 的整数';
      return;
    }
    const runs = parseCount(this.maxRunsText);
    if (runs < 1) {
      this.error = '「每天最多自己动几次」要填 1 到 96 的整数';
      return;
    }
    if (!quietValid(this.quietText)) {
      this.error = '安静时段写成「22-7」这样（0–23 点，前面比后面大表示跨午夜）；不设就留空';
      return;
    }
    const c = copyAutonomyConfig(this.saved);
    c.enabled = this.autonomyOn;
    c.idleThresholdMinutes = idle;
    c.maxRunsPerDay = runs;
    c.quietHours = parseQuiet(this.quietText);
    this.saving = true;
    this.error = '';
    this.notice = '';
    try {
      await this.engine.setAutonomy(c);
      // 改完重排定时（自主开没开、间隔多少都可能变了）
      startHeartbeatTimer();
      promptAction.showToast({ message: c.enabled ? '自主已打开' : '自主已关闭' });
      // 引擎会把范围夹一下：以它存下的为准
      this.applySaved(await this.engine.autonomySettings());
      this.notice = this.saved.enabled ?
        `自主已打开：App 开着时定时看一眼，你静默 ${this.saved.idleThresholdMinutes} 分钟以上才动；动不动由引擎判` : '自主已关闭';
      this.onSaved();
    } catch (e) {
      this.error = describeError(e as Error);
    }
    this.saving = false;
    await this.loadStatus();
  }

  /** 判定码的人话；不认识的码照原样显示 reason（reason 也空就显示码本身）。 */
  decisionText(): string {
    const label = autonomyDecisionLabel(this.status.decision);
    if (label.length > 0) {
      return label;
    }
    return this.status.reason.length > 0 ? this.status.reason : this.status.decision;
  }

  /** 认得的码再补一句引擎给的原因（和人话一样就不重复）。 */
  decisionDetail(): string {
    const label = autonomyDecisionLabel(this.status.decision);
    if (label.length === 0 || this.status.reason.length === 0 || this.status.reason === label) {
      return '';
    }
    return this.status.reason;
  }

  decisionColor(): string {
    const d = this.status.decision;
    if (d === 'READY') {
      return this.p.ok;
    }
    if (d === 'NO_CHANNEL' || d === 'NO_TARGET' || d === 'NO_ACTIVITY' || d === 'READ_ONLY' || d === 'BACKOFF') {
      return this.p.warn;
    }
    return this.p.textPrimary;
  }

  /** 三个输入框的标题（0 静默分钟 / 1 每天次数 / 2 安静时段）。现取：@Builder 参数按值传，会变的东西不走参数。 */
  inputLabel(which: number): string {
    if (which === 0) {
      return `静默多少分钟算人不在（1～1440；回到 App 后另有 ${this.saved.warmupMinutes} 分钟预热）`;
    }
    if (which === 1) {
      return '每天最多自己动几次（1～96）';
    }
    return '安静时段，如 22-7（留空不设）';
  }

  inputText(which: number): string {
    if (which === 0) {
      return this.idleText;
    }
    if (which === 1) {
      return this.maxRunsText;
    }
    return this.quietText;
  }

  @Builder
  inputRow(which: number, placeholder: string, id: string) {
    Column({ space: 4 }) {
      Text(this.inputLabel(which))
        .fontSize(12)
        .fontColor(this.p.textMuted)
      TextInput({ text: this.inputText(which), placeholder: placeholder })
        .type(which === 2 ? InputType.Normal : InputType.Number)
        .maxLength(which === 2 ? 8 : 4)
        .onChange((v: string) => {
          if (which === 0) {
            this.idleText = v;
          } else if (which === 1) {
            this.maxRunsText = v;
          } else {
            this.quietText = v;
          }
        })
        .id(id)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
  }

  build() {
    Column({ space: 8 }) {
      Text('自主思考（后台定时，默认关闭）')
        .fontSize(15)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      if (!this.loaded) {
        if (this.error.length === 0) {
          LoadingProgress()
            .width(24)
            .height(24)
        }
      } else {
        Row({ space: 8 }) {
          Column({ space: 2 }) {
            Text('打开')
              .fontSize(14)
              .fontColor(this.p.textPrimary)
            Text('人不在时，它可以自己想一想、主动给你发一条。动不动、什么时候动，都由引擎判。')
              .fontSize(12)
              .fontColor(this.p.textMuted)
          }
          .alignItems(HorizontalAlign.Start)
          .layoutWeight(1)
          Toggle({ type: ToggleType.Switch, isOn: this.autonomyOn })
            .enabled(!this.saving)
            .onChange((v: boolean) => {
              this.autonomyOn = v;
            })
            .id('autonomy_switch')
        }
        .width('100%')
        this.inputRow(0, '15', 'autonomy_idle')
        this.inputRow(1, '8', 'autonomy_max_runs')
        this.inputRow(2, '22-7', 'autonomy_quiet')
        Button(this.saving ? '正在保存…' : '保存')
          .fontSize(14)
          .height(36)
          .backgroundColor(this.p.accentPrimary)
          .fontColor(this.p.onAccent)
          .enabled(!this.saving)
          .onClick(() => {
            this.save();
          })
          .id('autonomy_save')
      }
      if (this.notice.length > 0) {
        Text(this.notice)
          .fontSize(12)
          .fontColor(this.p.ok)
          .id('autonomy_notice')
      }
      if (this.error.length > 0) {
        Row({ space: 8 }) {
          Text(this.error)
            .fontSize(13)
            .fontColor(this.p.err)
            .layoutWeight(1)
            .id('autonomy_error')
          Button('知道了')
            .fontSize(13)
            .height(28)
            .backgroundColor(this.p.surface2)
            .fontColor(this.p.textPrimary)
            .onClick(() => {
              this.error = '';
            })
        }
        .width('100%')
      }
      if (this.hasStatus) {
        Column({ space: 3 }) {
          Divider()
            .color(this.p.hairline)
          Text(`现在：${this.decisionText()}`)
            .fontSize(13)
            .fontColor(this.decisionColor())
            .id('autonomy_status')
          if (this.decisionDetail().length > 0) {
            Text(this.decisionDetail())
              .fontSize(12)
              .fontColor(this.p.textSecondary)
          }
          Text(`今天自己动了 ${this.status.runsToday} 次 / 每天最多 ${this.status.dailyBudget} 次`)
            .fontSize(12)
            .fontColor(this.p.textSecondary)
            .id('autonomy_runs')
          Text(`最近一次尝试：${isoShort(this.status.lastAttemptAt)} · 最近一次成功：${isoShort(this.status.lastSuccessAt)}`)
            .fontSize(12)
            .fontColor(this.p.textSecondary)
            .id('autonomy_last')
          Text('这里不看 App 在不在前台：你开着 App 用的时候，自主本来就不会动。')
            .fontSize(11)
            .fontColor(this.p.textMuted)
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
      }
      Text('鸿蒙上排不了系统周期任务：自主只在 App 开着时按定时做，切到后台被系统冻结后就停。')
        .fontSize(11)
        .fontColor(this.p.textMuted)
      if (this.lastAuto > 0) {
        Text(`这次打开以来最近一次定时自主：${shortTime(this.lastAuto)}`)
          .fontSize(12)
          .fontColor(this.p.textMuted)
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('autonomy_card')
  }
}
