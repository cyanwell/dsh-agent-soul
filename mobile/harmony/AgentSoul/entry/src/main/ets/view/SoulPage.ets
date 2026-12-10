// 设置 → 灵魂机制（照安卓 Settings.kt 的 SoulMechanismsScreen 心跳那张卡、Pages.kt 的「立即心跳」）：
// - 心跳：策略说明、「立即心跳」（HeartbeatKind.Manual）和每一步的结果。跳过（Pending）不等于通过。
// - 定时心跳在鸿蒙上的做法和限制（系统周期任务排不上，只在 App 开着时定时做），平台事实一并列出。
// 时机、预算、去抖都在引擎里，这里只负责按按钮和看结果。
import {
  EngineApi,
  HeartbeatKind,
  HeartbeatResult,
  HeartbeatSchedule,
  HeartbeatStep,
  StepLevel,
  describeError
} from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { shortTime } from '../common/Logic';
import { Palette, paletteFor } from '../common/Theme';
import { lastTimerAutonomyAt, lastTimerBeatAt } from '../common/platform/HeartbeatTimer';
import { backgroundTurnAllowed, periodicTaskScheduled } from '../common/platform/PlatformFacts';
import { ErrorLine } from './Widgets';

const EMPTY_POLICY: HeartbeatSchedule = {
  periodicMinutes: 0, flexMinutes: 0, autonomyEnabled: false, autonomyPeriodicMinutes: 0
};

const EMPTY_BEAT: HeartbeatResult = { ran: false, resumed: false, steps: [] };

/** 步骤状态的中文（同安卓体检页的说法）：跳过不等于通过。 */
export function stepLabel(s: StepLevel): string {
  if (s === StepLevel.Ok) {
    return '通过';
  }
  if (s === StepLevel.Warn) {
    return '注意';
  }
  if (s === StepLevel.Error) {
    return '出错';
  }
  if (s === StepLevel.Pending) {
    return '跳过（不等于通过）';
  }
  return '信息';
}

/** 自主这次处在哪个阶段：UNKNOWN 和 IDLE 要分开说。 */
function phaseLabel(phase: string): string {
  if (phase === 'disabled') {
    return '自主没打开';
  }
  if (phase === 'unknown') {
    return '说不准人在不在（UNKNOWN）';
  }
  if (phase === 'idle') {
    return '人不在（IDLE）';
  }
  if (phase === 'autonomous') {
    return '正在自主';
  }
  return phase;
}

@Component
export struct SoulPage {
  @StorageProp('isDark') isDark: boolean = false;
  /** PlatformFacts.PLATFORM_NOTIFY_KEY（装饰器里写字面值）。 */
  @StorageProp('platformNotifyGranted') notifyGranted: boolean = false;
  @State policy: HeartbeatSchedule = EMPTY_POLICY;
  @State policyLoaded: boolean = false;
  @State beat: HeartbeatResult = EMPTY_BEAT;
  @State hasBeat: boolean = false;
  @State working: boolean = false;
  @State error: string = '';
  @State lastBeat: number = 0;
  @State lastAuto: number = 0;
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  aboutToAppear(): void {
    this.load();
  }

  async load(): Promise<void> {
    this.lastBeat = lastTimerBeatAt();
    this.lastAuto = lastTimerAutonomyAt();
    try {
      this.policy = await this.engine.heartbeatPolicy();
      this.policyLoaded = true;
    } catch (e) {
      this.error = describeError(e as Error);
    }
  }

  async beatNow(): Promise<void> {
    this.working = true;
    this.error = '';
    try {
      this.beat = await this.engine.heartbeat(HeartbeatKind.Manual);
      this.hasBeat = true;
    } catch (e) {
      this.error = describeError(e as Error);
    }
    this.working = false;
  }

  stepColor(s: StepLevel): string {
    if (s === StepLevel.Ok) {
      return this.p.ok;
    }
    if (s === StepLevel.Warn) {
      return this.p.warn;
    }
    if (s === StepLevel.Error) {
      return this.p.err;
    }
    if (s === StepLevel.Info) {
      return this.p.info;
    }
    return this.p.textMuted;
  }

  policyText(): string {
    const p = this.policy;
    return `定时心跳每 ${p.periodicMinutes} 分钟（弹性 ${p.flexMinutes} 分钟），回到前台时距上次超过 10 分钟会补做一次；` +
      '没有「错过」这回事，不追补。';
  }

  beatHead(): string {
    const b = this.beat;
    if (!b.ran) {
      return `心跳跳过：${b.skipped ?? '引擎没说原因'}`;
    }
    const resumed = b.resumed ? '（续上了上次断掉的那次）' : '';
    const id = b.runId !== undefined ? ` · ${b.runId}` : '';
    return `心跳做完了${resumed}${id}`;
  }

  autonomyLine(): string {
    const a = this.beat.autonomy;
    if (a === undefined) {
      return '';
    }
    const acted = a.acted ? '动了一次' : '这次没动';
    const delivered = a.acted ? (a.delivered ? '，目标会话收到了' : '，目标会话没收到') : '';
    const reason = a.reason.length > 0 ? `（${a.reason}）` : '';
    return `自主：${phaseLabel(a.phase)}，${acted}${reason}${delivered}`;
  }

