// 唯一的页面：首启没做 → 向导；做了 → 底栏四页（MainTabs）。引擎打不开 → 说明原因，不悄悄用假数据。
// 只读告警横幅常驻顶部（G02）：主界面的在 MainTabs 里（带「去心跳体检」），首启向导时在这里。
// 重启引擎（FFI 17，方舟导回手机导出包之后 EngineHolder.restartEngine）的三样全局东西也在这里，盖在所有页面上面：
// - busRestarting = true：静态的「正在重启引擎…」等待层，挡住所有点击。关引擎会把 JS 线程卡住最多 3 秒，动画会停在半截，所以不用动画；
// - engineRestartError 非空：引擎处在关闭状态，阻挡层说明原因、给「再试一次」（再调 restartEngine()），还不行就请用户彻底关掉 App 重开；
// - engineRestoreNote 非空：换根说明（冷启动时也可能有），一条能关掉的提示，关掉就清空这个键。
// 引擎代数（engineGeneration）变了：重取首启状态（换上的数据可能来自另一台手机），各页面自己按代数整页重载。
import { AppStatus, describeError } from '../engine/EngineApi';
import { engineOpenError, getEngine, restartEngine, retryOpen } from '../engine/EngineHolder';
import { TITLES_KEY } from '../common/SessionTitles';
import { Palette, paletteFor, THEME_ID_KEY } from '../common/Theme';
import { CommunityThemes } from '../common/theme/CommunityThemes';
import { reportFacts } from '../common/platform/PlatformFacts';
import { NOTIFY_ASKED_KEY } from '../common/platform/SystemNotice';
import { MainTabs } from '../view/MainTabs';
import { OnboardingView } from '../view/OnboardingView';
import { ReadOnlyBanner } from '../view/Widgets';
import { persistRemotePrefs } from '../view/remote/RemoteSoulStore';

// 会话的本地改名落盘（同安卓 SessionPrefs）
PersistentStorage.persistProp(TITLES_KEY, '{}');
// 自动申请过通知权限没有：只自动申请一次，用户拒了不反复弹（设置页还能手动申请）
PersistentStorage.persistProp(NOTIFY_ASKED_KEY, false);
// 外观里选的主题（THEME_ID_KEY，空串 = 跟随系统明暗）
PersistentStorage.persistProp(THEME_ID_KEY, '');
// 远程灵魂（§1.18）：本机 / 远程模式、上次连的地址、pin、鉴权三项、当前会话（不含凭证）
persistRemotePrefs();

