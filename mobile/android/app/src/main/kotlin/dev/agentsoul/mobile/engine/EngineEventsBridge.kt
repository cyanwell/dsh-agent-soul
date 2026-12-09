package dev.agentsoul.mobile.engine

import android.util.Log
import dev.agentsoul.mobile.core.AttentionItem
import dev.agentsoul.mobile.core.DoctorReport
import dev.agentsoul.mobile.core.EngineEvents
import dev.agentsoul.mobile.core.HeartbeatOutcome
import dev.agentsoul.mobile.core.ReadOnlyState
import dev.agentsoul.mobile.core.TurnBrief
import dev.agentsoul.mobile.core.TurnOutcome
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/** 引擎级事件，Kotlin 侧的表示。 */
sealed interface EngineEvent {
    data class TurnStarted(val brief: TurnBrief) : EngineEvent
    data class TurnFinished(val turnId: String, val outcome: TurnOutcome) : EngineEvent
    data class Doctor(val report: DoctorReport) : EngineEvent
    data class Heartbeat(val outcome: HeartbeatOutcome) : EngineEvent
    data class InboxChanged(val unread: UInt) : EngineEvent
    data class ReadOnly(val state: ReadOnlyState?) : EngineEvent
    data class Attention(val item: AttentionItem) : EngineEvent
}

/**
 * [EngineEvents] 的实现（DESIGN.md v0.2 §5.2）：回调只做非阻塞的状态更新和 tryEmit，
 * 不阻塞、不在回调里同步调用引擎；任何异常都在这里吞掉并记类名，绝不抛回 Rust。
 */
class EngineEventsBridge : EngineEvents {

    /** Application 挂上的钩子：回合开始时启动 TurnService，后台等待时发提醒通知。钩子里只做非阻塞的事。 */
    interface Hooks {
        fun turnStarted(brief: TurnBrief)

        /** 回合结束（提示音据此判断要不要响）。 */
        fun turnFinished(turnId: String, outcome: TurnOutcome) = Unit

        fun attention(item: AttentionItem)
    }

    @Volatile
    var hooks: Hooks? = null

    private val _events = MutableSharedFlow<EngineEvent>(
        extraBufferCapacity = 64,
        onBufferOverflow = BufferOverflow.DROP_OLDEST,
    )
    val events: SharedFlow<EngineEvent> = _events.asSharedFlow()

    private val _readOnly = MutableStateFlow<ReadOnlyState?>(null)
    val readOnly: StateFlow<ReadOnlyState?> = _readOnly.asStateFlow()

    private val _lastDoctor = MutableStateFlow<DoctorReport?>(null)
    /** 最近一次推过来的体检报告（`run_doctor` 跑完由引擎推送）。 */
    val lastDoctor: StateFlow<DoctorReport?> = _lastDoctor.asStateFlow()

    private val _activeTurns = MutableStateFlow<Set<String>>(emptySet())
    /** 正在跑的回合；P3 的 TurnService 据此启停。状态流不会丢更新。 */
    val activeTurns: StateFlow<Set<String>> = _activeTurns.asStateFlow()

    override fun onTurnStarted(brief: TurnBrief) = guard {
        _activeTurns.update { it + brief.turnId }
        _events.tryEmit(EngineEvent.TurnStarted(brief))
        hooks?.turnStarted(brief)
    }

    override fun onTurnFinished(turnId: String, outcome: TurnOutcome) = guard {
        _activeTurns.update { it - turnId }
        _events.tryEmit(EngineEvent.TurnFinished(turnId, outcome))
        hooks?.turnFinished(turnId, outcome)
    }

    override fun onDoctorReport(report: DoctorReport) = guard {
        _lastDoctor.value = report
        _events.tryEmit(EngineEvent.Doctor(report))
    }

    override fun onHeartbeat(outcome: HeartbeatOutcome) = guard { _events.tryEmit(EngineEvent.Heartbeat(outcome)) }

    override fun onInboxChanged(unread: UInt) = guard { _events.tryEmit(EngineEvent.InboxChanged(unread)) }

    override fun onReadOnly(state: ReadOnlyState?) = guard {
        _readOnly.value = state
        _events.tryEmit(EngineEvent.ReadOnly(state))
    }

    override fun onAttention(item: AttentionItem) = guard {
        _events.tryEmit(EngineEvent.Attention(item))
        hooks?.attention(item)
    }

    private inline fun guard(block: () -> Unit) {
        try {
            block()
        } catch (t: Throwable) {
            Log.w("AgentSoul", "EngineEvents 回调出错：${t.javaClass.simpleName}")
        }
    }
}
