// 肺活量（G07，契约 §1.10 / §1.11，照安卓 HarnessUi.LungBar / 电脑端 composer.rs:774-868）：
// 一条细的水位条，填充 = usageRatio（夹到 0..1），在预警水位处画刻度；右侧「肺活量 N%」和「换气」。
// 点条子展开明细（估算 / 窗口、来源、帧数、水位线、每步预算）。
// 「换气」：点一下是纯规则版（不联网、毫秒级）；长按是「用模型提炼检查点」（要联网，最长约 25 秒）。到了预警水位（canCompact）按钮高亮。
// 刷新时机由对话页按契约管（回合结束后、Usage 更新时、切会话、选模型后），这里只画。
import { ContextSlotsInfo, ContextVitalsInfo, EMPTY_SLOTS, WatchdogInfo, slotsPrefix, slotsTotal } from '../../engine/EngineApi';
import {
  EMPTY_VITALS,
  clampRatio,
  levelColor,
  levelLabel,
  percentOf,
  vitalsLine,
  watermarkLine
} from '../../common/chat/ChatText';
import { Palette, paletteFor } from '../../common/Theme';

@Component
export struct LungBar {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @Prop vitals: ContextVitalsInfo = EMPTY_VITALS;
  /** 正在换气。 */
  @Prop compacting: boolean = false;
  /** 有回合在跑：这时换气会报 TURN_ACTIVE，按钮置灰。 */
  @Prop busy: boolean = false;
  /** 上一轮的上下文统计：有六槽数据时填充分三段（固定前缀 / 正文 / 包尾），并显示缓存命中（U-01、U-23）。 */
  @Prop stats: ContextSlotsInfo = EMPTY_SLOTS;
  @State open: boolean = false;
  onCompact: (useModel: boolean) => void = (useModel: boolean) => {};
  /** 展开后的「换气时间轴」入口（U-24）。 */
  onTimeline: () => void = () => {};
  /** 展开后的「聚焦 · 目标和约束」「这一步的上下文怎么拼的」入口（FFI 20 §1.20 A、D）。 */
  openFocus: () => void = () => {};
  openCompile: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  color(): string {
    return levelColor(this.vitals.level, this.p);
  }

  canPress(): boolean {
    return !this.compacting && !this.busy;
  }

  /** 三段各占填充的百分比。 */
  segPct(n: number): string {
    const total = slotsTotal(this.stats);
    return total > 0 ? `${(n / total) * 100}%` : '0%';
  }

  /** 六槽一行：人格 / 手册 / 索引 / 工具 / 正文 / 包尾，外加缓存读写（U-23）。 */
  slotsLine(): string {
    const s = this.stats;
    let line = `六槽：人格 ${tok(s.persona)} · 手册 ${tok(s.manual)} · 索引 ${tok(s.index)} · 工具 ${tok(s.tools)} · 正文 ${tok(s.body)} · 包尾 ${tok(s.tail)}`;
    if (s.cacheReadTokens !== undefined) {
      line += ` · 缓存读 ${tok(s.cacheReadTokens)}`;
    }
    if (s.cacheWriteTokens !== undefined) {
      line += ` · 缓存写 ${tok(s.cacheWriteTokens)}`;
    }
    return line;
  }

  /** 到了预警水位、能点：按钮用档位色填满。 */
  hot(): boolean {
    return this.vitals.canCompact && this.canPress();
  }

