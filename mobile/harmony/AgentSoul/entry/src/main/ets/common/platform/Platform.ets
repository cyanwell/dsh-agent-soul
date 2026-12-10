// 平台能力的总开关：EntryAbility 只调这里三个函数（起来、回前台、退出），不用知道里面有什么。
// - 提示音与语音播报（Notifier.ets）：订阅 EngineBus，拿到 cue 就放；
// - 系统通知（SystemNotice.ets）：后台时的「等你回答 / 批准 / 做完了」提醒，通知权限；
// - 定时心跳（HeartbeatTimer.ets）：App 进程活着时按策略定时心跳（系统周期任务做不到，见 README）；
// - 平台事实（PlatformFacts.ets）：通知权限、后台回合、周期任务，整份报给引擎。
import common from '@ohos.app.ability.common';
import { startHeartbeatTimer, stopHeartbeatTimer } from './HeartbeatTimer';
import { initNotifier, stopNotifier } from './Notifier';
import { setPeriodicScheduled } from './PlatformFacts';
import { initSystemNotice, refreshNotificationPermission } from './SystemNotice';

let started: boolean = false;

/** 引擎装好以后调一次（同一个 Ability 重复调不会重复订阅）。 */
export function startPlatform(ctx: common.UIAbilityContext): void {
  if (started) {
    return;
  }
  started = true;
  initSystemNotice(ctx);
  initNotifier(ctx.cacheDir);
  startHeartbeatTimer();
  // 系统周期任务没排（原因见 README「定时心跳」）：如实报；查完通知权限会再整份报一次
  setPeriodicScheduled(false);
  refreshNotificationPermission();
}

/** 回到前台：用户可能在系统设置里改了通知权限，重查一次再报给引擎（重试开引擎后也靠这一下补报）。 */
export function platformForeground(): void {
  if (!started) {
    return;
  }
  refreshNotificationPermission();
}

/** App 退出：停掉定时、退订总线。 */
export function stopPlatform(): void {
  if (!started) {
    return;
  }
  started = false;
  stopHeartbeatTimer();
  stopNotifier();
}
