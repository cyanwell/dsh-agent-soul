package dev.agentsoul.mobile.ui.remote

import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.agentsoul.mobile.core.ElicitationAction
import dev.agentsoul.mobile.core.RemoteConfig
import dev.agentsoul.mobile.core.RemoteConfigOption
import dev.agentsoul.mobile.core.RemoteElicitation
import dev.agentsoul.mobile.core.RemoteItemKind
import dev.agentsoul.mobile.core.RemotePermission
import dev.agentsoul.mobile.core.RemoteProtection
import dev.agentsoul.mobile.core.RemoteState
import dev.agentsoul.mobile.core.RemoteStatus
import dev.agentsoul.mobile.core.RemoteTurnEnd
import dev.agentsoul.mobile.core.RemoteUsage
import dev.agentsoul.mobile.ui.chat.NoticeCard
import dev.agentsoul.mobile.ui.chat.NoticeKind
import dev.agentsoul.mobile.ui.components.Dot
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.components.SoulIcons
import dev.agentsoul.mobile.ui.theme.MotionMode
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.blockShape
import dev.agentsoul.mobile.ui.theme.motionPulse
import dev.agentsoul.mobile.ui.theme.motionTween
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import java.util.Locale

/*
 * 远程模式下的对话页（UI-CONTRACT §1.18）：对话在电脑上的 soul 那边跑，手机只当界面。
 * - 当前会话取 prefs.currentSessionId；进页面时没连上就用记下的地址自动连（store.ensureConnected），
 *   连上后载入当前会话。冷启动在远程模式下也走这条路；
 * - 电脑离线时显示断开、重连倒计时、Paused 和原因，绝不落回本机灵魂（H 节）；要用本机灵魂，用户自己点顶栏的切换；
 * - 只发文字；结果不明时不自动重发，给手动「重发」（同一个 requestId，对方没声明扩展时先确认「可能会重复发送」）。
 * 状态都在 [RemoteSoulStore] 里，这里只读它、经它做动作。引擎重开时它会清状态并重连，页面跟着 state 走。
 */

/** 「载入前先列一页会话」最多等多久：列不出来也照样载入，缺 cwd 时错误横幅会说明。 */
private const val LIST_WAIT_MS = 5_000L

/** 引擎认为表单不合规、什么都没发（§1.18 E）。 */
private const val CODE_FORM_INVALID = "REMOTE_FORM_INVALID"

