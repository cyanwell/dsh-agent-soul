package dev.agentsoul.mobile.ui

import android.app.Application
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.agentsoul.mobile.core.CheckItem
import dev.agentsoul.mobile.core.CheckStatus
import dev.agentsoul.mobile.core.Diagnosis
import dev.agentsoul.mobile.core.DoctorMode
import dev.agentsoul.mobile.core.DoctorReport
import dev.agentsoul.mobile.core.HeartbeatOutcome
import dev.agentsoul.mobile.core.HeartbeatTrigger
import dev.agentsoul.mobile.core.InboxFilter
import dev.agentsoul.mobile.core.InboxItem
import dev.agentsoul.mobile.core.InboxStatus
import dev.agentsoul.mobile.core.LedgerDraft
import dev.agentsoul.mobile.core.LedgerEntryView
import dev.agentsoul.mobile.core.LedgerQuery
import dev.agentsoul.mobile.core.OnboardingAnswers
import dev.agentsoul.mobile.core.SessionFilter
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

@Composable
fun ErrorLine(text: String?, onDismiss: () -> Unit) {
    if (text == null) return
    Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(text, color = MaterialTheme.colorScheme.error, modifier = Modifier.weight(1f).testTag("error_text"), style = MaterialTheme.typography.bodySmall)
        TextButton(onClick = onDismiss) { Text("知道了") }
    }
}

// —— 首启向导 ——

class OnboardingVm(app: Application) : EngineVm(app) {
    private val _defaults = MutableStateFlow<OnboardingAnswers?>(null)
    val defaults: StateFlow<OnboardingAnswers?> = _defaults.asStateFlow()

    init {
        io { _defaults.value = it.onboardingDefaults() }
    }

    fun finish(name: String, call: String, done: () -> Unit) = io { e ->
        e.completeOnboarding(OnboardingAnswers(name, call))
        done()
    }
}

@Composable
fun OnboardingScreen(onDone: () -> Unit, vm: OnboardingVm = viewModel()) {
    val d by vm.defaults.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    var name by rememberSaveable { mutableStateOf("") }
    var call by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(d) {
        d?.let {
            if (name.isEmpty()) name = it.assistantName
            if (call.isEmpty()) call = it.userCall
        }
    }
    Column(Modifier.fillMaxSize().padding(24.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text("第一次见面", style = MaterialTheme.typography.headlineSmall)
        Text("给这个住在手机里的灵魂起个名字，再告诉它怎么称呼你。以后都可以在书房里改（hub/SELF.src.md）。", style = MaterialTheme.typography.bodyMedium)
        OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text("它叫什么") }, modifier = Modifier.fillMaxWidth().testTag("onboarding_name"))
        OutlinedTextField(value = call, onValueChange = { call = it }, label = { Text("它怎么称呼你") }, modifier = Modifier.fillMaxWidth().testTag("onboarding_call"))
        ErrorLine(err) { vm.dismissError() }
        Button(onClick = { vm.finish(name, call, onDone) }, enabled = name.isNotBlank() && call.isNotBlank(), modifier = Modifier.testTag("onboarding_done")) { Text("开始") }
    }
}

// —— 收件箱 ——

class InboxVm(app: Application) : EngineVm(app) {
    private val _items = MutableStateFlow<List<InboxItem>>(emptyList())
    val items: StateFlow<List<InboxItem>> = _items.asStateFlow()

    fun refresh() = io { _items.value = it.inbox(InboxFilter(includeDone = true)) }

    fun ack(id: String) = io { e ->
        e.inboxAck(id)
        _items.value = e.inbox(InboxFilter(includeDone = true))
    }

    fun reply(id: String?, text: String) = io { e ->
        e.inboxReply(id, text)
        _items.value = e.inbox(InboxFilter(includeDone = true))
    }

    fun heartbeat() = io { e ->
        e.heartbeat(HeartbeatTrigger.MANUAL, null)
        _items.value = e.inbox(InboxFilter(includeDone = true))
    }
}

