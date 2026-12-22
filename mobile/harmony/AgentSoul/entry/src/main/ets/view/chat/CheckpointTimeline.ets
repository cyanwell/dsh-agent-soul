// 换气时间轴 · 检查点时间旅行（U-24，契约 §1.19 A），照安卓 ui/chat/CheckpointTimeline.kt。
// 对话页肺活量条展开后点「换气时间轴 · 书签和回溯」，以半屏弹层（bindSheet）打开：
// - 顶上：刷新、关闭、打书签（可以写一句说明，最多 180 字）；
// - 列表：按时间升序，每条一个种类徽章、标题、时间、原因、帧数和 token；当前那一条高亮；
// - 每条「和现在比」（checkpointDiff(id, 'current')）和「回溯到这里」（先预览拿令牌，确认后执行）；
// - 回溯成功后交给对话页（onRewound），对话页关弹层、出「撤销」条。令牌作废时当场重新预览、再问一次。
// 组件 id：timeline_sheet、timeline_refresh、timeline_close、timeline_bookmark、timeline_label、timeline_row_<id>、
// timeline_current、timeline_diff_<id>、timeline_rewind_<id>、timeline_diff、rewind_confirm、rewind_confirm_ok。
import {
  CheckpointCompareInfo,
  CheckpointItem,
  CheckpointPreviewItem,
  EngineApi,
  KindCount,
  RewindOutcomeInfo,
  RewindTicketInfo
} from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';
import {
  compactNum,
  cpKindLabel,
  cpReasonLabel,
  cpStatLine,
  cpTitle,
  frameKindName,
  kindsLine,
  rewindConfirmText,
  rewindStale,
  signedNum,
  timelineError
} from '../../common/chat/TimelineText';
import { Palette, paletteFor } from '../../common/Theme';

/** 列表一次最多显示多少条（超过的折叠成「更早的 N 个」）。 */
const TIMELINE_VISIBLE: number = 30;

