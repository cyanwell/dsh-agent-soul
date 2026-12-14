import Foundation

/*
 * 情绪喂入适配：对话页（UI/ChatModel.swift）正在跟的回合 → StageTurnInput → StageMood.feed。
 * 照安卓 ChatViewModel.follow 里每次回合快照变化就 StageMood.feed(st)、放掉回合（detach）时 feed(nil)；写法同鸿蒙 ChatView.feedStage。
 *
 * - turnId：ChatModel 拿到回合控制（TurnControl.turnId）以后才喂，所以一直是真回合 id；
 * - reasoning / text：LiveState 里整轮累加的思考 / 正文（步与步之间不清空）；
 * - tools：LiveState.tools（按 callId 合并），running = 状态是 .running；
 * - pendingAskId：ask_user 弹层开着时的 AskPrompt.id；pendingApprovalId：审批弹窗出来、还没批 / 拒的 ApprovalPrompt.id；
 * - 结束：.finished 带的 TurnEnd；completed = .completed，hasError = .failed。
 *
 * 朗读：Platform/Notifier.swift 的本机朗读（AVSpeechSynthesizer）开始 / 结束时调 StageMood.setTtsSpeaking（同安卓 Notifier 的
 * UtteranceProgressListener）；在线合成的音频安卓也不算朗读，这里同样不接。
 */
func stageTurnInputOf(
    turnId: String,
    live: LiveState,
    askId: String?,
    approvalId: String?,
    end: TurnEnd?
) -> StageTurnInput {
    var completed = false
    var hasError = false
    if let e = end {
        switch e {
        case .completed:
            completed = true
        case .failed:
            hasError = true
        case .cancelled, .interrupted, .unconfirmed, .stepLimit, .loopFused:
            break
        }
    }
    return StageTurnInput(
        turnId: turnId,
        reasoning: live.reasoning,
        text: live.text,
        tools: live.tools.map { StageToolInput(callId: $0.id, name: $0.name, running: $0.status == .running) },
        pendingAskId: askId,
        pendingApprovalId: approvalId,
        finished: end != nil,
        completed: completed,
        hasError: hasError
    )
}
