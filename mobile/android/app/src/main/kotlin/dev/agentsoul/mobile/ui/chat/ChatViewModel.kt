package dev.agentsoul.mobile.ui.chat

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.agentsoul.mobile.AgentSoulApp
import dev.agentsoul.mobile.core.ApprovalDecision
import dev.agentsoul.mobile.core.AskAnswer
import dev.agentsoul.mobile.core.DeleteConfirm
import dev.agentsoul.mobile.core.FrameImage
import dev.agentsoul.mobile.core.FrameView
import dev.agentsoul.mobile.core.ImageInput
import dev.agentsoul.mobile.core.InterruptAction
import dev.agentsoul.mobile.core.InterruptedTurn
import dev.agentsoul.mobile.core.LlmReadiness
import dev.agentsoul.mobile.core.SessionFilter
import dev.agentsoul.mobile.core.SessionSummary
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.core.TurnHandle
import dev.agentsoul.mobile.core.TurnOutcome
import dev.agentsoul.mobile.core.ContextVitals
import dev.agentsoul.mobile.core.EchoHit
import dev.agentsoul.mobile.core.ModelProfileView
import dev.agentsoul.mobile.core.ModelSelection
import dev.agentsoul.mobile.core.ProviderView
import dev.agentsoul.mobile.core.UsageView
import dev.agentsoul.mobile.core.UserInput
import dev.agentsoul.mobile.engine.TurnSession
import dev.agentsoul.mobile.engine.TurnUiState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.first

/** 一页帧数和最多保留的帧数（电脑端分页上限 300 → 2000）。 */
private const val PAGE = 100
private const val MAX_FRAMES = 2000
private const val MAX_IMAGE_BYTES = 4 * 1024 * 1024

/** 检索点进来、命中的那一帧不在已加载的页里时，最多往前翻几页（每页 [PAGE] 帧）。 */
private const val JUMP_PAGES = 5

/** 到顶续跑「继续执行（+80 步）」的步数（同电脑端，也是 continueTurn 不填时的默认）。 */
const val CONTINUE_STEPS: UInt = 80u

/** 本轮步数填 0 表示不封顶（同设置里 maxSteps = 0、电脑端「∞ 无限」），内核仍有 500 步的安全上限。 */
const val UNLIMITED_STEPS: UInt = 0u

/** 当前会话上一轮以「步数到顶」结束（A33）：对话末尾给「继续执行」横幅。 */
data class StepLimitHit(val sessionId: String, val steps: UInt)

/** 会话正文检索（F02）的一次结果：失败时 hits 为空、error 是给人看的一行说明。 */
data class BodySearch(val hits: List<EchoHit>, val error: String? = null)

/** 选好、还没发出去的一张图。 */
data class PendingImage(val mediaType: String, val bytes: ByteArray, val name: String)

/** 对话页的状态。 */
data class ChatUi(
    val sessions: List<SessionSummary> = emptyList(),
    val archived: List<SessionSummary> = emptyList(),
    val current: String? = null,
    val images: List<PendingImage> = emptyList(),
    val frames: List<FrameView> = emptyList(),
    val hasMore: Boolean = false,
    /** 当前会话待处理的「续跑 / 放弃」。 */
    val pending: InterruptedTurn? = null,
    val readiness: LlmReadiness? = null,
    val error: String? = null,
    /** 待发送队列：只在用户生成中明确点了「排队」才进来；只存在内存里，进程被杀就丢。 */
    val queue: List<Queued> = emptyList(),
    /** 上一轮没有正常结束时队列被扣住的原因；为 null 表示没扣住。 */
    val queueHeld: String? = null,
    /** 发送失败时要还给输入框的原文；界面取走后清空。 */
    val restoreInput: String? = null,
    /** 最近一轮结束时的用量（检查器「遥测」用）。 */
    val lastUsage: dev.agentsoul.mobile.core.UsageView? = null,
    /** 正在换气（compactSession 进行中）：这时对同一会话发消息会报 Busy，发送要置忙。 */
    val compacting: Boolean = false,
    /** 当前会话的上下文水位（肺活量微条，UI-CONTRACT §1.10）。 */
    val vitals: ContextVitals? = null,
    /** 当前选中模型的能力（视觉门禁用 supportsVision）。会话单独选了模型时按会话的算。 */
    val profile: ModelProfileView? = null,
    /** 这个会话单独用的模型（A31，FFI 17 sessionModel）；null = 跟随全局。 */
    val sessionModel: ModelSelection? = null,
    /** 上一轮步数到顶（A33）；发了新消息、换了会话、点了继续或「不用了」就清掉。 */
    val stepLimit: StepLimitHit? = null,
    /** 检索点进来要滚到的帧号（F02）；列表滚过去后清掉。 */
    val jumpTo: ULong? = null,
    /**
     * 主动想起的线索（FFI 17 onMemoryRecall），按会话 id 分开。线索不落帧，回合结束重读历史后引擎里就没有了，
     * 所以留在这里：回合结束、切会话再切回来都还在；只在内存里，App 重启就没了（电脑端也只在实时事件里有）。
     */
    val recalls: Map<String, List<RecallMark>> = emptyMap(),
    /** 账本的显示名：线索卡把 `墨:12` 说成「<账本名> 第 12 行」。 */
    val ledgerName: String = dev.agentsoul.mobile.ui.DEFAULT_LEDGER_NAME,
    /** 刚做完的一次回溯（U-24）：对话页底部给一条「撤销」；发了新消息、换了会话、撤销过就清掉。 */
    val rewound: RewindDone? = null,
)

/** 一次回溯的结果：回到了哪个检查点（标题），撤销要用的保护点。 */
data class RewindDone(val sessionId: String, val title: String, val safetyCheckpointId: String, val hiddenFrames: Long)

/** 排队的一条消息（只有文字；带图请等本轮结束后直接发）。 */
data class Queued(val sessionId: String, val text: String)

/** 结束状态的中文说法。 */
private fun outcomeLabel(o: TurnOutcome): String = when (o) {
    TurnOutcome.COMPLETED -> "正常结束"
    TurnOutcome.CANCELLED -> "你停下了"
    TurnOutcome.FAILED -> "出错了"
    TurnOutcome.INTERRUPTED -> "被中断"
    TurnOutcome.UNCONFIRMED -> "结果不明"
    TurnOutcome.STEP_LIMIT -> "步数到了上限"
    TurnOutcome.LOOP_FUSED -> "重复熔断"
}

/**
 * 对话页（DESIGN.md v0.2 §8 P3：流式输出、工具卡片、ask_user 和审批弹窗、「续跑 / 放弃」横幅）。
 * 引擎一律在 IO 线程上调用；回合事件由 [TurnSession] 归约，这里只转发它的状态。
 */
class ChatViewModel(app: Application) : AndroidViewModel(app) {

    private val holder = (app as AgentSoulApp).engineHolder

    /** 本机偏好：本轮步数上限（A32）从这里读。 */
    private val prefs = SessionPrefs.get(app)

