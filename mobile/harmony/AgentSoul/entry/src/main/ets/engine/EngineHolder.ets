// 全局只有一个引擎。EntryAbility 启动时尝试打开真引擎（LiveEngine）并装进来；
// 没装（预览器、还没接绑定）就是假引擎，界面顶部标「演示模式」。打开失败时记下原因，界面说明并给「重试」，
// 不悄悄用假数据。
// 引擎事件（EngineBus）的起停也在这里：装上引擎就 startEvents()，App 退出时 shutdownEngine() 停掉事件循环。
import { EngineApi } from './EngineApi';
import { resetBus } from './EngineBus';
import { FAKE_SCENARIO_STATIC, FakeEngine, parseFakeScenario } from './FakeEngine';

/** AppStorage 里的提示：密钥柜确定解不开、重建过一把，存过的 Key 要重新输入。空串表示没有。 */
export const VAULT_NOTICE_KEY: string = 'vaultNotice';

/** 默认引擎：假引擎。FakeEngine.ets 的静态开关 FAKE_SCENARIO_STATIC 非空时，带上假场景、跳过首启（预览器里也能看）。 */
function initialEngine(): EngineApi {
  if (FAKE_SCENARIO_STATIC.length > 0) {
    return new FakeEngine(true, parseFakeScenario(FAKE_SCENARIO_STATIC));
  }
  return new FakeEngine(false);
}

let current: EngineApi = initialEngine();
let eventsStarted: boolean = false;
let openError: string = '';
let retry: (() => Promise<void>) | null = null;

/** 当前引擎（第一次取时顺带把它的事件接进 EngineBus）。 */
export function getEngine(): EngineApi {
  if (!eventsStarted) {
    eventsStarted = true;
    current.startEvents();
  }
  return current;
}

/** 看一眼当前引擎，不起事件循环（EntryAbility 判断要不要重开真引擎用）。 */
export function peekEngine(): EngineApi {
  return current;
}

/** 装上引擎：停掉旧引擎的事件循环、清空总线状态，再起新引擎的。同一个引擎再装一次 = 重新起事件循环。 */
export function installEngine(e: EngineApi): void {
  if (eventsStarted && current !== e) {
    current.stopEvents();
  }
  current = e;
  openError = '';
  resetBus();
  eventsStarted = true;
  e.startEvents();
}

/** App 退出（EntryAbility.onDestroy）：停掉事件循环（最多 1 秒内退出）。引擎本身不关，进程退出时一起释放。 */
export function shutdownEngine(): void {
  if (eventsStarted) {
    current.stopEvents();
    eventsStarted = false;
  }
}

/** 真引擎没能打开的原因；空串表示没出错。 */
export function engineOpenError(): string {
  return openError;
}

export function setEngineOpenError(message: string): void {
  openError = message;
}

/** EntryAbility 登记「再开一次引擎」的做法，界面的「重试」用它。 */
export function setOpenRetry(f: () => Promise<void>): void {
  retry = f;
}

/** 再开一次引擎；返回新的错误原因，空串表示这次开好了。 */
export async function retryOpen(): Promise<string> {
  if (retry === null) {
    return openError;
  }
  openError = '';
  await retry();
  return openError;
}

export function setVaultNotice(message: string): void {
  AppStorage.setOrCreate<string>(VAULT_NOTICE_KEY, message);
}
