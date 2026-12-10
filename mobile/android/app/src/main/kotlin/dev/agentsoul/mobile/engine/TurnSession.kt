package dev.agentsoul.mobile.engine

import android.util.Log
import dev.agentsoul.mobile.core.ApprovalRequest
import dev.agentsoul.mobile.core.AskUserRequest
import dev.agentsoul.mobile.core.MemoryRecall
import dev.agentsoul.mobile.core.TextChunk
import dev.agentsoul.mobile.core.ToolEvent
import dev.agentsoul.mobile.core.TurnObserver
import dev.agentsoul.mobile.core.TurnState
import dev.agentsoul.mobile.core.TurnSummary
import dev.agentsoul.mobile.core.UsageView
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/** 一个回合在界面上的状态。所有字段都由回调归约得到。 */
data class TurnUiState(
    val turnId: String? = null,
    val state: TurnState? = null,
    val text: String = "",
    val reasoning: String = "",
    val chunks: Int = 0,
    val lastSeq: Long = -1,
    /** 文本批次的 seq 是否出现过不连续（用来验证 Rust 侧的顺序保证）。 */
    val outOfOrder: Boolean = false,
    /** 工具卡片：按 callId 合并，保留出现顺序。 */
    val tools: List<ToolEvent> = emptyList(),
    val usage: UsageView? = null,
    val finished: TurnSummary? = null,
    /** 收到 on_finished 之后又来的回调次数（合同要求恒为 0）。 */
    val callbacksAfterFinish: Int = 0,
    val pendingAsk: AskUserRequest? = null,
    val pendingApproval: ApprovalRequest? = null,
    /** 主动想起放进这一轮包尾的旧记忆（FFI 17，每个回合至多一条）。 */
    val recalls: List<MemoryRecall> = emptyList(),
)

/**
 * [TurnObserver] 的实现（DESIGN.md v0.2 §5.2、§5.6）：把每个回调归约进 [StateFlow]。
 * 归约用 `update {}`（CAS），天然合并、不丢、不堆积；不阻塞，也不在回调里同步调用引擎。
 */
class TurnSession : TurnObserver {

    private val _ui = MutableStateFlow(TurnUiState())
    val ui: StateFlow<TurnUiState> = _ui.asStateFlow()

    override fun onState(turnId: String, state: TurnState) = reduce {
        // 离开等待态说明已经回答 / 批准过了：弹窗收起
        it.copy(
            turnId = turnId,
            state = state,
            pendingAsk = if (state is TurnState.WaitingUser) it.pendingAsk else null,
            pendingApproval = if (state is TurnState.WaitingApproval) it.pendingApproval else null,
        )
    }

    override fun onText(turnId: String, chunk: TextChunk) = reduce { s ->
        val seq = chunk.seq.toLong()
        s.copy(
            turnId = turnId,
            text = s.text + chunk.text,
            chunks = s.chunks + 1,
            lastSeq = seq,
            outOfOrder = s.outOfOrder || seq != s.lastSeq + 1,
        )
    }

    override fun onReasoning(turnId: String, chunk: TextChunk) = reduce { it.copy(reasoning = it.reasoning + chunk.text) }

    override fun onTool(turnId: String, event: ToolEvent) = reduce { s ->
        val i = s.tools.indexOfFirst { it.callId == event.callId }
        s.copy(tools = if (i < 0) s.tools + event else s.tools.toMutableList().also { l -> l[i] = event })
    }

    override fun onAskUser(turnId: String, request: AskUserRequest) = reduce { it.copy(pendingAsk = request) }

    override fun onApproval(turnId: String, request: ApprovalRequest) = reduce { it.copy(pendingApproval = request) }

    override fun onUsage(turnId: String, usage: UsageView) = reduce { it.copy(usage = usage) }

    override fun onMemoryRecall(turnId: String, recall: MemoryRecall) = reduce { it.copy(recalls = it.recalls + recall) }

    override fun onFinished(turnId: String, summary: TurnSummary) = reduce {
        it.copy(turnId = turnId, finished = summary, pendingAsk = null, pendingApproval = null)
    }

    private inline fun reduce(crossinline f: (TurnUiState) -> TurnUiState) {
        try {
            _ui.update { s -> if (s.finished != null) s.copy(callbacksAfterFinish = s.callbacksAfterFinish + 1) else f(s) }
        } catch (t: Throwable) {
            Log.w("AgentSoul", "TurnObserver 回调出错：${t.javaClass.simpleName}")
        }
    }
}