    /** Only IDs, creation stamps and operator-chosen labels enter these local preferences. */
    private val localTopics = app.getSharedPreferences("onechat_v1", android.content.Context.MODE_PRIVATE)
    private val _topics = MutableStateFlow(readTopicLabels())
    internal val topics: StateFlow<Map<String, String>> = _topics.asStateFlow()
    private val _oneLease = MutableStateFlow<TopicLease?>(null)
    internal val oneLease: StateFlow<TopicLease?> = _oneLease.asStateFlow()
    private val _oneSending = MutableStateFlow(false)
    internal val oneSending: StateFlow<Boolean> = _oneSending.asStateFlow()
    private val _oneCoreState = MutableStateFlow(OneChatCoreSyncState.Unpaired)
    internal val oneCoreState: StateFlow<OneChatCoreSyncState> = _oneCoreState.asStateFlow()
    private val _oneCoreTopics = MutableStateFlow<List<OneChatCoreTopic>>(emptyList())
    internal val oneCoreTopics: StateFlow<List<OneChatCoreTopic>> = _oneCoreTopics.asStateFlow()
    private val _oneCoreError = MutableStateFlow<String?>(null)
    internal val oneCoreError: StateFlow<String?> = _oneCoreError.asStateFlow()
    private val oneCoreEpoch = java.util.concurrent.atomic.AtomicLong(0)
    private var oneCoreJob: Job? = null

    /**
     * Prefer paired Core `/api/onechat` snapshot over local-only topics when paired.
     * Falls back gracefully to read-only local mode when offline or unreachable.
     * Call with Keystore-backed deviceToken provider once Phase C FFI hook exposes token access.
     */
    internal fun refreshOneChatCore(coreBaseUrl: String?, deviceToken: String?) {
        val epoch = oneCoreEpoch.incrementAndGet()
        oneCoreJob?.cancel()
        val cleanUrl = coreBaseUrl?.trim().orEmpty()
        if (cleanUrl.isEmpty()) {
            _oneCoreState.value = OneChatCoreSyncState.Unpaired
            _oneCoreTopics.value = emptyList()
            _oneCoreError.value = null
            return
        }
        _oneCoreState.value = OneChatCoreSyncState.Syncing
        oneCoreJob = viewModelScope.launch {
            val res = OneChatRemoteClient.fetchSnapshot(cleanUrl, deviceToken)
            if (oneCoreEpoch.get() != epoch) return@launch
            _oneCoreState.value = res.state
            _oneCoreError.value = res.error
            if (res.state == OneChatCoreSyncState.Synced) {
                _oneCoreTopics.value = res.topics
            }
        }
    }
    private fun readTopicLabels() = localTopics.all.mapNotNull { (k, v) ->
        (v as? String)?.takeIf { it.isNotBlank() && it.length <= 48 }?.let { k to it }
    }.toMap()
    private val oneEpoch = java.util.concurrent.atomic.AtomicLong(0)
    internal fun disarm() { oneEpoch.incrementAndGet(); _oneLease.value = null }
    internal fun enroll(ref: TopicRef) {
        if (ref.label.isBlank() || ref.label.length > 48) return
        val current = _ui.value.sessions.firstOrNull { it.sessionId == ref.sid && !it.archived } ?: return
        if (current.topicRef(ref.label).key != ref.key) return
        localTopics.edit().putString(ref.key, ref.label).apply()
        _topics.value = readTopicLabels()
    }

    internal fun unlink(ref: TopicRef) {
        if (_oneLease.value?.key == ref.key) disarm()
        localTopics.edit().remove(ref.key).apply()
        _topics.value = readTopicLabels()
    }

    internal fun submitOne(ref: TopicRef?, newName: String, draft: String, persistent: Boolean, sent: (TopicRef) -> Unit) {
        if (draft.isBlank() || draft.length > 24000 || !_oneSending.compareAndSet(false,true)) return
        val epoch = oneEpoch.get()
        val startGeneration = holder.generation.value
        val startSid = _ui.value.current
        viewModelScope.launch {
            try {
                val result = kotlinx.coroutines.withContext(Dispatchers.IO) {
                    val engine = holder.engine()
                    check(oneEpoch.get()==epoch && holder.generation.value == startGeneration && _ui.value.current == startSid && !_ui.value.compacting)
                    check(following.get() == null && _ui.value.images.isEmpty() && _ui.value.queue.isEmpty())
                    val target = if (ref == null) {
                        require(newName.isNotBlank() && newName.length <= 48)
                        val created = engine.createSession(newName)
                        val topic = created.topicRef(newName)
                        localTopics.edit().putString(topic.key, topic.label).apply()
                        _topics.value = readTopicLabels()
                        topic
                    } else ref
                    check(isCurrentTopic(engine, target) && holder.generation.value == startGeneration)
                    val sid = target.sid
                    check(engine.activeTurns().none { it.sessionId == sid } &&
                        engine.pendingResolutions().none { it.sessionId == sid })
                    open(engine,sid)
                    check(_ui.value.current == sid && following.get() == null && holder.generation.value == startGeneration)
                    check(oneEpoch.get()==epoch)
                    start(engine,sid,draft.trim(),emptyList(),if (persistent) target.key else null,epoch)
                    target
                }
                sent(result)
            } catch (e: kotlinx.coroutines.CancellationException) {
                disarm()
                throw e
            } catch (e: Exception) {
                disarm()
                _ui.update { it.copy(error = if (e is SoulException) describe(e)
                    else "会话或执行状态已变化。已保留草稿，请先核对记录。") }
            } finally {
                _oneSending.value = false
            }
        }
    }

    private fun isCurrentTopic(engine: SoulEngine, target: TopicRef): Boolean =
        _topics.value[target.key] == target.label && engine.listSessions(SessionFilter(archived = false))
            .any { !it.archived && it.topicRef(target.label).key == target.key }

