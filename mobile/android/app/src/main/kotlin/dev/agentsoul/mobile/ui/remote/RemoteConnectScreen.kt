package dev.agentsoul.mobile.ui.remote

import android.os.SystemClock
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.agentsoul.mobile.BuildConfig
import dev.agentsoul.mobile.core.RemoteInfo
import dev.agentsoul.mobile.core.RemoteProtection
import dev.agentsoul.mobile.core.RemoteState
import dev.agentsoul.mobile.core.RemoteStatus
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.Dot
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.components.SoulIcons
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.desktop.DesktopLinkState
import dev.agentsoul.mobile.ui.desktop.LinkStatus
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** 「还没配对 / 要重新配对」两种报错的人话开头：store.error 只给人话，靠它认出来给「去配对」入口。 */
private val PAIRING_TEXTS = listOf(remoteCodeText("LINK_NOT_PAIRED", null), remoteCodeText("LINK_UNPAIRED", null))

/**
 * 设置 → 连接 → 远程灵魂（UI-CONTRACT §1.18 A）：填电脑上 soul 的 ACP 地址，连上、断开，看连接状态和对方能力。
 * - 保护等级徽章常驻（明文 / 公共证书 / 已钉证书）；
 * - 凭证默认用「连接电脑」配对换来的设备凭证，还没配对时给 [onOpenPairing] 入口；
 * - 连上以后调 [onConnected]（在主线程上）。
 * 这页只管连接本身；对话页用不用远程灵魂，由对话页顶上的 [SoulModeSwitch] 显式切换。
 */
