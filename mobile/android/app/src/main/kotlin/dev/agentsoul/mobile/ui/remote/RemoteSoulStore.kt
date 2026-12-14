package dev.agentsoul.mobile.ui.remote

import android.content.Context
import dev.agentsoul.mobile.AgentSoulApp
import dev.agentsoul.mobile.core.ElicitationAction
import dev.agentsoul.mobile.core.LinkKind
import dev.agentsoul.mobile.core.LinkTarget
import dev.agentsoul.mobile.core.RemoteAuth
import dev.agentsoul.mobile.core.RemoteConfig
import dev.agentsoul.mobile.core.RemoteElicitation
import dev.agentsoul.mobile.core.RemoteInfo
import dev.agentsoul.mobile.core.RemoteItem
import dev.agentsoul.mobile.core.RemoteObserver
import dev.agentsoul.mobile.core.RemotePermission
import dev.agentsoul.mobile.core.RemotePlanEntry
import dev.agentsoul.mobile.core.RemoteSessionInfo
import dev.agentsoul.mobile.core.RemoteState
import dev.agentsoul.mobile.core.RemoteStatus
import dev.agentsoul.mobile.core.RemoteTurnEnd
import dev.agentsoul.mobile.core.RemoteUsage
import dev.agentsoul.mobile.core.SendPhase
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.core.UserInput
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.util.UUID

/*
 * 远程灵魂（UI-CONTRACT §1.18，FFI 18）：App 作 ACP 客户端，连电脑上的 soul，手机只当界面。
 *
 * 这个文件是界面层的「状态中心」：
 * - [RemoteSoulStore] 实现 [RemoteObserver]，把引擎的回调归约进一个 [StateFlow]（[RemoteUiState]），各页面只读它；
 * - 页面要做的动作（连、断、列会话、载入、发、停、答审批和提问、改配置项）都经它转给引擎，错误落到 [RemoteSoulStore.error]；
 * - 「本机灵魂 / 远程灵魂」的显式切换记在 [RemoteSoulPrefs]，不自动降级（§1.18 H）。
 *
 * 远程会话的内容只在内存里（引擎不落盘，界面这一期也不缓存），App 被杀后重新载入。
 */

/** 一个远程会话在界面上的样子。所有字段都由观察者回调归约而来。 */
data class RemoteTimeline(
    /** 时间线，按 [RemoteItem.key] upsert，保持第一次出现的顺序。 */
    val items: List<RemoteItem> = emptyList(),
    val plan: List<RemotePlanEntry> = emptyList(),
    val usage: RemoteUsage? = null,
    val config: RemoteConfig? = null,
    /** 挂着的审批卡（同一个 toolKey 引擎只留最新一张）。 */
    val permissions: List<RemotePermission> = emptyList(),
    /** 挂着的提问卡。 */
    val elicitations: List<RemoteElicitation> = emptyList(),
    /** 这台手机发出、还没收尾的回合的 requestId；电脑本机发起的回合引擎不知道（§1.18 C）。 */
    val inflight: String? = null,
    /** 上一轮收尾的结果（stopReason、错误、结果不明），界面据此显示横幅。 */
    val lastEnd: RemoteTurnEnd? = null,
    /** 这次连接里收到过几次 onReset；界面可以用来重置滚动位置。 */
    val resets: Int = 0,
    /** 已经载入过（remoteLoad 或 remoteNewSession 成功过）。 */
    val loaded: Boolean = false,
)