@Composable
fun RemoteChatScreen(onOpenConnect: () -> Unit, onOpenSessions: () -> Unit) {
    val ctx = LocalContext.current
    val store = remember(ctx) { RemoteSoulStore.get(ctx) }
    val st by store.state.collectAsStateWithLifecycle()
    val err by store.error.collectAsStateWithLifecycle()
    val errCode by store.errorCode.collectAsStateWithLifecycle()
    val busy by store.busy.collectAsStateWithLifecycle()
    val remoteMode by store.prefs.remoteMode.collectAsStateWithLifecycle()
    val currentSession by store.prefs.currentSessionId.collectAsStateWithLifecycle()
    val sid = currentSession
    val tl = sid?.let { st.timeline(it) } ?: RemoteTimeline()
    val connected = st.connected
    val info = st.info
    // 还没握手过（info 为空）时按能载入算；两样都不支持的对方只能看本次连接里开的会话（§1.18 B）
    val canLoad = info == null || info.loadSession || info.resume
    // 只能接回、不能载入：断线期间的内容看不到（§1.18 F、H）
    val resumeOnly = info != null && info.resume && !info.loadSession
    val endpoint = store.prefs.endpoint
    val agentName = st.desktopName ?: st.status?.agentName
    val scope = rememberCoroutineScope()
    val p = Soul.palette

    // —— 自动连接、载入当前会话（冷启动也走这里）——
    // 没连上、记过地址就连；已连上 / 在连 / 在重连 / 已暂停时 ensureConnected 什么都不做
    LaunchedEffect(remoteMode) { if (remoteMode) store.ensureConnected() }
    LaunchedEffect(sid, connected, tl.loaded, canLoad) {
        val id = sid ?: return@LaunchedEffect
        if (!connected || tl.loaded || !canLoad) return@LaunchedEffect
        // 会话抽屉可能正在载入它（openFromSheet）：等手上的动作做完再看，免得同一个会话载两遍（引擎报 REMOTE_BUSY）
        store.busy.first { !it }
        if (store.state.value.let { !it.connected || it.timeline(id).loaded }) return@LaunchedEffect
        // 载入要带 cwd：对方支持 session/list、这次还没列过时先列一页，让引擎认得这个会话的 cwd（§1.18 B）
        val s = store.state.value
        if (s.info?.listSessions == true && !s.sessionsLoaded) {
            store.loadSessions()
            withTimeoutOrNull(LIST_WAIT_MS) { store.state.first { it.sessionsLoaded } }
        }
        if (!store.state.value.timeline(id).loaded) store.open(id)
    }

    var input by rememberSaveable { mutableStateOf("") }
    // 正在送出的一条（会话、requestId）：防连点；没发出去时据此把原文还回输入框
    var sending by remember { mutableStateOf<Pair<String, String>?>(null) }
    // 正在答的提问；上一次答失败的提问（失败说明写在那张卡上，卡片留着）
    var answering by remember { mutableStateOf<String?>(null) }
    var failedKey by remember { mutableStateOf<String?>(null) }
    // 用户点过「知道了」的那一轮收尾横幅（按 requestId）
    var dismissedEnd by rememberSaveable { mutableStateOf<String?>(null) }
    var confirmResend by remember { mutableStateOf<RemoteTurnEnd?>(null) }
    // 每次发送、重发都加一：列表跟到底
    var follow by remember { mutableIntStateOf(0) }

    // 动作失败（store.error 来了）：认领给正在答的提问、正在发的消息；错误被点掉后，卡片上的说明也收起
    LaunchedEffect(err) {
        if (err == null) {
            failedKey = null
            return@LaunchedEffect
        }
        answering?.let {
            failedKey = it
            answering = null
        }
        sending?.let { (s, rid) ->
            val t = store.state.value.timeline(s)
            // 明确没发出去（「在跑」标记已撤、也没有收尾结果）：原文还回输入框；发出后结果不明的交给「重发」
            if (t.inflight != rid && t.lastEnd?.requestId != rid && input.isBlank()) input = RemoteSentTexts.get(rid).orEmpty()
            sending = null
        }
    }

    // 只支持 resume 的对方：本页看到的第一次连上时间之后，lastOkAt 变了就是重连过
    var firstOk by rememberSaveable { mutableStateOf<String?>(null) }
    var gapSeen by rememberSaveable { mutableStateOf<String?>(null) }
    val okAt = st.status?.lastOkAt
    LaunchedEffect(okAt) { if (firstOk == null && okAt != null) firstOk = okAt }

    // 表单的填写状态按 requestKey 留在页面上：卡片在列表里滚出屏幕再滚回来，填的东西不丢；卡片收起后丢掉
    val forms = remember { HashMap<String, RemoteFormState>() }
    val liveKeys = (tl.elicitations + st.looseElicitations).map { it.requestKey }.toSet()
    SideEffect { forms.keys.retainAll(liveKeys) }

    fun sendText() {
        val id = sid ?: return
        val text = input.trim()
        if (text.isEmpty()) return
        // 每次发送都生成新的 requestId；原文记下来给「重发」用
        val rid = RemoteSoulStore.newRequestId()
        RemoteSentTexts.put(rid, text)
        sending = id to rid
        input = ""
        follow++
        store.dismissError()
        // 回调在 IO 线程上：切回主线程再动界面状态
        store.send(id, text, requestId = rid) { scope.launch { if (sending?.second == rid) sending = null } }
    }

    /** 手动重发同一条：用同一个 requestId，电脑端据此去重（§1.18 C）。 */
    fun resend(end: RemoteTurnEnd) {
        val text = RemoteSentTexts.get(end.requestId) ?: lastUserText(st.timeline(end.sessionId)) ?: return
        sending = end.sessionId to end.requestId
        dismissedEnd = null
        follow++
        store.dismissError()
        store.send(end.sessionId, text, requestId = end.requestId) { scope.launch { if (sending?.second == end.requestId) sending = null } }
    }

    fun answerElicitation(sessionId: String?, e: RemoteElicitation, action: ElicitationAction, contentJson: String?) {
        store.dismissError()
        failedKey = null
        answering = e.requestKey
        store.answerElicitation(sessionId, e.requestKey, action, contentJson) { scope.launch { if (answering == e.requestKey) answering = null } }
    }

    val elicitCard: @Composable (String?, RemoteElicitation) -> Unit = { sessionId, e ->
        val failure = err?.takeIf { failedKey == e.requestKey }
        RemoteElicitationCard(
            request = e,
            onAnswer = { action, json -> answerElicitation(sessionId, e, action, json) },
            error = failure?.let { f ->
                // 引擎按 schema 校验没过（REMOTE_FORM_INVALID）时什么都没发：卡片留着，改好再交
                if (errCode == CODE_FORM_INVALID) "没发出去：$f。看一遍、改好再提交。" else "没答上：$f"
            },
            busy = answering == e.requestKey,
            form = forms.getOrPut(e.requestKey) { RemoteFormState.of(e) },
        )
    }

    Column(Modifier.fillMaxSize().imePadding().testTag("remote_chat_page")) {
        val title = sid?.let { id ->
            st.sessions.firstOrNull { it.sessionId == id }?.title?.takeIf { t -> t.isNotBlank() } ?: "电脑上的会话 · ${id.takeLast(6)}"
        } ?: "远程灵魂"
        RemoteTopBar(
            title = title,
            from = "来自 ${agentName ?: "电脑"}",
            protection = protectionOf(st.status, endpoint),
            busy = busy,
            config = tl.config,
            configEnabled = connected && sid != null,
            onSetConfig = { configId, value -> sid?.let { store.setConfig(it, configId, value) } },
            onOpenSessions = onOpenSessions,
        )
        ConnectionBanner(st.status, hasEndpoint = endpoint != null, onOpenConnect = onOpenConnect)
        if (resumeOnly && connected && okAt != null && firstOk != null && okAt != firstOk && gapSeen != okAt) {
            NoticeCard(
                "重新连上了",
                "这台电脑只支持接回会话、不回放：断线期间的内容要到电脑上看。",
                NoticeKind.Info,
                Modifier.testTag("remote_gap_notice"),
            ) { TextButton(onClick = { gapSeen = okAt }) { Text("知道了") } }
        }
        // 不挂在会话上的提问：放在顶上，高度有限，自己滚
        if (st.looseElicitations.isNotEmpty()) {
            Column(Modifier.fillMaxWidth().heightIn(max = 320.dp).verticalScroll(rememberScrollState()).testTag("remote_loose_elicitations")) {
                st.looseElicitations.forEach { e -> key(e.requestKey) { elicitCard(null, e) } }
            }
        }

        if (sid == null) {
            NoSessionHint(connected, onOpenSessions, Modifier.weight(1f))
        } else {
            Box(Modifier.weight(1f).fillMaxWidth()) {
                // 换了会话就换一份列表状态（滚动位置、跟到底）
                key(sid) {
                    RemoteMessageList(
                        tl = tl,
                        agentName = agentName ?: "电脑上的灵魂",
                        emptyText = emptyHint(connected, tl.loaded, canLoad, resumeOnly),
                        forceScroll = follow,
                        permissionCard = { req, locate ->
                            RemotePermissionCard(req, onAnswer = { allow -> store.answerPermission(sid, req.requestKey, allow) }, onLocate = locate)
                        },
                        elicitationCard = { e -> elicitCard(sid, e) },
                    )
                }
            }
        }

        RemotePlanCard(tl.plan)
        tl.lastEnd?.takeIf { it.requestId != dismissedEnd }?.let { end ->
            val canResendText = RemoteSentTexts.get(end.requestId) ?: lastUserText(tl)
            TurnEndBanner(
                end = end,
                resendBlocked = when {
                    !connected -> "连上电脑后才能重发"
                    tl.inflight != null || sending != null -> "等这一轮结束再重发"
                    canResendText == null -> "找不到这条的原文，没法重发"
                    else -> null
                },
                // 对方没声明扩展时，电脑端不一定认 requestId：先提示「可能会重复发送」
                onResend = { if (info?.ext == null) confirmResend = end else resend(end) },
                onDismiss = { dismissedEnd = end.requestId },
            )
        }
        err?.let { e ->
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(e, style = Soul.type.caption.copy(color = p.err), modifier = Modifier.weight(1f).testTag("remote_error"))
                TextButton(onClick = { store.dismissError() }) { Text("知道了") }
            }
        }
        val running = tl.inflight != null
        val blocked = when {
            sid == null -> "先打开电脑上的会话"
            !connected -> "没连上电脑，发不出去（不会改用本机灵魂回答）"
            !tl.loaded -> if (canLoad) "正在载入会话……" else "这个会话这次连接里打不开，先开个新会话"
            else -> null
        }
        RemoteComposer(
            input = input,
            onInput = { input = it },
            running = running,
            canSend = blocked == null && !running && sending == null && input.isNotBlank(),
            blocked = blocked,
            usage = tl.usage,
            onSend = { sendText() },
            onStop = { sid?.let { store.cancel(it) } },
        )
    }

    confirmResend?.let { end ->
        AlertDialog(
            onDismissRequest = { confirmResend = null },
            title = { Text("可能会重复发送") },
            text = {
                Text("电脑端没有声明 AgentSoul 扩展，不一定认得这条消息的编号。如果它其实已经收到了，重发会让它再处理一遍。还要重发吗？")
            },
            confirmButton = {
                Button(onClick = {
                    confirmResend = null
                    resend(end)
                }, modifier = Modifier.testTag("remote_resend_confirm")) { Text("仍然重发") }
            },
            dismissButton = { TextButton(onClick = { confirmResend = null }) { Text("算了") } },
        )
    }
}

