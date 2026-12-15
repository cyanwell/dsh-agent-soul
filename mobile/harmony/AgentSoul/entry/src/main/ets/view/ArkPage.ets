// 设置 → 灵魂方舟（照安卓 Settings.kt 的 ArkScreen 和 ark/ArkRestore.kt；契约 §1.7、§1.17 E、§3.1 第 5 条）。
// 一、导出（G14）：
//   1. exportBundle(label)：可选备注。拦不拦由引擎的密钥扫描决定：blocked 非空 = 扫到疑似密钥，整个拦下、一个字节都没写，这里只列位置；
//   2. 否则引擎把包打在缓存目录里：用系统文件选择器（DocumentViewPicker，保存模式）让用户选位置，复制过去；
//      存成以后显示清单 manifest.json 的 sha256，能复制（还原时用它核对包有没有被改过）；
//   3. 不论存成、取消还是出错，都删掉缓存里那份。
// 二、从文件还原（C22）：选文件（DocumentViewPicker，选择模式）→ 复制进 <cacheDir>/agentsoul/ark-import/（保留扩展名）
//   → arkVerify 显示报告 → 先演练（dryRun）→ 确认框 → arkRestore。
//   - 电脑端账本（mo-ledger.jsonl）：当场并进，显示导入、跳过的行数，不用重启；
//   - 手机导出包：返回 restartRequired，直接调 EngineHolder.restartEngine()，页面上显示进度（ark_restarting → ark_restarted），
//     失败写原因、给「再试一次」（ark_restart_retry）。重启时全局等待层（pages/Index.ets）盖在上面；
//   - backupPath 只说目录名（数据目录旁边的哪个文件夹），不显示本机绝对路径；
//   - 复制进来的文件用完就删（还原后、校验不过、换文件、不还原了、离开页面）。
import picker from '@ohos.file.picker';
import fs from '@ohos.file.fs';
import pasteboard from '@ohos.pasteboard';
import promptAction from '@ohos.promptAction';
import { BusinessError } from '@ohos.base';
import {
  ARK_IMPORT_SUBDIR,
  AppStatus,
  ArkRestoreInfo,
  ArkVerifyInfo,
  BundleType,
  EXPORT_LABEL_MAX_CHARS,
  EngineApi,
  EngineError,
  ExportResult,
  ReadOnlyKind,
  SecretHit,
  describeError
} from '../engine/EngineApi';
import { readOnlyState } from '../engine/EngineBus';
import { getEngine, lastReopenInfo, restartEngine } from '../engine/EngineHolder';
import { DEFAULT_LEDGER_NAME, displayRef } from '../common/Logic';
import { Palette, paletteFor } from '../common/Theme';
import { isoFull } from './soul/SoulFormat';
import { ErrorLine } from './Widgets';

/** 被拦时最多列这么多处，其余写「还有 N 处」。 */
const BLOCKED_SHOWN: number = 20;
/** 问题最多列这么多条。 */
const PROBLEMS_SHOWN: number = 20;

/** 手机导出包还原后重启引擎的进度（同安卓 ArkRestart）。 */
const RESTART_NONE: number = 0;
const RESTART_RUNNING: number = 1;
const RESTART_DONE: number = 2;
const RESTART_FAILED: number = 3;

const EMPTY_VERIFY: ArkVerifyInfo = {
  kind: BundleType.Unknown, ok: false, files: 0, bytes: 0, ledgerRows: 0, sessions: 0, problems: [], blocked: []
};
const EMPTY_RESTORE: ArkRestoreInfo = {
  kind: BundleType.Unknown, dryRun: true, importedRows: 0, skippedRows: 0, restoredFiles: 0, restartRequired: false, problems: []
};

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

/** 还原前的旧数据挪去的目录名里带的标记（内核 restore.rs 起名「<数据根>.before-restore-<时间>」）。 */
const BACKUP_MARK: string = '.before-restore-';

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

/** 选择器给的 uri → 给人看的文件名（最后一段，解开百分号编码）。 */
function displayNameOf(uri: string): string {
  let s = uri;
  const q = s.indexOf('?');
  if (q >= 0) {
    s = s.substring(0, q);
  }
  const i = s.lastIndexOf('/');
  let n = i >= 0 ? s.substring(i + 1) : s;
  try {
    n = decodeURIComponent(n);
  } catch (e) {
    // 解不开就用原样
  }
  return n.length > 0 ? n : '选中的文件';
}