/** 远程灵魂的整体状态。 */
data class RemoteUiState(
    val status: RemoteStatus? = null,
    /** 最近一次握手的结果（对方名字、能力、扩展）。断开后保留，供界面判断降级。 */
    val info: RemoteInfo? = null,
    /** 电脑上的会话（session/list），按页累积。 */
    val sessions: List<RemoteSessionInfo> = emptyList(),
    val nextCursor: String? = null,
    val sessionsLoaded: Boolean = false,
    val timelines: Map<String, RemoteTimeline> = emptyMap(),
    /** 不挂在会话上的提问（sessionId 为空，规范允许按请求挂）。 */
    val looseElicitations: List<RemoteElicitation> = emptyList(),
    /** 电脑端的自家扩展通知（`_dev.agentsoul/…`），只留最近一条，这一期不接到灵境。 */
    val lastExt: Pair<String, String>? = null,
) {
    fun timeline(sessionId: String): RemoteTimeline = timelines[sessionId] ?: RemoteTimeline()

    val connected: Boolean get() = status?.state == RemoteState.CONNECTED

    /** 界面上「来自 <电脑名>」：电脑名取 agentTitle，没有就用 agentName（§1.18 H）。 */
    val desktopName: String? get() = info?.let { it.agentTitle?.takeIf { t -> t.isNotBlank() } ?: it.agentName }
}

/** 连电脑上的 soul 要的参数（不含凭证，可以落盘）。 */
data class RemoteEndpoint(
    val url: String,
    val pin: String? = null,
    val header: String = DEFAULT_AUTH_HEADER,
    val prefix: String = DEFAULT_AUTH_PREFIX,
    /** `device-token` / `acp-token` / `none`（none 只给 debug 构建连本机测试）。 */
    val source: String = AUTH_SOURCE_DEVICE,
) {
    fun target(): LinkTarget = LinkTarget(kind = LinkKind.REMOTE, address = "", url = url.trim(), pin = pin?.trim()?.takeIf { it.isNotEmpty() })

    fun auth(): RemoteAuth = RemoteAuth(header = header.trim(), prefix = prefix, source = source)

    companion object {
        const val DEFAULT_AUTH_HEADER = "Authorization"
        const val DEFAULT_AUTH_PREFIX = "Bearer "
        const val AUTH_SOURCE_DEVICE = "device-token"
        const val AUTH_SOURCE_ACP = "acp-token"
        const val AUTH_SOURCE_NONE = "none"
    }
}

/** 「本机灵魂 / 远程灵魂」的选择和上次连的地址。只存在 App 私有的 SharedPreferences 里，不含凭证。 */
class RemoteSoulPrefs(context: Context) {
    private val sp = context.applicationContext.getSharedPreferences("remote_soul", Context.MODE_PRIVATE)

    private val _remoteMode = MutableStateFlow(sp.getBoolean(KEY_MODE, false))
    /** true = 对话页走电脑上的灵魂。显式切换，电脑离线也不自动回到本机（§1.18 H）。 */
    val remoteMode: StateFlow<Boolean> = _remoteMode.asStateFlow()

    fun setRemoteMode(on: Boolean) {
        sp.edit().putBoolean(KEY_MODE, on).apply()
        _remoteMode.value = on
    }

    private val _hasEndpoint = MutableStateFlow(sp.getString(KEY_URL, null)?.isNotBlank() == true)
    /** 记过远程地址（连上过一次）。对话页的「本机 / 远程」切换条只在这之后出现，没用过远程灵魂的人看不到它。 */
    val hasEndpoint: StateFlow<Boolean> = _hasEndpoint.asStateFlow()

    var endpoint: RemoteEndpoint?
        get() = sp.getString(KEY_URL, null)?.takeIf { it.isNotBlank() }?.let { url ->
            RemoteEndpoint(
                url = url,
                pin = sp.getString(KEY_PIN, null),
                header = sp.getString(KEY_HEADER, null) ?: RemoteEndpoint.DEFAULT_AUTH_HEADER,
                prefix = sp.getString(KEY_PREFIX, null) ?: RemoteEndpoint.DEFAULT_AUTH_PREFIX,
                source = sp.getString(KEY_SOURCE, null) ?: RemoteEndpoint.AUTH_SOURCE_DEVICE,
            )
        }
        set(v) {
            sp.edit().apply {
                if (v == null) {
                    remove(KEY_URL); remove(KEY_PIN); remove(KEY_HEADER); remove(KEY_PREFIX); remove(KEY_SOURCE)
                } else {
                    putString(KEY_URL, v.url); putString(KEY_PIN, v.pin); putString(KEY_HEADER, v.header)
                    putString(KEY_PREFIX, v.prefix); putString(KEY_SOURCE, v.source)
                }
            }.apply()
            _hasEndpoint.value = v != null
        }

