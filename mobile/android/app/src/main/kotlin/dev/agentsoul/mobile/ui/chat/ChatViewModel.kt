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
import dev.agentsoul.mobile.core.ModelProfileView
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
    /** 当前选中模型的能力（视觉门禁用 supportsVision）。 */
    val profile: ModelProfileView? = null,
)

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
        is SoulException.NotConfigured -> "还没配好模型：${e.detail}（到「设置 → 供应商与密钥」填 Key，或选本机服务）"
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
        _ui.update {
            it.copy(
                sessions = sessions,
                current = sid,
                frames = page.frames,
                hasMore = page.hasMore,
                pending = pending,
                readiness = engine.status().llm,
                // 只在换会话时清错误：同一会话刷新（比如回合收尾）不能把刚写入的错误冲掉
                error = if (it.current == sid) it.error else null,
            )
        }
        // 换了会话：先放掉原来那个会话的回合（只 close 句柄，回合照常跑）
        following.get()?.let { if (it.sid != sid) detach() }
        refreshHarness(engine, sid)
        val active = engine.activeTurns().firstOrNull { it.sessionId == sid }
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
        val vit = try { engine.contextVitals(sid) } catch (e: SoulException) { null }
        val prof = try { engine.modelProfile(r.provider, r.model) } catch (e: SoulException) { null }
        _ui.update { if (it.current == sid) it.copy(vitals = vit, profile = prof) else it }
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
            val last = s.ui.first { st ->
                if (following.get() === me) {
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
                _ui.update { it.copy(lastUsage = fin.usage) }
                io { engine ->
                    open(engine, _ui.value.current ?: return@io)
                    drainQueue(engine, sid, fin.outcome)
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
    private fun start(engine: SoulEngine, sid: String, text: String, imgs: List<ImageInput>) {
        val s = TurnSession()
        val h = engine.startTurn(sid, UserInput(text, imgs), s)
        _ui.update { it.copy(pending = null, error = null, images = if (imgs.isEmpty()) it.images else emptyList()) }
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

    fun select(sid: String) = io { engine -> open(engine, sid) }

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
    fun stop() = io { engine ->
        val sid = _ui.value.current ?: return@io
        if (!withHandle(sid) { it.cancel() }) {
            engine.activeTurns().filter { it.sessionId == sid }.forEach { engine.cancelTurn(it.turnId) }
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
        if (h != null) {
            val s = TurnSession()
            val tid = h.turnId()
            try {
                engine.attachObserver(tid, s)
                follow(s, h, sid, tid)
            } catch (e: SoulException.NotFound) {
                // 续跑的回合已经跑完了：不跟了，下面 open() 会刷出结果
                runCatching { h.close() }
            }
        }
        open(engine, sid)
    }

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
        val next = engine.listSessions(SessionFilter(archived = false)).firstOrNull()?.sessionId ?: engine.createSession(null).sessionId
        open(engine, next)
    }

    /** 工具原文分页回读（UI-CONTRACT §1.12）：一次最多 16000 字，按字符计。读不到返回 null，原因进 error。 */
    suspend fun toolLog(sid: String, seq: ULong, offset: ULong): dev.agentsoul.mobile.core.ToolLogSlice? =
        kotlinx.coroutines.withContext(Dispatchers.IO) {
            try {
                holder.engine().toolLogSlice(sid, seq, offset, 16_000u)
            } catch (e: SoulException) {
                _ui.update { it.copy(error = describe(e)) }
                null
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
        // 回合不随页面取消（ForegroundService 负责保活）；只放掉句柄
        following.getAndSet(null)?.let { runCatching { it.handle?.close() } }
        super.onCleared()
    }
}
