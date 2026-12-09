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

/** 一页帧数和最多保留的帧数（电脑端分页上限 300 → 2000）。 */
private const val PAGE = 100
private const val MAX_FRAMES = 2000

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
)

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

    private var handle: TurnHandle? = null
    private var collectJob: Job? = null

    init {
        io {
            val engine = it
            val list = engine.listSessions(SessionFilter(archived = false))
            val sid = list.firstOrNull()?.sessionId ?: engine.createSession("第一个会话").sessionId
            open(engine, sid)
        }
    }

    private fun io(block: suspend (SoulEngine) -> Unit) {
        viewModelScope.launch(Dispatchers.IO) {
            try {
                block(holder.engine())
            } catch (e: SoulException) {
                _ui.update { it.copy(error = describe(e)) }
            }
        }
    }

    private fun describe(e: SoulException): String = when (e) {
        is SoulException.NotConfigured -> "还没配好模型：${e.detail}（到「设置 → 供应商与密钥」填 Key，或选本机服务）"
        is SoulException.Busy -> "这个会话已经有一个回合在跑"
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
                error = null,
            )
        }
        val active = engine.activeTurns().firstOrNull { it.sessionId == sid }
        if (active != null && _turn.value?.turnId != active.turnId) {
            // 页面重建：拿回句柄，再挂 observer（引擎先补发当前状态和挂起的弹窗）
            val s = TurnSession()
            val h = engine.turnHandle(active.turnId)
            try {
                engine.attachObserver(active.turnId, s)
                follow(s, h)
            } catch (e: SoulException.NotFound) {
                // 刚好跑完了：帧已经刷过
                h?.close()
            }
        } else if (active == null) {
            _turn.value = null
        }
    }

    private fun follow(s: TurnSession, h: TurnHandle?) {
        handle = h
        collectJob?.cancel()
        collectJob = viewModelScope.launch {
            s.ui.collect { st ->
                _turn.value = st
                if (st.finished != null) {
                    io { engine -> open(engine, _ui.value.current ?: return@io) }
                    h?.close()
                    if (handle === h) handle = null
                    collectJob?.cancel()
                }
            }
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
        val running = _turn.value?.let { it.finished == null } == true
        io { engine ->
            val sid = _ui.value.current ?: return@io
            if (running) {
                val h = handle ?: engine.activeTurns().firstOrNull { it.sessionId == sid }?.let { engine.turnHandle(it.turnId) }
                h?.steer(t)
                return@io
            }
            val s = TurnSession()
            val imgs = _ui.value.images.map { ImageInput(it.mediaType, it.bytes) }
            val h = engine.startTurn(sid, UserInput(t, imgs), s)
            _ui.update { it.copy(pending = null, error = null, images = emptyList()) }
            follow(s, h)
            // 用户消息已经落盘：先刷出来（保留往前翻过的历史）
            val limit = maxOf(PAGE, _ui.value.frames.size + 20).coerceAtMost(MAX_FRAMES)
            val page = engine.frames(sid, null, limit.toUInt())
            _ui.update { it.copy(frames = page.frames, hasMore = page.hasMore) }
        }
    }

    fun stop() = io { engine ->
        val h = handle
        if (h != null) {
            h.cancel()
        } else {
            val sid = _ui.value.current ?: return@io
            engine.activeTurns().filter { it.sessionId == sid }.forEach { engine.cancelTurn(it.turnId) }
        }
    }

    fun answer(askId: String, answer: AskAnswer) = io { _ ->
        handle?.answer(askId, answer)
    }

    fun approve(requestId: String, approve: Boolean) = io { _ ->
        handle?.approve(requestId, if (approve) ApprovalDecision.APPROVE else ApprovalDecision.DENY)
    }

    fun resolve(action: InterruptAction) = io { engine ->
        val sid = _ui.value.current ?: return@io
        val h = engine.resolveInterrupted(sid, action)
        _ui.update { it.copy(pending = null) }
        if (h != null) {
            val s = TurnSession()
            try {
                engine.attachObserver(h.turnId(), s)
            } catch (e: SoulException.NotFound) {
                // 续跑的回合已经跑完了：下面 open() 会刷出结果
            }
            follow(s, h)
        }
        open(engine, sid)
    }

    fun dismissError() = _ui.update { it.copy(error = null) }

    /** PickVisualMedia 选回来的图：读出字节交给 Rust 校验（最多 6 张、单张 4MB、合计 12MB、看文件头）。 */
    fun attach(uris: List<android.net.Uri>) = io { _ ->
        val cr = getApplication<android.app.Application>().contentResolver
        val picked = uris.take(6).mapNotNull { uri ->
            val type = cr.getType(uri) ?: "image/jpeg"
            val bytes = cr.openInputStream(uri)?.use { it.readBytes() } ?: return@mapNotNull null
            PendingImage(type, bytes, uri.lastPathSegment ?: "图片")
        }
        _ui.update { it.copy(images = (it.images + picked).take(6)) }
    }

    fun clearImages() = _ui.update { it.copy(images = emptyList()) }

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

    /** 灯箱：按需取原图（翻页时不碰图片）。 */
    suspend fun image(sid: String, seq: ULong, index: UInt): FrameImage? =
        kotlinx.coroutines.withContext(Dispatchers.IO) {
            try {
                holder.engine().frameImage(sid, seq, index)
            } catch (e: SoulException) {
                null
            }
        }

    override fun onCleared() {
        // 回合不随页面取消（ForegroundService 负责保活）；只放掉句柄
        handle?.close()
        handle = null
        super.onCleared()
    }
}