// —— 顶栏 ——

/** 顶栏：切会话、标题和「来自 <电脑名>」、保护等级、本机 / 远程切换；下面一行是配置项。 */
@Composable
private fun RemoteTopBar(
    title: String,
    from: String,
    protection: RemoteProtection?,
    busy: Boolean,
    config: RemoteConfig?,
    configEnabled: Boolean,
    onSetConfig: (configId: String, value: String) -> Unit,
    onOpenSessions: () -> Unit,
) {
    val p = Soul.palette
    Column(Modifier.fillMaxWidth().background(p.surface1)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = onOpenSessions, modifier = Modifier.testTag("remote_sessions_button")) {
                Icon(SoulIcons.Menu, contentDescription = "切换电脑上的会话", tint = p.textSecondary)
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        title,
                        style = Soul.type.subtitle,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false).testTag("remote_title"),
                    )
                    if (busy) {
                        val a by motionPulse(4f)
                        Dot(p.accentPrimary.copy(alpha = 0.35f + 0.65f * a), size = 6.dp, modifier = Modifier.testTag("remote_busy"))
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(from, style = Soul.type.micro, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false).testTag("remote_from"))
                    ChatProtectionBadge(protection)
                }
            }
            // 电脑名长时别把标题挤没：开关最宽 220dp，里面的电脑名自己省略
            SoulModeSwitch(Modifier.padding(end = 6.dp).widthIn(max = 220.dp))
        }
        if (protection == RemoteProtection.PLAINTEXT) {
            Text(
                "局域网明文传输：只在自己信得过的网络里用",
                style = Soul.type.micro.copy(color = p.warn),
                modifier = Modifier.padding(start = 52.dp, end = 12.dp, bottom = 4.dp).testTag("remote_plaintext_hint"),
            )
        }
        config?.let { ConfigRow(it, configEnabled, onSetConfig) }
        Box(Modifier.fillMaxWidth().height(if (p.isEditorial) 0.65.dp else 1.dp).background(p.hairline))
    }
}

