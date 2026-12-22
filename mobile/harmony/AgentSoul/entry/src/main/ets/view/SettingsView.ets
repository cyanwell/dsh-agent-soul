// 底栏「设置」：分组照安卓 Settings.kt 的设置首页——
//   模型：模型与供应商、模型价格；灵魂：灵魂机制、提示与语音；连接：远程灵魂（§1.18）；数据：用量与花费（右边挂花费胶囊）、灵魂方舟；
//   外观：主题（12 套旗舰主题，默认跟随系统明暗）；关于：体检、关于与诊断。
// 子页走 Navigation + NavDestination；导航栈由 MainTabs 传进来（只读横幅要能直接推到「灵魂机制」）。
// 用量页、价格页、花费胶囊由记忆与数据子代理建（view/usage/**，自带 NavDestination）；体检页在 view/doctor/**。
import { AboutInfo, EngineApi } from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { ABYSSAL, ALL_PALETTES, CELADON, Palette, paletteFor, THEME_ID_KEY } from '../common/Theme';
import { CommunityThemeSection } from './theme/CommunityThemeSection';
import { ArkPage } from './ArkPage';
import { DoctorPage } from './doctor/DoctorPage';
import { NotifyPage } from './NotifyPage';
import { ProvidersPanel } from './ProvidersPanel';
import { SoulPage } from './SoulPage';
import { PricingPage } from './usage/PricingPage';
import { SpendCapsule } from './usage/SpendCapsule';
import { PRICING_ROUTE, USAGE_ROUTE } from './usage/UsageFormat';
import { UsagePage } from './usage/UsagePage';
import { REMOTE_CONNECT_FROM_CHAT_ROUTE, REMOTE_CONNECT_ROUTE, RemoteConnectPage } from './remote/RemoteConnectPage';
import { CompanionSettingCard, LowPowerSettingCard } from '../stage/companion/CompanionStage';

/** 体检页的路由名。 */
const DOCTOR_ROUTE: string = 'doctor';
/** 主题页的路由名。 */
const THEME_ROUTE: string = 'theme';

/** 设置 → 模型与供应商。 */
@Component
struct ProvidersPage {
  /** EngineHolder.ENGINE_GENERATION_KEY：ProvidersPanel 自己不监听代数，这里按代数做 key，变了就整个重建（重取列表）。 */
  @StorageProp('engineGeneration') generation: number = 0;

  build() {
    NavDestination() {
      Column() {
        ForEach([this.generation], (g: number) => {
          ProvidersPanel()
        }, (g: number) => `providers_gen_${g}`)
      }
      .width('100%')
      .height('100%')
    }
    .title('模型与供应商')
  }
}

/** 设置 → 关于与诊断：版本和引擎身份。 */
@Component
struct AboutPage {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /** EngineHolder.ENGINE_GENERATION_KEY：引擎代数，变了就重取。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') generation: number = 0;
  @State info: AboutInfo = { coreVersion: '', ffiApiVersion: 0, gitRev: '', engineKind: '' };
  @State loaded: boolean = false;
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  aboutToAppear(): void {
    this.load();
  }

  onGeneration(): void {
    this.load();
  }

  async load(): Promise<void> {
    try {
      this.info = await this.engine.about();
      this.loaded = true;
    } catch (e) {
      console.warn(`AgentSoul 取引擎身份出错：${(e as Error).message}`);
    }
  }

  build() {
    NavDestination() {
      Column({ space: 10 }) {
        Text('版本')
          .fontSize(13)
          .fontColor(this.p.textMuted)
        Text('AgentSoul 手机端 0.3.0')
          .fontSize(15)
          .fontColor(this.p.textPrimary)
          .id('about_version')
        Text('引擎')
          .fontSize(13)
          .fontColor(this.p.textMuted)
          .margin({ top: 8 })
        if (!this.loaded) {
          LoadingProgress()
            .width(24)
            .height(24)
        } else if (this.info.engineKind === 'fake') {
          Text('演示模式：没接上引擎，数据是假的')
            .fontSize(15)
            .fontColor(this.p.warn)
        } else {
          Text(`内核 ${this.info.coreVersion} · FFI ${this.info.ffiApiVersion}`)
            .fontSize(15)
            .fontColor(this.p.textPrimary)
          Text(`构建 ${this.info.gitRev}`)
            .fontSize(12)
            .fontColor(this.p.textMuted)
            .copyOption(CopyOptions.LocalDevice)
        }
      }
      .alignItems(HorizontalAlign.Start)
      .padding(16)
      .width('100%')
      .height('100%')
      .backgroundColor(this.p.surface0)
      .id('about_page')
    }
    .title('关于与诊断')
  }
}

/** 设置 → 外观 → 主题：12 套旗舰主题（电脑端 ThemeId::ALL 的顺序）外加「跟随系统明暗」。点了立刻生效，持久化在 AppStorage('themeId')。 */
@Component
struct ThemePage {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  choose(id: string): void {
    AppStorage.setOrCreate<string>(THEME_ID_KEY, id);
  }