    private val _currentSession = MutableStateFlow(sp.getString(KEY_LAST_SESSION, null))
    /** 远程模式下当前打开的会话（切换、新建都会变），页面订阅它。 */
    val currentSessionId: StateFlow<String?> = _currentSession.asStateFlow()

    /** 远程模式下上次打开的会话，回到对话页时接着开它。 */
    var lastSessionId: String?
        get() = _currentSession.value
        set(v) {
            sp.edit().putString(KEY_LAST_SESSION, v).apply()
            _currentSession.value = v
        }

    private companion object {
        const val KEY_MODE = "remote_mode"
        const val KEY_URL = "url"
        const val KEY_PIN = "pin"
        const val KEY_HEADER = "auth_header"
        const val KEY_PREFIX = "auth_prefix"
        const val KEY_SOURCE = "auth_source"
        const val KEY_LAST_SESSION = "last_session"
    }
}

/**
 * 远程灵魂的状态中心，App 里只有一份（[RemoteSoulStore.get]）。
 *
 * 回调在引擎的 `soul-ui-dispatch` 线程上，这里一律用 `update {}` 归约，不阻塞、不在回调里同步调引擎（§1.9）。
 */
class RemoteSoulStore private constructor(private val app: AgentSoulApp) : RemoteObserver {

    val prefs = RemoteSoulPrefs(app)

    private val _state = MutableStateFlow(RemoteUiState())
    val state: StateFlow<RemoteUiState> = _state.asStateFlow()

    private val _error = MutableStateFlow<String?>(null)
    /** 最近一次动作失败的人话说明，界面显示后调 [dismissError]。 */
    val error: StateFlow<String?> = _error.asStateFlow()

    private val _errorCode = MutableStateFlow<String?>(null)
    /** 和 [error] 同时出现的错误码（§1.18 G，比如 LINK_NOT_PAIRED、REMOTE_CWD_REQUIRED），页面按码分支，别比对人话。 */
    val errorCode: StateFlow<String?> = _errorCode.asStateFlow()

    /** 正在跑 remoteConnect（防重入，[ensureConnected] 用）。 */
    private val connecting = java.util.concurrent.atomic.AtomicBoolean(false)

    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy.asStateFlow()

    init {
        // 引擎重开（方舟还原）会断开远程连接、旧观察者作废：清掉状态；远程模式下用记下的地址重连
        app.appScope.launch {
            app.engineHolder.generation.drop(1).collect {
                _state.value = RemoteUiState()
                if (prefs.remoteMode.value) prefs.endpoint?.let { connect(it) }
            }
        }
    }

    fun dismissError() {
        _error.value = null
        _errorCode.value = null
    }

    /**
     * 幂等的「保证连着」：已连上、正在连、在重连、已暂停（回前台引擎自己会连）时什么都不做；
     * 没记过地址也不做。远程对话页进来、模式开关切到远程时都调它，不会两次 remoteConnect 互相顶掉。
     */
    fun ensureConnected() {
        val st = _state.value.status?.state
        if (st == RemoteState.CONNECTED || st == RemoteState.CONNECTING || st == RemoteState.RECONNECTING || st == RemoteState.PAUSED) return
        val ep = prefs.endpoint ?: return
        connect(ep)
    }

    /** 取消配对时调（§1.18 H：linkUnpair 会清掉引擎里的远程地址和凭证）：App 这边也忘掉地址、当前会话，状态清空。 */
    fun forget() {
        // 引擎那边记在 config/link.json 的远程地址也忘掉（remoteForget：幂等、不抛错，连着的先断开）
        app.appScope.launch(Dispatchers.IO) { try { app.engineHolder.engine().remoteForget() } catch (ignored: Exception) { } }
        prefs.endpoint = null
        prefs.lastSessionId = null
        prefs.setRemoteMode(false)
        _state.value = RemoteUiState()
    }

    // —— 动作 ——