  build() {
    Column({ space: 4 }) {
      Row({ space: 8 }) {
        Stack({ alignContent: Alignment.Start }) {
          // 轨道
          Column()
            .width('100%')
            .height(4)
            .borderRadius(2)
            .backgroundColor(this.p.surface2)
          // 填充（> 0.2% 时至少 3vp）
          if (clampRatio(this.vitals.usageRatio) > 0.002) {
            if (slotsTotal(this.stats) > 0) {
              // 三段：固定前缀（人格、手册、索引、工具）/ 正文 / 包尾，按 token 比例分
              Row() {
                Column().width(this.segPct(slotsPrefix(this.stats))).height(4).backgroundColor(this.p.accentSecondary)
                Column().width(this.segPct(this.stats.body ?? 0)).height(4).backgroundColor(this.color())
                Column().width(this.segPct(this.stats.tail ?? 0)).height(4).backgroundColor(this.p.accentPrimary)
              }
              .width(`${clampRatio(this.vitals.usageRatio) * 100}%`)
              .constraintSize({ minWidth: 3 })
              .height(4)
              .borderRadius(2)
              .clip(true)
              .id('lung_segments')
            } else {
              Column()
                .width(`${clampRatio(this.vitals.usageRatio) * 100}%`)
                .constraintSize({ minWidth: 3 })
                .height(4)
                .borderRadius(2)
                .backgroundColor(this.color())
            }
          }
          // 刻度：预警水位（到这里 canCompact 为真）
          Column()
            .width(1)
            .height(10)
            .backgroundColor(this.p.textMuted)
            .position({ x: `${clampRatio(this.vitals.watermarkAlert) * 100}%`, y: 0 })
        }
        .layoutWeight(1)
        .height(10)

        Text(`肺活量 ${percentOf(this.vitals.usageRatio)}%`)
          .fontSize(11)
          .fontFamily('monospace')
          .fontColor(this.color())
          .id('lung_pct')

        if (this.stats.cacheHitRatio !== undefined) {
          Text(`缓存 ${percentOf(this.stats.cacheHitRatio)}%`)
            .fontSize(11)
            .fontFamily('monospace')
            .fontColor(this.p.ok)
            .id('lung_cache')
        }

        Text(this.compacting ? '换气中…' : '换气')
          .fontSize(12)
          .fontColor(!this.canPress() ? this.p.textMuted : (this.hot() ? this.p.onAccent : this.p.textSecondary))
          .padding({ left: 10, right: 10, top: 4, bottom: 4 })
          .borderRadius(8)
          .backgroundColor(this.hot() ? this.color() : this.p.surface2)
          .enabled(this.canPress())
          .onClick(() => {
            this.onCompact(false);
          })
          .gesture(
            LongPressGesture({ repeat: false })
              .onAction((event: GestureEvent) => {
                this.onCompact(true);
              })
          )
          .id('lung_compact')
      }
      .width('100%')
      .padding({ top: 4, bottom: 4 })
      .onClick(() => {
        this.open = !this.open;
      })
      .id('lung_toggle')

      if (this.open) {
        Column({ space: 3 }) {
          Row({ space: 6 }) {
            Text(levelLabel(this.vitals.level))
              .fontSize(11)
              .fontColor(this.color())
              .padding({ left: 6, right: 6, top: 1, bottom: 1 })
              .borderRadius(4)
              .border({ width: 1, color: this.color() })
            Text(`${this.vitals.provider} / ${this.vitals.model}`)
              .fontSize(11)
              .fontColor(this.p.textMuted)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .layoutWeight(1)
          }
          .width('100%')
          Text(vitalsLine(this.vitals))
            .fontSize(11)
            .fontColor(this.p.textMuted)
          Text(watermarkLine(this.vitals))
            .fontSize(11)
            .fontColor(this.p.textMuted)
          if (slotsTotal(this.stats) > 0) {
            Text(this.slotsLine())
              .fontSize(11)
              .fontColor(this.p.textMuted)
              .id('lung_parts')
            Text(this.stats.breakReason !== undefined ? `前缀缓存这一轮断开了：${breakLabel(this.stats.breakReason)}` : '前缀缓存没有断开')
              .fontSize(11)
              .fontColor(this.stats.breakReason !== undefined ? this.p.warn : this.p.textMuted)
              .id('six_slots_break')
          }
          // FFI 19 体征（U-23，§1.19 C）：前缀缓存锁死区、步级遮蔽、行为监督；没有数据的一项不显示
          if (this.stats.prefixCacheBoundary !== undefined) {
            Text(`前缀缓存锁到第 ${this.stats.prefixCacheBoundary} 条消息（开头的系统提示和检查点块）`)
              .fontSize(11)
              .fontColor(this.p.textMuted)
              .id('lung_cache_boundary')
          }
          if ((this.stats.stepMaskedResults ?? 0) > 0) {
            Text(`步级遮蔽：上一次请求遮了 ${this.stats.stepMaskedResults} 条旧工具结果，省下约 ${tok(this.stats.stepMaskSavedTokens)}`)
              .fontSize(11)
              .fontColor(this.p.textMuted)
              .id('lung_step_mask')
          }
          if (this.stats.watchdog !== undefined) {
            Text(watchdogLine(this.stats.watchdog as WatchdogInfo))
              .fontSize(11)
              .fontColor((this.stats.watchdog as WatchdogInfo).lastSignal !== undefined ? this.p.warn : this.p.textMuted)
              .id('lung_watchdog')
          }
          Text('点「换气」按规则整理（不联网）；长按「换气」用模型提炼检查点（要联网，最长约 25 秒）。')
            .fontSize(11)
            .fontColor(this.p.textMuted)
          if (!this.vitals.canCompact) {
            Text('还没到预警水位，一般用不着换气；要换也可以。')
              .fontSize(11)
              .fontColor(this.p.textMuted)
          }
          Row({ space: 8 }) {
            Button('按规则换气')
              .fontSize(12)
              .height(28)
              .backgroundColor(this.p.surface2)
              .fontColor(this.p.textPrimary)
              .enabled(this.canPress())
              .onClick(() => {
                this.onCompact(false);
              })
              .id('lung_compact_rule')
            Button('用模型提炼')
              .fontSize(12)
              .height(28)
              .backgroundColor(this.p.surface2)
              .fontColor(this.p.textPrimary)
              .enabled(this.canPress())
              .onClick(() => {
                this.onCompact(true);
              })
              .id('lung_compact_model')
          }
          // 换气时间轴 · 检查点时间旅行（U-24）
          Text('换气时间轴 · 书签和回溯')
            .fontSize(12)
            .fontColor(this.p.accentPrimary)
            .padding({ top: 2, bottom: 2 })
            .onClick(() => {
              this.onTimeline();
            })
            .id('lung_timeline')
          Text('聚焦 · 目标和约束')
            .fontSize(12)
            .fontColor(this.p.accentPrimary)
            .padding({ top: 2, bottom: 2 })
            .onClick(() => {
              this.openFocus();
            })
            .id('lung_focus')
          Text('这一步的上下文怎么拼的')
            .fontSize(12)
            .fontColor(this.p.accentPrimary)
            .padding({ top: 2, bottom: 2 })
            .onClick(() => {
              this.openCompile();
            })
            .id('lung_compile')
          if (this.busy) {
            Text('有回合在跑，等它结束再换气。')
              .fontSize(11)
              .fontColor(this.p.warn)
          }
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
        .padding({ bottom: 6 })
        .id('lung_detail')
      }
    }
    .width('100%')
    .padding({ left: 14, right: 14 })
    .id('lung_bar')
  }
}

/** 1234567 → 1.23M；45678 → 45.7K；没有数写「-」（同安卓 compactTokens）。 */
function tok(n: number | undefined): string {
  if (n === undefined) {
    return '-';
  }
  if (n >= 1000000) {
    return `${(n / 1000000).toFixed(2)}M`;
  }
  if (n >= 1000) {
    return `${(n / 1000).toFixed(1)}K`;
  }
  return `${n}`;
}

/** 前缀缓存断开的原因（UI-CONTRACT §1.17 C），同安卓 cacheBreakLabel；认不出的原样显示。 */
function breakLabel(code: string): string {
  switch (code) {
    case 'model-switch':
      return '换了模型';
    case 'tools-changed':
      return '工具列表变了';
    case 'compact':
      return '刚换过气';
    case 'persona-changed':
      return '人格变了';
    case 'manual-changed':
      return '手册变了';
    case 'index-changed':
      return '索引变了';
    case 'window-slide':
      return '窗口往前滑了';
    case 'trimmed':
      return '裁掉了旧材料';
    case 'turn-fold':
      return '旧回合折叠了';
    default:
      return code;
  }
}

/** 行为监督一行（H-01，§1.19 C），同安卓 watchdogLine。 */
function watchdogLine(w: WatchdogInfo): string {
  if (!w.enabled) {
    return '行为监督：关着';
  }
  let signal: string | undefined = w.lastSignal;
  if (signal === 'error_loop') {
    signal = '反复出错';
  } else if (signal === 'no_progress') {
    signal = '没有进展';
  }
  let s = `行为监督：已提醒 ${w.nudgeCount}/${w.maxNudges} 次 · 无进展 ${w.noProgressSteps} 步`;
  if (signal !== undefined) {
    s += ` · 最近信号：${signal}`;
  }
  if (w.lastSummary !== undefined && w.lastSummary.length > 0) {
    s += `（${w.lastSummary}）`;
  }
  return s;
}