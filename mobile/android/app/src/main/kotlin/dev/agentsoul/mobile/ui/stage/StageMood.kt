package dev.agentsoul.mobile.ui.stage

import dev.agentsoul.mobile.core.ToolPhase
import dev.agentsoul.mobile.core.TurnOutcome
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
 *
 * 实现（D16）：
 * - 内部持有一个 [AffectiveDirector]（affective.rs 逐条移植），所有入口共用一把锁；每个入口先按单调时钟
 *   把导演推进到当前时刻（见 [catchUp]），再做本入口的事，最后把 [state] 同步成导演的当前状态。
 * - 导演每产生一条指令（每次调用导演后都 takeDirective 一次）就发一条 [StageCue]，seq 从 1 起单调递增。
 *   电脑端是每帧只取一次（main.rs:8213），同一帧里先后几条只剩最后一条；手机这边一次 [feed] 可能合并了好几件事，
 *   逐条发出去，舞台自己决定怎么演。
 * - [feed] 的翻译规则见 [applyView]：新回合 → on_turn_start，思考 / 正文变长 → 增量，新工具或转为运行中 → on_tool_working，
 *   待回答 / 待批准 出现 → on_needs_approval、消失 → on_approval_resolved，结束 → on_turn_success。
 * - 回合正常完成（不静谧）时，在收尾指令之后另发一条回复轻语（电脑端 sync_reply_emotion_and_whisper），形状和显示时长见
 *   [REPLY_WHISPER_MS]；朗读状态见 [ttsSpeaking]。
 */
object StageMood {
    private val _state = MutableStateFlow(AffectiveState.Idle)
    val state: StateFlow<AffectiveState> = _state.asStateFlow()