    /** Never recover a lost response by sending the previous user message again. */
    private fun continueOne(engine: SoulEngine, sid: String, last: TurnUiState): Boolean {
        val lease = _oneLease.value ?: return false
        val finished = last.finished ?: return false
        if (lease.turn != finished.turnId) return false
        val target = _ui.value.sessions.firstOrNull { it.sessionId == sid }?.topicRef("")
        val output = (last.text.trim().takeLast(256) + "|" + last.tools.takeLast(4).joinToString { it.name + it.phase }).trim()
        val managed = target?.takeIf { t -> _topics.value.containsKey(t.key) }
        val guarded = _ui.value.current != sid || _ui.value.compacting || _ui.value.queue.isNotEmpty() ||
            last.pendingApproval != null || last.pendingAsk != null || last.outOfOrder || last.callbacksAfterFinish != 0 ||
            last.tools.any { it.phase != dev.agentsoul.mobile.core.ToolPhase.SUCCEEDED } ||
            _ui.value.pending?.let { it.kind == dev.agentsoul.mobile.core.InterruptKind.UNCONFIRMED || it.turnId != finished.turnId } == true
        val next = lease.next(managed?.key, finished.turnId, android.os.SystemClock.elapsedRealtime(),
            finished.outcome == TurnOutcome.STEP_LIMIT, guarded, output)
        if (next == null || managed == null) {
            _oneLease.compareAndSet(lease,null)
            return false
        }
        val expect = managed.copy(label = _topics.value[managed.key].orEmpty())
        if (!isCurrentTopic(engine,expect) || engine.activeTurns().any { it.sessionId == sid } ||
            _ui.value.current != sid || !_oneLease.compareAndSet(lease,next)) {
            _oneLease.compareAndSet(lease,null)
            return false
        }
        try {
            val pending = engine.pendingResolutions().firstOrNull { it.sessionId == sid }
            if (pending != null && (pending.turnId != finished.turnId ||
                pending.kind == dev.agentsoul.mobile.core.InterruptKind.UNCONFIRMED)) {
                _oneLease.compareAndSet(next,null)
                return false
            }
            if (_oneLease.value != next) return false
            val h = engine.continueTurn(sid,24u)
            val resumed = next.copy(turn = h.turnId())
            if (_ui.value.current != sid || !_oneLease.compareAndSet(next,resumed)) {
                runCatching { h.cancel() }
                h.close()
                _oneLease.compareAndSet(next,null)
                return false
            }
            _ui.update { if (it.current == sid) it.copy(stepLimit = null, pending = null) else it }
            adopt(engine,sid,h)
            if (followFor(sid) == null) _oneLease.compareAndSet(resumed,null)
            return true
        } catch (e: Exception) {
            disarm()
            _ui.update { it.copy(error = "续跑未确认，已停止。请先检查本轮回执。") }
            return false
        }
    }

    private val _ui = MutableStateFlow(ChatUi())
    val ui: StateFlow<ChatUi> = _ui.asStateFlow()

    private val _turn = MutableStateFlow<TurnUiState?>(null)
    /** 正在跑（或刚跑完、还没刷新帧）的回合。 */
    val turn: StateFlow<TurnUiState?> = _turn.asStateFlow()

    /**
     * 正在跟的回合：属于哪个会话、回合 id、句柄、收集任务，放在一起原子地换。
     * 切到别的会话时整个换掉（旧句柄只 close、不取消回合）；发送、停止、回答、批准都先核对会话。
     */
    private class Follow(val sid: String, val turnId: String?, val handle: TurnHandle?, val job: Job)

    private val following = java.util.concurrent.atomic.AtomicReference<Follow?>(null)

    /** 第一次打开会话完成（init 里的 open）。在这之前点发送要等它，不然 current 还是 null，消息会被悄悄丢掉。 */
    private val opened = kotlinx.coroutines.CompletableDeferred<Unit>()

    /** 这个会话当前跟着的回合（没有或者是别的会话的就返回 null）。 */
    private fun followFor(sid: String): Follow? = following.get()?.takeIf { it.sid == sid }

    /** 放掉当前跟着的回合：取消收集、close 句柄，回合本身照常跑（ForegroundService 保活）。 */
    private fun detach() {
        disarm()
        following.getAndSet(null)?.let { old ->
            old.job.cancel()
            runCatching { old.handle?.close() }
        }
        _turn.value = null
        dev.agentsoul.mobile.ui.stage.StageMood.feed(null)
    }

    init {
        io {
            val engine = it
            val list = engine.listSessions(SessionFilter(archived = false))
            val sid = list.firstOrNull()?.sessionId ?: engine.createSession("第一个会话").sessionId
            open(engine, sid)
        }
        // 引擎重开（方舟导回之后 EngineHolder.restartEngine）：旧引擎上的句柄、正在跟的回合全部作废，整页重载。
        // 原来的会话在新数据根里还在就留在它上面，否则回到第一个会话。drop(1)：跳过订阅时的当前值。
        viewModelScope.launch {
            holder.generation.drop(1).collect {
                detach()
                // 主动想起的线索只在内存里，指向旧数据根的门牌换根后不一定还对得上：一起清掉
                _ui.update { it.copy(recalls = emptyMap()) }
                io { engine ->
                    val list = engine.listSessions(SessionFilter(archived = false))
                    val keep = _ui.value.current?.takeIf { cur -> list.any { s -> s.sessionId == cur } }
                    val sid = keep ?: list.firstOrNull()?.sessionId ?: engine.createSession("第一个会话").sessionId
                    open(engine, sid)
                }
            }
        }
    }

    private fun io(block: suspend (SoulEngine) -> Unit) {
        viewModelScope.launch(Dispatchers.IO) {
            try {
                block(holder.engine())
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: SoulException) {
                _ui.update { it.copy(error = describe(e)) }
            } catch (e: Exception) {
                // 引擎内部错误、用已 close 的句柄、读图失败之类：显示出来，不让 App 崩
                _ui.update { it.copy(error = "出错了：${e.message ?: e.javaClass.simpleName}") }
            }
        }
    }

    private fun describe(e: SoulException): String = when (e) {
        is SoulException.Invalid -> if (e.code == "MODEL_NO_VISION") "当前模型没开图片识别，图片没有发出去。到模型设置里打开「图片识别」，或者去掉图片再发。" else e.detail
        // 会话单独选的供应商后来没了 key（FFI 17）：给改回跟随全局的路
        is SoulException.NotConfigured -> if (e.code == "PROVIDER_UNCONFIGURED" && _ui.value.sessionModel != null) {
            "这个会话单独选的供应商现在没有可用的 key：${e.detail}。到供应商页填 key，或者点输入框下面的模型，改回「跟随全局」。"
        } else {
            "还没配好模型：${e.detail}（到「设置 → 供应商与密钥」填 Key，或选本机服务）"
        }
        // 收尾阶段插话被拒（UI-CONTRACT §1.5）：原文已经还回输入框
        is SoulException.Busy -> if (e.code == "TURN_FINISHING") "这一轮刚好在收尾，没插进去，原文还给你了" else "这个会话已经有一个回合在跑"
        is SoulException.ReadOnly -> "现在是只读状态：${e.detail}"
        else -> e.message ?: e.javaClass.simpleName
    }