  @Builder
  row(id: string, title: string, detail: string, swatch: Palette | null) {
    Row({ space: 12 }) {
      if (swatch !== null) {
        Row() {
          Column().width(16).height(28).backgroundColor(swatch.surface1)
          Column().width(16).height(28).backgroundColor(swatch.accentPrimary)
          Column().width(16).height(28).backgroundColor(swatch.textPrimary)
        }
        .borderRadius(6)
        .border({ width: 1, color: this.p.hairline })
        .clip(true)
      } else {
        Text('◐')
          .fontSize(20)
          .width(48)
          .textAlign(TextAlign.Center)
          .fontColor(this.p.accentPrimary)
      }
      Column({ space: 2 }) {
        Text(title)
          .fontSize(15)
          .fontColor(this.p.textPrimary)
        Text(detail)
          .fontSize(12)
          .fontColor(this.p.textSecondary)
      }
      .alignItems(HorizontalAlign.Start)
      .layoutWeight(1)
      if (this.themeId === id) {
        Text('✓')
          .fontSize(16)
          .fontColor(this.p.accentPrimary)
      }
    }
    .width('100%')
    .constraintSize({ minHeight: 48 })
    .padding({ left: 12, right: 12, top: 6, bottom: 6 })
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .onClick(() => {
      this.choose(id);
    })
    .id(id.length === 0 ? 'theme_follow_system' : `theme_${id}`)
  }

  build() {
    NavDestination() {
      Scroll() {
        Column({ space: 8 }) {
          this.row('', '跟随系统明暗', `深色用「${ABYSSAL.name}」，浅色用「${CELADON.name}」`, null)
          Text('旗舰十二曜')
            .fontSize(13)
            .fontColor(this.p.textMuted)
            .margin({ top: 10 })
          ForEach(ALL_PALETTES, (t: Palette) => {
            this.row(t.id, t.name, t.isLight ? '浅色' : '深色', t)
          }, (t: Palette) => t.id)
          // 导入的社区主题（U-14）：view/theme/CommunityThemeSection.ets
          CommunityThemeSection()
        }
        .alignItems(HorizontalAlign.Start)
        .padding(16)
        .width('100%')
      }
      .width('100%')
      .height('100%')
      .align(Alignment.Top)
      .backgroundColor(this.p.surface0)
      .id('theme_picker')
    }
    .title('主题')
  }
}

@Component
export struct SettingsView {
  @StorageProp('isDark') isDark: boolean = false;
  @StorageProp('themeId') themeId: string = '';
  /**
   * 导航栈（MainTabs 传进来；单独用时自己建一个）。
   * 路由名：providers / pricing / soul / notify / remote（远程灵魂；从对话页过来的是 remote_from_chat）/ usage / ark / doctor / about。
   */
  stack: NavPathStack = new NavPathStack();

  get p(): Palette {
    return paletteFor(this.isDark, this.themeId);
  }

  @Builder
  routes(name: string) {
    if (name === 'providers') {
      ProvidersPage()
    } else if (name === PRICING_ROUTE) {
      PricingPage()
    } else if (name === 'soul') {
      SoulPage()
    } else if (name === THEME_ROUTE) {
      ThemePage()
    } else if (name === 'notify') {
      NotifyPage()
    } else if (name === USAGE_ROUTE) {
      UsagePage()
    } else if (name === 'ark') {
      ArkPage()
    } else if (name === DOCTOR_ROUTE) {
      DoctorPage()
    } else if (name === 'about') {
      AboutPage()
    } else if (name === REMOTE_CONNECT_ROUTE || name === REMOTE_CONNECT_FROM_CHAT_ROUTE) {
      // 从对话页过来的（切换开关、远程对话页的「去设置」），连上就回对话页；从设置进来的留在这页看状态和能力
      RemoteConnectPage({ fromChat: name === REMOTE_CONNECT_FROM_CHAT_ROUTE })
    }
  }

