// 账本概况和按类型筛选（F10 / F14，照安卓 ui/ledger/LedgerKit.kt 的 LedgerStatsCard、LedgerFilterBar）。
// 概况：总行数、本机写的 / 导入的、最早 / 最新、当前主导，和未结台账（同电脑端活体页「未结的活」：承诺 + 搁置；
// 放了 7 天以上还没结的算陈账，用警示色）。按类型的计数就写在筛选片上：点一下只看这一类，再点取消。
import { LedgerStatsInfo, TypeCountInfo } from '../../engine/EngineApi';
import { displayRef, ledgerTypeLabel } from '../../common/Logic';
import { Palette, paletteFor } from '../../common/Theme';
import { MemBadge, MemChip, MemRefTag } from './MemWidgets';

/** 筛选片的类型顺序（同电脑端《墨》账本管理）：承诺、搁置带未结数，排前面。 */
export const LEDGER_FILTER_TYPES: string[] = ['fact', 'promise', 'shelved', 'gain', 'loss', 'lead', 'persona', 'container'];

/** 还没读到统计时的占位。 */
export function emptyLedgerStats(): LedgerStatsInfo {
  const s: LedgerStatsInfo = {
    total: 0,
    local: 0,
    imported: 0,
    byType: [],
    openPromises: 0,
    openShelved: 0,
    staleOpen: 0
  };
  return s;
}

/** ISO 时间只留到分钟：`2026-10-01T10:02:00+08:00` 显示成 `2026-10-01 10:02`。认不出的原样（同安卓 shortTime）。 */
export function ledgerTime(iso: string): string {
  if (iso.length >= 16 && iso.charAt(10) === 'T') {
    return iso.substring(0, 10) + ' ' + iso.substring(11, 16);
  }
  return iso;
}

@Component
export struct LedgerStatsCard {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  @Prop stats: LedgerStatsInfo = emptyLedgerStats();
  @Prop loaded: boolean = false;
  @Prop ledgerName: string = '';
  /** 当前按哪种类型筛；空串 = 全部。 */
  @Prop filterType: string = '';
  /** 点了类型片：传类型代码，空串 = 全部（再点一次已选中的也传空串）。 */
  onType: (entryType: string) => void = (entryType: string) => {};
  /** 点了门牌（当前主导那一行），交出去的是门牌原文。 */
  onOpenRef: (ptr: string) => void = (ptr: string) => {};

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  /** 筛选片列哪些类型：固定的八种，再加上统计里多出来的（以后内核加了类型也筛得到，排最后）。 */
  typeList(): string[] {
    const extra: string[] = this.stats.byType
      .map((t: TypeCountInfo) => t.entryType)
      .filter((t: string) => !LEDGER_FILTER_TYPES.includes(t));
    extra.sort();
    return LEDGER_FILTER_TYPES.concat(extra);
  }

  countOf(entryType: string): number {
    const f = this.stats.byType.find((t: TypeCountInfo) => t.entryType === entryType);
    return f !== undefined ? f.count : 0;
  }

  chipLabel(entryType: string): string {
    let s = `${ledgerTypeLabel(entryType)} ${this.countOf(entryType)}`;
    if (entryType === 'promise') {
      s += ` · 未结 ${this.stats.openPromises}`;
    } else if (entryType === 'shelved') {
      s += ` · 未结 ${this.stats.openShelved}`;
    }
    return s;
  }

  spanLine(): string {
    const parts: string[] = [];
    if (this.stats.firstT !== undefined) {
      parts.push(`最早 ${ledgerTime(this.stats.firstT)}`);
    }
    if (this.stats.lastT !== undefined) {
      parts.push(`最新 ${ledgerTime(this.stats.lastT)}`);
    }
    return parts.join(' · ');
  }

  leadPtr(): string {
    return this.stats.currentLeadRow !== undefined ? `墨:${this.stats.currentLeadRow}` : '';
  }

  build() {
    Column({ space: 6 }) {
      Text('账本概况')
        .fontSize(15)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      if (!this.loaded) {
        Text('读取中…')
          .fontSize(12)
          .fontColor(this.p.textMuted)
      } else {
        Text(`共 ${this.stats.total} 行 · 本机写的 ${this.stats.local} · 导入的 ${this.stats.imported}`)
          .fontSize(12)
          .fontColor(this.p.textSecondary)
          .id('ledger_stats_total')
        if (this.spanLine().length > 0) {
          Text(this.spanLine())
            .fontSize(12)
            .fontColor(this.p.textSecondary)
            .id('ledger_stats_span')
        }
        Row({ space: 4 }) {
          Text('当前主导：')
            .fontSize(12)
            .fontColor(this.p.textSecondary)
          if (this.leadPtr().length > 0) {
            MemRefTag({
              ptr: this.leadPtr(),
              label: displayRef(this.leadPtr(), this.ledgerName),
              tagId: 'ledger_stats_lead_ref',
              onOpen: (ptr: string) => {
                this.onOpenRef(ptr);
              }
            })
          } else {
            Text('还没有（先写一条「主导」）')
              .fontSize(12)
              .fontColor(this.p.textMuted)
          }
        }
        .id('ledger_stats_lead')
        Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) {
          Text('未结台账')
            .fontSize(12)
            .fontColor(this.p.textSecondary)
            .margin({ right: 6, bottom: 4 })
          MemBadge({
            text: `承诺 ${this.stats.openPromises}`,
            badgeColor: this.stats.openPromises > 0 ? this.p.info : this.p.textMuted,
            badgeId: 'ledger_open_promises'
          })
          MemBadge({
            text: `搁置 ${this.stats.openShelved}`,
            badgeColor: this.stats.openShelved > 0 ? this.p.info : this.p.textMuted,
            badgeId: 'ledger_open_shelved'
          })
          MemBadge({
            text: this.stats.staleOpen > 0 ? `陈账 ${this.stats.staleOpen}（放了 7 天以上还没结）` : '没有陈账',
            badgeColor: this.stats.staleOpen > 0 ? this.p.warn : this.p.ok,
            badgeId: 'ledger_open_stale'
          })
        }
        .width('100%')
        .id('ledger_stats_open')

        Text('按类型（点一下只看这一类，再点取消）')
          .fontSize(12)
          .fontColor(this.p.textMuted)
          .margin({ top: 4 })
        Flex({ wrap: FlexWrap.Wrap }) {
          MemChip({
            label: `全部 ${this.stats.total}`,
            selected: this.filterType.length === 0,
            chipId: 'ledger_filter_all',
            onTap: () => {
              this.onType('');
            }
          })
          ForEach(this.typeList(), (t: string) => {
            MemChip({
              label: this.chipLabel(t),
              selected: this.filterType === t,
              off: this.filterType !== t && this.countOf(t) === 0,
              chipId: `ledger_filter_${t}`,
              onTap: () => {
                this.onType(this.filterType === t ? '' : t);
              }
            })
          }, (t: string) => `${t}|${this.chipLabel(t)}|${this.filterType === t ? 1 : 0}`)
        }
        .width('100%')
        .id('ledger_filters')
        if (this.filterType === 'promise' || this.filterType === 'shelved') {
          Text('内核只给未结的数量，分不出是哪几条没结：这里列的是这一类的全部条目。')
            .fontSize(11)
            .fontColor(this.p.textMuted)
            .id('ledger_filter_note')
        }
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .margin({ top: 6, bottom: 6 })
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('ledger_stats')
  }
}