    /** 切到某个会话：刷新帧、待处理项；它有回合在跑就挂上 observer（引擎会补发当前状态和挂起的弹窗）。 */
    private fun open(engine: SoulEngine, sid: String) {
        val sessions = engine.listSessions(SessionFilter(archived = false))
        _ui.update { it.copy(archived = engine.listSessions(SessionFilter(archived = true))) }
        // 同一个会话刷新时，保留已经往前翻过的历史（最多 2000 帧）；换会话从最近 100 帧开始
        val limit = if (_ui.value.current == sid) maxOf(PAGE, _ui.value.frames.size + 20).coerceAtMost(MAX_FRAMES) else PAGE
        val page = engine.frames(sid, null, limit.toUInt())
        val pending = engine.pendingResolutions().firstOrNull { it.sessionId == sid }
        val status = engine.status()
        _ui.update {
            it.copy(
                sessions = sessions,
                current = sid,
                frames = page.frames,
                hasMore = page.hasMore,
                pending = pending,
                readiness = status.llm,
                ledgerName = status.ledgerName,
                // 只在换会话时清错误：同一会话刷新（比如回合收尾）不能把刚写入的错误冲掉
                error = if (it.current == sid) it.error else null,
                // 到顶横幅、会话模型、检索跳转都是跟着会话走的：换了会话就清掉（会话模型随后由 refreshHarness 重读）
                stepLimit = if (it.current == sid) it.stepLimit else null,
                sessionModel = if (it.current == sid) it.sessionModel else null,
                jumpTo = if (it.current == sid) it.jumpTo else null,
                rewound = if (it.current == sid) it.rewound else null,
            )
        }
        // 换了会话：先放掉原来那个会话的回合（只 close 句柄，回合照常跑）
        following.get()?.let { if (it.sid != sid) detach() }
        refreshHarness(engine, sid)
        val active = engine.activeTurns().firstOrNull { it.sessionId == sid }
        // 主动想起的线索推来时没查到用户帧的（很少见）：回合已经结束了，就挂到这一页最后一条用户消息下面
        lastUserSeq(page.frames)?.let { last -> fillAnchors(sid) { m -> if (m.turnId != active?.turnId) last else null } }
        val cur = followFor(sid)
        if (active != null && cur?.turnId != active.turnId) {
            // 页面重建或切回来：拿回句柄，再挂 observer（引擎先补发当前状态和挂起的弹窗）
            val s = TurnSession()
            val h = engine.turnHandle(active.turnId)
            try {
                engine.attachObserver(active.turnId, s)
                follow(s, h, sid, active.turnId)
            } catch (e: SoulException.NotFound) {
                // 刚好跑完了：帧已经刷过
                runCatching { h?.close() }
            }
        } else if (active == null && cur == null) {
            _turn.value = null
        }
        opened.complete(Unit)
    }

    /**
     * 取一次水位和当前模型能力。时机按 UI-CONTRACT §1.10：切换会话、回合结束（都走 open()）、
     * 回合中 onUsage 时；不轮询。查不到（比如模型名为空）就当没有，不报错。
     */
    private fun refreshHarness(engine: SoulEngine, sid: String) {
        val r = engine.status().llm
        // 会话单独选了模型（A31，FFI 17）：这个会话的回合、窗口和看图门禁都按它算
        val sm = try { engine.sessionModel(sid) } catch (e: SoulException) { null }
        val vit = try { engine.contextVitals(sid) } catch (e: SoulException) { null }
        val prof = try { engine.modelProfile(sm?.provider ?: r.provider, sm?.model ?: r.model) } catch (e: SoulException) { null }
        _ui.update { if (it.current == sid) it.copy(vitals = vit, profile = prof, sessionModel = sm) else it }
    }

    /**
     * 跟一个回合。收集到回合结束就自己停（不在收集里取消自己）；只有它还是「当前跟着的回合」时才更新界面。
     * 换下来的旧句柄在这里 close。回合中用量（onUsage）变了就取一次水位。
     */
    private fun follow(s: TurnSession, h: TurnHandle?, sid: String, turnId: String?) {
        var meRef: Follow? = null
        val job = viewModelScope.launch(start = kotlinx.coroutines.CoroutineStart.LAZY) {
            val me = meRef
            var lastUsage: UsageView? = null
            var recallsSeen = 0
            val last = s.ui.first { st ->
                // 主动想起（FFI 17）：线索不落帧，按会话记下来，回合结束重读历史后还挂在这一轮下面
                if (st.recalls.size > recallsSeen) {
                    noteRecalls(sid, turnId ?: st.turnId, st.recalls.drop(recallsSeen))
                    recallsSeen = st.recalls.size
                }
                if (following.get() === me) {
                    if (st.pendingApproval != null || st.pendingAsk != null) disarm()
                    _turn.value = st
                    dev.agentsoul.mobile.ui.stage.StageMood.feed(st)
                    val u = st.usage
                    if (u != null && u != lastUsage && st.finished == null) {
                        lastUsage = u
                        io { engine -> refreshHarness(engine, sid) }
                    }
                }
                st.finished != null
            }
            val fin = last.finished ?: return@launch
            // 还是当前跟着的回合才收尾；已经被换掉的（切了会话）什么都不做
            if (following.compareAndSet(me, null)) {
                runCatching { h?.close() }
                // 步数到顶（A33）：对话末尾给「继续执行」横幅；别的结束状态把旧横幅清掉
                _ui.update { it.copy(lastUsage = fin.usage, stepLimit = if (fin.outcome == TurnOutcome.STEP_LIMIT) StepLimitHit(sid, fin.steps) else null) }
                // 用户回合结束时内核附上演化后的情绪（FFI 21 §1.21 B）：给灵境当底色
                fin.emotion?.let { e -> dev.agentsoul.mobile.ui.stage.StageMood.setEmotion(dev.agentsoul.mobile.ui.stage.EmotionTint(e.valence.toFloat(), e.arousal.toFloat(), e.dominant)) }
                io { engine ->
                    open(engine, _ui.value.current ?: return@io)
                    if (!continueOne(engine, sid, last)) drainQueue(engine, sid, fin.outcome)
                }
            }
        }
        val mine = Follow(sid, turnId, h, job)
        meRef = mine
        val old = following.getAndSet(mine)
        if (old != null) {
            old.job.cancel()
            if (old.handle !== h) runCatching { old.handle?.close() }
        }
        job.start()
    }

    /**
     * 记下回合推来的主动想起线索（FFI 17），再去引擎里查这一轮的用户消息是哪一帧，把线索挂上去。
     * 想起只在用户回合第 1 步推，这时这一轮的用户消息已经落盘，而且是会话里最后一条用户发的消息（插话有标记，不算）。
     * 开回合时不能先算：用户帧是回合任务里写的，startTurn 返回时可能还没落盘。
     * 同一回合重新挂 observer 时引擎可能补发，按回合 + 内容去重。
     */
    private fun noteRecalls(sid: String, turnId: String?, list: List<dev.agentsoul.mobile.core.MemoryRecall>) {
        if (list.isEmpty()) return
        var added = false
        _ui.update { u ->
            val old = u.recalls[sid].orEmpty()
            val fresh = list.filter { r -> old.none { it.turnId == turnId && it.recall == r } }
            added = fresh.isNotEmpty()
            if (fresh.isEmpty()) u else u.copy(recalls = u.recalls + (sid to old + fresh.map { RecallMark(turnId, null, it) }))
        }
        if (!added) return
        viewModelScope.launch(Dispatchers.IO) {
            try {
                val seq = lastUserSeq(holder.engine().frames(sid, null, 50u).frames) ?: return@launch
                fillAnchors(sid) { m -> if (m.turnId == turnId) seq else null }
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                // 查不到也不报错：先显示在进行中的回合里，回合结束重读历史时（open）再挂到最后一条用户消息下面
            }
        }
    }

