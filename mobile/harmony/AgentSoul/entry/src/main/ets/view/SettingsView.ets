// 底栏「设置」：分组照安卓 Settings.kt 的设置首页——
//   模型：模型与供应商、模型价格；灵魂：灵魂机制、提示与语音；数据：用量与花费（右边挂花费胶囊）、灵魂方舟；
//   外观：默认主题；关于：体检、关于与诊断。
// 子页走 Navigation + NavDestination；导航栈由 MainTabs 传进来（只读横幅要能直接推到「灵魂机制」）。
// 用量页、价格页、花费胶囊由记忆与数据子代理建（view/usage/**，自带 NavDestination）；体检页在 view/doctor/**。
import { AboutInfo, EngineApi } from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { ABYSSAL, CELADON, Palette, paletteFor } from '../common/Theme';
import { ArkPage } from './ArkPage';
import { DoctorPage } from './doctor/DoctorPage';
import { NotifyPage } from './NotifyPage';
import { ProvidersPanel } from './ProvidersPanel';
import { SoulPage } from './SoulPage';
import { PricingPage } from './usage/PricingPage';
import { SpendCapsule } from './usage/SpendCapsule';
import { PRICING_ROUTE, USAGE_ROUTE } from './usage/UsageFormat';
import { UsagePage } from './usage/UsagePage';

/** 体检页的路由名。 */
const DOCTOR_ROUTE: string = 'doctor';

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
  /** EngineHolder.ENGINE_GENERATION_KEY：引擎代数，变了就重取。 */
  @StorageProp('engineGeneration') @Watch('onGeneration') generation: number = 0;
  @State info: AboutInfo = { coreVersion: '', ffiApiVersion: 0, gitRev: '', engineKind: '' };
  @State loaded: boolean = false;
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark);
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

@Component
export struct SettingsView {
  @StorageProp('isDark') isDark: boolean = false;
  /**
   * 导航栈（MainTabs 传进来；单独用时自己建一个）。
   * 路由名：providers / pricing / soul / notify / usage / ark / doctor / about。
   */
  stack: NavPathStack = new NavPathStack();

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  @Builder
  routes(name: string) {
    if (name === 'providers') {
      ProvidersPage()
    } else if (name === PRICING_ROUTE) {
      PricingPage()
    } else if (name === 'soul') {
      SoulPage()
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
          this.sectionTitle('数据')
          this.usageEntry()
          this.entry('灵魂方舟', '导出、校验、还原书房、账本、会话；扫到密钥整个拦下', 'open_ark', 'ark')
          this.sectionTitle('外观')
          this.entry('默认主题 · 跟随系统明暗', `深色用「${ABYSSAL.name}」，浅色用「${CELADON.name}」。更多主题以后再做。`, 'appearance', '')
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
