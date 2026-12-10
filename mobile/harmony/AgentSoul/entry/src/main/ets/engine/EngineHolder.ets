// 全局只有一个引擎。EntryAbility 启动时尝试打开真引擎（LiveEngine）并装进来；
// 没装（预览器、还没接绑定）就是假引擎，界面顶部标「演示模式」。打开失败时记下原因，界面说明并给「重试」，
// 不悄悄用假数据。
import { EngineApi } from './EngineApi';
import { FakeEngine } from './FakeEngine';

/** AppStorage 里的提示：密钥柜确定解不开、重建过一把，存过的 Key 要重新输入。空串表示没有。 */
export const VAULT_NOTICE_KEY: string = 'vaultNotice';

let current: EngineApi = new FakeEngine(false);
let openError: string = '';
let retry: (() => Promise<void>) | null = null;

export function getEngine(): EngineApi {
  return current;
}

export function installEngine(e: EngineApi): void {
  current = e;
  openError = '';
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
