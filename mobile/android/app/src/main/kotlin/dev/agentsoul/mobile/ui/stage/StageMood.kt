package dev.agentsoul.mobile.ui.stage

import dev.agentsoul.mobile.engine.TurnUiState
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow

/*
 * 灵境舞台的情绪契约（主会话定，2026-12-09，分支 feat/mobile-stage）。
 *
 * 三方共用：
 * - 情绪导演（D16）实现 [StageMood]，对应电脑端 `affective.rs` 的 AffectiveDirector；
 * - 舞台 / 点按 / 对话页伴随舞台（D08、D17）只读 [StageMood]；
 * - 鲸歌分层微动（D03）读 [AffectiveModulation] 决定笑眼、红晕、口型等贴片。
 *
 * 下面的公开类型、成员名和签名不要改；需要更多东西就加新成员。
 */

/** 立绘姿态 7 态（电脑端 `live2d.rs` 的 Live2DAction；文案照抄 label_zh）。 */
enum class StageAction(val labelZh: String) {
    Idle("待机"),
    Happy("开心"),
    Think("思考"),
    Focus("专注"),
    Butterfly("蝶讯"),
    Alert("警觉"),
    Sleepy("小憩"),
}

/** 情绪 6 态 + 待机（电脑端 AffectiveState；文案照抄 label_zh）。 */
enum class AffectiveState(val labelZh: String) {
    Idle("待机"),
    Reasoning("思索"),
    ToolWorking("专注"),
    Speaking("诉说"),
    Success("欣喜"),
    Affection("温情"),
    NeedsApproval("待拍板"),
}

/** 每帧叠加到立绘上的连续调制（电脑端 AffectiveModulation；静谧时全为 0）。 */
data class AffectiveModulation(
    /** 视线偏移：+x 向右，+y 向上，大致在 [-1, 1]。 */
    val gazeX: Float = 0f,
    val gazeY: Float = 0f,
    /** 诉说时的微点头幅度 [0, 1]。 */
    val nod: Float = 0f,
    /** 脸颊红晕 [0, 1]。 */
    val blush: Float = 0f,
    /** 笑眼 [0, 1]。 */
    val smile: Float = 0f,
) {
    companion object {
        val ZERO = AffectiveModulation()
    }
}

/**
 * 离散指令（电脑端 AffectiveDirective）：切态时下发一次。
 * - [motion] 动作 id 照电脑端：free_idle、think_chin、point_explain、wave_hello、happy_cheer、
 *   heart_hands、wink_playful、shy_fidget 等；舞台不认识的就只换姿态、不演动作。
 * - [whisper] 轻语气泡里的一句话，可以为空。
 * - [seq] 单调递增，用来区分两条一样的指令。
 */
data class StageCue(
    val seq: Long,
    val state: AffectiveState,
    val action: StageAction,
    val motion: String?,
    val whisper: String?,
)

/**
 * 进程内唯一的情绪导演入口。
 *
 * - 输入：
 *   - [feed]：对话页正在跟的回合状态，ChatViewModel 每次状态变化调一次；传 null 表示不再跟这个回合
 *     （换会话、页面销毁）。导演自己比较前后两次的差：新增的正文、思考、工具、待回答 / 待批准、结束结果；
 *   - [setTtsSpeaking]：本机朗读开始 / 结束；
 *   - [setZen]：静谧（动效档 Off 时为 true），静谧时不发动作、调制全为 0。
 * - 输出：
 *   - [state]：当前状态；
 *   - [cues]：离散指令；
 *   - [modulation]：当前连续调制，舞台每帧读一次。
 * - 时间：内部按单调时钟推进。舞台在画时每帧调 [tick]；没有舞台在画时，[feed] 会先推进到当前时刻。
 * - 线程：任何入口都可能在主线程或 IO 线程被调用，内部要加锁。
 */
object StageMood {
    private val _state = MutableStateFlow(AffectiveState.Idle)
    val state: StateFlow<AffectiveState> = _state.asStateFlow()

    private val _cues = MutableSharedFlow<StageCue>(extraBufferCapacity = 8, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    val cues: SharedFlow<StageCue> = _cues.asSharedFlow()

    /** 当前连续调制（舞台每帧读）。 */
    fun modulation(): AffectiveModulation = AffectiveModulation.ZERO

    /** 推进到当前时刻（舞台每帧调）。 */
    fun tick() {}

    /** 喂入对话页正在跟的回合状态；null 表示不再跟。 */
    fun feed(turn: TurnUiState?) {}

    fun setZen(zen: Boolean) {}

    fun setTtsSpeaking(active: Boolean) {}
}
