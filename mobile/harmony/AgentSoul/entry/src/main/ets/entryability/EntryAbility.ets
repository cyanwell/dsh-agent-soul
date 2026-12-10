import UIAbility from '@ohos.app.ability.UIAbility';
import AbilityConstant from '@ohos.app.ability.AbilityConstant';
import ConfigurationConstant from '@ohos.app.ability.ConfigurationConstant';
import Want from '@ohos.app.ability.Want';
import window from '@ohos.window';
import { Configuration } from '@ohos.app.ability.Configuration';

/// 系统明暗写进 AppStorage('isDark')，界面按它选默认主题（深色 Abyssal / 浅色 Celadon）。
function isDarkMode(mode: ConfigurationConstant.ColorMode | undefined): boolean {
  return mode === ConfigurationConstant.ColorMode.COLOR_MODE_DARK;
}

export default class EntryAbility extends UIAbility {
  onCreate(want: Want, launchParam: AbilityConstant.LaunchParam): void {
    AppStorage.setOrCreate<boolean>('isDark', isDarkMode(this.context.config.colorMode));
  }

  onConfigurationUpdate(newConfig: Configuration): void {
    AppStorage.setOrCreate<boolean>('isDark', isDarkMode(newConfig.colorMode));
  }

  onWindowStageCreate(windowStage: window.WindowStage): void {
    windowStage.loadContent('pages/Index', (err) => {
      if (err.code) {
        console.error(`AgentSoul 页面没加载出来：${err.code} ${err.message}`);
      }
    });
  }
}