/** 复制进缓存后的文件名：只留安全字符，保留原扩展名（.tar / .jsonl …），加 import- 前缀。 */
function stagedName(shown: string): string {
  const m = shown.match(/(\.[A-Za-z0-9]{1,12})$/);
  const ext = m !== null ? m[1] : '';
  const stem = shown.substring(0, shown.length - ext.length);
  let safe = stem.replace(/[^A-Za-z0-9._-]/g, '_').replace(/^[._-]+/, '').replace(/[._-]+$/, '');
  if (safe.length > 60) {
    safe = safe.substring(safe.length - 60);
  }
  return `import-${safe.length > 0 ? safe : 'file'}${ext}`;
}

/** 清掉上次没删干净的（比如复制到一半 App 被杀），再建好导入目录。 */
function resetImportDir(dir: string): void {
  try {
    if (fs.accessSync(dir)) {
      fs.rmdirSync(dir);
    }
  } catch (e) {
    console.warn(`AgentSoul 清理方舟导入目录出错：${(e as Error).message}`);
  }
  fs.mkdirSync(dir, true);
}

/** 种类的中文名（同安卓 bundleKindLabel）。 */
function bundleKindLabel(k: BundleType): string {
  if (k === BundleType.MobileExport) {
    return '手机导出包';
  }
  if (k === BundleType.DesktopLedgerJsonl) {
    return '电脑端账本文件（mo-ledger.jsonl）';
  }
  return '认不出来';
}

/** 认得出来、校验也过了，才给还原按钮。 */
function restorable(r: ArkVerifyInfo): boolean {
  return r.kind !== BundleType.Unknown && r.ok;
}

/** 引擎只读时的说明（契约 §1.17 E：整体只读时还原报 ReadOnly）。 */
function readOnlyText(code: string, detail: string): string {
  const head = code.length > 0 ? `${code}：${detail}` : detail;
  return `引擎现在是只读的（${head}），不让写任何东西，所以不能还原。只读一般是数据目录出了问题，原因见页面顶部的只读横幅。` +
    '照它处理好，再把 App 彻底关掉再打开；只读解除了再来还原。';
}

function errorWhy(e: Error): string {
  const code = (e as BusinessError).code;
  return code !== undefined ? `${e.message}（${code}）` : e.message;
}

