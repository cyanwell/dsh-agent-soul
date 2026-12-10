// 唯一的页面：首启没做 → 向导；做了 → 底栏四页（MainTabs）。引擎打不开 → 说明原因，不悄悄用假数据。
// 只读告警横幅常驻顶部（G02）：主界面的在 MainTabs 里（带「去心跳体检」），首启向导时在这里。
import { describeError } from '../engine/EngineApi';
import { engineOpenError, getEngine, retryOpen } from '../engine/EngineHolder';
import { TITLES_KEY } from '../common/SessionTitles';
import { Palette, paletteFor } from '../common/Theme';
import { reportFacts } from '../common/platform/PlatformFacts';
import { NOTIFY_ASKED_KEY } from '../common/platform/SystemNotice';
import { MainTabs } from '../view/MainTabs';
import { OnboardingView } from '../view/OnboardingView';
import { ReadOnlyBanner } from '../view/Widgets';

// 会话的本地改名落盘（同安卓 SessionPrefs）
PersistentStorage.persistProp(TITLES_KEY, '{}');
// 自动申请过通知权限没有：只自动申请一次，用户拒了不反复弹（设置页还能手动申请）
PersistentStorage.persistProp(NOTIFY_ASKED_KEY, false);

@Entry
@Component
struct Index {
  @StorageProp('isDark') isDark: boolean = false;
  @State loaded: boolean = false;
  @State onboardingDone: boolean = false;
  @State startupError: string = '';
  @State retrying: boolean = false;

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  aboutToAppear(): void {
    this.startupError = engineOpenError();
    if (this.startupError.length === 0) {
      this.refresh();
    }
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

  build() {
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
        MainTabs()
      }
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.p.surface0)
  }
}