@Composable
fun RemoteConnectScreen(onConnected: () -> Unit = {}, onOpenPairing: () -> Unit = {}) {
    val ctx = LocalContext.current
    val store = remember(ctx) { RemoteSoulStore.get(ctx) }
    val st by store.state.collectAsStateWithLifecycle()
    val err by store.error.collectAsStateWithLifecycle()
    val remoteMode by store.prefs.remoteMode.collectAsStateWithLifecycle()
    val link by DesktopLinkState.status.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    LaunchedEffect(store) { store.refreshStatus() }

    // 表单初值：上次连上时记下的参数（不含凭证）
    val saved = remember(store) { store.prefs.endpoint }
    var url by rememberSaveable { mutableStateOf(saved?.url.orEmpty()) }
    var pin by rememberSaveable { mutableStateOf(saved?.pin.orEmpty()) }
    var header by rememberSaveable { mutableStateOf(saved?.header ?: RemoteEndpoint.DEFAULT_AUTH_HEADER) }
    var prefix by rememberSaveable { mutableStateOf(saved?.prefix ?: RemoteEndpoint.DEFAULT_AUTH_PREFIX) }
    var source by rememberSaveable {
        // 「不带凭证」只给 debug 构建；release 里读到它就退回配对凭证
        mutableStateOf(saved?.source?.takeIf { it != RemoteEndpoint.AUTH_SOURCE_NONE || BuildConfig.DEBUG } ?: RemoteEndpoint.AUTH_SOURCE_DEVICE)
    }
    var advanced by rememberSaveable {
        mutableStateOf(
            saved != null && (!saved.pin.isNullOrBlank() || saved.header != RemoteEndpoint.DEFAULT_AUTH_HEADER || saved.prefix != RemoteEndpoint.DEFAULT_AUTH_PREFIX || saved.source != RemoteEndpoint.AUTH_SOURCE_DEVICE),
        )
    }
    // 专用凭证的明文：不进可保存的界面状态，存完立刻清空，不回显
    var token by remember { mutableStateOf("") }
    var connecting by remember { mutableStateOf(false) }
    // 引擎记得上次连上的地址（config/link.json）；App 这边没记时拿来填
    val engineUrl = st.status?.url
    LaunchedEffect(engineUrl) { if (url.isBlank() && engineUrl != null) url = engineUrl }

    val p = Soul.palette
    val status = st.status
    val state = status?.state
    val code = status?.errorCode
    val connected = state == RemoteState.CONNECTED
    val retryLeft = rememberRetryLeft(status)
    val problem = urlProblem(url)
    val protection = status?.protection ?: guessProtection(url, pin)
    val pairingFailed = code == "LINK_NOT_PAIRED" || code == "LINK_UNPAIRED" || err?.let { e -> PAIRING_TEXTS.any { e.startsWith(it) } } == true
    val unpaired = source == RemoteEndpoint.AUTH_SOURCE_DEVICE && link !is LinkStatus.Paired

    val doConnect: () -> Unit = {
        store.dismissError()
        connecting = true
        val ep = RemoteEndpoint(
            url = url.trim(),
            pin = pin.trim().ifEmpty { null },
            header = header.trim().ifEmpty { RemoteEndpoint.DEFAULT_AUTH_HEADER },
            // 前缀不去空格：「Bearer 」末尾的空格是有意的
            prefix = prefix,
            source = source,
        )
        // 回调在 IO 线程上，回到主线程再碰界面和导航
        store.connect(ep) { ok ->
            scope.launch {
                connecting = false
                if (ok) onConnected() else store.refreshStatus()
            }
        }
    }

    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(SoulSpacing.l).testTag("remote_connect_page"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.gutter),
    ) {
        // —— 状态 ——
        SoulCard(Modifier.fillMaxWidth(), accentBar = remoteStateColor(state, code != null)) {
            CardTitle("状态") { ProtectionBadge(protection) }
            Text(
                "状态：" + remoteStateText(state, retryLeft),
                style = Soul.type.body.copy(color = remoteStateColor(state, code != null)),
                modifier = Modifier.testTag("remote_status"),
            )
            if (protection == RemoteProtection.PLAINTEXT) {
                Text("局域网明文传输，只在自己信得过的网络里用。", style = Soul.type.caption.copy(color = p.warn), modifier = Modifier.testTag("remote_plaintext"))
            }
            if (connected) {
                (st.desktopName ?: status.agentName)?.let { name ->
                    Text(
                        "已连到「$name」" + ((st.info?.agentVersion ?: status.agentVersion)?.let { " · 版本 $it" } ?: ""),
                        style = Soul.type.body,
                        modifier = Modifier.testTag("remote_connected_to"),
                    )
                }
            }
            status?.url?.let { Text("地址：$it", style = Soul.type.caption) }
            status?.lastOkAt?.let { Text("最近一次连上：$it", style = Soul.type.caption) }
            code?.let {
                Text(remoteCodeText(it, status.errorDetail), style = Soul.type.caption.copy(color = p.err), modifier = Modifier.testTag("remote_status_error"))
            }
            if (pairingFailed || unpaired) PairingEntry(failed = pairingFailed, link = link, onOpen = onOpenPairing)
            Text(
                if (remoteMode) "对话页现在用的是远程灵魂；到对话页顶上点「本机灵魂」切回，切回不会断开这条连接。"
                else "对话页现在用的是本机灵魂：到对话页顶上点「远程灵魂」才会用这条连接。",
                style = Soul.type.caption,
            )
        }

        // —— 地址和鉴权 ——
        SoulCard(Modifier.fillMaxWidth()) {
            CardTitle("电脑上的 soul")
            OutlinedTextField(
                value = url,
                onValueChange = { url = it.trim() },
                label = { Text("地址") },
                placeholder = { Text("ws://局域网IP:端口/api/acp/ws") },
                singleLine = true,
                isError = problem != null,
                supportingText = { Text(problem ?: urlHint(url, pin)) },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                modifier = Modifier.fillMaxWidth().testTag("remote_url"),
            )
            Row(
                Modifier.fillMaxWidth().heightIn(min = 44.dp).clickable { advanced = !advanced }.testTag("remote_advanced"),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("高级：证书指纹、鉴权、定时同步", style = Soul.type.body.copy(fontWeight = FontWeight.Medium), modifier = Modifier.weight(1f))
                Icon(if (advanced) SoulIcons.ChevronDown else SoulIcons.ChevronRight, contentDescription = if (advanced) "收起高级设置" else "展开高级设置", tint = p.textMuted)
            }
            if (advanced) {
                AdvancedFields(
                    pin = pin,
                    onPin = { pin = it.trim() },
                    header = header,
                    onHeader = { header = it.trim() },
                    prefix = prefix,
                    onPrefix = { prefix = it },
                    source = source,
                    onSource = { source = it },
                    token = token,
                    onToken = { token = it },
                    onSaveToken = {
                        val t = token.trim()
                        token = ""
                        store.setToken(t) { Toasts.show("专用凭证已存（不回显）") }
                    },
                    onClearToken = { store.setToken(null) { Toasts.show("专用凭证已清掉") } },
                )
                // 定时同步间隔（FFI 20 §1.20 E）
                RemoteSyncIntervalRow()
            }
            Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalAlignment = Alignment.CenterVertically) {
                Button(
                    onClick = doConnect,
                    enabled = !connecting && url.isNotBlank() && problem == null,
                    modifier = Modifier.testTag("remote_connect"),
                ) { Text(if (connecting) "连接中…" else if (connected) "重新连接" else "连接") }
                OutlinedButton(
                    onClick = { store.disconnect() },
                    // 连着、在连、在重连、暂停都能断开（断开也停掉自动重连）
                    enabled = state != null && state != RemoteState.DISCONNECTED,
                    modifier = Modifier.testTag("remote_disconnect"),
                ) { Text("断开") }
            }
            err?.let {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(it, style = Soul.type.caption.copy(color = p.err), modifier = Modifier.weight(1f).testTag("remote_error"))
                    TextButton(onClick = { store.dismissError() }) { Text("知道了") }
                }
            }
        }

        // —— 对方是谁、能做什么（握手结果，断开后保留上一次的）——
        st.info?.let { RemoteInfoCard(it, st.desktopName, connected) }

        SoulCard(Modifier.fillMaxWidth()) {
            CardTitle("远程灵魂是什么")
            Text("手机只当界面，经 ACP 连电脑上的 soul：灵魂、模型、费用、工具都在电脑那边，手机的供应商设置不参与。", style = Soul.type.caption)
            Text("和本机灵魂分开：在对话页顶上显式切换。电脑离线时只显示断开和重连，不会改由本机灵魂回答。", style = Soul.type.caption)
            Text("凭证默认用「连接电脑」配对换来的设备凭证，不用另外配对；凭证只放在连接请求的头里，绝不进地址。", style = Soul.type.caption)
            Text("切到后台超过 30 秒会断开，回到前台自动重连；电脑上在跑的回合不受影响。", style = Soul.type.caption)
        }
    }
}

