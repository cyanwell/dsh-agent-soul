// App 层探测到的平台事实（通知权限、后台回合、周期任务）：引擎自己看不到，由这里汇总后整份报给引擎
// （reportPlatform 一次给三项，同安卓 WorkScheduler.schedule 末尾那一下）。谁改了哪一项就调对应的 set…，这里负责合起来再报。
// 界面要显示通知权限时绑 AppStorage(PLATFORM_NOTIFY_KEY)。
import { PlatformReport } from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';

/** 系统通知有没有允许（boolean）。设置页「提示与语音」「灵魂机制」显示用。 */
export const PLATFORM_NOTIFY_KEY: string = 'platformNotifyGranted';

let notificationsGranted: boolean = false;
/**
 * 后台回合能不能拿到系统时间。鸿蒙上靠短时任务（common/BackgroundTurn.ets 的 requestSuspendDelay），所有应用都能申请；
 * 配额用完或系统收回时，回合照旧可能被中断（内核能续跑），所以这里报 true，限制写在 README。
 */
let backgroundTurnOk: boolean = true;
/** 系统周期任务排上没有：鸿蒙上没排（原因见 README「定时心跳」），如实报 false。 */
let periodicScheduled: boolean = false;

export function setNotificationsGranted(v: boolean): void {
  notificationsGranted = v;
  AppStorage.setOrCreate<boolean>(PLATFORM_NOTIFY_KEY, v);
  reportFacts();
}

export function setPeriodicScheduled(v: boolean): void {
  periodicScheduled = v;
  reportFacts();
}

export function notificationsAllowed(): boolean {
  return notificationsGranted;
}

export function periodicTaskScheduled(): boolean {
  return periodicScheduled;
}

export function backgroundTurnAllowed(): boolean {
  return backgroundTurnOk;
}

/** 把三项整份报给当前引擎（启动、权限变化、换了引擎之后调）。出错只记日志。 */
export function reportFacts(): void {
  const r: PlatformReport = {
    notificationsGranted: notificationsGranted,
    foregroundServiceOk: backgroundTurnOk,
    periodicScheduled: periodicScheduled
  };
  try {
    getEngine().reportPlatform(r);
  } catch (e) {
    console.warn(`AgentSoul reportPlatform 出错：${(e as Error).message}`);
  }
}
