// 首启做完以后的主界面：底栏五页（对话 / 灵境 / 记忆 / 事件 / 设置；同安卓底栏）。
// 灵境页（stage/view/StagePage.ets）页签 id 是 tab_stage；其余页签沿用原来的 id（tab_0 对话、tab_1 记忆、tab_2 事件、tab_3 设置），
// 加了灵境以后下标变了，id 不跟着变。
// 顶部常驻：只读告警横幅（G02）、没接上真引擎时的「演示模式」、密钥柜重建过的提示。
// 「事件」页是收件箱（G10），底栏上带未读角标（绑 EngineBus 的 BUS_INBOX_UNREAD_KEY = 'busInboxUnread'）。
// 重启引擎的等待层、失败阻挡层和换根说明在 pages/Index.ets（盖在首启向导和这里上面）。
// 引擎代数（engineGeneration）变了：收件箱按代数整个重建（它自己没监听代数），对话、记忆、设置各页自己整页重载。
// 远程灵魂（§1.18）：「对话」页签在远程模式（AppStorage remoteMode）下换成远程对话页 RemoteChatView，不自动降级。
import { EngineApi } from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { Palette, paletteFor } from '../common/Theme';
import { ChatView } from './ChatView';
import { InboxView } from './InboxView';
import { LedgerView } from './LedgerView';
import { requestChatOpen } from '../common/chat/ChatJump';
import { SettingsView } from './SettingsView';
import { ReadOnlyBanner } from './Widgets';
import { RemoteChatView } from './remote/RemoteChatView';
import { REMOTE_CONNECT_FROM_CHAT_ROUTE } from './remote/RemoteConnectPage';
import { StagePage } from '../stage/view/StagePage';

const TAB_CHAT: number = 0;
const TAB_STAGE: number = 1;
const TAB_MEMORY: number = 2;
const TAB_EVENTS: number = 3;
const TAB_SETTINGS: number = 4;

@Component
export struct MainTabs {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** 密钥柜重建过的提示（EngineHolder.VAULT_NOTICE_KEY）。 */
  @StorageLink('vaultNotice') vaultNotice: string = '';
  /** 收件箱未读数（EngineBus.BUS_INBOX_UNREAD_KEY，装饰器里写字面值）。 */
  @StorageProp('busInboxUnread') unread: number = 0;
  /** EngineHolder.ENGINE_GENERATION_KEY：引擎代数。收件箱按它做 key，变了就拆掉重建（重建时 aboutToAppear 重取列表）。 */
  @StorageProp('engineGeneration') generation: number = 0;
  /** 远程灵魂（§1.18）：对话页按「本机 / 远程」分流（RemoteSoulStore 的 REMOTE_MODE_KEY）。电脑离线也不落回本机。 */
  @StorageProp('remoteMode') remoteOn: boolean = false;
  /** RemoteConnectPage 的 REMOTE_BACK_TO_CHAT_KEY：从对话页去「远程灵魂」、连上以后，那一页写它，这里切回对话页。 */
  @StorageProp('remoteBackToChat') @Watch('onBackToChat') backToChat: number = 0;
  @State current: number = TAB_CHAT;
  private tabs: TabsController = new TabsController();
  private engine: EngineApi = getEngine();
  /** 设置页的导航栈：只读横幅的「去心跳体检」要从这里直接推到「灵魂机制」。 */
  private settingsStack: NavPathStack = new NavPathStack();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  goTab(i: number): void {
    this.current = i;
    this.tabs.changeIndex(i);
  }

  /** 只读横幅的「去心跳体检」：切到设置页，推「灵魂机制」（已经在那一页就不重复推）。 */
  goCheck(): void {
    this.goTab(TAB_SETTINGS);
    const names = this.settingsStack.getAllPathName();
    if (names.length === 0 || names[names.length - 1] !== 'soul') {
      this.settingsStack.pushPathByName('soul', '');
    }
  }

