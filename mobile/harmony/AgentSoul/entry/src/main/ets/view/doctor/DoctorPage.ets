// 设置 → 体检（G09，照安卓 Pages.kt 的 DoctorVm / DoctorScreen；契约 §1.6、§1.17 F）。
// - 快检 / 深检：runDoctor，结果同时记进 EngineBus。进页先显示 EngineBus 里最近一份（lastDoctorReport），并订阅 onDoctorReport
//   （心跳或别处触发的体检也会推过来），离开时注销。这个引擎还没体检过就自动快检一次（同安卓进页就快检）。
// - 总判定、各状态计数（跳过不等于通过），每项的状态、说明、证据。点 warn / error 的项：diagnose([id])，
//   显示「说了什么 / 意味着什么 / 在哪 / 怎么修 / 去哪看」。
// - 六层：layersStatus()，健康取自最近一次体检，新报告来了就重取。
// - 会话回看：见 DoctorSessionCard.ets；点某条发现，用 EchoOpenSheet（对话页子代理的门牌原文抽屉）打开它的范围门牌。
// 引擎代数（engineGeneration）变了就整页重取（新引擎的总线是空的：还没体检过就再快检一次）。
import {
  CheckItemInfo,
  DiagnosisInfo,
  DoctorModeKind,
  DoctorReportInfo,
  EngineApi,
  LayerStatusInfo,
  StepLevel,
  describeError
} from '../../engine/EngineApi';
import { lastDoctorReport, onDoctorReport } from '../../engine/EngineBus';
import { getEngine } from '../../engine/EngineHolder';
import { Palette, paletteFor } from '../../common/Theme';
import { EchoOpenSheet } from '../echo/EchoOpenSheet';
import { isoShort, levelColor, levelLabel } from '../soul/SoulFormat';
import { ErrorLine } from '../Widgets';
import { DoctorSessionCard } from './DoctorSessionCard';

const EMPTY_REPORT: DoctorReportInfo = {
  at: '',
  mode: DoctorModeKind.Fast,
  overall: StepLevel.Pending,
  counts: { ok: 0, warn: 0, error: 0, pending: 0, info: 0 },
  ms: 0,
  checks: []
};

const EMPTY_DIAG: DiagnosisInfo = { checkId: '', says: '', means: '', locations: [], fix: '', lookAt: '' };

/** 正在跑的体检：0 = 没在跑，1 快检，2 深检。 */
const RUN_IDLE: number = 0;
const RUN_FAST: number = 1;
const RUN_DEEP: number = 2;

/** 能点开看诊断的项：注意、出错。 */
function diagnosable(c: CheckItemInfo): boolean {
  return c.status === StepLevel.Warn || c.status === StepLevel.Error;
}

/** 六层的健康：没体检过是 Pending，说成「还没体检」。 */
function layerHealthLabel(s: StepLevel): string {
  if (s === StepLevel.Pending) {
    return '还没体检（不算通过）';
  }
  return levelLabel(s);
}