/** 保护等级常驻标清楚（§1.18 A）：局域网明文 / 公共证书 / 已钉证书。 */
@Composable
private fun ChatProtectionBadge(protection: RemoteProtection?) {
    val p = Soul.palette
    val m = Modifier.testTag("remote_protection")
    when (protection) {
        RemoteProtection.PLAINTEXT -> SemanticBadge("局域网明文", p.warn, m)
        RemoteProtection.PUBLIC_CA -> SemanticBadge("公共证书", p.ok, m)
        RemoteProtection.PINNED -> SemanticBadge("已钉证书", p.ok, m)
        null -> SemanticBadge("没有地址", p.textMuted, m)
    }
}

/** 当前地址的保护等级：引擎给的优先；还没问过引擎时按记下的地址推（ws 明文、wss 带 pin 已钉、否则公共证书）。 */
private fun protectionOf(status: RemoteStatus?, endpoint: RemoteEndpoint?): RemoteProtection? {
    status?.protection?.let { return it }
    val e = endpoint ?: return null
    val u = e.url.trim().lowercase(Locale.ROOT)
    return when {
        u.startsWith("ws://") -> RemoteProtection.PLAINTEXT
        u.startsWith("wss://") -> if (e.pin.isNullOrBlank()) RemoteProtection.PUBLIC_CA else RemoteProtection.PINNED
        else -> null
    }
}

// —— 配置项（模型、思考档位）——

/** 配置项的一个可选值。boolean 项合成「开 / 关」两项（值是 "true" / "false"）。 */
private data class ChoiceView(val value: String, val name: String, val description: String?, val group: String?)

private fun choicesOf(o: RemoteConfigOption): List<ChoiceView> =
    if (o.kind == "boolean") {
        listOf(ChoiceView("true", "开", null, null), ChoiceView("false", "关", null, null))
    } else {
        o.choices.map { ChoiceView(it.value, it.name, it.description, it.group) }
    }

private fun configValueLabel(o: RemoteConfigOption): String = choicesOf(o).firstOrNull { it.value == o.current }?.name ?: o.current

