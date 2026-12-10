import UIAbility from '@ohos.app.ability.UIAbility';
import AbilityConstant from '@ohos.app.ability.AbilityConstant';
import ConfigurationConstant from '@ohos.app.ability.ConfigurationConstant';
import Want from '@ohos.app.ability.Want';
import window from '@ohos.window';
import common from '@ohos.app.ability.common';
import { Configuration } from '@ohos.app.ability.Configuration';
import { installEngine, setEngineOpenError, setOpenRetry } from '../engine/EngineHolder';
import { mapError, openLiveEngine } from '../engine/LiveEngine';

/// 系统明暗写进 AppStorage('isDark')，界面按它选默认主题（深色 Abyssal / 浅色 Celadon）。
function isDarkMode(mode: ConfigurationConstant.ColorMode | undefined): boolean {
  return mode === ConfigurationConstant.ColorMode.COLOR_MODE_DARK;
}

/// 打开真引擎并装进 EngineHolder。打不开就记下原因，页面会显示出来，不悄悄换成假数据。
async function bootEngine(ctx: common.UIAbilityContext): Promise<void> {
  try {
    installEngine(await openLiveEngine(ctx));
  } catch (e) {
    setEngineOpenError(`引擎没能启动：${mapError(e as Error).message}`);
  }
}

export default class EntryAbility extends UIAbility {
  onCreate(want: Want, launchParam: AbilityConstant.LaunchParam): void {
    AppStorage.setOrCreate<boolean>('isDark', isDarkMode(this.context.config.colorMode));
  }

  onConfigurationUpdate(newConfig: Configuration): void {
    AppStorage.setOrCreate<boolean>('isDark', isDarkMode(newConfig.colorMode));
  }

  onWindowStageCreate(windowStage: window.WindowStage): void {
    // 先开引擎（原生库、HUKS 数据密钥、SoulEngine.open），再加载页面：页面一上来就能读到真状态。
    // 打不开（比如 HUKS 暂时出错）时页面给「重试」，用的就是这里登记的同一个做法。
    const ctx = this.context;
    setOpenRetry(() => bootEngine(ctx));
    bootEngine(ctx).then(() => {
      windowStage.loadContent('pages/Index', (err) => {
        if (err.code) {
          console.error(`AgentSoul 页面没加载出来：${err.code} ${err.message}`);
        }
      });
    });
  }
}