    /** 连上并握手。成功后引擎负责断线重连（§1.18 F）；地址等参数记进 prefs（不含凭证）。 */
    /** [onDone] 在 IO 线程上调；界面要切主线程自己切。同一时间只跑一次 remoteConnect。 */
    fun connect(endpoint: RemoteEndpoint, onDone: (Boolean) -> Unit = {}) {
        if (!connecting.compareAndSet(false, true)) return
        act(onFail = {
            connecting.set(false)
            refreshStatus()
            onDone(false)
        }) { e ->
            val info = e.remoteConnect(endpoint.target(), this, endpoint.auth())
            connecting.set(false)
            prefs.endpoint = endpoint
            _state.update { it.copy(info = info, status = e.remoteStatus()) }
            onDone(true)
        }
    }

    /** 断开并停掉自动重连。电脑上在跑的回合照常跑完。 */
    fun disconnect() = act { e ->
        e.remoteDisconnect()
        _state.update { it.copy(status = e.remoteStatus()) }
    }

    /** 不联网，读一次当前连接状态（页面进来时用）。 */
    fun refreshStatus() = act(quiet = true) { e -> _state.update { it.copy(status = e.remoteStatus()) } }

    /** 存或清 ACP 专用凭证（auth.source = acp-token 时用）。明文只经过这一次调用。 */
    fun setToken(token: String?, onDone: () -> Unit = {}) = act { e ->
        e.remoteSetToken(token?.takeIf { it.isNotBlank() })
        onDone()
    }

    /** 电脑上的会话列表；[more] 为 true 时接着上一页的游标往下取。 */
    fun loadSessions(more: Boolean = false) = act { e ->
        val cursor = if (more) _state.value.nextCursor else null
        if (more && cursor == null) return@act
        val page = e.remoteSessions(cursor)
        _state.update { s ->
            val merged = if (more) (s.sessions + page.items).distinctBy { it.sessionId } else page.items
            s.copy(sessions = merged, nextCursor = page.nextCursor, sessionsLoaded = true)
        }
    }

    /** 开新会话，它成为「当前会话」。[cwd] 不填用电脑端给的默认目录。 */
    fun newSession(cwd: String? = null, onOpened: (String) -> Unit = {}) = act { e ->
        val info = e.remoteNewSession(cwd?.trim()?.takeIf { it.isNotEmpty() })
        prefs.lastSessionId = info.sessionId
        val cfg = e.remoteConfig(info.sessionId)
        _state.update { s ->
            s.copy(
                sessions = listOf(info) + s.sessions.filterNot { it.sessionId == info.sessionId },
                timelines = s.timelines + (info.sessionId to s.timeline(info.sessionId).copy(loaded = true, config = cfg)),
            )
        }
        onOpened(info.sessionId)
    }

    /**
     * 载入一个会话的历史，它成为「当前会话」。对方声明了扩展、时间线里已经有带 seq 的项时增量补拉，
     * 否则整份重放（引擎先发 onReset）。
     */
    fun open(sessionId: String) = act { e ->
        prefs.lastSessionId = sessionId
        val s = _state.value
        val afterSeq = if (s.info?.ext != null) s.timeline(sessionId).items.mapNotNull { it.seq }.maxOrNull() else null
        e.remoteLoad(sessionId, afterSeq)
        val cfg = e.remoteConfig(sessionId)
        _state.update { st -> st.withTimeline(sessionId) { it.copy(loaded = true, config = cfg ?: it.config) } }
    }

