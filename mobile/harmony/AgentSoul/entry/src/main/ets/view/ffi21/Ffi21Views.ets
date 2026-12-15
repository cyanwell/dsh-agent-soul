// FFI 21（契约 §1.21）的鸿蒙界面，照安卓 feat/ffi21-ui、iOS 5ea7a288：
// - HygieneView（A）：记忆页第四个页签「整理」，扫描 → 确认后隔离 → 已隔离的逐条 / 全部恢复；
// - PersonalitySection（B）：灵境页「性格」，五档气质预设和当前情绪；舞台底色在 stage/logic/EmotionTint.ets；
// - 审批原因（C）在 ChatView 的审批弹窗里。检索结果的「别再用这条」在 EchoSearchView。
import {
  EmotionInfo,
  EmotionPresetItem,
  EngineApi,
  HygieneEntryItem,
  HygieneSampleItem,
  HygieneScanInfo,
  describeError,
  hygieneScanned
} from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';
import { Palette, paletteFor } from '../../common/Theme';
import { StageMood } from '../../stage/logic/StageMood';
import { EmotionTint } from '../../stage/logic/EmotionTint';

// —— 文字规则（和安卓、iOS 同一套） ——

export function hygieneKindLabel(k: string): string {
  if (k === 'injection') {
    return '系统注入';
  }
  if (k === 'secondhand_transcript') {
    return '二手转录';
  }
  if (k === 'duplicate_ledger') {
    return '重复的旧记录';
  }
  if (k === 'manual') {
    return '手动隔离';
  }
  return k;
}

/** 净化以后核对：实际新隔离的和扫描时看到的不一样，给一句说明；一样给空串。 */
export function purifyMismatch(expected: number, added: number): string {
  if (added === expected) {
    return '';
  }
  if (added < expected) {
    return `扫描时看到 ${expected} 条，这次实际隔离了 ${added} 条：有的已经隔离过，或者扫描以后又有变化。`;
  }
  return `扫描时看到 ${expected} 条，这次实际隔离了 ${added} 条：扫描以后又多了一些。`;
}

// —— A 整理记忆 ——

