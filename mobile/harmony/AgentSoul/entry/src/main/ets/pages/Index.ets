// 唯一的页面：首启没做 → 向导；做了 → 底栏三页。引擎打不开 → 说明原因，不悄悄用假数据。
import { EngineApi, describeError } from '../engine/EngineApi';
import { engineOpenError, getEngine } from '../engine/EngineHolder';
import { TITLES_KEY } from '../common/SessionTitles';
import { Palette, paletteFor } from '../common/Theme';
import { MainTabs } from '../view/MainTabs';
import { OnboardingView } from '../view/OnboardingView';

// 会话的本地改名落盘（同安卓 SessionPrefs）
PersistentStorage.persistProp(TITLES_KEY, '{}');

@Entry
@Component
struct Index {
  @StorageProp('isDark') isDark: boolean = false;
  @State loaded: boolean = false;
  @State onboardingDone: boolean = false;
  @State startupError: string = '';
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  aboutToAppear(): void {
    this.startupError = engineOpenError();
    this.refresh();
  }

  async refresh(): Promise<void> {
    try {
      const s = await this.engine.status();
      this.onboardingDone = s.onboardingDone;
      this.loaded = true;
    } catch (e) {
      this.startupError = describeError(e as Error);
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
        OnboardingView({
          onDone: () => {
            this.refresh();
          }
        })
      } else {
        MainTabs()
      }
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.p.surface0)
  }
}