    /**
     * 发一轮（发出即返回，过程和结果走观察者）。返回这次用的 requestId；手动「重发」同一条时把它传回 [requestId]。
     * 结果不明时绝不自动重发（§1.18 C）。
     */
    fun send(sessionId: String, text: String, requestId: String = newRequestId(), onFail: () -> Unit = {}, onSent: (String) -> Unit = {}) = act(onFail = onFail) { e ->
        _state.update { st -> st.withTimeline(sessionId) { it.copy(inflight = requestId, lastEnd = null) } }
        try {
            e.remotePrompt(sessionId, UserInput(text, emptyList()), requestId)
        } catch (x: Exception) {
            // 没发出去：撤掉「在跑」标记；发出后结果不明（Network AfterSend）的，等 onTurnEnded(unconfirmed) 来定
            val unsure = x is SoulException.Network && x.phase == SendPhase.AFTER_SEND
            if (!unsure) _state.update { st -> st.withTimeline(sessionId) { t -> if (t.inflight == requestId) t.copy(inflight = null) else t } }
            throw x
        }
        prefs.lastSessionId = sessionId
        onSent(requestId)
    }

    /** 停下这个会话的回合；挂着的审批、提问由引擎一并按取消答掉。 */
    fun cancel(sessionId: String) = act { e -> e.remoteCancel(sessionId) }

    /**
     * 答审批。手机只给「允许一次 / 拒绝」；对方没给「拒绝一次」（canReject = false）时，
     * 拒绝由引擎走「停下这一轮」（§1.18 E）。返回 false 表示没送出去（已答、已撤回、已断线），卡片照样收起。
     */
    fun answerPermission(sessionId: String, requestKey: String, allow: Boolean) = act { e ->
        e.remoteAnswerPermission(requestKey, allow)
        _state.update { st -> st.withTimeline(sessionId) { t -> t.copy(permissions = t.permissions.filterNot { it.requestKey == requestKey }) } }
    }

    /** 答提问。表单模式 Accept 时带 [contentJson]（引擎按 schema 校验，不合规什么都不发）。 */
    fun answerElicitation(sessionId: String?, requestKey: String, action: ElicitationAction, contentJson: String? = null, onFail: () -> Unit = {}, onDone: () -> Unit = {}) = act(onFail = onFail) { e ->
        e.remoteAnswerElicitation(requestKey, action, contentJson)
        dropElicitation(sessionId, requestKey)
        onDone()
    }

    /** 设一个配置项（模型、思考档位）。值只能从 choices 里选，引擎不发列表外的值。 */
    fun setConfig(sessionId: String, configId: String, value: String) = act { e ->
        val c = e.remoteSetConfig(sessionId, configId, value)
        _state.update { st -> st.withTimeline(sessionId) { it.copy(config = c) } }
    }

    // —— RemoteObserver（引擎回调，§1.18 F）——

    override fun onConnection(status: RemoteStatus) {
        _state.update { it.copy(status = status) }
    }

    override fun onItem(sessionId: String, item: RemoteItem, inserted: Boolean) {
        _state.update { st ->
            st.withTimeline(sessionId) { t ->
                val i = t.items.indexOfFirst { it.key == item.key }
                t.copy(items = if (i < 0) t.items + item else t.items.toMutableList().also { it[i] = item })
            }
        }
    }

    override fun onReset(sessionId: String) {
        _state.update { st -> st.withTimeline(sessionId) { it.copy(items = emptyList(), plan = emptyList(), resets = it.resets + 1) } }
    }

    override fun onPlan(sessionId: String, entries: List<RemotePlanEntry>) {
        _state.update { st -> st.withTimeline(sessionId) { it.copy(plan = entries) } }
    }

    override fun onUsage(sessionId: String, usage: RemoteUsage) {
        _state.update { st -> st.withTimeline(sessionId) { it.copy(usage = usage) } }
    }

    override fun onConfig(sessionId: String, config: RemoteConfig) {
        _state.update { st -> st.withTimeline(sessionId) { it.copy(config = config) } }
    }

    override fun onPermission(sessionId: String, request: RemotePermission) {
        _state.update { st ->
            st.withTimeline(sessionId) { t -> t.copy(permissions = t.permissions.filterNot { it.requestKey == request.requestKey } + request) }
        }
    }

    override fun onElicitation(sessionId: String?, request: RemoteElicitation) {
        _state.update { st ->
            if (sessionId == null) {
                st.copy(looseElicitations = st.looseElicitations.filterNot { it.requestKey == request.requestKey } + request)
            } else {
                st.withTimeline(sessionId) { t -> t.copy(elicitations = t.elicitations.filterNot { it.requestKey == request.requestKey } + request) }
            }
        }
    }