    /** 给这个会话里还没对上号的线索定下挂在哪条用户消息下面；[pick] 返回 null 表示这条先不动。 */
    private fun fillAnchors(sid: String, pick: (RecallMark) -> ULong?) {
        _ui.update { u ->
            val list = u.recalls[sid] ?: return@update u
            if (list.none { it.anchor == null }) return@update u
            var changed = false
            val next = list.map { m ->
                if (m.anchor != null) m else pick(m)?.let { changed = true; m.copy(anchor = it) } ?: m
            }
            if (changed) u.copy(recalls = u.recalls + (sid to next)) else u
        }
    }

    /**
     * 用这个会话当前回合的句柄做一件事。句柄可能刚被回合结束时 close 掉（另一个线程），
     * 这时当作「回合已经结束」，返回 false，不抛。
     */
    private fun withHandle(sid: String, block: (TurnHandle) -> Unit): Boolean {
        val h = followFor(sid)?.handle ?: return false
        return try {
            block(h)
            true
        } catch (e: IllegalStateException) {
            false
        }
    }

    /**
     * 回合结束后处理队列（PARITY-PLAN 拍板 2）：只有上一轮 `Completed` 才自动发队首；
     * 其他结束状态（含用户自己停的 `Cancelled`）都不自动发，保留队列并提示「点发送继续」。
     */
    private fun drainQueue(engine: SoulEngine, sid: String, outcome: TurnOutcome) {
        val mine = _ui.value.queue.filter { it.sessionId == sid }
        if (mine.isEmpty()) return
        if (outcome != TurnOutcome.COMPLETED || _ui.value.current != sid) {
            _ui.update { it.copy(queueHeld = "上一轮没有正常结束（${outcomeLabel(outcome)}），队列先不发。点「发送队首」继续，或者清空。") }
            return
        }
        sendHead(engine, sid, mine.first())
    }

    /** 发队首：回合真的开起来了才从队列里拿掉；开不起来（比如 Busy）就留在队列里并扣住，不丢消息。 */
    private fun sendHead(engine: SoulEngine, sid: String, head: Queued) {
        try {
            start(engine, sid, head.text, emptyList())
        } catch (e: SoulException) {
            _ui.update { it.copy(queueHeld = "队首没发出去（${describe(e)}），还在队列里。点「发送队首」重试，或者清空。") }
            return
        }
        _ui.update { u -> u.copy(queue = u.queue - head, queueHeld = null) }
    }

    /** 生成中点「排队」：进队列，本轮正常结束后自动发。 */
    fun enqueue(text: String) {
        val t = text.trim()
        val sid = _ui.value.current ?: return
        if (t.isEmpty()) return
        _ui.update { it.copy(queue = it.queue + Queued(sid, t)) }
        dev.agentsoul.mobile.ui.components.Toasts.show("已加入待发队列，本轮正常结束后自动发送")
    }

    fun removeQueued(item: Queued) = _ui.update { u -> u.copy(queue = u.queue - item, queueHeld = if (u.queue.size <= 1) null else u.queueHeld) }

    fun clearQueue() = _ui.update { u -> u.copy(queue = u.queue.filter { it.sessionId != u.current }, queueHeld = null) }

    /** 队列被扣住时，用户点「发送队首」。 */
    fun sendQueuedHead() {
        io { engine ->
            val sid = _ui.value.current ?: return@io
            if (followFor(sid) != null) return@io
            val head = _ui.value.queue.firstOrNull { it.sessionId == sid } ?: return@io
            sendHead(engine, sid, head)
        }
    }

    /** 开一个新回合，并把刚落盘的用户消息刷出来。 */
    private fun start(engine: SoulEngine, sid: String, text: String, imgs: List<ImageInput>, armedTopic: String? = null, epoch: Long? = null) {
        val s = TurnSession()
        // 本轮步数上限（A32）：输入区选的；「跟随设置」不填，用设置里的 maxSteps
        if (epoch == null) disarm() else check(oneEpoch.get()==epoch)
        val h = engine.startTurn(sid, UserInput(text = text, images = imgs, maxSteps = if (armedTopic == null) prefs.stepCap.value.steps else 24u), s)
        if (armedTopic != null) {
            runCatching { h.turnId() }.getOrNull()?.let { id ->
                val ticket = TopicLease(armedTopic, id, 1, android.os.SystemClock.elapsedRealtime() + 30 * 60 * 1000L)
                _oneLease.value = ticket
                if (epoch != oneEpoch.get()) _oneLease.compareAndSet(ticket,null)
            }
        }
        // 发了新消息：到顶横幅、回溯的「撤销」条不再显示（撤销仍可以在时间轴里对保护点再回溯）
        _ui.update { it.copy(pending = null, error = null, stepLimit = null, rewound = null, images = if (imgs.isEmpty()) it.images else emptyList()) }
        // 记下回合 id：随后的 refresh/open 看到同一个回合就不会再挂一次 observer
        follow(s, h, sid, runCatching { h.turnId() }.getOrNull())
        // 回合已经开起来了：后面刷新失败也不能往外抛（否则调用方会以为没发出去而重发）
        try {
            // 保留往前翻过的历史
            val limit = maxOf(PAGE, _ui.value.frames.size + 20).coerceAtMost(MAX_FRAMES)
            val page = engine.frames(sid, null, limit.toUInt())
            _ui.update { it.copy(frames = page.frames, hasMore = page.hasMore) }
        } catch (e: SoulException) {
            // 回合结束时 open() 会再刷一次
        }
    }

    fun refresh() = io { engine -> _ui.value.current?.let { open(engine, it) } }

    /** 往前翻一页（电脑端「加载更早历史」，workspace/mod.rs:3845-3880）。 */
    fun loadEarlier() = io { engine ->
        val u = _ui.value
        val sid = u.current ?: return@io
        val first = u.frames.firstOrNull()?.seq ?: return@io
        if (!u.hasMore || u.frames.size >= MAX_FRAMES) return@io
        val page = engine.frames(sid, first, PAGE.toUInt())
        _ui.update { cur ->
            if (cur.current != sid) cur else cur.copy(frames = page.frames + cur.frames.filter { f -> page.frames.none { it.seq == f.seq } }, hasMore = page.hasMore)
        }
    }

    fun select(sid: String) {
        if (_ui.value.current != sid) disarm()
        io { engine -> open(engine, sid) }
    }

    fun newSession() = io { engine -> open(engine, engine.createSession(null).sessionId) }

