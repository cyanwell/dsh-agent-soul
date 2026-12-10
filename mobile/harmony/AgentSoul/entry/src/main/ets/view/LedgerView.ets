// 底栏「记忆」：账本列表（最近 100 行，新的在上）。账本只追加、不能改；长文折叠，可以展开全文。
import { EngineApi, LedgerRow, describeError } from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { DEFAULT_LEDGER_NAME, displayRef, ledgerTypeLabel } from '../common/Logic';
import { Palette, paletteFor } from '../common/Theme';
import { ErrorLine } from './Widgets';

/** 「#行号 · 类型 · 时间」，同步进来的写「来自 <电脑名>（电脑端第 N 行）」，本人签的写「人签」。 */
function rowMeta(r: LedgerRow): string {
  let s = `#${r.rowId} · ${ledgerTypeLabel(r.entryType)} · ${r.t}`;
  if (r.imported) {
    s += ' · ' + (r.origin ?? '导入');
    if (r.legacyLine !== undefined) {
      s += `（电脑端第 ${r.legacyLine} 行）`;
    }
  }
  if (r.byUser) {
    s += ' · 人签';
  }
  return s;
}

/** 一行账本：长文先折 6 行，点「展开全文」看全部（不截断原文）。 */
@Component
struct LedgerRowView {
  @StorageProp('isDark') isDark: boolean = false;
  @Prop row: LedgerRow = {
    rowId: 0, t: '', entryType: '', text: '', byUser: false, imported: false
  };
  @Prop ledgerName: string = '';
  @State expanded: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  long(): boolean {
    return this.row.text.length > 120 || this.row.text.split('\n').length > 6;
  }

  build() {
    Column({ space: 4 }) {
      Text(rowMeta(this.row))
        .fontSize(11)
        .fontColor(this.p.textMuted)
      Text(this.row.text)
        .fontSize(15)
        .fontColor(this.p.textPrimary)
        .maxLines(this.expanded ? 10000 : 6)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .copyOption(CopyOptions.LocalDevice)
      if (this.long()) {
        Text(this.expanded ? '收起' : '展开全文')
          .fontSize(12)
          .fontColor(this.p.accentPrimary)
          .onClick(() => {
            this.expanded = !this.expanded;
          })
          .id('expand_toggle')
      }
      if (this.row.ledgerRef !== undefined) {
        Text('引用：' + displayRef(this.row.ledgerRef as string, this.ledgerName))
          .fontSize(11)
          .fontColor(this.p.textSecondary)
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding({ top: 6, bottom: 6 })
    .id(`ledger_row_${this.row.rowId}`)
  }
}

@Component
export struct LedgerView {
  @StorageProp('isDark') isDark: boolean = false;
  @State rows: LedgerRow[] = [];
  @State total: number = 0;
  @State name: string = DEFAULT_LEDGER_NAME;
  @State error: string = '';
  @State loading: boolean = false;
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  aboutToAppear(): void {
    this.refresh();
  }

  async refresh(): Promise<void> {
    this.loading = true;
    try {
      const head = await this.engine.ledgerPage(0, 1);
      this.total = head.total;
      this.name = head.name;
      const after = head.total > 100 ? head.total - 100 : 0;
      const page = await this.engine.ledgerPage(after, 100);
      this.rows = page.rows.slice().reverse();
    } catch (e) {
      this.error = describeError(e as Error);
    }
    this.loading = false;
  }

  build() {
    Column() {
      Row() {
        Text(`${this.name} · 共 ${this.total} 行 · 只追加、不能改`)
          .fontSize(15)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
          .layoutWeight(1)
          .id('ledger_title')
        Button('刷新')
          .fontSize(13)
          .height(30)
          .backgroundColor(this.p.surface2)
          .fontColor(this.p.textPrimary)
          .onClick(() => {
            this.refresh();
          })
      }
      .width('100%')
      .padding({ left: 12, right: 12, top: 10, bottom: 6 })

      ErrorLine({
        text: this.error,
        onDismiss: () => {
          this.error = '';
        }
      })
        .padding({ left: 12, right: 12 })

      List({ space: 2 }) {
        if (this.rows.length === 0 && !this.loading) {
          ListItem() {
            Text('账本还是空的')
              .fontSize(14)
              .fontColor(this.p.textMuted)
          }
        }
        ForEach(this.rows, (r: LedgerRow) => {
          ListItem() {
            LedgerRowView({ row: r, ledgerName: this.name })
          }
        }, (r: LedgerRow) => `${r.rowId}`)
      }
      .divider({ strokeWidth: 1, color: this.p.surface2 })
      .layoutWeight(1)
      .width('100%')
      .padding({ left: 12, right: 12 })
      .id('ledger_list')
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.p.surface0)
  }
}