    override fun onRequestWithdrawn(sessionId: String?, requestKey: String) {
        _state.update { st ->
            val sid = sessionId
            if (sid == null) {
                // 不知道挂在哪个会话：每个会话都找一遍
                st.copy(
                    looseElicitations = st.looseElicitations.filterNot { it.requestKey == requestKey },
                    timelines = st.timelines.mapValues { (_, t) -> t.withoutRequest(requestKey) },
                )
            } else {
                st.withTimeline(sid) { it.withoutRequest(requestKey) }
            }
        }
    }

    override fun onTurnEnded(end: RemoteTurnEnd) {
        _state.update { st ->
            st.withTimeline(end.sessionId) { t -> t.copy(inflight = if (t.inflight == end.requestId) null else t.inflight, lastEnd = end) }
        }
    }

    override fun onExt(method: String, paramsJson: String) {
        _state.update { it.copy(lastExt = method to paramsJson) }
    }

    // —— 内部 ——

    private fun dropElicitation(sessionId: String?, requestKey: String) {
        _state.update { st ->
            if (sessionId == null) {
                st.copy(looseElicitations = st.looseElicitations.filterNot { it.requestKey == requestKey })
            } else {
                st.withTimeline(sessionId) { t -> t.copy(elicitations = t.elicitations.filterNot { it.requestKey == requestKey }) }
            }
        }
    }

    /** 在 IO 线程上调引擎；失败的人话落到 [error]（[quiet] 时不报）。 */
    private fun act(quiet: Boolean = false, onFail: () -> Unit = {}, block: suspend (SoulEngine) -> Unit) {
        app.appScope.launch(Dispatchers.IO) {
            _busy.value = true
            try {
                block(app.engineHolder.engine())
            } catch (x: kotlinx.coroutines.CancellationException) {
                throw x
            } catch (x: SoulException) {
                if (!quiet) {
                    _errorCode.value = remoteErrorCode(x)
                    _error.value = remoteErrorText(x)
                }
                onFail()
            } catch (x: Exception) {
                if (!quiet) {
                    _errorCode.value = null
                    _error.value = "出错了：${x.message ?: x.javaClass.simpleName}"
                }
                onFail()
            } finally {
                _busy.value = false
            }
        }
    }

    companion object {
        @Volatile private var instance: RemoteSoulStore? = null

        fun get(context: Context): RemoteSoulStore =
            instance ?: synchronized(this) {
                instance ?: RemoteSoulStore(context.applicationContext as AgentSoulApp).also { instance = it }
            }

        /** App 生成的 requestId：字母、数字、`-`，36 个字符（§1.18 C 要求 1..=64）。 */
        fun newRequestId(): String = UUID.randomUUID().toString()
    }
}

private fun RemoteUiState.withTimeline(sessionId: String, f: (RemoteTimeline) -> RemoteTimeline): RemoteUiState =
    copy(timelines = timelines + (sessionId to f(timeline(sessionId))))

private fun RemoteTimeline.withoutRequest(requestKey: String): RemoteTimeline =
    copy(permissions = permissions.filterNot { it.requestKey == requestKey }, elicitations = elicitations.filterNot { it.requestKey == requestKey })

/** 异常里的错误码（没有码的类型返回 null）。 */
fun remoteErrorCode(e: SoulException): String? = when (e) {
    is SoulException.Invalid -> e.code
    is SoulException.Gate -> e.code
    is SoulException.NotConfigured -> e.code
    is SoulException.Busy -> e.code
    is SoulException.ReadOnly -> e.code
    else -> null
}