    private val _cues = MutableSharedFlow<StageCue>(extraBufferCapacity = 8, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    val cues: SharedFlow<StageCue> = _cues.asSharedFlow()

    private val _tts = MutableStateFlow(false)

    /**
     * 本机正在朗读（由 [setTtsSpeaking] 驱动，静谧时也照实反映）。
     * 电脑端朗读时不冒轻语气泡：导演轻语（main.rs:8218-8221）、回复轻语（main.rs:8251-8255）都只在 !voice_playing 时显示，
     * 朗读期间来的那句直接丢掉，不排队。
     */
    val ttsSpeaking: StateFlow<Boolean> = _tts.asStateFlow()

    /**
     * 回复轻语显示多久（毫秒）：电脑端 show_bubble_silent(whisper, 5.2)（main.rs:8251-8255）。
     *
     * 回复轻语是单独一条 [StageCue]：回合正常完成（不静谧）时，紧跟在这一轮的收尾指令后面发；
     * whisper 是清洗过的最新回复（最多 96 字，超出加 "..."），motion 为 null，state 是导演当前状态，
     * action 沿用上一条指令的姿态（不换姿态，不会是 Alert）。
     * 导演自己带 whisper 的指令只有待拍板一种（action = Alert），电脑端显示 4.4 秒（main.rs:8220）。
     */
    const val REPLY_WHISPER_MS = 5200L

    /**
     * 当前连续调制（舞台每帧读）。字段对应电脑端 current_modulation：gaze_bias[0] → gazeX、gaze_bias[1] → gazeY、
     * nod_intensity → nod、blush_boost → blush、smile_boost → smile。
     * 给的是目标值，切态时会跳变；电脑端在舞台端每帧平滑（soulrig_stage.rs:3647-3658），手机舞台可用 [approach] 做同样的平滑。
     */
    fun modulation(): AffectiveModulation = synchronized(lock) {
        catchUp()
        publishState()
        // 内核情绪当底色（FFI 21 §1.21 B）：静谧时不叠，和导演的静谧一致
        EmotionBase.apply(director.currentModulation(), if (zen) null else tint)
    }

    /** 当前的情绪底色（灵境页、回合结束时更新；null = 还没拿到）。 */
    val emotionTint: EmotionTint? get() = if (zen) null else tint

    /** 更新情绪底色：回合结束时 TurnSummary.emotion 带回来的，或者打开灵境页、回到前台时 emotionState() 拉的。 */
    fun setEmotion(t: EmotionTint?) {
        tint = t
    }

    /** 推进到当前时刻（舞台每帧调）。 */
    fun tick() {
        synchronized(lock) {
            catchUp()
            publishState()
        }
    }

    /** 喂入对话页正在跟的回合状态；null 表示不再跟。 */
    fun feed(turn: TurnUiState?) {
        feedView(turn?.let(::turnViewOf))
    }

    fun setZen(zen: Boolean) {
        synchronized(lock) {
            catchUp()
            this.zen = zen
            act { setZenMode(zen) }
            publishState()
        }
    }

    fun setTtsSpeaking(active: Boolean) {
        synchronized(lock) {
            catchUp()
            act { onTtsSpeaking(active) }
            _tts.value = active
            publishState()
        }
    }

    // ———————————————————————— 以下是实现 ————————————————————————

    private val lock = Any()

    /** 单调时钟（纳秒）。默认 System.nanoTime()；单元测试换成假时钟（见 [resetForTest]）。 */
    @Volatile
    internal var clock: () -> Long = { System.nanoTime() }

    private var director = AffectiveDirector()

    @Volatile
    private var tint: EmotionTint? = null

    @Volatile
    private var zen = false
    private var lastNanos = NO_TIME
    private var seq = 0L

    /** 上一条发出的指令的姿态：回复轻语沿用它，不换姿态。 */
    private var lastAction = StageAction.Idle

    /** 正在跟的回合；null 表示没在跟。 */
    private var track: Track? = null

    /** 最近一个已经演完结束的回合：它的状态再被喂进来（哪怕中间 feed(null) 过）也不重演。 */
    private var lastFinishedId: String? = null

    /** 跟着的回合里，已经交给导演的部分。 */
    private class Track(val turnId: String) {
        var reasoningLen = 0
        var textLen = 0
        /** callId → 上次看到时是否在运行（只增不删：重新挂 observer 后工具列表从空开始，旧的不算新的）。 */
        val tools = HashMap<String, Boolean>()
        var askId: String? = null
        var approvalId: String? = null
        var finished = false
        /**
         * 正文分段点：每出现一个新工具时的正文长度。电脑端每调一次工具就把助手消息切成新的一条
         * （workspace/mod.rs:2437 finish_streaming_assistant_if_nonempty），回复轻语取最后一条；手机的 text 是整轮连在一起的。
         */
        val segmentStarts = ArrayList<Int>()
    }

    /** [feed] 的本体：映射之后的一层（单元测试也可以直接喂这一层）。 */
    internal fun feedView(view: TurnView?) {
        synchronized(lock) {
            catchUp()
            applyView(view)
            publishState()
        }
    }

    /**
     * 把这次的回合状态和上次的比，差异翻译成导演调用。电脑端是事件流（workspace/mod.rs：Start 2348、Delta 2391 / 2404、
     * Tool 2461、Questions 1979、QuestionAnswered 1994、Aborted 2745、Error 2765、End 2789），手机这边是累加的状态快照，
     * 所以按「变长的部分 / 新出现的 id」还原事件；同一个状态重复喂进来没有差异，什么都不发。
     *
     * 一次里有好几处变化时（状态流合并了几次回调）按这个顺序：
     * 新回合 → 待拍板解除（回答在前、继续输出在后）→ 思考 → 正文 → 工具（一步里模型先吐字、再调工具）
     * → 待拍板出现（ask_user / 审批总在内容之后）→ 结束。
     */
    private fun applyView(v: TurnView?) {
        if (v == null) {
            detachQuietly()
            return
        }
        // TurnSession 刚建好、第一个回调（on_state(Queued)）还没到：没有 turnId，也没有内容。
        // 状态是累加的，等 turnId 到了，这段内容会一起出现在下一次的状态里，不会丢。
        val id = v.turnId ?: return
        if (id == lastFinishedId) return
        var t = track
        if (t == null || t.turnId != id) {
            // 新回合：turnId 变了，或者从没在跟变成在跟
            t = Track(id)
            track = t
            act { onTurnStart() }
        }
        if (t.finished) return

        // 1. 待回答 / 待批准 全部消失 → 解除警觉（电脑端 QuestionAnswered：open_questions 清空才解除，mod.rs:1993-1995）
        val hadPending = t.askId != null || t.approvalId != null
        if (hadPending && v.askId == null && v.approvalId == null) act { onApprovalResolved() }

        // 2. 思考变长 → 新增的部分（变短说明重新挂了 observer、从头累加，只记长度不补发）
        if (v.reasoning.length > t.reasoningLen) {
            val delta = v.reasoning.substring(t.reasoningLen)
            act { onReasoningDelta(delta) }
        }
        t.reasoningLen = v.reasoning.length

        // 3. 正文变长 → 新增的部分（导演自己只看最新 48 字的短句）
        if (v.text.length > t.textLen) {
            val delta = v.text.substring(t.textLen)
            act { onSpeakingDelta(delta) }
        } else if (v.text.length < t.textLen) {
            t.segmentStarts.clear() // 重新挂了 observer、正文从头累加：旧分段点作废
        }
        t.textLen = v.text.length

        // 4. 新工具，或某个工具变成运行中 → 专注（ask_user 由导演自己转成待拍板）；新工具同时记一个正文分段点
        for (tool in v.tools) {
            val before = t.tools.put(tool.callId, tool.running)
            if (before == null && t.segmentStarts.lastOrNull() != v.text.length) t.segmentStarts.add(v.text.length)
            if (before == null || (tool.running && !before)) act { onToolWorking(tool.name) }
        }

        // 5. 待回答 / 待批准 出现（换了一个新的也算）→ 待拍板，台词照电脑端
        val newAsk = v.askId != null && v.askId != t.askId
        val newApproval = v.approvalId != null && v.approvalId != t.approvalId
        t.askId = v.askId
        t.approvalId = v.approvalId
        if (newAsk) {
            // 电脑端收到新的待拍板问题时的原话（workspace/mod.rs:1979）
            act { onNeedsApproval(ASK_REASON) }
        } else if (newApproval) {
            // 电脑端没有工具审批这回事；传空串用导演自己的默认台词「有待拍板的事项，等待你的确认。」（affective.rs:487）
            act { onNeedsApproval("") }
        }

        // 6. 结束：只有 Completed 且没有错误才算成功，其余（取消、出错、中断、结果不明、步数上限、重复熔断）都算出错或中止
        if (v.finished) {
            t.finished = true
            lastFinishedId = id
            endTurn(v.failed)
            // 7. 回复轻语：电脑端 End / Aborted 收尾后 sync_reply_emotion_and_whisper（workspace/mod.rs:2746、2790），
            //    主循环里先处理导演指令、再显示回复轻语（main.rs:8213-8223 → 8251-8255）。手机只在正常完成、且不静谧时发（见 [emitReplyWhisper]）
            if (!v.failed && !director.isZenMode()) replyWhisperOf(v.text, t.segmentStarts)?.let { emitReplyWhisper(it) }
        }
    }

    /**
     * 回合收尾：on_turn_success，然后如果导演还停在待拍板就解除。
     * 电脑端结束时保留待拍板（affective.rs:442），因为它的待回答问题、待审阅产物可以比回合活得久，之后靠 QuestionAnswered /
     * 审阅提交来解除；手机上回合一结束，Rust 的 finish() 就把挂起的 ask / 审批作废了（soul-ffi turn.rs:326-328），
     * 不会再有「已解决」，所以这里一并解除（比如 ask_user 工具名触发了待拍板、却没走到弹窗就结束的回合）。有意和电脑端不同。
     */
    private fun endTurn(failed: Boolean) {
        act { onTurnSuccess(failed) }
        if (director.currentState() == AffectiveState.NeedsApproval) act { onApprovalResolved() }
    }

    /**
     * feed(null)：不再跟这个回合（换会话、页面销毁）。回合还在后台跑，只是不归这个舞台管了：
     * 按「中止」收尾——安静回到待机，绝不演成功动作；挂着的待拍板属于这个回合，以后收不到「已解决」，一并解除。
     * 回合已经结束过（成功动作已经在演）就什么都不做，不打断。
     */
    private fun detachQuietly() {
        val t = track ?: return
        track = null
        if (t.finished) return
        endTurn(failed = true)
    }

    /** 调导演的一个方法；它产生了指令就编号发出去。 */
    private inline fun act(call: AffectiveDirector.() -> Unit) {
        director.call()
        val d = director.takeDirective() ?: return
        seq += 1
        lastAction = d.action
        _cues.tryEmit(StageCue(seq, d.state, d.action, d.motionId, d.whisper))
    }

    /**
     * 回复轻语单独发一条 [StageCue]（形状见 [REPLY_WHISPER_MS]）。
     *
     * 和成功动作的取舍照电脑端：欣喜指令本身不带轻语（affective.rs:463-468），回复轻语紧跟在它后面另发；电脑端同一帧里
     * 先显示指令轻语、再显示回复轻语，后显示的盖掉前一句（main.rs:8218-8221 → 8251-8255，show_bubble_silent 直接替换），
     * 手机这边发的顺序一样，舞台按「后来的盖掉先来的」处理即可。导演没发收尾指令（比如温情还在演）也照发，同电脑端。
     *
     * 和电脑端有意不同：电脑端回合被中止（Aborted）、出错（Error 后跟 End）也会发，静谧时也照样冒气泡；
     * 手机按主会话的约定，只在正常完成（COMPLETED 且无错误）且不静谧时发。
     */
    private fun emitReplyWhisper(whisper: String) {
        seq += 1
        _cues.tryEmit(StageCue(seq, director.currentState(), lastAction, null, whisper))
    }

    private fun publishState() {
        _state.value = director.currentState()
    }

    /**
     * 按单调时钟把导演推进到当前时刻。
     *
     * 分段推进，不一次推进：电脑端 advance(dt) 把每次的 dt 夹到 0.25 秒（affective.rs:200），这是「单帧安全夹紧」——
     * 它由渲染主循环每帧调用（main.rs:8212），夹紧只为了不让卡住的那一帧把时钟猛推一大截；冷却（4.5 / 18 / 6 秒）和
     * 回落（1.4 / 4.2 / 4.5 秒）都按导演时钟算，本意是跟着真实时间走（电脑端测试 advance_secs 也是按 50ms 一帧连续推进，
     * affective.rs:593-599）。手机上没有舞台在画时，两次入口之间可能隔几十秒，这段是空闲而不是卡顿：要是一次 advance(大 dt)，
     * 只会前进 0.25 秒，18 秒的温情冷却得喂 72 次才过得去。所以按每段 ≤ 0.25 秒连续推进到当前时刻，
     * 等价于电脑端这段时间里一直在出帧（这段时间里没有别的事件，结果只取决于总时长）。
     * 间隔超过 30 秒按 30 秒算：导演里最长的时间门槛是 18 秒，再往前推结果都一样，只是白转循环。
     */
    private fun catchUp() {
        val now = clock()
        val last = lastNanos
        lastNanos = now
        if (last == NO_TIME || now <= last) return
        var left = minOf((now - last) / 1e9, MAX_CATCH_UP_SEC)
        while (left > 0.0) {
            val step = minOf(left, STEP_SEC)
            director.advance(step.toFloat())
            left -= step
        }
    }

    /** 单元测试用：换时钟、清空导演和回合跟踪（流本身不换，已有的订阅照样收得到）。 */
    internal fun resetForTest(clock: () -> Long = { System.nanoTime() }) {
        synchronized(lock) {
            this.clock = clock
            director = AffectiveDirector()
            lastNanos = NO_TIME
            seq = 0L
            lastAction = StageAction.Idle
            track = null
            lastFinishedId = null
            tint = null
            zen = false
            _state.value = AffectiveState.Idle
            _tts.value = false
        }
    }

    private const val NO_TIME = Long.MIN_VALUE
    private const val STEP_SEC = 0.25
    private const val MAX_CATCH_UP_SEC = 30.0
    private const val ASK_REASON = "收到待拍板的确认问题，请查看并决定"
}

/** [TurnUiState] 里导演关心的部分（纯 Kotlin，不碰绑定类型），由 [turnViewOf] 映射。 */
internal data class TurnView(
    val turnId: String?,
    val reasoning: String = "",
    val text: String = "",
    val tools: List<ToolView> = emptyList(),
    /** 待回答的 askId。 */
    val askId: String? = null,
    /** 待批准的 requestId。 */
    val approvalId: String? = null,
    val finished: Boolean = false,
    /** 结束了且不是正常完成（取消、出错、中断、结果不明、步数上限、重复熔断）。 */
    val failed: Boolean = false,
)

internal data class ToolView(val callId: String, val name: String, val running: Boolean)

/**
 * TurnUiState → [TurnView]，尽量薄。
 *
 * 结束判定和电脑端有意不同：电脑端 End 事件一律 on_turn_success(false)（workspace/mod.rs:2789），不看
 * max_steps_reached / aborted / loop_guard_triggered，出错时还是先 Error（true）再 End（false），会补演一次庆祝；
 * 手机这边按 [TurnOutcome] 判，只有 COMPLETED 且没有 error 才算成功，步数上限、重复熔断这类没做完的也不庆祝
 * （和 ChatViewModel 的排队规则一致：只有 COMPLETED 算正常结束）。
 */
internal fun turnViewOf(s: TurnUiState): TurnView {
    val fin = s.finished
    return TurnView(
        turnId = s.turnId,
        reasoning = s.reasoning,
        text = s.text,
        tools = s.tools.map { ToolView(it.callId, it.name, it.phase == ToolPhase.STARTED) },
        askId = s.pendingAsk?.askId,
        approvalId = s.pendingApproval?.requestId,
        finished = fin != null,
        failed = fin != null && (fin.outcome != TurnOutcome.COMPLETED || fin.error != null),
    )
}

/**
 * 回复轻语的正文：电脑端 latest_assistant_reply_text（workspace/mod.rs:1135-1147）+ sync_reply_emotion_and_whisper（2875-2882）。
 * 从最后一条助手消息往前找第一条「按 240 字清洗后不为空」的，再把它按 96 字清洗一遍作为轻语（两道清洗都照搬，
 * 第二道按第一道的结果判断要不要加 "..."）。
 *
 * 电脑端每次调工具都会把助手消息切成新的一条；手机的 TurnUiState.text 是整轮连在一起的，所以按 [segmentStarts]
 * （新工具出现时的正文长度）切段，等价于电脑端的一条条消息。整轮都没有正文就返回 null（电脑端会接着往前找到上一轮的回复，
 * 手机这边只看这一轮）。
 */
internal fun replyWhisperOf(text: String, segmentStarts: List<Int>): String? {
    var end = text.length
    for (k in segmentStarts.size downTo 0) {
        val start = (if (k == 0) 0 else segmentStarts[k - 1]).coerceIn(0, end)
        val latest = cleanReplyForSpeechOrWhisper(text.substring(start, end), 240)
        end = start
        if (latest.isNotEmpty()) return cleanReplyForSpeechOrWhisper(latest, 96).ifEmpty { null }
    }
    return null
}

/**
 * 电脑端 clean_reply_for_speech_or_whisper（workspace/mod.rs:225-252）逐字移植：
 * - 去掉 `` ` * # > [ ] `` 六个符号；
 * - 空白（Rust 的 Unicode 空白，含换行、全角空格）折成一个空格，开头的空白不留；
 * - 攒够 [maxChars] 个字（按码点，同 Rust chars）就停，两头去空格；
 * - 原文（含被去掉的符号和空白）超过 [maxChars] 个字就在末尾加 "..."。
 * 电脑端只做这些：代码块里的代码、链接地址、列表的「-」等都原样留着，这里也一样。
 */
internal fun cleanReplyForSpeechOrWhisper(raw: String, maxChars: Int): String {
    val out = StringBuilder()
    var count = 0
    var prevSpace = false
    var i = 0
    while (i < raw.length) {
        val cp = raw.codePointAt(i)
        i += Character.charCount(cp)
        if (cp == '`'.code || cp == '*'.code || cp == '#'.code || cp == '>'.code || cp == '['.code || cp == ']'.code) continue
        if (isRustWhitespace(cp)) {
            if (!prevSpace && count > 0) {
                out.append(' ')
                count++
            }
            prevSpace = true
        } else {
            out.appendCodePoint(cp)
            count++
            prevSpace = false
        }
        if (count >= maxChars) break
    }
    // 所有空白都已换成 ' '，Rust 的 trim() 在这里就等于只去两头的 ' '
    val trimmed = out.trim { it == ' ' }.toString()
    return if (raw.codePointCount(0, raw.length) > maxChars && trimmed.isNotEmpty()) "$trimmed..." else trimmed
}

/** Rust `char::is_whitespace`（Unicode White_Space）。和 Kotlin 的 isWhitespace 不同：含 U+0085，不含 U+001C–U+001F。 */
private fun isRustWhitespace(cp: Int): Boolean = when (cp) {
    0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x20, 0x85, 0xA0, 0x1680, 0x2028, 0x2029, 0x202F, 0x205F, 0x3000 -> true
    in 0x2000..0x200A -> true
    else -> false
}
