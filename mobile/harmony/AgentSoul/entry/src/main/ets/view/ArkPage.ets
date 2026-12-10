// 设置 → 灵魂方舟：导出（G14，照安卓 Settings.kt 的 ArkScreen；契约 §1.7、§3.1 第 5 条）。
// 1. exportBundle()：拦不拦由引擎的密钥扫描决定。blocked 非空 = 扫到疑似密钥，整个拦下、一个字节都没写，这里只列位置；
// 2. 否则引擎把包打在缓存目录里：用系统文件选择器（DocumentViewPicker，保存模式）让用户选位置，复制过去；
// 3. 不论存成、取消还是出错，都删掉缓存里那份。
import picker from '@ohos.file.picker';
import fs from '@ohos.file.fs';
import { BusinessError } from '@ohos.base';
import { AppStatus, EngineApi, ExportResult, SecretHit, describeError } from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { DEFAULT_LEDGER_NAME, displayRef } from '../common/Logic';
import { Palette, paletteFor } from '../common/Theme';
import { ErrorLine } from './Widgets';

/** 被拦时最多列这么多处，其余写「还有 N 处」。 */
const BLOCKED_SHOWN: number = 20;

/** 字节数给人看：B / KB / MB。 */
export function sizeLabel(bytes: number): string {
  if (bytes < 1024) {
    return `${bytes} 字节`;
  }
  if (bytes < 1024 * 1024) {
    return `${(bytes / 1024).toFixed(1)} KB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function baseName(path: string): string {
  const i = path.lastIndexOf('/');
  const n = i >= 0 ? path.substring(i + 1) : path;
  return n.length > 0 ? n : 'agentsoul-ark.tar';
}

function removeQuietly(path: string): void {
  if (path.length === 0) {
    return;
  }
  try {
    fs.unlinkSync(path);
  } catch (e) {
    // 已经没了就算了
  }
}

/** 把缓存里的导出包复制到选择器给的位置（uri）。 */
async function copyOut(src: string, uri: string): Promise<void> {
  const dest = fs.openSync(uri, fs.OpenMode.READ_WRITE);
  try {
    await fs.copyFile(src, dest.fd);
  } finally {
    fs.closeSync(dest);
  }
}

@Component
export struct ArkPage {
  @StorageProp('isDark') isDark: boolean = false;
  @State working: boolean = false;
  @State notice: string = '';
  @State error: string = '';
  @State blocked: SecretHit[] = [];
  @State excluded: string[] = [];
  @State ledgerName: string = DEFAULT_LEDGER_NAME;
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  aboutToAppear(): void {
    this.engine.status().then((s: AppStatus) => {
      this.ledgerName = s.ledgerName.length > 0 ? s.ledgerName : DEFAULT_LEDGER_NAME;
    }).catch((err: Error) => {
      console.warn(`AgentSoul 取账本名出错：${err.message}`);
    });
  }

  async exportNow(): Promise<void> {
    this.working = true;
    this.error = '';
    this.blocked = [];
    this.excluded = [];
    this.notice = '正在打包……';
    let r: ExportResult;
    try {
      r = await this.engine.exportBundle();
    } catch (e) {
      this.notice = '';
      this.error = describeError(e as Error);
      this.working = false;
      return;
    }
    if (r.blocked.length > 0) {
      // 被拦：一个字节都没写，只列位置
      this.notice = '';
      this.blocked = r.blocked;
      this.working = false;
      return;
    }
    if (r.path.length === 0) {
      this.notice = '引擎没有给出导出包，没东西可存';
      this.working = false;
      return;
    }
    this.excluded = r.excluded;
    const size = sizeLabel(r.bytes);
    this.notice = `打包好了：${r.files} 个文件，${size}。选一个位置存出去……`;
    try {
      const viewPicker = new picker.DocumentViewPicker(getContext(this));
      const opt = new picker.DocumentSaveOptions();
      opt.newFileNames = [baseName(r.path)];
      const uris = await viewPicker.save(opt);
      if (uris.length === 0) {
        this.notice = `没有存（取消了）：${r.files} 个文件、${size} 的包已从缓存删掉，要的话再导一次`;
      } else {
        await copyOut(r.path, uris[0]);
        this.notice = `已导出 ${r.files} 个文件，共 ${size}`;
      }
    } catch (e) {
      this.notice = '';
      const code = (e as BusinessError).code;
      const why = code !== undefined ? `${(e as Error).message}（${code}）` : (e as Error).message;
      this.error = `存出去没成功：${why}。缓存里那份已删掉，可以再导一次`;
    }
    removeQuietly(r.path);
    this.working = false;
  }

  build() {
    NavDestination() {
      Scroll() {
        Column({ space: 12 }) {
          Column({ space: 8 }) {
            Text('导出（经系统文件选择器保存）')
              .fontSize(15)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.p.textPrimary)
            Text('只打包书房、账本、会话、hub、事件层；config/（密钥）永不出包。扫到任何密钥会整个拦下。')
              .fontSize(13)
              .fontColor(this.p.textSecondary)
            Text('这是手机端自己的备份格式，不是电脑端的方舟包；手机上暂时还没有导回的入口。')
              .fontSize(12)
              .fontColor(this.p.textMuted)
            Button(this.working ? '正在导出…' : '导出')
              .fontSize(14)
              .height(36)
              .backgroundColor(this.p.accentPrimary)
              .fontColor(this.p.onAccent)
              .enabled(!this.working)
              .onClick(() => {
                this.exportNow();
              })
              .id('export_button')
            if (this.notice.length > 0) {
              Text(this.notice)
                .fontSize(13)
                .fontColor(this.p.textSecondary)
                .id('export_notice')
            }
            if (this.blocked.length > 0) {
              Column({ space: 4 }) {
                Text(`导出被拦下：在 ${this.blocked.length} 处发现疑似密钥，一个字节都没写。`)
                  .fontSize(13)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.p.err)
                ForEach(this.blocked.slice(0, BLOCKED_SHOWN), (h: SecretHit) => {
                  Text(`· ${displayRef(h.location, this.ledgerName)}（${h.kind}）`)
                    .fontSize(12)
                    .fontColor(this.p.err)
                    .copyOption(CopyOptions.LocalDevice)
                }, (h: SecretHit, i: number) => `${i}|${h.location}|${h.kind}`)
                if (this.blocked.length > BLOCKED_SHOWN) {
                  Text(`还有 ${this.blocked.length - BLOCKED_SHOWN} 处没列出来`)
                    .fontSize(12)
                    .fontColor(this.p.err)
                }
                Text('为什么不导出：方舟包是要带出这台手机的，里面夹着密钥就等于把钥匙一起交出去，所以扫到就整个拦下。' +
                  '把上面这些地方的密钥删掉（API Key 请到「模型与供应商」里保存，那里只存加密后的密文，不会进包），再导一次。')
                  .fontSize(12)
                  .fontColor(this.p.textSecondary)
              }
              .alignItems(HorizontalAlign.Start)
              .width('100%')
              .id('export_blocked')
            }
            if (this.excluded.length > 0) {
              Text('没打进包的：' + this.excluded.join('、'))
                .fontSize(12)
                .fontColor(this.p.textMuted)
                .id('export_excluded')
            }
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')
          .padding(12)
          .backgroundColor(this.p.surface1)
          .borderRadius(this.p.cardRadius)

          ErrorLine({
            text: this.error,
            onDismiss: () => {
              this.error = '';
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
      .id('ark_page')
    }
    .title('灵魂方舟')
  }
}