@Component
export struct CheckpointTimeline {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @Prop sessionId: string = '';
  /** 有回合在跑或正在换气：打书签和回溯置灰（内核也会报 TURN_ACTIVE）。 */
  @Prop busy: boolean = false;
  @State list: CheckpointItem[] = [];
  @State loaded: boolean = false;
  @State err: string = '';
  @State label: string = '';
  @State working: boolean = false;
  @State showAll: boolean = false;
  /** 展开了对比的那一条和对比结果。 */
  @State diffId: string = '';
  @State diffLine: string = '';
  @State diffAdded: string = '';
  @State diffRemoved: string = '';
  @State diffPreviews: string[] = [];
  /** 确认框。 */
  @State confirmOn: boolean = false;
  @State confirmText: string = '';
  @State confirmNote: string = '';
  private confirmCp: CheckpointItem | null = null;
  private confirmTicket: RewindTicketInfo | null = null;
  private engine: EngineApi = getEngine();
  onRewound: (title: string, r: RewindOutcomeInfo, hiddenFrames: number) => void =
    (title: string, r: RewindOutcomeInfo, hiddenFrames: number) => {};
  onClose: () => void = () => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.reload();
  }

  async reload(): Promise<void> {
    try {
      this.list = await this.engine.checkpoints(this.sessionId);
      this.err = '';
    } catch (e) {
      this.err = timelineError(e as Error);
    }
    this.loaded = true;
  }

  async bookmark(): Promise<void> {
    const l = this.label.trim();
    this.working = true;
    try {
      await this.engine.createCheckpoint(this.sessionId, l.length > 0 ? l : undefined);
      this.label = '';
      await this.reload();
    } catch (e) {
      this.err = timelineError(e as Error);
    }
    this.working = false;
  }

  async compare(cp: CheckpointItem): Promise<void> {
    try {
      const d: CheckpointCompareInfo = await this.engine.checkpointDiff(this.sessionId, cp.checkpointId, 'current');
      this.diffLine = `帧 ${d.fromFrames} → ${d.toFrames}（${signedNum(d.deltaFrames)}）· token ${compactNum(d.fromTokens)} → ` +
        `${compactNum(d.toTokens)}（${signedNum(d.deltaTokens)}）`;
      this.diffAdded = `多出来的：${kindsLine(d.addedKinds)}`;
      this.diffRemoved = d.removedKinds.some((k: KindCount) => k.count > 0) ? `不在了的：${kindsLine(d.removedKinds)}` : '';
      this.diffPreviews = d.addedPreviews.map((pv: CheckpointPreviewItem) => `#${pv.seq} ${frameKindName(pv.kind)}：${pv.preview}`);
      this.diffId = cp.checkpointId;
    } catch (e) {
      this.err = timelineError(e as Error);
    }
  }

  async preview(cp: CheckpointItem, note: string): Promise<void> {
    this.working = true;
    try {
      const t = await this.engine.rewindPreview(this.sessionId, cp.checkpointId);
      this.confirmCp = cp;
      this.confirmTicket = t;
      this.confirmNote = note;
      this.confirmText = rewindConfirmText(cpTitle(cp.kind, cp.label), t.hiddenFrames, t.hiddenTokens);
      this.confirmOn = true;
    } catch (e) {
      this.err = timelineError(e as Error);
    }
    this.working = false;
  }

  async rewind(): Promise<void> {
    const cp = this.confirmCp;
    const t = this.confirmTicket;
    this.confirmOn = false;
    if (cp === null || t === null) {
      return;
    }
    this.working = true;
    try {
      const r = await this.engine.rewindToCheckpoint(this.sessionId, t.checkpointId, t.confirmToken);
      this.working = false;
      this.onRewound(cpTitle(cp.kind, cp.label), r, t.hiddenFrames);
    } catch (e) {
      this.working = false;
      if (rewindStale(e as Error)) {
        // 令牌作废：当场重新预览，再问一次（不自动执行）
        await this.preview(cp, timelineError(e as Error));
      } else {
        this.err = timelineError(e as Error);
      }
    }
  }

  tint(kind: string): string {
    if (kind === 'bookmark') {
      return this.p.accentPrimary;
    }
    if (kind === 'safety') {
      return this.p.warn;
    }
    if (kind === 'compaction') {
      return this.p.accentSecondary;
    }
    return this.p.textMuted;
  }

  metaLine(cp: CheckpointItem): string {
    const time = cp.createdAt.replace('T', ' ').substring(0, 16);
    return [time, cpReasonLabel(cp.reason), cpStatLine(cp.frameCount, cp.estimatedTokens)]
      .filter((s: string) => s.length > 0)
      .join(' · ');
  }

  hiddenCount(): number {
    return this.showAll ? 0 : Math.max(0, this.list.length - TIMELINE_VISIBLE);
  }

  shown(): CheckpointItem[] {
    return this.list.slice(this.hiddenCount());
  }

  @Builder
  rowView(cp: CheckpointItem) {
    Column({ space: 4 }) {
      Row({ space: 6 }) {
        Text(cpKindLabel(cp.kind))
          .fontSize(11)
          .fontColor(this.tint(cp.kind))
          .padding({ left: 6, right: 6, top: 1, bottom: 1 })
          .borderRadius(4)
          .border({ width: 1, color: this.tint(cp.kind) })
        Text(cpTitle(cp.kind, cp.label))
          .fontSize(14)
          .fontWeight(cp.current ? FontWeight.Bold : FontWeight.Normal)
          .fontColor(this.p.textPrimary)
          .maxLines(2)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
        if (cp.current) {
          Text('当前')
            .fontSize(11)
            .fontColor(this.p.ok)
            .id('timeline_current')
        }
      }
      .width('100%')
      Text(this.metaLine(cp))
        .fontSize(11)
        .fontFamily('monospace')
        .fontColor(this.p.textMuted)
      Row({ space: 12 }) {
        Text('和现在比')
          .fontSize(13)
          .fontColor(this.p.accentPrimary)
          .onClick(() => {
            this.compare(cp);
          })
          .id(`timeline_diff_${cp.checkpointId}`)
        // 「当前」只是活跃分支上最近的检查点，它之后可能还有新说的话，照样能回溯
        Text('回溯到这里')
          .fontSize(13)
          .fontColor(this.busy || this.working ? this.p.textMuted : this.p.warn)
          .enabled(!this.busy && !this.working)
          .onClick(() => {
            this.preview(cp, '');
          })
          .id(`timeline_rewind_${cp.checkpointId}`)
      }
      if (this.diffId === cp.checkpointId) {
        this.diffView()
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(10)
    .borderRadius(10)
    .backgroundColor(cp.current ? this.p.surface2 : this.p.surface1)
    .border({ width: { left: 3 }, color: cp.current ? this.p.accentPrimary : this.tint(cp.kind) })
    .id(`timeline_row_${cp.checkpointId}`)
  }

  @Builder
  diffView() {
    Column({ space: 3 }) {
      Row() {
        Text('这个检查点 → 现在')
          .fontSize(12)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
        Text('收起')
          .fontSize(12)
          .fontColor(this.p.accentPrimary)
          .onClick(() => {
            this.diffId = '';
          })
      }
      .width('100%')
      Text(this.diffLine)
        .fontSize(12)
        .fontFamily('monospace')
        .fontColor(this.p.textSecondary)
      Text(this.diffAdded)
        .fontSize(12)
        .fontColor(this.p.textSecondary)
      if (this.diffRemoved.length > 0) {
        Text(this.diffRemoved)
          .fontSize(12)
          .fontColor(this.p.textSecondary)
      }
      ForEach(this.diffPreviews, (s: string) => {
        Text(s)
          .fontSize(11)
          .fontColor(this.p.textMuted)
          .maxLines(2)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
      }, (s: string, i: number) => `${i}`)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(8)
    .borderRadius(8)
    .backgroundColor(this.p.surface2)
    .id('timeline_diff')
  }

  build() {
    Column({ space: 10 }) {
      Row({ space: 8 }) {
        Text('换气时间轴 · 检查点')
          .fontSize(17)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
        Text('刷新')
          .fontSize(14)
          .fontColor(this.p.accentPrimary)
          .onClick(() => {
            this.reload();
          })
          .id('timeline_refresh')
        Text('关闭')
          .fontSize(14)
          .fontColor(this.p.textSecondary)
          .onClick(() => {
            this.onClose();
          })
          .id('timeline_close')
      }
      .width('100%')
      Text('书签和回溯都只追加记录，原话一帧不删：回溯只是让之后的对话从那里接着往下，跳过的部分照样能检索、导出，也能再回溯回去。')
        .fontSize(12)
        .fontColor(this.p.textMuted)
      Row({ space: 8 }) {
        TextInput({ text: this.label, placeholder: '书签说明（可不填）' })
          .maxLength(180)
          .layoutWeight(1)
          .onChange((v: string) => {
            this.label = v;
          })
          .id('timeline_label')
        Button('打书签')
          .fontSize(13)
          .height(34)
          .backgroundColor(this.p.accentPrimary)
          .fontColor(this.p.onAccent)
          .enabled(!this.busy && !this.working)
          .onClick(() => {
            this.bookmark();
          })
          .id('timeline_bookmark')
      }
      .width('100%')
      if (this.busy) {
        Text('有回合在跑或正在换气：等它结束再打书签、回溯。')
          .fontSize(12)
          .fontColor(this.p.warn)
      }
      if (this.err.length > 0) {
        Text(this.err)
          .fontSize(12)
          .fontColor(this.p.err)
          .id('timeline_error')
      }
      Scroll() {
        Column({ space: 8 }) {
          if (!this.loaded) {
            Text('读取中…')
              .fontSize(12)
              .fontColor(this.p.textMuted)
          } else if (this.list.length === 0) {
            Text('还没有检查点。')
              .fontSize(12)
              .fontColor(this.p.textMuted)
          }
          if (this.hiddenCount() > 0) {
            Text(`更早的 ${this.hiddenCount()} 个检查点`)
              .fontSize(13)
              .fontColor(this.p.accentPrimary)
              .onClick(() => {
                this.showAll = true;
              })
              .id('timeline_more')
          }
          ForEach(this.shown(), (cp: CheckpointItem) => {
            this.rowView(cp)
          }, (cp: CheckpointItem) => `${cp.checkpointId}|${cp.current}|${cp.frameCount}`)
        }
        .width('100%')
      }
      .layoutWeight(1)
      .width('100%')
      .align(Alignment.Top)

      // 回溯确认（两步的第二步之前）
      if (this.confirmOn) {
        Column({ space: 8 }) {
          Text('回溯到这个检查点？')
            .fontSize(15)
            .fontWeight(FontWeight.Bold)
            .fontColor(this.p.textPrimary)
          if (this.confirmNote.length > 0) {
            Text(this.confirmNote)
              .fontSize(12)
              .fontColor(this.p.warn)
          }
          Text(this.confirmText)
            .fontSize(13)
            .fontColor(this.p.textSecondary)
          Row({ space: 12 }) {
            Button('算了')
              .fontSize(13)
              .backgroundColor(this.p.surface2)
              .fontColor(this.p.textPrimary)
              .onClick(() => {
                this.confirmOn = false;
              })
            Button('回溯')
              .fontSize(13)
              .backgroundColor(this.p.warn)
              .fontColor(this.p.onAccent)
              .onClick(() => {
                this.rewind();
              })
              .id('rewind_confirm_ok')
          }
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
        .padding(12)
        .borderRadius(10)
        .backgroundColor(this.p.surface2)
        .border({ width: 1, color: this.p.warn })
        .id('rewind_confirm')
      }
    }
    .width('100%')
    .height('100%')
    .padding(16)
    .backgroundColor(this.p.surface0)
    .id('timeline_sheet')
  }
}
