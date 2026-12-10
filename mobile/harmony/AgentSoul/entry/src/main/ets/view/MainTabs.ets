// 首启做完以后的主界面：底栏三页（对话 / 记忆 / 设置）。没接上真引擎时顶部常驻「演示模式」。
import { EngineApi } from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { Palette, paletteFor } from '../common/Theme';
import { ChatView } from './ChatView';
import { LedgerView } from './LedgerView';
import { SettingsView } from './SettingsView';

@Component
export struct MainTabs {
  @StorageProp('isDark') isDark: boolean = false;
  /** 密钥柜重建过的提示（EngineHolder.VAULT_NOTICE_KEY）。 */
  @StorageLink('vaultNotice') vaultNotice: string = '';
  @State current: number = 0;
  private tabs: TabsController = new TabsController();
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  build() {
    Column() {
      if (this.engine.kind === 'fake') {
        Text('演示模式：没接上引擎，下面的数据都是假的')
          .fontSize(12)
          .fontColor(this.p.warn)
          .width('100%')
          .textAlign(TextAlign.Center)
          .padding(4)
          .backgroundColor(this.p.surface2)
          .id('demo_banner')
      }
      if (this.vaultNotice.length > 0) {
        Row({ space: 8 }) {
          Text(this.vaultNotice)
            .fontSize(12)
            .fontColor(this.p.warn)
            .layoutWeight(1)
          Button('知道了')
            .fontSize(12)
            .height(28)
            .backgroundColor(this.p.surface1)
            .fontColor(this.p.textPrimary)
            .onClick(() => {
              this.vaultNotice = '';
            })
        }
        .width('100%')
        .padding(8)
        .backgroundColor(this.p.surface2)
        .id('vault_notice')
      }
      Tabs({ barPosition: BarPosition.End, controller: this.tabs, index: this.current }) {
        TabContent() {
          ChatView({
            goSettings: () => {
              this.current = 2;
              this.tabs.changeIndex(2);
            }
          })
        }
        .tabBar('对话')

        TabContent() {
          LedgerView()
        }
        .tabBar('记忆')

        TabContent() {
          SettingsView()
        }
        .tabBar('设置')
      }
      .layoutWeight(1)
      .barBackgroundColor(this.p.surface1)
      .onChange((i: number) => {
        this.current = i;
      })
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.p.surface0)
  }
}