/** 「高级」：证书指纹、鉴权头名、前缀、凭证来源（§1.18 A 的 pin 和 RemoteAuth）。 */
@Composable
private fun AdvancedFields(
    pin: String,
    onPin: (String) -> Unit,
    header: String,
    onHeader: (String) -> Unit,
    prefix: String,
    onPrefix: (String) -> Unit,
    source: String,
    onSource: (String) -> Unit,
    token: String,
    onToken: (String) -> Unit,
    onSaveToken: () -> Unit,
    onClearToken: () -> Unit,
) {
    val p = Soul.palette
    Column(verticalArrangement = Arrangement.spacedBy(SoulSpacing.s), modifier = Modifier.testTag("remote_advanced_fields")) {
        OutlinedTextField(
            value = pin,
            onValueChange = onPin,
            label = { Text("证书指纹 pin（可不填）") },
            placeholder = { Text("sha256/…") },
            singleLine = true,
            supportingText = {
                Text("自签证书必须填：服务器证书公钥（SPKI）的 SHA-256，base64，可带 sha256/ 前缀；填了就只认这个公钥。Cloudflare Tunnel、Tailscale 这类隧道用公共证书、还会定期换，不用填。ws:// 不填。")
            },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii),
            modifier = Modifier.fillMaxWidth().testTag("remote_pin"),
        )
        OutlinedTextField(
            value = header,
            onValueChange = onHeader,
            label = { Text("鉴权头名") },
            placeholder = { Text(RemoteEndpoint.DEFAULT_AUTH_HEADER) },
            singleLine = true,
            supportingText = { Text("凭证放在连接请求的这个头里。不能是 Host、Origin、Connection、Upgrade、Content-Length，也不能以 Sec-WebSocket- 开头；空着用 ${RemoteEndpoint.DEFAULT_AUTH_HEADER}。") },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii),
            modifier = Modifier.fillMaxWidth().testTag("remote_auth_header"),
        )
        OutlinedTextField(
            value = prefix,
            onValueChange = onPrefix,
            label = { Text("前缀（可不填）") },
            placeholder = { Text("比如 Bearer 加一个空格") },
            singleLine = true,
            supportingText = { Text("放在凭证前面，最多 32 个字符，只能是英文字母、数字、符号和空格。") },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii),
            modifier = Modifier.fillMaxWidth().testTag("remote_auth_prefix"),
        )
        Text("凭证从哪来", style = Soul.type.caption.copy(color = p.textPrimary, fontWeight = FontWeight.Medium))
        Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
            SoulChip("配对凭证", selected = source == RemoteEndpoint.AUTH_SOURCE_DEVICE, onClick = { onSource(RemoteEndpoint.AUTH_SOURCE_DEVICE) }, modifier = Modifier.testTag("remote_source_device"))
            SoulChip("专用凭证", selected = source == RemoteEndpoint.AUTH_SOURCE_ACP, onClick = { onSource(RemoteEndpoint.AUTH_SOURCE_ACP) }, modifier = Modifier.testTag("remote_source_acp"))
            if (BuildConfig.DEBUG) {
                SoulChip("不带", selected = source == RemoteEndpoint.AUTH_SOURCE_NONE, onClick = { onSource(RemoteEndpoint.AUTH_SOURCE_NONE) }, accent = p.warn, modifier = Modifier.testTag("remote_source_none"))
            }
        }
        Text(
            when (source) {
                RemoteEndpoint.AUTH_SOURCE_ACP -> "专用凭证：电脑端 ACP 适配器单独给的凭证，存在这台手机的 Keystore 里。"
                RemoteEndpoint.AUTH_SOURCE_NONE -> "不带凭证：只在调试版里有，连本机测试用的 agent。"
                else -> "配对凭证（默认）：「连接电脑」配对时换来的设备凭证，和局域网手机通道同一份。"
            },
            style = Soul.type.caption,
        )
        if (source == RemoteEndpoint.AUTH_SOURCE_ACP) {
            OutlinedTextField(
                value = token,
                onValueChange = onToken,
                label = { Text("专用凭证") },
                placeholder = { Text("粘贴电脑端给的凭证") },
                singleLine = true,
                visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                supportingText = { Text("明文只经过这一次，存进 Keystore 加密；存过的不回显，重新存会覆盖。") },
                modifier = Modifier.fillMaxWidth().testTag("remote_token"),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m), verticalAlignment = Alignment.CenterVertically) {
                Button(onClick = onSaveToken, enabled = token.isNotBlank(), modifier = Modifier.testTag("remote_token_save")) { Text("存凭证") }
                TextButton(onClick = onClearToken, modifier = Modifier.testTag("remote_token_clear")) { Text("清掉已存的") }
            }
        }
    }
}