    /** 发消息；回合进行中再发就是插话纠偏。 */
    fun send(text: String) {
        val t = text.trim()
        if (t.isEmpty() && _ui.value.images.isEmpty()) return
        io { engine ->
            // 页面刚打开时第一个会话可能还没开好：等一下（最多 10 秒），还是没有就把原文还回输入框
            if (kotlinx.coroutines.withTimeoutOrNull(10_000) { opened.await() } == null || _ui.value.current == null) {
                _ui.update { it.copy(error = "会话还没打开好，这句没发出去，已放回输入框", restoreInput = t) }
                return@io
            }
            val sid = _ui.value.current ?: return@io
            // 只有「这个会话」有回合在跟着、而且还没结束才算插话（别的会话的回合不算，切会话后不能插进原来那个会话）。回合的 finished 到了、但 following 还没来得及清掉的那一小段
            // （收尾的 compareAndSet 在 first{} 返回之后才做），按「没有回合在跑」处理，直接开新回合。
            val live = followFor(sid) != null && _turn.value?.finished == null
            if (live) {
                // 收尾阶段（Finishing）引擎已经排空过插话，再插会被拒：当作「排队」，沿用队列语义
                // （本轮 Completed 自动发；其他结束状态扣住并提示「上一轮没有正常结束」）
                if (_turn.value?.state == dev.agentsoul.mobile.core.TurnState.Finishing) {
                    enqueue(t)
                    return@io
                }
                val steered = try {
                    withHandle(sid) { it.steer(t) }
                } catch (e: SoulException.NotFound) {
                    // 回合刚好结束：这是用户主动发的新消息，下面直接开新回合（不是「结果不明自动重发」）
                    false
                } catch (e: SoulException) {
                    if (e is SoulException.Busy && e.code == "TURN_FINISHING") {
                        // 收尾时插话被拒：当作排队，本轮 Completed 后自动发
                        enqueue(t)
                    } else {
                        _ui.update { it.copy(error = describe(e), restoreInput = t) }
                    }
                    return@io
                }
                if (steered) return@io
                // 没插进去（回合刚结束、句柄已经放掉）：往下走，开新回合
            }
            // 上一轮已经结束但收尾（刷新帧、处理队列）还没跑完：等它跑完再开新回合，最多 2 秒，免得把收尾挤掉
            kotlinx.coroutines.withTimeoutOrNull(2_000) {
                while (followFor(sid)?.let { _turn.value?.finished != null } == true) kotlinx.coroutines.delay(20)
            }
            val imgs = _ui.value.images.map { ImageInput(it.mediaType, it.bytes) }
            // 用户自己发了新消息：扣住的队列提示就不再显示（队列本身保留，由用户决定）
            _ui.update { it.copy(queueHeld = null) }
            try {
                start(engine, sid, t, imgs)
            } catch (e: SoulException) {
                // 没发出去：把原文还给输入框（界面已经清空了），错误照常显示
                _ui.update { it.copy(error = describe(e), restoreInput = t) }
            }
        }
    }

    /** 停止：只停当前会话的回合。 */
    fun stop() {
        val sid = _ui.value.current ?: return
        val turnId = followFor(sid)?.turnId ?: _turn.value?.turnId
        disarm()
        io { engine ->
            if (turnId == null || _ui.value.current != sid) return@io
            val observed = followFor(sid)
            val activeHandle = observed?.takeIf { it.turnId == turnId }?.handle
            if (activeHandle != null && runCatching { activeHandle.cancel() }.isSuccess) return@io
            engine.activeTurns().filter { it.sessionId == sid && it.turnId == turnId }.forEach { engine.cancelTurn(it.turnId) }
        }
    }

    /** 回答 ask_user：只发给当前会话的回合。 */
    fun answer(askId: String, answer: AskAnswer) = io { _ ->
        val sid = _ui.value.current ?: return@io
        withHandle(sid) { it.answer(askId, answer) }
    }

    /** 批准 / 拒绝：只发给当前会话的回合。 */
    fun approve(requestId: String, approve: Boolean) = io { _ ->
        val sid = _ui.value.current ?: return@io
        withHandle(sid) { it.approve(requestId, if (approve) ApprovalDecision.APPROVE else ApprovalDecision.DENY) }
    }

    fun resolve(action: InterruptAction) = io { engine ->
        val sid = _ui.value.current ?: return@io
        val h = engine.resolveInterrupted(sid, action)
        _ui.update { it.copy(pending = null) }
        if (h != null) adopt(engine, sid, h)
        open(engine, sid)
    }

    /**
     * 接管一个引擎已经开起来的回合（中断续跑、到顶续跑共用）：挂 observer 再跟，和开新回合走同一个 [follow]。
     * 刚好已经跑完（NotFound）就不跟了，调用方随后的 open() 会刷出结果。
     */
    private fun adopt(engine: SoulEngine, sid: String, h: TurnHandle) {
        val s = TurnSession()
        val tid = h.turnId()
        try {
            engine.attachObserver(tid, s)
            follow(s, h, sid, tid)
        } catch (e: SoulException.NotFound) {
            runCatching { h.close() }
        }
    }

    /**
     * 步数到顶后「继续执行」（A33，FFI 17 continueTurn）。内核自己在会话末尾落一条用户帧
     * 「请继续完成上一轮没做完的工作。」再开回合，这里不另加；开起来后和别的回合一样跟。
     * [maxSteps] 是 [CONTINUE_STEPS] 或 [UNLIMITED_STEPS]。
     */
    fun continueAfterLimit(maxSteps: UInt) {
        // 先收起横幅再续跑：连点两下时只有第一下能把横幅从「有」换成「没有」，也就只续跑一次
        while (true) {
            val cur = _ui.value
            val sid = cur.current ?: return
            val hit = cur.stepLimit?.takeIf { it.sessionId == sid } ?: return
            if (_ui.compareAndSet(cur, cur.copy(stepLimit = null, error = null))) {
                io { engine -> continueNow(engine, sid, hit, maxSteps) }
                return
            }
        }
    }

    private fun continueNow(engine: SoulEngine, sid: String, hit: StepLimitHit, maxSteps: UInt) {
        val h = try {
            engine.continueTurn(sid, maxSteps)
        } catch (e: SoulException) {
            // 已经有回合在跑（Busy TURN_ACTIVE）就不用再给横幅了；别的错误把横幅留着，好再点一次
            _ui.update { it.copy(error = describe(e), stepLimit = if (e is SoulException.Busy || it.current != sid) null else hit) }
            return
        }
        // 这一会儿用户已经换了会话：回合照常跑（切回来时 open() 会接上），这里只放掉句柄
        if (_ui.value.current != sid) {
            runCatching { h.close() }
            return
        }
        adopt(engine, sid, h)
        open(engine, sid)
    }

    /** 到顶横幅点「不用了」。 */
    fun dismissStepLimit() = _ui.update { it.copy(stepLimit = null) }

    // —— 会话级模型（A31，FFI 17）——

    /** 弹层要列的供应商（全部，弹层里再只挑配好 key 或免 key 的）。读不到给空列表。 */
    suspend fun modelChoices(): List<ProviderView> = kotlinx.coroutines.withContext(Dispatchers.IO) {
        try {
            holder.engine().providers()
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            emptyList()
        }
    }

    /** 一个模型的能力（思考挡位、看图）；查不到返回 null，不报错。 */
    suspend fun profileOf(provider: String, model: String): ModelProfileView? = kotlinx.coroutines.withContext(Dispatchers.IO) {
        try {
            holder.engine().modelProfile(provider, model)
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            null
        }
    }

