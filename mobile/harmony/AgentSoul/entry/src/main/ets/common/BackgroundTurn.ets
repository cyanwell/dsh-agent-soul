// 回合进行中切到后台时，向系统申请短时任务，争取把这一轮跑完（报告 dsh-Go解析.md §5.3 的最小版）。
// - 只在有回合在跑时申请：回合开始申请，回合结束归还；系统收回时间（到期回调）时也归还，不常驻；
// - 拿不到或用完了，回合照旧可能被中断。内核能续跑被打断的回合，界面行为同安卓；
// - 申请失败（配额用完、系统不支持）不影响回合本身，只是少了这层保护。
import backgroundTaskManager from '@ohos.resourceschedule.backgroundTaskManager';

let requestId: number = -1;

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
