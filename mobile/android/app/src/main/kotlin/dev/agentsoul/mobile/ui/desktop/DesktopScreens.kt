package dev.agentsoul.mobile.ui.desktop

import android.app.Application
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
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
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.ui.components.CardTitle
import dev.agentsoul.mobile.ui.components.SemanticBadge
import dev.agentsoul.mobile.ui.components.SoulCard
import dev.agentsoul.mobile.ui.components.SoulChip
import dev.agentsoul.mobile.ui.components.Toasts
import dev.agentsoul.mobile.ui.theme.Soul
import dev.agentsoul.mobile.ui.theme.SoulSpacing
import dev.agentsoul.mobile.ui.theme.mix
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class DesktopLinkVm(app: Application) : AndroidViewModel(app) {
    val status: StateFlow<LinkStatus> = DesktopLinkState.status
    val triState: StateFlow<ConnectionTriState> = DesktopLinkState.triState
    val federatedEnabled: StateFlow<Boolean> = DesktopLinkState.federatedEnabled
    val autoSync: StateFlow<dev.agentsoul.mobile.engine.AutoSyncSnapshot> = dev.agentsoul.mobile.engine.AutoSyncState.snapshot
    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy.asStateFlow()
    private val _error = MutableStateFlow<String?>(null)
    val error: StateFlow<String?> = _error.asStateFlow()
    private val _messages = MutableStateFlow<List<DesktopMsg>>(emptyList())
    val messages: StateFlow<List<DesktopMsg>> = _messages.asStateFlow()
    private val _hint = MutableStateFlow<String?>(null)
    /** 电脑上没有会话之类的说明（来自 LinkRecent.hint）。 */
    val hint: StateFlow<String?> = _hint.asStateFlow()
    private val _errorField = MutableStateFlow<String?>(null)
    /** 出错的输入项（address / code），用来标红对应输入框。 */
    val errorField: StateFlow<String?> = _errorField.asStateFlow()
    private val _hasMore = MutableStateFlow(false)
    val hasMore: StateFlow<Boolean> = _hasMore.asStateFlow()
    private val _pullTrouble = MutableStateFlow<String?>(null)
    /** 自动拉新消息没成功时的一句说明：只在页面上挂一行，不弹提示；下次拉成功就清掉。 */
    val pullTrouble: StateFlow<String?> = _pullTrouble.asStateFlow()

    /** 列表里是电脑上哪个会话的消息；电脑换了会话就整页重读，不把两个会话混在一起。 */
    @Volatile
    private var session: String? = null

    /** 上一拍自动拉取还没回来。 */
    @Volatile
    private var pulling = false

    /** 自动拉取出错后的等待时间（毫秒），成功就回到 4 秒。 */
    private var backoff = PULL_EVERY_MS

    private fun run(block: suspend (DesktopLinkApi) -> Unit) {
        viewModelScope.launch(Dispatchers.IO) {
            _busy.value = true
            try {
                block(DesktopLinkState.api)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                _error.value = e.message ?: e.javaClass.simpleName
                _errorField.value = (e as? DesktopLinkException)?.field
                // 凭证失效之类：状态可能变了，重读一次本地状态（不联网）
                runCatching { DesktopLinkState.publish(DesktopLinkState.api.status()) }
            } finally {
                _busy.value = false
            }
        }
    }

    fun dismissError() {
        _error.value = null
        _errorField.value = null
    }

    fun refresh() = run { api ->
        DesktopLinkState.publish(api.status())
        runCatching { DesktopLinkState.publishFederated(api.federatedRecallEnabled()) }
        runCatching { DesktopLinkState.publishTriState(api.probeTriState()) }
    }

    fun pair(mode: LinkMode, address: String, code: String) = run { api ->
        _error.value = null
        val s = api.pair(mode, address, code.trim())
        DesktopLinkState.publish(s)
        if (s is LinkStatus.Paired) {
            runCatching { DesktopLinkState.publishTriState(api.probeTriState()) }
            // 配对成功后默认按「以电脑为主」开启联邦召回与上行同步
            runCatching { DesktopLinkState.publishFederated(api.setFederatedRecallEnabled(true)) }
            runCatching {
                dev.agentsoul.mobile.ui.memsync.MemorySyncState.api.setMode(dev.agentsoul.mobile.ui.memsync.SyncMode.PUSH)
            }
            Toasts.show("已和电脑配对，已开启电脑主库联邦记忆与增量上行同步")
        }
    }

    /** 粘贴或扫码解析 PC 端生成的 qrPayload JSON 并一键完成配对 + 开启电脑主库同步。 */
    fun importAndPairQr(rawPayload: String, onParsed: (LinkMode, String, String) -> Unit = { _, _, _ -> }) = run { api ->
        _error.value = null
        val qr = api.parsePairingQr(rawPayload)
        val (targetMode, targetAddr) = when {
            qr.lanAddress != null -> LinkMode.LAN to qr.lanAddress
            qr.remoteUrl != null -> LinkMode.REMOTE to qr.remoteUrl
            else -> throw DesktopLinkException("二维码中未包含可用的局域网或公网隧道地址")
        }
        onParsed(targetMode, targetAddr, qr.code)
        val s = api.pair(targetMode, targetAddr, qr.code)
        DesktopLinkState.publish(s)
        if (s is LinkStatus.Paired) {
            runCatching { DesktopLinkState.publishFederated(api.setFederatedRecallEnabled(true)) }
            runCatching {
                dev.agentsoul.mobile.ui.memsync.MemorySyncState.api.setMode(dev.agentsoul.mobile.ui.memsync.SyncMode.PUSH)
            }
            runCatching { DesktopLinkState.publishTriState(api.probeTriState()) }
            Toasts.show("QR 一键配对成功（${qr.syncRole}），已开启定时上行同步")
        }
    }

    fun toggleFederated(enabled: Boolean) = run { api ->
        val next = api.setFederatedRecallEnabled(enabled)
        DesktopLinkState.publishFederated(next)
        Toasts.show(if (next) "已开启：联网时直查电脑主库记忆" else "已关闭：仅使用手机本机记忆")
    }

    fun triggerAutoPushNow() = run {
        val app = getApplication<dev.agentsoul.mobile.AgentSoulApp>()
        val rep = dev.agentsoul.mobile.engine.AutoSyncState.runOnce(app)
        val msg = when (rep?.status) {
            "pushed" -> "已上行 ${rep.pushed} 条新记忆到电脑主库"
            "no_changes" -> "手机暂无新增记忆，与电脑主库已对齐"
            "epoch_changed" -> "电脑端检测到账本纪元变更，已安全暂停，请在电脑 /pairing 页重置纪元"
            "desktop_disabled" -> "电脑端未开启接收手机推送（请在电脑 /pairing 选 push 或 both）"
            else -> "当前离线或未连接电脑，手机继续独立运行"
        }
        Toasts.show(msg, ok = rep?.status == "pushed" || rep?.status == "no_changes")
    }

    fun unpair() = run { api ->
        api.unpair()
        DesktopLinkState.publish(LinkStatus.Unpaired)
        _messages.value = emptyList()
        // 远程灵魂复用这份配对凭证（UI-CONTRACT §1.18 H）：App 这边也忘掉远程地址、切回本机
        dev.agentsoul.mobile.ui.remote.RemoteSoulStore.get(getApplication()).forget()
        // 电脑端那台设备的记录不会自动撤销（UI-CONTRACT §1.13）
        Toasts.show("已取消配对。也可以在电脑上 设置 → 手机配对 里撤销这台手机")
    }

    /** 测试连接（访问一次电脑端 /api/status）。 */
    fun check() = run { api ->
        val msg = api.check()
        Toasts.show(msg, ok = msg.startsWith("连接正常"))
        DesktopLinkState.publish(api.status())
    }

    /** 读最近一页，整页换掉（进页面、点刷新时）。在前台时另有 [autoPull] 只取增量。 */
    fun loadRecent() = run { api -> replaceWith(api.recent(null, null, 50)) }

    private fun replaceWith(page: DesktopPage) {
        session = page.session
        _messages.value = page.items
        _hasMore.value = page.hasMore
        _hint.value = page.hint ?: if (page.session == null) "电脑上还没有会话" else null
    }

    /** 把新取到的并到列表末尾：按 seq 去重、排好，已有的不动（列表不闪）。 */
    private fun mergeTail(items: List<DesktopMsg>) {
        if (items.isEmpty()) return
        _messages.update { cur ->
            val seen = cur.mapTo(HashSet()) { it.seq }
            val add = items.filter { it.seq !in seen }
            if (add.isEmpty()) cur else (cur + add).sortedBy { it.seq }
        }
    }

    /** 往上翻一页。 */
    fun loadEarlier() = run { api ->
        val first = _messages.value.firstOrNull()?.seq ?: return@run
        val page = api.recent(null, first, 50)
        _messages.update { cur -> page.items + cur.filter { m -> page.items.none { it.seq == m.seq } } }
        _hasMore.value = page.hasMore
    }

    /**
     * 前台自动拉新消息（F35）。节奏照电脑端给手机浏览器用的 phone.html：每 4 秒按「最后一条之后」取一次增量；
     * 出错按 1.6 倍退避，最长 20 秒一次，只在 [pullTrouble] 里挂一句，不弹提示；电脑不认这台手机了就不再联网拉。
     * 由界面在页面处于前台（RESUMED）时调用；退到后台、离开页面时协程被取消，循环随之结束，不用常驻服务。
     * [immediate]：从后台回来时先拉一次（同 phone.html 页面重新可见时）。
     */
    suspend fun autoPull(immediate: Boolean) {
        var wait = if (immediate) 0L else PULL_EVERY_MS
        while (true) {
            delay(wait)
            wait = pullOnce()
        }
    }

    /** 拉一拍，返回下一拍等多久。正在发送、刷新、翻页，或者上一拍还没回来，就跳过这一拍。 */
    private suspend fun pullOnce(): Long {
        if (_busy.value || pulling) return PULL_EVERY_MS
        pulling = true
        try {
            withContext(Dispatchers.IO) {
                val api = DesktopLinkState.api
                // 先看本地记下的状态（不联网）：没配对、或者电脑已经不认这台手机了，就不拉
                when (api.status()) {
                    is LinkStatus.Paired -> Unit
                    is LinkStatus.NeedsRepair -> {
                        _pullTrouble.value = "电脑那边不认这台手机了，自动刷新已停。请到「设置 → 连接电脑」重新配对。"
                        return@withContext
                    }
                    LinkStatus.Unpaired -> {
                        _pullTrouble.value = null
                        return@withContext
                    }
                }
                val last = _messages.value.lastOrNull()?.seq
                if (last == null) {
                    // 列表还是空的（电脑上原来没有会话，或者进页面时没读到）：取最近一页
                    replaceWith(api.recent(null, null, 50))
                } else {
                    val page = api.recent(last, null, 50)
                    if (session != null && page.session != session) {
                        replaceWith(api.recent(null, null, 50))
                    } else {
                        session = page.session
                        mergeTail(page.items)
                    }
                }
                _pullTrouble.value = null
                backoff = PULL_EVERY_MS
            }
            return backoff
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            _pullTrouble.value = "自动刷新没成功：${e.message ?: e.javaClass.simpleName}。会隔一会儿自己再试，也可以点「刷新」。"
            backoff = minOf((backoff * 1.6).toLong(), PULL_MAX_MS)
            return backoff
        } finally {
            pulling = false
        }
    }

    /**
     * 发一条。结果不明（发出去了、没收到回音）时**不自动重发**：原文还回输入框并写明「先刷新看看发出去没有」。
     * 明确没发出去的也还回输入框。
     */
    fun send(text: String, onFail: (String) -> Unit) = run { api ->
        val r = try {
            api.send(text)
        } catch (e: CancellationException) {
            throw e
        } catch (e: DesktopLinkException) {
            onFail(text)
            if (e.uncertain) throw DesktopLinkException("这条发出去后没收到回音，可能已经到了电脑上。没有自动重发；先点「刷新」看看，再决定要不要重发。", uncertain = true)
            throw e
        } catch (e: Exception) {
            onFail(text)
            throw e
        }
        when {
            !r.stored -> {
                onFail(text)
                throw DesktopLinkException("电脑没有存下这条" + (r.hint?.let { "：$it" } ?: ""))
            }
            !r.turned -> Toasts.show("已存到电脑上的会话，但这次不会有回复" + (r.hint?.let { "：$it" } ?: ""), ok = false)
            r.queued -> Toasts.show("电脑上一轮还在跑，这条排在后面")
        }
        val last = _messages.value.lastOrNull()?.seq
        mergeTail(api.recent(last, null, 50).items)
    }
}

