// 定时心跳（O-02 第二步）在鸿蒙上的退一步做法：App 进程活着时，按引擎的 heartbeatPolicy() 在本进程里定时做。
// - 定时心跳（Periodic）每 periodicMinutes 分钟一次；自主（AutonomyPeriodic）只在策略里打开了才按 autonomyPeriodicMinutes 做；
//   每次做完重新取一次策略再排下一次（策略会变）。时机、预算、去抖都由引擎判，这里只负责「到点叫一声」。
// - 心跳不是闹钟：没有「错过」这回事，不追补；出错只记日志。App 切到后台被系统冻结后计时器就停了，
//   回到前台时 EntryAbility 会补一次前台心跳（10 分钟去抖由引擎判）。
// - 为什么不用系统周期任务（WorkSchedulerExtensionAbility）：它跑在单独的扩展进程里，拿不到 App 进程里这一个引擎；
//   在那边再开一个引擎会和 App 抢单写锁（详见 README「定时心跳」）。所以 reportPlatform 如实报 periodicScheduled = false。
import { HeartbeatKind, HeartbeatSchedule } from '../../engine/EngineApi';
import { getEngine } from '../../engine/EngineHolder';

/** 两次之间最少隔这么多分钟（防策略给出离谱的小数）。 */
const MIN_MINUTES: number = 15;
/** 策略取不到时隔多久再试。 */
const RETRY_MINUTES: number = 30;
/** 给引擎的截止时间（同安卓 WORKER_DEADLINE_MS：9 分钟），到点就停在步骤边界上。 */
const DEADLINE_MS: number = 9 * 60 * 1000;

let generation: number = 0;
let beatTimer: number = -1;
let autoTimer: number = -1;
let lastBeatAt: number = 0;
let lastAutoAt: number = 0;

/** 开始定时（重复调会先停掉旧的）。 */
export function startHeartbeatTimer(): void {
  stopHeartbeatTimer();
  const gen = generation;
  plan(HeartbeatKind.Periodic, gen);
  plan(HeartbeatKind.AutonomyPeriodic, gen);
}

/** 停掉定时（App 退出时）。正在跑的那次心跳照常跑完。 */
export function stopHeartbeatTimer(): void {
  generation += 1;
  if (beatTimer >= 0) {
    clearTimeout(beatTimer);
    beatTimer = -1;
  }
  if (autoTimer >= 0) {
    clearTimeout(autoTimer);
    autoTimer = -1;
  }
}

/** 上一次定时心跳是什么时候（毫秒时间戳；0 = 这次运行里还没做过）。 */
export function lastTimerBeatAt(): number {
  return lastBeatAt;
}

/** 上一次定时自主是什么时候（毫秒时间戳；0 = 还没做过）。 */
export function lastTimerAutonomyAt(): number {
  return lastAutoAt;
}

function minutesMs(m: number): number {
  return Math.max(MIN_MINUTES, Math.round(m)) * 60 * 1000;
}

function setTimer(kind: HeartbeatKind, id: number): void {
  if (kind === HeartbeatKind.Periodic) {
    beatTimer = id;
  } else {
    autoTimer = id;
  }
}

/** 取策略，排下一次。自主没打开时不做，只按定时心跳的间隔再看一眼策略。 */
function plan(kind: HeartbeatKind, gen: number): void {
  getEngine().heartbeatPolicy().then((p: HeartbeatSchedule) => {
    if (gen !== generation) {
      return;
    }
    const periodic = kind === HeartbeatKind.Periodic;
    const act = periodic || p.autonomyEnabled;
    const minutes = periodic ? p.periodicMinutes : (p.autonomyEnabled ? p.autonomyPeriodicMinutes : p.periodicMinutes);
    const id = setTimeout(() => {
      fire(kind, gen, act);
    }, minutesMs(minutes));
    setTimer(kind, id);
  }).catch((err: Error) => {
    console.warn(`AgentSoul 取心跳策略出错：${err.message}`);
    if (gen !== generation) {
      return;
    }
    const id = setTimeout(() => {
      plan(kind, gen);
    }, minutesMs(RETRY_MINUTES));
    setTimer(kind, id);
  });
}

function fire(kind: HeartbeatKind, gen: number, act: boolean): void {
  if (gen !== generation) {
    return;
  }
  if (!act) {
    plan(kind, gen);
    return;
  }
  if (kind === HeartbeatKind.Periodic) {
    lastBeatAt = Date.now();
  } else {
    lastAutoAt = Date.now();
  }
  getEngine().heartbeat(kind, DEADLINE_MS).then(() => {
    plan(kind, gen);
  }).catch((err: Error) => {
    console.warn(`AgentSoul 定时心跳出错：${err.message}`);
    plan(kind, gen);
  });
}