  onBackToChat(): void {
    this.goTab(TAB_CHAT);
  }

  /** 对话页（切换开关、远程对话页的「去设置」）去「设置 → 远程灵魂」：连上以后回对话页。 */
  goRemoteConnect(): void {
    this.goTab(TAB_SETTINGS);
    const names = this.settingsStack.getAllPathName();
    if (names.length === 0 || names[names.length - 1] !== REMOTE_CONNECT_FROM_CHAT_ROUTE) {
      this.settingsStack.pushPathByName(REMOTE_CONNECT_FROM_CHAT_ROUTE, '');
    }
  }

  /** 底栏一项。未读角标直接读 this.unread（@Builder 参数按值传，会变的东西不走参数）。tabId 是组件 id。 */
  @Builder
  tabItem(index: number, label: string, tabId: string) {
    Column() {
      if (index === TAB_EVENTS) {
        Badge({
          count: this.unread,
          maxCount: 99,
          position: BadgePosition.RightTop,
          style: { badgeSize: 16, fontSize: 10, badgeColor: this.p.err, color: '#FFFFFFFF' }
        }) {
          Text(label)
            .fontSize(15)
            .fontColor(this.current === index ? this.p.accentPrimary : this.p.textMuted)
            .fontWeight(this.current === index ? FontWeight.Medium : FontWeight.Normal)
            .padding({ left: 10, right: 10, top: 4, bottom: 4 })
        }
        .id('events_unread')
      } else {
        Text(label)
          .fontSize(15)
          .fontColor(this.current === index ? this.p.accentPrimary : this.p.textMuted)
          .fontWeight(this.current === index ? FontWeight.Medium : FontWeight.Normal)
          .padding({ left: 10, right: 10, top: 4, bottom: 4 })
      }
    }
    .width('100%')
    .height('100%')
    .justifyContent(FlexAlign.Center)
    .id(tabId)
  }

  build() {
    Column() {
      ReadOnlyBanner({
        canCheck: true,
        onCheck: () => {
          this.goCheck();
        }
      })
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
          if (this.remoteOn) {
            // 远程模式：电脑离线也不落回本机灵魂（§1.18 H），要用本机由用户自己点切换
            RemoteChatView({
              openConnect: () => {
                this.goRemoteConnect();
              }
            })
          } else {
            ChatView({
              goSettings: () => {
                this.goTab(TAB_SETTINGS);
              },
              goRemote: () => {
                this.goRemoteConnect();
              }
            })
          }
        }
        .tabBar(this.tabItem(TAB_CHAT, '对话', 'tab_0'))

        TabContent() {
          // 灵境（照安卓 AppRoot 的底栏顺序：对话之后）
          StagePage()
        }
        .tabBar(this.tabItem(TAB_STAGE, '灵境', 'tab_stage'))

        TabContent() {
          // 门牌抽屉里「到对话里看」：先切到对话页，再让对话页打开那个会话、滚到那一帧
          LedgerView({
            onOpenSession: (sessionId: string, seq: number) => {
              this.goTab(TAB_CHAT);
              requestChatOpen(sessionId, seq);
            }
          })
        }
        .tabBar(this.tabItem(TAB_MEMORY, '记忆', 'tab_1'))

        TabContent() {
          Column() {
            // 只有一项，key 带代数：重启引擎后整个重建
            ForEach([this.generation], (g: number) => {
              InboxView()
            }, (g: number) => `inbox_gen_${g}`)
          }
          .width('100%')
          .height('100%')
        }
        .tabBar(this.tabItem(TAB_EVENTS, '事件', 'tab_2'))

        TabContent() {
          SettingsView({ stack: this.settingsStack })
        }
        .tabBar(this.tabItem(TAB_SETTINGS, '设置', 'tab_3'))
      }
      .layoutWeight(1)
      .barBackgroundColor(this.p.surface1)
      .onChange((i: number) => {
        this.current = i;
      })
      .id('main_tabs')
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.p.surface0)
  }
}
