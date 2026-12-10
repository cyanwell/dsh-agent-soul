// 全局只有一个引擎。EntryAbility 启动时尝试打开真引擎（LiveEngine）并装进来；
// 没装（预览器、还没接绑定）就是假引擎，界面顶部标「演示模式」。打开失败时记下原因，界面说明并给「重试」，
// 不悄悄用假数据。
// 引擎事件（EngineBus）的起停也在这里：装上引擎就 startEvents()，App 退出时 shutdownEngine() 停掉事件循环。
// 重启引擎（FFI 17，方舟导回手机导出包之后）：restartEngine() 关掉再用同一套配置打开，引擎对象本身不换
// （LiveEngine 在里面换原生引擎），换好后 engineGeneration +1，界面按它整页重载。
import { EngineApi, EngineError, ReopenInfo, describeError } from './EngineApi';
import { resetBus } from './EngineBus';
import { FAKE_SCENARIO_STATIC, FakeEngine, parseFakeScenario } from './FakeEngine';

/** AppStorage 里的提示：密钥柜确定解不开、重建过一把，存过的 Key 要重新输入。空串表示没有。 */
export const VAULT_NOTICE_KEY: string = 'vaultNotice';

/**
 * AppStorage：正在重启引擎（boolean）。restartEngine() 一开始就写 true、先让出一帧再关引擎，
 * 界面绑它画全屏等待页（关引擎会把 JS 线程卡住最多 3 秒，这期间动画也会停，等待页用静态文字更稳）。成功或失败都写回 false。
 */
export const ENGINE_RESTARTING_KEY: string = 'busRestarting';
/** AppStorage：引擎代数（number，从 0 起）。每次重启成功 +1：页面收到变化要整页重载（列表、会话、正在跟的回合都作废）。 */
export const ENGINE_GENERATION_KEY: string = 'engineGeneration';
/**
 * AppStorage：上一次重启没成功的原因（string，空串 = 没出错）。非空时引擎处在关闭状态（调用一律报 ENGINE_CLOSED），
 * 界面要挡住别的操作，给「再试一次」（再调 restartEngine()）。
 */
export const ENGINE_RESTART_ERROR_KEY: string = 'engineRestartError';
/**
 * AppStorage：最近一次打开引擎时的换根说明（string，BootstrapReport.restoreNote；空串 = 没有）。
 * 冷启动时也会有（上次换到一半被杀，这次接着换完）。界面可以显示一次后自己记下「已读」。
 */
export const ENGINE_RESTORE_NOTE_KEY: string = 'engineRestoreNote';

/** 关引擎给后台任务收尾的时限（毫秒），同契约 shutdown 的默认值。 */
const SHUTDOWN_TIMEOUT_MS: number = 3000;
/** 写下「正在重启」以后让出这么久，等界面先把等待页画出来（60Hz 下约 4 帧）。 */
const RESTART_YIELD_MS: number = 64;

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
let generation: number = 0;
let restarting: Promise<string | null> | null = null;
let reopenedHook: (() => void) | null = null;
let lastReopen: ReopenInfo | null = null;

function sleep(ms: number): Promise<void> {
  return new Promise<void>((resolve) => {
    setTimeout(() => {
      resolve();
    }, ms);
  });
}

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
  const note = e.lastRestoreNote();
  AppStorage.setOrCreate<string>(ENGINE_RESTORE_NOTE_KEY, note !== null ? note : '');
  AppStorage.setOrCreate<number>(ENGINE_GENERATION_KEY, generation);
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

// —— 重启引擎（FFI 17，契约 §1.17 H） ——

/**
 * EntryAbility 登记：新引擎换上以后要补做的冷启动那几件事（告诉它人在不在场、冷启动心跳、按新策略重排定时心跳、
 * 把平台事实整份再报一次；同安卓 EngineHolder.onReopened）。在 restartEngine 里同步调用，里面不要阻塞。
 */
export function setOnReopened(f: (() => void) | null): void {
  reopenedHook = f;
}

/** 引擎代数（同 AppStorage ENGINE_GENERATION_KEY）。 */
export function engineGeneration(): number {
  return generation;
}