@Component
export struct ArkPage {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** EngineHolder.ENGINE_GENERATION_KEY：引擎代数，变了就重取账本名、重查只读（还原结果和重启进度留着）。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') generation: number = 0;
  // —— 导出 ——
  @State working: boolean = false;
  @State notice: string = '';
  @State error: string = '';
  @State blocked: SecretHit[] = [];
  @State excluded: string[] = [];
  @State ledgerName: string = DEFAULT_LEDGER_NAME;
  /** 导出备注（可不填）。 */
  @State label: string = '';
  /** 上一次存成的导出：文件数（< 0 = 还没有）、大小、备注、清单的 sha256。 */
  @State exportedFiles: number = -1;
  @State exportedSize: string = '';
  @State exportedLabel: string = '';
  @State exportedSha: string = '';
  // —— 从文件还原 ——
  /** 正在做的事（检查、演练、还原）给人看的一句；空串 = 闲着。 */
  @State busy: string = '';
  /** 正在复制进来的文件名；空串 = 没在复制。 */
  @State copying: string = '';
  /** 选中文件的显示名。 */
  @State picked: string = '';
  @State restoreError: string = '';
  /** 只读说明：校验时查到整体只读，或者还原时撞上只读。非空时不给还原。 */
  @State readOnly: string = '';
  @State verify: ArkVerifyInfo = EMPTY_VERIFY;
  @State hasVerify: boolean = false;
  @State dry: ArkRestoreInfo = EMPTY_RESTORE;
  @State hasDry: boolean = false;
  @State result: ArkRestoreInfo = EMPTY_RESTORE;
  @State hasResult: boolean = false;
  @State restartPhase: number = RESTART_NONE;
  /** 重启成功后的换根说明。 */
  @State restartNote: string = '';
  /** 重启没成功的原因。 */
  @State restartError: string = '';
  /** 重启时的收尾情况（EngineHolder.lastReopenInfo）：取消了几个回合、有没有任务超时被放下；空串 = 没什么要说的。 */
  @State restartDetail: string = '';
  @State confirmOpen: boolean = false;
  /** 还原前挪出去的旧数据已经删掉了。 */
  @State backupDeleted: boolean = false;
  /** 复制进缓存的那份（绝对路径，只给引擎用，不显示）；空串 = 没有。 */
  private staged: string = '';
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.loadLedgerName();
  }

  aboutToDisappear(): void {
    this.dropStaged();
  }

  onGeneration(): void {
    this.loadLedgerName();
    if (this.hasVerify) {
      this.checkReadOnly();
    }
    // 重启是在别处（全局阻挡层的「再试一次」）成功的：这里也改成「已经重开」
    if (this.restartPhase === RESTART_FAILED || this.restartPhase === RESTART_RUNNING) {
      const note = this.engine.lastRestoreNote();
      this.restartNote = note !== null ? note : '';
      this.restartError = '';
      this.restartDetail = this.reopenDetail();
      this.restartPhase = RESTART_DONE;
    }
  }

  /** 最近一次重启的收尾情况，说成一句话；没什么要说的返回空串。 */
  reopenDetail(): string {
    const info = lastReopenInfo();
    if (info === null) {
      return '';
    }
    const parts: string[] = [];
    if (info.cancelledTurns > 0) {
      parts.push(`重启时取消了 ${info.cancelledTurns} 个正在跑的回合`);
    }
    if (info.forced) {
      parts.push('有任务没在时限内收尾、被强行放下：没写完的那一步会出现在待续跑里');
    }
    return parts.length > 0 ? `${parts.join('；')}。` : '';
  }

  loadLedgerName(): void {
    this.engine.status().then((s: AppStatus) => {
      this.ledgerName = s.ledgerName.length > 0 ? s.ledgerName : DEFAULT_LEDGER_NAME;
    }).catch((err: Error) => {
      console.warn(`AgentSoul 取账本名出错：${err.message}`);
    });
  }

  // —— 导出 ——

  async exportNow(): Promise<void> {
    const l = this.label.trim();
    this.working = true;
    this.error = '';
    this.blocked = [];
    this.excluded = [];
    this.exportedFiles = -1;
    this.notice = '正在打包……';
    let r: ExportResult;
    try {
      r = await this.engine.exportBundle(l.length > 0 ? l : undefined);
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
        this.notice = '';
        this.exportedFiles = r.files;
        this.exportedSize = size;
        this.exportedLabel = l;
        this.exportedSha = r.manifestSha256 !== undefined ? r.manifestSha256 : '';
      }
    } catch (e) {
      this.notice = '';
      this.error = `存出去没成功：${errorWhy(e as Error)}。缓存里那份已删掉，可以再导一次`;
    }
    removeQuietly(r.path);
    this.working = false;
  }

  async copySha(): Promise<void> {
    try {
      const data = pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, this.exportedSha);
      await pasteboard.getSystemPasteboard().setData(data);
      promptAction.showToast({ message: '已复制 sha256' });
    } catch (e) {
      promptAction.showToast({ message: `没能复制：${(e as Error).message}` });
    }
  }

  // —— 从文件还原 ——

  dropStaged(): void {
    removeQuietly(this.staged);
    this.staged = '';
  }

  clearReports(): void {
    this.verify = EMPTY_VERIFY;
    this.hasVerify = false;
    this.dry = EMPTY_RESTORE;
    this.hasDry = false;
    this.result = EMPTY_RESTORE;
    this.hasResult = false;
    this.readOnly = '';
    this.picked = '';
    this.restartPhase = RESTART_NONE;
    this.restartNote = '';
    this.restartError = '';
    this.restartDetail = '';
    this.confirmOpen = false;
  }

  checkReadOnly(): void {
    const ro = readOnlyState();
    this.readOnly = ro !== null && ro.level === ReadOnlyKind.Whole ? readOnlyText(ro.code, ro.reason) : '';
  }

  /** 演练 / 还原出错：撞上只读就写只读说明（不给还原），别的写进错误行。 */
  onRestoreError(e: Error): void {
    // ReadOnly 错误翻译后的 message 以「只读：」开头，code 是引擎给的只读原因码
    if (e instanceof EngineError && e.message.startsWith('只读')) {
      this.readOnly = readOnlyText(e.code, e.message.replace(/^只读：/, ''));
    } else {
      this.restoreError = describeError(e);
    }
  }

  /** 选文件 → 复制进缓存 → arkVerify 只读检查。 */
  async pick(): Promise<void> {
    this.restoreError = '';
    let uris: string[] = [];
    try {
      const viewPicker = new picker.DocumentViewPicker(getContext(this));
      const opt = new picker.DocumentSelectOptions();
      opt.maxSelectNumber = 1;
      uris = await viewPicker.select(opt);
    } catch (e) {
      this.restoreError = `没能打开文件选择器：${errorWhy(e as Error)}`;
      return;
    }
    if (uris.length === 0) {
      // 取消了：原来的报告留着
      return;
    }
    const uri = uris[0];
    this.dropStaged();
    this.clearReports();
    const shown = displayNameOf(uri);
    this.picked = shown;
    const dir = `${getContext(this).cacheDir}/${ARK_IMPORT_SUBDIR}`;
    const dest = `${dir}/${stagedName(shown)}`;
    this.copying = shown;
    try {
      resetImportDir(dir);
      const src = fs.openSync(uri, fs.OpenMode.READ_ONLY);
      try {
        await fs.copyFile(src.fd, dest);
      } finally {
        fs.closeSync(src);
      }
    } catch (e) {
      removeQuietly(dest);
      this.copying = '';
      this.restoreError = `没能把文件复制进来：${errorWhy(e as Error)}`;
      return;
    }
    this.copying = '';
    this.staged = dest;
    this.busy = '正在检查……';
    let report: ArkVerifyInfo;
    try {
      report = await this.engine.arkVerify(dest);
    } catch (e) {
      this.dropStaged();
      this.busy = '';
      this.restoreError = describeError(e as Error);
      return;
    }
    this.busy = '';
    this.verify = report;
    this.hasVerify = true;
    this.checkReadOnly();
    // 认不出来或者校验没过：不给还原，复制的那份也就用不上了
    if (!restorable(report)) {
      this.dropStaged();
    }
  }

  /** 演练：只校验、只统计，一个字节都不写。 */
  async dryRun(): Promise<void> {
    if (this.staged.length === 0) {
      return;
    }
    this.restoreError = '';
    this.hasDry = false;
    this.busy = '正在演练……';
    try {
      this.dry = await this.engine.arkRestore(this.staged, true);
      this.hasDry = true;
    } catch (e) {
      this.onRestoreError(e as Error);
    }
    this.busy = '';
  }

  /** 真的还原（用户在确认框里点了确认才调）。成功后删掉缓存里那份；失败了留着，处理好可以再试。 */
  async restore(): Promise<void> {
    const path = this.staged;
    if (path.length === 0) {
      return;
    }
    this.restoreError = '';
    this.busy = '正在还原……';
    let r: ArkRestoreInfo;
    try {
      r = await this.engine.arkRestore(path, false);
    } catch (e) {
      this.busy = '';
      this.onRestoreError(e as Error);
      return;
    }
    this.busy = '';
    this.result = r;
    this.hasResult = true;
    this.backupDeleted = false;
    this.dropStaged();
    if (r.restartRequired) {
      promptAction.showToast({ message: '还原已备好，正在重启引擎' });
      await this.restartNow();
    } else if (r.problems.length === 0) {
      promptAction.showToast({ message: `已并进 ${r.importedRows} 行` });
    }
  }

  /**
   * 关掉引擎再打开（契约 §1.17 H）：新引擎打开时才把现在的数据挪去备份、换上包里的。
   * 在跑的回合会被取消；别的页面收到引擎代数变化会自己整页重载。重启时全局等待层盖在上面。
   */
  async restartNow(): Promise<void> {
    this.restartPhase = RESTART_RUNNING;
    this.restartError = '';
    this.restartDetail = '';
    try {
      const note = await restartEngine();
      this.restartNote = note !== null ? note : '';
      this.restartDetail = this.reopenDetail();
      this.restartPhase = RESTART_DONE;
    } catch (e) {
      this.restartError = describeError(e as Error);
      this.restartPhase = RESTART_FAILED;
    }
  }

  /** 不还原了：删掉复制的那份，清掉报告。 */
  clearAll(): void {
    this.dropStaged();
    this.clearReports();
    this.restoreError = '';
  }

  isMobileBundle(): boolean {
    return this.verify.kind === BundleType.MobileExport;
  }

  manifestText(): string {
    const m = this.verify.manifestOk;
    if (m === undefined) {
      return '没有清单';
    }
    return m ? '每个文件的 sha256 都对得上' : '对不上：包可能坏了或被改过';
  }

  pickEnabled(): boolean {
    return this.busy.length === 0 && this.copying.length === 0 && this.restartPhase !== RESTART_RUNNING;
  }

  verifyLabel(): string {
    const l = this.verify.label;
    return l !== undefined && l.trim().length > 0 ? l : '（没写）';
  }

  /** 备份目录只给目录名（数据目录旁边的 `<数据根>.before-restore-<时间>`）；没有是空串。不显示本机绝对路径。 */
  backupName(): string {
    const b = this.result.backupPath;
    return b !== undefined && b.trim().length > 0 ? baseName(b.trim()) : '';
  }

  /**
   * 删掉还原前挪出去的旧数据，先弹确认框。手机上用户看不到 App 数据目录，不给这个按钮就删不掉，空间一直占着。
   * 三道保护：引擎已经用新数据重开；目录名带 `.before-restore-`；目录就在数据根旁边（filesDir 下一层），别处的一概不删。
   */
  askDeleteBackup(): void {
    promptAction.showDialog({
      title: '删掉还原前的旧数据？',
      message: '这份备份是还原前手机上的书房、账本和会话。删了就找不回来；先在对话、记忆里看看还原来的数据对不对，确认没问题再删。',
      buttons: [
        { text: '先留着', color: this.p.textSecondary },
        { text: '删掉', color: this.p.err }
      ]
    }).then((r: promptAction.ShowDialogSuccessResponse) => {
      if (r.index === 1) {
        this.deleteBackup();
      }
    }).catch(() => {
      // 点了空白处关掉：当作先留着
    });
  }

  async deleteBackup(): Promise<void> {
    const raw = this.result.backupPath;
    const path = raw !== undefined ? raw.trim().replace(/\/+$/, '') : '';
    const home = getContext(this).filesDir.replace(/\/+$/, '');
    const slash = path.lastIndexOf('/');
    const parent = slash > 0 ? path.substring(0, slash) : '';
    let isDir = false;
    try {
      isDir = path.length > 0 && fs.statSync(path).isDirectory();
    } catch (e) {
      isDir = false;
    }
    if (this.restartPhase !== RESTART_DONE || !isDir || parent !== home || !baseName(path).includes(BACKUP_MARK)) {
      promptAction.showToast({ message: '没删：这不是还原留下的备份目录，或者引擎还没重开' });
      return;
    }
    try {
      await fs.rmdir(path);
      this.backupDeleted = true;
      promptAction.showToast({ message: '旧数据的备份已删掉' });
    } catch (e) {
      promptAction.showToast({ message: `没删干净，可以再试一次：${(e as BusinessError).message}` });
    }
  }

  // —— 界面 ——

  @Builder
  cardTitle(text: string) {
    Text(text)
      .fontSize(15)
      .fontWeight(FontWeight.Medium)
      .fontColor(this.p.textPrimary)
  }

  /** 一行「名目：值」。 */
  @Builder
  field(label: string, value: string) {
    Row() {
      Text(`${label}：`)
        .fontSize(13)
        .fontColor(this.p.textSecondary)
      Text(value)
        .fontSize(13)
        .fontColor(this.p.textPrimary)
        .layoutWeight(1)
    }
    .alignItems(VerticalAlign.Top)
    .width('100%')
  }

  @Builder
  exportCard() {
    Column({ space: 8 }) {
      this.cardTitle('导出（经系统文件选择器保存）')
      Text('只打包书房、账本、会话、hub、事件层；config/（密钥）永不出包。扫到任何密钥会整个拦下。')
        .fontSize(13)
        .fontColor(this.p.textSecondary)
      Text('这是手机端自己的备份格式，不是电脑端的方舟包；要导回，用下面的「从文件还原」。')
        .fontSize(12)
        .fontColor(this.p.textMuted)
      TextInput({ text: this.label, placeholder: '备注（可不填），比如：换机前' })
        .maxLength(EXPORT_LABEL_MAX_CHARS)
        .onChange((v: string) => {
          this.label = v;
        })
        .id('export_label')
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
      if (this.exportedFiles >= 0) {
        Text(`已导出 ${this.exportedFiles} 个文件，共 ${this.exportedSize}` +
          (this.exportedLabel.length > 0 ? `，备注「${this.exportedLabel}」` : '') + '。')
          .fontSize(13)
          .fontColor(this.p.ok)
          .id('export_done')
        if (this.exportedSha.length > 0) {
          Text('清单 manifest.json 的 sha256（还原时用它核对包有没有被改过）：')
            .fontSize(12)
            .fontColor(this.p.textSecondary)
          Text(this.exportedSha)
            .fontSize(12)
            .fontFamily('monospace')
            .fontColor(this.p.textPrimary)
            .copyOption(CopyOptions.LocalDevice)
            .width('100%')
            .id('export_manifest_sha')
          Button('复制')
            .fontSize(12)
            .height(28)
            .backgroundColor(this.p.surface2)
            .fontColor(this.p.textPrimary)
            .onClick(() => {
              this.copySha();
            })
            .id('export_sha_copy')
        }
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
  }

  /** arkVerify 的报告。 */
  @Builder
  verifyView() {
    Column({ space: 4 }) {
      Divider()
        .color(this.p.hairline)
      Row({ space: 8 }) {
        Text('检查结果')
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
        Text(restorable(this.verify) ? '可以还原' : '不能还原')
          .fontSize(12)
          .fontColor(restorable(this.verify) ? this.p.ok : this.p.err)
          .padding({ left: 6, right: 6, top: 1, bottom: 1 })
          .border({ width: 1, color: restorable(this.verify) ? this.p.ok : this.p.err, radius: 8 })
          .id('ark_verify_badge')
      }
      if (this.picked.length > 0) {
        this.field('文件', this.picked)
      }
      this.field('种类', bundleKindLabel(this.verify.kind))
      if (this.verify.kind === BundleType.Unknown) {
        Text('认不出这个文件。只认本 App 导出的方舟包，和电脑端方舟里的 mo-ledger.jsonl。')
          .fontSize(12)
          .fontColor(this.p.err)
      }
      this.field('备注', this.verifyLabel())
      this.field('创建时间', isoFull(this.verify.createdAt))
      this.field('大小', `${sizeLabel(this.verify.bytes)}，${this.verify.files} 个文件`)
      this.field('账本', `${this.verify.ledgerRows} 行`)
      if (this.verify.kind !== BundleType.DesktopLedgerJsonl) {
        this.field('会话', `${this.verify.sessions} 个`)
      }
      this.field('清单', this.manifestText())
      if (this.verify.problems.length > 0) {
        Text(`问题（${this.verify.problems.length}）：`)
          .fontSize(12)
          .fontColor(this.p.err)
        ForEach(this.verify.problems.slice(0, PROBLEMS_SHOWN), (s: string) => {
          Text(`· ${s}`)
            .fontSize(12)
            .fontColor(this.p.err)
            .copyOption(CopyOptions.LocalDevice)
        }, (s: string, i: number) => `vp${i}|${s}`)
        if (this.verify.problems.length > PROBLEMS_SHOWN) {
          Text(`……还有 ${this.verify.problems.length - PROBLEMS_SHOWN} 条`)
            .fontSize(12)
            .fontColor(this.p.textMuted)
        }
      }
      if (this.verify.blocked.length > 0) {
        Column({ space: 2 }) {
          Text(`扫到 ${this.verify.blocked.length} 处疑似密钥，整个拦下：`)
            .fontSize(12)
            .fontColor(this.p.err)
          ForEach(this.verify.blocked.slice(0, BLOCKED_SHOWN), (h: SecretHit) => {
            Text(`· ${displayRef(h.location, this.ledgerName)}（${h.kind}）`)
              .fontSize(12)
              .fontColor(this.p.err)
          }, (h: SecretHit, i: number) => `vb${i}|${h.location}|${h.kind}`)
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
        .id('ark_verify_blocked')
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .id('ark_verify')
  }

  /** 演练结果：会写什么，一个字节都还没写。 */
  @Builder
  dryView() {
    Column({ space: 4 }) {
      Divider()
        .color(this.p.hairline)
      Text('演练结果（什么都还没写）')
        .fontSize(14)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      if (this.dry.kind === BundleType.DesktopLedgerJsonl) {
        Text(`会并进 ${this.dry.importedRows} 行，跳过 ${this.dry.skippedRows} 行（本机已经有的）。`)
          .fontSize(13)
          .fontColor(this.p.textPrimary)
        if (this.dry.importedRows === 0 && this.dry.problems.length === 0) {
          Text('没有新东西：这个文件之前导过了，再导一次什么都不会写。')
            .fontSize(12)
            .fontColor(this.p.textSecondary)
        }
      } else {
        Text(`会换上包里的 ${this.dry.restoredFiles} 个文件（账本 ${this.verify.ledgerRows} 行、会话 ${this.verify.sessions} 个）；` +
          '现在的账本、会话整个换掉，不是逐行并进。')
          .fontSize(13)
          .fontColor(this.p.textPrimary)
        Text('还原后会自动重启引擎才生效。')
          .fontSize(12)
          .fontColor(this.p.warn)
      }
      ForEach(this.dry.problems.slice(0, PROBLEMS_SHOWN), (s: string) => {
        Text(`· ${s}`)
          .fontSize(12)
          .fontColor(this.p.warn)
      }, (s: string, i: number) => `dp${i}|${s}`)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .id('ark_dry_run_report')
  }

  /** 真还原之后的结果。要重启时显示进度；备份目录只说目录名。 */
  @Builder
  resultView() {
    Column({ space: 4 }) {
      Divider()
        .color(this.p.hairline)
      if (this.result.problems.length > 0 && !this.result.restartRequired) {
        Text('没有还原：校验没过，什么都没写。')
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.err)
          .id('ark_result_failed')
      } else if (this.result.restartRequired) {
        if (this.restartPhase === RESTART_DONE) {
          Text('引擎已经重开，换上了包里的数据。')
            .fontSize(14)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.p.ok)
            .id('ark_restarted')
          if (this.restartNote.length > 0) {
            Text(this.restartNote)
              .fontSize(12)
              .fontColor(this.p.textSecondary)
              .id('ark_restart_note')
          }
          if (this.restartDetail.length > 0) {
            Text(this.restartDetail)
              .fontSize(12)
              .fontColor(this.p.textSecondary)
              .id('ark_restart_detail')
          }
        } else if (this.restartPhase === RESTART_FAILED) {
          Text(`${this.restartError}。可以再试一次；还不行就把 App 彻底关掉再打开（从最近任务里划掉），打开时会换上包里的数据。`)
            .fontSize(13)
            .fontColor(this.p.warn)
            .id('ark_restart_hint')
          Button('再试一次')
            .fontSize(13)
            .height(32)
            .backgroundColor(this.p.surface2)
            .fontColor(this.p.textPrimary)
            .onClick(() => {
              this.restartNow();
            })
            .id('ark_restart_retry')
        } else {
          Text('还原已经备好，正在重启引擎（几秒钟）……')
            .fontSize(14)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.p.textPrimary)
            .id('ark_restarting')
        }
        Text('换了手机还原的话，API Key 要在「模型与供应商」里重新输入。')
          .fontSize(12)
          .fontColor(this.p.textSecondary)
      } else {
        Text(`已并进 ${this.result.importedRows} 行，跳过 ${this.result.skippedRows} 行。不用重启。`)
          .fontSize(14)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.ok)
          .id('ark_imported')
      }
      if (this.backupName().length > 0) {
        if (this.backupDeleted) {
          Text('旧数据的备份已经删掉了。')
            .fontSize(12)
            .fontColor(this.p.textSecondary)
            .id('ark_backup_deleted')
        } else {
          Text(`旧数据整个挪到了 App 数据目录里、原来那份旁边的「${this.backupName()}」文件夹，不会自动删。`)
            .fontSize(12)
            .fontColor(this.p.textSecondary)
            .id('ark_backup_path')
          // 只在引擎已经用新数据重开以后给：确认没问题了再删
          if (this.restartPhase === RESTART_DONE) {
            Button('删掉这份备份')
              .fontSize(13)
              .height(32)
              .backgroundColor(this.p.surface2)
              .fontColor(this.p.err)
              .onClick(() => {
                this.askDeleteBackup();
              })
              .id('ark_backup_delete')
          }
        }
      }
      ForEach(this.result.problems.slice(0, PROBLEMS_SHOWN), (s: string) => {
        Text(`· ${s}`)
          .fontSize(12)
          .fontColor(this.p.warn)
          .copyOption(CopyOptions.LocalDevice)
      }, (s: string, i: number) => `rp${i}|${s}`)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .id('ark_result')
  }

  @Builder
  restoreCard() {
    Column({ space: 8 }) {
      this.cardTitle('从文件还原')
      Text('认得两种文件：本 App 导出的方舟包；电脑端方舟里的账本文件 mo-ledger.jsonl。先只读检查，再演练一遍看会写什么，你确认了才真的写。')
        .fontSize(13)
        .fontColor(this.p.textSecondary)
      Row({ space: 8 }) {
        Button(this.hasVerify || this.hasResult ? '换一个文件' : '选文件')
          .fontSize(14)
          .height(36)
          .backgroundColor(this.p.accentPrimary)
          .fontColor(this.p.onAccent)
          .enabled(this.pickEnabled())
          .onClick(() => {
            this.pick();
          })
          .id('ark_pick')
        if (this.hasVerify || this.hasResult) {
          Button('不还原了')
            .fontSize(14)
            .height(36)
            .backgroundColor(this.p.surface2)
            .fontColor(this.p.textPrimary)
            .enabled(this.pickEnabled())
            .onClick(() => {
              this.clearAll();
            })
            .id('ark_clear')
        }
      }
      if (this.copying.length > 0) {
        Text(`正在把「${this.copying}」复制进 App……`)
          .fontSize(12)
          .fontColor(this.p.textSecondary)
          .id('ark_copying')
      }
      if (this.busy.length > 0) {
        Text(this.busy)
          .fontSize(12)
          .fontColor(this.p.textSecondary)
          .id('ark_busy')
      }
      if (this.restoreError.length > 0) {
        Row({ space: 8 }) {
          Text(this.restoreError)
            .fontSize(13)
            .fontColor(this.p.err)
            .layoutWeight(1)
            .copyOption(CopyOptions.LocalDevice)
            .id('ark_error')
          Button('知道了')
            .fontSize(13)
            .height(28)
            .backgroundColor(this.p.surface2)
            .fontColor(this.p.textPrimary)
            .onClick(() => {
              this.restoreError = '';
            })
        }
        .width('100%')
      }
      if (this.readOnly.length > 0) {
        Text(this.readOnly)
          .fontSize(12)
          .fontColor(this.p.err)
          .id('ark_readonly')
      }
      if (this.hasVerify) {
        this.verifyView()
      }
      if (this.hasVerify && restorable(this.verify) && !this.hasResult) {
        Row({ space: 8 }) {
          Button('先演练一遍')
            .fontSize(14)
            .height(36)
            .backgroundColor(this.p.surface2)
            .fontColor(this.p.textPrimary)
            .enabled(this.busy.length === 0)
            .onClick(() => {
              this.dryRun();
            })
            .id('ark_dry_run')
          Button('确认还原')
            .fontSize(14)
            .height(36)
            .backgroundColor(this.p.accentPrimary)
            .fontColor(this.p.onAccent)
            // 先演练、看过会写什么，才能确认；只读时不给
            .enabled(this.busy.length === 0 && this.hasDry && this.readOnly.length === 0)
            .onClick(() => {
              this.confirmOpen = true;
            })
            .id('ark_restore_button')
        }
        if (!this.hasDry) {
          Text('先演练一遍，看过会写什么，才能确认还原。')
            .fontSize(12)
            .fontColor(this.p.textMuted)
        }
      }
      if (this.hasDry && !this.hasResult) {
        this.dryView()
      }
      if (this.hasResult) {
        this.resultView()
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .id('ark_restore')
  }

  /** 确认框：写清楚会发生什么（手机导出包：自动重启、回合取消、本机设置照旧、换机要重新输 Key）。 */
  @Builder
  confirmLayer() {
    Column() {
      Column({ space: 10 }) {
        Text(this.isMobileBundle() ? '用这个包换掉现在的数据？' : '把电脑端账本并进来？')
          .fontSize(17)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.p.textPrimary)
        Column({ space: 6 }) {
          if (this.isMobileBundle()) {
            Text('· 确认后会自动重启引擎（几秒钟）：重启时现在这台手机上的数据（书房、账本、会话等）整个挪进一个备份目录，再换上包里的。' +
              '备份目录叫什么，还原后会写出来。')
              .fontSize(13)
              .fontColor(this.p.warn)
            Text('· 正在跑的回合会被取消（自主回合也算）。')
              .fontSize(13)
              .fontColor(this.p.textPrimary)
            Text('· 本机的供应商、密钥、连接电脑这些设置照旧，不跟着包走。')
              .fontSize(13)
              .fontColor(this.p.textPrimary)
            Text('· 包要是从别的手机导出的，里面不带 API Key：换机还原后要在「模型与供应商」里重新输入。')
              .fontSize(13)
              .fontColor(this.p.textPrimary)
          } else {
            Text('· 只追加：按导入批次并进本机账本，原有的条目一条不动。')
              .fontSize(13)
              .fontColor(this.p.textPrimary)
            Text('· 同一个文件导第二次什么都不写。')
              .fontSize(13)
              .fontColor(this.p.textPrimary)
            Text('· 导进来的行不参与主导和承诺的判定。')
              .fontSize(13)
              .fontColor(this.p.textPrimary)
            Text('· 账本只能追加，导进来的撤不掉。不用重启，当场生效。')
              .fontSize(13)
              .fontColor(this.p.warn)
          }
        }
        .alignItems(HorizontalAlign.Start)
        .width('100%')
        .id('ark_confirm_text')
        Row({ space: 8 }) {
          Blank()
          Button('先不')
            .fontSize(14)
            .height(36)
            .backgroundColor(this.p.surface2)
            .fontColor(this.p.textPrimary)
            .onClick(() => {
              this.confirmOpen = false;
            })
            .id('ark_confirm_cancel')
          Button('确认还原')
            .fontSize(14)
            .height(36)
            .backgroundColor(this.p.accentPrimary)
            .fontColor(this.p.onAccent)
            .onClick(() => {
              this.confirmOpen = false;
              this.restore();
            })
            .id('ark_confirm_ok')
        }
        .width('100%')
      }
      .alignItems(HorizontalAlign.Start)
      .width('90%')
      .padding(16)
      .backgroundColor(this.p.surface1)
      .borderRadius(this.p.cardRadius)
      .onClick(() => {
        // 点在框里不关
      })
    }
    .width('100%')
    .height('100%')
    .justifyContent(FlexAlign.Center)
    .backgroundColor('#99000000')
    .hitTestBehavior(HitTestMode.Block)
    .onClick(() => {
      this.confirmOpen = false;
    })
    .id('ark_confirm')
  }

  build() {
    NavDestination() {
      Stack({ alignContent: Alignment.Top }) {
        Scroll() {
          Column({ space: 12 }) {
            this.exportCard()
            ErrorLine({
              text: this.error,
              onDismiss: () => {
                this.error = '';
              }
            })
            this.restoreCard()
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

        if (this.confirmOpen) {
          this.confirmLayer()
        }
      }
      .width('100%')
      .height('100%')
    }
    .title('灵魂方舟')
  }
}
