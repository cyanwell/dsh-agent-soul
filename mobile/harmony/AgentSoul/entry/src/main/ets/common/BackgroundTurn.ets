// 回合进行中切到后台时，向系统申请短时任务，争取把这一轮跑完（报告 dsh-Go解析.md §5.3 的最小版）。
// - 只在有回合在跑时申请：回合开始申请，回合结束归还；系统收回时间（到期回调）时也归还，不常驻；
// - 拿不到或用完了，回合照旧可能被中断。内核能续跑被打断的回合，界面行为同安卓；
// - 申请失败（配额用完、系统不支持）不影响回合本身，只是少了这层保护。
// - 续跑、接回的回合也要（G01 / G05）：watchTurnsForBackground() 订阅 EngineBus 的回合开始 / 结束，统一申请和归还；
//   只算用户发的和续跑的回合（自主回合不占短时任务配额）。还有这类回合在跑就不归还。
import backgroundTaskManager from '@ohos.resourceschedule.backgroundTaskManager';
import { ActiveTurn, TurnEndedEvent, TurnOriginKind } from '../engine/EngineApi';
import { activeTurnList, onTurnEnded, onTurnStarted } from '../engine/EngineBus';

let requestId: number = -1;
let watching: boolean = false;

/** 总线上还在跑的、该保活的回合数（用户发的、续跑的；不含自主回合）。 */
function userTurnsRunning(): number {
  return activeTurnList().filter((t: ActiveTurn) => t.origin !== TurnOriginKind.Autonomy).length;
}

/**
 * 订阅回合开始 / 结束（只订一次，App 活着就一直订着；监听器在换引擎时保留）：
 * 有用户回合或续跑回合开始就申请，全部结束就归还。对话页 aboutToAppear 里调。
 */
export function watchTurnsForBackground(): void {
  if (watching) {
    return;
  }
  watching = true;
  onTurnStarted((t: ActiveTurn) => {
    if (t.origin !== TurnOriginKind.Autonomy) {
      beginTurnBackground();
    }
  });
  onTurnEnded((e: TurnEndedEvent) => {
    settleTurnBackground();
  });
}

/** 回合结束（或没开起来）时调：没有该保活的回合在跑了才归还。 */
export function settleTurnBackground(): void {
  if (userTurnsRunning() === 0) {
    endTurnBackground();
  }
}

/** 回合开始时调：申请短时任务（已经有了就不重复申请）。 */
export function beginTurnBackground(): void {
  if (requestId >= 0) {
    return;
  }
  try {
    const info = backgroundTaskManager.requestSuspendDelay('AgentSoul 回合进行中', () => {
      // 系统要收回时间了：马上归还，免得应用被判超时
      endTurnBackground();
    });
    requestId = info.requestId;
  } catch (e) {
    requestId = -1;
    console.warn(`AgentSoul 没申请到短时任务：${(e as Error).message}`);
  }
}

/** 回合结束时调：归还短时任务。 */
export function endTurnBackground(): void {
  if (requestId < 0) {
    return;
  }
  const id = requestId;
  requestId = -1;
  try {
    backgroundTaskManager.cancelSuspendDelay(id);
  } catch (e) {
    console.warn(`AgentSoul 归还短时任务出错：${(e as Error).message}`);
  }
}