/** 是不是正在重启。 */
export function isRestarting(): boolean {
  return restarting !== null;
}

/** 最近一次重启成功的结果（取消了几个回合、有没有超时被放下）；还没重启过是 null。 */
export function lastReopenInfo(): ReopenInfo | null {
  return lastReopen;
}

/**
 * 关掉引擎、用同一套配置再打开（方舟导回手机导出包之后 arkRestore 返回 restartRequired = true 时调；新引擎打开时才换根）。
 * 返回新引擎打开时的换根说明（BootstrapReport.restoreNote），没有是 null。
 *
 * 顺序：
 * 1. AppStorage 写 busRestarting = true、清掉上次的错误，让出一帧（界面先画出等待页）；
 * 2. 停事件循环；引擎 reopen：shutdown（同步，最多 3 秒：在跑的回合一律取消，各自的回合流收到 Finished(Cancelled)
 *    后自己收尾）→ 同一套配置、同一个加密器、新的事件队列 open（换根在这一步）；
 * 3. 清总线、重新起事件循环，补做冷启动那几件事（setOnReopened 登记的），engineGeneration +1；
 * 4. busRestarting = false。
 *
 * 失败（新引擎打不开）：reject 一个 EngineError（message 是给人看的原因），AppStorage engineRestartError 也写上同一句，
 * busRestarting 写回 false。这时引擎处在关闭状态，界面给「再试一次」，再调本函数即可（shutdown 幂等）。
 * 正在重启时再调，拿到的是同一个 Promise。
 */
export function restartEngine(): Promise<string | null> {
  const cur = restarting;
  if (cur !== null) {
    return cur;
  }
  const p = runRestart();
  restarting = p;
  return p;
}

async function runRestart(): Promise<string | null> {
  try {
    return await restartOnce();
  } finally {
    restarting = null;
  }
}

async function restartOnce(): Promise<string | null> {
  AppStorage.setOrCreate<boolean>(ENGINE_RESTARTING_KEY, true);
  AppStorage.setOrCreate<string>(ENGINE_RESTART_ERROR_KEY, '');
  await sleep(RESTART_YIELD_MS);
  const e = current;
  // 事件循环先停（最多 1 秒内退出；已经取到手的照样分发）。回合流不用停：shutdown 会让每个回合收到 Finished
  e.stopEvents();
  let info: ReopenInfo;
  try {
    info = await e.reopen(SHUTDOWN_TIMEOUT_MS);
  } catch (err) {
    const ee: EngineError = err instanceof EngineError ? (err as EngineError) :
      new EngineError(`引擎没能重新打开：${describeError(err as Error)}`, 'ENGINE_REOPEN');
    console.error(`AgentSoul 重启引擎失败：${ee.code} ${ee.message}`);
    AppStorage.setOrCreate<string>(ENGINE_RESTART_ERROR_KEY, ee.message);
    AppStorage.setOrCreate<boolean>(ENGINE_RESTARTING_KEY, false);
    throw ee;
  }
  lastReopen = info;
  console.info(`AgentSoul 引擎已重开：取消回合 ${info.cancelledTurns} 个${info.forced ? '，有任务超时被放下' : ''}`);
  // 新引擎：总线从头来（只读、未读、待续跑、在跑的回合、体检报告都按新引擎重取），再起事件循环
  resetBus();
  eventsStarted = true;
  e.startEvents();
  const note = info.restoreNote !== undefined ? info.restoreNote : null;
  AppStorage.setOrCreate<string>(ENGINE_RESTORE_NOTE_KEY, note !== null ? note : '');
  const hook = reopenedHook;
  if (hook !== null) {
    try {
      hook();
    } catch (x) {
      console.warn(`AgentSoul 引擎重开后的收尾出错：${(x as Error).message}`);
    }
  }
  generation += 1;
  AppStorage.setOrCreate<number>(ENGINE_GENERATION_KEY, generation);
  AppStorage.setOrCreate<boolean>(ENGINE_RESTARTING_KEY, false);
  return note;
}