@Composable
fun InboxScreen(vm: InboxVm = viewModel()) {
    val items by vm.items.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    var replyTo by remember { mutableStateOf<InboxItem?>(null) }
    LaunchedEffect(Unit) { vm.refresh() }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = { vm.refresh() }) { Text("刷新") }
            OutlinedButton(onClick = { vm.heartbeat() }) { Text("立即心跳（读上报）") }
        }
        ErrorLine(err) { vm.dismissError() }
        if (items.isEmpty()) Text("收件箱是空的。分身的上报经心跳读进来、过宪章闸后放在这里。", modifier = Modifier.padding(16.dp))
        LazyColumn(Modifier.fillMaxSize().testTag("inbox_list")) {
            items(items, key = { it.id }) { item ->
                Card(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp)) {
                    Column(Modifier.padding(12.dp)) {
                        val badge = when (item.status) {
                            InboxStatus.PENDING -> "未读"
                            InboxStatus.SEEN -> "已读"
                            InboxStatus.REPLIED -> "已回复"
                            InboxStatus.BLOCKED -> "宪章拦下"
                        }
                        Text("【$badge】${item.title}", style = MaterialTheme.typography.titleSmall)
                        if (item.facts.isNotBlank()) Text(item.facts, style = MaterialTheme.typography.bodySmall)
                        if (item.why.isNotBlank()) Text("理由：${item.why}", style = MaterialTheme.typography.bodySmall)
                        if (item.overdue) Text("审计超时，等你看", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.labelSmall)
                        item.charter?.let { Text("宪章：$it", style = MaterialTheme.typography.labelSmall) }
                        if (item.status != InboxStatus.BLOCKED) {
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                if (item.status == InboxStatus.PENDING) TextButton(onClick = { vm.ack(item.id) }) { Text("已读") }
                                TextButton(onClick = { replyTo = item }) { Text("回复") }
                            }
                        }
                    }
                }
            }
        }
    }
    replyTo?.let { item ->
        var text by remember(item.id) { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { replyTo = null },
            title = { Text("回复：${item.title}") },
            text = { OutlinedTextField(value = text, onValueChange = { text = it }, modifier = Modifier.testTag("inbox_reply_text")) },
            confirmButton = { Button(onClick = { vm.reply(item.id, text); replyTo = null }, enabled = text.isNotBlank()) { Text("发出") } },
            dismissButton = { TextButton(onClick = { replyTo = null }) { Text("取消") } },
        )
    }
}

// —— 账本 ——

class LedgerVm(app: Application) : EngineVm(app) {
    private val _rows = MutableStateFlow<List<LedgerEntryView>>(emptyList())
    val rows: StateFlow<List<LedgerEntryView>> = _rows.asStateFlow()
    private val _sessions = MutableStateFlow<List<Pair<String, String>>>(emptyList())
    val sessions: StateFlow<List<Pair<String, String>>> = _sessions.asStateFlow()
    private val _notice = MutableStateFlow<String?>(null)
    val notice: StateFlow<String?> = _notice.asStateFlow()

    fun refresh() = io { e ->
        val total = e.ledgerPage(LedgerQuery(0u, 1u)).total
        val after = if (total > 100u) total - 100u else 0u
        _rows.value = e.ledgerPage(LedgerQuery(after, 100u)).entries.reversed()
        _sessions.value = e.listSessions(SessionFilter(archived = false)).map { it.sessionId to (it.title ?: it.sessionId.takeLast(6)) }
    }

    /** 界面上写一条：从 UniFFI 进来算本人操作（promise 由引擎置人签）。写入者是选中会话的 actorUuid。 */
    fun append(type: String, text: String, ref: String, sessionId: String) = io { e ->
        val r = e.ledgerAppend(LedgerDraft(type, text, ref.ifBlank { null }, null, sessionId, null, null))
        _notice.value = "已写入第 ${r.rowId} 行（${r.entryType}）"
        refresh()
    }
}

@Composable
fun LedgerScreen(vm: LedgerVm = viewModel()) {
    val rows by vm.rows.collectAsStateWithLifecycle()
    val sessions by vm.sessions.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    val notice by vm.notice.collectAsStateWithLifecycle()
    var type by rememberSaveable { mutableStateOf("fact") }
    var text by rememberSaveable { mutableStateOf("") }
    var ref by rememberSaveable { mutableStateOf("") }
    var menu by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { vm.refresh() }
    Column(Modifier.fillMaxSize()) {
        Card(Modifier.fillMaxWidth().padding(8.dp)) {
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("写一条：", style = MaterialTheme.typography.titleSmall)
                    OutlinedButton(onClick = { menu = true }, modifier = Modifier.testTag("ledger_type")) { Text(type) }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        listOf("fact", "gain", "loss", "shelved", "persona", "lead", "promise").forEach { t ->
                            DropdownMenuItem(text = { Text(t) }, onClick = { type = t; menu = false }, modifier = Modifier.testTag("ledger_type_$t"))
                        }
                    }
                }
                if (type == "promise") Text("promise 是承诺：从这里写算你本人签字。它必须由当前主导（lead）的会话写，否则闸门会拦下。", style = MaterialTheme.typography.bodySmall)
                if (type == "lead") Text("lead 要写明「第 N 代」，并带一个 ref 门牌（如 墨:1）。", style = MaterialTheme.typography.bodySmall)
                OutlinedTextField(value = text, onValueChange = { text = it }, label = { Text("正文") }, modifier = Modifier.fillMaxWidth().testTag("ledger_text"))
                OutlinedTextField(value = ref, onValueChange = { ref = it }, label = { Text("ref（可选）") }, modifier = Modifier.fillMaxWidth())
                val sid = sessions.firstOrNull()?.first
                Text(if (sid == null) "还没有会话：先去对话页开一个" else "写入者：会话「${sessions.first().second}」的身份", style = MaterialTheme.typography.labelSmall)
                Button(onClick = { if (sid != null) vm.append(type, text, ref, sid) }, enabled = text.isNotBlank() && sid != null, modifier = Modifier.testTag("ledger_append")) { Text("追加") }
                ErrorLine(err) { vm.dismissError() }
                notice?.let { Text(it, style = MaterialTheme.typography.labelSmall) }
            }
        }
        LazyColumn(Modifier.fillMaxSize()) {
            items(rows, key = { it.rowId.toLong() }) { e ->
                Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp)) {
                    Text("墨:${e.rowId} · ${e.entryType} · ${e.t}${if (e.imported) " · 导入" else ""}", style = MaterialTheme.typography.labelSmall)
                    Text(e.text, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
    }
}