/**
 * 配置项一行：模型、思考档位（按 modelOptionId / thoughtLevelOptionId 找）各一个选择器，
 * 其余 select / boolean 项收进「更多设置」；电脑端会话模式只显示（§1.18 I：这一期手机不能改）。
 */
@Composable
private fun ConfigRow(config: RemoteConfig, enabled: Boolean, onSet: (String, String) -> Unit) {
    val p = Soul.palette
    val model = config.modelOptionId?.let { id -> config.options.firstOrNull { it.id == id } }
    val thought = config.thoughtLevelOptionId?.let { id -> config.options.firstOrNull { it.id == id } }
    val others = config.options.filter { it.id != model?.id && it.id != thought?.id && (it.kind == "select" || it.kind == "boolean") }
    val mode = config.mode
    if (model == null && thought == null && others.isEmpty() && mode == null) return
    var more by remember { mutableStateOf(false) }
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 10.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        model?.let { ConfigPicker(it, "模型", enabled, onSet, Modifier.testTag("remote_config_model")) }
        thought?.let { ConfigPicker(it, "思考", enabled, onSet, Modifier.testTag("remote_config_thought")) }
        if (others.isNotEmpty()) {
            SoulChip("更多设置（${others.size}）", selected = false, onClick = { more = true }, modifier = Modifier.testTag("remote_config_more"))
        }
        mode?.let { SemanticBadge("模式：$it", p.accentSecondary, Modifier.testTag("remote_config_mode")) }
    }
    if (more) {
        AlertDialog(
            onDismissRequest = { more = false },
            title = { Text("更多设置") },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    others.forEach { o ->
                        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(o.name, style = Soul.type.body.copy(fontWeight = FontWeight.Bold))
                            o.description?.let { Text(it, style = Soul.type.micro) }
                            if (o.kind == "boolean") {
                                Switch(
                                    checked = o.current == "true",
                                    onCheckedChange = { on -> onSet(o.id, on.toString()) },
                                    enabled = enabled,
                                    modifier = Modifier.testTag("remote_config_${o.id}"),
                                )
                            } else {
                                ConfigPicker(o, o.name, enabled, onSet, Modifier.testTag("remote_config_${o.id}"))
                            }
                        }
                    }
                    mode?.let { Text("电脑端会话模式「$it」只能在电脑上改。", style = Soul.type.micro) }
                    Text("这些设置作用在电脑上的这个会话，只能从电脑给的选项里选。", style = Soul.type.micro)
                }
            },
            confirmButton = { TextButton(onClick = { more = false }) { Text("关闭") } },
        )
    }
}

/** 一个配置项的选择器：chip 写当前值，点开下拉只列电脑给的选项（按分组），绝不填列表外的值。 */
@Composable
private fun ConfigPicker(opt: RemoteConfigOption, label: String, enabled: Boolean, onSet: (String, String) -> Unit, modifier: Modifier = Modifier) {
    val p = Soul.palette
    var open by remember { mutableStateOf(false) }
    Box {
        SoulChip("$label：${configValueLabel(opt)}", selected = false, onClick = { open = true }, enabled = enabled, modifier = modifier)
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            choicesOf(opt).groupBy { it.group }.forEach { (group, list) ->
                if (group != null) {
                    DropdownMenuItem(text = { Text(group, style = Soul.type.micro.copy(color = p.accentPrimary)) }, onClick = {}, enabled = false)
                }
                list.forEach { c ->
                    val selected = c.value == opt.current
                    DropdownMenuItem(
                        text = {
                            Column {
                                Text(c.name, style = Soul.type.body.copy(fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal))
                                c.description?.let { Text(it, style = Soul.type.micro) }
                            }
                        },
                        onClick = {
                            open = false
                            if (!selected) onSet(opt.id, c.value)
                        },
                        leadingIcon = if (selected) {
                            { Text("✓", style = Soul.type.body.copy(color = p.accentPrimary)) }
                        } else {
                            null
                        },
                        modifier = Modifier.testTag("remote_choice_${opt.id}_${c.value}"),
                    )
                }
            }
        }
    }
}

// —— 横幅 ——

/**
 * 连接横幅：没连上时常驻（断开、连接中、重连倒计时、Paused、错误原因），给「去设置」。
 * 远程模式下绝不落回本机灵魂（§1.18 H），这里写明白。连上了就不画。
 */
