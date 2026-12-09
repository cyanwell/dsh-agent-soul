package dev.agentsoul.mobile.ui.desktop

import android.app.Application
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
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
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

class DesktopLinkVm(app: Application) : AndroidViewModel(app) {
    val status: StateFlow<LinkStatus> = DesktopLinkState.status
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

    fun refresh() = run { api -> DesktopLinkState.publish(api.status()) }

    fun pair(mode: LinkMode, address: String, code: String) = run { api ->
        _error.value = null
        val s = api.pair(mode, address, code.trim())
        DesktopLinkState.publish(s)
        if (s is LinkStatus.Paired) Toasts.show("已和电脑配对")
    }

    fun unpair() = run { api ->
        api.unpair()
        DesktopLinkState.publish(LinkStatus.Unpaired)
        _messages.value = emptyList()
        // 电脑端那台设备的记录不会自动撤销（UI-CONTRACT §1.13）
        Toasts.show("已取消配对。也可以在电脑上 设置 → 手机配对 里撤销这台手机")
    }

    /** 测试连接（访问一次电脑端 /api/status）。 */
    fun check() = run { api ->
        val msg = api.check()
        Toasts.show(msg, ok = msg.startsWith("连接正常"))
        DesktopLinkState.publish(api.status())
    }

    /** 读最近一页（进页面、点刷新时；不轮询）。 */
    fun loadRecent() = run { api ->
        val page = api.recent(null, null, 50)
        _messages.value = page.items
        _hasMore.value = page.hasMore
        _hint.value = page.hint ?: if (page.session == null) "电脑上还没有会话" else null
    }

    /** 往上翻一页。 */
    fun loadEarlier() = run { api ->
        val first = _messages.value.firstOrNull()?.seq ?: return@run
        val page = api.recent(null, first, 50)
        _messages.value = page.items + _messages.value.filter { m -> page.items.none { it.seq == m.seq } }
        _hasMore.value = page.hasMore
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
        val page = api.recent(last, null, 50)
        _messages.value = _messages.value + page.items.filter { m -> _messages.value.none { it.seq == m.seq } }
    }
}

/**
 * 设置 → 连接电脑（局域网配对；远程是预留的）。对应电脑端「手机配对与远程通道」（settings_panel.rs:5796-6173）
 * 的手机这一侧：电脑那边生成 6 位配对码，这边填地址和码。
 */
@Composable
fun DesktopLinkScreen(vm: DesktopLinkVm = viewModel()) {
    val status by vm.status.collectAsStateWithLifecycle()
    val busy by vm.busy.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    val errField by vm.errorField.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.refresh() }
    val p = Soul.palette
    var mode by rememberSaveable { mutableStateOf(LinkMode.LAN) }
    var address by rememberSaveable { mutableStateOf("") }
    // 配对码不进可保存的界面状态（转屏会丢，重新填就是）
    var code by androidx.compose.runtime.remember { mutableStateOf("") }
    val normalized = normalizeAddress(address)
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(SoulSpacing.l).testTag("desktop_link_page"),
        verticalArrangement = Arrangement.spacedBy(SoulSpacing.gutter),
    ) {
        SoulCard(Modifier.fillMaxWidth(), accentBar = statusColor(status)) {
            CardTitle("状态") { SemanticBadge(statusLabel(status), statusColor(status)) }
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
                LinkStatus.Unpaired -> Text("还没和电脑配对。", style = Soul.type.body)
            }
        }

        SoulCard(Modifier.fillMaxWidth()) {
            CardTitle("配对")
            Row(horizontalArrangement = Arrangement.spacedBy(SoulSpacing.m)) {
                SoulChip("局域网", selected = mode == LinkMode.LAN, onClick = { mode = LinkMode.LAN }, modifier = Modifier.testTag("desktop_mode_lan"))
                SoulChip("远程（以后支持）", selected = false, onClick = {}, enabled = false, modifier = Modifier.testTag("desktop_mode_remote"))
            }
            OutlinedTextField(
                value = address,
                onValueChange = { address = it.trim() },
                label = { Text("电脑地址（局域网 IP:端口，端口默认 $DEFAULT_DESKTOP_PORT）") },
                placeholder = { Text("192.168.1.10:$DEFAULT_DESKTOP_PORT") },
                singleLine = true,
                isError = (address.isNotEmpty() && normalized == null) || errField == "address",
                supportingText = { if (address.isNotEmpty() && normalized == null) Text("只填 IP，例如 192.168.1.10 或 192.168.1.10:8898；IPv6 写 [地址]:端口；不收主机名") else normalized?.let { Text("将连接 http://$it") } },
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
                enabled = !busy && normalized != null && validPairCode(code) && mode == LinkMode.LAN,
                modifier = Modifier.testTag("desktop_pair"),
            ) { Text(if (busy) "配对中…" else "配对") }
            err?.let {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(it, style = Soul.type.caption.copy(color = p.err), modifier = Modifier.weight(1f).testTag("desktop_error"))
                    TextButton(onClick = { vm.dismissError() }) { Text("知道了") }
                }
            }
            Text(
                "电脑端：设置 → 手机配对 → 生成配对码。手机和电脑要在同一个局域网。局域网明文传输（http），只在自己信得过的网络里用，别在公共 Wi-Fi 上配对。",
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
 */
@Composable
fun DesktopChatScreen(vm: DesktopLinkVm = viewModel()) {
    val status by vm.status.collectAsStateWithLifecycle()
    val msgs by vm.messages.collectAsStateWithLifecycle()
    val busy by vm.busy.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    val hint by vm.hint.collectAsStateWithLifecycle()
    val hasMore by vm.hasMore.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.loadRecent() }
    val p = Soul.palette
    var input by rememberSaveable { mutableStateOf("") }
    val list = rememberLazyListState()
    LaunchedEffect(msgs.size) { if (msgs.isNotEmpty()) list.scrollToItem(msgs.size - 1) }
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
                    vm.send(t) { back -> if (input.isBlank()) input = back }
                },
                enabled = input.isNotBlank() && !busy && status is LinkStatus.Paired,
                modifier = Modifier.padding(start = SoulSpacing.m).testTag("desktop_chat_send"),
            ) { Text("发送") }
        }
    }
}