/** 前台自动拉取的间隔和出错后退避的上限（同电脑端 phone.html：4 秒，出错 ×1.6，最多 20 秒）。 */
private const val PULL_EVERY_MS = 4_000L
private const val PULL_MAX_MS = 20_000L

/**
 * 设置 → 连接电脑（局域网配对；远程是预留的）。对应电脑端「手机配对与远程通道」（settings_panel.rs:5796-6173）
 * 的手机这一侧：电脑那边生成 6 位配对码，这边填地址和码。
 */
@Composable
fun DesktopLinkScreen(vm: DesktopLinkVm = viewModel()) {
    val status by vm.status.collectAsStateWithLifecycle()
    val triState by vm.triState.collectAsStateWithLifecycle()
    val federated by vm.federatedEnabled.collectAsStateWithLifecycle()
    val autoSync by vm.autoSync.collectAsStateWithLifecycle()
    val busy by vm.busy.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    val errField by vm.errorField.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.refresh() }
    val p = Soul.palette
    var mode by rememberSaveable { mutableStateOf(LinkMode.LAN) }
    var address by rememberSaveable { mutableStateOf("") }
    // 配对码不进可保存的界面状态（转屏会丢，重新填就是）
    var code by remember { mutableStateOf("") }
    var qrInput by remember { mutableStateOf("") }
    val normalized = if (mode == LinkMode.LAN) normalizeAddress(address) else normalizeRemoteUrl(address)
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(SoulSpacing.l).testTag("desktop_link_page"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.gutter),
    ) {
        SoulCard(Modifier.fillMaxWidth(), accentBar = statusColor(status)) {
            CardTitle("三态连接与电脑主库") {
                SemanticBadge(
                    triState.detailLabel,
                    when (triState) {
                        ConnectionTriState.LAN_ONLINE -> p.ok
                        ConnectionTriState.TUNNEL_ONLINE -> p.accentPrimary
                        ConnectionTriState.OFFLINE_LOCAL -> p.textMuted
                    },
                )
            }
            // 状态单独一行文字（所有分支都有），测试和读屏都从这里读
            Text("状态：${statusLabel(status)}", style = Soul.type.body.copy(color = statusColor(status)), modifier = Modifier.testTag("desktop_link_status"))
            when (val s = status) {
                is LinkStatus.Paired -> {
                    Text("已连到 ${s.address}" + (s.deviceName?.let { " · 电脑上记作「$it」" } ?: ""), style = Soul.type.body)
                    s.pairedAt?.let { Text("配对时间：$it", style = Soul.type.caption) }
                    s.lastOkAt?.let { Text("最近一次连通：$it", style = Soul.type.caption) }
                    s.lastError?.let { Text("最近一次失败：$it", style = Soul.type.caption.copy(color = p.warn)) }
                    if (s.plaintext) {
                        Text("局域网明文传输，只在自己信得过的网络里用。", style = Soul.type.caption.copy(color = p.warn), modifier = Modifier.testTag("desktop_plaintext"))
                    } else {
                        Text("已通过公网 TLS 加密隧道连接（HTTPS / WSS）。", style = Soul.type.caption.copy(color = p.ok))
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.s), verticalAlignment = Alignment.CenterVertically) {
                        SoulChip(
                            if (federated) "联邦召回电脑主库：开" else "联邦召回电脑主库：关",
                            selected = federated,
                            onClick = { vm.toggleFederated(!federated) },
                            enabled = !busy,
                            modifier = Modifier.testTag("desktop_federated_toggle"),
                        )
                        OutlinedButton(
                            onClick = { vm.triggerAutoPushNow() },
                            enabled = !busy && !autoSync.running,
                            modifier = Modifier.testTag("desktop_push_now"),
                        ) { Text(autoSync.shortLabel()) }
                    }
                    autoSync.syncedAt?.let {
                        Text("最近自动上行：$it（状态：${autoSync.shortLabel()}）", style = Soul.type.micro)
                    }
                    if (autoSync.isEpochChanged) {
                        Text(
                            autoSync.detail ?: "电脑端检测到手机账本纪元变更，已安全停止推送。请在电脑 /pairing 页点「重置纪元」。",
                            style = Soul.type.caption.copy(color = p.err),
                        )
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                        Button(onClick = { vm.check() }, enabled = !busy, modifier = Modifier.testTag("desktop_check")) { Text("测试连接") }
                        OutlinedButton(onClick = { vm.unpair() }, enabled = !busy, modifier = Modifier.testTag("desktop_unpair")) { Text("取消配对") }
                    }
                }
                is LinkStatus.NeedsRepair -> {
                    Text("和 ${s.address} 的配对失效了：${s.reason}。请在电脑上重新生成配对码，再配一次。", style = Soul.type.body.copy(color = p.err))
                    OutlinedButton(onClick = { vm.unpair() }, enabled = !busy) { Text("清掉旧的配对") }
                }
                LinkStatus.Unpaired -> Text("还没和电脑配对。当前以离线独立模式运行（仅使用手机本机记忆）。", style = Soul.type.body)
            }
        }

        SoulCard(Modifier.fillMaxWidth()) {
            CardTitle("扫码 / 粘贴 QR 一键配对")
            Text(
                "在电脑端「设置 → 手机配对」生成配对码后，粘贴或扫入配对 QR 载荷，一键完成配对并启用「以电脑为主」定时增量上行。",
                style = Soul.type.caption,
            )
            OutlinedTextField(
                value = qrInput,
                onValueChange = { qrInput = it },
                label = { Text("粘贴配对 QR 载荷 JSON 或 agentsoul://pair?data=…") },
                maxLines = 3,
                modifier = Modifier.fillMaxWidth().testTag("desktop_qr_input"),
            )
            Button(
                onClick = {
                    val raw = qrInput
                    vm.importAndPairQr(raw) { parsedMode, parsedAddr, _ ->
                        mode = parsedMode
                        address = parsedAddr
                        qrInput = ""
                    }
                },
                enabled = !busy && qrInput.isNotBlank(),
                modifier = Modifier.testTag("desktop_qr_pair"),
            ) { Text(if (busy) "解析配对中…" else "解析并一键配对") }
        }

        SoulCard(Modifier.fillMaxWidth()) {
            CardTitle("手动配对")
            Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                SoulChip("局域网直连", selected = mode == LinkMode.LAN, onClick = { mode = LinkMode.LAN }, modifier = Modifier.testTag("desktop_mode_lan"))
                SoulChip("公网隧道（HTTPS/WSS）", selected = mode == LinkMode.REMOTE, onClick = { mode = LinkMode.REMOTE }, enabled = true, modifier = Modifier.testTag("desktop_mode_remote"))
            }
            OutlinedTextField(
                value = address,
                onValueChange = { address = it.trim() },
                label = {
                    Text(
                        if (mode == LinkMode.LAN) {
                            "电脑地址（局域网 IP:端口，端口默认 $DEFAULT_DESKTOP_PORT）"
                        } else {
                            "公网隧道地址（https:// 或 wss:// 域名）"
                        },
                    )
                },
                placeholder = { Text(if (mode == LinkMode.LAN) "192.168.1.10:$DEFAULT_DESKTOP_PORT" else "https://soul.example.com") },
                singleLine = true,
                isError = (address.isNotEmpty() && normalized == null) || errField == "address",
                supportingText = {
                    if (address.isNotEmpty() && normalized == null) {
                        Text(
                            if (mode == LinkMode.LAN) {
                                "局域网模式只填 IP，例如 192.168.1.10:8898；IPv6 写 [地址]:端口"
                            } else {
                                "公网隧道模式必须以 https:// 或 wss:// 开头，且不能带查询串或用户名密码"
                            },
                        )
                    } else {
                        normalized?.let { Text(if (mode == LinkMode.LAN) "将连接 http://$it" else "将经加密隧道连接 $it") }
                    }
                },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                modifier = Modifier.fillMaxWidth().testTag("desktop_address"),
            )
            OutlinedTextField(
                value = code,
                onValueChange = { v -> code = v.filter { it.isDigit() }.take(6) },
                label = { Text("6 位配对码") },
                singleLine = true,
                isError = errField == "code",
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
                modifier = Modifier.fillMaxWidth().testTag("desktop_code"),
            )
            Button(
                onClick = {
                    vm.pair(mode, normalized ?: return@Button, code)
                    code = ""
                },
                enabled = !busy && normalized != null && validPairCode(code),
                modifier = Modifier.testTag("desktop_pair"),
            ) { Text(if (busy) "配对中…" else "配对") }
            err?.let {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(it, style = Soul.type.caption.copy(color = p.err), modifier = Modifier.weight(1f).testTag("desktop_error"))
                    TextButton(onClick = { vm.dismissError() }) { Text("知道了") }
                }
            }
            Text(
                if (mode == LinkMode.LAN) {
                    "电脑端：设置 → 手机配对 → 生成配对码。局域网明文传输（http），只在自己信得过的网络里用。"
                } else {
                    "公网隧道支持 Cloudflare Tunnel / Tailscale / 反向代理的 https:// 或 wss:// 入口，请确保电脑端 config.chat.allowedHosts 已放行该域名。"
                },
                style = Soul.type.caption,
            )
        }
    }
}

