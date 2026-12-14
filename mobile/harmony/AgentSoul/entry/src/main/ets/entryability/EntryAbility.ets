import UIAbility from '@ohos.app.ability.UIAbility';
import AbilityConstant from '@ohos.app.ability.AbilityConstant';
import ConfigurationConstant from '@ohos.app.ability.ConfigurationConstant';
import Want from '@ohos.app.ability.Want';
import window from '@ohos.window';
import common from '@ohos.app.ability.common';
import { Configuration } from '@ohos.app.ability.Configuration';
import { HeartbeatKind } from '../engine/EngineApi';
import { appVisible, publishAppVisible } from '../engine/EngineBus';
import {
  getEngine,
  installEngine,
  peekEngine,
  setEngineOpenError,
  setOnReopened,
  setOpenRetry,
  shutdownEngine
} from '../engine/EngineHolder';
import { FAKE_SCENARIO_KEY, FAKE_SCENARIO_STATIC, FakeEngine, parseFakeScenario } from '../engine/FakeEngine';
import { mapError, openLiveEngine } from '../engine/LiveEngine';
import { startHeartbeatTimer } from '../common/platform/HeartbeatTimer';
import { platformForeground, startPlatform, stopPlatform } from '../common/platform/Platform';
import { reportFacts } from '../common/platform/PlatformFacts';

/// 系统明暗写进 AppStorage('isDark')，界面按它选默认主题（深色 Abyssal / 浅色 Celadon）。
function isDarkMode(mode: ConfigurationConstant.ColorMode | undefined): boolean {
  return mode === ConfigurationConstant.ColorMode.COLOR_MODE_DARK;
}

/// 假场景开关：启动参数 want.parameters['agentsoul.fake']（字符串）优先，其次是 FakeEngine.ets 的静态开关。空串 = 不开。
function fakeSpecOf(want: Want): string {
  const params = want.parameters;
  if (params !== undefined) {
    const v = params[FAKE_SCENARIO_KEY];
    if (typeof v === 'string') {
      return (v as string).trim();
    }
  }
  return FAKE_SCENARIO_STATIC;
}

/// 发一次心跳；出错只记日志（心跳不是闹钟，错过了不追补）。
async function beat(kind: HeartbeatKind): Promise<void> {
  try {
    await getEngine().heartbeat(kind);
  } catch (e) {
    console.warn(`AgentSoul 心跳出错：${(e as Error).message}`);
  }
}

/// 冷启动 / 重新装上引擎后：告诉引擎人在场，再做一次冷启动心跳（续跑上次断掉的心跳；去抖由引擎判）。不等它跑完。
function coldStartBeat(): void {
  getEngine().setAppVisible(true);
  beat(HeartbeatKind.ColdStart);
}

/// 引擎重开（方舟导回手机导出包之后 EngineHolder.restartEngine）：新引擎上补做冷启动做过的事（同安卓 AgentSoulApp 的
/// onReopened）——告诉它人在不在场、冷启动心跳、按新引擎的策略重排定时心跳（同安卓重排 WorkScheduler）、
/// 把平台事实（通知权限、后台回合、周期任务）整份再报一次（新引擎里是默认值）。
/// 由 EngineHolder 在重启成功后同步调用，这里不阻塞（心跳不等它跑完）。
function onEngineReopened(): void {
  getEngine().setAppVisible(appVisible());
  beat(HeartbeatKind.ColdStart);
  startHeartbeatTimer();
  reportFacts();
}

/// 打开真引擎并装进 EngineHolder。打不开就记下原因，页面会显示出来，不悄悄换成假数据。
/// fakeSpec 非空（假场景开关）时不开真引擎，装带假场景的假引擎。
async function bootEngine(ctx: common.UIAbilityContext, fakeSpec: string): Promise<void> {
  if (fakeSpec.length > 0) {
    const sc = parseFakeScenario(fakeSpec);
    sc.cacheDir = ctx.cacheDir;
    installEngine(new FakeEngine(true, sc));
    coldStartBeat();
    return;
  }
  // 同一进程里 Ability 重建：真引擎已经开着（同一个数据根只能开一次），重新接上事件就行
  const cur = peekEngine();
  if (cur.kind === 'live') {
    installEngine(cur);
    coldStartBeat();
    return;
  }
  try {
    installEngine(await openLiveEngine(ctx));
  } catch (e) {
    setEngineOpenError(`引擎没能启动：${mapError(e as Error).message}`);
    return;
  }
  coldStartBeat();
}

export default class EntryAbility extends UIAbility {
  private fakeSpec: string = '';
  /// 引擎装好了没有：之前的 onForeground / onBackground 不碰引擎（冷启动由 bootEngine 自己报在场）。
  private booted: boolean = false;
  /// 第一次 onForeground 是冷启动本身，不另发前台心跳。
  private firstForeground: boolean = true;

  onCreate(want: Want, launchParam: AbilityConstant.LaunchParam): void {
    AppStorage.setOrCreate<boolean>('isDark', isDarkMode(this.context.config.colorMode));
    this.fakeSpec = fakeSpecOf(want);
  }

  onConfigurationUpdate(newConfig: Configuration): void {
    AppStorage.setOrCreate<boolean>('isDark', isDarkMode(newConfig.colorMode));
  }

  onWindowStageCreate(windowStage: window.WindowStage): void {
    // 先开引擎（原生库、HUKS 数据密钥、SoulEngine.open），再加载页面：页面一上来就能读到真状态。
    // 打不开（比如 HUKS 暂时出错）时页面给「重试」，用的就是这里登记的同一个做法。
    const ctx = this.context;
    const spec = this.fakeSpec;
    setOpenRetry(() => bootEngine(ctx, spec));
    setOnReopened(onEngineReopened);
    bootEngine(ctx, spec).then(() => {
      this.booted = true;
      // 提示音、系统通知、定时心跳、平台事实（common/platform/Platform.ets）
      startPlatform(ctx);
      windowStage.loadContent('pages/Index', (err) => {
        if (err.code) {
          console.error(`AgentSoul 页面没加载出来：${err.code} ${err.message}`);
        }
      });
    });
  }

  /// 回到前台：告诉引擎人在场，补一次前台心跳（10 分钟去抖由引擎判），再按同步方法重取一次总线状态。
  onForeground(): void {
    publishAppVisible(true);
    if (this.firstForeground) {
      this.firstForeground = false;
      return;
    }
    if (!this.booted) {
      return;
    }
    const e = getEngine();
    e.setAppVisible(true);
    beat(HeartbeatKind.Foreground);
    e.refreshEvents();
    platformForeground();
  }

  /// 退到后台：告诉引擎人不在（自主判定用）。
  onBackground(): void {
    publishAppVisible(false);
    if (!this.booted) {
      return;
    }
    getEngine().setAppVisible(false);
  }

  /// 退出：停掉引擎事件循环。
  onDestroy(): void {
    setOnReopened(null);
    stopPlatform();
    shutdownEngine();
  }
}