@Entry
@Component
struct Index {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** EngineHolder.ENGINE_RESTARTING_KEY：正在重启引擎（装饰器里写字面值）。 */
  @StorageProp('busRestarting') restarting: boolean = false;
  /** EngineHolder.ENGINE_RESTART_ERROR_KEY：上一次重启没成功的原因；非空 = 引擎关着。 */
  @StorageProp('engineRestartError') restartError: string = '';
  /** EngineHolder.ENGINE_RESTORE_NOTE_KEY：换根说明。用 StorageLink：关掉提示时写回空串。 */
  @StorageLink('engineRestoreNote') restoreNote: string = '';
  /** EngineHolder.ENGINE_GENERATION_KEY：引擎代数，每次重启成功 +1。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') generation: number = 0;
  @State loaded: boolean = false;
  @State onboardingDone: boolean = false;
  @State startupError: string = '';
  @State retrying: boolean = false;
  /** 阻挡层上的「再试一次」正在跑。 */
  @State restartRetrying: boolean = false;
  /** 阻挡层上的「再试一次」也没成功：改成请用户彻底关掉 App 重开。 */
  @State restartRetryFailed: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    // 导入的社区主题（U-14）：读盘、登记色板，主题选的是社区主题时第一帧就用得上
    CommunityThemes.get().load(getContext(this));
    this.startupError = engineOpenError();
    if (this.startupError.length === 0) {
      this.refresh();
    }
  }

  /** 正在重启、或者引擎关着：不让系统返回把下面的页面退掉（尽力而为；导航栈自己先处理的返回拦不住）。 */
  onBackPress(): boolean {
    return this.restarting || this.restartError.length > 0;
  }

  async refresh(): Promise<void> {
    try {
      // 每次现取：「重试」成功后装进来的是新的引擎
      const s = await getEngine().status();
      this.onboardingDone = s.onboardingDone;
      this.loaded = true;
    } catch (e) {
      this.startupError = describeError(e as Error);
    }
  }

  /**
   * 引擎重开成功（代数 +1）：重取首启状态。不动 loaded，主界面不整个拆掉重建（方舟页上还要显示「已经重开」）；
   * 取不到只记日志，不把整页换成启动失败页。
   */
  onGeneration(): void {
    this.restartRetryFailed = false;
    if (!this.loaded) {
      return;
    }
    getEngine().status().then((s: AppStatus) => {
      this.onboardingDone = s.onboardingDone;
    }).catch((err: Error) => {
      console.warn(`AgentSoul 重启后取状态出错：${err.message}`);
    });
  }

  /** 再开一次引擎（比如 HUKS 暂时出错时）。旧的密钥文件没动过。 */
  async retry(): Promise<void> {
    this.retrying = true;
    const err = await retryOpen();
    this.retrying = false;
    this.startupError = err;
    if (err.length === 0) {
      // 新装上的引擎还没收到平台事实（通知权限、周期任务……）：补报一次
      reportFacts();
      await this.refresh();
    }
  }

  /** 阻挡层的「再试一次」：再调 restartEngine()（shutdown 幂等；正在重启时拿到的是同一个 Promise）。 */
  async retryRestart(): Promise<void> {
    this.restartRetrying = true;
    try {
      await restartEngine();
      this.restartRetryFailed = false;
    } catch (e) {
      this.restartRetryFailed = true;
      console.warn(`AgentSoul 再试一次重启引擎没成功：${(e as Error).message}`);
    }
    this.restartRetrying = false;
  }

  /** 换根说明：一条能关掉的提示，关掉就清空这个键。 */
  @Builder
  restoreNoteBar() {
    Row({ space: 8 }) {
      Text(this.restoreNote)
        .fontSize(12)
        .fontColor(this.p.textPrimary)
        .layoutWeight(1)
        .id('engine_restore_note_text')
      Button('知道了')
        .fontSize(12)
        .height(28)
        .backgroundColor(this.p.surface1)
        .fontColor(this.p.textPrimary)
        .onClick(() => {
          this.restoreNote = '';
        })
        .id('engine_restore_note_dismiss')
    }
    .width('100%')
    .padding(8)
    .backgroundColor(this.p.surface2)
    .id('engine_restore_note')
  }

  /** 正在重启：静态文字（JS 线程会被卡住最多 3 秒，动画会停在半截），整屏挡住点击。 */
  @Builder
  restartingLayer() {
    Column({ space: 12 }) {
      Text('正在重启引擎…')
        .fontSize(20)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      Text('要几秒钟。这期间界面会停一下，先别操作，好了会自己回来。')
        .fontSize(14)
        .fontColor(this.p.textSecondary)
        .textAlign(TextAlign.Center)
    }
    .width('100%')
    .height('100%')
    .justifyContent(FlexAlign.Center)
    .padding(32)
    .backgroundColor(this.p.surface0)
    .hitTestBehavior(HitTestMode.Block)
    .onClick(() => {
      // 只为挡住下面的页面
    })
    .id('engine_restarting')
  }

  /** 重启没成功：引擎关着，说明原因、挡住别的操作，给「再试一次」；还不行就请用户彻底关掉 App 重开。 */
  @Builder
  restartFailedLayer() {
    Column({ space: 12 }) {
      Text('引擎没能重新打开')
        .fontSize(20)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.p.textPrimary)
      Text(this.restartError)
        .fontSize(14)
        .fontColor(this.p.err)
        .copyOption(CopyOptions.LocalDevice)
        .id('engine_restart_reason')
      Text('引擎现在是关着的，别的操作都用不了。数据都还在本机，没有删。')
        .fontSize(13)
        .fontColor(this.p.textSecondary)
      Button(this.restartRetrying ? '正在重试…' : '再试一次')
        .backgroundColor(this.p.accentPrimary)
        .fontColor(this.p.onAccent)
        .enabled(!this.restartRetrying)
        .onClick(() => {
          this.retryRestart();
        })
        .id('engine_restart_retry')
      if (this.restartRetryFailed) {
        Text('还是不行：请把 AgentSoul 从最近任务里划掉，彻底关掉再打开。打开时引擎会接着处理没换完的还原，数据不会丢。')
          .fontSize(13)
          .fontColor(this.p.warn)
          .id('engine_restart_hint')
      } else {
        Text('再试一次还不行的话，就把 App 彻底关掉（从最近任务里划掉）再打开。')
          .fontSize(12)
          .fontColor(this.p.textMuted)
      }
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .height('100%')
    .justifyContent(FlexAlign.Center)
    .padding(24)
    .backgroundColor(this.p.surface0)
    .hitTestBehavior(HitTestMode.Block)
    .onClick(() => {
      // 只为挡住下面的页面
    })
    .id('engine_restart_failed')
  }

  build() {
    Stack({ alignContent: Alignment.Top }) {
      Column() {
        if (this.startupError.length > 0) {
          Column({ space: 12 }) {
            Text('AgentSoul 没能启动')
              .fontSize(22)
              .fontWeight(FontWeight.Bold)
              .fontColor(this.p.textPrimary)
            Text(this.startupError)
              .fontSize(15)
              .fontColor(this.p.err)
              .copyOption(CopyOptions.LocalDevice)
            Text('数据都还在本机，没有删。可以把上面这句话反馈给我们。')
              .fontSize(13)
              .fontColor(this.p.textMuted)
            Button(this.retrying ? '正在重试…' : '重试')
              .backgroundColor(this.p.accentPrimary)
              .fontColor(this.p.onAccent)
              .enabled(!this.retrying)
              .onClick(() => {
                this.retry();
              })
              .id('startup_retry')
          }
          .alignItems(HorizontalAlign.Start)
          .padding(24)
          .width('100%')
          .id('startup_error')
        } else if (!this.loaded) {
          LoadingProgress()
            .width(48)
            .height(48)
            .margin({ top: 160 })
        } else if (!this.onboardingDone) {
          if (this.restoreNote.length > 0) {
            this.restoreNoteBar()
          }
          ReadOnlyBanner()
          Column() {
            OnboardingView({
              onDone: () => {
                this.refresh();
              }
            })
          }
          .width('100%')
          .layoutWeight(1)
        } else {
          if (this.restoreNote.length > 0) {
            this.restoreNoteBar()
          }
          Column() {
            MainTabs()
          }
          .width('100%')
          .layoutWeight(1)
        }
      }
      .width('100%')
      .height('100%')
      .backgroundColor(this.p.surface0)

      if (this.restarting) {
        this.restartingLayer()
      } else if (this.restartError.length > 0) {
        this.restartFailedLayer()
      }
    }
    .width('100%')
    .height('100%')
  }
}