private fun statusLabel(s: LinkStatus) = when (s) {
    LinkStatus.Unpaired -> "未配对"
    is LinkStatus.Paired -> "已配对"
    is LinkStatus.NeedsRepair -> "凭证失效，需重配"
}

@Composable
private fun statusColor(s: LinkStatus) = when (s) {
    LinkStatus.Unpaired -> Soul.palette.textMuted
    is LinkStatus.Paired -> Soul.palette.ok
    is LinkStatus.NeedsRepair -> Soul.palette.err
}

/**
 * 电脑上的灵魂：只读看电脑当前会话的最近消息，加一个输入框发消息（权限同电脑端手机通道）。
 * 没有工具卡、贴图、换气。顶部一直标着「这是电脑上的会话」，免得和手机本地会话混在一起。
 * 页面在前台时每 4 秒自动拉一次新消息（[DesktopLinkVm.autoPull]），退到后台、离开页面就停。
 */
@Composable
fun DesktopChatScreen(vm: DesktopLinkVm = viewModel()) {
    val status by vm.status.collectAsStateWithLifecycle()
    val msgs by vm.messages.collectAsStateWithLifecycle()
    val busy by vm.busy.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    val hint by vm.hint.collectAsStateWithLifecycle()
    val hasMore by vm.hasMore.collectAsStateWithLifecycle()
    val pullTrouble by vm.pullTrouble.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.loadRecent() }
    // 只在这个页面处于前台（RESUMED）时自动拉；退到后台、离开页面时取消。从后台回来先拉一次
    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(vm, lifecycleOwner) {
        var back = false
        lifecycleOwner.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            val now = back
            back = true
            vm.autoPull(immediate = now)
        }
    }
    val p = Soul.palette
    var input by rememberSaveable { mutableStateOf("") }
    val list = rememberLazyListState()
    val scope = rememberCoroutineScope()
    // 跟到底：停在最底下时为真。用户往上翻着时为假，这时来了新消息只亮「有新消息」，不动滚动位置
    var follow by remember { mutableStateOf(true) }
    var unseen by remember { mutableStateOf(false) }
    LaunchedEffect(list) {
        snapshotFlow { list.isScrollInProgress }.collect { moving ->
            if (!moving) {
                follow = !list.canScrollForward
                if (follow) unseen = false
            }
        }
    }
    // 列表末尾的锚点（见下面 key = "bottom"）：滚到它就是滚到底，长消息也能露出结尾
    val bottomIndex = msgs.size + (if (hasMore) 1 else 0)
    val lastSeq = msgs.lastOrNull()?.seq
    // 只在末尾来了新消息时处理；往上翻页（加在前面）不动位置。用户手指正在拖的时候也不抢
    LaunchedEffect(lastSeq) {
        if (lastSeq == null) return@LaunchedEffect
        if (follow && !list.isScrollInProgress) list.scrollToItem(bottomIndex) else unseen = true
    }
    Column(Modifier.fillMaxSize().imePadding().testTag("desktop_chat")) {
        // 一直钉在顶上的标识
        Row(
            Modifier.fillMaxWidth().background(mix(p.surface1, p.accentWarm, 0.18f)).padding(horizontal = SoulSpacing.l, vertical = SoulSpacing.m),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m),
        ) {
            SemanticBadge("电脑", p.accentWarm)
            Text(
                "这是电脑上的会话" + ((status as? LinkStatus.Paired)?.let { "（${it.address}）" } ?: "") + "，不是手机本地的",
                style = Soul.type.caption.copy(color = p.textPrimary),
                modifier = Modifier.weight(1f).testTag("desktop_chat_banner"),
            )
            TextButton(onClick = { vm.loadRecent() }, enabled = !busy) { Text("刷新") }
        }
        // 自动拉取出错只在这里挂一行，不弹提示，也不每 4 秒刷一次
        pullTrouble?.let {
            Text(
                it,
                style = Soul.type.caption.copy(color = p.warn),
                modifier = Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.l, vertical = SoulSpacing.xs).testTag("desktop_chat_pull"),
            )
        }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            if (msgs.isEmpty()) {
                Text(if (busy) "读取中……" else hint ?: "还没有消息，或者读不到。", style = Soul.type.caption, modifier = Modifier.padding(SoulSpacing.l).testTag("desktop_chat_hint"))
            }
            LazyColumn(Modifier.fillMaxSize(), state = list) {
                if (hasMore) {
                    item(key = "earlier") {
                        TextButton(onClick = { vm.loadEarlier() }, enabled = !busy, modifier = Modifier.padding(SoulSpacing.m)) { Text("加载更早的消息") }
                    }
                }
                items(msgs, key = { it.id }) { m ->
                    val mine = m.mine
                    Column(
                        Modifier.fillMaxWidth().padding(horizontal = SoulSpacing.gutter, vertical = SoulSpacing.xs),
                        horizontalAlignment = if (mine) Alignment.End else Alignment.Start,
                    ) {
                        Text(
                            when (m.kind) {
                                "user" -> "用户（手机或电脑上打的）"
                                "error" -> "出错"
                                else -> "电脑上的灵魂"
                            },
                            style = Soul.type.micro.copy(color = if (m.kind == "error") p.err else p.textMuted),
                        )
                        Text(
                            m.text + if (m.truncated) "…（电脑端截短了）" else "",
                            style = Soul.type.body,
                            modifier = Modifier
                                .background(if (mine) mix(p.surface2, p.accentWarm, 0.14f) else mix(p.surface1, p.accentSecondary, 0.04f), androidx.compose.foundation.shape.RoundedCornerShape(12.dp))
                                .padding(horizontal = 12.dp, vertical = 8.dp),
                        )
                        m.at?.let { Text(it, style = Soul.type.micro) }
                    }
                }
                item(key = "bottom") { Spacer(Modifier.fillMaxWidth().height(1.dp)) }
            }
            if (unseen) {
                SoulChip(
                    "有新消息，点这里到底",
                    selected = true,
                    onClick = {
                        follow = true
                        unseen = false
                        scope.launch { list.animateScrollToItem(bottomIndex) }
                    },
                    modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = SoulSpacing.m).testTag("desktop_chat_new"),
                )
            }
        }
        err?.let {
            Row(Modifier.padding(horizontal = SoulSpacing.gutter), verticalAlignment = Alignment.CenterVertically) {
                Text(it, style = Soul.type.caption.copy(color = p.err), modifier = Modifier.weight(1f).testTag("desktop_chat_error"))
                TextButton(onClick = { vm.dismissError() }) { Text("知道了") }
            }
        }
        Row(Modifier.fillMaxWidth().padding(SoulSpacing.m), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                value = input,
                onValueChange = { input = it },
                placeholder = { Text("发给电脑上的灵魂…") },
                maxLines = 5,
                modifier = Modifier.weight(1f).testTag("desktop_chat_input"),
            )
            Button(
                onClick = {
                    val t = input.trim()
                    input = ""
                    // 自己发的要看到：回到跟到底
                    follow = true
                    unseen = false
                    vm.send(t) { back -> if (input.isBlank()) input = back }
                },
                enabled = input.isNotBlank() && !busy && status is LinkStatus.Paired,
                modifier = Modifier.padding(start = SoulSpacing.m).testTag("desktop_chat_send"),
            ) { Text("发送") }
        }
    }
}