  @Builder
  entry(title: string, detail: string, id: string, route: string) {
    Column({ space: 3 }) {
      Text(title)
        .fontSize(15)
        .fontColor(this.p.textPrimary)
      Text(detail)
        .fontSize(12)
        .fontColor(this.p.textMuted)
    }
    .alignItems(HorizontalAlign.Start)
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .onClick(() => {
      if (route.length > 0) {
        this.stack.pushPathByName(route, '');
      }
    })
    .id(id)
  }

  /** 「用量与花费」入口：右边挂花费胶囊（E33），点哪儿都进用量页（胶囊不传 onTap，点它等于点这一行）。 */
  @Builder
  usageEntry() {
    Row({ space: 8 }) {
      Column({ space: 3 }) {
        Text('用量与花费')
          .fontSize(15)
          .fontColor(this.p.textPrimary)
        Text('每次请求的 token、耗时和花费；按天、模型、供应商看')
          .fontSize(12)
          .fontColor(this.p.textMuted)
      }
      .alignItems(HorizontalAlign.Start)
      .layoutWeight(1)
      // 限宽：字多时胶囊自己省略，不挤标题
      SpendCapsule({ maxWidth: 160 })
    }
    .width('100%')
    .padding(12)
    .backgroundColor(this.p.surface1)
    .borderRadius(this.p.cardRadius)
    .onClick(() => {
      this.stack.pushPathByName(USAGE_ROUTE, '');
    })
    .id('open_usage')
  }

  @Builder
  sectionTitle(text: string) {
    Text(text)
      .fontSize(13)
      .fontColor(this.p.textMuted)
      .margin({ top: 10 })
  }

  build() {
    Navigation(this.stack) {
      Scroll() {
        Column({ space: 8 }) {
          this.sectionTitle('模型')
          this.entry('模型与供应商', '内置供应商、中转站和自建服务；Key 只存加密后的密文', 'open_providers', 'providers')
          this.entry('模型价格', '每百万 token 的单价，花费按它估算；内置的可以覆盖', 'open_pricing', PRICING_ROUTE)
          this.sectionTitle('灵魂')
          this.entry('灵魂机制', '自主思考、换气、主动想起、心跳', 'open_soul', 'soul')
          this.entry('提示与语音', '需要你处理、任务完成时响一声或念一句；系统通知', 'open_notify', 'notify')
          // 连接（同安卓：灵魂之后、数据之前）。鸿蒙这一版只有「远程灵魂」，还没有「连接电脑」「记忆同步」
          this.sectionTitle('连接')
          this.entry('远程灵魂', '连电脑上的 soul，手机只当界面（ACP）', 'open_remote', REMOTE_CONNECT_ROUTE)
          this.sectionTitle('数据')
          this.usageEntry()
          this.entry('灵魂方舟', '导出、校验、还原书房、账本、会话；扫到密钥整个拦下', 'open_ark', 'ark')
          this.sectionTitle('外观')
          this.entry('主题', this.themeId.length === 0 ? `跟随系统明暗（深色「${ABYSSAL.shortName}」、浅色「${CELADON.shortName}」）` : this.p.name, 'open_appearance', THEME_ROUTE)
          // 对话页显示伴随灵境（D17）：开关组件在 stage/companion/CompanionStage.ets
          CompanionSettingCard()
          // 低功耗（U-05）
          LowPowerSettingCard()
          this.sectionTitle('关于')
          this.entry('体检', '快检 / 深检、六层健康、会话回看（绕圈、空转、重复、重影）', 'open_doctor', DOCTOR_ROUTE)
          this.entry('关于与诊断', '版本、引擎身份', 'open_about', 'about')
        }
        .alignItems(HorizontalAlign.Start)
        .padding(16)
        .width('100%')
      }
      .width('100%')
      .height('100%')
      .align(Alignment.Top)
      .backgroundColor(this.p.surface0)
    }
    .title('设置')
    .titleMode(NavigationTitleMode.Mini)
    .navDestination(this.routes)
  }
}