/** 握手结果：电脑名、版本、对方声明的能力，以及缺能力时的降级说明（§1.18 A、H）。 */
@Composable
private fun RemoteInfoCard(info: RemoteInfo, desktopName: String?, connected: Boolean) {
    val p = Soul.palette
    SoulCard(Modifier.fillMaxWidth().testTag("remote_info"), accentBar = if (connected) p.ok else p.textMuted) {
        CardTitle(if (connected) "对方" else "对方（上次连上时）")
        Text(desktopName ?: info.agentName, style = Soul.type.body.copy(fontWeight = FontWeight.Bold), modifier = Modifier.testTag("remote_desktop_name"))
        Text(
            "版本 ${info.agentVersion} · ACP 协议 v${info.protocolVersion}" + (if (desktopName != null && desktopName != info.agentName) " · ${info.agentName}" else ""),
            style = Soul.type.caption,
        )
        CapabilityRow(info.loadSession, "能载入历史", "不能载入历史", "remote_cap_load")
        CapabilityRow(info.listSessions, "能列出电脑上的会话", "不能列出会话", "remote_cap_list")
        CapabilityRow(info.resume, "能接回会话", "不能接回会话", "remote_cap_resume")
        CapabilityRow(info.ext != null, info.ext?.let { "有 soul 扩展（第 ${it.version} 版）" } ?: "", "没有 soul 扩展", "remote_cap_ext")
        val notes = buildList {
            if (info.ext == null) add("对方不是新版 soul（第三方 agent 或旧版电脑端）：不显示扩展功能；断线后要整份重新载入；手动重发前会先提示可能重复发送。")
            if (!info.loadSession && info.resume) add("对方只能接回会话、不回放历史：断线期间的内容要到电脑上看。")
            if (!info.loadSession && !info.resume) add("对方既不能载入历史也不能接回：只能看这次连接里新开的会话。")
            if (!info.listSessions) add("对方不能列出会话：会话列表里看不到电脑上已有的会话，但可以新建。")
        }
        if (notes.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs), modifier = Modifier.testTag("remote_degrade")) {
                notes.forEach { Text(it, style = Soul.type.caption.copy(color = p.warn)) }
            }
        }
    }
}