@Composable
private fun ConnectionBanner(status: RemoteStatus?, hasEndpoint: Boolean, onOpenConnect: () -> Unit) {
    val state = status?.state
    val left = retryCountdown(status)
    if (state == RemoteState.CONNECTED) return
    val reason = status?.let { s -> s.errorCode?.let { remoteCodeText(it, s.errorDetail) } }
    val (title, detail, kind) = if (!hasEndpoint) {
        Triple("还没设置电脑地址", "到「设置 → 远程灵魂」填电脑上 soul 的地址，连上后才能对话。", NoticeKind.Warn)
    } else {
        when (state) {
            RemoteState.CONNECTING -> Triple("正在连接电脑……", "", NoticeKind.Info)
            RemoteState.RECONNECTING -> Triple(
                "连接断了，正在重连",
                (if (left != null && left > 0) "${(left + 999) / 1000} 秒后再试一次。" else "正在重试。") + (reason?.let { "上次的原因：$it" } ?: ""),
                NoticeKind.Warn,
            )
            RemoteState.PAUSED -> Triple("连接已暂停", "切到后台时断开了，回到前台会自动重连。", NoticeKind.Info)
            RemoteState.DISCONNECTED, null -> Triple("没连上电脑", reason ?: "还没连上。", if (reason != null) NoticeKind.Error else NoticeKind.Warn)
            RemoteState.CONNECTED -> Triple("已连上", "", NoticeKind.Success)
        }
    }
    NoticeCard(title, detail, kind, Modifier.testTag("remote_conn_banner")) {
        Text("远程模式下不会改用本机灵魂回答；要用本机灵魂，点顶上的「本机灵魂」切回去。", style = Soul.type.micro)
        TextButton(onClick = onOpenConnect, modifier = Modifier.testTag("remote_conn_settings")) { Text("去设置") }
    }
}

/** Reconnecting 时离下一次重试还有多少毫秒（按 retryInMs 在本地每秒倒数）；别的状态为 null。 */
@Composable
private fun retryCountdown(status: RemoteStatus?): Long? {
    val total = status?.takeIf { it.state == RemoteState.RECONNECTING }?.retryInMs?.toLong()
    var left by remember(status) { mutableLongStateOf(total ?: 0L) }
    LaunchedEffect(status) {
        while (total != null && left > 0) {
            delay(1_000)
            left = (left - 1_000).coerceAtLeast(0)
        }
    }
    return total?.let { left }
}

/** stopReason 的中文说明；正常收尾（end_turn）和没有时不出横幅。 */
private fun stopReasonInfo(reason: String?): Pair<String, NoticeKind>? = when (reason) {
    null, "end_turn" -> null
    "max_tokens" -> "回复到了长度上限，后面被截断了" to NoticeKind.Warn
    "max_turn_requests" -> "这一轮的请求次数到了电脑端的上限" to NoticeKind.Warn
    "refusal" -> "对方拒绝回答这一轮" to NoticeKind.Warn
    "cancelled" -> "这一轮已停下" to NoticeKind.Info
    else -> "这一轮结束了（$reason）" to NoticeKind.Info
}

/**
 * 上一轮收尾的横幅（lastEnd）：结果不明 → 「已发出，结果不明，重连后看结果」+ 手动「重发」（不自动重发）；
 * 出错 → 错误码的人话；其余按 stopReason 说明。
 * @param resendBlocked 现在不能重发的原因；null 表示可以。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun TurnEndBanner(end: RemoteTurnEnd, resendBlocked: String?, onResend: () -> Unit, onDismiss: () -> Unit) {
    val error = end.error?.let { remoteCodeText(it.code, it.detail) }
    when {
        end.unconfirmed -> NoticeCard(
            "已发出，结果不明，重连后看结果",
            "这条已经发出去了，但连接断了或超时，不知道电脑收没收到、跑完没有。不会自动重发：重连后先看时间线里有没有结果，再决定要不要重发。" +
                (error?.let { "（$it）" } ?: ""),
            NoticeKind.Warn,
            Modifier.testTag("remote_unconfirmed"),
        ) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Button(onClick = onResend, enabled = resendBlocked == null, modifier = Modifier.testTag("remote_resend")) { Text("重发") }
                TextButton(onClick = onDismiss) { Text("知道了") }
            }
            resendBlocked?.let { Text(it, style = Soul.type.micro) }
        }
        error != null -> NoticeCard("这一轮出错了", error, NoticeKind.Error, Modifier.testTag("remote_turn_end")) {
            TextButton(onClick = onDismiss) { Text("知道了") }
        }
        else -> stopReasonInfo(end.stopReason)?.let { (text, kind) ->
            NoticeCard(text, "", kind, Modifier.testTag("remote_turn_end")) { TextButton(onClick = onDismiss) { Text("知道了") } }
        }
    }
}

// —— 时间线 ——

private fun lastUserText(t: RemoteTimeline): String? = t.items.lastOrNull { it.kind == RemoteItemKind.USER }?.text

private fun emptyHint(connected: Boolean, loaded: Boolean, canLoad: Boolean, resumeOnly: Boolean): String = when {
    loaded && resumeOnly -> "电脑端只接回会话、不回放历史：以前的内容要到电脑上看。在下面说点什么接着聊。"
    loaded -> "这个会话还没有内容，在下面说点什么。"
    !canLoad -> "电脑上的 agent 不能载入会话：只能看这次连接里开的会话。点左上角开个新会话。"
    !connected -> "连上电脑后显示这个会话。"
    else -> "正在载入会话……"
}

/**
 * 时间线列表：按 item.key 稳定渲染；挂着的审批卡、提问卡排在末尾。
 * - 停在底部附近就跟着新内容走，往上翻了就不动（同本机对话页）；
 * - resets 变了（整份重放）、发送、新来一张卡时滚到底；
 * - 新项淡入：store 不保存 inserted，这里按「载入完成后才出现的新 key」处理（等价于 inserted），整份重放时不做。
 */
