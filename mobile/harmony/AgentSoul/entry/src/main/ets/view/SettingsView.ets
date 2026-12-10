// 底栏「设置」：模型与供应商、灵魂机制（心跳）、灵魂方舟（导出）、提示与语音、外观（先用默认主题）、关于与诊断。
// 子页走 Navigation + NavDestination；导航栈由 MainTabs 传进来（只读横幅要能直接推到「灵魂机制」）。
import { AboutInfo, EngineApi } from '../engine/EngineApi';
import { getEngine } from '../engine/EngineHolder';
import { ABYSSAL, CELADON, Palette, paletteFor } from '../common/Theme';
import { ArkPage } from './ArkPage';
import { NotifyPage } from './NotifyPage';
import { ProvidersPanel } from './ProvidersPanel';
import { SoulPage } from './SoulPage';

/** 设置 → 模型与供应商。 */
@Component
struct ProvidersPage {
  build() {
    NavDestination() {
      ProvidersPanel()
    }
    .title('模型与供应商')
  }
}

/** 设置 → 关于与诊断：版本和引擎身份。 */
@Component
struct AboutPage {
  @StorageProp('isDark') isDark: boolean = false;
  @State info: AboutInfo = { coreVersion: '', ffiApiVersion: 0, gitRev: '', engineKind: '' };
  @State loaded: boolean = false;
  private engine: EngineApi = getEngine();

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  aboutToAppear(): void {
    this.load();
  }

  async load(): Promise<void> {
    this.info = await this.engine.about();
    this.loaded = true;
  }

  build() {
    NavDestination() {
      Column({ space: 10 }) {
        Text('版本')
          .fontSize(13)
          .fontColor(this.p.textMuted)
        Text('AgentSoul 手机端 0.2.0')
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
  /** 导航栈（MainTabs 传进来；单独用时自己建一个）。路由名：providers / soul / ark / notify / about。 */
  stack: NavPathStack = new NavPathStack();

  get p(): Palette {
    return paletteFor(this.isDark);
  }

  @Builder
  routes(name: string) {
    if (name === 'providers') {
      ProvidersPage()
    } else if (name === 'soul') {
      SoulPage()
    } else if (name === 'ark') {
      ArkPage()
    } else if (name === 'notify') {
      NotifyPage()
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
          this.sectionTitle('灵魂')
          this.entry('灵魂机制', '心跳：立即做一次、看每一步的结果；定时心跳和自主的说明', 'open_soul', 'soul')
          this.entry('灵魂方舟', '导出备份：书房、账本、会话打成一个包，经系统文件选择器存出去', 'open_ark', 'ark')
          this.sectionTitle('提示')
          this.entry('提示与语音', '需要你处理、任务完成时响一声或念一句；系统通知', 'open_notify', 'notify')
          this.sectionTitle('外观')
          this.entry('默认主题 · 跟随系统明暗', `深色用「${ABYSSAL.name}」，浅色用「${CELADON.name}」。更多主题以后再做。`, 'appearance', '')
          this.sectionTitle('关于')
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
