// 主题页「社区主题」一节（U-14），照安卓 settings/CommunityThemeCard.kt：
// 导入 .soultheme 包或 manifest.json（系统文件选择器）→ 本地审核 → 报告（拦下 / 提醒 / 已忽略 / 未校验完整性）→ 导入；
// 和已导入的重名问一句覆盖；点一下应用（themeId = community:<id>），删除（删掉正在用的就回到跟随系统）；最多 8 套。
// 调试包多一个「从内置样本导入」。组件 id：community_section、community_import、community_sample、community_report、
// community_report_ok、community_overwrite、community_item_<id>、community_delete_<id>。
import fs from '@ohos.file.fs';
import picker from '@ohos.file.picker';
import util from '@ohos.util';
import BuildProfile from 'BuildProfile';
import { ALL_PALETTES, COMMUNITY_PREFIX, Palette, THEME_ID_KEY, paletteFor } from '../../common/Theme';
import {
  AuditIssue,
  CommunityTheme,
  SOULTHEME_MAX_BYTES,
  SoulthemeReport,
  auditSoultheme
} from '../../common/theme/SoulthemeAudit';
import {
  COMMUNITY_MAX,
  CommunityThemes,
  SAMPLE_SOULTHEME,
  communityPalette
} from '../../common/theme/CommunityThemes';

/** 审核报告的正文：拦下 / 提醒 / 已忽略 / 未校验完整性。 */
function reportText(r: SoulthemeReport): string {
  const lines: string[] = [];
  const t = r.theme;
  if (t !== undefined) {
    lines.push(`「${t.name}」 · ${t.isLight ? '浅色' : '深色'}` + (t.author.length > 0 ? ` · ${t.author}` : ''));
  }
  if (r.blockers.length > 0) {
    lines.push(`拦下（${r.blockers.length}）：`);
    r.blockers.slice(0, 12).forEach((i: AuditIssue) => {
      lines.push(`· ${i.message}（${i.code}）`);
    });
  }
  if (r.advisories.length > 0) {
    lines.push(`提醒（${r.advisories.length}）：`);
    r.advisories.slice(0, 8).forEach((i: AuditIssue) => {
      lines.push(`· ${i.message}`);
    });
  }
  if (r.ignored.length > 0) {
    lines.push(`已忽略（手机不加载）：${r.ignored.join('、')}`);
  }
  if (r.isPackage) {
    lines.push('未校验完整性：这一版不核对主题包的 sha256。');
  }
  return lines.join('\n');
}

@Component
export struct CommunityThemeSection {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageLink('themeId') themeId: string = '';
  /** CommunityThemes 每次改动加一：列表跟着重画。 */
  @StorageProp('communityRev') rev: number = 0;
  @State reportOn: boolean = false;
  @State reportOk: boolean = false;
  @State reportBody: string = '';
  @State overwriteOn: boolean = false;
  @State note: string = '';
  private pending: CommunityTheme | null = null;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  items(): CommunityTheme[] {
    // rev 参与计算：列表改了就重读
    return this.rev >= 0 ? CommunityThemes.get().list() : [];
  }

  runAudit(raw: string): void {
    const r = auditSoultheme(raw, ALL_PALETTES.map((x: Palette) => x.id));
    this.reportOk = r.blockers.length === 0 && r.theme !== undefined;
    this.pending = r.theme !== undefined ? r.theme : null;
    this.reportBody = reportText(r);
    this.reportOn = true;
  }

  async pick(): Promise<void> {
    let uris: string[] = [];
    try {
      const viewPicker = new picker.DocumentViewPicker(getContext(this));
      const opt = new picker.DocumentSelectOptions();
      opt.maxSelectNumber = 1;
      uris = await viewPicker.select(opt);
    } catch (e) {
      this.note = `没能打开文件选择器：${(e as Error).message}`;
      return;
    }
    if (uris.length === 0) {
      return;
    }
    try {
      const f = fs.openSync(uris[0], fs.OpenMode.READ_ONLY);
      // 多读 1 字节：超过 256 KB 的直接按「太大」处理，不把大文件整个读进内存
      const buf = new ArrayBuffer(SOULTHEME_MAX_BYTES + 1);
      let n = 0;
      try {
        n = fs.readSync(f.fd, buf);
      } finally {
        fs.closeSync(f);
      }
      const text = util.TextDecoder.create('utf-8').decodeWithStream(new Uint8Array(buf, 0, n));
      this.runAudit(text);
    } catch (e) {
      this.note = '读不出这个文件';
    }
  }

  importPending(): void {
    const t = this.pending;
    this.reportOn = false;
    if (t === null) {
      return;
    }
    if (CommunityThemes.get().exists(t.id)) {
      this.overwriteOn = true;
      return;
    }
    this.save(t);
  }

  save(t: CommunityTheme): void {
    this.note = CommunityThemes.get().save(t) ? `已导入「${t.name}」，点一下就能用` :
      `社区主题最多存 ${COMMUNITY_MAX} 套：先删掉一套再导入`;
  }

  remove(t: CommunityTheme): void {
    if (this.themeId === COMMUNITY_PREFIX + t.id) {
      this.themeId = '';
      AppStorage.setOrCreate<string>(THEME_ID_KEY, '');
    }
    CommunityThemes.get().delete(t.id);
    this.note = `已删除「${t.name}」`;
  }