@Composable
private fun RemoteMessageList(
    tl: RemoteTimeline,
    agentName: String,
    emptyText: String,
    forceScroll: Int,
    permissionCard: @Composable (RemotePermission, (() -> Unit)?) -> Unit,
    elicitationCard: @Composable (RemoteElicitation) -> Unit,
) {
    val p = Soul.palette
    val listState = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val items = tl.items
    val running = tl.inflight != null
    val lastIdx = items.lastIndex
    // 挂着审批或提问的工具调用：高亮
    val waiting = remember(tl.permissions, tl.elicitations) {
        (tl.permissions.mapNotNull { it.toolKey } + tl.elicitations.mapNotNull { it.toolKey }).toSet()
    }
    val pending = tl.permissions.size + tl.elicitations.size
    val total = items.size + (if (items.isEmpty()) 1 else 0) + pending + 1
    val atBottom by remember {
        derivedStateOf {
            val info = listState.layoutInfo
            val last = info.visibleItemsInfo.lastOrNull()
            last == null || (last.index >= info.totalItemsCount - 1 && last.offset + last.size <= info.viewportEndOffset + 120)
        }
    }
    var stick by remember { mutableStateOf(true) }
    LaunchedEffect(atBottom, listState.isScrollInProgress) {
        if (listState.isScrollInProgress) stick = atBottom else if (atBottom) stick = true
    }
    LaunchedEffect(total, items.lastOrNull()?.text?.length) { if (stick) listState.scrollToEnd(total) }
    LaunchedEffect(tl.resets, forceScroll) {
        stick = true
        listState.scrollToEnd(total)
    }
    // 新来一张卡：回合在等用户，滚过去
    var seenPending by remember { mutableIntStateOf(pending) }
    LaunchedEffect(pending) {
        if (pending > seenPending) {
            stick = true
            listState.scrollToEnd(total)
        }
        seenPending = pending
    }
    val motion = Soul.motion
    val fadeIn: FiniteAnimationSpec<Float>? = if (tl.loaded && motion != MotionMode.Off) motionTween(motion, 220) else null
    Box(Modifier.fillMaxSize()) {
        LazyColumn(Modifier.fillMaxSize().testTag("remote_chat_list"), state = listState) {
            itemsIndexed(items, key = { _, item -> "i:" + item.key }, contentType = { _, item -> item.kind }) { i, item ->
                RemoteTimelineItem(
                    item = item,
                    agentName = agentName,
                    streaming = running && i == lastIdx && item.kind != RemoteItemKind.TOOL,
                    highlighted = item.kind == RemoteItemKind.TOOL && item.key in waiting,
                    modifier = Modifier.animateItem(fadeInSpec = fadeIn, placementSpec = null, fadeOutSpec = null),
                )
            }
            if (items.isEmpty()) {
                item(key = "empty") {
                    Text(emptyText, style = Soul.type.caption, modifier = Modifier.padding(horizontal = 20.dp, vertical = 24.dp).testTag("remote_empty"))
                }
            }
            items(tl.permissions, key = { "p:" + it.requestKey }) { req ->
                // 有 toolKey 且时间线里有那一项：给「看是哪一步」
                val idx = req.toolKey?.let { k -> items.indexOfFirst { it.key == k } } ?: -1
                val locate: (() -> Unit)? = if (idx >= 0) {
                    { scope.launch { listState.animateScrollToItem(idx) } }
                } else {
                    null
                }
                permissionCard(req, locate)
            }
            items(tl.elicitations, key = { "e:" + it.requestKey }) { e -> elicitationCard(e) }
            item(key = "bottom") { Spacer(Modifier.fillMaxWidth().height(4.dp)) }
        }
        if (!atBottom && total > 1) {
            SoulChip(
                if (pending > 0) "有 $pending 项等你处理" else "回到底部",
                selected = true,
                onClick = {
                    stick = true
                    scope.launch { listState.scrollToEnd(total) }
                },
                accent = if (pending > 0) p.warn else p.accentPrimary,
                modifier = Modifier.align(Alignment.BottomEnd).padding(12.dp).testTag("remote_to_bottom"),
            )
        }
    }
}