    /**
     * 设这个会话单独用的模型；[selection] 为 null 表示恢复跟随全局。
     * 成功返回 null 并刷新水位和能力；失败返回给人看的一句话（弹层里显示，不弹窗）。
     */
    suspend fun setSessionModel(sid: String, selection: ModelSelection?, providerName: String? = null): String? =
        kotlinx.coroutines.withContext(Dispatchers.IO) {
            try {
                val engine = holder.engine()
                engine.setSessionModel(sid, selection)
                // 抽屉里的小字（SessionSummary.model）和顶栏 chip 都要跟上
                val sessions = engine.listSessions(SessionFilter(archived = false))
                _ui.update { if (it.current == sid) it.copy(sessions = sessions, sessionModel = selection) else it.copy(sessions = sessions) }
                refreshHarness(engine, sid)
                null
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: SoulException.NotConfigured) {
                if (e.code == "PROVIDER_UNCONFIGURED") {
                    "「${providerName ?: selection?.provider ?: "这个供应商"}」还没有可用的 API Key，也不是免 key 的本机服务，这个会话用不了它。先到供应商页填 key，再回来选。"
                } else {
                    describe(e)
                }
            } catch (e: SoulException.Busy) {
                "这个会话有回合在跑，等这一轮结束再换模型。"
            } catch (e: SoulException) {
                describe(e)
            } catch (e: Exception) {
                "出错了：${e.message ?: e.javaClass.simpleName}"
            }
        }

    // —— 会话正文检索（F02，FFI 17 searchSessions）——

    /** 全文检索会话正文，最多 30 条。删掉的会话内核本来就搜不到。失败给一行说明。 */
    suspend fun searchBody(query: String): BodySearch = kotlinx.coroutines.withContext(Dispatchers.IO) {
        try {
            BodySearch(holder.engine().searchSessions(query, 30u).hits.filter { it.sessionId != null })
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: SoulException) {
            BodySearch(emptyList(), "正文检索没成功：${describe(e)}")
        } catch (e: Exception) {
            BodySearch(emptyList(), "正文检索没成功：${e.message ?: e.javaClass.simpleName}")
        }
    }

    /**
     * 检索结果点进来：打开那个会话，命中的帧不在已加载的页里就按「加载更早」往前翻，最多 [JUMP_PAGES] 页。
     * 翻到了让列表滚过去（[ChatUi.jumpTo]）；翻不到就提示在更早的地方，列表滚到最上面「加载更早的历史」那里。
     */
    fun openAt(sid: String, seq: ULong?) = io { engine ->
        open(engine, sid)
        if (seq == null) return@io
        var pages = 0
        while (pages < JUMP_PAGES) {
            val u = _ui.value
            if (u.current != sid) return@io
            val first = u.frames.firstOrNull()?.seq ?: break
            if (first <= seq || !u.hasMore || u.frames.size >= MAX_FRAMES) break
            val page = engine.frames(sid, first, PAGE.toUInt())
            _ui.update { cur ->
                if (cur.current != sid) cur else cur.copy(frames = page.frames + cur.frames.filter { f -> page.frames.none { it.seq == f.seq } }, hasMore = page.hasMore)
            }
            pages++
        }
        val u = _ui.value
        if (u.current != sid) return@io
        val first = u.frames.firstOrNull()?.seq
        if (first != null && first > seq && u.hasMore) {
            dev.agentsoul.mobile.ui.components.Toasts.show("第 $seq 帧在更早的位置，往上点「加载更早的历史」能翻到", ok = false)
        }
        _ui.update { if (it.current == sid) it.copy(jumpTo = seq) else it }
    }

    /** 列表已经滚到检索命中的那一帧。 */
    fun consumeJump() = _ui.update { it.copy(jumpTo = null) }

    fun dismissError() = _ui.update { it.copy(error = null) }

    /**
     * 换气（UI-CONTRACT §1.11）。useModel = false 是纯规则版（默认，点按钮）；true 是用模型提炼检查点（长按，最长约 25 秒）。
     * 结束后刷新帧和水位；结果用短提示说明。
     */
    fun compact(useModel: Boolean) {
        val sid = _ui.value.current ?: return
        if (_ui.value.compacting) return
        _ui.update { it.copy(compacting = true) }
        viewModelScope.launch(Dispatchers.IO) {
            try {
                val engine = holder.engine()
                val r = engine.compactSession(sid, useModel)
                val msg = when {
                    !r.compacted && r.reason == "below-min-frames" -> "内容还少，不用换气"
                    !r.compacted && r.reason == "no-safe-cut-point" -> "现在找不到安全的切分点，稍后再试"
                    !r.compacted -> "没有换气：${r.reason}"
                    else -> "换气完成：整理了 ${r.compactedFrames} 帧，省下约 ${r.savedTokens} token" +
                        (if (useModel && !r.usedModel) "（模型提炼没成功：${r.degradeReason ?: "原因不明"}，用了规则版）" else "")
                }
                dev.agentsoul.mobile.ui.components.Toasts.show(msg, ok = r.compacted || r.reason == "below-min-frames")
                open(engine, sid)
            } catch (e: SoulException) {
                _ui.update { it.copy(error = describe(e)) }
            } finally {
                _ui.update { it.copy(compacting = false) }
            }
        }
    }

    fun consumeRestoreInput() = _ui.update { it.copy(restoreInput = null) }

    /** PickVisualMedia 选回来的图：读出字节交给 Rust 校验（最多 6 张、单张 4MB、合计 12MB、看文件头）。 */
    fun attach(uris: List<android.net.Uri>) = io { _ ->
        val cr = getApplication<android.app.Application>().contentResolver
        var tooBig = 0
        val picked = uris.take(6).mapNotNull { uri ->
            val type = cr.getType(uri) ?: "image/jpeg"
            // 单张最多 4MB（UI-CONTRACT §1.5）：最多读 4MB + 1 字节，超了就不要，不把大文件整个读进内存
            val bytes = cr.openInputStream(uri)?.use { input ->
                val buf = java.io.ByteArrayOutputStream()
                val chunk = ByteArray(64 * 1024)
                var total = 0
                while (true) {
                    val n = input.read(chunk)
                    if (n < 0) break
                    total += n
                    if (total > MAX_IMAGE_BYTES) return@use null
                    buf.write(chunk, 0, n)
                }
                buf.toByteArray()
            } ?: run {
                tooBig++
                return@mapNotNull null
            }
            PendingImage(type, bytes, uri.lastPathSegment ?: "图片")
        }
        _ui.update { it.copy(images = (it.images + picked).take(6), error = if (tooBig > 0) "有 $tooBig 张图超过 4MB 或读不出来，没有加上" else it.error) }
    }

    fun clearImages() = _ui.update { it.copy(images = emptyList()) }

    fun removeImage(index: Int) = _ui.update { u -> u.copy(images = u.images.filterIndexed { i, _ -> i != index }) }

    fun archive(sid: String) = io { engine ->
        engine.archiveSession(sid)
        val next = engine.listSessions(SessionFilter(archived = false)).firstOrNull()?.sessionId ?: engine.createSession(null).sessionId
        open(engine, next)
    }

    fun restore(sid: String) = io { engine ->
        engine.restoreSession(sid)
        open(engine, sid)
    }

