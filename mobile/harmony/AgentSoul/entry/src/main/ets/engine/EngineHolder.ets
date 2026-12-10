// 全局只有一个引擎。EntryAbility 启动时尝试打开真引擎（LiveEngine）并装进来；
// 没装（预览器、还没接绑定）就是假引擎，界面顶部标「演示模式」。打开失败时记下原因，界面说明，不悄悄用假数据。
import { EngineApi } from './EngineApi';
import { FakeEngine } from './FakeEngine';

let current: EngineApi = new FakeEngine(false);
let openError: string = '';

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
