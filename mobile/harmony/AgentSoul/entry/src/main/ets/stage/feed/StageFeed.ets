/*
 * 情绪喂入适配：对话页（view/ChatView.ets）收到的 TurnUpdate 累加成 StageTurnInput，再交给 StageMood.feed。
 * 照安卓 ChatViewModel.follow 里每次回合快照变化就 StageMood.feed(st)、放掉回合（detach）时 feed(null)。
 *
 * - turnId：ChatView 自己记一个「这一次跟随用的回合键」：接回 / 续跑时开头就知道真回合 id 就用它；新开的回合在拿到控制之前
 *   还不知道 id，就用跟随号拼一个本地键（同一次跟随里不换，免得导演以为换了回合又从头开始）。
 * - reasoning / text：整轮累加（ChatView 的 liveReasoning / liveText，步与步之间不清空）。
 * - tools：ChatView 的 liveTools（按 callId 合并），running = 状态是 Running。
 * - pendingAskId：ask_user 面板开着时的 AskPrompt.id；pendingApprovalId：审批弹窗出来、还没批 / 拒的 ApprovalPrompt.id。
 * - 结束：Finished 带的 TurnEnd；completed = EndKind.Completed，hasError = Failed 或 detail 非空。
 *
 * 朗读：安卓只有系统 TextToSpeech（本机朗读）念的时候调 StageMood.setTtsSpeaking；鸿蒙 API 12 没有本机朗读
 * （common/platform/Notifier.ets 的 LOCAL_TTS_AVAILABLE = false），在线合成的音频安卓也不算朗读，所以这里不接，
 * ttsSpeaking 恒为 false。以后 Notifier 有了本机朗读，在它开始 / 结束时调 stageTtsSpeaking(true / false) 即可。
 */
import { EndKind, ToolRun, ToolRunStatus, TurnEnd } from '../../engine/EngineApi';
import { LOCAL_TTS_AVAILABLE } from '../../common/platform/Notifier';
import { StageMood, StageToolInput, StageTurnInput } from '../logic/StageMood';

/** 组一份回合快照。end 为 null 表示还没结束。 */
export function stageTurnInputOf(turnId: string | null, reasoning: string, text: string, tools: ToolRun[],
  askId: string | null, approvalId: string | null, end: TurnEnd | null): StageTurnInput {
  const list: StageToolInput[] = tools.map((t: ToolRun): StageToolInput => {
    const v: StageToolInput = { callId: t.id, name: t.name, running: t.status === ToolRunStatus.Running };
    return v;
  });
  const input: StageTurnInput = {
    turnId: turnId,
    reasoning: reasoning,
    text: text,
    tools: list,
    pendingAskId: askId,
    pendingApprovalId: approvalId,
    finished: end !== null,
    completed: end !== null && end.kind === EndKind.Completed,
    hasError: end !== null && (end.kind === EndKind.Failed || end.detail.length > 0)
  };
  return input;
}

/** 本机朗读开始 / 结束（安卓 Notifier 的 UtteranceProgressListener 调的那个）。鸿蒙没有本机朗读时什么都不做。 */
export function stageTtsSpeaking(active: boolean): void {
  if (!LOCAL_TTS_AVAILABLE && active) {
    return;
  }
  StageMood.setTtsSpeaking(active);
}