// —— 体检 ——

class DoctorVm(app: Application) : EngineVm(app) {
    private val _report = MutableStateFlow<DoctorReport?>(null)
    val report: StateFlow<DoctorReport?> = _report.asStateFlow()
    private val _diag = MutableStateFlow<Diagnosis?>(null)
    val diag: StateFlow<Diagnosis?> = _diag.asStateFlow()
    private val _beat = MutableStateFlow<HeartbeatOutcome?>(null)
    val beat: StateFlow<HeartbeatOutcome?> = _beat.asStateFlow()

    fun run(mode: DoctorMode) = io { _report.value = it.runDoctor(mode) }

    fun diagnose(id: String) = io { e -> _diag.value = e.diagnose(listOf(id)).firstOrNull() }

    fun closeDiag() {
        _diag.value = null
    }

    fun heartbeat() = io { e ->
        _beat.value = e.heartbeat(HeartbeatTrigger.MANUAL, null)
        _report.value = e.runDoctor(DoctorMode.FAST)
    }
}

private fun color(s: CheckStatus): Color = when (s) {
    CheckStatus.OK -> Color(0xFF2E9E6E)
    CheckStatus.WARN -> Color(0xFFD4A017)
    CheckStatus.ERROR -> Color(0xFFD14343)
    CheckStatus.PENDING -> Color(0xFF8A8F98)
    CheckStatus.INFO -> Color(0xFF5B8DEF)
}

@Composable
fun DoctorScreen(vm: DoctorVm = viewModel()) {
    val r by vm.report.collectAsStateWithLifecycle()
    val d by vm.diag.collectAsStateWithLifecycle()
    val beat by vm.beat.collectAsStateWithLifecycle()
    val err by vm.error.collectAsStateWithLifecycle()
    LaunchedEffect(Unit) { vm.run(DoctorMode.FAST) }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { vm.run(DoctorMode.FAST) }, modifier = Modifier.testTag("doctor_fast")) { Text("快检") }
            OutlinedButton(onClick = { vm.run(DoctorMode.DEEP) }) { Text("深检") }
            OutlinedButton(onClick = { vm.heartbeat() }, modifier = Modifier.testTag("heartbeat_now")) { Text("立即心跳") }
        }
        ErrorLine(err) { vm.dismissError() }
        beat?.let { b ->
            Text(
                if (b.ran) "心跳：" + b.steps.joinToString("，") { "${it.step} ${it.status.name.lowercase()}" } else "心跳跳过：${b.skipped}",
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.padding(horizontal = 12.dp),
            )
        }
        r?.let { rep ->
            Text(
                "整体 ${rep.overall.name.lowercase()} · ok ${rep.counts.ok} / warn ${rep.counts.warn} / error ${rep.counts.error} / 跳过 ${rep.counts.pending}（跳过不等于通过）",
                style = MaterialTheme.typography.titleSmall,
                modifier = Modifier.padding(horizontal = 12.dp).testTag("doctor_overall"),
            )
            LazyColumn(Modifier.fillMaxSize()) {
                items(rep.checks, key = { it.id }) { c: CheckItem ->
                    Row(
                        Modifier.fillMaxWidth().clickable(enabled = c.status == CheckStatus.WARN || c.status == CheckStatus.ERROR) { vm.diagnose(c.id) }.padding(horizontal = 12.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("●", color = color(c.status))
                        Column(Modifier.padding(start = 8.dp)) {
                            Text("${c.label}（${c.id}）", style = MaterialTheme.typography.bodyMedium)
                            Text(c.detail, style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
            }
        }
    }
    d?.let { x ->
        AlertDialog(
            onDismissRequest = { vm.closeDiag() },
            title = { Text("诊断：${x.checkId}") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("说了什么：${x.says}")
                    Text("意味着什么：${x.means}")
                    if (x.locations.isNotEmpty()) Text("在哪里：\n" + x.locations.joinToString("\n"))
                    Text("怎么修：${x.fix}")
                    Text("去看：${x.lookAt}", style = MaterialTheme.typography.bodySmall)
                }
            },
            confirmButton = { TextButton(onClick = { vm.closeDiag() }) { Text("好") } },
        )
    }
}

@Composable
fun SessionChip(title: String, selected: Boolean, onClick: () -> Unit) {
    FilterChip(selected = selected, onClick = onClick, label = { Text(title) })
}