@Composable
private fun CapabilityRow(on: Boolean, yes: String, no: String, tag: String) {
    val p = Soul.palette
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s), modifier = Modifier.testTag(tag)) {
        Dot(if (on) p.ok else p.textMuted, size = 7.dp)
        Text(if (on) yes else no, style = Soul.type.caption.copy(color = if (on) p.textPrimary else p.textMuted))
    }
}

/** 远程灵魂要用「连接电脑」配对换来的凭证：还没配对、配对失效、或者连接报了没配对时，给去配对的入口。 */
@Composable
private fun PairingEntry(failed: Boolean, link: LinkStatus, onOpen: () -> Unit) {
    val p = Soul.palette
    Column(verticalArrangement = Arrangement.spacedBy(SoulSpacing.xs), modifier = Modifier.testTag("remote_pairing")) {
        Text(
            when {
                link is LinkStatus.NeedsRepair -> "和电脑的配对失效了：先到「连接电脑」重新配对，再回来连。"
                failed -> "要先到「连接电脑」和电脑配对：远程灵魂用配对换来的凭证，自己不再配对。"
                else -> "这台手机还没和电脑配对。用配对凭证连之前，先到「连接电脑」配对。"
            },
            style = Soul.type.caption.copy(color = p.warn),
        )
        OutlinedButton(onClick = onOpen, modifier = Modifier.testTag("remote_open_pairing")) { Text("去配对") }
    }
}

/** 保护等级徽章（§1.18 A：常驻标清楚）。没有地址时写「还没有地址」。 */
@Composable
private fun ProtectionBadge(protection: RemoteProtection?) {
    val p = Soul.palette
    val (label, color) = when (protection) {
        RemoteProtection.PLAINTEXT -> "局域网明文" to p.warn
        RemoteProtection.PUBLIC_CA -> "公共证书" to p.ok
        RemoteProtection.PINNED -> "已钉证书" to p.ok
        null -> "还没有地址" to p.textMuted
    }
    SemanticBadge(label, color, Modifier.testTag("remote_protection"))
}