@Component
export struct DoctorPage {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** EngineHolder.ENGINE_GENERATION_KEY：引擎代数，变了就整页重取。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') generation: number = 0;
  @State report: DoctorReportInfo = EMPTY_REPORT;
  @State hasReport: boolean = false;
  @State running: number = RUN_IDLE;
  @State error: string = '';
  /** 正在看哪一项的诊断（检查项 id）；空串 = 没看。 */
  @State diagFor: string = '';
  @State diag: DiagnosisInfo = EMPTY_DIAG;
  @State hasDiag: boolean = false;
  @State diagLoading: boolean = false;
  @State diagError: string = '';
  @State layers: LayerStatusInfo[] = [];
  @State layersError: string = '';
  /** 要用门牌原文抽屉打开的范围门牌；空串 = 没打开。 */
  @State openPtr: string = '';
  private engine: EngineApi = getEngine();
  private unsubscribe: (() => void) | null = null;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.unsubscribe = onDoctorReport((r: DoctorReportInfo) => {
      this.applyReport(r);
    });
    this.loadLast();
  }

  aboutToDisappear(): void {
    const off = this.unsubscribe;
    if (off !== null) {
      off();
      this.unsubscribe = null;
    }
  }

  onGeneration(): void {
    this.error = '';
    this.openPtr = '';
    this.closeDiag();
    this.loadLast();
  }

  /** 先显示总线里最近一份；这个引擎还没体检过就快检一次。 */
  loadLast(): void {
    const last = lastDoctorReport();
    if (last !== null) {
      this.applyReport(last);
    } else {
      this.report = EMPTY_REPORT;
      this.hasReport = false;
      this.loadLayers();
      this.run(DoctorModeKind.Fast);
    }
  }

  /** 同一份报告（时间、深浅、耗时都一样）不重复处理：runDoctor 的返回值和总线推的是同一份。 */
  sameAsShown(r: DoctorReportInfo): boolean {
    return this.hasReport && this.report.at === r.at && this.report.mode === r.mode && this.report.ms === r.ms;
  }

  applyReport(r: DoctorReportInfo): void {
    if (this.sameAsShown(r)) {
      return;
    }
    this.report = r;
    this.hasReport = true;
    // 诊断对的是旧报告里的项：新报告来了就收起
    this.closeDiag();
    this.loadLayers();
  }

  async run(mode: DoctorModeKind): Promise<void> {
    if (this.running !== RUN_IDLE) {
      return;
    }
    this.running = mode === DoctorModeKind.Deep ? RUN_DEEP : RUN_FAST;
    this.error = '';
    try {
      this.applyReport(await this.engine.runDoctor(mode));
    } catch (e) {
      this.error = describeError(e as Error);
    }
    this.running = RUN_IDLE;
  }

  async loadLayers(): Promise<void> {
    try {
      this.layers = await this.engine.layersStatus();
      this.layersError = '';
    } catch (e) {
      this.layersError = describeError(e as Error);
    }
  }

  closeDiag(): void {
    this.diagFor = '';
    this.diag = EMPTY_DIAG;
    this.hasDiag = false;
    this.diagLoading = false;
    this.diagError = '';
  }

  /** 点一项：注意 / 出错的项看诊断（再点一次收起）。 */
  async toggleDiag(c: CheckItemInfo): Promise<void> {
    if (!diagnosable(c)) {
      return;
    }
    if (this.diagFor === c.id) {
      this.closeDiag();
      return;
    }
    const id = c.id;
    this.closeDiag();
    this.diagFor = id;
    this.diagLoading = true;
    try {
      const list = await this.engine.diagnose([id]);
      if (this.diagFor !== id) {
        return;
      }
      if (list.length > 0) {
        this.diag = list[0];
        this.hasDiag = true;
      } else {
        this.diagError = '引擎没给出这一项的诊断（可能已经好了：再快检一次看看）。';
      }
    } catch (e) {
      if (this.diagFor === id) {
        this.diagError = describeError(e as Error);
      }
    }
    if (this.diagFor === id) {
      this.diagLoading = false;
    }
  }

  overallText(): string {
    const c = this.report.counts;
    const info = c.info > 0 ? ` / 信息 ${c.info}` : '';
    return `整体 ${levelLabel(this.report.overall)} · 通过 ${c.ok} / 注意 ${c.warn} / 出错 ${c.error} / 跳过 ${c.pending}${info}` +
      '（跳过不等于通过）';
  }

  metaText(): string {
    const mode = this.report.mode === DoctorModeKind.Deep ? '深检' : '快检';
    return `${mode} · ${isoShort(this.report.at)} · 用时 ${this.report.ms} 毫秒`;
  }

  checkSub(c: CheckItemInfo): string {
    return `${levelLabel(c.status)}${c.deep ? ' · 深检才查' : ''}`;
  }

  @Builder
  cardTitle(text: string) {
    Text(text)
      .fontSize(15)
      .fontWeight(FontWeight.Medium)
      .fontColor(this.p.textPrimary)
  }

  /** 一项检查的诊断（说了什么 / 意味着什么 / 在哪 / 怎么修 / 去哪看）。 */
  @Builder
  diagView() {
    Column({ space: 4 }) {
      if (this.diagLoading) {
        Text('正在诊断……')
          .fontSize(12)
          .fontColor(this.p.textSecondary)
      } else if (this.diagError.length > 0) {
        Text(this.diagError)
          .fontSize(12)
          .fontColor(this.p.err)
      } else if (this.hasDiag) {
        Text(`说了什么：${this.diag.says}`)
          .fontSize(13)
          .fontColor(this.p.textPrimary)
          .copyOption(CopyOptions.LocalDevice)
        Text(`意味着什么：${this.diag.means}`)
          .fontSize(13)
          .fontColor(this.p.textPrimary)
        if (this.diag.locations.length > 0) {
          Text('在哪：\n' + this.diag.locations.join('\n'))
            .fontSize(12)
            .fontColor(this.p.textSecondary)
            .copyOption(CopyOptions.LocalDevice)
        }
        Text(`怎么修：${this.diag.fix}`)
          .fontSize(13)
          .fontColor(this.p.textPrimary)
        if (this.diag.lookAt.length > 0) {
          Text(`去哪看：${this.diag.lookAt}`)
            .fontSize(12)
            .fontColor(this.p.textSecondary)
            .copyOption(CopyOptions.LocalDevice)
        }
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(10)
    .backgroundColor(this.p.surface2)
    .borderRadius(8)
    .onClick(() => {
      // 点在诊断里不收起（长按还能复制）
    })
    .id('doctor_diag')
  }

  @Builder
  reportCard() {
    Column({ space: 8 }) {
      this.cardTitle('体检')
      Row({ space: 8 }) {
        Button(this.running === RUN_FAST ? '正在快检…' : '快检')
          .fontSize(14)
          .height(36)
          .backgroundColor(this.p.accentPrimary)
          .fontColor(this.p.onAccent)
          .enabled(this.running === RUN_IDLE)
          .onClick(() => {
            this.run(DoctorModeKind.Fast);
          })
          .id('doctor_fast')
        Button(this.running === RUN_DEEP ? '正在深检…' : '深检')
          .fontSize(14)
          .height(36)
          .backgroundColor(this.p.surface2)
          .fontColor(this.p.textPrimary)
          .enabled(this.running === RUN_IDLE)
          .onClick(() => {
            this.run(DoctorModeKind.Deep);
          })
          .id('doctor_deep')
      }
      Text('快检几秒钟；深检还会逐帧核对会话，慢一些。跳过的项不等于通过。')
        .fontSize(12)
        .fontColor(this.p.textMuted)
      if (!this.hasReport) {
        if (this.running === RUN_IDLE) {
          Text('这个引擎还没体检过。')
            .fontSize(13)
            .fontColor(this.p.textSecondary)
            .id('doctor_none')
        }
      } else {
        Text(this.overallText())
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(levelColor(this.p, this.report.overall))
          .id('doctor_overall')
        Text(this.metaText())
          .fontSize(12)
          .fontColor(this.p.textMuted)
          .id('doctor_meta')
        ForEach(this.report.checks, (c: CheckItemInfo) => {
          Column({ space: 6 }) {
            Row({ space: 8 }) {
              Text('●')
                .fontSize(12)
                .fontColor(levelColor(this.p, c.status))
              Column({ space: 2 }) {
                Text(`${c.label}（${c.id}）`)
                  .fontSize(14)
                  .fontColor(this.p.textPrimary)
                Text(this.checkSub(c))
                  .fontSize(12)
                  .fontColor(levelColor(this.p, c.status))
                if (c.detail.length > 0) {
                  Text(c.detail)
                    .fontSize(12)
                    .fontColor(this.p.textSecondary)
                    .copyOption(CopyOptions.LocalDevice)
                }
                if (c.evidence.length > 0) {
                  Text('证据：' + c.evidence.join('；'))
                    .fontSize(11)
                    .fontColor(this.p.textMuted)
                    .copyOption(CopyOptions.LocalDevice)
                }
                if (diagnosable(c)) {
                  Text(this.diagFor === c.id ? '收起诊断' : '点一下看诊断：怎么回事、怎么修')
                    .fontSize(12)
                    .fontColor(this.p.accentPrimary)
                }
              }
              .alignItems(HorizontalAlign.Start)
              .layoutWeight(1)
            }
            .alignItems(VerticalAlign.Top)
            .width('100%')
            if (this.diagFor === c.id) {
              this.diagView()
            }
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')
          .padding({ top: 4, bottom: 4 })
          .onClick(() => {
            this.toggleDiag(c);
          })
          .id(`doctor_check_${c.id}`)
        }, (c: CheckItemInfo) => `${c.id}|${c.status}|${c.detail}`)
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('doctor_report')
  }

  @Builder
  layersCard() {
    Column({ space: 8 }) {
      this.cardTitle('六层')
      Text('每层的健康取自最近一次体检：一层里取最差的那项，跳过和信息不往下拉。')
        .fontSize(12)
        .fontColor(this.p.textMuted)
      if (this.layersError.length > 0) {
        Text(this.layersError)
          .fontSize(12)
          .fontColor(this.p.err)
          .id('doctor_layers_error')
      }
      ForEach(this.layers, (l: LayerStatusInfo) => {
        Row({ space: 8 }) {
          Text('●')
            .fontSize(12)
            .fontColor(levelColor(this.p, l.health))
          Column({ space: 2 }) {
            Text(`${l.name} · ${layerHealthLabel(l.health)}`)
              .fontSize(14)
              .fontColor(this.p.textPrimary)
            if (l.summary.length > 0) {
              Text(l.summary)
                .fontSize(12)
                .fontColor(this.p.textSecondary)
            }
            if (l.checks.length > 0) {
              Text('体检项：' + l.checks.join('、'))
                .fontSize(11)
                .fontColor(this.p.textMuted)
            }
            if (l.authority.length > 0) {
              Text('权威源：' + l.authority.join('、'))
                .fontSize(11)
                .fontColor(this.p.textMuted)
            }
          }
          .alignItems(HorizontalAlign.Start)
          .layoutWeight(1)
        }
        .alignItems(VerticalAlign.Top)
        .width('100%')
        .id(`doctor_layer_${l.id}`)
      }, (l: LayerStatusInfo) => `${l.id}|${l.health}|${l.summary}`)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('doctor_layers')
  }

  build() {
    NavDestination() {
      Stack({ alignContent: Alignment.Top }) {
        Scroll() {
          Column({ space: 12 }) {
            ErrorLine({
              text: this.error,
              onDismiss: () => {
                this.error = '';
              }
            })
            this.reportCard()
            this.layersCard()
            DoctorSessionCard({
              onOpenPtr: (ptr: string) => {
                this.openPtr = ptr;
              }
            })
          }
          .alignItems(HorizontalAlign.Start)
          .padding(16)
          .width('100%')
        }
        .width('100%')
        .height('100%')
        .align(Alignment.Top)
        .backgroundColor(this.p.surface0)
        .id('doctor_page')

        // 门牌原文：怎么弹出（半屏抽屉还是自绘面板）由 EchoOpenSheet 自己决定，这里只按 openPtr 挂上 / 拿掉
        if (this.openPtr.length > 0) {
          EchoOpenSheet({
            pointer: this.openPtr,
            onClose: () => {
              this.openPtr = '';
            }
          })
        }
      }
      .width('100%')
      .height('100%')
    }
    .title('体检')
  }
}