/** 远程灵魂的错误码 → 人话（§1.18 G）。别处没有的码原样带上，便于排查。 */
fun remoteErrorText(e: SoulException): String = when (e) {
    is SoulException.Invalid -> remoteCodeText(e.code, e.detail)
    is SoulException.Gate -> remoteCodeText(e.code, e.detail)
    is SoulException.NotConfigured -> remoteCodeText(e.code, e.detail)
    is SoulException.Busy -> remoteCodeText(e.code, e.detail)
    is SoulException.ReadOnly -> "数据整体只读，这一项存不了：${e.detail}"
    is SoulException.NotFound -> "电脑上没有这个会话了（${e.what}）"
    is SoulException.Network ->
        if (e.phase == SendPhase.AFTER_SEND) "已经发出，但连接断了或超时，结果不明。重连后看结果，先别重发" else "连不上电脑：${e.detail}"
    is SoulException.Http -> "电脑那边拒绝了连接（HTTP ${e.status}）：${e.detail}"
    is SoulException.Tls -> "证书对不上：${e.detail}。用了隧道的话，看看地址和证书指纹（pin）是不是填对了"
    is SoulException.Cancelled -> "已取消"
    else -> e.message ?: e.javaClass.simpleName
}

/** 回调里的错误码（RemoteStatus.errorCode、RemoteTurnEnd.error.code）也用这一套。 */
fun remoteCodeText(code: String?, detail: String?): String {
    val d = detail?.takeIf { it.isNotBlank() }
    val text = when (code) {
        "LINK_URL_INVALID" -> "地址不对：要写成 ws://局域网IP:端口/api/acp/ws 或 wss://主机名/api/acp/ws，不能带用户名密码、问号参数"
        "LINK_ADDRESS_NOT_LAN" -> "ws:// 只能连局域网地址；跨网请用隧道的 wss:// 地址"
        "LINK_PIN_INVALID" -> "证书指纹不对：要 base64 的 SHA-256（可带 sha256/ 前缀），ws:// 不用填"
        "REMOTE_AUTH_INVALID" -> "鉴权设置不对"
        "REMOTE_TOKEN_MISSING" -> "选了「专用凭证」，但还没存凭证"
        "LINK_KIND_MISMATCH" -> "连接类型不对"
        "LINK_NOT_PAIRED" -> "这台手机还没和电脑配对：先在「连接电脑」里配对"
        "LINK_UNPAIRED" -> "电脑那边取消了这台手机，或者凭证解不开了：要重新配对"
        "LINK_FORBIDDEN" -> "电脑拒绝了这台手机（403）：看看电脑上的远程灵魂设置有没有放行这台设备"
        "REMOTE_NOT_AVAILABLE" -> "电脑上的 soul 没开远程灵魂（ACP）端点，或者版本太旧"
        "LINK_HOST_REJECTED" -> "电脑拒绝了这个主机名（Host 不在允许列表里）"
        "LINK_TLS" -> "证书对不上"
        "LINK_UNREACHABLE" -> "连不上电脑：看看电脑开着没有、在不在同一个网络、地址对不对"
        "ACP_CLOSED" -> "还没连上电脑，消息没有发出去（不会改由本机灵魂回答）"
        "ACP_RPC" -> "电脑那边报错"
        "ACP_AUTH_REQUIRED" -> "电脑上这个后端要先登录：请在电脑上登录后再试"
        "ACP_DECODE" -> "电脑回的内容看不懂（协议对不上）"
        "ACP_VERSION" -> "电脑上的 soul 协议版本对不上，两边要升级到同一代"
        "ACP_UNSUPPORTED" -> "电脑那边不支持这个操作"
        "ACP_INVALID" -> "这个值电脑那边不接受"
        "REMOTE_CWD_REQUIRED" -> "电脑没给默认工作目录：先刷新一次会话列表，或者手动填一个目录"
        "REMOTE_BUSY" -> "这个会话正在载入，稍等一下"
        "TURN_ACTIVE" -> "这个会话上一轮还没结束"
        "REMOTE_FORM_INVALID" -> "表单没填完整或格式不对"
        "REMOTE_NO_IMAGES" -> "远程灵魂这一期只能发文字"
        "INVALID_INPUT" -> "输入不合规"
        else -> null
    }
    return when {
        text == null -> listOfNotNull(code, d).joinToString("：").ifEmpty { "出错了" }
        d == null -> text
        else -> "$text（$d）"
    }
}