  @Builder
  itemRow(t: CommunityTheme) {
    Row({ space: 12 }) {
      Row() {
        Column().width(16).height(28).backgroundColor(communityPalette(t).surface1)
        Column().width(16).height(28).backgroundColor(communityPalette(t).accentPrimary)
        Column().width(16).height(28).backgroundColor(communityPalette(t).textPrimary)
      }
      .borderRadius(6)
      .border({ width: 1, color: this.p.hairline })
      .clip(true)
      Column({ space: 2 }) {
        Text(t.name)
          .fontSize(15)
          .fontColor(this.p.textPrimary)
        Text([t.isLight ? '浅色' : '深色', '社区', t.author, t.version].filter((s: string) => s.length > 0).join(' · '))
          .fontSize(12)
          .fontColor(this.p.textSecondary)
      }
      .alignItems(HorizontalAlign.Start)
      .layoutWeight(1)
      if (this.themeId === COMMUNITY_PREFIX + t.id) {
        Text('✓')
          .fontSize(16)
          .fontColor(this.p.accentPrimary)
      }
      Text('删除')
        .fontSize(13)
        .fontColor(this.p.err)
        .onClick(() => {
          this.remove(t);
        })
        .id(`community_delete_${t.id}`)
    }
    .width('100%')
    .constraintSize({ minHeight: 48 })
    .padding({ left: 12, right: 12, top: 6, bottom: 6 })
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .onClick(() => {
      this.themeId = COMMUNITY_PREFIX + t.id;
      AppStorage.setOrCreate<string>(THEME_ID_KEY, COMMUNITY_PREFIX + t.id);
    })
    .id(`community_item_${t.id}`)
  }

  build() {
    Column({ space: 8 }) {
      Text(`社区主题（${this.items().length} / ${COMMUNITY_MAX}）`)
        .fontSize(13)
        .fontColor(this.p.textMuted)
        .margin({ top: 10 })
      ForEach(this.items(), (t: CommunityTheme) => {
        this.itemRow(t)
      }, (t: CommunityTheme) => `${t.id}|${t.name}|${this.rev}`)
      Row({ space: 12 }) {
        Button('导入主题包…')
          .fontSize(13)
          .height(32)
          .backgroundColor(this.p.surface2)
          .fontColor(this.p.textPrimary)
          .onClick(() => {
            this.pick();
          })
          .id('community_import')
        if (BuildProfile.DEBUG) {
          Text('从内置样本导入')
            .fontSize(13)
            .fontColor(this.p.accentPrimary)
            .onClick(() => {
              this.runAudit(SAMPLE_SOULTHEME);
            })
            .id('community_sample')
        }
      }
      if (this.note.length > 0) {
        Text(this.note)
          .fontSize(12)
          .fontColor(this.p.textSecondary)
      }
      Text('导入别人做的主题包（.soultheme 或 manifest.json）。导入前在本机审核文字对比度和结构，过了才能用；手机只用色板和圆角，背景图、字体、立绘不加载。')
        .fontSize(12)
        .fontColor(this.p.textMuted)
      if (this.reportOn) {
        Column({ space: 8 }) {
          Text(this.reportOk ? '审核通过' : '没有通过审核')
            .fontSize(15)
            .fontWeight(FontWeight.Bold)
            .fontColor(this.reportOk ? this.p.ok : this.p.err)
          Text(this.reportBody)
            .fontSize(12)
            .fontColor(this.p.textSecondary)
          Row({ space: 12 }) {
            Button(this.reportOk ? '算了' : '知道了')
              .fontSize(13)
              .backgroundColor(this.p.surface2)
              .fontColor(this.p.textPrimary)
              .onClick(() => {
                this.reportOn = false;
              })
            if (this.reportOk) {
              Button('导入')
                .fontSize(13)
                .backgroundColor(this.p.accentPrimary)
                .fontColor(this.p.onAccent)
                .onClick(() => {
                  this.importPending();
                })
                .id('community_report_ok')
            }
          }
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
        .padding(12)
        .borderRadius(10)
        .backgroundColor(this.p.surface2)
        .border({ width: 1, color: this.reportOk ? this.p.ok : this.p.err })
        .id('community_report')
      }
      if (this.overwriteOn) {
        Column({ space: 8 }) {
          Text('覆盖已导入的主题？')
            .fontSize(15)
            .fontWeight(FontWeight.Bold)
            .fontColor(this.p.textPrimary)
          Text(`已经有一套 id 为「${this.pending !== null ? (this.pending as CommunityTheme).id : ''}」的社区主题。覆盖后用新导入的色板，原来那套不保留。`)
            .fontSize(12)
            .fontColor(this.p.textSecondary)
          Row({ space: 12 }) {
            Button('算了')
              .fontSize(13)
              .backgroundColor(this.p.surface2)
              .fontColor(this.p.textPrimary)
              .onClick(() => {
                this.overwriteOn = false;
              })
            Button('覆盖')
              .fontSize(13)
              .backgroundColor(this.p.warn)
              .fontColor(this.p.onAccent)
              .onClick(() => {
                this.overwriteOn = false;
                if (this.pending !== null) {
                  this.save(this.pending as CommunityTheme);
                }
              })
              .id('community_overwrite')
          }
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
        .padding(12)
        .borderRadius(10)
        .backgroundColor(this.p.surface2)
        .border({ width: 1, color: this.p.warn })
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .id('community_section')
  }
}