    /** 删除：界面上已经确认过（输入了会话名），这里把会话 id 原样再给一遍。 */
    fun delete(sid: String) = io { engine ->
        engine.deleteSession(sid, DeleteConfirm(sid))
        // 会话删了，它的线索也不留（门牌已经打不开了）
        _ui.update { it.copy(recalls = it.recalls - sid) }
        val next = engine.listSessions(SessionFilter(archived = false)).firstOrNull()?.sessionId ?: engine.createSession(null).sessionId
        open(engine, next)
    }

    /**
     * 工具原文分页回读（UI-CONTRACT §1.12）：一次最多 16000 字，按字符计。
     * 读不到时原因放在结果里由弹层自己显示（不写进对话页的 error：回合收尾会把它清掉，弹层就看不到了）。
     */
    suspend fun toolLog(sid: String, seq: ULong, offset: ULong): TtResult<dev.agentsoul.mobile.core.ToolLogSlice> =
        kotlinx.coroutines.withContext(Dispatchers.IO) {
            try {
                TtResult(holder.engine().toolLogSlice(sid, seq, offset, 16_000u), null, stale = false)
            } catch (e: SoulException) {
                TtResult(null, describe(e), stale = false)
            }
        }

    // —— 聚焦态置顶（K-04，FFI 20 §1.20 A）：弹层自己拿结果画，错误用 focusError 说人话 ——

    suspend fun focusState(sid: String): TtResult<dev.agentsoul.mobile.core.FocusStateView> = focusCall { it.focusState(sid) }

    suspend fun focusPin(sid: String, input: dev.agentsoul.mobile.core.FocusPinInput): TtResult<dev.agentsoul.mobile.core.FocusStateView> =
        focusCall { it.focusPin(sid, input) }

    suspend fun focusUnpin(sid: String, pinId: String): TtResult<dev.agentsoul.mobile.core.FocusStateView> = focusCall { it.focusUnpin(sid, pinId) }

    private suspend fun <T> focusCall(block: (SoulEngine) -> T): TtResult<T> = kotlinx.coroutines.withContext(Dispatchers.IO) {
        try {
            TtResult(block(holder.engine()), null, stale = false)
        } catch (e: SoulException) {
            TtResult(null, focusError(e), stale = false)
        }
    }

    // —— 检查点时间旅行（U-24，UI-CONTRACT §1.19 A）——
    // 时间轴弹层自己拿结果画；出错时返回 TtResult.error（中文），不写进 ui.error，免得和对话页的错误条混在一起。

    /** 时间轴：按时间升序。 */
    suspend fun checkpoints(sid: String): TtResult<List<dev.agentsoul.mobile.core.CheckpointInfo>> = tt { it.checkpoints(sid) }

    /** 在当前活跃头打一个书签；label 空就不带。 */
    suspend fun createCheckpoint(sid: String, label: String): TtResult<dev.agentsoul.mobile.core.CheckpointInfo> =
        tt { it.createCheckpoint(sid, label.trim().takeIf { l -> l.isNotEmpty() }) }

    /** 对比两个检查点；toId = "current" 是和当前比。 */
    suspend fun checkpointDiff(sid: String, fromId: String, toId: String): TtResult<dev.agentsoul.mobile.core.CheckpointDiff> =
        tt { it.checkpointDiff(sid, fromId, toId) }

    /** 回溯第一步：会跳过多少帧，拿确认令牌。 */
    suspend fun rewindPreview(sid: String, checkpointId: String): TtResult<dev.agentsoul.mobile.core.RewindPreview> =
        tt { it.rewindPreview(sid, checkpointId) }

    /**
     * 回溯第二步。成功后重读这个会话的帧，并在对话页底部给「撤销」（[ChatUi.rewound]）。
     * 令牌过期 / 中间又说了话（Gate REWIND_STALE、Invalid REWIND_TOKEN_INVALID）返回 stale = true，弹层重新预览。
     */
    suspend fun rewind(sid: String, preview: dev.agentsoul.mobile.core.RewindPreview, title: String): TtResult<dev.agentsoul.mobile.core.RewindResult> {
        val r = tt { it.rewindToCheckpoint(sid, preview.checkpointId, preview.confirmToken) }
        val ok = r.value ?: return r
        _ui.update { it.copy(rewound = RewindDone(sid, title, ok.safetyCheckpointId, preview.hiddenFrames.toLong())) }
        reloadAfterRewind(sid)
        return r
    }

    /** 撤销刚才那次回溯：对它自动打的保护点再回溯一次（预览 + 执行，用户已经点了「撤销」，不再二次确认）。 */
    fun undoRewind() {
        val done = _ui.value.rewound ?: return
        viewModelScope.launch {
            val p = rewindPreview(done.sessionId, done.safetyCheckpointId)
            val preview = p.value
            if (preview == null) {
                dev.agentsoul.mobile.ui.components.Toasts.show("没能撤销：${p.error}", ok = false)
                return@launch
            }
            val r = tt { it.rewindToCheckpoint(done.sessionId, preview.checkpointId, preview.confirmToken) }
            if (r.value == null) {
                dev.agentsoul.mobile.ui.components.Toasts.show("没能撤销：${r.error}", ok = false)
                return@launch
            }
            _ui.update { it.copy(rewound = null) }
            dev.agentsoul.mobile.ui.components.Toasts.show("已撤销回溯，回到回溯前的对话")
            reloadAfterRewind(done.sessionId)
        }
    }

    fun dismissRewound() = _ui.update { it.copy(rewound = null) }

    private suspend fun reloadAfterRewind(sid: String) = kotlinx.coroutines.withContext(Dispatchers.IO) {
        try {
            val engine = holder.engine()
            if (_ui.value.current == sid) open(engine, sid)
        } catch (e: SoulException) {
            _ui.update { it.copy(error = describe(e)) }
        }
    }

    private suspend fun <T> tt(block: (SoulEngine) -> T): TtResult<T> = kotlinx.coroutines.withContext(Dispatchers.IO) {
        try {
            TtResult(block(holder.engine()), null, stale = false)
        } catch (e: SoulException) {
            val stale = (e is SoulException.Gate && e.code == "REWIND_STALE") || (e is SoulException.Invalid && e.code == "REWIND_TOKEN_INVALID")
            TtResult(null, ttDescribe(e), stale)
        }
    }

    /** 检查器「遥测」：上下文统计（含前缀复用率）。 */
    suspend fun stats(sid: String): dev.agentsoul.mobile.core.ContextStats? =
        kotlinx.coroutines.withContext(Dispatchers.IO) {
            try {
                holder.engine().contextStats(sid)
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                null
            }
        }

    /** 灯箱：按需取原图（翻页时不碰图片）。 */
    suspend fun image(sid: String, seq: ULong, index: UInt): FrameImage? =
        kotlinx.coroutines.withContext(Dispatchers.IO) {
            try {
                holder.engine().frameImage(sid, seq, index)
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                null
            }
        }

    override fun onCleared() {
        disarm()
        // 回合不随页面取消（ForegroundService 负责保活）；只放掉句柄
        following.getAndSet(null)?.let { runCatching { it.handle?.close() } }
        super.onCleared()
    }
}