/** 滚到最底：先跳到最后一项，再往下滚到头（长消息也能看到结尾）。 */
private suspend fun LazyListState.scrollToEnd(total: Int) {
    if (total <= 0) return
    scrollToItem(total - 1)
    scrollBy(100_000f)
}

/** 还没选会话：提示「打开电脑上的会话」，点了打开会话抽屉。 */
@Composable
private fun NoSessionHint(connected: Boolean, onOpenSessions: () -> Unit, modifier: Modifier = Modifier) {
    Column(
        modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 28.dp).testTag("remote_no_session"),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text("打开电脑上的会话", style = Soul.type.title)
        Text(
            "远程模式下，对话在电脑上的 soul 那边跑，手机只当界面。先选一个电脑上的会话，或者在会话列表里新开一个。" +
                if (connected) "" else "（现在还没连上电脑，连上以后才能列出会话。）",
            style = Soul.type.caption,
        )
        Button(onClick = onOpenSessions, modifier = Modifier.testTag("remote_open_sessions")) { Text("打开电脑上的会话") }
    }
}

// —— 输入区 ——

/**
 * 输入区：只发文字（远程模式下没有附图入口）。在跑时给「停止」。发不了时置灰并写明原因。
 * @param blocked 发不了的原因（没选会话、没连上、在载入）；null 表示可以发。
 */
@Composable
private fun RemoteComposer(
    input: String,
    onInput: (String) -> Unit,
    running: Boolean,
    canSend: Boolean,
    blocked: String?,
    usage: RemoteUsage?,
    onSend: () -> Unit,
    onStop: () -> Unit,
) {
    val p = Soul.palette
    val shape = p.blockShape(15f)
    val pulse by motionPulse(2.4f)
    val ring = if (running) p.accentPrimary.copy(alpha = 0.55f + 0.45f * pulse) else p.hairline
    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 10.dp, vertical = 8.dp)
            .clip(shape)
            .background(p.bgGlassStrong)
            .border(if (running) 1.2.dp else p.borderWidth.dp, ring, shape)
            .padding(horizontal = 6.dp, vertical = 4.dp),
    ) {
        blocked?.let {
            Text(it, style = Soul.type.micro.copy(color = p.warn), modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp).testTag("remote_send_blocked"))
        }
        TextField(
            value = input,
            onValueChange = onInput,
            modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).testTag("remote_input"),
            placeholder = {
                Text(if (running) "这一轮还在电脑上跑……" else "发给电脑上的灵魂（只发文字）", style = Soul.type.body.copy(color = p.textMuted))
            },
            textStyle = Soul.type.body,
            maxLines = 8,
            colors = TextFieldDefaults.colors(
                focusedContainerColor = Color.Transparent,
                unfocusedContainerColor = Color.Transparent,
                disabledContainerColor = Color.Transparent,
                focusedIndicatorColor = Color.Transparent,
                unfocusedIndicatorColor = Color.Transparent,
                cursorColor = p.accentPrimary,
            ),
        )
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            Box(Modifier.weight(1f).padding(start = 10.dp)) { usage?.let { RemoteUsageLine(it) } }
            if (running) {
                TextButton(onClick = onStop, modifier = Modifier.testTag("remote_stop")) { Text("停止", color = p.err) }
            }
            Button(onClick = onSend, enabled = canSend, modifier = Modifier.testTag("remote_send")) { Text("发送") }
        }
    }
}

/** 这个进程里发过的 requestId → 原文，「重发」用（状态中心不记原文）。只留最近 32 条。 */
private object RemoteSentTexts {
    private const val KEEP = 32
    private val map = LinkedHashMap<String, String>()

    @Synchronized
    fun put(requestId: String, text: String) {
        map[requestId] = text
        while (map.size > KEEP) map.remove(map.keys.first())
    }

    @Synchronized
    fun get(requestId: String): String? = map[requestId]
}