@Component
export struct HygieneView {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @State scan: HygieneScanInfo | null = null;
  @State entries: HygieneEntryItem[] = [];
  @State scanning: boolean = false;
  @State note: string = '';
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.loadEntries();
  }

  async loadEntries(): Promise<void> {
    this.entries = await this.engine.hygieneQuarantined(100);
  }

  async runScan(): Promise<void> {
    this.scanning = true;
    this.scan = await this.engine.hygieneScan(5000);
    await this.loadEntries();
    this.scanning = false;
  }

  async purify(expected: number): Promise<void> {
    try {
      const added = await this.engine.hygienePurify(500);
      const m = purifyMismatch(expected, added);
      this.note = m.length > 0 ? m : `已隔离 ${added} 条，原话都还在，随时可以恢复`;
    } catch (e) {
      this.note = describeError(e as Error);
    }
    await this.runScan();
  }

  async restore(pointers: string[], all: boolean): Promise<void> {
    try {
      const n = await this.engine.hygieneRestore(pointers, all);
      this.note = `恢复了 ${n} 条`;
    } catch (e) {
      this.note = describeError(e as Error);
    }
    await this.loadEntries();
  }

  confirmPurify(total: number): void {
    AlertDialog.show({
      title: `隔离这 ${total} 条？`,
      message: '只是检索、主动想起、模型查资料时不再用它们；原话一个字不删。隔离以后在下面的列表里随时能恢复。',
      autoCancel: true,
      primaryButton: {
        value: '算了',
        action: () => {
        }
      },
      secondaryButton: {
        value: '隔离',
        action: () => {
          this.purify(total);
        }
      }
    });
  }

  @Builder
  sample(x: HygieneSampleItem, i: number) {
    Column({ space: 2 }) {
      Text(`${hygieneKindLabel(x.kind)} · ${x.pointer}`)
        .fontSize(11)
        .fontColor(this.p.warn)
      Text(x.preview)
        .fontSize(12)
        .fontColor(this.p.textPrimary)
      Text(x.reason)
        .fontSize(11)
        .fontColor(this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .id(`hygiene_sample_${i}`)
  }

  @Builder
  entry(x: HygieneEntryItem, i: number) {
    Row({ space: 6 }) {
      Column({ space: 2 }) {
        Text(`${hygieneKindLabel(x.kind)} · ${x.pointer}`)
          .fontSize(11)
          .fontColor(this.p.textSecondary)
        Text(x.reason)
          .fontSize(11)
          .fontColor(this.p.textMuted)
        Text(x.quarantinedAt.replace('T', ' ').substring(0, 16))
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }
      .alignItems(HorizontalAlign.Start)
      .layoutWeight(1)
      Text('恢复')
        .fontSize(13)
        .fontColor(this.p.accentPrimary)
        .onClick(() => {
          this.restore([x.pointer], false);
        })
        .id(`hygiene_restore_${i}`)
    }
    .width('100%')
    .id(`hygiene_entry_${i}`)
  }

  build() {
    Scroll() {
      Column({ space: 10 }) {
        Text('把检索里的杂音收起来：系统注入的文字、从别处转来的聊天记录、账本里重复的旧副本。只是检索不再用它们，原话一个字不删，随时能恢复。')
          .fontSize(12)
          .fontColor(this.p.textMuted)
        Button(this.scanning ? '扫描中…' : '扫描')
          .enabled(!this.scanning)
          .onClick(() => {
            this.runScan();
          })
          .id('hygiene_scan')
        if (this.note.length > 0) {
          Text(this.note)
            .fontSize(12)
            .fontColor(this.p.textSecondary)
        }
        if (this.scan !== null) {
          Column({ space: 8 }) {
            Text(`这次扫出来的（看了 ${(this.scan as HygieneScanInfo).scannedUnits} 条）`)
              .fontSize(14)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.p.textPrimary)
            Text(`系统注入 ${(this.scan as HygieneScanInfo).findings.injection} · 二手转录 ${(this.scan as HygieneScanInfo).findings.secondhandTranscript} · 重复的旧记录 ${(this.scan as HygieneScanInfo).findings.duplicateLedger}`)
              .fontSize(13)
              .fontColor(this.p.textPrimary)
              .id('hygiene_findings')
            if ((this.scan as HygieneScanInfo).nextCursor !== undefined) {
              Text('还没扫完：这一页先看到这么多。')
                .fontSize(11)
                .fontColor(this.p.textMuted)
            }
            ForEach((this.scan as HygieneScanInfo).samples, (x: HygieneSampleItem, i: number) => {
              this.sample(x, i)
            }, (x: HygieneSampleItem) => x.pointer)
            if (hygieneScanned((this.scan as HygieneScanInfo).findings) > 0) {
              Button(`隔离这 ${hygieneScanned((this.scan as HygieneScanInfo).findings)} 条`)
                .type(ButtonType.Capsule)
                .backgroundColor(this.p.surface2)
                .fontColor(this.p.textPrimary)
                .onClick(() => {
                  this.confirmPurify(hygieneScanned((this.scan as HygieneScanInfo).findings));
                })
                .id('hygiene_purify')
            } else {
              Text('没有要整理的。')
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
        Column({ space: 8 }) {
          Row() {
            Text(`已隔离（${this.entries.length}）`)
              .fontSize(14)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.p.textPrimary)
              .layoutWeight(1)
            if (this.entries.length > 0) {
              Text('全部恢复')
                .fontSize(13)
                .fontColor(this.p.accentPrimary)
                .onClick(() => {
                  this.restore([], true);
                })
                .id('hygiene_restore_all')
            }
          }
          .width('100%')
          if (this.entries.length === 0) {
            Text('还没有隔离的条目。')
              .fontSize(12)
              .fontColor(this.p.textMuted)
          }
          ForEach(this.entries, (x: HygieneEntryItem, i: number) => {
            this.entry(x, i)
          }, (x: HygieneEntryItem) => x.pointer)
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
    .id('hygiene_page')
  }
}

// —— B 性格 ——

@Component
export struct PersonalitySection {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @State emotion: EmotionInfo | null = null;
  @State presets: EmotionPresetItem[] = [];
  @State note: string = '';
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.reload();
  }

  /** 打开灵境页时拉一次（不轮询），顺手更新舞台底色。 */
  async reload(): Promise<void> {
    this.emotion = await this.engine.emotionState();
    this.presets = await this.engine.emotionPresets();
    if (this.emotion !== null) {
      const e = this.emotion as EmotionInfo;
      const tint: EmotionTint = { valence: e.valence, arousal: e.arousal, dominant: e.dominant };
      StageMood.setEmotion(tint);
    }
  }

  async pick(code: string): Promise<void> {
    try {
      await this.engine.setEmotionPreset(code);
      this.note = '';
    } catch (e) {
      this.note = describeError(e as Error);
    }
    await this.reload();
  }

  currentDescription(): string {
    for (const x of this.presets) {
      if (x.current) {
        return x.description;
      }
    }
    return '';
  }

  build() {
    Column({ space: 8 }) {
      Text('性格')
        .fontSize(15)
        .fontWeight(FontWeight.Bold)
        .fontColor(this.p.textPrimary)
      if (this.emotion !== null) {
        Text(`现在：${(this.emotion as EmotionInfo).dominantLabel} · 愉悦 ${(this.emotion as EmotionInfo).valence.toFixed(2)} · 激活 ${(this.emotion as EmotionInfo).arousal.toFixed(2)}`)
          .fontSize(12)
          .fontColor(this.p.textSecondary)
      }
      Flex({ wrap: FlexWrap.Wrap }) {
        ForEach(this.presets, (x: EmotionPresetItem) => {
          Text(x.label)
            .fontSize(13)
            .fontColor(x.current ? this.p.accentPrimary : this.p.textSecondary)
            .padding({ left: 12, right: 12, top: 6, bottom: 6 })
            .margin({ right: 8, bottom: 6 })
            .border({ width: 1, color: x.current ? this.p.accentPrimary : this.p.textMuted, radius: 14 })
            .onClick(() => {
              this.pick(x.code);
            })
            .id(`stage_preset_${x.code}`)
        }, (x: EmotionPresetItem) => `${x.code}|${x.current}`)
      }
      .width('100%')
      if (this.currentDescription().length > 0) {
        Text(this.currentDescription())
          .fontSize(11)
          .fontColor(this.p.textMuted)
      }
      if (this.note.length > 0) {
        Text(this.note)
          .fontSize(11)
          .fontColor(this.p.err)
      }
      Text('性格决定它的情绪起伏多快、多明显；灵境的笑意和红晕会带上一点当前情绪的底色。')
        .fontSize(11)
        .fontColor(this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('stage_personality')
  }
}