@Composable
private fun remoteStateColor(state: RemoteState?, hasError: Boolean): Color {
    val p = Soul.palette
    return when (state) {
        RemoteState.CONNECTED -> p.ok
        RemoteState.CONNECTING, RemoteState.RECONNECTING -> p.warn
        RemoteState.PAUSED -> p.textMuted
        RemoteState.DISCONNECTED, null -> if (hasError) p.err else p.textMuted
    }
}

private fun remoteStateText(state: RemoteState?, retryLeft: Long?): String = when (state) {
    null, RemoteState.DISCONNECTED -> "未连接"
    RemoteState.CONNECTING -> "连接中…"
    RemoteState.CONNECTED -> "已连上"
    RemoteState.RECONNECTING -> "断线了，" + when {
        retryLeft == null -> "正在重连…"
        retryLeft > 0 -> "$retryLeft 秒后重试"
        else -> "正在重试…"
    }
    RemoteState.PAUSED -> "已暂停：切到后台时断开了，回到前台会自动重连"
}

/**
 * Reconnecting 时「还有几秒重试」：retryInMs 是引擎推状态那一刻的值，这里按单调时钟往下数。
 * 不在重连时返回 null。
 */
@Composable
private fun rememberRetryLeft(status: RemoteStatus?): Long? {
    val s = status
    val retryMs = if (s != null && s.state == RemoteState.RECONNECTING) s.retryInMs?.toLong() else null
    var left by remember(s) { mutableStateOf(retryMs?.let { ceilSeconds(it) }) }
    LaunchedEffect(s) {
        val ms = retryMs ?: return@LaunchedEffect
        val deadline = SystemClock.elapsedRealtime() + ms
        while (true) {
            val rest = (deadline - SystemClock.elapsedRealtime()).coerceAtLeast(0L)
            left = ceilSeconds(rest)
            if (rest == 0L) break
            delay(250)
        }
    }
    return left
}

private fun ceilSeconds(ms: Long): Long = (ms + 999) / 1000

/** 按填的地址推保护等级（还没连过、或者正在改地址时用）。 */
private fun guessProtection(url: String, pin: String): RemoteProtection? {
    val u = url.trim().lowercase()
    return when {
        u.startsWith("ws://") -> RemoteProtection.PLAINTEXT
        u.startsWith("wss://") -> if (pin.isNotBlank()) RemoteProtection.PINNED else RemoteProtection.PUBLIC_CA
        else -> null
    }
}

private fun urlHint(url: String, pin: String): String = when (guessProtection(url, pin)) {
    RemoteProtection.PLAINTEXT -> "局域网明文（ws://）：只收局域网 IP，只在自己信得过的网络里用" + if (pin.isNotBlank()) "；ws:// 不用证书指纹，到「高级」里清掉" else ""
    RemoteProtection.PUBLIC_CA -> "加密（wss://），按公共证书校验；自签证书要到「高级」里填证书指纹"
    RemoteProtection.PINNED -> "加密（wss://），只认「高级」里填的证书指纹"
    null -> "局域网写 ws://局域网IP:端口/api/acp/ws；隧道写 wss://主机名/api/acp/ws"
}

/** 只做格式上的粗查（局域网 IP、pin 这些由引擎校验，报错再翻成人话）。 */
private fun urlProblem(url: String): String? {
    val u = url.trim()
    if (u.isEmpty()) return null
    val lower = u.lowercase()
    return when {
        lower.startsWith("http://") || lower.startsWith("https://") -> "这一期只支持 ws:// 和 wss://，不支持 http(s)://"
        !lower.startsWith("ws://") && !lower.startsWith("wss://") -> "要以 ws:// 或 wss:// 开头"
        u.contains('?') || u.contains('#') -> "地址里不能带问号参数或 # 片段"
        u.substringAfter("://").substringBefore('/').contains('@') -> "地址里不能带用户名密码：凭证走鉴权头，不进地址"
        else -> null
    }
}