  @Builder
  card(title: string) {
    Text(title)
      .fontSize(15)
      .fontWeight(FontWeight.Medium)
      .fontColor(this.p.textPrimary)
  }

  build() {
    NavDestination() {
      Scroll() {
        Column({ space: 12 }) {
          ErrorLine({
            text: this.error,
            onDismiss: () => {
              this.error = '';
            }
          })

          // —— 心跳 ——
          Column({ space: 8 }) {
            this.card('心跳')
            if (this.policyLoaded) {
              Text(this.policyText())
                .fontSize(13)
                .fontColor(this.p.textSecondary)
                .id('heartbeat_policy')
            }
            Text('鸿蒙上排不了系统周期任务（后台任务跑在单独的进程里，拿不到 App 里这个引擎）：' +
              '定时心跳只在 App 开着时按上面的间隔做，切到后台被系统冻结后就停，回到前台时补一次。')
              .fontSize(12)
              .fontColor(this.p.textMuted)
              .id('heartbeat_harmony_note')
            if (this.lastBeat > 0) {
              Text(`这次打开以来最近一次定时心跳：${shortTime(this.lastBeat)}`)
                .fontSize(12)
                .fontColor(this.p.textMuted)
            }
            Button(this.working ? '正在心跳…' : '立即心跳')
              .fontSize(14)
              .height(36)
              .backgroundColor(this.p.accentPrimary)
              .fontColor(this.p.onAccent)
              .enabled(!this.working)
              .onClick(() => {
                this.beatNow();
              })
              .id('heartbeat_now')
            if (this.hasBeat) {
              Text(this.beatHead())
                .fontSize(13)
                .fontColor(this.beat.ran ? this.p.textPrimary : this.p.warn)
                .id('heartbeat_result')
              ForEach(this.beat.steps, (st: HeartbeatStep) => {
                Row({ space: 8 }) {
                  Text('●')
                    .fontSize(12)
                    .fontColor(this.stepColor(st.status))
                  Column({ space: 2 }) {
                    Text(`${st.step} · ${stepLabel(st.status)} · ${st.ms} 毫秒`)
                      .fontSize(13)
                      .fontColor(this.p.textPrimary)
                    if (st.note.length > 0) {
                      Text(st.note)
                        .fontSize(12)
                        .fontColor(this.p.textSecondary)
                        .copyOption(CopyOptions.LocalDevice)
                    }
                  }
                  .alignItems(HorizontalAlign.Start)
                  .layoutWeight(1)
                }
                .alignItems(VerticalAlign.Top)
                .width('100%')
                .id(`heartbeat_step_${st.step}`)
              }, (st: HeartbeatStep, i: number) => `${i}|${st.step}|${st.status}`)
              if (this.autonomyLine().length > 0) {
                Text(this.autonomyLine())
                  .fontSize(12)
                  .fontColor(this.p.textSecondary)
                  .id('heartbeat_autonomy')
              }
            }
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')
          .padding(12)
          .backgroundColor(this.p.surface1)
          .borderRadius(this.p.cardRadius)

          // —— 自主思考 ——
          if (this.policyLoaded) {
            Column({ space: 8 }) {
              this.card('自主思考（后台定时，默认关闭）')
              Text(this.policy.autonomyEnabled ?
                `已打开：App 开着时每 ${this.policy.autonomyPeriodicMinutes} 分钟看一眼；人在场时不会动，动不动由引擎判。` :
                '关着。手机鸿蒙版还没有自主开关（要等引擎接口），这里只显示状态。')
                .fontSize(13)
                .fontColor(this.p.textSecondary)
                .id('autonomy_state')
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
          }

          // —— 平台 ——
          Column({ space: 6 }) {
            this.card('这台设备上')
            Text(this.notifyGranted ? '系统通知：已允许' : '系统通知：还没允许（App 在后台时的提醒看不到，声音照常）')
              .fontSize(13)
              .fontColor(this.notifyGranted ? this.p.ok : this.p.warn)
              .id('platform_notify')
            Text(periodicTaskScheduled() ? '定时心跳（系统周期任务）：已排上' : '定时心跳（系统周期任务）：没排，只在 App 开着时定时做')
              .fontSize(13)
              .fontColor(periodicTaskScheduled() ? this.p.ok : this.p.textSecondary)
              .id('platform_periodic')
            Text(backgroundTurnAllowed() ? '回合在后台继续：靠系统短时任务，配额用完时回合仍可能被中断（能续跑）' : '回合在后台继续：拿不到系统时间')
              .fontSize(13)
              .fontColor(this.p.textSecondary)
              .id('platform_background')
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')
          .padding(12)
          .backgroundColor(this.p.surface1)
          .borderRadius(this.p.cardRadius)
        }
        .alignItems(HorizontalAlign.Start)
        .padding(16)
        .width('100%')
      }
      .width('100%')
      .height('100%')
      .align(Alignment.Top)
      .backgroundColor(this.p.surface0)
      .id('soul_page')
    }
    .title('灵魂机制')
  }
}
